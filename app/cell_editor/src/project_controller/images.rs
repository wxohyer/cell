//! Authorized, revision-scoped image reads and disposable, bounded display projections.

use super::*;
use crate::image_decode::{
    MAX_DECODED_BYTES, MAX_SOURCE_BYTES, decode_image_preview, preview_from_owned_rgba,
};
use cell_project::ProjectRevision;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

const CACHE_BYTES: usize = 128 * 1024 * 1024;
const CACHE_ENTRIES: usize = 256;
const VISIBLE_INTEREST_LIMIT: usize = 192;
const TRANSIENT_RETRIES: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ImageScope {
    project: ProjectId,
    revision: ProjectRevision,
    generation: u64,
}

#[derive(Clone)]
struct ImageResource {
    asset: AssetId,
    revision: AssetRevisionId,
    name: String,
    cell_texture: bool,
    blobs: Vec<db::BlobReference>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ImageRequestKey {
    scope: ImageScope,
    asset: AssetId,
    revision: AssetRevisionId,
    full: bool,
}

struct CachedImage {
    key: ImageRequestKey,
    preview: ImagePreview,
    touched: u64,
}

struct ImageTaskEvent {
    key: ImageRequestKey,
    result: Result<ImagePreview, ProjectSessionPortError>,
}

pub(super) struct ImageControllerState {
    tasks: ProjectTaskHost<ImageTaskEvent>,
    pending: Option<ImageRequestKey>,
    read: ReadTaskControl,
    scope: Option<ImageScope>,
    generation: u64,
    resources: BTreeMap<AssetId, ImageResource>,
    cache: BTreeMap<AssetId, CachedImage>,
    failures: BTreeMap<AssetId, (AssetRevisionId, String)>,
    retries: BTreeMap<AssetId, u8>,
    visible: Vec<AssetId>,
    pinned: BTreeSet<AssetId>,
    retry_pending: bool,
    scope_error: Option<String>,
    tick: u64,
}

impl Default for ImageControllerState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            pending: None,
            read: ReadTaskControl::default(),
            scope: None,
            generation: 0,
            resources: BTreeMap::new(),
            cache: BTreeMap::new(),
            failures: BTreeMap::new(),
            retries: BTreeMap::new(),
            visible: Vec::new(),
            pinned: BTreeSet::new(),
            retry_pending: false,
            scope_error: None,
            tick: 0,
        }
    }
}

impl ImageControllerState {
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
        self.retry_pending = true;
        true
    }

    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending() || self.retry_pending
    }

    pub(super) fn clear_failures(&mut self) {
        self.failures.clear();
        self.retries.clear();
        self.scope_error = None;
    }

    pub(super) fn reset(&mut self) {
        self.read.cancel();
        // Keep the one in-flight read until its completion is consumed. Repeated project switches
        // must not spawn an unbounded number of old decoders or retain their result caches.
        self.generation = self
            .generation
            .checked_add(1)
            .expect("image generation exhausted");
        self.scope = None;
        self.resources.clear();
        self.cache.clear();
        self.failures.clear();
        self.retries.clear();
        self.visible.clear();
        self.pinned.clear();
        self.retry_pending = false;
        self.scope_error = None;
    }

    fn cache_bytes(&self) -> usize {
        self.cache
            .values()
            .map(|entry| {
                entry.preview.thumbnail.pixels.len()
                    + if Arc::ptr_eq(
                        &entry.preview.thumbnail.pixels,
                        &entry.preview.preview.pixels,
                    ) {
                        0
                    } else {
                        entry.preview.preview.pixels.len()
                    }
            })
            .sum()
    }

    fn trim(&mut self, active: Option<AssetId>) {
        // A directory only needs small thumbnails. Retaining every source's full display raster
        // would thrash forever when the visible directory exceeds the CPU cache budget.
        for (asset, cached) in &mut self.cache {
            if Some(*asset) != active && cached.key.full {
                cached.key.full = false;
                cached.preview.preview = cached.preview.thumbnail.clone();
            }
        }
        while self.cache.len() > CACHE_ENTRIES || self.cache_bytes() > CACHE_BYTES {
            let victim = self
                .cache
                .iter()
                .filter(|(asset, _)| Some(**asset) != active)
                .min_by_key(|(asset, cached)| (self.visible.contains(asset), cached.touched))
                .map(|(asset, _)| *asset);
            let Some(victim) = victim else {
                break;
            };
            self.cache.remove(&victim);
        }
    }
}

