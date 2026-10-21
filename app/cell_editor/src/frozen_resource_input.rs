//! Shared read-only frozen-resource bridge. Only loader functions construct author proofs.
use crate::run_input::{FrozenAssetKey, FrozenRunInput};
use cell_3d::projection::ResourceVersion;
use cell_id::NamespacedIdGenerator;
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionPortError as Error,
    ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetRevisionId, BlobId, ProjectId};
use scene_editor::{
    SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob, SceneSnapshotReadPort,
    SceneSourceProvenance,
};
use std::{collections::BTreeMap, sync::Arc};

pub struct FrozenResourceReader<'a> {
    input: &'a FrozenRunInput,
    session: &'a dyn ProjectSessionQueryPort,
    root: FrozenAssetKey,
    pub(crate) catalog: SceneProjectionCatalog,
    pub(crate) versions: BTreeMap<ResourceVersion, FrozenAssetKey>,
    strict_current: bool,
    authorized_assets: Vec<db::AssetId>,
    // Proofs are scoped to this immutable input borrow, never authorization or caller flags.
    verified_descriptors: std::sync::Mutex<std::collections::BTreeSet<ResourceVersion>>,
}
fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, "prepare frozen scene", message)
}
impl<'a> FrozenResourceReader<'a> {
    /// Compatibility constructor for frozen Scene/Prefab runtime inputs. The runtime
    /// may outlive unrelated Project revisions, but still reauthorizes every asset.
    /// Material callers obtain strict-current readers only through the sealed loader.
    pub fn new(
        input: &'a FrozenRunInput,
        session: &'a dyn ProjectSessionQueryPort,
        root: FrozenAssetKey,
    ) -> Result<Self, Error> {
        if !input
            .assets
            .get(&root)
            .is_some_and(|a| matches!(a.kind, db::AssetKind::Scene | db::AssetKind::Prefab))
        {
            return Err(error(Code::InvalidTarget, "冻结场景根不在闭包或类型不匹配"));
        }
        Self::build(input, session, root, false)
    }
    pub(crate) fn build(
        input: &'a FrozenRunInput,
        session: &'a dyn ProjectSessionQueryPort,
        root: FrozenAssetKey,
        strict_current: bool,
    ) -> Result<Self, Error> {
        let mut records = db::ResourceCatalog::new(input.project, "Frozen runtime projection");
        let mut provenance = BTreeMap::new();
        let mut versions = BTreeMap::new();
        let namespace = NamespacedIdGenerator::new(input.project.into_raw());
        for (key, asset) in &input.assets {
            // Published pins retain their real identity. Author bytes always use
            // a private cache identity, including clean or never-saved documents.
            let revision = if let Some(author_revision) = asset.author_revision {
                namespace.derive::<AssetRevisionId>(format!(
                    "runtime-view:{}:{}:{}:{}",
                    key.asset,
                    input.project_revision.value(),
                    author_revision,
                    asset.fingerprint
                ))
            } else {
                key.pinned
                    .or(asset.saved_revision)
                    .ok_or_else(|| error(Code::InvalidTarget, "发布来源缺少版本"))?
            };
            let view = ResourceVersion {
                asset: key.asset,
                revision,
            };
            if versions.insert(view, *key).is_some() {
                return Err(error(Code::InvalidTarget, "冻结投影版本重复"));
            }
            let origin = if let Some(document_revision) = asset.author_revision {
                SceneSourceProvenance::Author {
                    project_revision: input.project_revision,
                    document_revision,
                    fingerprint: asset.fingerprint,
                    dirty: asset.dirty,
                    saved_revision: asset.saved_revision,
                    author_cursor: input.author_cursor,
                }
            } else {
                SceneSourceProvenance::Published {
                    revision,
                    content_hash: asset.fingerprint,
                }
            };
            provenance.insert(view, origin);
            let mut blobs = asset
                .blobs
                .iter()
                .filter(|(role, _)| role.as_str() != "content")
                .map(|(role, blob)| db::BlobReference {
                    role: role.clone(),
                    blob: blob.hash,
                    len: blob.bytes,
                })
                .collect::<Vec<_>>();
            blobs.push(db::BlobReference {
                role: "content".into(),
                blob: asset.fingerprint,
                len: asset.bytes.len() as u64,
            });
            records.revisions.insert(
                revision,
                db::AssetRevision {
                    id: revision,
                    asset_id: key.asset,
                    parent: None,
                    // These are explicitly local projection records, never a
                    // persisted revision or an attribution of an author action.
                    author: cell_permission::PrincipalId::from_raw(input.project.into_raw()),
                    created_at: records.created_at,
                    message: "Private runtime view".into(),
                    blobs,
                },
            );
            let current = match input.floating.get(&key.asset) {
                Some(current) => *current == *key,
                None => *key == root,
            };
            let record = records
                .assets
                .entry(key.asset)
                .or_insert_with(|| db::AssetRecord {
                    id: key.asset,
                    kind: asset.kind.clone(),
                    path: asset.path.clone(),
                    display_name: asset.path.as_str().into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: records.created_at,
                    updated_at: records.updated_at,
                });
            if current {
                record.current_revision = Some(revision);
            }
        }
        Ok(Self {
            input,
            session,
            root,
            catalog: SceneProjectionCatalog {
                records,
                provenance,
            },
            versions,
            strict_current,
            authorized_assets: input
                .assets
                .keys()
                .map(|key| key.asset)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
            verified_descriptors: Default::default(),
        })
    }
    async fn authorize_async(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        context: &OperationContext,
    ) -> Result<(), Error> {
        crate::run_input::read_with_backoff(context, || {
            std::future::ready(self.authorize(project, revision))
        })
        .await
    }
    fn authorize(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error> {
        if project != self.input.project
            || revision != self.input.project_revision
            || self.session.manifest().project_id != project
        {
            return Err(error(Code::InvalidTarget, "冻结场景项目身份不匹配"));
        }
        let current = self.session.current_project_revision()?;
        if self.strict_current
            && (current != revision || self.session.author_cursor()? != self.input.author_cursor)
        {
            return Err(error(
                Code::RevisionConflict,
                "author resource snapshot changed during read",
            ));
        }
        self.session
            .authorize_asset_views(project, &self.authorized_assets, current)
    }
}
impl SceneSnapshotReadPort for FrozenResourceReader<'_> {
    fn reauthorize_resource<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        content: BlobId,
        content_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, u64> {
        Box::pin(async move {
            context
                .check(0)
                .map_err(|e| error(Code::Cancelled, e.to_string()))?;
            self.authorize_async(project, revision, &context).await?;
            let key = self
                .versions
                .get(&view)
                .ok_or_else(|| error(Code::InvalidTarget, "未知冻结投影版本"))?;
            let source = &self.input.assets[key];
            if source.fingerprint != content || source.bytes.len() as u64 != content_bytes {
                return Err(error(Code::InvalidTarget, "冻结资源 checkpoint 身份不匹配"));
            }
            let verified = self.verified_descriptors.lock().unwrap().contains(&view);
            if !verified && BlobId::for_bytes(source.bytes.as_ref()) != content {
                return Err(error(Code::InvalidTarget, "冻结来源指纹不匹配"));
            }
            context
                .check(0)
                .map_err(|e| error(Code::Cancelled, e.to_string()))?;
            self.authorize_async(project, revision, &context).await?;
            context
                .check(0)
                .map_err(|e| error(Code::Cancelled, e.to_string()))?;
            self.verified_descriptors.lock().unwrap().insert(view);
            // Existing immutable bytes were qualified; no descriptor bytes were reread/copied.
            Ok(0)
        })
    }
    fn author<'a>(
        &'a self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        max_bytes: u64,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            self.authorize_async(project, revision, &context).await?;
            context
                .check(0)
                .map_err(|e| error(Code::Cancelled, e.to_string()))?;
            if asset != self.root.asset {
                return Err(error(Code::InvalidTarget, "只读场景根身份不匹配"));
            }
            let source = &self.input.assets[&self.root];
            if source.bytes.len() as u64 > max_bytes {
                return Err(error(Code::BudgetExceeded, "场景正文预算"));
            }
            context
                .check(source.bytes.len() as u64)
                .map_err(|e| error(Code::BudgetExceeded, e.to_string()))?;
            let view = self
                .versions
                .iter()
                .find_map(|(view, key)| (*key == self.root).then_some(*view))
                .ok_or_else(|| error(Code::InvalidTarget, "根投影版本缺失"))?;
            Ok(SceneAuthorInput {
                document: cell_project::ProjectAuthorDocument {
                    project,
                    project_revision: revision,
                    asset,
                    saved_revision: source.saved_revision,
                    document: cell_project::ProjectWorkingCopy {
                        domain: source.domain.clone(),
                        revision: source.author_revision.unwrap_or(0),
                        bytes: source.bytes.clone().into(),
                        dirty: source.dirty,
                    },
                    references: source.references.clone(),
                },
                provenance: self.catalog.provenance[&view].clone(),
            })
        })
    }
    fn catalog(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, Error> {
        self.authorize(project, revision)?;
        Ok(self.catalog.clone())
    }
    fn check_generation(&self, project: ProjectId, revision: ProjectRevision) -> Result<(), Error> {
        self.authorize(project, revision)
    }
    fn catalog_async<'a>(
        &'a self,
        project: ProjectId,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, SceneProjectionCatalog> {
        Box::pin(async move {
            self.authorize_async(project, revision, &context).await?;
            Ok(self.catalog.clone())
        })
    }
    fn check_generation_async<'a>(
        &'a self,
        project: ProjectId,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, ()> {
        Box::pin(async move { self.authorize_async(project, revision, &context).await })
    }

    fn read<'a>(
        &'a self,
        project: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max_bytes: u64,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            self.authorize_async(project, revision, &context).await?;
            context
                .check(0)
                .map_err(|e| error(Code::Cancelled, e.to_string()))?;
            let key = *self
                .versions
                .get(&view)
                .ok_or_else(|| error(Code::InvalidTarget, "未知冻结投影版本"))?;
            let source = &self.input.assets[&key];
            let (blob, bytes) = if role == "content" {
                if source.bytes.len() as u64 > max_bytes {
                    return Err(error(
                        Code::BudgetExceeded,
                        "frozen descriptor exceeds read budget",
                    ));
                }
                (source.fingerprint, source.bytes.as_ref().clone())
            } else {
                let descriptor = source
                    .blobs
                    .get(role)
                    .ok_or_else(|| error(Code::InvalidTarget, "载荷角色未声明"))?;
                if descriptor.bytes > max_bytes {
                    return Err(error(Code::BudgetExceeded, "冻结载荷预算"));
                }
                (
                    descriptor.hash,
                    self.input
                        .read_payload_at(
                            self.session,
                            key,
                            role,
                            context.clone(),
                            self.strict_current.then_some(revision),
                        )
                        .await?,
                )
            };
            if bytes.len() as u64 > max_bytes {
                return Err(error(Code::BudgetExceeded, "冻结来源正文超出读取预算"));
            }
            if BlobId::for_bytes(&bytes) != blob {
                return Err(error(Code::InvalidTarget, "冻结来源指纹不匹配"));
            }
            context
                .check(bytes.len() as u64)
                .map_err(|e| error(Code::BudgetExceeded, e.to_string()))?;
            self.authorize_async(project, revision, &context).await?;
            if role == "content" {
                self.verified_descriptors.lock().unwrap().insert(view);
            }
            Ok(SceneReadBlob {
                view,
                role: role.into(),
                blob,
                bytes,
            })
        })
    }
}

