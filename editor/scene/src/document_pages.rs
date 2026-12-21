//! Addressable rows of a selected Scene. The ProjectSession owns all page
//! locations, dependency authorization and installation of a prepared root.
use crate::embedded_blueprint_pages::Document;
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
    "behavior.graph_actions",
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
    scene: Document<SceneDocument>,
    prefab: bool,
    references: Arc<[ProjectDomainAssetReference]>,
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
        if schema == blueprint_editor::BlueprintWorkingDefinition::COMPONENT_SCHEMA {
            return self.scene.definition_index();
        }
        (schema == self.schema()).then(|| self.scene.component() as &dyn std::any::Any)
    }

    fn encoded_size_upper_bound(&self) -> usize {
        self.encoded_upper
    }

    fn encode(&self) -> Vec<u8> {
        if self.prefab {
            return PrefabProjectAdapter::new()
                .encode(
                    &prefab_from_scene(self.scene.current().into_owned())
                        .expect("validated Prefab root"),
                )
                .expect("validated Prefab document");
        }
        serde_json::to_vec_pretty(self.scene.current().as_ref()).expect("validated Scene document")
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
            .base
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
            &root.scene.current(),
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
    encode_scene(asset, &adapter.decode(bytes)?, None)
}

fn encode_scene(
    asset: AssetId,
    scene: &SceneDocument,
    prior: Option<(&SceneDocument, &ProjectDocumentPages)>,
) -> Result<ProjectDocumentPages> {
    encode_scene_with_forced(asset, scene, prior, None, None)
}

fn encode_scene_with_forced(
    asset: AssetId,
    scene: &SceneDocument,
    prior: Option<(&SceneDocument, &ProjectDocumentPages)>,
    forced_entities: Option<&std::collections::BTreeSet<SceneEntityId>>,
    forced_components: Option<&std::collections::BTreeSet<SceneComponentId>>,
) -> Result<ProjectDocumentPages> {
    let previous = prior.map_or(&[][..], |(_, pages)| pages.groups.as_slice());
    let shell_group = if let Some((before, pages)) = prior
        && let Some(prev_shell) = pages.groups.first()
        && prev_shell.role == SHELL
        && before.name == scene.name
        && before.roots == scene.roots
        && before.main_camera == scene.main_camera
        && before.main_audio_listener == scene.main_audio_listener
    {
        prev_shell.clone()
    } else {
        let shell = Shell {
            name: scene.name.clone(),
            roots: scene.roots.clone(),
            main_camera: scene.main_camera,
            main_audio_listener: scene.main_audio_listener,
        };
        group(asset, SHELL, UNKEYED, UNKEYED, &shell)?
    };
    let mut groups = vec![shell_group];
    let after_entities: Vec<_> = scene.entities.values().collect();
    if let Some((before, _)) = prior {
        let before_entities: Vec<_> = before.entities.values().collect();
        update_rows_incremental(
            asset,
            ENTITIES,
            &before_entities,
            &after_entities,
            |row| row.id.to_bytes(),
            |row| forced_entities.is_some_and(|set| set.contains(&row.id)),
            previous,
            &mut groups,
        )?;
    } else {
        update_rows(
            asset,
            ENTITIES,
            after_entities,
            |row| row.id.to_bytes(),
            previous,
            &mut groups,
        )?;
    }
    let after_components: Vec<_> = scene.components.values().collect();
    if let Some((before, _)) = prior {
        let before_components: Vec<_> = before.components.values().collect();
        update_rows_incremental(
            asset,
            COMPONENTS,
            &before_components,
            &after_components,
            |row| row.id.to_bytes(),
            |row| forced_components.is_some_and(|set| set.contains(&row.id)),
            previous,
            &mut groups,
        )?;
    } else {
        update_rows(
            asset,
            COMPONENTS,
            after_components,
            |row| row.id.to_bytes(),
            previous,
            &mut groups,
        )?;
    }
    let host_end = previous.partition_point(|page| page.role < ATTACHMENT);
    let prior_attachment = prior.and_then(|(before, _)| before.attachment.as_ref());
    if prior_attachment == scene.attachment.as_ref() {
        groups.extend_from_slice(&previous[host_end..]);
    } else {
        groups.extend(crate::embedded_blueprint_pages::update_attachment_groups(
            asset,
            SCENE_EMBEDDED_LAYOUT,
            prior_attachment,
            scene.attachment.as_ref(),
            &previous[host_end..],
        )?);
    }
    let pages = ProjectDocumentPages { groups };
    pages.validate_payload_extent(MAX_BODY)?;
    Ok(pages)
}

