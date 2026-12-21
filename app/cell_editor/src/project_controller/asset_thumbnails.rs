//! Bounded, idle-only Model/Material preview reads. All state here is disposable view data.

use super::*;
#[cfg(test)]
use crate::asset_thumbnail::THUMBNAIL_EDGE;
#[cfg(test)]
use crate::asset_thumbnail::THUMBNAIL_PROFILE;
use crate::asset_thumbnail::{ThumbnailRequestKey, ThumbnailResult};
use asset_preview::thumbnail_cache::{self, CacheLimits, ThumbnailCacheHit, ThumbnailIdentity};
use asset_preview::thumbnail_coordinator::ThumbnailCoordinator;
use asset_preview::thumbnail_interest::{InterestContext, ThumbnailResource, ThumbnailScope};
#[cfg(test)]
use asset_preview::thumbnail_interest::{RAW_INTEREST_LIMIT, VISIBLE_LIMIT, visible_interest};
#[cfg(test)]
use asset_preview::thumbnail_policy::TRANSIENT_RETRIES;
use asset_preview::thumbnail_write_queue::{ThumbnailWrite, ThumbnailWriteQueue};
use cell_3d::projection::{ProjectionLimits, ResourceVersion};
use cell_project::ProjectRevision;
use scene_editor::AssetResourceSnapshot;
#[cfg(test)]
use std::collections::BTreeMap;

const DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 64 * 1024 * 1024;

struct ThumbnailReadEvent {
    key: ThumbnailRequestKey,
    result: Result<ThumbnailReadResult, ProjectSessionPortError>,
}
enum ThumbnailReadResult {
    Disk(ThumbnailCacheHit),
    DiskMiss(Option<String>),
    Snapshot(Arc<AssetResourceSnapshot>, Option<String>),
}
struct ThumbnailWriteEvent {
    identity: ThumbnailIdentity,
    result: Result<(), String>,
}

pub(super) struct AssetThumbnailState {
    tasks: ProjectTaskHost<ThumbnailReadEvent>,
    cache_writes: ProjectTaskHost<ThumbnailWriteEvent>,
    write_queue: ThumbnailWriteQueue,
    #[cfg(not(target_arch = "wasm32"))]
    cache_store: Option<Arc<cell_storage::DesktopFsStorage>>,
    read: ReadTaskControl,
    coordinator: ThumbnailCoordinator,
}

impl Default for AssetThumbnailState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            cache_writes: ProjectTaskHost::new(),
            write_queue: ThumbnailWriteQueue::default(),
            #[cfg(not(target_arch = "wasm32"))]
            cache_store: native_thumbnail_cache_store(),
            read: ReadTaskControl::default(),
            coordinator: ThumbnailCoordinator::default(),
        }
    }
}

impl AssetThumbnailState {
    pub(super) fn qualified_scope(&self) -> Option<ThumbnailScope> {
        self.coordinator.scope()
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
        self.coordinator.jobs_mut().clear_pending_read();
        self.read.finish();
        true
    }

    pub(super) fn reset(&mut self) {
        // Keep in-flight receipts until consumed; a stale receipt cannot free a new gate.
        self.read.cancel();
        self.coordinator.reset();
        self.write_queue.clear_pending();
    }

    fn invalidate_scope(&mut self) {
        self.read.cancel();
        self.coordinator.invalidate_scope();
    }

    fn rebase_same_project(&mut self) {
        self.read.cancel();
        self.coordinator.rebase_same_project();
    }

    fn reauthorize_cache(
        &mut self,
        scope: ThumbnailScope,
        authorized: impl Fn(&thumbnail_cache::ThumbnailDependency) -> bool,
    ) {
        self.coordinator.reauthorize_cache(scope, authorized);
    }

    pub(super) fn clear_failures(&mut self) {
        self.coordinator.clear_failures();
    }

    fn update_interest(&mut self, assets: &[AssetId], context: InterestContext) -> bool {
        self.coordinator.update_interest(assets, context)
    }

    #[cfg(test)]
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending()
            || self.coordinator.jobs().pending_read().is_some()
            || self.coordinator.jobs().ready().is_some()
            || self.coordinator.jobs().gpu_pending().is_some()
            || self.coordinator.next_candidate().is_some()
    }

    #[cfg(test)]
    pub(super) fn io_pending_for_test(&self) -> bool {
        self.read_in_flight() || self.cache_writes.is_pending() || self.write_queue.has_work()
    }

    #[cfg(test)]
    pub(super) fn presentation_only_pending_for_test(&self) -> bool {
        let metadata_pending = self.coordinator.scope().is_none()
            && !self.coordinator.raw_interest().is_empty()
            && self
                .coordinator
                .interest_context()
                .is_some_and(|context| context.project.is_some() && context.revision.is_some());
        !self.io_pending_for_test() && !metadata_pending && self.needs_background_poll()
    }

    pub(super) fn needs_background_poll(&self) -> bool {
        self.read_in_flight()
            || (self.coordinator.scope().is_none()
                && !self.coordinator.raw_interest().is_empty()
                && self
                    .coordinator
                    .interest_context()
                    .is_some_and(|context| context.project.is_some() && context.revision.is_some()))
            || self.write_queue.has_work()
            || (self.coordinator.jobs().gpu_pending().is_none()
                && (self.coordinator.jobs().ready().is_some()
                    || self.coordinator.next_candidate().is_some()))
    }

    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.coordinator.jobs().pending_read().is_some()
    }

    fn key_is_current(&self, key: &ThumbnailRequestKey) -> bool {
        self.coordinator.key_is_current(key)
    }

    fn next_candidate(&self) -> Option<(ThumbnailRequestKey, AssetKind)> {
        self.coordinator.next_candidate()
    }

    fn trim(&mut self) {
        self.coordinator.trim();
    }

    fn fail(&mut self, key: &ThumbnailRequestKey, message: impl AsRef<str>) {
        self.coordinator.fail(key, message);
    }

    fn read_failed(&mut self, key: &ThumbnailRequestKey, error: &ProjectSessionPortError) {
        self.coordinator.read_failed(key, error);
    }

    fn complete_gpu(&mut self, result: ThumbnailResult) -> bool {
        self.coordinator.complete_gpu(result)
    }

    fn complete_disk(&mut self, key: ThumbnailRequestKey, hit: ThumbnailCacheHit) {
        self.coordinator.complete_disk(key, hit);
    }
}

impl ProjectController {
    /// The Browser supplies visible interest, not a request to scan all project resources.
    pub fn set_visible_asset_thumbnails(&mut self, assets: &[AssetId]) -> bool {
        if self
            .previews.asset_thumbnails
            .coordinator
            .jobs()
            .pending_read()
            .is_some_and(|p| {
                !assets.contains(&p.asset)
                    || Some(p.project) != self.current_project_id()
                    || Some(p.project_revision) != self.document_revision
            })
        {
            self.previews.asset_thumbnails.read.cancel();
        }
        let context = InterestContext {
            project: self.current_project_id(),
            revision: self.document_revision,
            generation: self.previews.asset_thumbnails.coordinator.generation(),
        };
        if !self.previews.asset_thumbnails.update_interest(assets, context) {
            return false;
        }
        let scope_is_current = self
            .previews.asset_thumbnails
            .coordinator
            .scope()
            .is_some_and(|scope| {
                Some(scope.project) == context.project
                    && Some(scope.revision) == context.revision
                    && scope.generation == context.generation
            });
        if !scope_is_current {
            self.previews.asset_thumbnails.invalidate_scope();
            self.previews.asset_thumbnails.coordinator.clear_visible();
            return true;
        }
        // This is only a view projection from already-qualified metadata. New
        // source reads and every completion still use the full session checks.
        let visible = self.previews.asset_thumbnails.coordinator.projected_visible();
        let authorize = visible
            .iter()
            .copied()
            .chain(self.previews.asset_thumbnails.coordinator.cached_assets())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if !authorize.is_empty() {
            let scope = self
                .previews.asset_thumbnails
                .coordinator
                .scope()
                .expect("qualified thumbnail scope");
            let session = self.session.as_ref().expect("qualified thumbnail session");
            let result = authorize.chunks(256).try_for_each(|assets| {
                session.authorize_asset_views(scope.project, assets, scope.revision)
            });
            match result {
                Ok(()) => {}
                Err(_) => {
                    // Busy, a changed external Head, and revoked permissions all
                    // retire pixels first; the ordinary idle lane can requalify.
                    self.previews.asset_thumbnails.invalidate_scope();
                    self.previews.asset_thumbnails.coordinator.clear_visible();
                    return true;
                }
            }
        }
        if !self.previews.asset_thumbnails.coordinator.set_visible(visible) {
            return false;
        }
        self.previews.asset_thumbnails.coordinator.touch_visible();
        if self
            .previews.asset_thumbnails
            .coordinator
            .jobs()
            .ready()
            .is_some_and(|(key, _)| !self.previews.asset_thumbnails.key_is_current(key))
        {
            self.previews.asset_thumbnails.coordinator.jobs_mut().clear_ready();
        }
        self.previews.asset_thumbnails.trim();
        true
    }

