//! Authorized, revision-scoped image reads and disposable, bounded display projections.

use super::*;
use crate::image_decode::{
    MAX_DECODED_BYTES, MAX_SOURCE_BYTES, decode_image_preview_for_interest, preview_from_owned_rgba,
};
use asset_preview::image_request::{ImagePreviewInterest, ImageRequestKey, ImageScope};
use cell_project::ProjectRevision;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[derive(Clone)]
struct ImageResource {
    asset: AssetId,
    revision: AssetRevisionId,
    name: String,
    cell_texture: bool,
    blobs: Vec<db::BlobReference>,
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
    view: ImagePreviewInterest,
    retry_pending: bool,
    scope_error: Option<String>,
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
            view: ImagePreviewInterest::default(),
            retry_pending: false,
            scope_error: None,
        }
    }
}

impl ImageControllerState {
    // Directory pages can arrive at the same project revision.
    pub(super) fn invalidate_catalog_projection(&mut self) {
        self.resources.clear();
    }

    pub(super) fn qualified_scope(&self) -> Option<ImageScope> {
        self.scope.filter(|_| self.scope_error.is_none())
    }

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
        self.view.clear_failures();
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
        self.view.reset();
        self.retry_pending = false;
        self.scope_error = None;
    }

    fn trim(&mut self, active: Option<AssetId>) {
        self.view.trim(active);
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
        self.previews.images.view.is_pinned(asset)
    }
    pub(super) fn pin_image_document(&mut self, asset: AssetId) {
        self.previews.images.view.pin(asset);
    }
    pub(super) fn forget_image_document(&mut self, asset: AssetId) {
        self.previews.images.view.unpin(asset);
        if self
            .previews.images
            .pending
            .as_ref()
            .is_some_and(|p| p.asset == asset && (p.full || !self.previews.images.view.is_visible(asset)))
        {
            self.previews.images.read.cancel();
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

    pub(super) fn import_document_preview_files(
        &mut self,
        destination: ProjectEntryRef,
        files: Vec<cell_project::ProjectImportFile>,
        label: &str,
    ) -> ProjectControllerOutcome {
        self.import_document_preview_files_checked(destination, files, label, |_| Ok(()))
    }

    pub(super) fn import_document_preview_files_checked(
        &mut self,
        destination: ProjectEntryRef,
        files: Vec<cell_project::ProjectImportFile>,
        label: &str,
        validate: fn(&[cell_project::ProjectImportFile]) -> Result<(), String>,
    ) -> ProjectControllerOutcome {
        use cell_id::IdGeneratorExt;
        const OP: &str = "导入预览资源";
        if !self.can_modify_project() {
            return outcome("当前项目不可导入预览资源");
        }
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        let Some(document) = session.document_session() else {
            return outcome("当前工程没有文档资源导入端口");
        };
        if let Err(message) = crate::image_file_picker::validate_document_preview_sizes(&files) {
            return scene_controller_error(ProjectSessionErrorCode::BudgetExceeded, message);
        }
        let revision = match document.current_revision() {
            Ok(revision) => revision,
            Err(error) => return scene_port_outcome(error),
        };
        let project = session.manifest().project_id;
        if matches!(destination, ProjectEntryRef::Project { id } if id != project) {
            return outcome("目标工程已改变，未导入预览资源");
        }
        let mut ids = cell_id::SystemIdGenerator;
        let command_id = ids.generate();
        let generation = self.session_binding_generation;
        let label = label.to_owned();
        let pending = format!("{label}…");
        self.dispatch_task(
            move || async move {
                if let Err(error) = validate(&files) {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(error));
                }
                let resources = files
                    .into_iter()
                    .map(|file| {
                        cell_project::ProjectDocumentResourceImport::raw_preview_source(
                            file,
                            &destination,
                            ids.generate(),
                            ids.generate(),
                        )
                    })
                    .collect::<Result<Vec<_>, _>>();
                let resources = match resources {
                    Ok(resources) => resources,
                    Err(error) => {
                        return ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(format!(
                            "无法导入预览资源批次：{error}"
                        )));
                    }
                };
                let command = ProjectCommand::ImportDocumentResources { resources };
                let result = crate::session_api::execute_document_resource_command(
                    session
                        .document_session()
                        .expect("captured document project"),
                    revision,
                    command_id,
                    command,
                )
                .await
                .map(|(result, _)| result)
                .map_err(|failure| match failure.ticket {
                    Some(ticket) => ProjectSessionPortError::new(
                        failure.error.code(),
                        OP,
                        format!(
                            "{}；请按原票据核实：{}",
                            failure.error,
                            serde_json::to_string(&ticket)
                                .expect("original resource command ticket")
                        ),
                    ),
                    None => failure.error,
                });
                ProjectTaskEvent::PackageImportCompleted {
                    project,
                    session,
                    generation,
                    label,
                    result,
                }
            },
            pending,
        )
    }

    /// Only these visible assets and the active image are scheduled; other author records are
    /// never decoded merely because they occur somewhere in the project's full catalog.
    pub fn set_visible_images(&mut self, assets: &[AssetId]) -> bool {
        if !self.previews.images.view.set_visible(assets) {
            return false;
        }
        if self.previews.images.pending.as_ref().is_some_and(|p| {
            !self.previews.images.view.is_visible(p.asset)
                && !self.previews.images.view.is_pinned(p.asset)
                && self.workbench.active_document != Some((p.asset, EditorKind::Asset))
        }) {
            self.previews.images.read.cancel();
        }
        let mut current = self.previews.images.scope.is_some_and(|scope| {
            Some(scope.project) == self.current_project_id()
                && Some(scope.revision) == self.document_revision
                && scope.generation == self.previews.images.generation
        });
        if current {
            let scope = self.previews.images.scope.expect("qualified image scope");
            let assets = self
                .previews.images
                .view
                .cached_assets()
                .chain(
                    assets
                        .iter()
                        .copied()
                        .filter(|asset| self.previews.images.resources.contains_key(asset)),
                )
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>();
            if !assets.is_empty() {
                let result = self
                    .session
                    .as_ref()
                    .expect("qualified image session")
                    .authorize_asset_views(scope.project, &assets, scope.revision);
                match result {
                    Ok(()) => {}
                    Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {
                        // Older providers retain their complete metadata qualification.
                        self.refresh_image_cache();
                        return true;
                    }
                    Err(error) => {
                        current = false;
                        self.previews.images.read.cancel();
                        self.previews.images.scope_error = Some(format!(
                            "图片显示资格需重新验证：{}",
                            error.provider_message()
                        ));
                    }
                }
            }
        }
        if current {
            // Scrolling only changes a bounded demand list. Reuse the last
            // qualified metadata and let each worker/receipt perform its normal
            // exact-version authorization; do not rebuild Explorer on the UI thread.
            let active = self
                .workbench.active_document
                .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
            self.previews.images.trim(active);
            if let Some(session) = self.session.clone() {
                self.start_next_image_read(session);
            }
        } else {
            // An unqualified scope cannot expose old pixels while its complete
            // metadata refresh waits for the ordinary read lane.
            self.previews.images.view.clear_cache();
            self.previews.images.resources.clear();
            self.previews.images.scope = None;
            self.previews.images.retry_pending = self.session.is_some();
        }
        true
    }

    pub fn image_preview(&self, asset: AssetId) -> Option<&ImagePreview> {
        self.previews.images
            .view
            .preview(asset, self.previews.images.scope, self.document_revision)
    }

    pub fn image_previews(&self) -> Vec<(AssetId, ImagePreview)> {
        self.previews.images
            .view
            .cached_assets()
            .filter_map(|asset| self.image_preview(asset).map(|p| (asset, p.clone())))
            .collect()
    }

    pub fn image_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.previews.images
            .scope_error
            .as_deref()
            .or_else(|| self.previews.images.view.failure(asset))
    }

    pub(super) fn refresh_image_cache(&mut self) {
        if self.previews.images.pending.as_ref().is_some_and(|p| {
            Some(p.scope.project) != self.current_project_id()
                || Some(p.scope.revision) != self.document_revision
        }) {
            self.previews.images.read.cancel();
        }
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Image) {
            // Metadata queries share the blob-read session guard. Defer the whole refresh,
            // preserving accepted scope/cache, instead of discovering Busy and clearing them.
            self.previews.images.retry_pending = true;
            return;
        }
        let Some(session) = self.session.clone() else {
            self.previews.images.reset();
            return;
        };
        let snapshot = match session.current_explorer_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.previews.images.view.clear_cache();
                self.previews.images.scope = None;
                self.previews.images.scope_error = Some(format!(
                    "当前项目无法读取图片：{}",
                    error.provider_message()
                ));
                self.previews.images.retry_pending = false;
                return;
            }
        };
        let scope = ImageScope {
            project: session.manifest().project_id,
            revision: ProjectRevision::new(snapshot.generation),
            generation: self.previews.images.generation,
        };
        if snapshot.project_id != scope.project {
            self.previews.images.view.clear_cache();
            self.previews.images.scope = None;
            self.previews.images.scope_error = Some("图片查询返回了其他项目的快照".into());
            return;
        }
        let changed = self.previews.images.scope != Some(scope);
        let bridge = self
            .previews.images
            .scope
            .filter(|old| old.project == scope.project && old.generation == scope.generation)
            .and_then(|old| {
                self.verified_changed_assets(scope.project, old.revision, scope.revision)
                    .map(|assets| (old, assets))
            });
        if changed {
            // Unknown changes may include permissions. Only a complete author-only
            // bridge may retain pixels until the Catalog proof below is checked.
            if bridge.is_none() {
                self.previews.images.view.clear_cache();
            }
            self.previews.images.view.clear_failures();
            self.previews.images.resources.clear();
            self.previews.images.scope = Some(scope);
            self.previews.images.retry_pending = false;
        }
        self.previews.images.scope_error = None;
        if !changed && !self.previews.images.resources.is_empty() {
            let active = self
                .workbench.active_document
                .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
            self.previews.images.trim(active);
            self.start_next_image_read(session);
            return;
        }
        let catalog = match session.current_catalog() {
            Ok(catalog) => catalog,
            Err(error) => {
                self.previews.images.view.clear_cache();
                self.previews.images.resources.clear();
                self.previews.images.scope_error =
                    Some(format!("图片目录不可用：{}", error.provider_message()));
                return;
            }
        };
        if catalog.project_id != scope.project
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == scope.project && latest.generation == scope.revision.value()
            })
        {
            self.previews.images.view.clear_cache();
            self.previews.images.resources.clear();
            self.previews.images.scope = None;
            self.previews.images.scope_error = Some("图片授权目录在刷新期间改变".into());
            return;
        }
        self.previews.images.resources = catalog
            .assets
            .values()
            .filter(|record| is_raster_asset(&record.kind))
            .filter_map(|record| {
                let revision = record.current_revision?;
                let version = catalog.revisions.get(&revision)?;
                if version.id != revision || version.asset_id != record.id {
                    return None;
                }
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
        if let Some((old, changed_assets)) = bridge {
            let author_only = changed_assets.iter().all(|asset| {
                catalog.assets.get(asset).is_some_and(|record| {
                    record.id == *asset
                        && (matches!(record.kind, AssetKind::Blueprint | AssetKind::Scene)
                            || matches!(&record.kind, AssetKind::Custom(kind) if kind == "ui"))
                })
            });
            let affected = super::scoped_invalidation::dependent_closure(
                changed_assets,
                &catalog.dependencies,
            );
            self.previews.images
                .view
                .advance_verified_scope(old, scope, |asset| {
                    (author_only && !affected.contains(&asset))
                        .then(|| self.previews.images.resources.get(&asset).map(|r| r.revision))
                        .flatten()
                });
        }
        self.previews.images
            .view
            .retain_versions(|asset| self.previews.images.resources.get(&asset).map(|r| r.revision));
        let active = self
            .workbench.active_document
            .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
        self.previews.images.trim(active);
        self.start_next_image_read(session);
    }

    fn start_next_image_read(&mut self, session: ProjectSessionHandle) {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Image) {
            self.previews.images.retry_pending = true;
            return;
        }
        if self.previews.images.tasks.is_pending()
            || self.previews.images.pending.is_some()
            || self.previews.images.scope_error.is_some()
        {
            return;
        }
        let Some(scope) = self.previews.images.scope else {
            return;
        };
        let active = self
            .workbench.active_document
            .and_then(|(id, kind)| (kind == EditorKind::Asset).then_some(id));
        let candidate = active
            .into_iter()
            .chain(self.previews.images.view.visible().iter().copied())
            .find_map(|asset| {
                let resource = self.previews.images.resources.get(&asset)?;
                let full = active == Some(asset);
                if !self.previews.images.view.needs_read(asset, full) {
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
            self.previews.images.retry_pending = false;
            return;
        };
        self.previews.images.pending = Some(key.clone());
        let context = self.previews.images.read.begin(if key.full {
            cell_storage::OperationPriority::Normal
        } else {
            cell_storage::OperationPriority::Low
        });
        let worker_key = key.clone();
        match self.previews.images.tasks.dispatch(move || async move {
            let result = read_preview_with_context(session, &worker_key, &resource, context).await;
            ImageTaskEvent {
                key: worker_key,
                result,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => self.previews.images.retry_pending = false,
            Ok(ProjectTaskDispatch::Busy) => {
                self.previews.images.pending = None;
                self.previews.images.read.finish();
                self.previews.images.retry_pending = true;
            }
            Err(error) => {
                self.previews.images.pending = None;
                self.previews.images.read.finish();
                self.previews.images.view.fail(
                    key.asset,
                    key.revision,
                    format!("图片读取任务未启动：{error}"),
                );
                self.previews.images.retry_pending = true;
            }
        }
    }

    pub(super) fn poll_images(&mut self) -> Option<ProjectControllerOutcome> {
        let previous_revision = self.document_revision;
        if let Some(event) = self.previews.images.tasks.poll() {
            let pending = self.previews.images.pending.clone();
            if self.previews.images.read.finish() {
                self.previews.images.pending = None;
                self.previews.images.retry_pending = true;
                self.refresh_image_cache();
                return Some(
                    self.image_progress_outcome("已丢弃取消的图片读取回执", previous_revision),
                );
            }
            match event {
                Ok(event) => {
                    // Refresh metadata before accepting the reply. This also restarts the current
                    // project queue after a completion belonging to a closed project is discarded.
                    self.refresh_image_metadata_after_read();
                    let current = Some(event.key.scope) == self.previews.images.scope
                        && self
                            .previews.images
                            .resources
                            .get(&event.key.asset)
                            .is_some_and(|r| r.revision == event.key.revision);
                    if current {
                        match event.result {
                            Ok(preview) => self.previews.images.view.install(event.key.clone(), preview),
                            Err(error) if error.code() == ProjectSessionErrorCode::Cancelled => {}
                            Err(error)
                                if matches!(
                                    error.code(),
                                    ProjectSessionErrorCode::Busy
                                        | ProjectSessionErrorCode::RevisionConflict
                                ) =>
                            {
                                self.previews.images.view.transient_failure(&event.key);
                            }
                            Err(error) => {
                                self.previews.images.view.fail(
                                    event.key.asset,
                                    event.key.revision,
                                    error.provider_message().into(),
                                );
                            }
                        }
                    }
                }
                Err(error) => {
                    if let Some(key) = pending.filter(|key| Some(key.scope) == self.previews.images.scope) {
                        self.previews.images.view.fail(
                            key.asset,
                            key.revision,
                            format!("图片读取任务失败：{error}"),
                        );
                    }
                }
            }
            self.previews.images.pending = None;
            self.refresh_image_cache();
            return Some(self.image_progress_outcome("图片预览状态已更新", previous_revision));
        }
        if self.previews.images.retry_pending
            && !self.previews.images.tasks.is_pending()
            && !self.previews.model_previews.is_pending()
        {
            self.previews.images.retry_pending = false;
            self.refresh_image_cache();
        }
        None
    }

    fn image_progress_outcome(
        &self,
        status: &str,
        previous_revision: Option<ProjectRevision>,
    ) -> ProjectControllerOutcome {
        let mut progress = preview_pixels_outcome(status, PreviewPixelsChange::Images);
        // Revalidation can discover a real external Catalog/PR change.
        progress.model_changed = previous_revision != self.document_revision;
        progress
    }

    fn refresh_image_metadata_after_read(&mut self) {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Image) {
            self.previews.images.retry_pending = true;
            return;
        }
        // Refresh without scheduling a duplicate of the completion that is being accepted.
        let Some(session) = self.session.as_ref() else {
            self.previews.images.reset();
            return;
        };
        let Ok(snapshot) = session.current_explorer_snapshot() else {
            self.previews.images.view.clear_cache();
            self.previews.images.scope = None;
            return;
        };
        if self.previews.images.scope.is_none_or(|scope| {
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
    } else if cell_graphics::svg::has_svg_extension(&resource.name) {
        cell_graphics::svg::MAX_SOURCE_BYTES as u64
    } else {
        MAX_SOURCE_BYTES
    };
    let bytes = read_block(&session, key, content, limit, &context).await?;
    if !resource.cell_texture {
        let preview = decode_image_preview_for_interest(&bytes, &resource.name, key.full)
            .map_err(image_error);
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
    drop(auxiliary);
    let cell_3d::asset::AssetData::Texture(texture) = &document.data else {
        return Err(image_error("资源不是 Cell 贴图"));
    };
    let mip = texture
        .mips
        .first()
        .ok_or_else(|| image_error("Cell 贴图没有 base mip"))?;
    let hdr_admission = if texture.format == cell_3d::asset::PixelFormat::Rgba16Float {
        Some(admit_hdr_texture_display(
            texture,
            resource,
            (bytes.capacity() as u64)
                .checked_add(std::mem::size_of_val(&document) as u64)
                .and_then(|value| value.checked_add(document.schema_id.capacity() as u64))
                .ok_or_else(|| image_error("HDR描述容量溢出"))?,
        )?)
    } else {
        None
    };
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
    let source_capacity = blocks.values().try_fold(0u64, |sum, value| {
        sum.checked_add(value.capacity() as u64)
            .ok_or_else(|| image_error("HDR来源容量溢出"))
    })?;
    if let Some((residency, _, metadata)) = hdr_admission
        && source_capacity
            .checked_add(metadata)
            .is_none_or(|actual| actual > residency.source_blocks_bytes)
    {
        return Err(image_error("HDR来源实际容量超过读取前准入"));
    }
    let decoded = texture
        .decode_mip(0, MAX_DECODED_BYTES, |block| {
            blocks.get(&block.role).map(Vec::as_slice)
        })
        .map_err(|e| image_error(format!("Cell 贴图像素无效：{e}")))?;
    drop(blocks);
    let mut preview = if let Some((residency, admitted_peak, metadata)) = hdr_admission {
        let actual = crate::image_decode::HdrPreviewResidency {
            source_blocks_bytes: source_capacity
                .checked_add(metadata)
                .ok_or_else(|| image_error("HDR来源容量溢出"))?,
            decoded_capacity_bytes: decoded
                .capacity_bytes()
                .checked_add(std::mem::size_of_val(&decoded) as u64)
                .ok_or_else(|| image_error("HDR解码容量溢出"))?,
        };
        let estimate = crate::image_decode::estimate_rgba16f_preview(
            decoded.width,
            decoded.height,
            actual,
            Default::default(),
        )
        .map_err(image_error)?;
        if estimate.total_peak_bytes > admitted_peak
            || actual.decoded_capacity_bytes > residency.decoded_capacity_bytes
        {
            return Err(image_error("HDR实际显示峰值超过读取前准入"));
        }
        crate::image_decode::preview_from_texture_mip(
            &decoded,
            Default::default(),
            actual,
            admitted_peak,
            Some(crate::image_decode::TexturePreviewSourceInfo {
                asset: resource.asset,
                revision: resource.revision,
            }),
            &|| context.cancellation.is_cancelled(),
        )
        .map_err(image_error)?
    } else {
        let cell_3d::asset::TexturePixels::Rgba8Unorm(rgba8) = decoded.pixels else {
            return Err(image_error("纹理显示格式与准入不一致"));
        };
        preview_from_owned_rgba(
            rgba8,
            decoded.width,
            decoded.height,
            "Cell Texture",
            "RGBA8",
        )
        .map_err(image_error)?
    };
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

/// Managed Host capacities + conservative map/set node overhead. Checked before pixel I/O.
fn admit_hdr_texture_display(
    texture: &cell_3d::asset::TextureAsset,
    resource: &ImageResource,
    descriptor_capacity: u64,
) -> Result<(crate::image_decode::HdrPreviewResidency, u64, u64), ProjectSessionPortError> {
    let mip = texture
        .mips
        .first()
        .ok_or_else(|| image_error("HDR纹理没有base mip"))?;
    let add = |a: u64, b: u64| {
        a.checked_add(b)
            .ok_or_else(|| image_error("HDR显示容量溢出"))
    };
    let mut metadata = add(descriptor_capacity, std::mem::size_of_val(texture) as u64)?;
    metadata = add(
        metadata,
        texture.blocks.capacity() as u64 * std::mem::size_of::<cell_3d::asset::DataBlock>() as u64,
    )?;
    metadata = add(
        metadata,
        texture.mips.capacity() as u64 * std::mem::size_of::<cell_3d::asset::TextureMip>() as u64,
    )?;
    for block in &texture.blocks {
        metadata = add(metadata, block.role.capacity() as u64)?;
    }
    for level in &texture.mips {
        metadata = add(
            metadata,
            level.chunks.capacity() as u64 * std::mem::size_of::<cell_3d::asset::BlobSpan>() as u64,
        )?;
        for chunk in &level.chunks {
            metadata = add(metadata, chunk.role.capacity() as u64)?;
        }
    }
    metadata = add(
        metadata,
        std::mem::size_of_val(resource) as u64 + resource.name.capacity() as u64,
    )?;
    metadata = add(
        metadata,
        resource.blobs.capacity() as u64 * std::mem::size_of::<db::BlobReference>() as u64,
    )?;
    for blob in &resource.blobs {
        metadata = add(metadata, blob.role.capacity() as u64)?;
    }
    // Both role set and source map nodes/keys; this is intentionally conservative,
    // and the helper's separate 64KiB does not substitute for these Host containers.
    metadata = add(metadata, texture.blocks.len() as u64 * 1024)?;
    let mut source = 0u64;
    for block in &texture.blocks {
        if mip.chunks.iter().any(|chunk| chunk.role == block.role) {
            source = add(
                source,
                block
                    .len
                    .checked_mul(2)
                    .ok_or_else(|| image_error("HDR读取容量溢出"))?,
            )?;
        }
    }
    let decoded = u64::from(mip.width)
        .checked_mul(u64::from(mip.height))
        .and_then(|v| v.checked_mul(8))
        .and_then(|v| {
            v.checked_add(std::mem::size_of::<cell_3d::asset::DecodedTextureMip>() as u64)
        })
        .ok_or_else(|| image_error("HDR解码容量溢出"))?;
    let residency = crate::image_decode::HdrPreviewResidency {
        source_blocks_bytes: add(source, metadata)?,
        decoded_capacity_bytes: decoded,
    };
    let estimate = crate::image_decode::estimate_rgba16f_preview(
        mip.width,
        mip.height,
        residency,
        Default::default(),
    )
    .map_err(image_error)?;
    Ok((residency, estimate.total_peak_bytes, metadata))
}