fn update_scene_attachment_pages(
    asset: AssetId,
    before: &SceneDocument,
    after: &SceneDocument,
    pages: &ProjectDocumentPages,
) -> Result<ProjectDocumentPages> {
    let host_end = pages.groups.partition_point(|g| g.role < ATTACHMENT);
    let mut groups = pages.groups[..host_end].to_vec();
    groups.extend(crate::embedded_blueprint_pages::update_attachment_groups(
        asset,
        SCENE_EMBEDDED_LAYOUT,
        before.attachment.as_ref(),
        after.attachment.as_ref(),
        &pages.groups[host_end..],
    )?);
    let updated = ProjectDocumentPages { groups };
    updated.validate_payload_extent(MAX_BODY)?;
    Ok(updated)
}

fn try_spatial_graph_edit(
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    root: &Working,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
) -> Result<Option<ProjectDocumentPageChanges>> {
    root.scene.prepare_edit(
        asset,
        SCENE_EMBEDDED_LAYOUT,
        revision,
        root.encoded_upper,
        pages,
        request,
        source,
        if root.prefab { 2 } else { 0 },
        &crate::behavior::SceneBehaviorHost {
            asset: Some(asset),
            scene: &root.scene.base,
            is_prefab: root.prefab,
        },
        |scene, encoded_upper| {
            Arc::new(Working {
                asset,
                scene,
                prefab: root.prefab,
                references: root.references.clone(),
                encoded_upper,
            })
        },
    )
}

pub(crate) fn open(
    adapter: &SceneProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    require_scene(kind)?;
    let scene = decode_scene(asset, pages)?;
    let encoded_upper = adapter.encode(&scene)?.len();
    open_spatial(&adapter.environment, asset, scene, false, encoded_upper)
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
    environment: &blueprint_editor::BlueprintDefinitionEnvironment,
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
        scene: Document::new(asset, scene, environment),
        prefab,
        references: references.into(),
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
    encode_scene(asset, &adapter.decode(bytes)?.scene, None)
}

