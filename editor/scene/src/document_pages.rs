//! Addressable rows of a selected Scene. The ProjectSession owns all page
//! locations, dependency authorization and installation of a prepared root.
use crate::{PrefabProjectAdapter, SceneProjectAdapter};
use cell_3d::document::{
    PrefabDocument, SCENE_DOCUMENT_SCHEMA_VERSION, SceneBehaviorAttachment, SceneComponent,
    SceneComponentId, SceneDocument, SceneEntity, SceneEntityId,
};
use cell_project::{
    ProjectCommandError, ProjectDocumentPageChanges, ProjectDocumentPageGroup,
    ProjectDocumentPageSplice, ProjectDocumentPages, ProjectDomainAdapter,
    ProjectDomainAssetReference, ProjectDomainDeltaResult, ProjectDomainPreparationBudget,
    ProjectDomainProjection, ProjectDomainSchema, ProjectDomainWorkingState, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticQuery, SemanticSnapshot};
use db::{AssetId, AssetKind, ProjectId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, sync::Arc};

type Result<T> = std::result::Result<T, ProjectCommandError>;
const SHELL: u8 = 1;
const ENTITIES: u8 = 2;
const COMPONENTS: u8 = 3;
const ATTACHMENT: u8 = 4;
const GRAPH_INVENTORY: u8 = 5;
const GRAPH_ROLE_OFFSET: u8 = 4;
const UNKEYED: [u8; 16] = [0; 16];
const FORMAT: [u8; 4] = *b"CSCN";
const VERSION: u8 = 1;
const ROWS_PER_GROUP: usize = 32;
const TARGET_PAYLOAD: usize = 48 << 10;
const MAX_BODY: usize = crate::blueprint_incremental::spatial_working::MAX_BODY_BYTES;
const SCENE_EMBEDDED_LAYOUT: crate::embedded_blueprint_pages::EmbeddedPageLayout =
    crate::embedded_blueprint_pages::EmbeddedPageLayout {
        format: FORMAT,
        version: VERSION,
        attachment_role: ATTACHMENT,
        inventory_role: GRAPH_INVENTORY,
        graph_role_offset: GRAPH_ROLE_OFFSET,
        max_body: MAX_BODY,
    };
const OPERATIONS: &[&str] = &[
    "behavior.ensure",
    "behavior.event_handler_ensure",
    "behavior.local_reference_create",
    "blueprint.node_create",
    "blueprint.node_delete",
    "blueprint.nodes_delete",
    "blueprint.node_move",
    "blueprint.nodes_move",
    "blueprint.property_set",
    "blueprint.pin_connect",
    "blueprint.pin_disconnect",
    "scene.entity_create",
    "scene.prefab_instantiate",
    "scene.gaussian_instantiate",
    "scene.effect_instantiate",
    "scene.effect_add",
    "scene.effect_set",
    "scene.material_binding_set",
    "scene.entity_delete",
    "scene.entities_delete",
    "scene.entity_clone",
    "scene.entities_clone",
    "scene.entity_reparent",
    "scene.entities_reparent",
    "scene.entity_reorder",
    "scene.component_add",
    "scene.component_remove",
    "scene.component_property_set",
    "scene.ui_surface_add",
    "scene.ui_surface_set",
    "scene.parametric_mesh_create",
    "scene.parametric_mesh_set",
    "scene.curve_create",
    "scene.curve_set",
    "scene.curve_edit",
    "scene.light_create",
    "scene.light_set",
    "scene.area_light_create",
    "scene.area_light_set",
    "scene.camera_add",
    "scene.camera_create",
    "scene.controlled_camera_create",
    "scene.camera_set",
    "scene.camera_main_set",
    "scene.entity_rename",
    "scene.entity_active_set",
    "scene.entities_active_set",
    "scene.transform_set",
    "scene.transforms_set",
    "scene.section_plane_set",
];

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shell {
    name: String,
    roots: Vec<SceneEntityId>,
    main_camera: Option<SceneComponentId>,
    main_audio_listener: Option<SceneComponentId>,
}

