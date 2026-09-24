//! Bounded, idle-only Model/Material preview reads. All state here is disposable view data.

use super::*;
use crate::asset_thumbnail::{
    THUMBNAIL_EDGE, THUMBNAIL_PROFILE, ThumbnailRequestKey, ThumbnailResult,
};
use asset_preview::thumbnail_cache::{self, CacheLimits, ThumbnailCacheHit, ThumbnailIdentity};
use cell_3d::projection::{ProjectionLimits, ResourceVersion};
use cell_project::ProjectRevision;
use scene_editor::AssetResourceSnapshot;
use std::collections::{BTreeMap, BTreeSet};

const CACHE_BYTES: usize = 16 * 1024 * 1024;
const CACHE_ENTRIES: usize = 128;
const VISIBLE_LIMIT: usize = 64;
const RAW_INTEREST_LIMIT: usize = 1024;
const TRANSIENT_RETRIES: u8 = 3;
const DESCRIPTOR_BYTES: u64 = 8 * 1024 * 1024;
const SOURCE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ThumbnailScope {
    project: ProjectId,
    revision: ProjectRevision,
    generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InterestContext {
    project: Option<ProjectId>,
    revision: Option<ProjectRevision>,
    generation: u64,
}

#[derive(Clone)]
struct ThumbnailResource {
    revision: AssetRevisionId,
    kind: AssetKind,
}

struct CachedThumbnail {
    key: ThumbnailRequestKey,
    raster: ImageRaster,
    dependencies: BTreeMap<AssetId, ResourceVersion>,
    touched: u64,
}

struct ThumbnailReadEvent {
    key: ThumbnailRequestKey,
    result: Result<ThumbnailReadResult, ProjectSessionPortError>,
}
enum ThumbnailReadResult {
    Disk(ThumbnailCacheHit),
    Snapshot(Arc<AssetResourceSnapshot>),
}

pub(super) struct AssetThumbnailState {
    tasks: ProjectTaskHost<ThumbnailReadEvent>,
    cache_writes: ProjectTaskHost<()>,
    #[cfg(not(target_arch = "wasm32"))]
    cache_store: Option<Arc<cell_storage::DesktopFsStorage>>,
    pending: Option<ThumbnailRequestKey>,
    read: ReadTaskControl,
    ready: Option<(ThumbnailRequestKey, Arc<AssetResourceSnapshot>)>,
    gpu_pending: Option<ThumbnailRequestKey>,
    gpu_dependencies: Option<BTreeMap<AssetId, ResourceVersion>>,
    scope: Option<ThumbnailScope>,
    generation: u64,
    raw_interest: Vec<AssetId>,
    interest_context: Option<InterestContext>,
    visible: Vec<AssetId>,
    resources: BTreeMap<AssetId, ThumbnailResource>,
    cache: BTreeMap<AssetId, CachedThumbnail>,
    failures: BTreeMap<AssetId, (AssetRevisionId, String)>,
    retries: BTreeMap<AssetId, u8>,
    tick: u64,
}

impl Default for AssetThumbnailState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            cache_writes: ProjectTaskHost::new(),
            #[cfg(not(target_arch = "wasm32"))]
            cache_store: native_thumbnail_cache_store(),
            pending: None,
            read: ReadTaskControl::default(),
            ready: None,
            gpu_pending: None,
            gpu_dependencies: None,
            scope: None,
            generation: 0,
            raw_interest: Vec::new(),
            interest_context: None,
            visible: Vec::new(),
            resources: BTreeMap::new(),
            cache: BTreeMap::new(),
            failures: BTreeMap::new(),
            retries: BTreeMap::new(),
            tick: 0,
        }
    }
}

impl AssetThumbnailState {
    pub(super) fn cancel_read(&self) {
        self.read.cancel();
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending() || self.cache_writes.is_pending()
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
        // Keep both in-flight receipts until consumed. Switching projects must not create a
        // second snapshot reader/GPU job or allow an old receipt to release a newer job.
        self.generation = self
            .generation
            .checked_add(1)
            .expect("asset thumbnail generation exhausted");
        self.invalidate_scope();
        self.raw_interest.clear();
        self.interest_context = None;
        self.visible.clear();
    }

