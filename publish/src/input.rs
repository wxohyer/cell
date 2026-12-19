//! Authorized, immutable input for an application run. No Widget or Project writer.
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectDocumentSource, ProjectDomainAdapter,
    ProjectDomainAssetReference, ProjectEntrypointQuery, ProjectResourceBlobRequest,
    ProjectRevision, ProjectSessionErrorCode, ProjectSessionPort, ProjectSessionPortError,
    ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunReadPolicy {
    ConfirmedAuthor,
    SavedPublished,
}
pub use cell_resources::RuntimeAssetKey as FrozenAssetKey;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenBlob {
    pub hash: BlobId,
    pub bytes: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenRunAsset {
    pub key: FrozenAssetKey,
    /// Authorized source path, needed to decode opaque sources without guessing
    /// from their display name or consulting a newer catalog.
    pub path: db::AssetPath,
    pub kind: AssetKind,
    pub domain: String,
    pub saved_revision: Option<AssetRevisionId>,
    pub author_revision: Option<u64>,
    pub dirty: bool,
    pub bytes: Arc<Vec<u8>>,
    pub fingerprint: BlobId,
    pub references: Vec<ProjectDomainAssetReference>,
    pub blobs: BTreeMap<String, FrozenBlob>,
}
#[derive(Clone, Debug)]
pub struct FrozenRunInput {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub root: FrozenAssetKey,
    pub policy: RunReadPolicy,
    pub assets: BTreeMap<FrozenAssetKey, FrozenRunAsset>,
    pub fingerprint: BlobId,
    /// Explicit floating-reference resolution; historical pins never substitute for current.
    pub floating: BTreeMap<AssetId, FrozenAssetKey>,
    pub payload_bytes_limit: u64,
    pub author_cursor: Option<cell_project::ProjectEditCursor>,
}
#[derive(Clone, Copy, Debug)]
pub struct RunInputLimits {
    pub assets: usize,
    pub depth: usize,
    pub references: usize,
    pub document_bytes: u64,
    /// Original opaque/media bytes; author domain DTOs keep their own smaller bound.
    pub opaque_bytes: u64,
    pub total_bytes: u64,
}
impl Default for RunInputLimits {
    fn default() -> Self {
        Self {
            assets: 256,
            depth: 64,
            references: 16_384,
            document_bytes: 32 * 1024 * 1024,
            opaque_bytes: 128 * 1024 * 1024,
            total_bytes: 128 * 1024 * 1024,
        }
    }
}
#[doc(hidden)]
pub fn error(code: ProjectSessionErrorCode, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "resolve run input", message)
}
/// Retry only one immutable read stage. Requests, cancellation and caller baseline
/// stay unchanged; successfully read closure members are never replayed.
pub async fn read_with_backoff<T, F, Fut>(
    context: &OperationContext,
    read: F,
) -> Result<T, ProjectSessionPortError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ProjectSessionPortError>>,
{
    cell_project::retry_immutable_session_read(context, "resolve run input", read).await
}
fn domain_adapter(kind: &AssetKind) -> Option<Box<dyn ProjectDomainAdapter>> {
    Some(match kind {
        AssetKind::Blueprint => Box::new(blueprint_editor::BlueprintProjectAdapter::new()),
        AssetKind::Scene => Box::new(scene_editor::SceneProjectAdapter::new()),
        AssetKind::Prefab => Box::new(scene_editor::PrefabProjectAdapter::new()),
        AssetKind::Custom(name) if name == "blueprint_library" => {
            Box::new(blueprint_editor::BlueprintLibraryProjectAdapter::new())
        }
        AssetKind::Custom(name) if name == "blueprint_function_package" => {
            Box::new(blueprint_editor::FunctionPackageProjectAdapter)
        }
        AssetKind::Custom(name) if name == "ui" => Box::new(ui_editor::UiProjectAdapter::new()),
        AssetKind::Model | AssetKind::Material | AssetKind::Texture | AssetKind::Animation => {
            Box::new(scene_editor::ThreeDResourceAdapter::new())
        }
        AssetKind::Effect => Box::new(scene_editor::EffectAdapter::new()),
        AssetKind::Custom(name) if name == "cell.effect" => {
            Box::new(scene_editor::EffectAdapter::new())
        }
        AssetKind::Custom(name) if name == "cell.render_recipe" => {
            Box::new(scene_editor::RenderRecipeProjectAdapter)
        }
        AssetKind::Custom(name) if name == "cell.import_record" => {
            Box::new(scene_editor::ImportRecordAdapter)
        }
        _ => return None,
    })
}
fn saved_metadata(
    catalog: &db::ResourceCatalog,
    asset: AssetId,
) -> Result<cell_project::AuthorizedAssetEntry, ProjectSessionPortError> {
    let record = catalog
        .assets
        .get(&asset)
        .ok_or_else(|| error(ProjectSessionErrorCode::NotFound, "资源不在最后保存基线"))?;
    Ok(cell_project::AuthorizedAssetEntry {
        asset,
        kind: record.kind.clone(),
        display_name: record.display_name.clone(),
        relative_path: record.path.clone(),
        saved_revision: record.current_revision,
    })
}