impl ProjectController {
    #[cfg(test)]
    pub(crate) fn image_authority_for_test(
        &self,
    ) -> (ProjectRevision, cell_project::ProjectHistoryState) {
        let session = self.session.as_ref().expect("image test project");
        (
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation),
            session.history_state().unwrap(),
        )
    }

    pub fn image_document_is_pinned(&self, asset: AssetId) -> bool {
        self.images.pinned.contains(&asset)
    }
    pub(super) fn pin_image_document(&mut self, asset: AssetId) {
        self.images.pinned.insert(asset);
    }
    pub(super) fn forget_image_document(&mut self, asset: AssetId) {
        self.images.pinned.remove(&asset);
        if self
            .images
            .pending
            .as_ref()
            .is_some_and(|p| p.asset == asset && (p.full || !self.images.visible.contains(&asset)))
        {
            self.images.read.cancel();
        }
    }

    pub fn image_import_target(
        &self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> Result<(ProjectId, ProjectEntryRef), ProjectControllerOutcome> {
        if !self.can_modify_project() {
            return Err(outcome("当前项目不可导入图片"));
        }
        let project = self
            .current_project_id()
            .ok_or_else(|| outcome("请先打开项目"))?;
        Ok((project, self.resolve_destination(destination)?))
    }

    pub fn import_selected_images(
        &mut self,
        selected: crate::image_file_picker::SelectedImages,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(selected.project) {
            return outcome("项目已改变，未导入此前选择的图片");
        }
        let target = ProjectBrowserEntryRef {
            source_id: PROJECT_BROWSER_SOURCE_ID.into(),
            entry_key: entry_key(&selected.destination),
        };
        let current = match self.resolve_destination(Some(&target)) {
            Ok(target) => target,
            Err(error) => return error,
        };
        if current != selected.destination {
            return outcome("目标目录已改变，未导入图片");
        }
        // This is the same project command used by the non-window API. The file picker never
        // writes author content, and the session rechecks permissions and the complete batch.
        self.execute(
            ProjectCommand::ImportFiles {
                destination: current,
                files: selected.files,
            },
            "导入图片",
            CommandCompletionEffects::default(),
        )
    }

    /// Only these visible assets and the active image are scheduled; other author records are
    /// never decoded merely because they occur somewhere in the project's full catalog.
    pub fn set_visible_images(&mut self, assets: &[AssetId]) -> bool {
        let mut seen = BTreeSet::new();
        let visible: Vec<_> = assets
            .iter()
            .copied()
            .filter(|asset| seen.insert(*asset))
            .take(VISIBLE_INTEREST_LIMIT)
            .collect();
        if self.images.visible == visible {
            return false;
        }
        self.images.visible = visible;
        if self.images.pending.as_ref().is_some_and(|p| {
            !self.images.visible.contains(&p.asset)
                && !self.images.pinned.contains(&p.asset)
                && self.active_document != Some((p.asset, EditorKind::Asset))
        }) {
            self.images.read.cancel();
        }
        self.images.tick = self.images.tick.wrapping_add(1);
        for asset in &self.images.visible {
            if let Some(cached) = self.images.cache.get_mut(asset) {
                cached.touched = self.images.tick;
            }
        }
        self.refresh_image_cache();
        true
    }

    pub fn image_preview(&self, asset: AssetId) -> Option<&ImagePreview> {
        let cached = self.images.cache.get(&asset)?;
        (Some(cached.key.scope) == self.images.scope
            && Some(cached.key.scope.revision) == self.document_revision)
            .then_some(&cached.preview)
    }

    pub fn image_previews(&self) -> Vec<(AssetId, ImagePreview)> {
        self.images
            .cache
            .keys()
            .filter_map(|asset| self.image_preview(*asset).map(|p| (*asset, p.clone())))
            .collect()
    }

    pub fn image_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.images.scope_error.as_deref().or_else(|| {
            self.images
                .failures
                .get(&asset)
                .map(|(_, text)| text.as_str())
        })
    }

    pub(super) fn refresh_image_cache(&mut self) {
        if self.images.pending.as_ref().is_some_and(|p| {
            Some(p.scope.project) != self.current_project_id()
                || Some(p.scope.revision) != self.document_revision
        }) {
            self.images.read.cancel();
        }
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Image) {
            // Metadata queries share the blob-read session guard. Defer the whole refresh,
            // preserving accepted scope/cache, instead of discovering Busy and clearing them.
            self.images.retry_pending = true;
            return;
        }
        let Some(session) = self.session.clone() else {
            self.images.reset();
            return;
        };
        let snapshot = match session.current_explorer_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.images.cache.clear();
                self.images.scope = None;
                self.images.scope_error = Some(format!(
                    "当前项目无法读取图片：{}",
                    error.provider_message()
                ));
                self.images.retry_pending = false;
                return;
            }
        };
        let scope = ImageScope {
            project: session.manifest().project_id,
            revision: ProjectRevision::new(snapshot.generation),
            generation: self.images.generation,
        };
        if snapshot.project_id != scope.project {
            self.images.cache.clear();
            self.images.scope = None;
            self.images.scope_error = Some("图片查询返回了其他项目的快照".into());
            return;
        }
        let changed = self.images.scope != Some(scope);
        if changed {
            // Project revision also bounds the permission/read context. No decoded pixels from
            // an earlier authorization context remain visible while it is being revalidated.
            self.images.cache.clear();
            self.images.failures.clear();
            self.images.retries.clear();
            self.images.resources.clear();
            self.images.scope = Some(scope);
            self.images.retry_pending = false;
        }
        self.images.scope_error = None;
        if !changed && !self.images.resources.is_empty() {
            let active = self
                .active_document
                .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
            self.images.trim(active);
            self.start_next_image_read(session);
            return;
        }
        let catalog = match session.current_catalog() {
            Ok(catalog) => catalog,
            Err(error) => {
                self.images.cache.clear();
                self.images.resources.clear();
                self.images.scope_error =
                    Some(format!("图片目录不可用：{}", error.provider_message()));
                return;
            }
        };
        self.images.resources = catalog
            .assets
            .values()
            .filter(|record| is_raster_asset(&record.kind))
            .filter_map(|record| {
                let revision = record.current_revision?;
                let version = catalog.revisions.get(&revision)?;
                let name = record
                    .path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .unwrap_or(&record.display_name)
                    .to_owned();
                Some((
                    record.id,
                    ImageResource {
                        asset: record.id,
                        revision,
                        cell_texture: matches!(record.kind, AssetKind::Texture)
                            && !matches!(
                                name.rsplit('.')
                                    .next()
                                    .map(str::to_ascii_lowercase)
                                    .as_deref(),
                                Some("tga" | "hdr")
                            ),
                        name,
                        blobs: version.blobs.clone(),
                    },
                ))
            })
            .collect();
        self.images.cache.retain(|asset, cached| {
            self.images
                .resources
                .get(asset)
                .is_some_and(|r| r.revision == cached.key.revision)
        });
        self.images.failures.retain(|asset, (revision, _)| {
            self.images
                .resources
                .get(asset)
                .is_some_and(|r| r.revision == *revision)
        });
        let active = self
            .active_document
            .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
        self.images.trim(active);
        self.start_next_image_read(session);
    }

    fn start_next_image_read(&mut self, session: ProjectSessionHandle) {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Image) {
            self.images.retry_pending = true;
            return;
        }
        if self.images.tasks.is_pending()
            || self.images.pending.is_some()
            || self.images.scope_error.is_some()
        {
            return;
        }
        let Some(scope) = self.images.scope else {
            return;
        };
        let active = self
            .active_document
            .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
        let candidate = active
            .into_iter()
            .chain(self.images.visible.iter().copied())
            .find_map(|asset| {
                let resource = self.images.resources.get(&asset)?;
                let full = active == Some(asset);
                if self
                    .images
                    .cache
                    .get(&asset)
                    .is_some_and(|entry| !full || entry.key.full)
                    || self.images.failures.contains_key(&asset)
                {
                    return None;
                }
                Some((
                    resource.clone(),
                    ImageRequestKey {
                        scope,
                        asset,
                        revision: resource.revision,
                        full,
                    },
                ))
            });
        let Some((resource, key)) = candidate else {
            self.images.retry_pending = false;
            return;
        };
        self.images.pending = Some(key.clone());
        let context = self.images.read.begin(if key.full {
            cell_storage::OperationPriority::Normal
        } else {
            cell_storage::OperationPriority::Low
        });
        let worker_key = key.clone();
        match self.images.tasks.dispatch(move || async move {
            let result = read_preview_with_context(session, &worker_key, &resource, context).await;
            ImageTaskEvent {
                key: worker_key,
                result,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => self.images.retry_pending = false,
            Ok(ProjectTaskDispatch::Busy) => {
                self.images.pending = None;
                self.images.read.finish();
                self.images.retry_pending = true;
            }
            Err(error) => {
                self.images.pending = None;
                self.images.read.finish();
                self.images.failures.insert(
                    key.asset,
                    (key.revision, format!("图片读取任务未启动：{error}")),
                );
                self.images.retry_pending = true;
            }
        }
    }

    pub(super) fn poll_images(&mut self) -> Option<ProjectControllerOutcome> {
        if let Some(event) = self.images.tasks.poll() {
            let pending = self.images.pending.clone();
            if self.images.read.finish() {
                self.images.pending = None;
                self.images.retry_pending = true;
                self.refresh_image_cache();
                return Some(outcome("已丢弃取消的图片读取回执"));
            }
            match event {
                Ok(event) => {
                    // Refresh metadata before accepting the reply. This also restarts the current
                    // project queue after a completion belonging to a closed project is discarded.
                    self.refresh_image_metadata_after_read();
                    let current = Some(event.key.scope) == self.images.scope
                        && self
                            .images
                            .resources
                            .get(&event.key.asset)
                            .is_some_and(|r| r.revision == event.key.revision);
                    if current {
                        match event.result {
                            Ok(mut preview) => {
                                if !event.key.full {
                                    preview.preview = preview.thumbnail.clone();
                                }
                                self.images.tick = self.images.tick.wrapping_add(1);
                                self.images.cache.insert(
                                    event.key.asset,
                                    CachedImage {
                                        key: event.key.clone(),
                                        preview,
                                        touched: self.images.tick,
                                    },
                                );
                                self.images.failures.remove(&event.key.asset);
                                self.images.retries.remove(&event.key.asset);
                            }
                            Err(error) if error.code() == ProjectSessionErrorCode::Cancelled => {}
                            Err(error)
                                if matches!(
                                    error.code(),
                                    ProjectSessionErrorCode::Busy
                                        | ProjectSessionErrorCode::RevisionConflict
                                ) =>
                            {
                                let attempts =
                                    self.images.retries.entry(event.key.asset).or_default();
                                *attempts = attempts.saturating_add(1);
                                if *attempts >= TRANSIENT_RETRIES {
                                    self.images.failures.insert(
                                        event.key.asset,
                                        (
                                            event.key.revision,
                                            "图片读取暂时不可用，请刷新项目后重试".into(),
                                        ),
                                    );
                                }
                            }
                            Err(error) => {
                                self.images.failures.insert(
                                    event.key.asset,
                                    (event.key.revision, error.provider_message().into()),
                                );
                            }
                        }
                    }
                }
                Err(error) => {
                    if let Some(key) = pending.filter(|key| Some(key.scope) == self.images.scope) {
                        self.images.failures.insert(
                            key.asset,
                            (key.revision, format!("图片读取任务失败：{error}")),
                        );
                    }
                }
            }
            self.images.pending = None;
            self.refresh_image_cache();
            return Some(outcome("图片预览状态已更新"));
        }
        if self.images.retry_pending
            && !self.images.tasks.is_pending()
            && !self.model_previews.is_pending()
        {
            self.images.retry_pending = false;
            self.refresh_image_cache();
        }
        None
    }

    fn refresh_image_metadata_after_read(&mut self) {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Image) {
            self.images.retry_pending = true;
            return;
        }
        // Refresh without scheduling a duplicate of the completion that is being accepted.
        let Some(session) = self.session.as_ref() else {
            self.images.reset();
            return;
        };
        let Ok(snapshot) = session.current_explorer_snapshot() else {
            self.images.cache.clear();
            self.images.scope = None;
            return;
        };
        if self.images.scope.is_none_or(|scope| {
            scope.project != snapshot.project_id || scope.revision.value() != snapshot.generation
        }) || self.document_revision != Some(ProjectRevision::new(snapshot.generation))
        {
            // `pending` remains set while metadata is refreshed, preventing a duplicate read
            // from being scheduled before this completion has been accepted or discarded.
            self.refresh();
        }
    }
}