/// Bounded author descriptors and texture payloads for one Material preview.
/// Source bytes and decoded/cache residency have separate existing limits.
#[derive(Clone, Copy, Debug)]
pub struct MaterialReadLimits {
    pub descriptor_bytes: u64,
    pub payload_bytes: u64,
    pub resources: usize,
    pub blocks: usize,
}
impl Default for MaterialReadLimits {
    fn default() -> Self {
        Self {
            descriptor_bytes: 8 * 1024 * 1024,
            payload_bytes: 64 * 1024 * 1024,
            resources: 128,
            blocks: 256,
        }
    }
}
impl MaterialReadLimits {
    pub(crate) fn validate(self) -> Result<(), Error> {
        let max = Self::default();
        if self.descriptor_bytes == 0
            || self.descriptor_bytes > max.descriptor_bytes
            || self.payload_bytes == 0
            || self.payload_bytes > max.payload_bytes
            || self.resources == 0
            || self.resources > max.resources
            || self.blocks == 0
            || self.blocks > max.blocks
        {
            return Err(error(
                Code::BudgetExceeded,
                "Material closure limits exceed preview bounds",
            ));
        }
        Ok(())
    }
}

/// Formal source identity; no App-specific author proof crosses the frontend boundary.
pub use scene_editor::AuthorMaterialSourceKey as AuthorMaterialSnapshotKey;