    pub(super) fn refresh_asset_thumbnails(&mut self) {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail) {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            self.previews.asset_thumbnails.invalidate_scope();
            return;
        };
        let Ok(snapshot) = session.current_explorer_snapshot() else {
            self.previews.asset_thumbnails.invalidate_scope();
            return;
        };
        let project = session.manifest().project_id;
        if snapshot.project_id != project {
            self.previews.asset_thumbnails.invalidate_scope();
            return;
        }
        let scope = ThumbnailScope {
            project,
            revision: ProjectRevision::new(snapshot.generation),
            generation: self.previews.asset_thumbnails.coordinator.generation(),
        };
        if self.previews.asset_thumbnails.coordinator.scope() != Some(scope) {
            if self
                .previews.asset_thumbnails
                .coordinator
                .scope()
                .is_some_and(|old| old.project == scope.project)
            {
                self.previews.asset_thumbnails.rebase_same_project();
            } else {
                self.previews.asset_thumbnails.invalidate_scope();
            }
            self.previews.asset_thumbnails.coordinator.set_scope(scope);
        }
        let Ok(catalog) = session.current_catalog() else {
            self.previews.asset_thumbnails.invalidate_scope();
            return;
        };
        if catalog.project_id != scope.project
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == scope.project && latest.generation == scope.revision.value()
            })
        {
            self.previews.asset_thumbnails.invalidate_scope();
            return;
        }
        // Keep only small supported-kind/version metadata for the qualified
        // project scope. A new viewport can then be projected without cloning
        // Catalog or rebuilding Explorer merely because one row scrolled in.
        let resources = catalog
            .assets
            .iter()
            .filter_map(|(asset, record)| {
                if record.id != *asset
                    || !matches!(record.kind, AssetKind::Model | AssetKind::Material)
                {
                    return None;
                }
                let revision = record.current_revision?;
                let version = catalog.revisions.get(&revision)?;
                if version.id != revision || version.asset_id != record.id {
                    return None;
                }
                Some((
                    record.id,
                    ThumbnailResource {
                        revision,
                        kind: record.kind.clone(),
                    },
                ))
            })
            .collect();
        self.previews.asset_thumbnails
            .coordinator
            .set_projected_resources(resources);
        let is_document_project = session.document_session().is_some();
        let visible = self.previews.asset_thumbnails.coordinator.projected_visible();
        self.previews.asset_thumbnails.coordinator.set_visible(visible);
        self.previews.asset_thumbnails
            .reauthorize_cache(scope, |dependency| {
                dependency.matches(&catalog)
                    || (is_document_project
                        && catalog.assets.get(&dependency.asset).is_some_and(|entry| {
                            entry.id == dependency.asset
                                && entry.kind == AssetKind::Material
                                && entry.current_revision == Some(dependency.revision)
                        }))
            });
        let cached = self
            .previews.asset_thumbnails
            .coordinator
            .cached_assets()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if cached.chunks(256).any(|assets| {
            session
                .authorize_asset_views(scope.project, assets, scope.revision)
                .is_err()
        }) {
            self.previews.asset_thumbnails.invalidate_scope();
            return;
        }
        if self
            .previews.asset_thumbnails
            .coordinator
            .jobs()
            .ready()
            .is_some_and(|(key, _)| !self.previews.asset_thumbnails.key_is_current(key))
        {
            self.previews.asset_thumbnails.coordinator.jobs_mut().clear_ready();
        }
        self.previews.asset_thumbnails.trim();
    }

    /// Probe only the derived cache while the user is active. A miss does not
    /// start model decoding or GPU work; those still wait for the idle gate.
    pub fn request_asset_thumbnail_cache_lookup(&mut self) -> bool {
        self.request_asset_thumbnail(false)
    }

    /// Called only by the App's idle scheduler. Author operations and image reads take priority.
    pub fn request_idle_asset_thumbnail(&mut self) -> bool {
        self.request_asset_thumbnail(true)
    }

    fn request_asset_thumbnail(&mut self, allow_generation: bool) -> bool {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail)
            || self.previews.asset_thumbnails.tasks.is_pending()
            || self
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .pending_read()
                .is_some()
            || self.previews.asset_thumbnails.coordinator.jobs().ready().is_some()
            || self
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .gpu_pending()
                .is_some()
            || (self.previews.asset_thumbnails.coordinator.scope().is_some()
                && self.previews.asset_thumbnails.next_candidate().is_none())
        {
            return false;
        }
        if !self.refresh_asset_thumbnail_read_context()
            || !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail)
            || self.previews.asset_thumbnails.tasks.is_pending()
            || self
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .pending_read()
                .is_some()
            || self.previews.asset_thumbnails.coordinator.jobs().ready().is_some()
            || self
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .gpu_pending()
                .is_some()
        {
            return false;
        }
        let candidate = if allow_generation {
            self.previews.asset_thumbnails.next_candidate()
        } else {
            self.previews.asset_thumbnails
                .coordinator
                .next_cache_probe_candidate()
        };
        let Some((key, kind)) = candidate else {
            return false;
        };
        #[cfg(not(target_arch = "wasm32"))]
        if !allow_generation && self.previews.asset_thumbnails.cache_store.is_none() {
            return false;
        }
        if self.document_revision != Some(key.project_revision) {
            return false;
        }
        let Some(session) = self.session.clone() else {
            return false;
        };
        self.previews.asset_thumbnails
            .coordinator
            .jobs_mut()
            .begin_read(key.clone());
        let context = self
            .previews.asset_thumbnails
            .read
            .begin(cell_storage::OperationPriority::Low);
        let worker_key = key.clone();
        let cache = self.resource_cache.clone();
        let skip_disk_probe = self.previews.asset_thumbnails.coordinator.disk_was_probed(&key);
        let cache_only = !allow_generation;
        #[cfg(not(target_arch = "wasm32"))]
        let cache_store = self.previews.asset_thumbnails.cache_store.clone();
        let dispatch = self.previews.asset_thumbnails.tasks.dispatch(move || async move {
            let mut cache_fault = None;
            let catalog_result = session.current_catalog();
            if cache_only && let Err(error) = &catalog_result {
                return ThumbnailReadEvent {
                    key: worker_key,
                    result: Err(error.clone()),
                };
            }
            if let Ok(catalog) = catalog_result {
                let root = catalog.assets.get(&worker_key.asset);
                let authorized = catalog.project_id == worker_key.project
                    && root.is_some_and(|record| {
                        record.id == worker_key.asset
                            && record.kind == kind
                            && record.current_revision == Some(worker_key.revision)
                    })
                    && catalog
                        .revisions
                        .get(&worker_key.revision)
                        .is_some_and(|revision| {
                            revision.id == worker_key.revision
                                && revision.asset_id == worker_key.asset
                        });
                if cache_only && !authorized {
                    return ThumbnailReadEvent {
                        key: worker_key,
                        result: Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "asset thumbnail cache",
                            "thumbnail source changed before cache lookup",
                        )),
                    };
                }
                if authorized && !skip_disk_probe {
                    let identity = ThumbnailIdentity::from(&worker_key);
                    #[cfg(not(target_arch = "wasm32"))]
                    let hit = if let Some(store) = cache_store.as_ref() {
                        match thumbnail_cache::load(store.as_ref(), identity, &catalog, &context)
                            .await
                        {
                            Ok(hit) => hit,
                            Err(error) => {
                                cache_fault = Some(error.to_string());
                                None
                            }
                        }
                    } else {
                        None
                    };
                    #[cfg(target_arch = "wasm32")]
                    let hit =
                        match cell_storage::WebStorage::open("cell-editor-derived-thumbnails-v1")
                            .await
                        {
                            Ok(store) => {
                                match thumbnail_cache::load(&store, identity, &catalog, &context)
                                    .await
                                {
                                    Ok(hit) => hit,
                                    Err(error) => {
                                        cache_fault = Some(error.to_string());
                                        None
                                    }
                                }
                            }
                            Err(error) => {
                                cache_fault = Some(error.to_string());
                                None
                            }
                        };
                    if let Some(hit) = hit {
                        return ThumbnailReadEvent {
                            key: worker_key,
                            result: Ok(ThumbnailReadResult::Disk(hit)),
                        };
                    }
                    if cache_only {
                        return ThumbnailReadEvent {
                            key: worker_key,
                            result: Ok(ThumbnailReadResult::DiskMiss(cache_fault)),
                        };
                    }
                }
            }
            if cache_only {
                return ThumbnailReadEvent {
                    key: worker_key,
                    result: Ok(ThumbnailReadResult::DiskMiss(None)),
                };
            }
            let version = ResourceVersion {
                asset: worker_key.asset,
                revision: worker_key.revision,
            };
            let request = scene_editor::SceneSnapshotRequest {
                project: worker_key.project,
                revision: worker_key.project_revision,
                limits: thumbnail_limits(),
                context: context.with_budget(DESCRIPTOR_BYTES + SOURCE_BYTES),
            };
            let result = if session.document_session().is_some() {
                document_project::saved_asset_snapshot(
                    session.as_ref(),
                    version,
                    kind,
                    request,
                    None,
                    cell_3d::display::ResourceDemand::FULL,
                    Some(cache),
                )
                .await
            } else {
                AssetResourceSnapshot::load_with_cache(
                    session.as_ref(),
                    version,
                    kind,
                    request,
                    None,
                    cell_3d::display::ResourceDemand::FULL,
                    Some(cache),
                )
                .await
            }
            .map(Arc::new)
            .map(|snapshot| ThumbnailReadResult::Snapshot(snapshot, cache_fault));
            ThumbnailReadEvent {
                key: worker_key,
                result,
            }
        });
        match dispatch {
            Ok(ProjectTaskDispatch::Pending) => true,
            Ok(ProjectTaskDispatch::Busy) => {
                self.previews.asset_thumbnails
                    .coordinator
                    .jobs_mut()
                    .clear_pending_read();
                self.previews.asset_thumbnails.read.finish();
                self.previews.asset_thumbnails.read_failed(
                    &key,
                    &ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "asset thumbnail",
                        "thumbnail reader is busy",
                    ),
                );
                false
            }
            Err(error) => {
                self.previews.asset_thumbnails
                    .coordinator
                    .jobs_mut()
                    .clear_pending_read();
                self.previews.asset_thumbnails.read.finish();
                self.previews.asset_thumbnails
                    .fail(&key, format!("缩略图读取任务未启动：{error}"));
                false
            }
        }
    }

    /// Transfers only an authorized current snapshot; the narrow GPU host owns rendering.
    pub fn take_ready_asset_thumbnail(
        &mut self,
    ) -> Option<(ThumbnailRequestKey, Arc<AssetResourceSnapshot>)> {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail)
            || self
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .gpu_pending()
                .is_some()
            || self.previews.asset_thumbnails.coordinator.jobs().ready().is_none()
        {
            return None;
        }
        if !self.refresh_asset_thumbnail_read_context() {
            return None;
        }
        let (key, snapshot) = self.previews.asset_thumbnails.coordinator.jobs_mut().take_ready()?;
        if !self.previews.asset_thumbnails.key_is_current(&key)
            || self.document_revision != Some(key.project_revision)
        {
            return None;
        }
        self.previews.asset_thumbnails.coordinator.jobs_mut().begin_gpu(
            key.clone(),
            thumbnail_cache::snapshot_dependencies(&snapshot),
        );
        Some((key, snapshot))
    }

    pub fn accept_asset_thumbnail_result(&mut self, result: ThumbnailResult) -> bool {
        if !self.refresh_asset_thumbnail_read_context() {
            // Consume the GPU receipt without querying the session or accepting an
            // un-revalidated result. Its candidate remains available after the model read.
            self.previews.asset_thumbnails
                .coordinator
                .jobs_mut()
                .discard_gpu(&result.key);
            return false;
        }
        if self.document_revision != Some(result.key.project_revision) {
            self.previews.asset_thumbnails
                .coordinator
                .jobs_mut()
                .discard_gpu(&result.key);
            return false;
        }
        let key = result.key.clone();
        if let Some(dependencies) = self
            .previews.asset_thumbnails
            .coordinator
            .jobs()
            .gpu_dependencies(&key)
            && let Err(cause) = self.authorize_thumbnail_result(&key, dependencies)
        {
            self.previews.asset_thumbnails
                .coordinator
                .jobs_mut()
                .discard_gpu(&key);
            self.previews.asset_thumbnails.read_failed(&key, &cause);
            return false;
        }
        let accepted = self.previews.asset_thumbnails.complete_gpu(result);
        if accepted {
            let cached = self
                .previews.asset_thumbnails
                .coordinator
                .cached(key.asset)
                .filter(|entry| entry.key == key);
            if let Some(cached) = cached {
                self.previews.asset_thumbnails.write_queue.enqueue(ThumbnailWrite {
                    identity: ThumbnailIdentity::from(&key),
                    raster: cached.raster.clone(),
                    dependencies: cached.dependencies.clone(),
                });
                self.dispatch_next_thumbnail_cache_write();
            }
        }
        accepted
    }

    fn authorize_thumbnail_result(
        &self,
        key: &ThumbnailRequestKey,
        dependencies: &thumbnail_cache::ThumbnailDependencies,
    ) -> Result<(), ProjectSessionPortError> {
        let assets = std::iter::once(key.asset)
            .chain(dependencies.iter().map(|dep| dep.asset))
            .collect::<Vec<_>>();
        self.session
            .as_ref()
            .expect("qualified thumbnail scope")
            .authorize_asset_views(key.project, &assets, key.project_revision)
    }

    fn dispatch_next_thumbnail_cache_write(&mut self) {
        if self.previews.asset_thumbnails.cache_writes.is_pending() {
            return;
        }
        let Some(write) = self.previews.asset_thumbnails.write_queue.next().cloned() else {
            return;
        };
        let identity = write.identity;
        let context = OperationContext {
            priority: cell_storage::OperationPriority::Low,
            ..Default::default()
        };
        #[cfg(not(target_arch = "wasm32"))]
        let store = self.previews.asset_thumbnails.cache_store.clone();
        let dispatch = self
            .previews.asset_thumbnails
            .cache_writes
            .dispatch(move || async move {
                #[cfg(not(target_arch = "wasm32"))]
                let result = if let Some(store) = store {
                    thumbnail_cache::save(
                        store.as_ref(),
                        identity,
                        &write.dependencies,
                        &write.raster,
                        &context,
                        CacheLimits::NATIVE,
                    )
                    .await
                    .map_err(|error| error.to_string())
                } else {
                    Err("缩略图派生缓存不可用".into())
                };
                #[cfg(target_arch = "wasm32")]
                let result =
                    match cell_storage::WebStorage::open("cell-editor-derived-thumbnails-v1").await
                    {
                        Ok(store) => thumbnail_cache::save(
                            &store,
                            identity,
                            &write.dependencies,
                            &write.raster,
                            &context,
                            CacheLimits::WEB,
                        )
                        .await
                        .map_err(|error| error.to_string()),
                        Err(error) => Err(error.to_string()),
                    };
                ThumbnailWriteEvent { identity, result }
            });
        match dispatch {
            Ok(ProjectTaskDispatch::Pending) => {
                self.previews.asset_thumbnails.write_queue.mark_dispatched(identity);
            }
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(error) => {
                log::warn!("thumbnail derived-cache task did not start: {error}");
                self.previews.asset_thumbnails
                    .write_queue
                    .fail_undispatched(error.to_string());
            }
        }
    }

    pub fn asset_thumbnail_previews(&self) -> Vec<(AssetId, ImageRaster)> {
        self.previews.asset_thumbnails
            .coordinator
            .previews(self.document_revision)
    }

    pub(super) fn poll_asset_thumbnails(&mut self) -> Option<ProjectControllerOutcome> {
        let previous_revision = self.document_revision;
        if let Some(receipt) = self.previews.asset_thumbnails.cache_writes.poll() {
            match receipt {
                Ok(event) => {
                    let current_project = self.current_project_id() == Some(event.identity.project);
                    let error = event.result.err().filter(|_| current_project);
                    if current_project {
                        self.previews.asset_thumbnails
                            .coordinator
                            .record_cache_write(error.as_deref());
                    }
                    if let Some(error) = &error {
                        log::warn!("thumbnail derived-cache write failed: {error}");
                    }
                    self.previews.asset_thumbnails
                        .write_queue
                        .finish(Some(event.identity), error);
                }
                Err(error) => {
                    let error =
                        (self
                            .previews.asset_thumbnails
                            .write_queue
                            .in_flight()
                            .is_some_and(|identity| {
                                self.current_project_id() == Some(identity.project)
                            }))
                        .then(|| error.to_string());
                    if let Some(error) = &error {
                        log::warn!("thumbnail derived-cache task failed: {error}");
                        self.previews.asset_thumbnails
                            .coordinator
                            .record_cache_write(Some(error));
                    }
                    self.previews.asset_thumbnails.write_queue.finish(None, error);
                }
            }
        }
        self.dispatch_next_thumbnail_cache_write();
        let event = self.previews.asset_thumbnails.tasks.poll()?;
        let pending = self.previews.asset_thumbnails.coordinator.jobs_mut().finish_read();
        if self.previews.asset_thumbnails.read.finish() {
            return Some(
                self.thumbnail_progress_outcome("已丢弃取消的缩略图读取回执", previous_revision),
            );
        }
        if !self.refresh_asset_thumbnail_read_context() {
            return Some(self.thumbnail_progress_outcome(
                "缩略图读取回执等待重新授权，稍后重试",
                previous_revision,
            ));
        }
        match event {
            Ok(event)
                if pending.as_ref() == Some(&event.key)
                    && self.previews.asset_thumbnails.key_is_current(&event.key)
                    && self.document_revision == Some(event.key.project_revision) =>
            {
                match event.result {
                    Ok(ThumbnailReadResult::Disk(hit)) => {
                        match self.authorize_thumbnail_result(&event.key, &hit.dependencies) {
                            Ok(()) => self.previews.asset_thumbnails.complete_disk(event.key, hit),
                            Err(cause) if cause.code() == ProjectSessionErrorCode::Unsupported => {
                                self.previews.asset_thumbnails
                                    .coordinator
                                    .record_cache_miss(event.key, None);
                            }
                            Err(cause) => self.previews.asset_thumbnails.read_failed(&event.key, &cause),
                        }
                    }
                    Ok(ThumbnailReadResult::DiskMiss(fault)) => {
                        if let Some(error) = &fault {
                            log::warn!("thumbnail derived-cache read failed: {error}");
                        }
                        self.previews.asset_thumbnails
                            .coordinator
                            .record_cache_miss(event.key, fault);
                    }
                    Ok(ThumbnailReadResult::Snapshot(snapshot, cache_fault)) => {
                        if let Some(error) = cache_fault {
                            log::warn!("thumbnail derived-cache read failed: {error}");
                            self.previews.asset_thumbnails
                                .coordinator
                                .record_cache_read_error(&error);
                        }
                        if snapshot.project == event.key.project
                            && snapshot.project_revision == event.key.project_revision
                            && snapshot.root.asset == event.key.asset
                            && snapshot.root.revision == event.key.revision
                            && self
                                .previews.asset_thumbnails
                                .coordinator
                                .resource(event.key.asset)
                                .is_some_and(|resource| resource.kind == snapshot.kind)
                        {
                            self.previews.asset_thumbnails
                                .coordinator
                                .mark_read_succeeded(event.key.asset);
                            self.previews.asset_thumbnails
                                .coordinator
                                .jobs_mut()
                                .install_ready(event.key, snapshot);
                        } else {
                            self.previews.asset_thumbnails
                                .fail(&event.key, "缩略图资源快照身份不匹配");
                        }
                    }
                    Err(error) => self.previews.asset_thumbnails.read_failed(&event.key, &error),
                }
            }
            Ok(_) => {} // An old project, revision or now-hidden item never reaches the GPU.
            Err(error) => {
                if let Some(key) = pending.filter(|key| self.previews.asset_thumbnails.key_is_current(key)) {
                    self.previews.asset_thumbnails
                        .fail(&key, format!("缩略图读取任务失败：{error}"));
                }
            }
        }
        Some(self.thumbnail_progress_outcome("资源缩略图状态已更新", previous_revision))
    }

    fn thumbnail_progress_outcome(
        &self,
        status: &str,
        previous_revision: Option<ProjectRevision>,
    ) -> ProjectControllerOutcome {
        let mut progress = preview_pixels_outcome(status, PreviewPixelsChange::Thumbnails);
        // A completion can discover an external PR and refresh the Catalog.
        // That is a real model change, not disposable pixel-only progress.
        progress.model_changed = previous_revision != self.document_revision;
        progress
    }

    fn refresh_asset_thumbnail_read_context(&mut self) -> bool {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail) {
            return false;
        }
        let changed = self.session.as_ref().is_some_and(|session| {
            session.current_explorer_snapshot().is_ok_and(|snapshot| {
                self.document_revision != Some(ProjectRevision::new(snapshot.generation))
                    || self
                        .previews.asset_thumbnails
                        .coordinator
                        .scope()
                        .is_some_and(|scope| {
                            scope.project != snapshot.project_id
                                || scope.revision.value() != snapshot.generation
                        })
            })
        });
        if changed {
            // Bring Browser/document metadata forward together before accepting any completion.
            // refresh_asset_thumbnails itself never schedules a reader, so this cannot duplicate it.
            self.refresh();
        }
        self.refresh_asset_thumbnails();
        self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail)
            && self.previews.asset_thumbnails.coordinator.scope().is_some()
    }
}

