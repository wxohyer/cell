//! Authorized, disposable mesh/animation and Gaussian reads for one active document.
use super::*;
use asset_preview::model_request::{ModelPreviewInterest, ModelPreviewKey as PreviewKey};
use asset_preview::preview_read::PreviewReadError;
use cell_3d::{
    asset::{AssetData, AssetDocument, AssetRef, VerifiedBlob},
    import_record::{IMPORT_RECORD_KIND, ImportRecord},
    projection::{ProjectionLimits, ResourceVersion},
};
use cell_3d_tools::gaussian::{GaussianDecodeLimits, GaussianFormat, decode_gaussian};
use cell_project::ProjectRevision;
use scene_editor::{AssetResourceSnapshot, SceneResourceSnapshot};
use std::collections::BTreeSet;

const DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MESH_SOURCE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ANIMATIONS: usize = 128;
const MAX_IMPORT_RECORDS: usize = 32;

// Keep only weak pointers. Closing the last view releases the heavy snapshot.
// A new request still has to pass the normal metadata gate and authorization.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewBasis {
    session: u64,
    project: db::ProjectId,
    revision: ProjectRevision,
    model: AssetRef,
    cursor: Option<cell_project::ProjectEditCursor>,
    author_hash: Option<db::BlobId>,
}

enum LivePreview {
    Mesh(std::sync::Weak<ModelPreviewData>),
    Effect(std::sync::Weak<AssetResourceSnapshot>),
}

impl LivePreview {
    fn upgrade(&self) -> Option<Arc<ModelPreviewData>> {
        match self {
            Self::Mesh(data) => data.upgrade(),
            Self::Effect(data) => Some(Arc::new(ModelPreviewData::Effect(data.upgrade()?))),
        }
    }
}

struct PreviewEvent {
    basis: Option<PreviewBasis>,
    key: PreviewKey,
    result: Result<Arc<ModelPreviewData>, PreviewReadError>,
}
fn checkpoint(context: &OperationContext) -> Result<(), PreviewReadError> {
    context.check(0).map_err(|_| PreviewReadError::Cancelled)
}
pub(super) struct ModelPreviewState {
    live: Vec<(PreviewBasis, LivePreview)>,
    tasks: ProjectTaskHost<PreviewEvent>,
    pending: Option<PreviewKey>,
    read: ReadTaskControl,
    interest: ModelPreviewInterest,
    effect_binding: Option<AssetRef>,
    effect_author_hash: Option<db::BlobId>,
}
impl Default for ModelPreviewState {
    fn default() -> Self {
        Self {
            live: Vec::new(),
            tasks: ProjectTaskHost::new(),
            pending: None,
            read: ReadTaskControl::default(),
            interest: ModelPreviewInterest::default(),
            effect_binding: None,
            effect_author_hash: None,
        }
    }
}
impl ModelPreviewState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn cancel_read(&self) {
        self.read.cancel();
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn drain_cancelled_read(&mut self) -> bool {
        if !self.read.is_cancelled() || self.tasks.poll().is_none() {
            return false;
        }
        self.pending = None;
        self.read.finish();
        true
    }

