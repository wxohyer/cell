//! Shared paged storage and incremental move fast-path for embedded Blueprint attachments
//! across Effect, Scene, and Prefab editors.

mod working;
pub(crate) use working::Document;

use blueprint_definition::{
    BehaviorAttachment, BehaviorSource, BlueprintDefinition, GraphId, NodeId, NodePresentation,
};
use blueprint_editor::{GraphTarget, parse_node_target};
use cell_project::{ProjectCommandError, ProjectDocumentPageGroup, ProjectErrorCode};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticName, SemanticValue,
};
use db::AssetId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const EMBEDDED_BLUEPRINT_PAGE_NODE_THRESHOLD: usize = 32;
pub(crate) const UNKEYED: [u8; 16] = [0; 16];

fn invalid(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

fn n(s: &str) -> SemanticName {
    s.parse().expect("static semantic name")
}

#[derive(Clone, Copy)]
pub(crate) struct EmbeddedPageLayout {
    pub format: [u8; 4],
    pub version: u8,
    pub attachment_role: u8,
    pub inventory_role: u8,
    /// Offset added to Blueprint's native GRAPH(2) / NODE(3) roles.
    pub graph_role_offset: u8,
    pub max_body: usize,
}

impl EmbeddedPageLayout {
    pub const fn host_node_role(self) -> u8 {
        3 + self.graph_role_offset
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphInventory<R, T> {
    attachment: BehaviorAttachment<R, T>,
    order: Vec<GraphId>,
}

fn encode_unkeyed<V: Serialize>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    role: u8,
    value: &V,
) -> Result<ProjectDocumentPageGroup, ProjectCommandError> {
    let payload = serde_json::to_vec(value).map_err(invalid)?;
    ProjectDocumentPageGroup::encode_payload(
        asset,
        layout.format,
        layout.version,
        (role, UNKEYED, UNKEYED),
        &payload,
        layout.max_body,
    )
}

fn decode_unkeyed<V: DeserializeOwned + Serialize>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    role: u8,
    group: &ProjectDocumentPageGroup,
) -> Result<V, ProjectCommandError> {
    if (group.role, group.first, group.last) != (role, UNKEYED, UNKEYED) {
        return Err(invalid("embedded attachment page role or keys differ"));
    }
    let payload = group.decode_payload(asset, layout.format, layout.version, layout.max_body)?;
    let value = serde_json::from_slice(&payload).map_err(invalid)?;
    if serde_json::to_vec(&value).map_err(invalid)? != payload.as_ref() {
        return Err(invalid("noncanonical embedded attachment page"));
    }
    Ok(value)
}

pub(crate) fn decode_attachment_groups<R, T>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    groups: &[ProjectDocumentPageGroup],
) -> Result<Option<BehaviorAttachment<R, T>>, ProjectCommandError>
where
    R: DeserializeOwned + Serialize,
    T: DeserializeOwned + Serialize,
{
    let Some((header, parts)) = groups.split_first() else {
        return Ok(None);
    };
    if header.role == layout.attachment_role && parts.is_empty() {
        return decode_unkeyed(asset, layout, layout.attachment_role, header).map(Some);
    }
    let GraphInventory {
        mut attachment,
        order,
    }: GraphInventory<R, T> = decode_unkeyed(asset, layout, layout.inventory_role, header)?;
    let BehaviorSource::Inline { definition } = &mut attachment.source else {
        return Err(invalid(
            "paged attachment graph groups require an inline definition",
        ));
    };
    if !definition.graphs.is_empty() {
        return Err(invalid(
            "attachment inventory shell must not embed graph bodies",
        ));
    }
    let pages = native_graph_pages(layout, parts)?;
    definition.graphs = blueprint_editor::decode_definition_graph_pages(asset, order, &pages)?;
    Ok(Some(attachment))
}

