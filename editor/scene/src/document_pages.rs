//! Addressable rows of a selected Scene. The ProjectSession owns all page
//! locations, dependency authorization and installation of a prepared root.
use crate::SceneProjectAdapter;
use cell_3d::document::{
    SCENE_DOCUMENT_SCHEMA_VERSION, SceneBehaviorAttachment, SceneComponent, SceneComponentId,
    SceneDocument, SceneEntity, SceneEntityId,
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
const UNKEYED: [u8; 16] = [0; 16];
const FORMAT: [u8; 4] = *b"CSCN";
const VERSION: u8 = 1;
const ROWS_PER_GROUP: usize = 32;
const TARGET_PAYLOAD: usize = 48 << 10;
const MAX_BODY: usize = crate::blueprint_incremental::spatial_working::MAX_BODY_BYTES;
const OPERATIONS: &[&str] = &[
    "scene.entity_rename",
    "scene.entity_active_set",
    "scene.transform_set",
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
    references: Vec<ProjectDomainAssetReference>,
    encoded_upper: usize,
}

impl ProjectDomainWorkingState for Working {
    fn schema(&self) -> &str {
        crate::blueprint_incremental::SCENE_EMBEDDED_BLUEPRINT_SCHEMA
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
    adapter: &SceneProjectAdapter,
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
    let mut snapshot =
        adapter.current_authoring_snapshot(project, asset, &root.scene, revision, false)?;
    let profile = schema(adapter)?;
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
    let source = adapter.decode(bytes)?;
    let shell = Shell {
        name: source.name,
        roots: source.roots,
        main_camera: source.main_camera,
        main_audio_listener: source.main_audio_listener,
    };
    let mut groups = vec![group(asset, SHELL, UNKEYED, UNKEYED, &shell)?];
    encode_rows(
        asset,
        ENTITIES,
        source.entities.values(),
        |row| row.id.to_bytes(),
        &mut groups,
    )?;
    encode_rows(
        asset,
        COMPONENTS,
        source.components.values(),
        |row| row.id.to_bytes(),
        &mut groups,
    )?;
    if let Some(attachment) = source.attachment {
        groups.push(group(asset, ATTACHMENT, UNKEYED, UNKEYED, &attachment)?);
    }
    let pages = ProjectDocumentPages { groups };
    pages.validate_payload_extent(MAX_BODY)?;
    Ok(pages)
}

pub(crate) fn open(
    adapter: &SceneProjectAdapter,
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    require_scene(kind)?;
    pages.validate_payload_extent(MAX_BODY)?;
    let (shell, rows) = pages
        .groups
        .split_first()
        .ok_or_else(|| invalid("Scene shell is missing"))?;
    let shell: Shell = unkeyed(asset, SHELL, shell)?;
    let mut entities = BTreeMap::new();
    let mut components = BTreeMap::new();
    let mut attachment = None;
    for page in rows {
        match page.role {
            ENTITIES => {
                let rows = decode_rows(asset, page, |row: &SceneEntity| row.id.to_bytes())?;
                entities.extend(rows.into_iter().map(|row| (row.id, row)));
            }
            COMPONENTS => {
                let rows = decode_rows(asset, page, |row: &SceneComponent| row.id.to_bytes())?;
                components.extend(rows.into_iter().map(|row| (row.id, row)));
            }
            ATTACHMENT => {
                attachment = Some(unkeyed::<SceneBehaviorAttachment>(asset, ATTACHMENT, page)?)
            }
            _ => return Err(invalid("unknown Scene document page role")),
        }
    }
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
    let encoded_upper = adapter.encode(&scene)?.len();
    crate::behavior::validate_host(Some(asset), &scene, false)?;
    if encoded_upper > MAX_BODY {
        return Err(budget("canonical Scene document exceeds body limit"));
    }
    let references = crate::discovery::referenced_assets(&scene);
    Ok(Arc::new(Working {
        asset,
        scene,
        references,
        encoded_upper,
    }))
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
    let mut scene = root.scene.clone();
    adapter.edit_document_for_owner_with_sources(
        asset,
        &mut scene,
        revision,
        request,
        false,
        &Default::default(),
    )?;
    let entity = crate::project_adapter::target_entity(&request.target)?;
    let transform = request.operation.as_str() == "scene.transform_set";
    let key = if transform {
        let component = scene.entities[&entity]
            .components
            .iter()
            .find(|id| {
                matches!(
                    scene.components[id].kind,
                    cell_3d::document::SceneComponentKind::Transform(_)
                )
            })
            .ok_or_else(|| invalid("edited Scene transform is missing"))?;
        (COMPONENTS, component.to_bytes())
    } else {
        (ENTITIES, entity.to_bytes())
    };
    let index = pages
        .groups
        .partition_point(|group| (group.role, group.last) < key);
    let prior = pages
        .groups
        .get(index)
        .filter(|group| group.role == key.0 && group.first <= key.1)
        .ok_or_else(|| invalid("Scene edit target has no page group"))?;
    let (replacement, (before_len, after_len)) = if transform {
        replace_row(
            asset,
            prior,
            key.1,
            &root.scene.components,
            &scene.components,
            |row| row.id,
        )?
    } else {
        replace_row(
            asset,
            prior,
            key.1,
            &root.scene.entities,
            &scene.entities,
            |row| row.id,
        )?
    };
    let before =
        adapter.snapshot_for_owner_with_source(asset, revision, &root.scene, false, None)?;
    let unchanged = prior.chunks == replacement.chunks;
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
    let references = crate::discovery::referenced_assets(&scene);
    if root.references != references {
        return Err(unsupported(
            "paged Scene edit must preserve resource references",
        ));
    }
    let encoded_upper = root
        .encoded_upper
        .checked_sub(before_len)
        .and_then(|size| size.checked_add(after_len))
        .filter(|size| *size <= MAX_BODY)
        .ok_or_else(|| budget("canonical Scene document exceeds body limit"))?;
    Ok(ProjectDocumentPageChanges {
        candidate: Arc::new(Working {
            asset,
            scene,
            references,
            encoded_upper,
        }),
        result,
        splices: vec![ProjectDocumentPageSplice {
            start: index,
            remove: 1,
            insert: vec![replacement],
        }],
    })
}

fn working(asset: AssetId, root: &dyn ProjectDomainWorkingState) -> Result<&Working> {
    root.as_any()
        .and_then(|root| root.downcast_ref::<Working>())
        .filter(|root| root.asset == asset)
        .ok_or_else(|| invalid("selected Scene working identity differs"))
}

fn replace_row<ID: cell_id::TypedCellId + Ord, T: DeserializeOwned + Serialize>(
    asset: AssetId,
    prior: &ProjectDocumentPageGroup,
    target: [u8; 16],
    current: &BTreeMap<ID, T>,
    next: &BTreeMap<ID, T>,
    id: impl Fn(&T) -> ID,
) -> Result<(ProjectDocumentPageGroup, (usize, usize))> {
    let key = |row: &T| id(row).into_raw().to_bytes();
    let rows: Vec<T> = decode_rows(asset, prior, key)?;
    let mut size = None;
    let mut projected = Vec::with_capacity(rows.len());
    for row in &rows {
        let id = id(row);
        let original = current
            .get(&id)
            .ok_or_else(|| invalid("Scene page row is missing from author state"))?;
        if serde_json::to_vec(row).map_err(invalid)?
            != serde_json::to_vec(original).map_err(invalid)?
        {
            return Err(invalid("Scene page row differs from author state"));
        }
        projected.push(if key(row) == target {
            let edited = next
                .get(&id)
                .ok_or_else(|| invalid("edited Scene row disappeared"))?;
            size = Some((pretty_row_len(original)?, pretty_row_len(edited)?));
            edited
        } else {
            original
        });
    }
    let size = size.ok_or_else(|| invalid("Scene edit target is absent from its group"))?;
    Ok((
        group(asset, prior.role, prior.first, prior.last, &projected)?,
        size,
    ))
}

fn pretty_row_len(row: &impl Serialize) -> Result<usize> {
    let bytes = serde_json::to_vec_pretty(row).map_err(invalid)?;
    // The standalone Scene codec nests rows two levels into the document.
    let indentation = 4 * bytes.iter().filter(|byte| **byte == b'\n').count();
    Ok(bytes.len() + indentation)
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