fn image_error(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "image preview",
        message,
    )
}

async fn read_block(
    session: &ProjectSessionHandle,
    key: &ImageRequestKey,
    reference: &db::BlobReference,
    budget: u64,
    context: &OperationContext,
) -> Result<Vec<u8>, ProjectSessionPortError> {
    super::read_tasks::checkpoint(context)?;
    if reference.len > budget {
        return Err(image_error(format!(
            "图片数据超过读取上限（{} MiB）",
            budget / 1024 / 1024
        )));
    }
    let result = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: key.scope.project,
                asset: key.asset,
                revision: key.revision,
                role: reference.role.clone(),
                max_bytes: budget,
                expected_project_revision: Some(key.scope.revision),
            },
            context.clone().with_budget(budget),
        )
        .await?;
    if result.project != key.scope.project
        || result.project_revision != key.scope.revision
        || result.asset != key.asset
        || result.revision != key.revision
        || result.role != reference.role
        || result.blob != reference.blob
        || result.bytes.len() as u64 != reference.len
        || db::BlobId::for_bytes(&result.bytes) != reference.blob
    {
        return Err(image_error("图片读取返回的资源身份、版本或摘要不匹配"));
    }
    super::read_tasks::checkpoint(context)?;
    Ok(result.bytes)
}