async fn saved_document_metadata(
    session: &dyn ProjectSessionQueryPort,
    asset: AssetId,
    expected: ProjectRevision,
    context: &OperationContext,
) -> Result<cell_project::AuthorizedAssetEntry, ProjectSessionPortError> {
    let documents = session.document_session().expect("document source");
    let project = session.manifest().project_id;
    check_current_revision(session, project, expected, context, "保存文档来源已变化").await?;
    let record = read_with_backoff(context, || {
        documents.read_project_document_metadata(ProjectDocumentSource::Saved, asset)
    })
    .await?;
    check_current_revision(session, project, expected, context, "保存文档来源已变化").await?;
    if record.id != asset {
        return Err(error(
            ProjectSessionErrorCode::InvalidTarget,
            "保存文档资产身份不一致",
        ));
    }
    Ok(cell_project::AuthorizedAssetEntry {
        asset,
        kind: record.kind,
        display_name: record.display_name,
        relative_path: record.path,
        saved_revision: record.current_revision,
    })
}

fn required_saved_revision(
    metadata: cell_project::AuthorizedAssetEntry,
) -> Result<AssetRevisionId, ProjectSessionPortError> {
    metadata
        .saved_revision
        .ok_or_else(|| error(ProjectSessionErrorCode::InvalidRequest, "发布资源尚未保存"))
}
async fn check_current_revision(
    session: &dyn ProjectSessionQueryPort,
    project: ProjectId,
    expected: ProjectRevision,
    context: &OperationContext,
    message: &'static str,
) -> Result<(), ProjectSessionPortError> {
    if session.manifest().project_id != project {
        return Err(error(
            ProjectSessionErrorCode::InvalidTarget,
            "运行会话项目身份已变化",
        ));
    }
    let current = read_with_backoff(context, || {
        std::future::ready(session.current_project_revision())
    })
    .await?;
    if current != expected {
        return Err(error(ProjectSessionErrorCode::RevisionConflict, message));
    }
    Ok(())
}

// Sender-side batch sizing only, not new Run closure or Provider policy limits.
const FRONTIER_BATCH_ITEMS: usize = 128;
const FRONTIER_BATCH_ENCODED_BYTES: usize = 1024 * 1024;
const FRONTIER_BATCH_POLICY_WORK: usize = 16_384;