    fn invalidate_scope(&mut self) {
        self.read.cancel();
        self.scope = None;
        self.resources.clear();
        self.ready = None;
        self.gpu_dependencies = None;
        self.cache.clear();
        self.clear_failures();
    }

    fn rebase_same_project(&mut self) {
        self.read.cancel();
        self.scope = None;
        self.resources.clear();
        self.ready = None;
        self.gpu_dependencies = None;
        self.clear_failures();
    }

    fn reauthorize_cache(
        &mut self,
        scope: ThumbnailScope,
        current_revision: impl Fn(AssetId) -> Option<AssetRevisionId>,
    ) {
        let resources = &self.resources;
        self.cache.retain(|asset, cached| {
            resources
                .get(asset)
                .is_some_and(|resource| resource.revision == cached.key.revision)
                && cached
                    .dependencies
                    .iter()
                    .all(|(id, version)| current_revision(*id) == Some(version.revision))
        });
        for cached in self.cache.values_mut() {
            cached.key.project_revision = scope.revision;
            cached.key.generation = scope.generation;
        }
    }

    pub(super) fn clear_failures(&mut self) {
        self.failures.clear();
        self.retries.clear();
    }

    fn update_interest(&mut self, assets: &[AssetId], context: InterestContext) -> bool {
        let bounded = &assets[..assets.len().min(RAW_INTEREST_LIMIT)];
        if self.interest_context == Some(context) && self.raw_interest == bounded {
            return false;
        }
        self.raw_interest.clear();
        self.raw_interest.extend_from_slice(bounded);
        self.interest_context = Some(context);
        true
    }

    #[cfg(test)]
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending()
            || self.pending.is_some()
            || self.ready.is_some()
            || self.gpu_pending.is_some()
            || self.next_candidate().is_some()
    }

    /// GPU work is advanced by the Host's frame budget and completion signals. A candidate
    /// remains visible while its GPU task owns the serial gate; that is not new CPU work.
    pub(super) fn needs_background_poll(&self) -> bool {
        self.read_in_flight()
            || self.cache_writes.is_pending()
            || (self.gpu_pending.is_none()
                && (self.ready.is_some() || self.next_candidate().is_some()))
    }

    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }

    fn key_is_current(&self, key: &ThumbnailRequestKey) -> bool {
        self.scope
            == Some(ThumbnailScope {
                project: key.project,
                revision: key.project_revision,
                generation: key.generation,
            })
            && key.profile == THUMBNAIL_PROFILE
            && self.visible.contains(&key.asset)
            && self.resources.get(&key.asset).is_some_and(|resource| {
                resource.revision == key.revision
                    && matches!(resource.kind, AssetKind::Model | AssetKind::Material)
            })
    }

    fn next_candidate(&self) -> Option<(ThumbnailRequestKey, AssetKind)> {
        let scope = self.scope?;
        self.visible.iter().find_map(|asset| {
            let resource = self.resources.get(asset)?;
            let key = ThumbnailRequestKey {
                project: scope.project,
                asset: *asset,
                revision: resource.revision,
                project_revision: scope.revision,
                generation: scope.generation,
                profile: THUMBNAIL_PROFILE,
            };
            if self
                .cache
                .get(asset)
                .is_some_and(|cached| cached.key == key)
                || self
                    .failures
                    .get(asset)
                    .is_some_and(|(revision, _)| *revision == key.revision)
            {
                return None;
            }
            Some((key, resource.kind.clone()))
        })
    }

    fn cache_bytes(&self) -> usize {
        self.cache
            .values()
            .map(|entry| entry.raster.pixels.len())
            .sum()
    }

    fn trim(&mut self) {
        // At most 64 visible 192px targets fit within the byte budget. Evict hidden LRU entries
        // first so scrolling never causes the current visible directory to endlessly regenerate.
        while self.cache.len() > CACHE_ENTRIES || self.cache_bytes() > CACHE_BYTES {
            let victim = self
                .cache
                .iter()
                .min_by_key(|(asset, entry)| (self.visible.contains(asset), entry.touched))
                .map(|(asset, _)| *asset);
            let Some(victim) = victim else { break };
            self.cache.remove(&victim);
        }
        while self.failures.len() > CACHE_ENTRIES {
            let victim = self
                .failures
                .keys()
                .find(|asset| !self.visible.contains(asset))
                .copied();
            let Some(victim) = victim else { break };
            self.failures.remove(&victim);
        }
    }

    fn fail(&mut self, key: &ThumbnailRequestKey, message: impl AsRef<str>) {
        self.failures.insert(
            key.asset,
            (key.revision, message.as_ref().chars().take(512).collect()),
        );
        self.retries.remove(&key.asset);
        self.trim();
    }

    fn read_failed(&mut self, key: &ThumbnailRequestKey, error: &ProjectSessionPortError) {
        if error.code() == ProjectSessionErrorCode::Cancelled {
            return;
        }
        if matches!(
            error.code(),
            ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::RevisionConflict
        ) {
            let attempts = self.retries.entry(key.asset).or_default();
            *attempts = attempts.saturating_add(1);
            if *attempts >= TRANSIENT_RETRIES {
                self.fail(key, "缩略图读取暂时不可用，请刷新项目后重试");
            }
        } else {
            self.fail(key, error.provider_message());
        }
    }

    fn complete_gpu(&mut self, result: ThumbnailResult) -> bool {
        if self.gpu_pending.as_ref() != Some(&result.key) {
            return false;
        }
        self.gpu_pending = None;
        let dependencies = self.gpu_dependencies.take().unwrap_or_default();
        if !self.key_is_current(&result.key) {
            return false;
        }
        let pixels = result.result.and_then(validate_raster);
        match pixels {
            Ok(raster) => {
                self.tick = self.tick.wrapping_add(1);
                self.failures.remove(&result.key.asset);
                self.retries.remove(&result.key.asset);
                self.cache.insert(
                    result.key.asset,
                    CachedThumbnail {
                        key: result.key,
                        raster,
                        dependencies,
                        touched: self.tick,
                    },
                );
                self.trim();
            }
            Err(error) => self.fail(&result.key, error),
        }
        true
    }

    fn complete_disk(&mut self, key: ThumbnailRequestKey, hit: ThumbnailCacheHit) {
        if !self.key_is_current(&key) {
            return;
        }
        if let Ok(raster) = validate_raster(hit.raster) {
            self.tick = self.tick.wrapping_add(1);
            self.failures.remove(&key.asset);
            self.retries.remove(&key.asset);
            self.cache.insert(
                key.asset,
                CachedThumbnail {
                    key,
                    raster,
                    dependencies: hit.dependencies,
                    touched: self.tick,
                },
            );
            self.trim();
        }
    }
}