/// Build the inventory without cloning graph payloads. Existing node ranges and
/// ordinal gaps are meaningful even when only the host body changed.
pub(crate) fn update_attachment_groups<R: Serialize + Clone, T: Serialize + Clone>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    before: Option<&BehaviorAttachment<R, T>>,
    after: Option<&BehaviorAttachment<R, T>>,
    groups: &[ProjectDocumentPageGroup],
) -> Result<Vec<ProjectDocumentPageGroup>, ProjectCommandError> {
    let Some(after) = after else {
        return Ok(vec![]);
    };
    let split = after.inline_definition().filter(|definition| {
        groups
            .first()
            .is_some_and(|page| page.role == layout.inventory_role)
            || !blueprint_editor::InlineGraphSize::measure(definition)
                .compact(EMBEDDED_BLUEPRINT_PAGE_NODE_THRESHOLD)
    });
    let Some(definition) = split else {
        return Ok(vec![encode_unkeyed(
            asset,
            layout,
            layout.attachment_role,
            after,
        )?]);
    };
    // Initial encoding and crossing the threshold are insertions into an empty index.
    let (previous, header, parts) = match groups.split_first() {
        Some((header, parts)) if header.role == layout.inventory_role => {
            let previous = before
                .and_then(BehaviorAttachment::inline_definition)
                .ok_or_else(|| invalid("missing paged attachment baseline"))?;
            (previous.graphs.as_slice(), Some(header), parts)
        }
        _ => (&[][..], None, &[][..]),
    };
    let inventory = GraphInventory {
        attachment: BehaviorAttachment {
            slot_id: after.slot_id,
            source: BehaviorSource::Inline {
                definition: Box::new(definition.clone_without_graphs()),
            },
            slot: after.slot.clone(),
        },
        order: definition.graphs.iter().map(|g| g.id).collect(),
    };
    let encoded = encode_unkeyed(asset, layout, layout.inventory_role, &inventory)?;
    let native = native_graph_pages(layout, parts)?;
    let mut pages = blueprint_editor::update_definition_graph_pages(
        asset,
        previous,
        &definition.graphs,
        &native,
    )?;
    for page in &mut pages {
        page.role += layout.graph_role_offset;
    }
    pages.insert(
        0,
        header
            .filter(|h| h.chunks == encoded.chunks)
            .cloned()
            .unwrap_or(encoded),
    );
    Ok(pages)
}

fn native_graph_pages(
    layout: EmbeddedPageLayout,
    parts: &[ProjectDocumentPageGroup],
) -> Result<Vec<ProjectDocumentPageGroup>, ProjectCommandError> {
    let mut pages = parts.to_vec();
    for group in &mut pages {
        group.role = group
            .role
            .checked_sub(layout.graph_role_offset)
            .ok_or_else(|| invalid("invalid embedded graph page role offset"))?;
    }
    Ok(pages)
}

struct FastMoveResult {
    pub graph_id: GraphId,
    pub encoded_len: usize,
    pub updates: Vec<(NodeId, NodePresentation)>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}

/// Small inline attachments have just one host group. For paged attachments,
/// resolve each node by the stable range and only re-encode the affected rows.
fn update_move_pages(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    pages: &cell_project::ProjectDocumentPages,
    movement: &FastMoveResult,
) -> Result<Option<cell_project::ProjectDocumentPages>, ProjectCommandError> {
    if pages
        .groups
        .last()
        .is_some_and(|g| g.role == layout.attachment_role)
    {
        return Ok(None);
    }
    let role = layout.host_node_role();
    let mut by_page = BTreeMap::<usize, BTreeMap<NodeId, NodePresentation>>::new();
    for (id, presentation) in &movement.updates {
        let key = id.to_bytes();
        let index = pages
            .groups
            .partition_point(|g| (g.role, g.last) < (role, key));
        if !pages
            .groups
            .get(index)
            .is_some_and(|g| g.role == role && g.first <= key)
        {
            return Err(invalid("missing embedded node page for move"));
        }
        by_page
            .entry(index)
            .or_default()
            .insert(*id, presentation.clone());
    }
    let mut updated = pages.clone();
    for (index, changes) in by_page {
        let group = &mut updated.groups[index];
        group.role -= layout.graph_role_offset;
        *group = blueprint_editor::update_definition_node_page(
            asset,
            group,
            movement.graph_id,
            &changes,
        )?;
        group.role = role;
    }
    updated.validate_payload_extent(layout.max_body)?;
    Ok(Some(updated))
}