async fn read_preview_with_context(
    session: ProjectSessionHandle,
    key: &ImageRequestKey,
    resource: &ImageResource,
    context: OperationContext,
) -> Result<ImagePreview, ProjectSessionPortError> {
    super::read_tasks::checkpoint(&context)?;
    debug_assert_eq!(resource.asset, key.asset);
    let content = resource
        .blobs
        .iter()
        .find(|blob| blob.role == "content")
        .ok_or_else(|| image_error("图片没有可读取的内容块"))?;
    let limit = if resource.cell_texture {
        cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64
    } else {
        MAX_SOURCE_BYTES
    };
    let bytes = read_block(&session, key, content, limit, &context).await?;
    if !resource.cell_texture {
        let preview = decode_image_preview(&bytes, &resource.name).map_err(image_error);
        super::read_tasks::checkpoint(&context)?;
        return preview;
    }
    let document = cell_3d::asset::AssetDocument::decode(&bytes)
        .map_err(|e| image_error(format!("Cell 贴图描述无效：{e}")))?;
    let auxiliary = resource
        .blobs
        .iter()
        .filter(|blob| blob.role != "content")
        .cloned()
        .collect::<Vec<_>>();
    document
        .validate_blob_manifest(&auxiliary)
        .map_err(|e| image_error(format!("Cell 贴图块清单无效：{e}")))?;
    let cell_3d::asset::AssetData::Texture(texture) = &document.data else {
        return Err(image_error("资源不是 Cell 贴图"));
    };
    let mip = texture
        .mips
        .first()
        .ok_or_else(|| image_error("Cell 贴图没有 base mip"))?;
    if u64::from(mip.width) * u64::from(mip.height) * 4 > MAX_DECODED_BYTES {
        return Err(image_error("Cell 贴图超过解码预算"));
    }
    let roles: BTreeSet<_> = mip.chunks.iter().map(|chunk| chunk.role.as_str()).collect();
    let mut blocks = BTreeMap::new();
    let mut remaining = MAX_DECODED_BYTES;
    for block in texture
        .blocks
        .iter()
        .filter(|block| roles.contains(block.role.as_str()))
    {
        let reference = resource
            .blobs
            .iter()
            .find(|blob| blob.role == block.role)
            .ok_or_else(|| image_error("Cell 贴图缺少像素块"))?;
        let bytes = read_block(&session, key, reference, remaining, &context).await?;
        remaining = remaining
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| image_error("Cell 贴图超过读取预算"))?;
        blocks.insert(block.role.clone(), bytes);
    }
    let decoded = texture
        .decode_mip(0, MAX_DECODED_BYTES, |block| {
            blocks.get(&block.role).map(Vec::as_slice)
        })
        .map_err(|e| image_error(format!("Cell 贴图像素无效：{e}")))?;
    drop(blocks);
    let mut preview = preview_from_owned_rgba(
        decoded.rgba8,
        decoded.width,
        decoded.height,
        "Cell Texture",
        "RGBA8",
    )
    .map_err(image_error)?;
    if texture.mips.len() > 1 {
        if !preview.note.is_empty() {
            preview.note.push_str(" · ");
        }
        preview
            .note
            .push_str(&format!("Base mip · 共 {} 级 mip", texture.mips.len()));
    }
    super::read_tasks::checkpoint(&context)?;
    Ok(preview)
}
