//! Read-only bridge from an authorized frozen closure to the existing Scene
//! preparation pipeline. Private projection versions never enter Project IO.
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

#[derive(Clone)]
pub struct PreparedSceneRuntimeInput {
    pub key: FrozenAssetKey,
    pub source: Arc<scene_editor::SceneResourceSnapshot>,
    pub versions: BTreeMap<ResourceVersion, FrozenAssetKey>,
}

pub struct FrozenSceneReader<'a> {
    input: &'a FrozenRunInput,
    session: &'a dyn ProjectSessionQueryPort,
    root: FrozenAssetKey,
    catalog: SceneProjectionCatalog,
    versions: BTreeMap<ResourceVersion, FrozenAssetKey>,
}
fn error(code: Code, message: impl Into<String>) -> Error {
    Error::new(code, "prepare frozen scene", message)
}
impl<'a> FrozenSceneReader<'a> {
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
        let current = self.session.current_explorer_snapshot()?;
        if current.project_id != project {
            return Err(error(Code::InvalidTarget, "运行会话已切换"));
        }
        let assets = self
            .input
            .assets
            .keys()
            .map(|k| k.asset)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        self.session.authorize_asset_views(
            project,
            &assets,
            ProjectRevision::new(current.generation),
        )
    }
}
impl SceneSnapshotReadPort for FrozenSceneReader<'_> {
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
                        bytes: source.bytes.clone(),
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
                        .read_payload(self.session, key, role, context.clone())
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
            Ok(SceneReadBlob {
                view,
                role: role.into(),
                blob,
                bytes,
            })
        })
    }
}

pub async fn prepare_scene(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionQueryPort,
    key: FrozenAssetKey,
    context: OperationContext,
) -> Result<PreparedSceneRuntimeInput, String> {
    prepare_scene_with_cache(input, session, key, context, None).await
}
pub async fn prepare_scene_with_cache(
    input: &FrozenRunInput,
    session: &dyn ProjectSessionQueryPort,
    key: FrozenAssetKey,
    context: OperationContext,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<PreparedSceneRuntimeInput, String> {
    let reader = FrozenSceneReader::new(input, session, key).map_err(|e| e.to_string())?;
    let mut plan = scene_editor::SceneLoadPlan::describe_with_reader(
        &reader,
        key.asset,
        scene_editor::SceneSnapshotRequest {
            project: input.project,
            revision: input.project_revision,
            limits: Default::default(),
            context: context.clone(),
        },
        cell_3d::display::ResourceDemand::FULL,
        cache,
    )
    .await
    .map_err(|e| e.to_string())?;
    while !plan.is_complete() {
        context.check(0).map_err(|e| e.to_string())?;
        let progress = plan
            .step_with_reader_yield(
                &reader,
                Default::default(),
                None,
                crate::project_controller::yield_scene_batch,
            )
            .await
            .map_err(|e| e.to_string())?;
        if let Some(required) = progress.minimum_required_payload_bytes {
            if required > input.payload_bytes_limit {
                return Err("场景单份载荷超出冻结预算".into());
            }
            plan.step_with_reader_yield(
                &reader,
                scene_editor::SceneLoadStepBudget {
                    max_payload_bytes: required,
                    max_objects: 1,
                },
                None,
                crate::project_controller::yield_scene_batch,
            )
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    let source = Arc::new(plan.into_complete_snapshot().map_err(|e| e.to_string())?);
    if source.provenance.is_none() {
        return Err("运行场景缺少冻结来源证明".into());
    }
    Ok(PreparedSceneRuntimeInput {
        key,
        source,
        versions: reader.versions,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "frozen_scene_input_tests.rs"]
mod tests;