pub(crate) struct Working {
    asset: AssetId,
    scene: SceneDocument,
    prefab: bool,
    references: Vec<ProjectDomainAssetReference>,
    encoded_upper: usize,
}

impl ProjectDomainWorkingState for Working {
    fn schema(&self) -> &str {
        if self.prefab {
            crate::blueprint_incremental::PREFAB_EMBEDDED_BLUEPRINT_SCHEMA
        } else {
            crate::blueprint_incremental::SCENE_EMBEDDED_BLUEPRINT_SCHEMA
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        (schema == self.schema()).then_some(&self.scene)
    }

    fn encoded_size_upper_bound(&self) -> usize {
        self.encoded_upper
    }

    fn encode(&self) -> Vec<u8> {
        if self.prefab {
            return PrefabProjectAdapter::new()
                .encode(&prefab_from_scene(self.scene.clone()).expect("validated Prefab root"))
                .expect("validated Prefab document");
        }
        serde_json::to_vec_pretty(&self.scene).expect("validated Scene document")
    }

    fn prepare_action(
        &self,
        _asset: AssetId,
        _revision: u64,
        _request: &SemanticActionRequest,
    ) -> Result<Option<cell_project::ProjectDomainDeltaResult>> {
        Ok(None)
    }

    fn transition(
        &self,
        _delta: &serde_json::Value,
        _reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        Err(unsupported(
            "paged Scene transitions require the document session",
        ))
    }

    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
}

pub(crate) fn schema(adapter: &SceneProjectAdapter) -> Result<ProjectDomainSchema> {
    let mut schema = adapter.operation_schema()?;
    schema
        .operations
        .retain(|op| OPERATIONS.contains(&op.action.operation.as_str()));
    Ok(schema)
}

pub(crate) fn can_query(asset: AssetId, root: &dyn ProjectDomainWorkingState) -> bool {
    working(asset, root).is_ok_and(|root| {
        root.scene
            .attachment
            .as_ref()
            .is_none_or(|a| a.inline_definition().is_some())
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn query(
    adapter: &dyn ProjectDomainAdapter,
    project: ProjectId,
    asset: AssetId,
    revision: u64,
    root: &dyn ProjectDomainWorkingState,
    query: &SemanticQuery,
    offset: usize,
    limit: usize,
    projection: Option<&ProjectDomainProjection>,
    budget_sink: &mut dyn ProjectDomainPreparationBudget,
) -> Result<Option<(SemanticSnapshot, usize)>> {
    let root = working(asset, root)?;
    if projection.is_some_and(|projection| projection.schema_only) {
        return Ok(Some((SemanticSnapshot::new(adapter.domain(), revision), 0)));
    }
    let source = root.encoded_size_upper_bound() as u64;
    budget_sink.reserve(source * 8, source * 6, source * 4)?;
    let mut snapshot = if root.prefab {
        adapter.query_snapshot_with_project(project, asset, &root.encode(), revision)?
    } else {
        SceneProjectAdapter::new().current_authoring_snapshot(
            project,
            asset,
            &root.scene,
            revision,
            false,
        )?
    };
    let profile = adapter.document_operation_schema()?;
    for node in &mut snapshot.nodes {
        node.affordances.retain(|action| {
            profile
                .operations
                .iter()
                .any(|entry| entry.action.operation == action.operation)
        });
    }
    cell_project::filter_domain_snapshot(&mut snapshot, query)?;
    let total = snapshot.nodes.len();
    snapshot.nodes = snapshot
        .nodes
        .into_iter()
        .skip(offset)
        .take(limit)
        .collect();
    Ok(Some((snapshot, total)))
}

pub(crate) fn encode(
    adapter: &SceneProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    bytes: &[u8],
) -> Result<ProjectDocumentPages> {
    require_scene(kind)?;
    if bytes.len() > MAX_BODY {
        return Err(budget("Scene document exceeds body limit"));
    }
    encode_scene(asset, &adapter.decode(bytes)?, &[])
}

fn encode_scene(
    asset: AssetId,
    scene: &SceneDocument,
    previous: &[ProjectDocumentPageGroup],
) -> Result<ProjectDocumentPages> {
    let shell = Shell {
        name: scene.name.clone(),
        roots: scene.roots.clone(),
        main_camera: scene.main_camera,
        main_audio_listener: scene.main_audio_listener,
    };
    let mut groups = vec![group(asset, SHELL, UNKEYED, UNKEYED, &shell)?];
    update_rows(
        asset,
        ENTITIES,
        scene.entities.values().collect(),
        |row| row.id.to_bytes(),
        previous,
        &mut groups,
    )?;
    update_rows(
        asset,
        COMPONENTS,
        scene.components.values().collect(),
        |row| row.id.to_bytes(),
        previous,
        &mut groups,
    )?;
    if let Some(attachment) = scene.attachment.clone() {
        let node_role = SCENE_EMBEDDED_LAYOUT.host_node_role();
        let previous_ends: Vec<[u8; 16]> = previous
            .iter()
            .filter(|g| g.role == node_role)
            .map(|g| g.last)
            .collect();
        groups.extend(crate::embedded_blueprint_pages::encode_attachment_groups(
            asset,
            SCENE_EMBEDDED_LAYOUT,
            attachment,
            &previous_ends,
        )?);
    }
    let pages = ProjectDocumentPages { groups };
    pages.validate_payload_extent(MAX_BODY)?;
    Ok(pages)
}

fn estimated_canonical_upper(pages: &ProjectDocumentPages) -> usize {
    let raw: usize = pages
        .groups
        .iter()
        .flat_map(|g| g.chunks.iter())
        .map(Vec::len)
        .sum();
    raw.saturating_mul(3).clamp(raw, MAX_BODY)
}

fn update_scene_attachment_pages(
    asset: AssetId,
    scene: &SceneDocument,
    pages: &ProjectDocumentPages,
) -> Result<ProjectDocumentPages> {
    let node_role = SCENE_EMBEDDED_LAYOUT.host_node_role();
    let previous_ends: Vec<[u8; 16]> = pages
        .groups
        .iter()
        .filter(|g| g.role == node_role)
        .map(|g| g.last)
        .collect();
    let host_end = pages
        .groups
        .partition_point(|g| g.role < ATTACHMENT);
    let mut groups = pages.groups[..host_end].to_vec();
    if let Some(attachment) = scene.attachment.clone() {
        groups.extend(crate::embedded_blueprint_pages::encode_attachment_groups(
            asset,
            SCENE_EMBEDDED_LAYOUT,
            attachment,
            &previous_ends,
        )?);
    }
    let updated = ProjectDocumentPages { groups };
    updated.validate_payload_extent(MAX_BODY)?;
    Ok(updated)
}

fn encode_scene_host_only_or_full(
    asset: AssetId,
    before: &SceneDocument,
    after: &SceneDocument,
    pages: &ProjectDocumentPages,
) -> Result<ProjectDocumentPages> {
    if before.attachment == after.attachment {
        let host_end = pages
            .groups
            .partition_point(|g| g.role < ATTACHMENT);
        let shell = Shell {
            name: after.name.clone(),
            roots: after.roots.clone(),
            main_camera: after.main_camera,
            main_audio_listener: after.main_audio_listener,
        };
        let mut groups = vec![group(asset, SHELL, UNKEYED, UNKEYED, &shell)?];
        update_rows(
            asset,
            ENTITIES,
            after.entities.values().collect(),
            |row| row.id.to_bytes(),
            &pages.groups[..host_end],
            &mut groups,
        )?;
        update_rows(
            asset,
            COMPONENTS,
            after.components.values().collect(),
            |row| row.id.to_bytes(),
            &pages.groups[..host_end],
            &mut groups,
        )?;
        groups.extend_from_slice(&pages.groups[host_end..]);
        let updated = ProjectDocumentPages { groups };
        updated.validate_payload_extent(MAX_BODY)?;
        return Ok(updated);
    }
    encode_scene(asset, after, &pages.groups)
}

fn try_fast_spatial_move(
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    root: &Working,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
) -> Result<Option<ProjectDocumentPageChanges>> {
    let Some(before_def) = root
        .scene
        .attachment
        .as_ref()
        .and_then(|a| a.inline_definition())
    else {
        return Ok(None);
    };
    let Some(fast) = crate::embedded_blueprint_pages::try_fast_definition_move(
        asset,
        revision,
        before_def,
        request,
    )?
    else {
        return Ok(None);
    };
    if fast.diff.changes.is_empty() {
        return Ok(Some(ProjectDocumentPageChanges {
            candidate: source.clone(),
            result: ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: fast.diff,
                reverse_diff: fast.reverse_diff,
            },
            splices: Vec::new(),
        }));
    }
    let mut scene = root.scene.clone();
    let Some(blueprint_definition::BehaviorSource::Inline { definition }) =
        scene.attachment.as_mut().map(|a| &mut a.source)
    else {
        unreachable!()
    };
    let graph = definition
        .graphs
        .iter_mut()
        .find(|g| g.id == fast.graph_id)
        .expect("verified move graph");
    for (node_id, pres) in fast.updates {
        graph.data.presentation.nodes.insert(node_id, pres);
    }
    let updated = update_scene_attachment_pages(asset, &scene, pages)?;
    let encoded_upper = estimated_canonical_upper(&updated);
    let splices = ProjectDocumentPageSplice::between(pages, updated);
    Ok(Some(ProjectDocumentPageChanges {
        candidate: Arc::new(Working {
            asset,
            scene,
            prefab: root.prefab,
            references: root.references.clone(),
            encoded_upper,
        }),
        result: ProjectDomainDeltaResult {
            delta: serde_json::Value::Null,
            diff: fast.diff,
            reverse_diff: fast.reverse_diff,
        },
        splices,
    }))
}

pub(crate) fn open(
    _adapter: &SceneProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    require_scene(kind)?;
    let scene = decode_scene(asset, pages)?;
    let encoded_upper = estimated_canonical_upper(pages);
    open_spatial(asset, scene, false, encoded_upper)
}

fn decode_scene(asset: AssetId, pages: &ProjectDocumentPages) -> Result<SceneDocument> {
    pages.validate_payload_extent(MAX_BODY)?;
    let (shell, rows) = pages
        .groups
        .split_first()
        .ok_or_else(|| invalid("Scene shell is missing"))?;
    let shell: Shell = unkeyed(asset, SHELL, shell)?;
    let mut entities = BTreeMap::new();
    let mut components = BTreeMap::new();
    let split = rows.partition_point(|page| page.role < ATTACHMENT);
    let (host_rows, attachment_rows) = rows.split_at(split);
    for page in host_rows {
        match page.role {
            ENTITIES => {
                let rows = decode_rows(asset, page, |row: &SceneEntity| row.id.to_bytes())?;
                entities.extend(rows.into_iter().map(|row| (row.id, row)));
            }
            COMPONENTS => {
                let rows = decode_rows(asset, page, |row: &SceneComponent| row.id.to_bytes())?;
                components.extend(rows.into_iter().map(|row| (row.id, row)));
            }
            _ => return Err(invalid("unknown Scene document page role")),
        }
    }
    let attachment: Option<SceneBehaviorAttachment> =
        crate::embedded_blueprint_pages::decode_attachment_groups(
            asset,
            SCENE_EMBEDDED_LAYOUT,
            attachment_rows,
        )?;
    let scene = SceneDocument {
        schema_id: "cell.scene".into(),
        schema_version: SCENE_DOCUMENT_SCHEMA_VERSION,
        name: shell.name,
        roots: shell.roots,
        entities,
        components,
        main_camera: shell.main_camera,
        main_audio_listener: shell.main_audio_listener,
        attachment,
    };
    Ok(scene)
}

fn open_spatial(
    asset: AssetId,
    scene: SceneDocument,
    prefab: bool,
    encoded_upper: usize,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    crate::behavior::validate_host(Some(asset), &scene, prefab)?;
    crate::effect_bindings::validate_local(asset, &scene, prefab)?;
    if encoded_upper > MAX_BODY {
        return Err(budget("canonical Scene document exceeds body limit"));
    }
    let references = crate::discovery::referenced_assets(&scene);
    Ok(Arc::new(Working {
        asset,
        scene,
        prefab,
        references,
        encoded_upper,
    }))
}

fn prefab_from_scene(scene: SceneDocument) -> Result<PrefabDocument> {
    let [root] = scene.roots.as_slice() else {
        return Err(invalid("Prefab must have a single original root"));
    };
    let prefab = PrefabDocument {
        schema_id: "cell.prefab".into(),
        schema_version: scene.schema_version,
        root: *root,
        scene,
    };
    prefab.validate().map_err(invalid)?;
    Ok(prefab)
}

pub(crate) fn encode_prefab(
    adapter: &PrefabProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    bytes: &[u8],
) -> Result<ProjectDocumentPages> {
    if *kind != AssetKind::Prefab || bytes.len() > MAX_BODY {
        return Err(invalid("invalid Prefab document kind or extent"));
    }
    encode_scene(asset, &adapter.decode(bytes)?.scene, &[])
}

pub(crate) fn open_prefab(
    _adapter: &PrefabProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    if *kind != AssetKind::Prefab {
        return Err(invalid("selected document is not a Prefab"));
    }
    let prefab = prefab_from_scene(decode_scene(asset, pages)?)?;
    let len = estimated_canonical_upper(pages);
    open_spatial(asset, prefab.scene, true, len)
}

pub(crate) fn prefab_schema(adapter: &PrefabProjectAdapter) -> Result<ProjectDomainSchema> {
    let mut schema = adapter.operation_schema()?;
    schema.operations.retain(|op| {
        let name = op.action.operation.as_str();
        name.starts_with("blueprint.")
            || name.starts_with("behavior.")
                && !matches!(name, "behavior.extract_shared" | "behavior.source_set")
            || name.strip_prefix("prefab.").is_some_and(|suffix| {
                OPERATIONS
                    .iter()
                    .any(|scene| scene.strip_prefix("scene.") == Some(suffix))
            })
    });
    Ok(schema)
}

pub(crate) fn prepare_prefab(
    adapter: &PrefabProjectAdapter,
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
) -> Result<ProjectDocumentPageChanges> {
    let root = working(asset, source.as_ref())?;
    if !root.prefab || !can_query(asset, source.as_ref()) {
        return Err(unsupported("Prefab requires source-dependent authoring"));
    }
    let op = request.operation.as_str();
    if matches!(op, "blueprint.node_move" | "blueprint.nodes_move")
        && let Some(fast) = try_fast_spatial_move(asset, revision, source, root, pages, request)?
    {
        return Ok(fast);
    }
    let before_prefab = prefab_from_scene(root.scene.clone())?;
    let (prefab, diff, reverse_diff) =
        adapter.apply_action_to_prefab(asset, &before_prefab, revision, request)?;
    let edited = if op.starts_with("blueprint.") || op.starts_with("behavior.") {
        update_scene_attachment_pages(asset, &prefab.scene, pages)?
    } else {
        encode_scene_host_only_or_full(asset, &root.scene, &prefab.scene, pages)?
    };
    let encoded_upper = estimated_canonical_upper(&edited);
    let splices = ProjectDocumentPageSplice::between(pages, edited);
    let result = ProjectDomainDeltaResult {
        delta: serde_json::Value::Null,
        diff,
        reverse_diff,
    };
    let candidate = if splices.is_empty() {
        source.clone()
    } else {
        open_spatial(asset, prefab.scene, true, encoded_upper)?
    };
    Ok(ProjectDocumentPageChanges {
        candidate,
        splices,
        result,
    })
}

pub(crate) fn prepare(
    adapter: &SceneProjectAdapter,
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
) -> Result<ProjectDocumentPageChanges> {
    if !OPERATIONS.contains(&request.operation.as_str()) || !can_query(asset, source.as_ref()) {
        return Err(unsupported(
            "operation requires an unavailable paged Scene producer or source",
        ));
    }
    let root = working(asset, source.as_ref())?;
    let op = request.operation.as_str();
    if matches!(op, "blueprint.node_move" | "blueprint.nodes_move")
        && let Some(fast) = try_fast_spatial_move(asset, revision, source, root, pages, request)?
    {
        return Ok(fast);
    }
    let mut scene = root.scene.clone();
    adapter.edit_document_for_owner_with_sources(
        asset,
        &mut scene,
        revision,
        request,
        false,
        &Default::default(),
    )?;
    let references = crate::discovery::referenced_assets(&scene);
    // Placement and binding edits add typed asset references. ProjectSession checks each target
    // against the selected directory and binds its view permission to the transaction.
    if !matches!(
        request.operation.as_str(),
        "scene.prefab_instantiate"
            | "scene.gaussian_instantiate"
            | "scene.effect_instantiate"
            | "scene.effect_add"
            | "scene.effect_set"
            | "scene.material_binding_set"
            | "scene.ui_surface_add"
            | "scene.ui_surface_set"
    ) && references
        .iter()
        .any(|reference| !root.references.contains(reference))
    {
        return Err(unsupported(
            "adding Scene resource references requires authorized source descriptors",
        ));
    }
    let edited = if op.starts_with("blueprint.") || op.starts_with("behavior.") {
        update_scene_attachment_pages(asset, &scene, pages)?
    } else {
        encode_scene_host_only_or_full(asset, &root.scene, &scene, pages)?
    };
    let encoded_upper = estimated_canonical_upper(&edited);
    if encoded_upper > MAX_BODY {
        return Err(budget("canonical Scene document exceeds body limit"));
    }
    let splices = ProjectDocumentPageSplice::between(pages, edited);
    let before =
        adapter.snapshot_for_owner_with_source(asset, revision, &root.scene, false, None)?;
    let unchanged = splices.is_empty();
    let next_revision = if unchanged {
        revision
    } else {
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("Scene revision exhausted"))?
    };
    let after =
        adapter.snapshot_for_owner_with_source(asset, next_revision, &scene, false, None)?;
    let diff = cell_semantics::diff_complete_snapshots(&before, &after).map_err(invalid)?;
    let reverse_diff = cell_semantics::diff_complete_snapshots(&after, &before).map_err(invalid)?;
    let result = ProjectDomainDeltaResult {
        delta: serde_json::json!({"schema_id":"cell.scene.page_effect", "schema_version":1, "asset":asset, "request":request}),
        diff,
        reverse_diff,
    };
    if unchanged {
        if !result.diff.changes.is_empty() || !result.reverse_diff.changes.is_empty() {
            return Err(invalid(
                "unchanged Scene page has nonempty semantic changes",
            ));
        }
        return Ok(ProjectDocumentPageChanges {
            candidate: source.clone(),
            result,
            splices: Vec::new(),
        });
    }
    Ok(ProjectDocumentPageChanges {
        candidate: Arc::new(Working {
            asset,
            scene,
            prefab: false,
            references,
            encoded_upper,
        }),
        result,
        splices,
    })
}

fn working(asset: AssetId, root: &dyn ProjectDomainWorkingState) -> Result<&Working> {
    root.as_any()
        .and_then(|root| root.downcast_ref::<Working>())
        .filter(|root| root.asset == asset)
        .ok_or_else(|| invalid("selected Scene working identity differs"))
}

fn update_rows<'a, T: Serialize>(
    asset: AssetId,
    role: u8,
    rows: Vec<&'a T>,
    key: impl Fn(&T) -> [u8; 16],
    previous: &[ProjectDocumentPageGroup],
    groups: &mut Vec<ProjectDocumentPageGroup>,
) -> Result<()> {
    // Keep existing row ranges as boundaries. Insertions and deletions only
    // change the group owning that range even when they change the first key.
    let mut earlier = previous.iter().filter(|page| page.role == role).peekable();
    let mut remaining = rows.as_slice();
    while let Some(page) = earlier.next() {
        if earlier.peek().is_none() {
            break;
        }
        let count = remaining.partition_point(|row| key(row) <= page.last);
        let (range, rest) = remaining.split_at(count);
        encode_rows(asset, role, range.iter().copied(), &key, groups)?;
        remaining = rest;
    }
    encode_rows(asset, role, remaining.iter().copied(), key, groups)
}

fn encode_rows<'a, T: Serialize + 'a>(
    asset: AssetId,
    role: u8,
    rows: impl Iterator<Item = &'a T>,
    key: impl Fn(&T) -> [u8; 16],
    groups: &mut Vec<ProjectDocumentPageGroup>,
) -> Result<()> {
    let mut pending: Vec<&T> = Vec::new();
    let mut bytes = 2;
    for row in rows {
        let size = serde_json::to_vec(row).map_err(invalid)?.len() + 1;
        if !pending.is_empty() && (pending.len() == ROWS_PER_GROUP || bytes + size > TARGET_PAYLOAD)
        {
            groups.push(group(
                asset,
                role,
                key(pending[0]),
                key(pending[pending.len() - 1]),
                &pending,
            )?);
            pending.clear();
            bytes = 2;
        }
        bytes += size;
        pending.push(row);
    }
    if !pending.is_empty() {
        groups.push(group(
            asset,
            role,
            key(pending[0]),
            key(pending[pending.len() - 1]),
            &pending,
        )?);
    }
    Ok(())
}

fn decode_rows<T: DeserializeOwned + Serialize>(
    asset: AssetId,
    group: &ProjectDocumentPageGroup,
    key: impl Fn(&T) -> [u8; 16],
) -> Result<Vec<T>> {
    let rows: Vec<T> = decode_group(asset, group)?;
    if rows.is_empty()
        || rows.len() > ROWS_PER_GROUP
        || rows.first().map(&key) != Some(group.first)
        || rows.last().map(&key) != Some(group.last)
        || rows.windows(2).any(|pair| key(&pair[0]) >= key(&pair[1]))
    {
        return Err(invalid("Scene page keys differ from its ordered rows"));
    }
    Ok(rows)
}

fn group(
    asset: AssetId,
    role: u8,
    first: [u8; 16],
    last: [u8; 16],
    value: &impl Serialize,
) -> Result<ProjectDocumentPageGroup> {
    let payload = serde_json::to_vec(value).map_err(invalid)?;
    ProjectDocumentPageGroup::encode_payload(
        asset,
        FORMAT,
        VERSION,
        (role, first, last),
        &payload,
        MAX_BODY,
    )
}

fn unkeyed<T: DeserializeOwned + Serialize>(
    asset: AssetId,
    role: u8,
    page: &ProjectDocumentPageGroup,
) -> Result<T> {
    if (page.role, page.first, page.last) != (role, UNKEYED, UNKEYED) {
        return Err(invalid("invalid unkeyed Scene page group"));
    }
    decode_group(asset, page)
}

fn decode_group<T: DeserializeOwned + Serialize>(
    asset: AssetId,
    group: &ProjectDocumentPageGroup,
) -> Result<T> {
    let payload = group.decode_payload(asset, FORMAT, VERSION, MAX_BODY)?;
    let value = serde_json::from_slice(&payload).map_err(invalid)?;
    if serde_json::to_vec(&value).map_err(invalid)? != payload.as_ref() {
        return Err(invalid("Scene page payload is not canonical"));
    }
    Ok(value)
}

fn require_scene(kind: &AssetKind) -> Result<()> {
    if *kind != AssetKind::Scene {
        return Err(unsupported("Scene author pages require a Scene asset"));
    }
    Ok(())
}

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

fn budget(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}

fn invalid(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}