impl ProjectController {
    /// The Browser supplies visible interest, not a request to scan all project resources.
    pub fn set_visible_asset_thumbnails(&mut self, assets: &[AssetId]) -> bool {
        if self.asset_thumbnails.pending.as_ref().is_some_and(|p| {
            !assets.contains(&p.asset)
                || Some(p.project) != self.current_project_id()
                || Some(p.project_revision) != self.document_revision
        }) {
            self.asset_thumbnails.read.cancel();
        }
        // The visible IDs are supplied again on the next frame. Do not mark this interest
        // accepted before its metadata can be queried after the active model read completes.
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail) {
            return false;
        }
        let context = InterestContext {
            project: self.current_project_id(),
            revision: self.document_revision,
            generation: self.asset_thumbnails.generation,
        };
        let context_changed = self.asset_thumbnails.interest_context != Some(context);
        // This API is called while panning unrelated image documents. Repeated interest within
        // the parent's already-observed context must not clone Catalog or Explorer every frame.
        // Actual source reads and completions still refresh the authoritative scope below.
        if !self.asset_thumbnails.update_interest(assets, context) {
            return false;
        }
        if assets.is_empty() {
            self.asset_thumbnails.visible.clear();
            self.asset_thumbnails.ready = None;
            return true;
        }
        let catalog = self
            .session
            .as_ref()
            .and_then(|session| session.current_catalog().ok());
        let visible = visible_interest(&self.asset_thumbnails.raw_interest, catalog.as_ref());
        if self.asset_thumbnails.visible == visible && !context_changed {
            return false;
        }
        self.asset_thumbnails.visible = visible;
        self.asset_thumbnails.tick = self.asset_thumbnails.tick.wrapping_add(1);
        for asset in &self.asset_thumbnails.visible {
            if let Some(cached) = self.asset_thumbnails.cache.get_mut(asset) {
                cached.touched = self.asset_thumbnails.tick;
            }
        }
        self.refresh_asset_thumbnails();
        true
    }

    pub(super) fn refresh_asset_thumbnails(&mut self) {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail) {
            return;
        }
        let Some(session) = self.session.as_ref() else {
            self.asset_thumbnails.invalidate_scope();
            return;
        };
        let Ok(snapshot) = session.current_explorer_snapshot() else {
            self.asset_thumbnails.invalidate_scope();
            return;
        };
        let project = session.manifest().project_id;
        if snapshot.project_id != project {
            self.asset_thumbnails.invalidate_scope();
            return;
        }
        let scope = ThumbnailScope {
            project,
            revision: ProjectRevision::new(snapshot.generation),
            generation: self.asset_thumbnails.generation,
        };
        if self.asset_thumbnails.scope != Some(scope) {
            if self
                .asset_thumbnails
                .scope
                .is_some_and(|old| old.project == scope.project)
            {
                self.asset_thumbnails.rebase_same_project();
            } else {
                self.asset_thumbnails.invalidate_scope();
            }
            self.asset_thumbnails.scope = Some(scope);
        }
        let Ok(catalog) = session.current_catalog() else {
            self.asset_thumbnails.invalidate_scope();
            return;
        };
        if catalog.project_id != scope.project
            || !session.current_explorer_snapshot().is_ok_and(|latest| {
                latest.project_id == scope.project && latest.generation == scope.revision.value()
            })
        {
            self.asset_thumbnails.invalidate_scope();
            return;
        }
        // Re-filter the bounded raw interest after metadata recovery or a parent revision change.
        // This also admits an item whose kind changed while the visible IDs stayed identical.
        self.asset_thumbnails.visible =
            visible_interest(&self.asset_thumbnails.raw_interest, Some(&catalog));
        self.asset_thumbnails.resources = self
            .asset_thumbnails
            .visible
            .iter()
            .filter_map(|asset| {
                let record = catalog.assets.get(asset)?;
                if record.id != *asset
                    || !matches!(record.kind, AssetKind::Model | AssetKind::Material)
                {
                    return None;
                }
                let revision = record.current_revision?;
                if catalog.revisions.get(&revision)?.asset_id != *asset {
                    return None;
                }
                Some((
                    *asset,
                    ThumbnailResource {
                        revision,
                        kind: record.kind.clone(),
                    },
                ))
            })
            .collect();
        self.asset_thumbnails.reauthorize_cache(scope, |id| {
            catalog
                .assets
                .get(&id)
                .filter(|record| record.id == id)
                .and_then(|record| record.current_revision)
        });
        self.asset_thumbnails
            .retries
            .retain(|asset, _| self.asset_thumbnails.resources.contains_key(asset));
        if self
            .asset_thumbnails
            .ready
            .as_ref()
            .is_some_and(|(key, _)| !self.asset_thumbnails.key_is_current(key))
        {
            self.asset_thumbnails.ready = None;
        }
        self.asset_thumbnails.trim();
    }

    /// Called only by the App's idle scheduler. Author operations and image reads take priority.
    pub fn request_idle_asset_thumbnail(&mut self) -> bool {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail)
            || self.asset_thumbnails.tasks.is_pending()
            || self.asset_thumbnails.cache_writes.is_pending()
            || self.asset_thumbnails.pending.is_some()
            || self.asset_thumbnails.ready.is_some()
            || self.asset_thumbnails.gpu_pending.is_some()
            || self.asset_thumbnails.next_candidate().is_none()
        {
            return false;
        }
        if !self.refresh_asset_thumbnail_read_context()
            || !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail)
            || self.asset_thumbnails.tasks.is_pending()
            || self.asset_thumbnails.cache_writes.is_pending()
            || self.asset_thumbnails.pending.is_some()
            || self.asset_thumbnails.ready.is_some()
            || self.asset_thumbnails.gpu_pending.is_some()
        {
            return false;
        }
        let Some((key, kind)) = self.asset_thumbnails.next_candidate() else {
            return false;
        };
        if self.document_revision != Some(key.project_revision) {
            return false;
        }
        let Some(session) = self.session.clone() else {
            return false;
        };
        self.asset_thumbnails.pending = Some(key.clone());
        let context = self
            .asset_thumbnails
            .read
            .begin(cell_storage::OperationPriority::Low);
        let worker_key = key.clone();
        let cache = self.resource_cache.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let cache_store = self.asset_thumbnails.cache_store.clone();
        let dispatch = self.asset_thumbnails.tasks.dispatch(move || async move {
            if let Ok(catalog) = session.current_catalog() {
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
                if authorized {
                    let identity = ThumbnailIdentity::from(&worker_key);
                    #[cfg(not(target_arch = "wasm32"))]
                    let hit = if let Some(store) = cache_store.as_ref() {
                        thumbnail_cache::load(store.as_ref(), identity, &catalog, &context)
                            .await
                            .ok()
                            .flatten()
                    } else {
                        None
                    };
                    #[cfg(target_arch = "wasm32")]
                    let hit = if let Ok(store) =
                        cell_storage::WebStorage::open("cell-editor-derived-thumbnails-v1").await
                    {
                        thumbnail_cache::load(&store, identity, &catalog, &context)
                            .await
                            .ok()
                            .flatten()
                    } else {
                        None
                    };
                    if let Some(hit) = hit {
                        return ThumbnailReadEvent {
                            key: worker_key,
                            result: Ok(ThumbnailReadResult::Disk(hit)),
                        };
                    }
                }
            }
            let result = AssetResourceSnapshot::load_with_cache(
                session.as_ref(),
                worker_key.project,
                ResourceVersion {
                    asset: worker_key.asset,
                    revision: worker_key.revision,
                },
                kind,
                worker_key.project_revision,
                thumbnail_limits(),
                context.with_budget(DESCRIPTOR_BYTES + SOURCE_BYTES),
                None,
                cell_3d::display::ResourceDemand::FULL,
                Some(cache),
            )
            .await
            .map(Arc::new)
            .map(ThumbnailReadResult::Snapshot);
            ThumbnailReadEvent {
                key: worker_key,
                result,
            }
        });
        match dispatch {
            Ok(ProjectTaskDispatch::Pending) => true,
            Ok(ProjectTaskDispatch::Busy) => {
                self.asset_thumbnails.pending = None;
                self.asset_thumbnails.read.finish();
                self.asset_thumbnails.read_failed(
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
                self.asset_thumbnails.pending = None;
                self.asset_thumbnails.read.finish();
                self.asset_thumbnails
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
            || self.asset_thumbnails.gpu_pending.is_some()
            || self.asset_thumbnails.ready.is_none()
        {
            return None;
        }
        if !self.refresh_asset_thumbnail_read_context() {
            return None;
        }
        let (key, snapshot) = self.asset_thumbnails.ready.take()?;
        if !self.asset_thumbnails.key_is_current(&key)
            || self.document_revision != Some(key.project_revision)
        {
            return None;
        }
        self.asset_thumbnails.gpu_pending = Some(key.clone());
        self.asset_thumbnails.gpu_dependencies = Some(snapshot.current_versions.clone());
        Some((key, snapshot))
    }

    pub fn accept_asset_thumbnail_result(&mut self, result: ThumbnailResult) -> bool {
        if !self.refresh_asset_thumbnail_read_context() {
            // Consume the GPU receipt without querying the session or accepting an
            // un-revalidated result. Its candidate remains available after the model read.
            if self.asset_thumbnails.gpu_pending.as_ref() == Some(&result.key) {
                self.asset_thumbnails.gpu_pending = None;
                self.asset_thumbnails.gpu_dependencies = None;
            }
            return false;
        }
        if self.document_revision != Some(result.key.project_revision) {
            if self.asset_thumbnails.gpu_pending.as_ref() == Some(&result.key) {
                self.asset_thumbnails.gpu_pending = None;
                self.asset_thumbnails.gpu_dependencies = None;
            }
            return false;
        }
        let key = result.key.clone();
        let accepted = self.asset_thumbnails.complete_gpu(result);
        if accepted && !self.asset_thumbnails.cache_writes.is_pending() {
            let cached = self
                .asset_thumbnails
                .cache
                .get(&key.asset)
                .filter(|entry| entry.key == key);
            if let Some(cached) = cached {
                let identity = ThumbnailIdentity::from(&key);
                let raster = cached.raster.clone();
                let dependencies = cached.dependencies.clone();
                let context = OperationContext {
                    priority: cell_storage::OperationPriority::Low,
                    ..Default::default()
                };
                #[cfg(not(target_arch = "wasm32"))]
                let store = self.asset_thumbnails.cache_store.clone();
                let _ = self
                    .asset_thumbnails
                    .cache_writes
                    .dispatch(move || async move {
                        #[cfg(not(target_arch = "wasm32"))]
                        if let Some(store) = store {
                            let _ = thumbnail_cache::save(
                                store.as_ref(),
                                identity,
                                &dependencies,
                                &raster,
                                &context,
                                CacheLimits::NATIVE,
                            )
                            .await;
                        }
                        #[cfg(target_arch = "wasm32")]
                        if let Ok(store) =
                            cell_storage::WebStorage::open("cell-editor-derived-thumbnails-v1")
                                .await
                        {
                            let _ = thumbnail_cache::save(
                                &store,
                                identity,
                                &dependencies,
                                &raster,
                                &context,
                                CacheLimits::WEB,
                            )
                            .await;
                        }
                    });
            }
        }
        accepted
    }

    pub fn asset_thumbnail_previews(&self) -> Vec<(AssetId, ImageRaster)> {
        self.asset_thumbnails
            .visible
            .iter()
            .filter_map(|asset| {
                let cached = self.asset_thumbnails.cache.get(asset)?;
                (self.asset_thumbnails.key_is_current(&cached.key)
                    && self.document_revision == Some(cached.key.project_revision))
                .then(|| (*asset, cached.raster.clone()))
            })
            .collect()
    }

    pub(super) fn poll_asset_thumbnails(&mut self) -> Option<ProjectControllerOutcome> {
        let _ = self.asset_thumbnails.cache_writes.poll();
        let event = self.asset_thumbnails.tasks.poll()?;
        let pending = self.asset_thumbnails.pending.take();
        if self.asset_thumbnails.read.finish() {
            return Some(outcome("已丢弃取消的缩略图读取回执"));
        }
        if !self.refresh_asset_thumbnail_read_context() {
            return Some(outcome("缩略图读取回执等待重新授权，稍后重试"));
        }
        match event {
            Ok(event)
                if pending.as_ref() == Some(&event.key)
                    && self.asset_thumbnails.key_is_current(&event.key)
                    && self.document_revision == Some(event.key.project_revision) =>
            {
                match event.result {
                    Ok(ThumbnailReadResult::Disk(hit)) => {
                        self.asset_thumbnails.complete_disk(event.key, hit);
                    }
                    Ok(ThumbnailReadResult::Snapshot(snapshot)) => {
                        if snapshot.project == event.key.project
                            && snapshot.project_revision == event.key.project_revision
                            && snapshot.root.asset == event.key.asset
                            && snapshot.root.revision == event.key.revision
                            && self
                                .asset_thumbnails
                                .resources
                                .get(&event.key.asset)
                                .is_some_and(|resource| resource.kind == snapshot.kind)
                        {
                            self.asset_thumbnails.retries.remove(&event.key.asset);
                            self.asset_thumbnails.ready = Some((event.key, snapshot));
                        } else {
                            self.asset_thumbnails
                                .fail(&event.key, "缩略图资源快照身份不匹配");
                        }
                    }
                    Err(error) => self.asset_thumbnails.read_failed(&event.key, &error),
                }
            }
            Ok(_) => {} // An old project, revision or now-hidden item never reaches the GPU.
            Err(error) => {
                if let Some(key) = pending.filter(|key| self.asset_thumbnails.key_is_current(key)) {
                    self.asset_thumbnails
                        .fail(&key, format!("缩略图读取任务失败：{error}"));
                }
            }
        }
        Some(outcome("资源缩略图状态已更新"))
    }

    fn refresh_asset_thumbnail_read_context(&mut self) -> bool {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Thumbnail) {
            return false;
        }
        let changed = self.session.as_ref().is_some_and(|session| {
            session.current_explorer_snapshot().is_ok_and(|snapshot| {
                self.document_revision != Some(ProjectRevision::new(snapshot.generation))
                    || self.asset_thumbnails.scope.is_some_and(|scope| {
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
            && self.asset_thumbnails.scope.is_some()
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

fn visible_interest(assets: &[AssetId], catalog: Option<&db::ResourceCatalog>) -> Vec<AssetId> {
    let mut seen = BTreeSet::new();
    assets
        .iter()
        .copied()
        .filter(|asset| {
            seen.insert(*asset)
                && catalog.is_none_or(|catalog| {
                    catalog.assets.get(asset).is_some_and(|record| {
                        record.id == *asset
                            && matches!(record.kind, AssetKind::Model | AssetKind::Material)
                    })
                })
        })
        .take(VISIBLE_LIMIT)
        .collect()
}

fn validate_raster(raster: ImageRaster) -> Result<ImageRaster, String> {
    if raster.width != THUMBNAIL_EDGE
        || raster.height != THUMBNAIL_EDGE
        || raster.pixels.len() != (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize
    {
        return Err("缩略图尺寸或像素长度不符合预览配置".into());
    }
    Ok(raster)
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
    use super::*;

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
            state.generation = first.generation;
            state.scope = Some(ThumbnailScope {
                project: first.project,
                revision: first.project_revision,
                generation: first.generation,
            });
        }
        for key in keys {
            state.visible.push(key.asset);
            state.resources.insert(
                key.asset,
                ThumbnailResource {
                    revision: key.revision,
                    kind: AssetKind::Model,
                },
            );
        }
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
        current.cache.insert(
            root.asset,
            CachedThumbnail {
                key: root.clone(),
                raster: raster(),
                dependencies: BTreeMap::from([(
                    dependent,
                    ResourceVersion {
                        asset: dependent,
                        revision: pinned,
                    },
                )]),
                touched: 1,
            },
        );
        current.rebase_same_project();
        let scope = ThumbnailScope {
            project: root.project,
            revision: ProjectRevision::new(root.project_revision.value() + 1),
            generation: root.generation,
        };
        current.scope = Some(scope);
        current.resources.insert(
            root.asset,
            ThumbnailResource {
                revision: root.revision,
                kind: AssetKind::Model,
            },
        );
        current.reauthorize_cache(scope, |id| (id == dependent).then_some(pinned));
        assert!(current.next_candidate().is_none());
        assert_eq!(
            current.cache[&root.asset].key.project_revision,
            scope.revision
        );

        let newer = AssetRevisionId::from_bytes(200_u128.to_be_bytes()).unwrap();
        current.reauthorize_cache(scope, |id| (id == dependent).then_some(newer));
        assert!(current.cache.is_empty());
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
        current.gpu_pending = Some(first.clone());
        assert!(current.is_pending(), "the one-task gate must remain held");
        assert!(current.next_candidate().is_some());
        assert!(
            !current.needs_background_poll(),
            "queued candidates cannot bypass the active GPU gate"
        );
        current.pending = Some(second.clone());
        assert!(
            current.needs_background_poll(),
            "CPU read receipts must still be drained"
        );
        current.pending = None;
        assert!(current.complete_gpu(ThumbnailResult {
            key: first,
            result: Ok(raster())
        }));
        assert!(
            current.needs_background_poll(),
            "GPU completion must allow the next idle candidate"
        );
        current.gpu_pending = Some(second.clone());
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
            current.gpu_pending = Some(stale.clone());
            assert!(!current.complete_gpu(ThumbnailResult {
                key: stale,
                result: Ok(raster())
            }));
            assert!(current.cache.is_empty());
            assert!(current.gpu_pending.is_none());
        }
        let mut hidden = state(std::slice::from_ref(&original));
        hidden.gpu_pending = Some(original.clone());
        hidden.visible.clear();
        assert!(!hidden.complete_gpu(ThumbnailResult {
            key: original,
            result: Ok(raster())
        }));
        assert!(hidden.cache.is_empty());
        assert!(hidden.gpu_pending.is_none());
    }

    #[test]
    fn unrelated_gpu_receipt_cannot_release_current_job() {
        let current_key = key(10);
        let mut current = state(std::slice::from_ref(&current_key));
        current.gpu_pending = Some(current_key.clone());
        assert!(!current.complete_gpu(ThumbnailResult {
            key: key(11),
            result: Ok(raster())
        }));
        assert_eq!(current.gpu_pending, Some(current_key.clone()));
        assert!(current.complete_gpu(ThumbnailResult {
            key: current_key.clone(),
            result: Ok(raster())
        }));
        assert!(current.gpu_pending.is_none());
        assert!(current.cache.contains_key(&current_key.asset));
        assert!(!current.is_pending());
    }

    #[test]
    fn project_reset_retains_inflight_receipts_but_drops_authorized_pixels() {
        let old = key(10);
        let mut current = state(std::slice::from_ref(&old));
        current.pending = Some(old.clone());
        current.gpu_pending = Some(old.clone());
        current.cache.insert(
            old.asset,
            CachedThumbnail {
                key: old.clone(),
                raster: raster(),
                dependencies: Default::default(),
                touched: 1,
            },
        );
        let context = current.read.begin(cell_storage::OperationPriority::Low);
        current.reset();
        assert!(context.cancellation.is_cancelled());
        assert_eq!(current.generation, old.generation + 1);
        assert_eq!(current.pending, Some(old.clone()));
        assert_eq!(current.gpu_pending, Some(old.clone()));
        assert!(current.scope.is_none());
        assert!(current.cache.is_empty());
        assert!(current.visible.is_empty());
        assert!(current.is_pending());
        assert!(!current.complete_gpu(ThumbnailResult {
            key: old,
            result: Ok(raster())
        }));
        assert!(current.gpu_pending.is_none());
        assert!(current.cache.is_empty());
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
        current.gpu_pending = Some(id.clone());
        let mut invalid = raster();
        invalid.width += 1;
        assert!(current.complete_gpu(ThumbnailResult {
            key: id.clone(),
            result: Ok(invalid)
        }));
        assert!(current.cache.is_empty());
        assert!(current.failures.contains_key(&id.asset));
        assert!(!current.is_pending());
        current.clear_failures();
        current.gpu_pending = Some(id.clone());
        assert!(current.complete_gpu(ThumbnailResult {
            key: id.clone(),
            result: Err("no GPU".into())
        }));
        assert!(current.cache.is_empty());
        assert!(current.failures.contains_key(&id.asset));
    }

    #[test]
    fn cpu_cache_is_bounded_and_keeps_visible_pixels_ahead_of_hidden_lru() {
        let visible = key(10);
        let mut current = state(std::slice::from_ref(&visible));
        let pixels = raster();
        for value in 10..150 {
            let key = key(value);
            current.cache.insert(
                key.asset,
                CachedThumbnail {
                    key,
                    raster: pixels.clone(),
                    dependencies: Default::default(),
                    touched: value as u64,
                },
            );
        }
        current.trim();
        assert!(current.cache_bytes() <= CACHE_BYTES);
        assert!(current.cache.len() <= CACHE_ENTRIES);
        assert!(current.cache.contains_key(&visible.asset));
        assert!(!current.cache.contains_key(&asset(11)));
        assert!(current.cache.contains_key(&asset(149)));
    }

    #[test]
    fn visible_interest_is_deduplicated_and_bounded_without_background_catalog_scan() {
        let ids: Vec<_> = (1..=80)
            .flat_map(|value| [asset(value), asset(value)])
            .collect();
        let interest = visible_interest(&ids, None);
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
        assert_eq!(current.raw_interest.len(), RAW_INTEREST_LIMIT);
        assert!(!current.update_interest(&ids, context));
        let revision_changed = InterestContext {
            revision: Some(ProjectRevision::new(8)),
            ..context
        };
        assert!(current.update_interest(&ids, revision_changed));
        assert!(!current.update_interest(&ids, revision_changed));
        current.reset();
        assert!(current.raw_interest.is_empty());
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
        assert!(current.failures.is_empty());
        assert!(current.retries.is_empty());
        assert_eq!(current.next_candidate().unwrap().0, key);
    }
}