pub(crate) fn open_prefab(
    adapter: &PrefabProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    if *kind != AssetKind::Prefab {
        return Err(invalid("selected document is not a Prefab"));
    }
    let prefab = prefab_from_scene(decode_scene(asset, pages)?)?;
    let len = adapter.encode(&prefab)?.len();
    open_spatial(&adapter.environment, asset, prefab.scene, true, len)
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
    if (op.starts_with("blueprint.") || op == "behavior.graph_actions")
        && let Some(fast) = try_spatial_graph_edit(asset, revision, source, root, pages, request)?
    {
        return Ok(fast);
    }
    let before_prefab = prefab_from_scene(root.scene.current().into_owned())?;
    let (forced_entities, forced_components) =
        extract_forced_targets(&before_prefab.scene, request);
    let (prefab, diff, reverse_diff) =
        adapter.apply_action_to_prefab(asset, &before_prefab, revision, request)?;
    let edited = if op.starts_with("blueprint.") || op.starts_with("behavior.") {
        update_scene_attachment_pages(asset, &before_prefab.scene, &prefab.scene, pages)?
    } else {
        encode_scene_with_forced(
            asset,
            &prefab.scene,
            Some((&before_prefab.scene, pages)),
            Some(&forced_entities),
            Some(&forced_components),
        )?
    };
    let estimated = estimate_encoded_upper(
        root.encoded_upper,
        &before_prefab.scene,
        &prefab.scene,
        &forced_entities,
        &forced_components,
    )?;
    let encoded_upper = if estimated > MAX_BODY.saturating_sub(64 * 1024) {
        adapter.encode(&prefab)?.len()
    } else {
        estimated
    };
    let splices = ProjectDocumentPageSplice::between(pages, edited);
    let result = ProjectDomainDeltaResult {
        delta: serde_json::Value::Null,
        diff,
        reverse_diff,
    };
    let candidate = if splices.is_empty() {
        source.clone()
    } else {
        open_spatial(
            &adapter.environment,
            asset,
            prefab.scene,
            true,
            encoded_upper,
        )?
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
    if (op.starts_with("blueprint.") || op == "behavior.graph_actions")
        && let Some(fast) = try_spatial_graph_edit(asset, revision, source, root, pages, request)?
    {
        return Ok(fast);
    }
    let before_scene = root.scene.current();
    let (forced_entities, forced_components) = extract_forced_targets(&before_scene, request);
    let mut scene = (*before_scene).clone();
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
        update_scene_attachment_pages(asset, &before_scene, &scene, pages)?
    } else {
        encode_scene_with_forced(
            asset,
            &scene,
            Some((&before_scene, pages)),
            Some(&forced_entities),
            Some(&forced_components),
        )?
    };
    let estimated = estimate_encoded_upper(
        root.encoded_upper,
        &before_scene,
        &scene,
        &forced_entities,
        &forced_components,
    )?;
    let encoded_upper = if estimated > MAX_BODY.saturating_sub(64 * 1024) {
        adapter.encode(&scene)?.len()
    } else {
        estimated
    };
    if encoded_upper > MAX_BODY {
        return Err(budget("canonical Scene document exceeds body limit"));
    }
    let splices = ProjectDocumentPageSplice::between(pages, edited);
    let unchanged = splices.is_empty();
    let next_revision = if unchanged {
        revision
    } else {
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("Scene revision exhausted"))?
    };
    let (diff, reverse_diff) = if before_scene.attachment == scene.attachment {
        adapter.diff_changed_host_rows(
            asset,
            revision,
            next_revision,
            &before_scene,
            &scene,
            &forced_entities,
            &forced_components,
        )?
    } else {
        let before =
            adapter.snapshot_for_owner_with_source(asset, revision, &before_scene, false, None)?;
        let after =
            adapter.snapshot_for_owner_with_source(asset, next_revision, &scene, false, None)?;
        (
            cell_semantics::diff_complete_snapshots(&before, &after).map_err(invalid)?,
            cell_semantics::diff_complete_snapshots(&after, &before).map_err(invalid)?,
        )
    };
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
            scene: Document::new(asset, scene, &adapter.environment),
            prefab: false,
            references: references.into(),
            encoded_upper,
        }),
        result,
        splices,
    })
}

pub fn project_working_scene(
    asset: AssetId,
    root: &dyn ProjectDomainWorkingState,
) -> Option<std::borrow::Cow<'_, SceneDocument>> {
    working(asset, root).ok().map(|root| root.scene.current())
}

pub fn project_working_references(
    asset: AssetId,
    root: &dyn ProjectDomainWorkingState,
) -> Option<&[ProjectDomainAssetReference]> {
    working(asset, root).ok().map(|root| root.references.as_ref())
}

fn working(asset: AssetId, root: &dyn ProjectDomainWorkingState) -> Result<&Working> {
    root.as_any()
        .and_then(|root| root.downcast_ref::<Working>())
        .filter(|root| root.asset == asset)
        .ok_or_else(|| invalid("selected Scene working identity differs"))
}

