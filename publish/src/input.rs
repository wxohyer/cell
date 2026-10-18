//! Authorized, immutable input for an application run. No Widget or Project writer.
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectDomainAdapter, ProjectDomainAssetReference,
    ProjectEntrypointQuery, ProjectResourceBlobRequest, ProjectRevision, ProjectSessionErrorCode,
    ProjectSessionPort, ProjectSessionPortError,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use std::{
    collections::{BTreeMap, VecDeque},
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
        AssetKind::Custom(name) if name == "cell.effect" => {
            Box::new(scene_editor::EffectAdapter::new())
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
    let main = if policy == RunReadPolicy::SavedPublished {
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
        let asset =
            snapshot.entrypoints.get("main").copied().ok_or_else(|| {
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
    let catalog = if policy == RunReadPolicy::SavedPublished {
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
        snapshot.catalog
    } else {
        read_with_backoff(&context, || std::future::ready(session.current_catalog())).await?
    };
    let current = read_with_backoff(&context, || {
        std::future::ready(session.current_explorer_snapshot())
    })
    .await?;
    if current.project_id != project
        || current.generation != expected.value()
        || catalog.project_id != project
    {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "运行读取开始时项目版本已变化",
        ));
    }
    let root_meta = if policy == RunReadPolicy::SavedPublished {
        saved_metadata(&catalog, root)?
    } else {
        read_with_backoff(&context, || {
            session.read_asset_metadata(project, root, expected)
        })
        .await?
    };
    let root_key = FrozenAssetKey {
        asset: root,
        pinned: if policy == RunReadPolicy::SavedPublished {
            Some(root_meta.saved_revision.ok_or_else(|| {
                error(ProjectSessionErrorCode::InvalidRequest, "发布入口尚未保存")
            })?)
        } else {
            None
        },
    };
    let mut pending = VecDeque::from([(root_key, None, 0usize)]);
    let mut assets = BTreeMap::new();
    let mut floating = BTreeMap::from([(root, root_key)]);
    let mut total = 0u64;
    let mut edges = 0usize;
    let mut blob_count = 0usize;
    let mut blob_metadata_bytes = 0u64;
    while let Some((key, required_kind, depth)) = pending.pop_front() {
        context
            .check(total)
            .map_err(|e| error(ProjectSessionErrorCode::Cancelled, e.to_string()))?;
        if let Some(existing) = assets.get(&key) {
            let existing: &FrozenRunAsset = existing;
            if required_kind
                .as_ref()
                .is_some_and(|kind| kind != &existing.kind)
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
        let metadata = if policy == RunReadPolicy::SavedPublished {
            saved_metadata(&catalog, key.asset)?
        } else {
            read_with_backoff(&context, || {
                session.read_asset_metadata(project, key.asset, expected)
            })
            .await?
        };
        if required_kind
            .as_ref()
            .is_some_and(|kind| kind != &metadata.kind)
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
            if let Some(revision) = published {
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
        let mut blobs = BTreeMap::new();
        if let Some(revision) = saved_revision {
            let record = catalog
                .revisions
                .get(&revision)
                .filter(|record| record.asset_id == key.asset)
                .ok_or_else(|| {
                    error(
                        ProjectSessionErrorCode::InvalidTarget,
                        "冻结保存版本归属不一致",
                    )
                })?;
            if record.blobs.len() > 4096 {
                return Err(error(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "Blob 描述数超出预算",
                ));
            }
            for blob in &record.blobs {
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
                    Some(
                        saved_metadata(&catalog, reference.asset)?
                            .saved_revision
                            .ok_or_else(|| {
                                error(ProjectSessionErrorCode::InvalidRequest, "发布依赖尚未保存")
                            })?,
                    )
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
        let fingerprint = BlobId::for_bytes(&bytes);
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
    let current = read_with_backoff(&context, || {
        std::future::ready(session.current_explorer_snapshot())
    })
    .await?;
    if current.project_id != project || current.generation != expected.value() {
        return Err(error(
            ProjectSessionErrorCode::RevisionConflict,
            "运行读取期间项目已变化，候选已丢弃",
        ));
    }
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
        let request = ProjectResourceBlobRequest {
            project: self.project,
            asset: key.asset,
            revision,
            role: role.into(),
            max_bytes: expected.bytes,
            expected_project_revision,
        };
        let blob = read_with_backoff(&context, || {
            if self.policy == RunReadPolicy::SavedPublished {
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