fn encoded_size_within(value: &impl serde::Serialize, limit: usize) -> Option<usize> {
    struct Counter {
        bytes: usize,
        limit: usize,
    }
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.bytes = self
                .bytes
                .checked_add(bytes.len())
                .filter(|size| *size <= self.limit)
                .ok_or_else(|| std::io::Error::other("sender batch size"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter { bytes: 0, limit };
    serde_json::to_writer(&mut counter, value).ok()?;
    Some(counter.bytes)
}

async fn read_metadata_singles(
    session: &dyn ProjectSessionPort,
    project: ProjectId,
    expected: ProjectRevision,
    requested: &[AssetId],
    context: &OperationContext,
) -> Result<Vec<cell_project::AuthorizedAssetEntry>, ProjectSessionPortError> {
    let mut response = Vec::with_capacity(requested.len());
    for asset in requested {
        response.push(
            read_with_backoff(context, || {
                session.read_asset_metadata(project, *asset, expected)
            })
            .await?,
        );
    }
    Ok(response)
}

/// Group only actual frontier IDs. JSON sizes are counted without retaining any
/// serialized Vec. Large policies/individual records use original single reads
/// before any batch is dispatched; a batch BudgetExceeded always remains terminal.
async fn read_frontier_metadata(
    session: &dyn ProjectSessionPort,
    project: ProjectId,
    expected: ProjectRevision,
    catalog: &db::ResourceCatalog,
    requested: Vec<AssetId>,
    context: &OperationContext,
) -> Result<BTreeSet<AssetId>, ProjectSessionPortError> {
    if requested.is_empty() {
        return Ok(BTreeSet::new());
    }
    let policy_rules = catalog.policies.rules().count().max(1);
    let policy_group = FRONTIER_BATCH_POLICY_WORK / policy_rules;
    let policy_fits = policy_group != 0
        && encoded_size_within(&catalog.policies, FRONTIER_BATCH_ENCODED_BYTES).is_some();
    let group_limit = if policy_fits {
        policy_group.min(FRONTIER_BATCH_ITEMS)
    } else {
        FRONTIER_BATCH_ITEMS
    };
    let mut result = BTreeSet::new();
    let mut group = Vec::with_capacity(group_limit);
    let mut group_bytes = 0usize;
    for asset in requested {
        context
            .check(0)
            .map_err(|cause| error(ProjectSessionErrorCode::Cancelled, cause.to_string()))?;
        // Do not return existence information from the trusted Catalog before the
        // Provider authorizes the requested ID. Unknown IDs take its single path.
        let estimated = catalog.assets.get(&asset).and_then(|record| {
            let kind_len = match &record.kind {
                AssetKind::Custom(kind) => kind.len(),
                _ => 32,
            };
            let raw = record
                .display_name
                .len()
                .checked_add(record.path.as_str().len())?
                .checked_add(kind_len)?;
            if raw > FRONTIER_BATCH_ENCODED_BYTES {
                return None;
            }
            let entry = cell_project::AuthorizedAssetEntry {
                asset,
                kind: record.kind.clone(),
                display_name: record.display_name.clone(),
                relative_path: record.path.clone(),
                saved_revision: record.current_revision,
            };
            encoded_size_within(&entry, FRONTIER_BATCH_ENCODED_BYTES)
        });
        let flush = estimated.is_none()
            || group.len() == group_limit
            || estimated.is_some_and(|bytes| {
                group_bytes.saturating_add(bytes) > FRONTIER_BATCH_ENCODED_BYTES
            });
        if flush && !group.is_empty() {
            let verified = read_metadata_group(
                session,
                project,
                expected,
                catalog,
                std::mem::take(&mut group),
                policy_fits,
                context,
            )
            .await?;
            result.extend(verified);
            group_bytes = 0;
        }
        if let Some(bytes) = estimated {
            group.push(asset);
            group_bytes += bytes;
        } else {
            result.extend(
                read_metadata_group(
                    session,
                    project,
                    expected,
                    catalog,
                    vec![asset],
                    false,
                    context,
                )
                .await?,
            );
        }
    }
    if !group.is_empty() {
        result.extend(
            read_metadata_group(
                session,
                project,
                expected,
                catalog,
                group,
                policy_fits,
                context,
            )
            .await?,
        );
    }
    Ok(result)
}

/// Verify one sender-sized group through the original Provider. Each exact reply
/// is compared then discarded; retained IDs never authorize subsequent body reads.
async fn read_metadata_group(
    session: &dyn ProjectSessionPort,
    project: ProjectId,
    expected: ProjectRevision,
    catalog: &db::ResourceCatalog,
    requested: Vec<AssetId>,
    use_batch: bool,
    context: &OperationContext,
) -> Result<BTreeSet<AssetId>, ProjectSessionPortError> {
    if requested.is_empty() {
        return Ok(BTreeSet::new());
    }
    check_current_revision(
        session,
        project,
        expected,
        context,
        "运行元数据读取前项目版本已变化",
    )
    .await?;
    let response = if use_batch {
        match read_with_backoff(context, || {
            session.read_asset_metadata_batch(project, requested.clone(), expected)
        })
        .await
        {
            Ok(response) => response,
            Err(cause) if cause.code() == ProjectSessionErrorCode::Unsupported => {
                read_metadata_singles(session, project, expected, &requested, context).await?
            }
            Err(cause) => return Err(cause),
        }
    } else {
        // Chosen before dispatch from conservative sender-side sizing. This is
        // not a retry/fallback after a Provider has rejected an aggregate budget.
        read_metadata_singles(session, project, expected, &requested, context).await?
    };
    check_current_revision(
        session,
        project,
        expected,
        context,
        "运行元数据读取期间项目版本已变化",
    )
    .await?;
    let wanted: BTreeSet<_> = requested.iter().copied().collect();
    if wanted.len() != requested.len() || response.len() != requested.len() {
        return Err(error(
            ProjectSessionErrorCode::InvalidTarget,
            "运行元数据组身份数量不匹配",
        ));
    }
    let mut result = BTreeSet::new();
    for entry in response {
        if !wanted.contains(&entry.asset) {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "运行元数据组返回了未请求的资产",
            ));
        }
        let original = catalog.assets.get(&entry.asset).ok_or_else(|| {
            error(
                ProjectSessionErrorCode::InvalidTarget,
                "运行元数据组资产不属于冻结目录",
            )
        })?;
        if entry.kind != original.kind
            || entry.display_name != original.display_name
            || entry.relative_path != original.path
            || entry.saved_revision != original.current_revision
        {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "运行元数据组与原目录身份或内容不一致",
            ));
        }
        if !result.insert(entry.asset) {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "运行元数据组包含重复资产",
            ));
        }
    }
    if result.len() != wanted.len() {
        return Err(error(
            ProjectSessionErrorCode::InvalidTarget,
            "运行元数据组缺少请求的资产",
        ));
    }
    Ok(result)
}