/// Host-only source mapping around the formal sealed result. No author JSON is retained.
#[derive(Clone)]
pub struct AuthorMaterialSnapshot {
    qualified: Arc<scene_editor::AuthorMaterialResourceSnapshot>,
    versions: BTreeMap<ResourceVersion, FrozenAssetKey>,
}
impl AuthorMaterialSnapshot {
    pub fn key(&self) -> &AuthorMaterialSnapshotKey {
        self.qualified.key()
    }
    pub fn qualified_source(&self) -> &Arc<scene_editor::AuthorMaterialResourceSnapshot> {
        &self.qualified
    }
    pub fn resources(&self) -> &Arc<scene_editor::AssetResourceSnapshot> {
        self.qualified.resources()
    }
    pub fn sources(&self) -> &BTreeMap<ResourceVersion, SceneSourceProvenance> {
        self.qualified.sources()
    }
    pub fn versions(&self) -> &BTreeMap<ResourceVersion, FrozenAssetKey> {
        &self.versions
    }
    pub fn resolve_texture(&self, reference: cell_3d::asset::AssetRef) -> Option<ResourceVersion> {
        self.qualified.resolve_texture(reference)
    }
    pub async fn reauthorize(
        &self,
        session: &dyn ProjectSessionQueryPort,
        context: OperationContext,
    ) -> Result<(), Error> {
        self.qualified.reauthorize(session, context).await
    }
}

