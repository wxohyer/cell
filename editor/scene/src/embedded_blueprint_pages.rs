//! Shared paged storage and incremental move fast-path for embedded Blueprint attachments
//! across Effect, Scene, and Prefab editors.

use blueprint_definition::{
    BehaviorAttachment, BehaviorSource, BlueprintDefinition, GraphId, NodeId, NodePresentation,
};
use blueprint_editor::{GraphTarget, parse_graph_target, parse_node_target};
use cell_project::{
    ProjectCommandError, ProjectDocumentPageGroup, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticDiff, SemanticName, SemanticValue};
use db::AssetId;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;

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

fn decode_unkeyed<V: DeserializeOwned>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    role: u8,
    group: &ProjectDocumentPageGroup,
) -> Result<V, ProjectCommandError> {
    if (group.role, group.first, group.last) != (role, UNKEYED, UNKEYED) {
        return Err(invalid("embedded attachment page role or keys differ"));
    }
    let payload = group.decode_payload(asset, layout.format, layout.version, layout.max_body)?;
    serde_json::from_slice(&payload).map_err(invalid)
}

pub(crate) fn encode_attachment_groups<R, T>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    mut attachment: BehaviorAttachment<R, T>,
    previous_node_ends: &[[u8; 16]],
) -> Result<Vec<ProjectDocumentPageGroup>, ProjectCommandError>
where
    R: Serialize,
    T: Serialize,
{
    if let BehaviorSource::Inline { definition } = &mut attachment.source
        && definition
            .graphs
            .iter()
            .map(|g| g.data.nodes.len())
            .sum::<usize>()
            > EMBEDDED_BLUEPRINT_PAGE_NODE_THRESHOLD
    {
        let graphs = std::mem::take(&mut definition.graphs);
        let order = graphs.iter().map(|g| g.id).collect();
        let inventory = GraphInventory { attachment, order };
        let mut groups = vec![encode_unkeyed(
            asset,
            layout,
            layout.inventory_role,
            &inventory,
        )?];
        groups.extend(
            blueprint_editor::encode_definition_graph_pages(asset, graphs, previous_node_ends)?
                .into_iter()
                .map(|mut group| {
                    group.role += layout.graph_role_offset;
                    group
                }),
        );
        return Ok(groups);
    }
    Ok(vec![encode_unkeyed(
        asset,
        layout,
        layout.attachment_role,
        &attachment,
    )?])
}

pub(crate) fn decode_attachment_groups<R, T>(
    asset: AssetId,
    layout: EmbeddedPageLayout,
    groups: &[ProjectDocumentPageGroup],
) -> Result<Option<BehaviorAttachment<R, T>>, ProjectCommandError>
where
    R: DeserializeOwned,
    T: DeserializeOwned,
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
        return Err(invalid("paged attachment graph groups require an inline definition"));
    };
    if !definition.graphs.is_empty() {
        return Err(invalid("attachment inventory shell must not embed graph bodies"));
    }
    let mut pages = parts.to_vec();
    for group in &mut pages {
        group.role = group
            .role
            .checked_sub(layout.graph_role_offset)
            .ok_or_else(|| invalid("invalid embedded graph page role offset"))?;
    }
    definition.graphs = blueprint_editor::decode_definition_graph_pages(asset, order, &pages)?;
    Ok(Some(attachment))
}

pub(crate) struct FastMoveResult {
    pub graph_id: GraphId,
    pub updates: Vec<(NodeId, NodePresentation)>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}