fn extract_forced_targets(
    before: &SceneDocument,
    request: &SemanticActionRequest,
) -> (
    std::collections::BTreeSet<SceneEntityId>,
    std::collections::BTreeSet<SceneComponentId>,
) {
    let mut entities = std::collections::BTreeSet::new();
    let mut components = std::collections::BTreeSet::new();
    if let cell_semantics::SemanticIdentity::DocumentPath { path, .. } = &request.target.identity {
        let kind = request.target.kind.as_str();
        if matches!(kind, "scene.entity" | "prefab.entity") {
            if let Some(id_str) = path
                .as_str()
                .strip_prefix("scene/entity/")
                .or_else(|| path.as_str().strip_prefix("prefab/entity/"))
                && let Ok(eid) = id_str.parse::<SceneEntityId>()
            {
                entities.insert(eid);
                if let Some(entity) = before.entities.get(&eid) {
                    components.extend(entity.components.iter().copied());
                }
            }
        } else if matches!(kind, "scene.component" | "prefab.component")
            && let Some((_, id_str)) = path.as_str().rsplit_once("/component/")
            && let Ok(cid) = id_str.parse::<SceneComponentId>()
        {
            components.insert(cid);
        }
    }
    if matches!(
        request.operation.as_str(),
        "scene.transforms_set" | "prefab.transforms_set"
    ) && let Some(cell_semantics::SemanticValue::Text(raw)) = request
        .arguments
        .get(&cell_semantics::SemanticName::new("scene.transforms").unwrap())
        .or_else(|| {
            request
                .arguments
                .get(&cell_semantics::SemanticName::new("prefab.transforms").unwrap())
        })
        && let Ok(items) = serde_json::from_str::<Vec<(SceneEntityId, serde_json::Value)>>(raw)
    {
        for (eid, _) in items {
            entities.insert(eid);
            if let Some(entity) = before.entities.get(&eid) {
                components.extend(entity.components.iter().copied());
            }
        }
    }
    (entities, components)
}

fn estimate_encoded_upper(
    prior_upper: usize,
    before: &SceneDocument,
    after: &SceneDocument,
    forced_entities: &std::collections::BTreeSet<SceneEntityId>,
    forced_components: &std::collections::BTreeSet<SceneComponentId>,
) -> Result<usize> {
    let mut added: usize = 0;
    let mut removed: usize = 0;
    if before.name != after.name
        || before.roots != after.roots
        || before.main_camera != after.main_camera
        || before.main_audio_listener != after.main_audio_listener
    {
        let b = serde_json::to_vec_pretty(&(
            &before.name,
            &before.roots,
            &before.main_camera,
            &before.main_audio_listener,
        ))
        .map_err(invalid)?
        .len();
        let a = serde_json::to_vec_pretty(&(
            &after.name,
            &after.roots,
            &after.main_camera,
            &after.main_audio_listener,
        ))
        .map_err(invalid)?
        .len();
        added = added.saturating_add(a);
        removed = removed.saturating_add(b);
    }
    for (id, b) in &before.entities {
        match after.entities.get(id) {
            Some(a) if b == a && !forced_entities.contains(id) => {}
            Some(a) => {
                removed = removed.saturating_add(serde_json::to_vec_pretty(b).map_err(invalid)?.len());
                added = added.saturating_add(serde_json::to_vec_pretty(a).map_err(invalid)?.len());
            }
            None => {
                removed = removed.saturating_add(serde_json::to_vec_pretty(b).map_err(invalid)?.len());
            }
        }
    }
    for (id, a) in &after.entities {
        if !before.entities.contains_key(id) {
            added = added.saturating_add(serde_json::to_vec_pretty(a).map_err(invalid)?.len() + 48);
        }
    }
    for (id, b) in &before.components {
        match after.components.get(id) {
            Some(a) if b == a && !forced_components.contains(id) => {}
            Some(a) => {
                removed = removed.saturating_add(serde_json::to_vec_pretty(b).map_err(invalid)?.len());
                added = added.saturating_add(serde_json::to_vec_pretty(a).map_err(invalid)?.len());
            }
            None => {
                removed = removed.saturating_add(serde_json::to_vec_pretty(b).map_err(invalid)?.len());
            }
        }
    }
    for (id, a) in &after.components {
        if !before.components.contains_key(id) {
            added = added.saturating_add(serde_json::to_vec_pretty(a).map_err(invalid)?.len() + 48);
        }
    }
    if before.attachment != after.attachment {
        removed = removed.saturating_add(
            serde_json::to_vec_pretty(&before.attachment)
                .map_err(invalid)?
                .len(),
        );
        added = added.saturating_add(
            serde_json::to_vec_pretty(&after.attachment)
                .map_err(invalid)?
                .len(),
        );
    }
    Ok(prior_upper.saturating_add(added).saturating_sub(removed).saturating_add(64))
}