/// Window-independent, read-only Material author closure through the caller's one session.
/// Floating dependencies use confirmed author descriptors; explicit pins stay published.
/// No author document, transaction, persistent revision, or writable session is created here.
pub async fn freeze_author_material(
    session: &dyn cell_project::ProjectSessionPort,
    asset: AssetId,
    expected_revision: ProjectRevision,
    limits: MaterialReadLimits,
    context: OperationContext,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<AuthorMaterialSnapshot, Error> {
    limits.validate()?;
    let mut input = crate::run_input::resolve_asset(
        session,
        asset,
        expected_revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        crate::run_input::RunInputLimits {
            assets: limits.resources,
            depth: 8,
            references: limits.resources,
            document_bytes: limits.descriptor_bytes,
            opaque_bytes: limits.descriptor_bytes,
            total_bytes: limits.descriptor_bytes,
        },
        context.clone(),
    )
    .await?;
    let root = input.assets.get(&input.root).ok_or_else(|| {
        error(
            Code::InvalidTarget,
            "Material root absent from author closure",
        )
    })?;
    if root.kind != db::AssetKind::Material || root.domain != "cell.resource3d" {
        return Err(error(
            Code::InvalidTarget,
            "author preview requires a Material root",
        ));
    }
    // The first frozen-author read and formal verification share one descriptor budget.
    let frozen_bytes = input.assets.values().try_fold(0_u64, |sum, source| {
        sum.checked_add(source.bytes.len() as u64)
            .ok_or_else(|| error(Code::BudgetExceeded, "frozen header budget overflow"))
    })?;
    let remaining = limits
        .descriptor_bytes
        .checked_sub(frozen_bytes)
        .filter(|n| *n > 0)
        .ok_or_else(|| error(Code::BudgetExceeded, "Material descriptor budget exhausted"))?;
    input.payload_bytes_limit = limits.payload_bytes;
    let reader = FrozenResourceReader::build(&input, session, input.root, true)?;
    let qualified = scene_editor::AuthorMaterialResourceSnapshot::load_with_reader(
        session,
        &reader,
        asset,
        scene_editor::SceneSnapshotRequest {
            project: input.project,
            revision: expected_revision,
            limits: scene_editor::SceneSnapshotLimits {
                max_author_bytes: limits.descriptor_bytes,
                max_descriptor_bytes: remaining,
                max_resource_bytes: limits.payload_bytes,
                max_resources: limits.resources,
                max_blocks: limits.blocks,
                projection: cell_3d::projection::ProjectionLimits::default(),
            },
            context,
        },
        cache,
    )
    .await?;
    Ok(AuthorMaterialSnapshot {
        qualified,
        versions: reader.versions.clone(),
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "frozen_resource_input_tests.rs"]
mod tests;