/// Fast incremental reducer for `blueprint.node_move` and `blueprint.nodes_move` on an
/// embedded inline `BlueprintDefinition`. Returns `Ok(None)` when the request should
/// fall back to the full snapshot path (e.g. grouped nodes or missing presentation).
fn try_fast_definition_move(
    asset: AssetId,
    revision: u64,
    definition: &BlueprintDefinition,
    positions: &working::Positions,
    mut encoded_len: usize,
    max_body: usize,
    request: &SemanticActionRequest,
) -> Result<Option<FastMoveResult>, ProjectCommandError> {
    let (scope, items) =
        blueprint_editor::attachment_authoring::attachment_move_rows(asset, revision, request)?;
    let GraphTarget::Definition {
        definition: owner,
        graph: graph_id,
    } = scope;
    if owner != definition.id {
        return Err(invalid("move belongs to another definition"));
    }
    let Some(graph) = definition.graphs.iter().find(|g| g.id == graph_id) else {
        return Ok(None);
    };

    let mut seen = BTreeSet::new();
    let mut updates = Vec::new();
    let mut diff = SemanticDiff::default();
    let mut reverse_diff = SemanticDiff::default();

    for (target, [x, y]) in items {
        let (_, _, node_id) =
            parse_node_target(&target).ok_or_else(|| invalid("expected a complete node target"))?;
        if !seen.insert(node_id)
            || !x.is_finite()
            || !y.is_finite()
            || x.abs() > 10_000_000.0
            || y.abs() > 10_000_000.0
        {
            return Err(invalid("duplicate node or invalid move coordinate"));
        }
        // Grouped nodes may also translate group bounds; fall back to full path.
        if graph
            .data
            .presentation
            .groups
            .values()
            .any(|g| g.members.contains(&node_id))
        {
            return Ok(None);
        }
        // Only replacing an existing presentation preserves the surrounding JSON
        // shape. Insertion uses the regular validated reducer and full size check.
        let Some(before_pres) = positions
            .get(&(graph_id, node_id))
            .or_else(|| graph.data.presentation.nodes.get(&node_id))
        else {
            return Ok(None);
        };
        let after_pres = NodePresentation {
            position: [x as f32, y as f32],
            size: before_pres.size,
        };
        for (key, before_v, after_v) in [
            (
                "blueprint.position_x",
                before_pres.position[0],
                after_pres.position[0],
            ),
            (
                "blueprint.position_y",
                before_pres.position[1],
                after_pres.position[1],
            ),
        ] {
            if before_v.to_bits() != after_v.to_bits() {
                diff.changes.push(SemanticChange::PropertyChanged {
                    target: target.clone(),
                    property: n(key),
                    before: Some(SemanticValue::Number(f64::from(before_v))),
                    after: Some(SemanticValue::Number(f64::from(after_v))),
                });
                reverse_diff.changes.push(SemanticChange::PropertyChanged {
                    target: target.clone(),
                    property: n(key),
                    before: Some(SemanticValue::Number(f64::from(after_v))),
                    after: Some(SemanticValue::Number(f64::from(before_v))),
                });
            }
        }
        let before_json = serde_json::to_string(before_pres).map_err(invalid)?;
        let after_json = serde_json::to_string(&after_pres).map_err(invalid)?;
        if before_json != after_json {
            // Pretty and compact JSON differ only by fixed whitespace for this
            // replacement. Both encode each changed f32 with identical digits.
            encoded_len = encoded_len
                .checked_sub(before_json.len())
                .and_then(|len| len.checked_add(after_json.len()))
                .ok_or_else(|| invalid("invalid canonical document length"))?;
            diff.changes.push(SemanticChange::PropertyChanged {
                target: target.clone(),
                property: n("behavior.node_presentation"),
                before: Some(SemanticValue::Text(before_json.clone())),
                after: Some(SemanticValue::Text(after_json.clone())),
            });
            reverse_diff.changes.push(SemanticChange::PropertyChanged {
                target: target.clone(),
                property: n("behavior.node_presentation"),
                before: Some(SemanticValue::Text(after_json)),
                after: Some(SemanticValue::Text(before_json)),
            });
            updates.push((node_id, after_pres));
        }
    }

    if encoded_len > max_body {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "canonical document exceeds body limit after movement",
        ));
    }
    Ok(Some(FastMoveResult {
        encoded_len,
        graph_id,
        updates,
        diff,
        reverse_diff,
    }))
}