pub async fn resolve_main(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    policy: RunReadPolicy,
    limits: RunInputLimits,
    context: OperationContext,
) -> Result<FrozenRunInput, ProjectSessionPortError> {
    let project = session.manifest().project_id;
    let cursor =
        read_with_backoff(&context, || std::future::ready(session.author_cursor())).await?;
    let query = ProjectEntrypointQuery {
        project,
        expected_revision: expected,
        role: "main".into(),
    };
    let main =
        if policy == RunReadPolicy::SavedPublished
            && let Some(documents) = session.document_session()
        {
            let manifest = read_with_backoff(&context, || {
                std::future::ready(documents.project_manifest(ProjectDocumentSource::Saved))
            })
            .await?;
            if manifest.project_id != project {
                return Err(error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "保存工程身份不一致",
                ));
            }
            let asset = manifest.entrypoints.get("main").copied().ok_or_else(|| {
                error(ProjectSessionErrorCode::NotFound, "保存基线没有 main 入口")
            })?;
            saved_document_metadata(session, asset, expected, &context).await?
        } else if policy == RunReadPolicy::SavedPublished {
            let snapshot = read_with_backoff(&context, || {
                session.saved_publication_snapshot(project, expected)
            })
            .await?;
            if snapshot.project_revision != expected || snapshot.catalog.project_id != project {
                return Err(error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "保存入口基线身份改变",
                ));
            }
            let asset = snapshot.entrypoints.get("main").copied().ok_or_else(|| {
                error(ProjectSessionErrorCode::NotFound, "保存基线没有 main 入口")
            })?;
            saved_metadata(&snapshot.catalog, asset)?
        } else {
            read_with_backoff(&context, || session.query_entrypoint(query.clone()))
                .await?
                .entry
                .ok_or_else(|| error(ProjectSessionErrorCode::NotFound, "项目没有 main 入口"))?
        };
    if !matches!(main.kind, AssetKind::Blueprint | AssetKind::Scene)
        && main.kind != AssetKind::Custom("ui".into())
    {
        return Err(error(
            ProjectSessionErrorCode::Unsupported,
            "main 入口类型未实现",
        ));
    }
    let input = resolve_asset(session, main.asset, expected, policy, limits, context).await?;
    if input.author_cursor != cursor {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "main 读取期间作者游标已变化",
        ));
    }
    Ok(input)
}
pub async fn resolve_asset(
    session: &dyn ProjectSessionPort,
    root: AssetId,
    expected: ProjectRevision,
    policy: RunReadPolicy,
    limits: RunInputLimits,
    context: OperationContext,
) -> Result<FrozenRunInput, ProjectSessionPortError> {
    if limits.assets == 0
        || limits.depth == 0
        || limits.references == 0
        || limits.document_bytes == 0
        || limits.opaque_bytes == 0
        || limits.total_bytes == 0
        || limits.assets > 4096
        || limits.depth > 64
        || limits.references > 16_384
        || limits.document_bytes > 32 * 1024 * 1024
        || limits.opaque_bytes > 128 * 1024 * 1024
        || limits.total_bytes > 128 * 1024 * 1024
    {
        return Err(error(
            ProjectSessionErrorCode::InvalidRequest,
            "运行读取预算必须为正且不超过硬上限",
        ));
    }
    let project = session.manifest().project_id;
    let author_cursor =
        read_with_backoff(&context, || std::future::ready(session.author_cursor())).await?;
    // Document sessions resolve metadata by ID. The browser directory is a
    // window over the catalog, and its revision table cannot describe page roots.
    let document_session = session.document_session();
    let catalog = if document_session.is_some() {
        None
    } else if policy == RunReadPolicy::SavedPublished {
        let snapshot = read_with_backoff(&context, || {
            session.saved_publication_snapshot(project, expected)
        })
        .await?;
        if snapshot.project_revision != expected {
            return Err(error(
                ProjectSessionErrorCode::RevisionConflict,
                "保存目录基线已变化",
            ));
        }
        Some(snapshot.catalog)
    } else {
        Some(read_with_backoff(&context, || std::future::ready(session.current_catalog())).await?)
    };
    check_current_revision(
        session,
        project,
        expected,
        &context,
        "运行读取开始时项目版本已变化",
    )
    .await?;
    if catalog
        .as_ref()
        .is_some_and(|catalog| catalog.project_id != project)
    {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "运行目录项目身份不匹配",
        ));
    }
    let root_key = FrozenAssetKey {
        asset: root,
        pinned: if policy == RunReadPolicy::SavedPublished {
            let metadata = if let Some(catalog) = &catalog {
                saved_metadata(catalog, root)?
            } else {
                saved_document_metadata(session, root, expected, &context).await?
            };
            Some(required_saved_revision(metadata)?)
        } else {
            None
        },
    };
    let mut pending = VecDeque::from([(root_key, None, 0usize)]);
    let mut assets: BTreeMap<FrozenAssetKey, FrozenRunAsset> = BTreeMap::new();
    let mut floating = BTreeMap::from([(root, root_key)]);
    let mut total = 0u64;
    let mut edges = 0usize;
    let mut blob_count = 0usize;
    let mut blob_metadata_bytes = 0u64;
    let mut frontier_remaining = 0usize;
    let mut frontier_metadata = BTreeSet::new();
    while let Some((key, required_kind, depth)) = pending.pop_front() {
        if frontier_remaining == 0 {
            context
                .check(total)
                .map_err(|e| error(ProjectSessionErrorCode::Cancelled, e.to_string()))?;
            frontier_remaining = pending.len() + 1;
            let mut new_keys = BTreeSet::new();
            let mut requested = BTreeSet::new();
            for (queued_key, queued_depth) in std::iter::once((&key, depth))
                .chain(pending.iter().map(|(key, _, depth)| (key, *depth)))
            {
                if assets.contains_key(queued_key) || !new_keys.insert(*queued_key) {
                    continue;
                }
                if queued_depth > limits.depth
                    || assets.len().saturating_add(new_keys.len()) > limits.assets
                {
                    return Err(error(
                        ProjectSessionErrorCode::BudgetExceeded,
                        "运行依赖闭包超出预算",
                    ));
                }
                requested.insert(queued_key.asset);
            }
            frontier_metadata = if let (RunReadPolicy::ConfirmedAuthor, Some(catalog)) =
                (policy, catalog.as_ref())
            {
                read_frontier_metadata(
                    session,
                    project,
                    expected,
                    catalog,
                    requested.into_iter().collect(),
                    &context,
                )
                .await?
            } else {
                BTreeSet::new()
            };
        }
        // References discovered below remain behind this original BFS frontier.
        // Each exact key still follows the existing validation and budget path.
        frontier_remaining -= 1;
        context
            .check(total)
            .map_err(|e| error(ProjectSessionErrorCode::Cancelled, e.to_string()))?;
        if let Some(existing) = assets.get(&key) {
            let existing: &FrozenRunAsset = existing;
            if required_kind
                .as_ref()
                .is_some_and(|kind| !scene_editor::asset_kinds_compatible(kind, &existing.kind))
            {
                return Err(error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "冻结引用类型不一致",
                ));
            }
            continue;
        }
        if depth > limits.depth || assets.len() >= limits.assets {
            return Err(error(
                ProjectSessionErrorCode::BudgetExceeded,
                "运行依赖闭包超出预算",
            ));
        }
        let metadata = if document_session.is_some() && policy == RunReadPolicy::SavedPublished {
            saved_document_metadata(session, key.asset, expected, &context).await?
        } else if document_session.is_some() {
            let metadata = read_with_backoff(&context, || {
                session.read_asset_metadata(project, key.asset, expected)
            })
            .await?;
            if metadata.asset != key.asset {
                return Err(error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "运行元数据资产身份不一致",
                ));
            }
            metadata
        } else {
            if policy == RunReadPolicy::ConfirmedAuthor && !frontier_metadata.contains(&key.asset) {
                return Err(error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "当前运行元数据组缺少资产",
                ));
            }
            // The exact fields were compared to this captured record by the
            // group reader. Retain IDs only, not a second frontier of strings.
            saved_metadata(catalog.as_ref().expect("catalog source"), key.asset)?
        };
        if required_kind
            .as_ref()
            .is_some_and(|kind| !scene_editor::asset_kinds_compatible(kind, &metadata.kind))
        {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "运行依赖类型不一致",
            ));
        }
        let adapter = domain_adapter(&metadata.kind);
        let published = key.pinned.or_else(|| {
            if adapter.is_none() {
                metadata.saved_revision
            } else {
                None
            }
        });
        let (bytes, domain, author_revision, dirty, references, saved_revision) =
            if let Some(document_session) = document_session {
                let request = ProjectAuthorDocumentRequest {
                    project,
                    asset: key.asset,
                    expected_project_revision: expected,
                    max_bytes: if adapter.is_none() {
                        limits.opaque_bytes
                    } else {
                        limits.document_bytes
                    },
                };
                let document = read_with_backoff(&context, || {
                    document_session.read_execution_document(
                        request.clone(),
                        key.pinned,
                        context.clone(),
                    )
                })
                .await?;
                if document.project != project
                    || document.asset != key.asset
                    || document.project_revision != expected
                    || document.saved_revision != metadata.saved_revision
                    || key.pinned.is_some_and(|pin| {
                        document.saved_revision != Some(pin) || document.document.dirty
                    })
                {
                    return Err(error(
                        ProjectSessionErrorCode::RevisionConflict,
                        "运行文档与冻结修订不一致",
                    ));
                }
                (
                    (*document.document.bytes).clone(),
                    document.document.domain,
                    key.pinned.is_none().then_some(document.document.revision),
                    document.document.dirty,
                    document.references,
                    document.saved_revision,
                )
            } else if let Some(revision) = published {
                let request = ProjectResourceBlobRequest {
                    project,
                    asset: key.asset,
                    revision,
                    role: "content".into(),
                    max_bytes: if adapter.is_none() {
                        limits.opaque_bytes
                    } else {
                        limits.document_bytes
                    },
                    expected_project_revision: Some(expected),
                };
                let blob = read_with_backoff(&context, || {
                    if policy == RunReadPolicy::SavedPublished {
                        session.read_saved_publication_blob(request.clone(), context.clone())
                    } else {
                        session.read_resource_blob(request.clone(), context.clone())
                    }
                })
                .await?;
                let (domain, references) = if let Some(adapter) = adapter.as_ref() {
                    adapter.validate_document(&blob.bytes).map_err(|e| {
                        error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
                    })?;
                    (
                        adapter.domain().to_string(),
                        adapter.referenced_assets(&blob.bytes).map_err(|e| {
                            error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
                        })?,
                    )
                } else {
                    ("cell.opaque".into(), Vec::new())
                };
                (blob.bytes, domain, None, false, references, Some(revision))
            } else {
                let request = ProjectAuthorDocumentRequest {
                    project,
                    asset: key.asset,
                    expected_project_revision: expected,
                    max_bytes: limits.document_bytes,
                };
                let author = read_with_backoff(&context, || {
                    session.read_author_document(request.clone(), context.clone())
                })
                .await?;
                if author.project != project
                    || author.asset != key.asset
                    || author.project_revision != expected
                {
                    return Err(error(
                        ProjectSessionErrorCode::InvalidTarget,
                        "作者映像身份不一致",
                    ));
                }
                (
                    (*author.document.bytes).clone(),
                    author.document.domain,
                    Some(author.document.revision),
                    author.document.dirty,
                    author.references,
                    author.saved_revision,
                )
            };
        total = total
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| error(ProjectSessionErrorCode::BudgetExceeded, "运行字节预算溢出"))?;
        if total > limits.total_bytes {
            return Err(error(
                ProjectSessionErrorCode::BudgetExceeded,
                "运行依赖字节超出预算",
            ));
        }
        let fingerprint = BlobId::for_bytes(&bytes);
        let mut blobs = BTreeMap::new();
        if let Some(revision) = saved_revision {
            let mut document_roles;
            let roles = if let Some(documents) = document_session {
                document_roles = read_with_backoff(&context, || {
                    documents.document_blob_manifest(
                        project,
                        key.asset,
                        revision,
                        expected,
                        context.clone(),
                    )
                })
                .await?;
                if policy == RunReadPolicy::SavedPublished {
                    document_roles.push(db::BlobReference {
                        role: "content".into(),
                        blob: fingerprint,
                        len: bytes.len() as u64,
                    });
                }
                document_roles.as_slice()
            } else {
                &catalog
                    .as_ref()
                    .expect("catalog source")
                    .revisions
                    .get(&revision)
                    .filter(|record| record.asset_id == key.asset)
                    .ok_or_else(|| {
                        error(
                            ProjectSessionErrorCode::InvalidTarget,
                            "冻结保存版本归属不一致",
                        )
                    })?
                    .blobs[..]
            };
            if roles.len() > 4096 {
                return Err(error(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "Blob 描述数超出预算",
                ));
            }
            for blob in roles {
                blob_count = blob_count.checked_add(1).ok_or_else(|| {
                    error(ProjectSessionErrorCode::BudgetExceeded, "Blob 数量溢出")
                })?;
                blob_metadata_bytes = blob_metadata_bytes
                    .checked_add(blob.role.len() as u64 + 128)
                    .ok_or_else(|| {
                        error(ProjectSessionErrorCode::BudgetExceeded, "Blob 元数据溢出")
                    })?;
                if blob_count > 16_384 || blob_metadata_bytes > 4 * 1024 * 1024 {
                    return Err(error(
                        ProjectSessionErrorCode::BudgetExceeded,
                        "闭包 Blob 元数据超出预算",
                    ));
                }
                if blob.role.len() > 1024 {
                    return Err(error(
                        ProjectSessionErrorCode::BudgetExceeded,
                        "Blob 角色超出预算",
                    ));
                }
                if blobs
                    .insert(
                        blob.role.clone(),
                        FrozenBlob {
                            hash: blob.blob,
                            bytes: blob.len,
                        },
                    )
                    .is_some()
                {
                    return Err(error(
                        ProjectSessionErrorCode::InvalidTarget,
                        "冻结 Blob 角色重复",
                    ));
                }
            }
        }
        for reference in &references {
            edges = edges.checked_add(1).ok_or_else(|| {
                error(ProjectSessionErrorCode::BudgetExceeded, "运行引用预算溢出")
            })?;
            if edges > limits.references {
                return Err(error(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "运行引用超出预算",
                ));
            }
            let pinned =
                if policy == RunReadPolicy::SavedPublished && reference.pinned_revision.is_none() {
                    if let Some(previous) = floating.get(&reference.asset) {
                        previous.pinned
                    } else {
                        let metadata = if let Some(catalog) = &catalog {
                            saved_metadata(catalog, reference.asset)?
                        } else {
                            saved_document_metadata(session, reference.asset, expected, &context)
                                .await?
                        };
                        Some(required_saved_revision(metadata)?)
                    }
                } else {
                    reference.pinned_revision
                };
            let reference_key = FrozenAssetKey {
                asset: reference.asset,
                pinned,
            };
            if reference.pinned_revision.is_none() {
                floating.insert(reference.asset, reference_key);
            }
            pending.push_back((reference_key, reference.expected_kind.clone(), depth + 1));
        }
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: metadata.relative_path,
                kind: metadata.kind,
                domain,
                author_revision,
                dirty,
                saved_revision,
                bytes: Arc::new(bytes),
                fingerprint,
                references,
                blobs,
            },
        );
    }
    check_current_revision(
        session,
        project,
        expected,
        &context,
        "运行读取期间项目已变化，候选已丢弃",
    )
    .await?;
    if read_with_backoff(&context, || std::future::ready(session.author_cursor())).await?
        != author_cursor
    {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "运行读取期间作者游标已变化",
        ));
    }
    let summary:Vec<_>=assets.iter().map(|(key,asset)| {
        let blobs:Vec<_> = asset.blobs.iter().map(|(role,blob)|serde_json::json!({"role":role,"hash":blob.hash,"bytes":blob.bytes})).collect();
        serde_json::json!({
        "asset":key.asset,"pin":key.pinned,"kind":asset.kind,"domain":asset.domain,"path":asset.path,
        "hash":asset.fingerprint,"saved":asset.saved_revision,"author":asset.author_revision,
        "references":asset.references,"blobs":blobs,
    })}).collect();
    let fingerprint=BlobId::for_bytes(&serde_json::to_vec(&serde_json::json!({
        "compiler":"cell-program-v2","project":project,"root":root_key.asset,"root_pin":root_key.pinned,
        "policy":format!("{policy:?}"),"assets":summary,"floating":floating.iter().map(|(asset,key)|serde_json::json!({"asset":asset,"pin":key.pinned})).collect::<Vec<_>>(),
    })).map_err(|e|error(ProjectSessionErrorCode::Internal,e.to_string()))?);
    Ok(FrozenRunInput {
        project,
        project_revision: expected,
        root: root_key,
        policy,
        assets,
        fingerprint,
        floating,
        payload_bytes_limit: limits.document_bytes.max(limits.opaque_bytes),
        author_cursor,
    })
}