fn rows_slice_unchanged<T: Serialize + PartialEq>(
    before: &[&T],
    after: &[&T],
    is_forced: &impl Fn(&T) -> bool,
) -> Result<bool> {
    if before.len() != after.len() {
        return Ok(false);
    }
    for (b, a) in before.iter().zip(after.iter()) {
        if *b != *a {
            return Ok(false);
        }
        if is_forced(a)
            && serde_json::to_vec(b).map_err(invalid)? != serde_json::to_vec(a).map_err(invalid)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn update_rows_incremental<'a, T: Serialize + PartialEq>(
    asset: AssetId,
    role: u8,
    before_rows: &[&'a T],
    after_rows: &[&'a T],
    key: impl Fn(&T) -> [u8; 16],
    is_forced: impl Fn(&T) -> bool,
    previous: &[ProjectDocumentPageGroup],
    groups: &mut Vec<ProjectDocumentPageGroup>,
) -> Result<()> {
    let mut earlier = previous.iter().filter(|page| page.role == role).peekable();
    let mut before_rem = before_rows;
    let mut after_rem = after_rows;
    let mut last_page = None;
    while let Some(page) = earlier.next() {
        if earlier.peek().is_none() {
            last_page = Some(page);
            break;
        }
        let b_count = before_rem.partition_point(|row| key(row) <= page.last);
        let a_count = after_rem.partition_point(|row| key(row) <= page.last);
        let (b_range, b_rest) = before_rem.split_at(b_count);
        let (a_range, a_rest) = after_rem.split_at(a_count);
        if !a_range.is_empty() && rows_slice_unchanged(b_range, a_range, &is_forced)? {
            groups.push(page.clone());
        } else {
            encode_rows(asset, role, a_range.iter().copied(), &key, groups)?;
        }
        before_rem = b_rest;
        after_rem = a_rest;
    }
    if let Some(page) = last_page
        && !after_rem.is_empty()
        && rows_slice_unchanged(before_rem, after_rem, &is_forced)?
    {
        groups.push(page.clone());
        return Ok(());
    }
    encode_rows(asset, role, after_rem.iter().copied(), key, groups)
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

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_semantics::SemanticValue;

    #[test]
    fn incremental_scene_edit_reuses_untouched_pages_and_matches_full_diff() {
        let mut ids = SequenceIdGenerator::new(77);
        let asset: AssetId = ids.generate();
        let adapter = SceneProjectAdapter::new();
        let mut scene = SceneDocument::new("LargeScene");
        let mut entity_ids = Vec::new();
        for i in 0..40 {
            let eid = scene
                .create_entity(&mut ids, None, format!("Entity_{i:02}"))
                .unwrap();
            entity_ids.push(eid);
        }
        let target_entity = entity_ids[0];
        let bytes = adapter.encode(&scene).unwrap();
        let pages = encode(&adapter, asset, &AssetKind::Scene, &bytes).unwrap();
        assert!(
            pages.groups.iter().filter(|g| g.role == ENTITIES).count() >= 2,
            "expected multiple entity page groups"
        );
        assert!(
            pages.groups.iter().filter(|g| g.role == COMPONENTS).count() >= 2,
            "expected multiple component page groups"
        );
        let working = open(&adapter, asset, &AssetKind::Scene, &pages).unwrap();

        // 1. 重命名单个实体：只应替换 1 个实体页，壳页与其余实体/组件页完全复用，且局部语义差分与全量差分完全一致。
        let rename_req = SemanticActionRequest {
            request_id: ids.generate(),
            target: crate::entity_ref(asset, target_entity),
            operation: "scene.entity_rename".parse().unwrap(),
            arguments: BTreeMap::from([(
                "scene.name".parse().unwrap(),
                SemanticValue::Text("Renamed_00".into()),
            )]),
            expected_revision: Some(0),
            dry_run: false,
        };
        let changes = prepare(&adapter, asset, 0, &working, &pages, &rename_req).unwrap();
        assert_eq!(
            changes.splices.len(),
            1,
            "only one entity page group should be spliced on single-entity rename"
        );
        let after_scene = project_working_scene(asset, changes.candidate.as_ref())
            .unwrap()
            .into_owned();
        let full_before = adapter
            .snapshot_for_owner_with_source(asset, 0, &scene, false, None)
            .unwrap();
        let full_after = adapter
            .snapshot_for_owner_with_source(asset, 1, &after_scene, false, None)
            .unwrap();
        let expected_diff =
            cell_semantics::diff_complete_snapshots(&full_before, &full_after).unwrap();
        let expected_reverse =
            cell_semantics::diff_complete_snapshots(&full_after, &full_before).unwrap();
        assert_eq!(changes.result.diff, expected_diff);
        assert_eq!(changes.result.reverse_diff, expected_reverse);

        // 2. 写入 -0.0 变换：符号位变化必须被 forced_components 捕获，触发对应组件页更新且局部差分与全量差分一致。
        let updated_pages = encode_scene(asset, &after_scene, Some((&scene, &pages))).unwrap();
        let neg_zero_req = SemanticActionRequest {
            request_id: ids.generate(),
            target: crate::entity_ref(asset, target_entity),
            operation: "scene.transform_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "scene.translation_x".parse().unwrap(),
                    SemanticValue::Number(-0.0),
                ),
                (
                    "scene.translation_y".parse().unwrap(),
                    SemanticValue::Number(0.0),
                ),
                (
                    "scene.translation_z".parse().unwrap(),
                    SemanticValue::Number(0.0),
                ),
                (
                    "scene.rotation_x".parse().unwrap(),
                    SemanticValue::Number(0.0),
                ),
                (
                    "scene.rotation_y".parse().unwrap(),
                    SemanticValue::Number(0.0),
                ),
                (
                    "scene.rotation_z".parse().unwrap(),
                    SemanticValue::Number(0.0),
                ),
                (
                    "scene.rotation_w".parse().unwrap(),
                    SemanticValue::Number(1.0),
                ),
                ("scene.scale_x".parse().unwrap(), SemanticValue::Number(1.0)),
                ("scene.scale_y".parse().unwrap(), SemanticValue::Number(1.0)),
                ("scene.scale_z".parse().unwrap(), SemanticValue::Number(1.0)),
            ]),
            expected_revision: Some(1),
            dry_run: false,
        };
        let neg_changes = prepare(
            &adapter,
            asset,
            1,
            &changes.candidate,
            &updated_pages,
            &neg_zero_req,
        )
        .unwrap();
        assert_eq!(
            neg_changes.splices.len(),
            1,
            "negative-zero transform edit must splice its component page group"
        );
        let after_neg_scene = project_working_scene(asset, neg_changes.candidate.as_ref())
            .unwrap()
            .into_owned();
        let full_after_neg = adapter
            .snapshot_for_owner_with_source(asset, 2, &after_neg_scene, false, None)
            .unwrap();
        assert_eq!(
            neg_changes.result.diff,
            cell_semantics::diff_complete_snapshots(&full_after, &full_after_neg).unwrap()
        );
        assert_eq!(
            neg_changes.result.reverse_diff,
            cell_semantics::diff_complete_snapshots(&full_after_neg, &full_after).unwrap()
        );
    }
}