    pub(super) fn reset(&mut self) {
        self.live.clear();
        self.release_interest();
    }
    fn release_interest(&mut self) {
        self.read.cancel();
        // Keep in-flight receipts alive until consumed, including across project changes.
        self.interest.reset();
        self.effect_binding = None;
        self.effect_author_hash = None;
    }
    pub(super) fn is_pending(&self) -> bool {
        self.interest
            .is_pending(self.tasks.is_pending(), self.pending.is_some())
    }
    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }
    fn read_failed(&mut self, error: PreviewReadError) {
        self.interest.fail(error, Instant::now());
    }
}
impl ProjectController {
    pub fn clear_model_preview(&mut self) {
        if self.previews.model_previews.interest.wanted().is_some() {
            self.previews.model_previews.release_interest();
        }
    }
    pub(super) fn forget_model_preview(&mut self, asset: AssetId) {
        self.previews.model_previews
            .live
            .retain(|(basis, _)| basis.model.asset != asset);
        if self.previews.model_previews.interest.wanted() == Some(asset) {
            self.previews.model_previews.release_interest();
        }
    }
    pub fn request_model_preview(&mut self, asset: AssetId) -> bool {
        // 特效工作台与属性表单共享已接受的作者修订。固定版本及其他预览仍按原策略读取。
        let author = (self.active_document() == Some((asset, EditorKind::Effect))
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.document_session().is_some()))
        .then_some(AssetRef {
            asset,
            revision: None,
        });
        // 同一项目修订下也可有不同的内存作者正文，包括撤销或重做后的版本。
        let hash = author.and_then(|_| self.authoring.effect_author.author_hash);
        self.request_preview_source(asset, author, hash)
    }
    pub(super) fn request_binding_preview(&mut self, reference: AssetRef) {
        self.request_preview_source(reference.asset, Some(reference), None);
    }
    pub(super) fn binding_preview_data(
        &self,
        reference: AssetRef,
    ) -> Option<Arc<AssetResourceSnapshot>> {
        if self.previews.model_previews.effect_binding != Some(reference)
            || self.previews.model_previews.interest.key()?.model != reference
        {
            return None;
        }
        match self.model_preview_data(reference.asset)?.as_ref() {
            ModelPreviewData::Effect(snapshot) => Some(snapshot.clone()),
            _ => None,
        }
    }
    fn request_preview_source(
        &mut self,
        asset: AssetId,
        binding: Option<AssetRef>,
        hash: Option<db::BlobId>,
    ) -> bool {
        if self.previews.model_previews.effect_binding != binding
            || self.previews.model_previews.effect_author_hash != hash
        {
            self.previews.model_previews.release_interest();
            self.previews.model_previews.effect_binding = binding;
            self.previews.model_previews.effect_author_hash = hash;
        }
        if !self.previews.model_previews.interest.request(
            asset,
            self.current_project_id(),
            self.document_revision,
        ) {
            return false;
        }
        self.previews.model_previews.read.cancel();
        self.start_model_preview();
        true
    }
    pub fn retry_model_preview(&mut self, asset: AssetId) -> bool {
        self.previews.model_previews
            .live
            .retain(|(basis, _)| basis.model.asset != asset);
        if self.previews.model_previews.interest.wanted() != Some(asset) {
            return self.request_model_preview(asset);
        }
        self.previews.model_previews.interest.retry(asset);
        self.refresh_model_preview();
        self.start_model_preview()
    }
    pub fn model_preview_data(&self, asset: AssetId) -> Option<Arc<ModelPreviewData>> {
        let key = self.previews.model_previews.interest.key()?;
        (key.model.asset == asset
            && self.current_project_id() == Some(key.project)
            && self.document_revision == Some(key.project_revision))
        .then(|| self.previews.model_previews.interest.data().cloned())
        .flatten()
    }
    pub fn model_preview_error(&self, asset: AssetId) -> Option<&str> {
        (self.previews.model_previews.interest.wanted() == Some(asset))
            .then(|| self.previews.model_previews.interest.error())
            .flatten()
    }
    /// Raw source import shares the exact Project Command used by headless clients. Format
    /// parsing is performed by the preview reader, so malformed sources remain inspectable.
    pub fn import_gaussian_file(
        &mut self,
        project: ProjectId,
        destination: ProjectEntryRef,
        name: String,
        bytes: Vec<u8>,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project) {
            return outcome("项目已改变，未导入高斯模型");
        }
        if !self.can_modify_project() {
            return outcome("当前项目不可导入高斯模型");
        }
        if crate::editor_registry::gaussian_extension(&name).is_none()
            || bytes.len() as u64 > SOURCE_BYTES
        {
            return outcome("请选择不超过 128 MiB 的 .ply、.splat 或 .ksplat 文件");
        }
        let target = browser_entry(PROJECT_BROWSER_SOURCE_ID, entry_key(&destination));
        let current = match self.resolve_destination(Some(&target)) {
            Ok(value) => value,
            Err(error) => return error,
        };
        if current != destination {
            return outcome("目标目录已改变，未导入高斯模型");
        }
        self.execute(
            ProjectCommand::ImportFiles {
                destination: current,
                files: vec![ProjectImportFile { name, bytes }],
            },
            "导入高斯模型",
            CommandCompletionEffects::default(),
        )
    }
    fn model_preview_key(&self, id: AssetId) -> Result<PreviewKey, PreviewReadError> {
        let session = self.session.as_ref().ok_or("未打开项目")?;
        let snapshot = session
            .current_explorer_snapshot()
            .map_err(PreviewReadError::from)?;
        let catalog = session.current_catalog().map_err(PreviewReadError::from)?;
        let latest = session
            .current_explorer_snapshot()
            .map_err(PreviewReadError::from)?;
        let project = session.manifest().project_id;
        if catalog.project_id != project
            || snapshot.project_id != project
            || latest.project_id != project
            || latest.generation != snapshot.generation
        {
            return Err("项目已改变，请重试模型预览".into());
        }
        let asset = catalog.assets.get(&id).ok_or("模型资源已不存在")?;
        if asset.id != id
            || !matches!(
                self.workbench.editor_registry
                    .route_asset(&asset.kind, asset.path.as_str())
                    .kind,
                EditorKind::Model | EditorKind::Effect | EditorKind::Prefab
            )
        {
            return Err("预览资源不是模型或高斯来源".into());
        }
        let project_revision = ProjectRevision::new(snapshot.generation);
        if let Some(reference) = self.previews.model_previews.effect_binding {
            if reference.asset != id || !scene_editor::is_effect_asset_kind(&asset.kind) {
                return Err("所选资源不是当前绑定的特效".into());
            }
            session.authorize_asset_views(project, &[id], project_revision)?;
            if reference.revision.is_none() && session.document_session().is_some() {
                return Ok(PreviewKey {
                    project,
                    project_revision,
                    generation: self.previews.model_previews.interest.generation(),
                    model: reference,
                });
            }
            if reference.revision != asset.current_revision {
                return Err("所选特效固定版本已不可用".into());
            }
        }
        let revision = asset.current_revision.ok_or("模型资源没有已保存版本")?;
        match catalog.revisions.get(&revision) {
            Some(record) if record.asset_id == id && record.id == revision => {}
            // The directory has no raw blob inventory for a paged Effect or Prefab. This only
            // admits a request. The worker must prove its exact Saved root and pins.
            None if (scene_editor::is_effect_asset_kind(&asset.kind)
                || asset.kind == AssetKind::Prefab)
                && session.document_session().is_some() =>
            {
                session.authorize_asset_views(project, &[id], project_revision)?;
            }
            _ => return Err("模型资源版本身份不匹配".into()),
        }
        Ok(PreviewKey {
            project,
            project_revision,
            generation: self.previews.model_previews.interest.generation(),
            model: AssetRef {
                asset: id,
                revision: Some(revision),
            },
        })
    }
    /// Metadata queries acquire the same resource session as blob reads. They must use
    /// the same admission gate, including when a broad controller refresh calls us.
    fn model_preview_read_admitted(&self) -> bool {
        self.read_metadata_admitted(super::read_tasks::ReadLane::Model)
            && self.previews.model_previews.pending.is_none()
            && !self.previews.model_previews.tasks.is_pending()
            && self.previews.model_previews.interest.retry_due(Instant::now())
    }

    pub(super) fn refresh_model_preview(&mut self) -> bool {
        if self.previews.model_previews.pending.is_some_and(|p| {
            Some(p.project) != self.current_project_id()
                || Some(p.project_revision) != self.document_revision
        }) {
            self.previews.model_previews.read.cancel();
        }
        let Some(asset) = self.previews.model_previews.interest.wanted() else {
            return false;
        };
        if !self.model_preview_read_admitted() {
            return false;
        }
        match self.model_preview_key(asset) {
            Ok(key) => {
                self.previews.model_previews.interest.set_key(key);
                true
            }
            Err(error) => {
                self.previews.model_previews.interest.clear_key();
                self.previews.model_previews.read_failed(error);
                false
            }
        }
    }
    fn preview_basis(&self, key: PreviewKey) -> Option<PreviewBasis> {
        let author = key.model.revision.is_none();
        let cursor = if author {
            Some(self.session.as_ref()?.author_cursor().ok()??)
        } else {
            None
        };
        Some(PreviewBasis {
            session: self.session_binding_generation,
            project: key.project,
            revision: key.project_revision,
            model: key.model,
            cursor,
            author_hash: if author {
                Some(self.previews.model_previews.effect_author_hash?)
            } else {
                None
            },
        })
    }

    fn authorize_live_preview(
        session: &ProjectSessionHandle,
        basis: PreviewBasis,
        data: &ModelPreviewData,
    ) -> bool {
        let (snapshot, clips) = match data {
            ModelPreviewData::Mesh {
                snapshot,
                animations,
            } => (snapshot, animations.as_slice()),
            ModelPreviewData::Effect(snapshot) => (snapshot, &[][..]),
            _ => return false,
        };
        let mut ids = BTreeSet::from([basis.model.asset]);
        ids.extend(
            snapshot
                .models
                .keys()
                .chain(snapshot.materials.keys())
                .chain(snapshot.textures.keys())
                .chain(snapshot.effects.keys())
                .map(|v| v.asset),
        );
        ids.extend(clips.iter().map(|clip| clip.version.asset));
        session
            .authorize_asset_views(
                basis.project,
                &ids.into_iter().collect::<Vec<_>>(),
                basis.revision,
            )
            .is_ok()
    }

    fn start_model_preview(&mut self) -> bool {
        if !self.model_preview_read_admitted()
            || self.previews.model_previews.interest.data().is_some()
            || self.previews.model_previews.interest.error().is_some()
        {
            return false;
        }
        // A queued request may not yet have a key because another reader held the
        // session at click time. Acquire/revalidate it only after admission succeeds.
        if !self.refresh_model_preview() {
            return false;
        }
        let Some(key) = self.previews.model_previews.interest.key() else {
            return false;
        };
        let Some(session) = self.session.clone() else {
            return false;
        };
        let basis = self.preview_basis(key);
        if let Some(basis) = basis
            && let Some(data) = self
                .previews.model_previews
                .live
                .iter()
                .find(|(saved, _)| *saved == basis)
                .and_then(|(_, live)| live.upgrade())
            && Self::authorize_live_preview(&session, basis, &data)
        {
            return self.previews.model_previews.interest.install(key, data);
        }
        self.previews.model_previews.pending = Some(key);
        let context = self
            .previews.model_previews
            .read
            .begin(cell_storage::OperationPriority::Normal);
        self.previews.model_previews.interest.dispatch_started();
        let cache = self.resource_cache.clone();
        match self.previews.model_previews.tasks.dispatch(move || async move {
            PreviewEvent {
                basis,
                key,
                result: load_preview_with_cache(session, key, context, Some(cache)).await,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            Ok(ProjectTaskDispatch::Busy) => {
                self.previews.model_previews.pending = None;
                self.previews.model_previews.read.finish();
                self.previews.model_previews
                    .read_failed(PreviewReadError::Busy("模型预览读取忙碌，请重试".into()));
                false
            }
            result => {
                self.previews.model_previews.pending = None;
                self.previews.model_previews.read.finish();
                self.previews.model_previews.interest.dispatch_failed(match result {
                    Err(error) => format!("模型预览任务未启动：{error}"),
                    _ => "模型预览读取忙碌，请重试".into(),
                });
                false
            }
        }
    }
    pub(super) fn poll_model_preview(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(event) = self.previews.model_previews.tasks.poll() {
            let pending = self.previews.model_previews.pending.take();
            if self.previews.model_previews.read.finish() {
                self.start_model_preview();
                return Some(outcome("已丢弃取消的模型读取回执"));
            }
            let verified = self.refresh_model_preview();
            match event {
                Ok(event)
                    if verified
                        && pending == Some(event.key)
                        && self.previews.model_previews.interest.accepts(event.key) =>
                {
                    match event.result {
                        Ok(data) => {
                            if let Some(basis) = event.basis {
                                let live = match data.as_ref() {
                                    ModelPreviewData::Mesh { .. } => {
                                        Some(LivePreview::Mesh(Arc::downgrade(&data)))
                                    }
                                    ModelPreviewData::Effect(snapshot) => {
                                        Some(LivePreview::Effect(Arc::downgrade(snapshot)))
                                    }
                                    _ => None,
                                };
                                if let Some(live) = live {
                                    let entries = &mut self.previews.model_previews.live;
                                    entries.retain(|(old, _)| {
                                        old.revision == basis.revision
                                            && old.model.asset != basis.model.asset
                                    });
                                    if entries.len() >= 8 {
                                        entries.remove(0);
                                    }
                                    entries.push((basis, live));
                                }
                            }
                            self.previews.model_previews.interest.install(event.key, data);
                        }
                        Err(error) => self.previews.model_previews.read_failed(error),
                    }
                }
                Err(error)
                    if verified
                        && pending.is_some_and(|key| self.previews.model_previews.interest.accepts(key)) =>
                {
                    self.previews.model_previews
                        .interest
                        .dispatch_failed(format!("模型预览读取失败：{error}"))
                }
                _ => {}
            }
            self.start_model_preview();
            return Some(outcome("模型预览状态已更新"));
        }
        self.start_model_preview();
        None
    }
}

async fn read_header(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
    version: ResourceVersion,
    budget: &mut u64,
    context: &OperationContext,
) -> Result<Vec<u8>, PreviewReadError> {
    let (bytes, digest, len) =
        read_header_payload(session, key, catalog, version, *budget, context).await?;
    if db::BlobId::for_bytes(&bytes) != digest {
        return Err("模型预览返回的摘要不匹配".into());
    }
    checkpoint(context)?;
    *budget -= len;
    Ok(bytes)
}

async fn read_header_verified(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
    version: ResourceVersion,
    budget: &mut u64,
    context: &OperationContext,
) -> Result<(Arc<[u8]>, VerifiedBlob), PreviewReadError> {
    let (bytes, digest, len) =
        read_header_payload(session, key, catalog, version, *budget, context).await?;
    let bytes: Arc<[u8]> = bytes.into();
    let proof = VerifiedBlob::verify(&bytes, digest)
        .map_err(|_| PreviewReadError::from("模型预览返回的摘要不匹配"))?;
    checkpoint(context)?;
    *budget -= len;
    Ok((bytes, proof))
}

async fn read_header_payload(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
    version: ResourceVersion,
    budget: u64,
    context: &OperationContext,
) -> Result<(Vec<u8>, db::BlobId, u64), PreviewReadError> {
    checkpoint(context)?;
    let record = catalog
        .revisions
        .get(&version.revision)
        .filter(|record| record.asset_id == version.asset)
        .ok_or("资源版本身份不匹配")?;
    let reference = record
        .blobs
        .iter()
        .find(|blob| blob.role == "content")
        .ok_or("资源没有内容块")?;
    if reference.len > budget {
        return Err("模型预览来源超过读取预算".into());
    }
    let result = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: key.project,
                asset: version.asset,
                revision: version.revision,
                role: "content".into(),
                max_bytes: budget,
                expected_project_revision: Some(key.project_revision),
            },
            context.clone().with_budget(budget),
        )
        .await
        .map_err(PreviewReadError::from)?;
    if result.project != key.project
        || result.project_revision != key.project_revision
        || result.asset != version.asset
        || result.revision != version.revision
        || result.role != reference.role
        || result.blob != reference.blob
        || result.bytes.len() as u64 != reference.len
    {
        return Err("模型预览返回的身份、版本或摘要不匹配".into());
    }
    Ok((result.bytes, reference.blob, reference.len))
}