impl FrozenRunInput {
    /// Lazy payload uses the exact declared revision/role, reauthorizes now, and may
    /// survive unrelated author revisions. It never asks for current/latest content.
    pub async fn read_payload(
        &self,
        session: &dyn cell_project::ProjectSessionQueryPort,
        key: FrozenAssetKey,
        role: &str,
        context: OperationContext,
    ) -> Result<Vec<u8>, ProjectSessionPortError> {
        self.read_payload_at(session, key, role, context, None)
            .await
    }
    pub async fn read_payload_at(
        &self,
        session: &dyn cell_project::ProjectSessionQueryPort,
        key: FrozenAssetKey,
        role: &str,
        context: OperationContext,
        expected_project_revision: Option<ProjectRevision>,
    ) -> Result<Vec<u8>, ProjectSessionPortError> {
        if session.manifest().project_id != self.project {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "运行项目已关闭或切换",
            ));
        }
        let asset = self
            .assets
            .get(&key)
            .ok_or_else(|| error(ProjectSessionErrorCode::InvalidTarget, "资源不在冻结闭包"))?;
        let revision = asset.saved_revision.ok_or_else(|| {
            error(
                ProjectSessionErrorCode::InvalidRequest,
                "资源没有冻结发布版本",
            )
        })?;
        let expected = asset.blobs.get(role).ok_or_else(|| {
            error(
                ProjectSessionErrorCode::InvalidTarget,
                "Blob 角色不在冻结清单",
            )
        })?;
        if expected.bytes > self.payload_bytes_limit {
            return Err(error(
                ProjectSessionErrorCode::BudgetExceeded,
                "运行单份载荷超出冻结预算",
            ));
        }
        if role == "content"
            && self.policy == RunReadPolicy::SavedPublished
            && session.document_session().is_some()
        {
            // Canonical paged-document bytes have no independent physical blob.
            // Refresh exact Saved authority and reuse the original immutable bytes.
            let baseline = match expected_project_revision {
                Some(revision) => revision,
                None => {
                    read_with_backoff(&context, || {
                        std::future::ready(session.current_project_revision())
                    })
                    .await?
                }
            };
            let metadata = saved_document_metadata(session, key.asset, baseline, &context).await?;
            if metadata.saved_revision != Some(revision)
                || asset.bytes.len() as u64 != expected.bytes
                || BlobId::for_bytes(&asset.bytes) != expected.hash
            {
                return Err(error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "冻结文档正文与保存修订不一致",
                ));
            }
            if context
                .byte_budget
                .is_some_and(|limit| expected.bytes > limit)
            {
                return Err(error(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "文档正文超出读取预算",
                ));
            }
            context
                .check(expected.bytes)
                .map_err(|err| error(ProjectSessionErrorCode::Cancelled, err.to_string()))?;
            return Ok(asset.bytes.as_ref().clone());
        }
        let request = ProjectResourceBlobRequest {
            project: self.project,
            asset: key.asset,
            revision,
            role: role.into(),
            max_bytes: expected.bytes,
            expected_project_revision,
        };
        let blob = read_with_backoff(&context, || {
            if self.policy == RunReadPolicy::SavedPublished
                && let Some(documents) = session.document_session()
            {
                documents.read_document_blob(request.clone(), context.clone())
            } else if self.policy == RunReadPolicy::SavedPublished {
                session.read_saved_publication_blob(request.clone(), context.clone())
            } else {
                session.read_resource_blob(request.clone(), context.clone())
            }
        })
        .await?;
        if blob.project != self.project
            || blob.asset != key.asset
            || blob.revision != revision
            || blob.role != role
            || blob.blob != expected.hash
            || blob.bytes.len() as u64 != expected.bytes
            || BlobId::for_bytes(&blob.bytes) != expected.hash
        {
            return Err(error(
                ProjectSessionErrorCode::InvalidTarget,
                "冻结 Blob 身份或长度不一致",
            ));
        }
        Ok(blob.bytes)
    }
}