/// Fast incremental reducer for `blueprint.node_move` and `blueprint.nodes_move` on an
/// embedded inline `BlueprintDefinition`. Returns `Ok(None)` when the request should
/// fall back to the full snapshot path (e.g. grouped nodes or malformed/foreign inputs).
pub(crate) fn try_fast_definition_move(
    asset: AssetId,
    revision: u64,
    definition: &BlueprintDefinition,
    request: &SemanticActionRequest,
) -> Result<Option<FastMoveResult>, ProjectCommandError> {
    let op = request.operation.as_str();
    if !matches!(op, "blueprint.node_move" | "blueprint.nodes_move") || request.dry_run {
        return Ok(None);
    }
    if request.expected_revision.is_some_and(|r| r != revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "author revision changed",
        ));
    }

    let (graph_id, items): (GraphId, Vec<(cell_semantics::SemanticRef, NodeId, [f64; 2])>) =
        if op == "blueprint.node_move" {
            let Some((
                owner,
                GraphTarget::Definition {
                    definition: def_id,
                    graph: graph_id,
                },
                node_id,
            )) = parse_node_target(&request.target)
            else {
                return Ok(None);
            };
            if owner != asset.into_raw() || def_id != definition.id {
                return Ok(None);
            }
            let (Some(SemanticValue::Number(x)), Some(SemanticValue::Number(y))) = (
                request.arguments.get(&n("blueprint.position_x")),
                request.arguments.get(&n("blueprint.position_y")),
            ) else {
                return Ok(None);
            };
            (graph_id, vec![(request.target.clone(), node_id, [*x, *y])])
        } else {
            let Some((
                owner,
                GraphTarget::Definition {
                    definition: def_id,
                    graph: graph_id,
                },
            )) = parse_graph_target(&request.target)
            else {
                return Ok(None);
            };
            if owner != asset.into_raw() || def_id != definition.id {
                return Ok(None);
            }
            let (Some(SemanticValue::List(nodes)), Some(SemanticValue::List(positions))) = (
                request.arguments.get(&n("blueprint.nodes")),
                request.arguments.get(&n("blueprint.positions")),
            ) else {
                return Ok(None);
            };
            if nodes.is_empty() || nodes.len() != positions.len() {
                return Ok(None);
            }
            let mut items = Vec::with_capacity(nodes.len());
            for (node_val, pos_val) in nodes.iter().zip(positions.iter()) {
                let SemanticValue::Reference(target_ref) = node_val else {
                    return Ok(None);
                };
                let SemanticValue::List(coords) = pos_val else {
                    return Ok(None);
                };
                let [SemanticValue::Number(x), SemanticValue::Number(y)] = coords.as_slice() else {
                    return Ok(None);
                };
                let Some((
                    t_owner,
                    GraphTarget::Definition {
                        definition: t_def,
                        graph: t_graph,
                    },
                    node_id,
                )) = parse_node_target(target_ref)
                else {
                    return Ok(None);
                };
                if t_owner != asset.into_raw() || t_def != definition.id || t_graph != graph_id {
                    return Ok(None);
                }
                items.push(((**target_ref).clone(), node_id, [*x, *y]));
            }
            (graph_id, items)
        };

    let Some(graph) = definition.graphs.iter().find(|g| g.id == graph_id) else {
        return Ok(None);
    };

    let mut seen = BTreeSet::new();
    let mut updates = Vec::with_capacity(items.len());
    let mut diff = SemanticDiff::default();
    let mut reverse_diff = SemanticDiff::default();

    for (target, node_id, [x, y]) in items {
        if !seen.insert(node_id)
            || !x.is_finite()
            || !y.is_finite()
            || x.abs() > 10_000_000.0
            || y.abs() > 10_000_000.0
        {
            return Ok(None);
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
        let Some(node) = graph.data.nodes.iter().find(|n| n.id == node_id) else {
            return Ok(None);
        };
        let existing_pres = graph.data.presentation.nodes.get(&node_id).cloned();
        let before_pres = existing_pres
            .clone()
            .unwrap_or_else(|| NodePresentation::for_node(node, [0.0, 0.0]));
        let after_pres = NodePresentation {
            position: [x as f32, y as f32],
            size: before_pres.size,
        };
        for (key, before_v, after_v) in [
            ("blueprint.position_x", before_pres.position[0], after_pres.position[0]),
            ("blueprint.position_y", before_pres.position[1], after_pres.position[1]),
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
        let before_json = serde_json::to_string(&existing_pres).map_err(invalid)?;
        let after_json = serde_json::to_string(&Some(&after_pres)).map_err(invalid)?;
        if before_json != after_json {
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

    Ok(Some(FastMoveResult {
        graph_id,
        updates,
        diff,
        reverse_diff,
    }))
}