#[cfg(test)]
async fn load_preview(
    session: ProjectSessionHandle,
    key: PreviewKey,
) -> Result<Arc<ModelPreviewData>, PreviewReadError> {
    load_preview_with_context(session, key, OperationContext::default()).await
}
#[cfg(test)]
async fn load_preview_with_context(
    session: ProjectSessionHandle,
    key: PreviewKey,
    context: OperationContext,
) -> Result<Arc<ModelPreviewData>, PreviewReadError> {
    load_preview_with_cache(session, key, context, None).await
}

// Publication can switch HEAD during a read of the current author graph.
// The interest queue retries only this disposable read, with bounded backoff
// and a fresh key check. A pinned revision must still fail closed.
fn effect_snapshot_error(
    current: bool,
    error: cell_project::ProjectSessionPortError,
) -> PreviewReadError {
    if current && error.code() == cell_project::ProjectSessionErrorCode::RevisionConflict {
        PreviewReadError::Busy(error.provider_message().to_owned())
    } else {
        error.into()
    }
}

async fn load_preview_with_cache(
    session: ProjectSessionHandle,
    key: PreviewKey,
    context: OperationContext,
    cache: Option<Arc<editor_resources::resource_cache::ResourceCache>>,
) -> Result<Arc<ModelPreviewData>, PreviewReadError> {
    checkpoint(&context)?;
    let catalog = session.current_catalog().map_err(PreviewReadError::from)?;
    if catalog.project_id != key.project {
        return Err("模型项目身份不匹配".into());
    }
    let asset = catalog
        .assets
        .get(&key.model.asset)
        .ok_or("模型资源已不存在")?;
    let saved = || -> Result<ResourceVersion, PreviewReadError> {
        Ok(ResourceVersion {
            asset: key.model.asset,
            revision: key.model.revision.ok_or("资源预览缺少已保存版本")?,
        })
    };
    let data = if asset.kind == AssetKind::Model {
        let request = scene_editor::SceneSnapshotRequest {
            project: key.project,
            revision: key.project_revision,
            limits: SceneSnapshotLimits {
                max_author_bytes: 0,
                max_descriptor_bytes: DESCRIPTOR_BYTES,
                max_resource_bytes: MESH_SOURCE_BYTES,
                max_resources: 256,
                max_blocks: 512,
                projection: ProjectionLimits {
                    max_draws: 1024,
                    ..Default::default()
                },
            },
            context: context
                .clone()
                .with_budget(DESCRIPTOR_BYTES + MESH_SOURCE_BYTES),
        };
        let snapshot = if session.document_session().is_some() {
            document_project::saved_asset_snapshot(
                session.as_ref(),
                saved()?,
                AssetKind::Model,
                request,
                None,
                cell_3d::display::ResourceDemand::FULL,
                cache.clone(),
            )
            .await
            .map_err(PreviewReadError::from)?
        } else {
            AssetResourceSnapshot::load_with_cache(
                session.as_ref(),
                saved()?,
                AssetKind::Model,
                request,
                None,
                cell_3d::display::ResourceDemand::FULL,
                cache.clone(),
            )
            .await
            .map_err(PreviewReadError::from)?
        };
        let animations = load_animations(&session, key, &catalog, &context).await?;
        ModelPreviewData::Mesh {
            snapshot: Arc::new(snapshot),
            animations,
        }
    } else if asset.kind == AssetKind::Prefab {
        let request = scene_editor::SceneSnapshotRequest {
            project: key.project,
            revision: key.project_revision,
            limits: SceneSnapshotLimits::default(),
            context: context.clone().with_budget(600 * 1024 * 1024),
        };
        let snapshot = if session.document_session().is_some() {
            document_project::saved_scene_projection(
                session.as_ref(),
                saved()?,
                AssetKind::Prefab,
                request,
                cache,
            )
            .await?
        } else {
            SceneResourceSnapshot::load_with_cache(
                session.as_ref(),
                key.model.asset,
                request,
                None,
                cell_3d::display::ResourceDemand::FULL,
                cache,
            )
            .await?
        };
        ModelPreviewData::Prefab(Arc::new(snapshot))
    } else if scene_editor::is_effect_asset_kind(&asset.kind) {
        let request = scene_editor::SceneSnapshotRequest {
            project: key.project,
            revision: key.project_revision,
            limits: SceneSnapshotLimits {
                max_author_bytes: 0,
                max_descriptor_bytes: DESCRIPTOR_BYTES,
                max_resource_bytes: 96 * 1024 * 1024,
                max_resources: 128,
                max_blocks: 256,
                projection: ProjectionLimits {
                    max_draws: 32,
                    ..Default::default()
                },
            },
            context: context
                .clone()
                .with_budget(DESCRIPTOR_BYTES + 96 * 1024 * 1024),
        };
        let demand = cell_3d::display::ResourceDemand::FULL;
        let mut baselines = std::collections::BTreeMap::new();
        let snapshot = if session.document_session().is_some() {
            use crate::run_input::{RunInputLimits, RunReadPolicy, resolve_asset};
            let limits = request.limits;
            let input = resolve_asset(
                session.as_ref(),
                key.model.asset,
                key.project_revision,
                if key.model.revision.is_some() {
                    RunReadPolicy::SavedPublished
                } else {
                    RunReadPolicy::ConfirmedAuthor
                },
                RunInputLimits {
                    assets: limits.max_resources,
                    document_bytes: limits.max_descriptor_bytes,
                    opaque_bytes: limits.max_resource_bytes,
                    total_bytes: limits.max_descriptor_bytes + limits.max_resource_bytes,
                    ..Default::default()
                },
                request.context.clone(),
            )
            .await
            .map_err(|error| effect_snapshot_error(key.model.revision.is_none(), error))?;
            if input.project != key.project
                || input.project_revision != key.project_revision
                || input.root.asset != key.model.asset
                || input.root.pinned != key.model.revision
                || input.assets.get(&input.root).is_none_or(|root| {
                    root.kind != asset.kind
                        || match input.root.pinned {
                            Some(pin) => {
                                root.saved_revision != Some(pin) || root.author_revision.is_some()
                            }
                            None => root.author_revision.is_none() || input.author_cursor.is_none(),
                        }
                })
            {
                return Err("特效来源与预览请求不一致".into());
            }
            let reader = crate::frozen_resource_input::FrozenResourceReader::build(
                &input,
                session.as_ref(),
                input.root,
                true,
            )?;
            // Clean author descriptors get private preview identities. Only a
            // clean saved baseline may authorize its original import record.
            for (&view, origin) in &reader.versions {
                let frozen = &input.assets[origin];
                if frozen.kind == AssetKind::Model
                    && !frozen.dirty
                    && let Some(revision) = frozen.saved_revision
                {
                    baselines.insert(view, revision);
                }
            }
            // Only the frozen reader can assign a disposable version to an
            // author document, including one which has never been saved.
            let version = reader
                .versions
                .iter()
                .find_map(|(version, source)| (*source == input.root).then_some(*version))
                .ok_or("冻结特效版本缺失")?;
            AssetResourceSnapshot::load_with_reader(
                &reader,
                version,
                asset.kind.clone(),
                request,
                None,
                demand,
                cache,
            )
            .await?
        } else {
            AssetResourceSnapshot::load_with_cache(
                session.as_ref(),
                saved()?,
                asset.kind.clone(),
                request,
                None,
                demand,
                cache,
            )
            .await?
        };
        let mut snapshot = snapshot;
        // Use the same import provenance and authorization as the standalone viewer.
        // Share one descriptor budget across the entire effect, including import records.
        let mut remaining = DESCRIPTOR_BYTES;
        for &model in snapshot.models.keys() {
            let model_key = PreviewKey {
                model: AssetRef {
                    asset: model.asset,
                    revision: Some(baselines.get(&model).copied().unwrap_or(model.revision)),
                },
                ..key
            };
            let clips = match load_animations_with_budget(
                &session,
                model_key,
                &catalog,
                &context,
                &mut remaining,
            )
            .await
            {
                Ok(clips) => clips,
                // A missing or oversized optional import record must not retire
                // the authorized static model or interrupt particle playback.
                Err(PreviewReadError::Failed(_)) => continue,
                Err(other) => return Err(other),
            };
            snapshot.model_animations.insert(
                model,
                clips.into_iter().map(|a| (a.version, a.clip)).collect(),
            );
        }
        ModelPreviewData::Effect(Arc::new(snapshot))
    } else {
        let extension = crate::editor_registry::gaussian_extension(asset.path.as_str())
            .ok_or("高斯来源扩展名不支持")?;
        let format = GaussianFormat::from_extension(extension).ok_or("高斯来源格式不支持")?;
        let mut budget = SOURCE_BYTES;
        let (bytes, proof) =
            read_header_verified(&session, key, &catalog, saved()?, &mut budget, &context).await?;
        ModelPreviewData::Gaussian(Arc::new(GaussianPreviewResource {
            project: key.project,
            version: saved()?,
            cloud: if let Some(cache) = cache.as_ref() {
                let cache_format = match format {
                    GaussianFormat::Splat => {
                        editor_resources::resource_cache::GaussianSourceFormat::Splat
                    }
                    GaussianFormat::Ply => {
                        editor_resources::resource_cache::GaussianSourceFormat::Ply
                    }
                    GaussianFormat::Ksplat => {
                        editor_resources::resource_cache::GaussianSourceFormat::Ksplat
                    }
                };
                let splat_capacity = cell_3d_tools::gaussian::gaussian_splat_capacity(
                    &bytes,
                    format,
                    Default::default(),
                )
                .map_err(|error| error.to_string())?;
                cache
                    .get_or_prepare_gaussian(
                        bytes,
                        proof,
                        cache_format,
                        splat_capacity,
                        context.clone(),
                        move |bytes, context| async move {
                            context.check(0).map_err(|cause| {
                                editor_resources::ResourceError::new(
                                    editor_resources::ResourceErrorCode::Cancelled,
                                    "decode Gaussian",
                                    cause.to_string(),
                                )
                            })?;
                            decode_gaussian(&bytes, format, GaussianDecodeLimits::default())
                                .map_err(|cause| {
                                    editor_resources::ResourceError::new(
                                        editor_resources::ResourceErrorCode::InvalidRequest,
                                        "decode Gaussian",
                                        cause.to_string(),
                                    )
                                })
                        },
                    )
                    .await
                    .map_err(editor_resources::into_project_error)
                    .map_err(PreviewReadError::from)?
            } else {
                Arc::new(
                    decode_gaussian(&bytes, format, GaussianDecodeLimits::default())
                        .map_err(|e| e.to_string())?,
                )
            },
        }))
    };
    checkpoint(&context)?;
    let latest = session
        .current_explorer_snapshot()
        .map_err(PreviewReadError::from)?;
    if latest.project_id != key.project || latest.generation != key.project_revision.value() {
        return Err("读取期间项目已改变".into());
    }
    Ok(Arc::new(data))
}