fn thumbnail_limits() -> SceneSnapshotLimits {
    SceneSnapshotLimits {
        max_author_bytes: 0,
        max_descriptor_bytes: DESCRIPTOR_BYTES,
        max_resource_bytes: SOURCE_BYTES,
        max_resources: 128,
        max_blocks: 256,
        projection: ProjectionLimits {
            max_draws: 1024,
            ..Default::default()
        },
    }
}

#[cfg(all(not(target_arch = "wasm32"), test))]
fn native_thumbnail_cache_store() -> Option<Arc<cell_storage::DesktopFsStorage>> {
    // Unit tests inject an isolated mount explicitly; never touch the user's cache.
    None
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn native_thumbnail_cache_store() -> Option<Arc<cell_storage::DesktopFsStorage>> {
    use std::{path::PathBuf, sync::OnceLock};
    static STORE: OnceLock<Option<Arc<cell_storage::DesktopFsStorage>>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            let root = if cfg!(target_os = "macos") {
                PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches/Cell")
            } else if cfg!(target_os = "windows") {
                PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Cell/Cache")
            } else if let Some(root) = std::env::var_os("XDG_CACHE_HOME") {
                PathBuf::from(root).join("cell")
            } else {
                PathBuf::from(std::env::var_os("HOME")?).join(".cache/cell")
            };
            cell_storage::DesktopFsStorage::builder()
                .mount(cell_storage::StorageScheme::Cache, root)
                .build()
                .ok()
                .map(Arc::new)
        })
        .clone()
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_arch = "wasm32"))]
    use super::super::tests::{controller_fixture, drain_scene_tasks};
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    fn import_thumbnail_fixture(controller: &mut ProjectController, name: &str) {
        fn settle(controller: &mut ProjectController) {
            let deadline = Instant::now() + Duration::from_secs(10);
            while controller.needs_background_poll()
                || controller.has_pending_publication()
                || controller.has_pending_operation()
            {
                if let Some(result) = controller.poll_async() {
                    assert!(result.error_code.is_none(), "fixture setup: {result:?}");
                }
                assert!(
                    Instant::now() < deadline,
                    "fixture directory did not settle"
                );
                std::thread::yield_now();
            }
        }
        settle(controller);
        let imported = controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            name.into(),
        );
        let results = drain_scene_tasks(controller, imported);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "fixture import: {results:?}"
        );
        settle(controller);
        let saved = controller.save_project();
        let results = drain_scene_tasks(controller, saved);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "fixture save: {results:?}"
        );
        settle(controller);
        controller.refresh();
    }

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }

    fn key(value: u128) -> ThumbnailRequestKey {
        ThumbnailRequestKey {
            project: ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap(),
            asset: asset(value),
            revision: AssetRevisionId::from_bytes((value + 1000).to_be_bytes()).unwrap(),
            project_revision: ProjectRevision::new(7),
            generation: 3,
            profile: THUMBNAIL_PROFILE,
        }
    }

    fn state(keys: &[ThumbnailRequestKey]) -> AssetThumbnailState {
        let mut state = AssetThumbnailState::default();
        if let Some(first) = keys.first() {
            for _ in 0..first.generation {
                state.coordinator.reset();
            }
            state.coordinator.set_scope(ThumbnailScope {
                project: first.project,
                revision: first.project_revision,
                generation: first.generation,
            });
        }
        let mut resources = BTreeMap::new();
        for key in keys {
            resources.insert(
                key.asset,
                ThumbnailResource {
                    revision: key.revision,
                    kind: AssetKind::Model,
                },
            );
        }
        state
            .coordinator
            .set_visible(keys.iter().map(|key| key.asset).collect());
        state.coordinator.set_projected_resources(resources);
        state
    }

    fn raster() -> ImageRaster {
        ImageRaster {
            pixels: vec![127; (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize].into(),
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
        }
    }

    #[test]
    fn unrelated_project_revision_reuses_thumbnail_but_dependency_head_change_invalidates_it() {
        let root = key(10);
        let dependent = asset(99);
        let pinned = AssetRevisionId::from_bytes(199_u128.to_be_bytes()).unwrap();
        let mut current = state(std::slice::from_ref(&root));
        current.coordinator.complete_disk(
            root.clone(),
            ThumbnailCacheHit {
                raster: raster(),
                dependencies: thumbnail_cache::ThumbnailDependencies::from([
                    thumbnail_cache::ThumbnailDependency {
                        asset: dependent,
                        revision: pinned,
                        follows_head: true,
                    },
                ]),
            },
        );
        current.rebase_same_project();
        let scope = ThumbnailScope {
            project: root.project,
            revision: ProjectRevision::new(root.project_revision.value() + 1),
            generation: root.generation,
        };
        current.coordinator.set_scope(scope);
        current
            .coordinator
            .set_projected_resources(BTreeMap::from([(
                root.asset,
                ThumbnailResource {
                    revision: root.revision,
                    kind: AssetKind::Model,
                },
            )]));
        current.reauthorize_cache(scope, |dep| {
            dep.asset == dependent && dep.revision == pinned
        });
        assert!(current.next_candidate().is_none());
        assert_eq!(
            current
                .coordinator
                .cached(root.asset)
                .unwrap()
                .key
                .project_revision,
            scope.revision
        );

        let newer = AssetRevisionId::from_bytes(200_u128.to_be_bytes()).unwrap();
        current.reauthorize_cache(scope, |dep| dep.asset == dependent && dep.revision == newer);
        assert_eq!(current.coordinator.cache_len(), 0);
        assert_eq!(current.next_candidate().unwrap().0.asset, root.asset);
    }

    #[test]
    fn gpu_wait_does_not_request_continuous_poll_but_cpu_work_and_next_candidate_do() {
        let first = key(10);
        let second = key(11);
        let mut current = state(&[first.clone(), second.clone()]);
        assert!(
            current.needs_background_poll(),
            "an idle candidate still needs scheduling"
        );
        current
            .coordinator
            .jobs_mut()
            .begin_gpu(first.clone(), Default::default());
        assert!(current.is_pending(), "the one-task gate must remain held");
        assert!(current.next_candidate().is_some());
        assert!(
            !current.needs_background_poll(),
            "queued candidates cannot bypass the active GPU gate"
        );
        current.coordinator.jobs_mut().begin_read(second.clone());
        assert!(
            current.needs_background_poll(),
            "CPU read receipts must still be drained"
        );
        current.coordinator.jobs_mut().clear_pending_read();
        assert!(current.complete_gpu(ThumbnailResult {
            key: first,
            result: Ok(raster())
        }));
        assert!(
            current.needs_background_poll(),
            "GPU completion must allow the next idle candidate"
        );
        current
            .coordinator
            .jobs_mut()
            .begin_gpu(second.clone(), Default::default());
        assert!(!current.needs_background_poll());
        assert!(current.complete_gpu(ThumbnailResult {
            key: second,
            result: Err("test failure".into())
        }));
        assert!(!current.needs_background_poll());
    }

    #[test]
    fn gpu_completion_requires_all_identity_fields_and_current_visibility() {
        let original = key(10);
        let mut variants = Vec::new();
        let mut changed = original.clone();
        changed.project = ProjectId::from_bytes(2_u128.to_be_bytes()).unwrap();
        variants.push(changed);
        let mut changed = original.clone();
        changed.project_revision = ProjectRevision::new(8);
        variants.push(changed);
        let mut changed = original.clone();
        changed.revision = key(11).revision;
        variants.push(changed);
        let mut changed = original.clone();
        changed.asset = asset(11);
        variants.push(changed);
        let mut changed = original.clone();
        changed.generation += 1;
        variants.push(changed);
        let mut changed = original.clone();
        changed.profile += 1;
        variants.push(changed);
        for stale in variants {
            let mut current = state(std::slice::from_ref(&original));
            current
                .coordinator
                .jobs_mut()
                .begin_gpu(stale.clone(), Default::default());
            assert!(!current.complete_gpu(ThumbnailResult {
                key: stale,
                result: Ok(raster())
            }));
            assert_eq!(current.coordinator.cache_len(), 0);
            assert!(current.coordinator.jobs().gpu_pending().is_none());
        }
        let mut hidden = state(std::slice::from_ref(&original));
        hidden
            .coordinator
            .jobs_mut()
            .begin_gpu(original.clone(), Default::default());
        hidden.coordinator.clear_visible();
        assert!(!hidden.complete_gpu(ThumbnailResult {
            key: original,
            result: Ok(raster())
        }));
        assert_eq!(hidden.coordinator.cache_len(), 0);
        assert!(hidden.coordinator.jobs().gpu_pending().is_none());
    }

    #[test]
    fn unrelated_gpu_receipt_cannot_release_current_job() {
        let current_key = key(10);
        let mut current = state(std::slice::from_ref(&current_key));
        current
            .coordinator
            .jobs_mut()
            .begin_gpu(current_key.clone(), Default::default());
        assert!(!current.complete_gpu(ThumbnailResult {
            key: key(11),
            result: Ok(raster())
        }));
        assert_eq!(current.coordinator.jobs().gpu_pending(), Some(&current_key));
        assert!(current.complete_gpu(ThumbnailResult {
            key: current_key.clone(),
            result: Ok(raster())
        }));
        assert!(current.coordinator.jobs().gpu_pending().is_none());
        assert!(current.coordinator.cache_contains(current_key.asset));
        assert!(!current.is_pending());
    }

    #[test]
    fn project_reset_retains_inflight_receipts_but_drops_authorized_pixels() {
        let old = key(10);
        let mut current = state(std::slice::from_ref(&old));
        current.coordinator.jobs_mut().begin_read(old.clone());
        current
            .coordinator
            .jobs_mut()
            .begin_gpu(old.clone(), Default::default());
        current.coordinator.complete_disk(
            old.clone(),
            ThumbnailCacheHit {
                raster: raster(),
                dependencies: Default::default(),
            },
        );
        let context = current.read.begin(cell_storage::OperationPriority::Low);
        current.reset();
        assert!(context.cancellation.is_cancelled());
        assert_eq!(current.coordinator.generation(), old.generation + 1);
        assert_eq!(current.coordinator.jobs().pending_read(), Some(&old));
        assert_eq!(current.coordinator.jobs().gpu_pending(), Some(&old));
        assert!(current.coordinator.scope().is_none());
        assert_eq!(current.coordinator.cache_len(), 0);
        assert!(current.coordinator.visible().is_empty());
        assert!(current.is_pending());
        assert!(!current.complete_gpu(ThumbnailResult {
            key: old,
            result: Ok(raster())
        }));
        assert!(current.coordinator.jobs().gpu_pending().is_none());
        assert_eq!(current.coordinator.cache_len(), 0);
    }

    #[test]
    fn transient_errors_are_bounded_and_cannot_starve_following_resources() {
        let first = key(10);
        let second = key(11);
        let mut current = state(&[first.clone(), second.clone()]);
        let busy = ProjectSessionPortError::new(ProjectSessionErrorCode::Busy, "preview", "busy");
        for _ in 1..TRANSIENT_RETRIES {
            current.read_failed(&first, &busy);
            assert_eq!(current.next_candidate().unwrap().0, first);
        }
        current.read_failed(&first, &busy);
        assert_eq!(current.next_candidate().unwrap().0, second);
        current.fail(&second, "unsupported");
        assert!(!current.is_pending());
        current.clear_failures();
        assert_eq!(current.next_candidate().unwrap().0, first);
    }

    #[test]
    fn invalid_gpu_dimensions_and_failure_keep_default_icon() {
        let id = key(10);
        let mut current = state(std::slice::from_ref(&id));
        current
            .coordinator
            .jobs_mut()
            .begin_gpu(id.clone(), Default::default());
        let mut invalid = raster();
        invalid.width += 1;
        assert!(current.complete_gpu(ThumbnailResult {
            key: id.clone(),
            result: Ok(invalid)
        }));
        assert_eq!(current.coordinator.cache_len(), 0);
        assert!(current.coordinator.failure(id.asset).is_some());
        assert!(!current.is_pending());
        current.clear_failures();
        current
            .coordinator
            .jobs_mut()
            .begin_gpu(id.clone(), Default::default());
        assert!(current.complete_gpu(ThumbnailResult {
            key: id.clone(),
            result: Err("no GPU".into())
        }));
        assert_eq!(current.coordinator.cache_len(), 0);
        assert!(current.coordinator.failure(id.asset).is_some());
    }

    #[test]
    fn visible_interest_is_deduplicated_and_bounded_without_background_catalog_scan() {
        let ids: Vec<_> = (1..=80)
            .flat_map(|value| [asset(value), asset(value)])
            .collect();
        let interest = visible_interest(&ids, |_| true);
        assert_eq!(interest.len(), VISIBLE_LIMIT);
        assert_eq!(interest[0], asset(1));
        assert_eq!(interest[VISIBLE_LIMIT - 1], asset(VISIBLE_LIMIT as u128));
        let limits = thumbnail_limits();
        assert_eq!(limits.max_author_bytes, 0);
        assert_eq!(limits.max_resource_bytes, SOURCE_BYTES);
        assert_eq!(limits.max_resources, 128);
        assert_eq!(limits.max_blocks, 256);
        assert_eq!(limits.projection.max_draws, 1024);
    }

    #[test]
    fn identical_visible_frames_skip_metadata_but_parent_revision_and_reset_invalidate_memo() {
        let first = key(10);
        let context = InterestContext {
            project: Some(first.project),
            revision: Some(first.project_revision),
            generation: first.generation,
        };
        let mut current = state(std::slice::from_ref(&first));
        let ids: Vec<_> = (1..=2048).map(asset).collect();
        assert!(current.update_interest(&ids, context));
        assert_eq!(current.coordinator.raw_interest().len(), RAW_INTEREST_LIMIT);
        assert!(!current.update_interest(&ids, context));
        let revision_changed = InterestContext {
            revision: Some(ProjectRevision::new(8)),
            ..context
        };
        assert!(current.update_interest(&ids, revision_changed));
        assert!(!current.update_interest(&ids, revision_changed));
        current.reset();
        assert!(current.coordinator.raw_interest().is_empty());
        assert!(current.update_interest(&ids, context));
    }
    #[test]
    fn cancelled_thumbnail_remains_retryable_without_failure_or_busy_attempt() {
        let key = key(10);
        let mut current = state(std::slice::from_ref(&key));
        current.read_failed(
            &key,
            &ProjectSessionPortError::new(ProjectSessionErrorCode::Cancelled, "read", "cancelled"),
        );
        assert!(current.coordinator.failure(key.asset).is_none());
        assert_eq!(current.coordinator.retry_count(key.asset), 0);
        assert_eq!(current.next_candidate().unwrap().0, key);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn thumbnail_completion_that_discovers_external_revision_keeps_full_model_projection() {
        let (_dir, mut controller) = controller_fixture("ThumbnailExternalRevision");
        import_thumbnail_fixture(&mut controller, "External.glb");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.needs_background_poll() || controller.has_pending_publication() {
            controller.poll_async_without_publication();
            assert!(Instant::now() < deadline, "published setup must drain");
            std::thread::yield_now();
        }
        let asset = controller.material_preview_models()[0].0;
        controller.set_visible_asset_thumbnails(&[asset]);
        assert!(controller.request_idle_asset_thumbnail());
        // Retain the real read receipt, allowing another actor to change the
        // catalog before its normal UI-thread delivery/qualification.
        let receipt = loop {
            if let Some(result) = controller.previews.asset_thumbnails.tasks.poll() {
                break result.unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "actual thumbnail read must finish"
            );
            std::thread::yield_now();
        };
        let session = controller.session.as_ref().unwrap().clone();
        let project = session.manifest().project_id;
        let previous = controller.document_revision;
        let result = pollster::block_on(session.execute_command(
            cell_project::ProjectCommand::CreateAsset {
                kind: AssetKind::Custom("ui".into()),
                parent: cell_project::ProjectEntryRef::Project { id: project },
                name: "External.eui".into(),
            },
            "external catalog actor".into(),
        ))
        .unwrap();
        assert!(matches!(
            result.status,
            cell_project::ProjectCommandStatus::Applied
                | cell_project::ProjectCommandStatus::AcceptedInSession
        ));
        assert_eq!(
            controller.document_revision, previous,
            "this controller has not consumed the external actor's result"
        );
        assert!(matches!(
            controller
                .previews.asset_thumbnails
                .tasks
                .dispatch(move || async move { receipt }),
            Ok(cell_project::task_host::ProjectTaskDispatch::Pending)
        ));
        let outcome = loop {
            if let Some(outcome) = controller.poll_asset_thumbnails() {
                break outcome;
            }
            assert!(Instant::now() < deadline, "delayed receipt must arrive");
            std::thread::yield_now();
        };
        assert_ne!(controller.document_revision, previous);
        assert!(
            outcome.model_changed,
            "actual Catalog refresh must bypass the pure-pixel Host path"
        );
        assert_eq!(
            outcome.preview_pixels,
            Some(PreviewPixelsChange::Thumbnails)
        );
        assert!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .ready()
                .is_none(),
            "old-revision source cannot reach the GPU"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn visible_disk_hit_is_installed_without_waiting_for_generation_idle() {
        let (_project_dir, mut controller) = controller_fixture("ThumbnailHotCache");
        import_thumbnail_fixture(&mut controller, "HotCache.glb");
        import_thumbnail_fixture(&mut controller, "HotCacheSecond.glb");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.needs_background_poll() || controller.has_pending_publication() {
            if let Some(outcome) = controller.poll_async_without_publication() {
                assert!(
                    outcome.error_code.is_none(),
                    "setup thumbnail source: {outcome:?}"
                );
            }
            assert!(
                Instant::now() < deadline,
                "published thumbnail source must drain: {}",
                controller.source_busy_observation_for_test()
            );
            std::thread::yield_now();
        }
        let session = controller.session.as_ref().unwrap();
        if let Some(documents) = session.document_session() {
            let state = documents.state().unwrap();
            assert!(!state.dirty && !state.save_in_flight && !state.publication_uncertain);
        } else {
        }
        let models = controller.material_preview_models();
        let visible = [models[0].0, models[1].0];
        controller.set_visible_asset_thumbnails(&visible);
        let asset = visible[1];
        let key = controller
            .previews.asset_thumbnails
            .coordinator
            .next_candidate_where(|key| key.asset == asset)
            .unwrap()
            .0;
        let cache_dir = tempfile::tempdir().unwrap();
        let store = Arc::new(
            cell_storage::DesktopFsStorage::builder()
                .mount(cell_storage::StorageScheme::Cache, cache_dir.path())
                .build()
                .unwrap(),
        );
        pollster::block_on(thumbnail_cache::save(
            store.as_ref(),
            ThumbnailIdentity::from(&key),
            &Default::default(),
            &raster(),
            &OperationContext::default(),
            CacheLimits::NATIVE,
        ))
        .unwrap();
        controller.previews.asset_thumbnails.cache_store = Some(store);

        assert!(controller.request_asset_thumbnail_cache_lookup());
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.previews.asset_thumbnails.coordinator.disk_probe_count() == 0 {
            if let Some(outcome) = controller.poll_async() {
                eprintln!(
                    "cold thumbnail receipt: {outcome:?}; PR={:?}; publication={}; worker={}; pending={:?}; {}",
                    controller.document_revision,
                    controller.has_pending_publication(),
                    controller.previews.asset_thumbnails.tasks.is_pending(),
                    controller
                        .previews.asset_thumbnails
                        .coordinator
                        .jobs()
                        .pending_read(),
                    controller.source_busy_observation_for_test()
                );
            }
            // The App requests cache-only work each frame. A disposable read can
            // return Busy or retire with an old context; let the same bounded
            // reader policy schedule it again without enabling generation.
            if controller.previews.asset_thumbnails.coordinator.disk_probe_count() == 0 {
                controller.request_asset_thumbnail_cache_lookup();
            }
            assert!(
                Instant::now() < deadline,
                "cold thumbnail lookup timed out: PR={:?}; publication={}; worker={}; pending={:?}; next={:?}; {}",
                controller.document_revision,
                controller.has_pending_publication(),
                controller.previews.asset_thumbnails.tasks.is_pending(),
                controller
                    .previews.asset_thumbnails
                    .coordinator
                    .jobs()
                    .pending_read(),
                controller
                    .previews.asset_thumbnails
                    .next_candidate()
                    .map(|(key, _)| key),
                controller.source_busy_observation_for_test()
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .first_disk_probe()
                .unwrap()
                .asset,
            visible[0]
        );
        assert!(controller.request_asset_thumbnail_cache_lookup());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !controller
            .previews.asset_thumbnails
            .coordinator
            .cache_contains(asset)
        {
            controller.poll_async();
            if !controller
                .previews.asset_thumbnails
                .coordinator
                .cache_contains(asset)
            {
                controller.request_asset_thumbnail_cache_lookup();
            }
            assert!(Instant::now() < deadline, "hot thumbnail lookup timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!controller.previews.asset_thumbnails.read_in_flight());
        assert!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .ready()
                .is_none()
        );
        assert!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .gpu_pending()
                .is_none()
        );
        assert!(controller.request_idle_asset_thumbnail());
        assert!(controller.previews.asset_thumbnails.read_in_flight());
        controller.previews.asset_thumbnails.cancel_read();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn consecutive_gpu_results_are_both_saved_while_first_cache_write_is_pending() {
        let (_project_dir, mut controller) = controller_fixture("ThumbnailWriteBehind");
        for name in ["First.glb", "Second.glb"] {
            import_thumbnail_fixture(&mut controller, name);
        }
        // Imports can finish while their view metadata is still deferred. This
        // fixture needs a qualified source before injecting GPU completions;
        // changing viewport interest no longer performs that synchronous query.
        controller.refresh();
        let models = controller.material_preview_models();
        let visible = [models[0].0, models[1].0];
        controller.set_visible_asset_thumbnails(&visible);
        let keys: Vec<_> = visible
            .iter()
            .map(|asset| {
                controller
                    .previews.asset_thumbnails
                    .coordinator
                    .next_candidate_where(|key| key.asset == *asset)
                    .unwrap()
                    .0
            })
            .collect();
        let cache_dir = tempfile::tempdir().unwrap();
        let store = Arc::new(
            cell_storage::DesktopFsStorage::builder()
                .mount(cell_storage::StorageScheme::Cache, cache_dir.path())
                .build()
                .unwrap(),
        );
        controller.previews.asset_thumbnails.cache_store = Some(store.clone());
        for (index, key) in keys.iter().enumerate() {
            controller
                .previews.asset_thumbnails
                .coordinator
                .jobs_mut()
                .begin_gpu(key.clone(), Default::default());
            let accepted = controller.accept_asset_thumbnail_result(ThumbnailResult {
                key: key.clone(),
                result: Ok(raster()),
            });
            assert!(
                accepted,
                "key={key:?}, scope={:?}, document_revision={:?}, current={}",
                controller.previews.asset_thumbnails.coordinator.scope(),
                controller.document_revision,
                controller.previews.asset_thumbnails.key_is_current(key)
            );
            if index == 0 {
                assert!(controller.previews.asset_thumbnails.cache_writes.is_pending());
                assert!(
                    controller
                        .read_metadata_admitted(super::super::read_tasks::ReadLane::Thumbnail),
                    "a derived-cache write must not block the next authorized read"
                );
            }
        }
        assert!(controller.previews.asset_thumbnails.cache_writes.is_pending());
        assert_eq!(controller.previews.asset_thumbnails.write_queue.queued_len(), 1);
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.previews.asset_thumbnails.write_queue.has_work() {
            controller.poll_asset_thumbnails();
            assert!(Instant::now() < deadline, "derived cache writes timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            controller
                .previews.asset_thumbnails
                .write_queue
                .last_error()
                .is_none()
        );
        let catalog = controller
            .session
            .as_ref()
            .unwrap()
            .current_catalog()
            .unwrap();
        for key in keys {
            let hit = pollster::block_on(thumbnail_cache::load(
                store.as_ref(),
                ThumbnailIdentity::from(&key),
                &catalog,
                &OperationContext::default(),
            ))
            .unwrap();
            assert!(hit.is_some(), "both GPU results must restart as disk hits");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn cache_write_failure_keeps_visible_gpu_thumbnail_and_records_diagnostic() {
        let (_project_dir, mut controller) = controller_fixture("ThumbnailWriteFailure");
        import_thumbnail_fixture(&mut controller, "Failure.glb");
        let asset = controller.material_preview_models()[0].0;
        controller.set_visible_asset_thumbnails(&[asset]);
        let key = controller
            .previews.asset_thumbnails
            .coordinator
            .next_candidate()
            .unwrap()
            .0;
        assert!(controller.previews.asset_thumbnails.cache_store.is_none());
        controller
            .previews.asset_thumbnails
            .coordinator
            .jobs_mut()
            .begin_gpu(key.clone(), Default::default());
        assert!(controller.accept_asset_thumbnail_result(ThumbnailResult {
            key: key.clone(),
            result: Ok(raster()),
        }));
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.previews.asset_thumbnails.write_queue.has_work() {
            controller.poll_asset_thumbnails();
            assert!(
                Instant::now() < deadline,
                "failed cache write did not drain"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .cache_contains(asset)
        );
        assert_eq!(controller.asset_thumbnail_previews().len(), 1);
        assert_eq!(
            controller.previews.asset_thumbnails.write_queue.last_error(),
            Some("缩略图派生缓存不可用")
        );
        assert_eq!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .cache_health()
                .disk_write_errors,
            1
        );
        assert_eq!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .cache_health()
                .disk_writes,
            0
        );
        assert_eq!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .cache_health()
                .last_error
                .as_deref(),
            Some("缩略图派生缓存不可用")
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn hidden_thumbnail_returns_from_memory_without_another_disk_or_gpu_job() {
        let (_dir, mut controller) = controller_fixture("RetainedHiddenThumbnail");
        import_thumbnail_fixture(&mut controller, "Retained.glb");
        let assets = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .filter(|record| matches!(record.kind, AssetKind::Model | AssetKind::Material))
            .map(|record| record.id)
            .take(2)
            .collect::<Vec<_>>();
        assert_eq!(assets.len(), 2);
        controller.set_visible_asset_thumbnails(&assets[..1]);
        let key = controller
            .previews.asset_thumbnails
            .coordinator
            .next_candidate()
            .unwrap()
            .0;
        controller
            .previews.asset_thumbnails
            .coordinator
            .jobs_mut()
            .begin_gpu(key.clone(), Default::default());
        let pixels = raster();
        assert!(controller.accept_asset_thumbnail_result(ThumbnailResult {
            key,
            result: Ok(pixels.clone())
        }));
        controller.set_visible_asset_thumbnails(&assets[1..]);
        assert!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .cache_contains(assets[0]),
            "invisible is not unauthorized; eviction must follow the cache budget"
        );
        controller.set_visible_asset_thumbnails(&assets[..1]);
        let visible = controller.asset_thumbnail_previews();
        assert_eq!(visible.len(), 1);
        assert!(Arc::ptr_eq(&visible[0].1.pixels, &pixels.pixels));
        assert!(!controller.request_asset_thumbnail_cache_lookup());
        assert!(!controller.request_idle_asset_thumbnail());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn active_cache_miss_defers_model_read_until_idle_request() {
        let (_project_dir, mut controller) = controller_fixture("ThumbnailCacheMiss");
        import_thumbnail_fixture(&mut controller, "Miss.glb");
        let asset = controller.material_preview_models()[0].0;
        controller.set_visible_asset_thumbnails(&[asset]);
        let cache_dir = tempfile::tempdir().unwrap();
        controller.previews.asset_thumbnails.cache_store = Some(Arc::new(
            cell_storage::DesktopFsStorage::builder()
                .mount(cell_storage::StorageScheme::Cache, cache_dir.path())
                .build()
                .unwrap(),
        ));

        assert!(controller.request_asset_thumbnail_cache_lookup());
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.previews.asset_thumbnails.coordinator.disk_probe_count() == 0 {
            controller.poll_async();
            assert!(Instant::now() < deadline, "cache miss lookup timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!controller.previews.asset_thumbnails.read_in_flight());
        assert!(
            controller
                .previews.asset_thumbnails
                .coordinator
                .jobs()
                .ready()
                .is_none()
        );
        assert!(!controller.request_asset_thumbnail_cache_lookup());
        assert!(controller.request_idle_asset_thumbnail());
        assert!(controller.previews.asset_thumbnails.read_in_flight());
        controller.previews.asset_thumbnails.cancel_read();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn set_model_thumbnail_view_persists_view_preserves_blobs_and_advances_revision() {
        use cell_3d::asset::{AssetData, AssetDocument, ModelThumbnailView};

        let (_project_dir, mut controller) = controller_fixture("ThumbnailViewSwitch");
        import_thumbnail_fixture(&mut controller, "Cube.glb");
        let asset = controller.material_preview_models()[0].0;

        let catalog_before = controller.current_catalog().unwrap();
        let rev_before = catalog_before.current_revision(asset).unwrap().clone();
        let aux_blobs_before: Vec<_> = rev_before
            .blobs
            .iter()
            .filter(|blob| blob.role != "content")
            .cloned()
            .collect();
        assert!(
            !aux_blobs_before.is_empty(),
            "imported GLB model must carry auxiliary geometry blobs"
        );

        let read_model = |controller: &ProjectController, revision: AssetRevisionId| {
            let session = controller.session.as_ref().unwrap();
            let blob = pollster::block_on(session.read_resource_blob(
                cell_project::ProjectResourceBlobRequest {
                    project: session.manifest().project_id,
                    asset,
                    revision,
                    role: "content".into(),
                    max_bytes: 8 * 1024 * 1024,
                    expected_project_revision: None,
                },
                cell_storage::OperationContext::default(),
            ))
            .unwrap();
            let AssetDocument {
                data: AssetData::Model(model),
                ..
            } = AssetDocument::decode(&blob.bytes).unwrap()
            else {
                panic!("expected model document");
            };
            model
        };

        let model_before = read_model(&controller, rev_before.id);
        assert_eq!(model_before.thumbnail_view, ModelThumbnailView::Front);

        let outcome =
            controller.set_model_thumbnail_view(asset, &model_before, ModelThumbnailView::Top);
        assert!(
            outcome.error_code.is_none(),
            "set_model_thumbnail_view failed: {outcome:?}"
        );
        let results = drain_scene_tasks(&mut controller, outcome);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "drain set_model_thumbnail_view: {results:?}"
        );

        let catalog_after = controller.current_catalog().unwrap();
        let rev_after = catalog_after.current_revision(asset).unwrap().clone();
        assert_ne!(
            rev_after.id, rev_before.id,
            "thumbnail_view update must advance AssetRevisionId to invalidate caches"
        );
        let aux_blobs_after: Vec<_> = rev_after
            .blobs
            .iter()
            .filter(|blob| blob.role != "content")
            .cloned()
            .collect();
        assert_eq!(
            aux_blobs_after, aux_blobs_before,
            "auxiliary geometry blobs must be preserved across thumbnail_view updates"
        );

        let model_after = read_model(&controller, rev_after.id);
        assert_eq!(model_after.thumbnail_view, ModelThumbnailView::Top);

        // Tampering with a geometry block descriptor must still be rejected.
        let mut tampered = model_after.clone();
        tampered.blocks[0].len += 4;
        let tampered_bytes = AssetDocument::new(AssetData::Model(tampered))
            .encode()
            .unwrap();
        let rejected = controller.execute(
            ProjectCommand::ReplaceAssetContent {
                asset,
                role: "content".into(),
                bytes: tampered_bytes,
            },
            "Tampered blob manifest",
            CommandCompletionEffects::default(),
        );
        let rejected_results = drain_scene_tasks(&mut controller, rejected);
        assert!(
            rejected_results
                .iter()
                .any(|result| result.error_code.is_some()),
            "mismatched geometry blob manifest must be rejected: {rejected_results:?}"
        );
    }
}