async fn load_animations(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
    context: &OperationContext,
) -> Result<Vec<ModelPreviewAnimation>, PreviewReadError> {
    let mut remaining = DESCRIPTOR_BYTES;
    load_animations_with_budget(session, key, catalog, context, &mut remaining).await
}

async fn load_animations_with_budget(
    session: &ProjectSessionHandle,
    key: PreviewKey,
    catalog: &db::ResourceCatalog,
    context: &OperationContext,
    budget: &mut u64,
) -> Result<Vec<ModelPreviewAnimation>, PreviewReadError> {
    checkpoint(context)?;
    // Only an exact generated baseline associates clips with a model. Paths and names are
    // never identities, and edited/new model versions must not inherit an old rig's clips.
    let mut records = BTreeSet::new();
    for edge in &catalog.dependencies {
        checkpoint(context)?;
        if edge.target == key.model.asset
            && edge.pinned_revision == key.model.revision
            && catalog
                .assets
                .get(&edge.source)
                .is_some_and(|asset| asset.kind == AssetKind::Custom(IMPORT_RECORD_KIND.into()))
        {
            records.insert(edge.source);
            if records.len() > MAX_IMPORT_RECORDS {
                return Err("模型关联导入记录超过预览预算".into());
            }
        }
    }

    let mut versions = BTreeSet::new();
    for id in records {
        checkpoint(context)?;
        let revision = catalog
            .assets
            .get(&id)
            .and_then(|asset| asset.current_revision)
            .ok_or("导入记录没有版本")?;
        let bytes = read_header(
            session,
            key,
            catalog,
            ResourceVersion {
                asset: id,
                revision,
            },
            budget,
            context,
        )
        .await?;
        let record = ImportRecord::decode(&bytes).map_err(|e| e.to_string())?;
        if !record.source_map.mappings.iter().any(|mapping| {
            mapping.target.asset == key.model.asset
                && mapping.target.baseline_revision == key.model.revision
        }) {
            continue;
        }
        for mapping in record.source_map.mappings {
            let target = mapping.target;
            if catalog
                .assets
                .get(&target.asset)
                .is_some_and(|asset| asset.kind == AssetKind::Animation)
            {
                let revision = target.baseline_revision.ok_or("动画来源没有精确版本")?;
                versions.insert(ResourceVersion {
                    asset: target.asset,
                    revision,
                });
                if versions.len() > MAX_ANIMATIONS {
                    return Err("模型动画数量超过预览预算".into());
                }
            }
        }
    }
    let mut result = Vec::new();
    for version in versions {
        let bytes = read_header(session, key, catalog, version, budget, context).await?;
        let document = AssetDocument::decode(&bytes).map_err(|e| e.to_string())?;
        document.validate().map_err(|e| e.to_string())?;
        let AssetData::Animation(clip) = document.data else {
            return Err("动画来源资源类型不匹配".into());
        };
        result.push(ModelPreviewAnimation {
            version,
            clip: Arc::new(clip),
        });
    }
    Ok(result)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::tests::{controller_fixture, drain_scene_tasks};
    use super::*;

    #[test]
    fn model_preview_waits_for_in_flight_thumbnail_then_takes_read_priority() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewReadPriority");
        let initial = controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            "Mesh.glb".into(),
        );
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let asset = controller.material_preview_models()[0].0;
        let before = controller.image_authority_for_test();
        controller.set_visible_asset_thumbnails(&[asset]);
        assert!(controller.request_idle_asset_thumbnail());
        assert!(controller.previews.asset_thumbnails.read_in_flight());
        controller.request_model_preview(asset);
        assert!(
            controller.previews.model_previews.interest.key().is_none(),
            "metadata queries must wait for the same resource-session admission as blob reads"
        );
        assert!(
            controller.previews.model_previews.is_pending(),
            "a wanted model without a key must keep polling and hold read priority"
        );
        assert!(
            controller.previews.model_previews.pending.is_none(),
            "a new model reader must wait for the already-dispatched thumbnail receipt"
        );
        assert!(!controller.request_idle_asset_thumbnail());
        wait_preview(&mut controller, asset);
        assert!(controller.model_preview_error(asset).is_none());
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn model_preview_metadata_refresh_does_not_query_during_its_own_read() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewOwnRead");
        let asset = import_splat(&mut controller, "Own.splat", true);
        controller.request_model_preview(asset);
        let key = controller
            .previews.model_previews
            .pending
            .expect("reader dispatched");
        let cancellation = controller.previews.model_previews.read.token().unwrap();
        controller.request_model_preview(asset);
        assert!(
            !cancellation.is_cancelled(),
            "unchanged demand must not cancel its own read"
        );
        assert!(!controller.refresh_model_preview());
        assert_eq!(controller.previews.model_previews.interest.key(), Some(key));
        assert!(controller.model_preview_error(asset).is_none());
        wait_preview(&mut controller, asset);
        assert!(controller.model_preview_data(asset).is_some());
    }

    #[test]
    fn model_preview_busy_before_key_is_available_remains_pollable() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewMetadataBusy");
        let asset = import_splat(&mut controller, "Metadata.splat", true);
        controller.previews.model_previews.interest.request(
            asset,
            controller.current_project_id(),
            controller.document_revision,
        );
        controller.previews.model_previews.read_failed(
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "current explorer snapshot",
                "metadata session occupied",
            )
            .into(),
        );
        assert!(controller.previews.model_previews.interest.key().is_none());
        assert!(controller.previews.model_previews.is_pending());
        assert!(controller.model_preview_error(asset).is_none());
        assert!(!controller.start_model_preview());
        controller.previews.model_previews.interest.fail(
            PreviewReadError::Busy("metadata session occupied".into()),
            Instant::now() - Duration::from_millis(101),
        );
        controller.poll_model_preview();
        assert!(controller.previews.model_previews.interest.key().is_some());
        wait_preview(&mut controller, asset);
    }

    #[test]
    fn effect_snapshot_retries_only_current_read_conflicts() {
        let error = || {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "read snapshot",
                "publication advanced",
            )
        };
        assert!(matches!(
            effect_snapshot_error(true, error()),
            PreviewReadError::Busy(_)
        ));
        assert!(matches!(
            effect_snapshot_error(false, error()),
            PreviewReadError::Failed(_)
        ));
    }

    #[test]
    fn model_preview_busy_read_retries_but_budget_failure_is_terminal() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewBusy");
        let asset = import_splat(&mut controller, "Busy.splat", true);
        controller.previews.model_previews.interest.request(
            asset,
            controller.current_project_id(),
            controller.document_revision,
        );
        controller.refresh_model_preview();
        let before = controller.image_authority_for_test();
        controller.previews.model_previews.read_failed(
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "read resource blob",
                "resource session occupied",
            )
            .into(),
        );
        assert!(controller.model_preview_error(asset).is_none());
        assert!(controller.previews.model_previews.is_pending());
        assert!(
            !controller.start_model_preview(),
            "backoff must prevent a tight retry loop"
        );
        controller.previews.model_previews.interest.fail(
            PreviewReadError::Busy("resource session occupied".into()),
            Instant::now() - Duration::from_millis(101),
        );
        assert!(controller.start_model_preview());
        wait_preview(&mut controller, asset);
        assert_eq!(controller.previews.model_previews.interest.retry_count(), 0);
        assert_eq!(controller.image_authority_for_test(), before);

        controller.previews.model_previews.interest.retry(asset);
        controller.previews.model_previews.read_failed(
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::BudgetExceeded,
                "read resource blob",
                "resource bytes",
            )
            .into(),
        );
        assert_eq!(
            controller.model_preview_error(asset),
            Some("resource bytes")
        );
        assert!(!controller.previews.model_previews.is_pending());
        assert!(!controller.start_model_preview());
        assert!(controller.previews.model_previews.interest.retry_due(Instant::now()));
    }

    #[test]
    #[ignore = "reads an explicit local project; optional real GPU validation"]
    fn model_preview_existing_project_read_only() {
        let root = std::path::PathBuf::from(
            std::env::var_os("CELL_MODEL_PREVIEW_PROJECT_PATH")
                .expect("set CELL_MODEL_PREVIEW_PROJECT_PATH"),
        );
        let mut controller = ProjectController::new();
        let initial = controller
            .apply_startup(DesktopProjectStartup::parse(
                Some(root.as_os_str()),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        assert!(initial.error_code.is_none(), "{}", initial.status);
        let deadline = Instant::now() + Duration::from_secs(120);
        while controller.has_pending_operation() {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{}", result.status);
            }
            assert!(Instant::now() < deadline, "project open timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!controller.has_project_write_access());
        let session = controller.session.clone().unwrap();
        let catalog = session.current_catalog().unwrap();
        let revision =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        let models = catalog
            .assets
            .values()
            .filter(|asset| asset.kind == AssetKind::Model)
            .collect::<Vec<_>>();
        assert!(!models.is_empty(), "project contains no saved Model");
        for asset in models {
            controller.clear_model_preview();
            let folder = asset
                .path
                .as_str()
                .rsplit_once('/')
                .map(|(parent, _)| parent);
            let visible = catalog
                .assets
                .values()
                .filter(|candidate| {
                    candidate
                        .path
                        .as_str()
                        .rsplit_once('/')
                        .map(|(parent, _)| parent)
                        == folder
                })
                .map(|asset| asset.id)
                .collect::<Vec<_>>();
            controller.set_visible_asset_thumbnails(&visible);
            controller.request_idle_asset_thumbnail();
            controller.set_visible_images(&visible);
            controller.request_model_preview(asset.id);
            let deadline = Instant::now() + Duration::from_secs(120);
            let data = loop {
                controller.poll_async();
                assert!(
                    controller.model_preview_error(asset.id).is_none(),
                    "{}: {:?}",
                    asset.display_name,
                    controller.model_preview_error(asset.id)
                );
                if let Some(data) = controller.model_preview_data(asset.id) {
                    break data;
                }
                controller.refresh_image_cache();
                controller.set_visible_asset_thumbnails(&visible);
                controller.request_idle_asset_thumbnail();
                assert!(
                    Instant::now() < deadline,
                    "{}: model controller loading timed out",
                    asset.display_name
                );
                std::thread::sleep(Duration::from_millis(1));
            };
            let ModelPreviewData::Mesh {
                snapshot,
                animations,
            } = data.as_ref()
            else {
                panic!("mesh expected")
            };
            eprintln!(
                "{} {}: resources={} materials={} textures={} blocks={} bytes={} clips={:?}",
                asset.display_name,
                asset.id,
                snapshot.models.len(),
                snapshot.materials.len(),
                snapshot.textures.len(),
                snapshot.blocks.len(),
                snapshot.stats.unique_resource_bytes,
                animations
                    .iter()
                    .map(|a| (&a.clip.clip.name, a.clip.clip.duration))
                    .collect::<Vec<_>>()
            );
            if std::env::var("CELL_MODEL_PREVIEW_GPU").as_deref() == Ok("1") {
                crate::model_preview::ModelPreview::verify_loaded_on_gpu(data.as_ref());
            }
        }
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision.value()
        );
        assert_eq!(session.current_catalog().unwrap(), catalog);
    }

    #[test]
    #[ignore = "explicit read-only real-project timing; requires a GPU"]
    fn model_open_stage_timings() {
        let root = std::path::PathBuf::from(
            std::env::var_os("CELL_MODEL_PREVIEW_PROJECT_PATH").expect("project path"),
        );
        let open = Instant::now();
        let provider = cell_project::DesktopProjectStoreProvider::new();
        let session: ProjectSessionHandle = pollster::block_on(
            crate::project_controller::document_project::open_v3_session(
                &provider,
                cell_project::ProjectLocator::DesktopPath(root),
                ProjectAccessMode::ReadOnly,
            ),
        )
        .unwrap();
        let catalog = session.current_catalog().unwrap();
        let revision =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        eprintln!(
            "MODEL_OPEN_TIMING {}",
            serde_json::json!({"project_open_ms":open.elapsed().as_secs_f64()*1000.})
        );
        let asset = catalog
            .assets
            .values()
            .filter(|a| a.kind == AssetKind::Model)
            .max_by_key(|a| {
                catalog.revisions[&a.current_revision.unwrap()]
                    .blobs
                    .iter()
                    .map(|b| b.len)
                    .sum::<u64>()
            })
            .expect("Model");
        for round in 0..3 {
            let start = Instant::now();
            let data = pollster::block_on(load_preview(
                session.clone(),
                PreviewKey {
                    project: catalog.project_id,
                    project_revision: revision,
                    generation: 0,
                    model: AssetRef {
                        asset: asset.id,
                        revision: asset.current_revision,
                    },
                },
            ))
            .unwrap();
            eprintln!(
                "MODEL_OPEN_TIMING {}",
                serde_json::json!({"round":round,"source_read_validate_ms":start.elapsed().as_secs_f64()*1000.})
            );
            crate::model_preview::ModelPreview::benchmark_loaded_on_gpu(data.as_ref(), round);
        }
        assert_eq!(session.current_catalog().unwrap(), catalog);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision.value()
        );
    }

    fn splat() -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [0_f32, 0., 0., 0.1, 0.2, 0.3] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([220, 100, 40, 255, 255, 128, 128, 128]);
        bytes
    }
    fn import_splat(controller: &mut ProjectController, name: &str, gui: bool) -> AssetId {
        import_gaussian(controller, name, splat(), gui)
    }
    fn import_gaussian(
        controller: &mut ProjectController,
        name: &str,
        bytes: Vec<u8>,
        gui: bool,
    ) -> AssetId {
        let project = controller.current_project_id().unwrap();
        let destination = ProjectEntryRef::Project { id: project };
        let initial = if gui {
            controller.import_gaussian_file(project, destination, name.into(), bytes)
        } else {
            controller.execute(
                ProjectCommand::ImportFiles {
                    destination,
                    files: vec![ProjectImportFile {
                        name: name.into(),
                        bytes,
                    }],
                },
                "headless Gaussian import",
                CommandCompletionEffects::default(),
            )
        };
        assert!(
            drain_scene_tasks(controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let catalog = controller.current_catalog().unwrap();
        let asset = catalog
            .assets
            .values()
            .find(|asset| asset.display_name == name)
            .unwrap();
        assert_eq!(asset.kind, AssetKind::Custom("gaussian-splat".into()));
        asset.id
    }
    fn wait_preview(controller: &mut ProjectController, asset: AssetId) -> Arc<ModelPreviewData> {
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            controller.poll_async();
            assert!(
                controller.model_preview_error(asset).is_none(),
                "{:?}",
                controller.model_preview_error(asset)
            );
            if let Some(data) = controller.model_preview_data(asset) {
                return data;
            }
            assert!(std::time::Instant::now() < deadline, "model reader stalled");
            std::thread::yield_now();
        }
    }
    #[test]
    fn model_preview_single_click_pinned_open_and_pbr_snapshot_are_view_only() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewMesh");
        let initial = controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            "Mesh.glb".into(),
        );
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let asset = controller.material_preview_models()[0].0;
        let before = controller.image_authority_for_test();
        let selected =
            controller.select_browser_asset(&browser_entry("project", asset.to_string()));
        assert!(selected.error_code.is_none());
        assert_eq!(
            controller.active_document(),
            Some((asset, EditorKind::Model))
        );
        assert!(!controller.image_document_is_pinned(asset));
        controller.request_model_preview(asset);
        let data = wait_preview(&mut controller, asset);
        let ModelPreviewData::Mesh {
            snapshot,
            animations,
        } = data.as_ref()
        else {
            panic!("mesh expected")
        };
        assert_eq!(snapshot.root.asset, asset);
        assert_eq!(snapshot.materials.len(), 2);
        assert!(animations.is_empty());
        controller.clear_model_preview();
        assert!(controller.model_preview_data(asset).is_none());
        controller.request_model_preview(asset);
        let restored = wait_preview(&mut controller, asset);
        assert!(Arc::ptr_eq(&data, &restored));
        controller.forget_model_preview(asset);
        controller.request_model_preview(asset);
        assert!(!Arc::ptr_eq(&data, &wait_preview(&mut controller, asset)));
        controller.handle(
            "project",
            ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        );
        assert!(controller.image_document_is_pinned(asset));
        assert_eq!(controller.image_authority_for_test(), before);
    }
    #[test]
    fn model_preview_gaussian_gui_and_headless_import_use_same_source_and_no_view_writes() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewGaussian");
        let gui = import_splat(&mut controller, "Gui.splat", true);
        let headless = import_splat(&mut controller, "Headless.splat", false);
        let before = controller.image_authority_for_test();
        let preparations = controller.resource_cache.stats().preparations;
        let mut clouds = Vec::new();
        for asset in [gui, headless] {
            controller.select_browser_asset(&browser_entry("project", asset.to_string()));
            assert_eq!(
                controller.active_document(),
                Some((asset, EditorKind::Model))
            );
            controller.request_model_preview(asset);
            let data = wait_preview(&mut controller, asset);
            let ModelPreviewData::Gaussian(cloud) = data.as_ref() else {
                panic!("Gaussian expected")
            };
            assert_eq!(cloud.len(), 1);
            clouds.push(cloud.cloud.clone());
        }
        assert!(Arc::ptr_eq(&clouds[0], &clouds[1]));
        assert_eq!(
            controller.resource_cache.stats().preparations,
            preparations + 1
        );
        assert_eq!(controller.image_authority_for_test(), before);
    }
    #[test]
    fn scene_and_model_preview_share_one_authorized_gaussian_cloud() {
        let (_directory, mut controller) = controller_fixture("SharedSceneGaussian");
        let initial = controller.create_asset(None, ProjectAssetTemplate::Scene);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let scene = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Scene)
            .unwrap()
            .id;
        let gaussian = import_splat(&mut controller, "Shared.splat", true);
        controller.select_browser_asset(&browser_entry("project", scene.to_string()));
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.scene_snapshot().is_none() {
            controller.poll_async();
            assert!(Instant::now() < deadline, "Scene load timed out");
            std::thread::yield_now();
        }
        let target = controller.scene_drop_target_id().unwrap();
        let placed =
            controller.scene_drop_resource(&target, browser_entry("project", gaussian.to_string()));
        assert!(
            drain_scene_tasks(&mut controller, placed)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let scene_cloud = controller
            .scene_snapshot()
            .unwrap()
            .gaussians
            .values()
            .next()
            .unwrap()
            .clone();
        let preparations = controller.resource_cache.stats().preparations;
        controller.request_model_preview(gaussian);
        let preview = wait_preview(&mut controller, gaussian);
        let ModelPreviewData::Gaussian(preview_cloud) = preview.as_ref() else {
            panic!("Gaussian preview expected")
        };
        assert!(Arc::ptr_eq(&scene_cloud, &preview_cloud.cloud));
        assert_eq!(controller.resource_cache.stats().preparations, preparations);
    }
    #[test]
    fn model_preview_ksplat_import_command_preview_undo_redo_and_reopen() {
        let (directory, mut controller) = controller_fixture("ModelPreviewKsplat");
        let mut bytes = vec![0_u8; 1024 + 44];
        bytes[4..8].copy_from_slice(&1_u32.to_le_bytes());
        for (axis, value) in [0.1_f32, 0.2, 0.3].into_iter().enumerate() {
            bytes[1036 + axis * 4..1040 + axis * 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[1048..1052].copy_from_slice(&[220, 100, 40, 128]);
        bytes[1052..1056].copy_from_slice(&1_f32.to_le_bytes());
        let gui = import_gaussian(&mut controller, "Gui.KSPLAT", bytes.clone(), true);
        let headless = import_gaussian(&mut controller, "Headless.ksplat", bytes, false);
        let initial = controller.execute(
            ProjectCommand::Undo,
            "Undo KSplat",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|value| value.error_code.is_none())
        );
        assert!(
            !controller
                .current_catalog()
                .unwrap()
                .assets
                .contains_key(&headless)
        );
        let initial = controller.execute(
            ProjectCommand::Redo,
            "Redo KSplat",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|value| value.error_code.is_none())
        );
        let before = controller.image_authority_for_test();
        let mut fingerprints = Vec::new();
        for asset in [gui, headless] {
            controller.select_browser_asset(&browser_entry("project", asset.to_string()));
            assert_eq!(
                controller.active_document(),
                Some((asset, EditorKind::Model))
            );
            controller.request_model_preview(asset);
            let data = wait_preview(&mut controller, asset);
            let ModelPreviewData::Gaussian(cloud) = data.as_ref() else {
                panic!("Gaussian expected")
            };
            assert_eq!(cloud.len(), 1);
            assert_eq!(cloud.splats()[0].opacity, 128. / 255.);
            fingerprints.push(cloud.fingerprint());
        }
        assert_eq!(fingerprints[0], fingerprints[1]);
        assert_eq!(controller.image_authority_for_test(), before);
        // Accepted imports are visible to this session; a new reader needs the saved root.
        let saved = controller.save_project();
        let outcomes = drain_scene_tasks(&mut controller, saved);
        assert!(
            outcomes.iter().all(|value| value.error_code.is_none()),
            "{outcomes:?}"
        );
        drop(controller);
        let mut reopened = ProjectController::new();
        let initial = reopened
            .apply_startup(DesktopProjectStartup::parse(
                Some(directory.path().join("ModelPreviewKsplat.cell").as_os_str()),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        assert!(
            drain_scene_tasks(&mut reopened, initial)
                .iter()
                .all(|value| value.error_code.is_none())
        );
        reopened.request_model_preview(gui);
        let data = wait_preview(&mut reopened, gui);
        let ModelPreviewData::Gaussian(cloud) = data.as_ref() else {
            panic!("Gaussian expected")
        };
        assert_eq!(cloud.fingerprint(), fingerprints[0]);
    }
    #[test]
    fn model_preview_loads_exact_imported_node_and_skin_animation_baselines() {
        for (name, bytes, skinned) in [
            (
                "Node",
                crate::model_preview_fixtures::animated_fixture(),
                false,
            ),
            (
                "Skin",
                crate::model_preview_fixtures::skinned_fixture(),
                true,
            ),
        ] {
            let (_directory, mut controller) = controller_fixture(&format!("ModelPreview{name}"));
            let initial = controller.scene_import_glb(bytes, format!("{name}.glb"));
            let outcomes = drain_scene_tasks(&mut controller, initial);
            assert!(
                outcomes.iter().all(|result| result.error_code.is_none()),
                "{name} import outcomes: {:?}",
                outcomes
                    .iter()
                    .map(|result| (&result.status, result.error_code))
                    .collect::<Vec<_>>()
            );
            let asset = controller.material_preview_models()[0].0;
            let before = controller.image_authority_for_test();
            controller.request_model_preview(asset);
            let data = wait_preview(&mut controller, asset);
            let ModelPreviewData::Mesh {
                snapshot,
                animations,
            } = data.as_ref()
            else {
                panic!("mesh expected")
            };
            assert!(
                !animations.is_empty(),
                "imported clips must be associated through exact ImportRecord identity"
            );
            let model = snapshot.models.get(&snapshot.root).unwrap();
            assert_eq!(model.skinning.is_some(), skinned);
            for animation in animations {
                assert!(animation.clip.clip.duration > 0.);
                assert!(
                    animation
                        .clip
                        .clip
                        .tracks
                        .iter()
                        .all(|track| model.nodes.iter().any(|node| node.id == track.node))
                );
            }
            assert_eq!(controller.image_authority_for_test(), before);
        }
    }
    #[test]
    fn model_preview_close_and_model_switch_discard_old_receipt() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewStale");
        let first = import_splat(&mut controller, "First.splat", true);
        let second = import_splat(&mut controller, "Second.splat", true);
        controller.request_model_preview(first);
        let key = controller.previews.model_previews.pending.unwrap();
        let cancellation = controller.previews.model_previews.read.token().unwrap();
        controller.close_document(first);
        assert!(cancellation.is_cancelled());
        assert!(
            controller.previews.model_previews.read_in_flight(),
            "cancel must not release the unread receipt slot"
        );
        assert!(!controller.previews.model_previews.interest.accepts(key));
        controller.request_model_preview(second);
        wait_preview(&mut controller, second);
        assert!(controller.model_preview_data(first).is_none());
        assert!(controller.model_preview_error(first).is_none());
    }
    #[test]
    fn model_preview_saved_gaussian_is_available_read_only_without_import_permission() {
        let (directory, mut writer) = controller_fixture("ModelPreviewReadOnly");
        let asset = import_splat(&mut writer, "Saved.splat", true);
        let author_before = writer.image_authority_for_test();
        writer.request_model_preview(asset);
        let accepted = wait_preview(&mut writer, asset);
        let ModelPreviewData::Gaussian(accepted_cloud) = accepted.as_ref() else {
            panic!("Gaussian expected")
        };
        assert_eq!(writer.image_authority_for_test(), author_before);
        // Reading the accepted source must not publish it; save before opening another reader.
        let saved = writer.save_project();
        let outcomes = drain_scene_tasks(&mut writer, saved);
        assert!(
            outcomes.iter().all(|value| value.error_code.is_none()),
            "{outcomes:?}"
        );
        let mut reader = ProjectController::new();
        let initial = reader
            .apply_startup(DesktopProjectStartup::parse(
                Some(
                    directory
                        .path()
                        .join("ModelPreviewReadOnly.cell")
                        .as_os_str(),
                ),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        assert!(
            drain_scene_tasks(&mut reader, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        let before = reader.image_authority_for_test();
        reader.request_model_preview(asset);
        let saved = wait_preview(&mut reader, asset);
        let ModelPreviewData::Gaussian(saved_cloud) = saved.as_ref() else {
            panic!("Gaussian expected")
        };
        assert_eq!(saved_cloud.version, accepted_cloud.version);
        assert_eq!(saved_cloud.fingerprint(), accepted_cloud.fingerprint());
        assert!(!reader.has_project_write_access());
        let project = reader.current_project_id().unwrap();
        let result = reader.import_gaussian_file(
            project,
            ProjectEntryRef::Project { id: project },
            "Denied.splat".into(),
            splat(),
        );
        assert!(result.status.contains("不可导入"));
        assert_eq!(reader.image_authority_for_test(), before);
    }
    #[test]
    fn model_preview_invalid_source_has_local_error_and_no_author_changes() {
        let (_directory, mut controller) = controller_fixture("ModelPreviewInvalid");
        let project = controller.current_project_id().unwrap();
        let initial = controller.import_gaussian_file(
            project,
            ProjectEntryRef::Project { id: project },
            "Invalid.ply".into(),
            b"ply\nformat ascii 1.0\nend_header\n".to_vec(),
        );
        drain_scene_tasks(&mut controller, initial);
        let asset = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.display_name == "Invalid.ply")
            .unwrap()
            .id;
        let before = controller.image_authority_for_test();
        controller.request_model_preview(asset);
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while controller.model_preview_error(asset).is_none() {
            controller.poll_async();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(controller.model_preview_data(asset).is_none());
        assert_eq!(controller.image_authority_for_test(), before);
    }
    #[test]
    fn model_and_animation_read_share_cancellation_after_first_blob() {
        use super::super::read_tasks::test_support::CancelAfterBlob;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_dir, mut controller) = controller_fixture("ModelReadCancellation");
        let imported = controller.scene_import_glb(
            crate::model_preview_fixtures::animated_fixture(),
            "Animated.glb".into(),
        );
        assert!(
            drain_scene_tasks(&mut controller, imported)
                .iter()
                .all(|r| r.error_code.is_none())
        );
        let asset = controller.material_preview_models()[0].0;
        let key = controller.model_preview_key(asset).unwrap();
        let session = controller.session.clone().unwrap();
        let catalog = session.current_catalog().unwrap();
        let before = controller.image_authority_for_test();
        for animations_only in [false, true] {
            let reads = Arc::new(AtomicUsize::new(0));
            let wrapped: ProjectSessionHandle = Arc::new(CancelAfterBlob {
                inner: session.clone(),
                reads: reads.clone(),
            });
            let context = OperationContext::default();
            let token = context.cancellation.clone();
            let result = pollster::block_on(async {
                if animations_only {
                    load_animations(&wrapped, key, &catalog, &context)
                        .await
                        .map(|_| ())
                } else {
                    load_preview_with_context(wrapped, key, context)
                        .await
                        .map(|_| ())
                }
            });
            assert!(
                matches!(result, Err(PreviewReadError::Cancelled)),
                "{result:?}"
            );
            assert!(token.is_cancelled());
            assert_eq!(reads.load(Ordering::SeqCst), 1);
        }
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn model_preview_and_thumbnail_load_imported_gltf_with_paged_materials_in_document_project() {
        let (_dir, mut controller) = controller_fixture("ModelPreviewGltfV3");
        let gltf_dir = tempfile::tempdir().unwrap();
        let bin: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        std::fs::write(gltf_dir.path().join("tri.bin"), &bin).unwrap();
        let gltf_json = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "material": 0 }] }],
            "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [0.8, 0.4, 0.2, 1.0] } }],
            "buffers": [{ "uri": "tri.bin", "byteLength": bin.len() }],
            "bufferViews": [{ "buffer": 0, "byteLength": bin.len() }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0.0, 0.0, 0.0],
                "max": [1.0, 1.0, 0.0]
            }]
        });
        let gltf_path = gltf_dir.path().join("tri.gltf");
        std::fs::write(&gltf_path, serde_json::to_vec(&gltf_json).unwrap()).unwrap();
        let source = crate::gltf_source::GltfSource::read_native(&gltf_path).unwrap();
        let project = controller.current_project_id().unwrap();
        let imported = controller.scene_import_source_into(
            source,
            Some(ProjectEntryRef::Project { id: project }),
        );
        assert!(
            drain_scene_tasks(&mut controller, imported)
                .iter()
                .all(|r| r.error_code.is_none())
        );
        let asset = controller.material_preview_models()[0].0;
        controller.request_model_preview(asset);
        let data = wait_preview(&mut controller, asset);
        let ModelPreviewData::Mesh { snapshot, .. } = data.as_ref() else {
            panic!("mesh expected")
        };
        assert_eq!(snapshot.root.asset, asset);
        assert_eq!(snapshot.models.len(), 1);
        assert_eq!(snapshot.materials.len(), 1);

        // Model thumbnails in V3 must also resolve paged materials cleanly.
        controller.clear_model_preview();
        controller.set_visible_asset_thumbnails(&[asset]);
        assert!(controller.request_idle_asset_thumbnail());
        let deadline = Instant::now() + Duration::from_secs(15);
        let ready = loop {
            controller.poll_async();
            if let Some((key, thumb_snapshot)) = controller.take_ready_asset_thumbnail() {
                break (key, thumb_snapshot);
            }
            assert!(
                Instant::now() < deadline,
                "V3 model thumbnail snapshot did not become ready"
            );
            std::thread::yield_now();
        };
        assert_eq!(ready.0.asset, asset);
        assert_eq!(ready.1.materials.len(), 1);
    }

    #[test]
    #[ignore = "reads an explicit local .gltf path via CELL_MODEL_PREVIEW_GLTF_PATH"]
    fn model_preview_external_gltf_path_end_to_end() {
        let gltf_path = std::path::PathBuf::from(
            std::env::var_os("CELL_MODEL_PREVIEW_GLTF_PATH")
                .expect("set CELL_MODEL_PREVIEW_GLTF_PATH"),
        );
        let (_dir, mut controller) = controller_fixture("ModelPreviewExternalGltf");
        let source = crate::gltf_source::GltfSource::read_native(&gltf_path).unwrap();
        let project = controller.current_project_id().unwrap();
        let imported = controller.scene_import_source_into(
            source,
            Some(ProjectEntryRef::Project { id: project }),
        );
        let outcomes = drain_scene_tasks(&mut controller, imported);
        assert!(
            outcomes.iter().all(|r| r.error_code.is_none()),
            "{outcomes:?}"
        );
        let asset = controller.material_preview_models()[0].0;
        controller.request_model_preview(asset);
        let data = wait_preview(&mut controller, asset);
        let ModelPreviewData::Mesh {
            snapshot,
            animations,
        } = data.as_ref()
        else {
            panic!("mesh expected")
        };
        assert_eq!(snapshot.root.asset, asset);
        assert!(!snapshot.models.is_empty());
        assert!(!snapshot.materials.is_empty());
        eprintln!(
            "external glTF preview OK: models={} materials={} textures={} blocks={} bytes={} clips={}",
            snapshot.models.len(),
            snapshot.materials.len(),
            snapshot.textures.len(),
            snapshot.blocks.len(),
            snapshot.stats.unique_resource_bytes,
            animations.len()
        );
    }
}
