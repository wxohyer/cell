//! 统一的可丢弃缩略图展示状态：兴趣、内存策略及读取/GPU 身份。
//! 实际 I/O 的授权和执行仅由 Host 负责。
use std::collections::BTreeMap;

use cell_project::ProjectSessionPortError;
#[cfg(test)]
use db::AssetRevisionId;
use db::{AssetId, AssetKind};

use crate::{
    asset_thumbnail::{THUMBNAIL_PROFILE, ThumbnailRequestKey, ThumbnailResult},
    image_decode::ImageRaster,
    thumbnail_cache::ThumbnailCacheHit,
    thumbnail_interest::{
        InterestContext, ThumbnailInterest, ThumbnailResource, ThumbnailScope, visible_interest,
    },
    thumbnail_jobs::ThumbnailJobs,
    thumbnail_policy::{CachedThumbnail, ThumbnailMemoryPolicy},
};

#[derive(Default)]
/// 统一协调缩略图兴趣、内存策略、任务身份与缓存诊断，不执行授权 I/O。
pub struct ThumbnailCoordinator {
    scope: Option<ThumbnailScope>,
    interest: ThumbnailInterest,
    memory: ThumbnailMemoryPolicy,
    jobs: ThumbnailJobs,
    /// 记录当前可见来源精确身份下的缓存未命中，
    /// 生成时无需再次读取同一个派生文件。
    disk_probed: Vec<ThumbnailRequestKey>,
    cache_health: ThumbnailCacheHealth,
}

/// 尽力提供派生缓存诊断，不决定作者状态，
/// 也不阻止缓存故障后重新生成已授权来源。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThumbnailCacheHealth {
    pub disk_hits: u64,
    pub disk_misses: u64,
    pub disk_read_errors: u64,
    pub disk_write_errors: u64,
    pub disk_writes: u64,
    pub last_error: Option<String>,
}

impl ThumbnailCoordinator {
    pub fn cache_health(&self) -> &ThumbnailCacheHealth {
        &self.cache_health
    }

    pub fn record_cache_miss(&mut self, key: ThumbnailRequestKey, fault: Option<String>) -> bool {
        if !self.mark_disk_miss(key) {
            return false;
        }
        if let Some(error) = fault {
            self.record_cache_read_error(&error);
        } else {
            self.cache_health.disk_misses = self.cache_health.disk_misses.saturating_add(1);
        }
        true
    }

    pub fn record_cache_read_error(&mut self, error: &str) {
        self.cache_health.disk_read_errors = self.cache_health.disk_read_errors.saturating_add(1);
        self.cache_health.last_error = Some(error.chars().take(512).collect());
    }

    pub fn record_cache_write(&mut self, error: Option<&str>) {
        if let Some(error) = error {
            self.cache_health.disk_write_errors =
                self.cache_health.disk_write_errors.saturating_add(1);
            self.cache_health.last_error = Some(error.chars().take(512).collect());
        } else {
            self.cache_health.disk_writes = self.cache_health.disk_writes.saturating_add(1);
        }
    }
    pub fn scope(&self) -> Option<ThumbnailScope> {
        self.scope
    }

    pub fn set_scope(&mut self, scope: ThumbnailScope) {
        self.scope = Some(scope);
    }

    pub fn generation(&self) -> u64 {
        self.interest.generation()
    }

    pub fn interest_context(&self) -> Option<InterestContext> {
        self.interest.context()
    }

    pub fn raw_interest(&self) -> &[AssetId] {
        self.interest.raw()
    }

    pub fn visible(&self) -> &[AssetId] {
        self.interest.visible()
    }

    pub fn resource(&self, asset: AssetId) -> Option<&ThumbnailResource> {
        self.interest.resource(asset)
    }

    pub fn resources(&self) -> &BTreeMap<AssetId, ThumbnailResource> {
        self.interest.resources()
    }

    pub fn jobs(&self) -> &ThumbnailJobs {
        &self.jobs
    }

    pub fn jobs_mut(&mut self) -> &mut ThumbnailJobs {
        &mut self.jobs
    }

    pub fn cached(&self, asset: AssetId) -> Option<&CachedThumbnail> {
        self.memory.get(asset)
    }

    pub fn cache_contains(&self, asset: AssetId) -> bool {
        self.memory.contains(asset)
    }

    pub fn cache_len(&self) -> usize {
        self.memory.len()
    }

    /// 有界保留的像素即使暂时隐藏也须重新授权；
    /// 它们不产生生成兴趣，也不请求新的源载荷。
    pub fn cached_assets(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.memory.assets()
    }

    pub fn cache_bytes(&self) -> usize {
        self.memory.bytes()
    }

    pub fn failure(&self, asset: AssetId) -> Option<&str> {
        self.memory.failure(asset)
    }

    pub fn retry_count(&self, asset: AssetId) -> u8 {
        self.memory.retry_count(asset)
    }

    pub fn reset(&mut self) {
        self.interest.reset();
        self.invalidate_scope();
    }

    pub fn invalidate_scope(&mut self) {
        self.scope = None;
        self.interest.clear_resources();
        self.jobs.reset_view();
        self.memory.clear();
        self.disk_probed.clear();
    }

    pub fn rebase_same_project(&mut self) {
        self.scope = None;
        self.interest.clear_resources();
        self.jobs.reset_view();
        self.memory.clear_failures();
        self.disk_probed.clear();
    }

    pub fn clear_failures(&mut self) {
        self.memory.clear_failures();
    }

    pub fn update_interest(&mut self, assets: &[AssetId], context: InterestContext) -> bool {
        self.interest.update(assets, context)
    }

    pub fn clear_visible(&mut self) {
        self.interest.clear_visible();
        self.jobs.clear_ready();
    }

    pub fn set_visible(&mut self, visible: Vec<AssetId>) -> bool {
        self.interest.set_visible(visible)
    }

    pub fn touch_visible(&mut self) {
        self.memory.touch_visible(self.interest.visible());
    }

    pub fn projected_visible(&self) -> Vec<AssetId> {
        visible_interest(self.interest.raw(), |asset| {
            self.interest.resource(asset).is_some()
        })
    }

    pub fn set_projected_resources(&mut self, resources: BTreeMap<AssetId, ThumbnailResource>) {
        self.interest.set_projected_resources(resources);
    }

    pub fn reauthorize_cache(
        &mut self,
        scope: ThumbnailScope,
        authorized: impl Fn(&crate::thumbnail_cache::ThumbnailDependency) -> bool,
    ) {
        self.memory
            .retain_authorized(scope, self.interest.resources(), authorized);
        self.disk_probed
            .retain(|key| self.interest.key_is_current(self.scope, key));
    }

    pub fn key_is_current(&self, key: &ThumbnailRequestKey) -> bool {
        self.interest.key_is_current(self.scope, key)
    }

    pub fn next_candidate(&self) -> Option<(ThumbnailRequestKey, AssetKind)> {
        self.next_candidate_where(|_| true)
    }

    pub fn next_cache_probe_candidate(&self) -> Option<(ThumbnailRequestKey, AssetKind)> {
        self.next_candidate_where(|key| !self.disk_probed.contains(key))
    }

    pub fn disk_was_probed(&self, key: &ThumbnailRequestKey) -> bool {
        self.disk_probed.contains(key)
    }

    pub fn mark_disk_miss(&mut self, key: ThumbnailRequestKey) -> bool {
        if !self.key_is_current(&key) || self.disk_probed.contains(&key) {
            return false;
        }
        self.disk_probed.push(key);
        true
    }

    pub fn disk_probe_count(&self) -> usize {
        self.disk_probed.len()
    }

    pub fn first_disk_probe(&self) -> Option<&ThumbnailRequestKey> {
        self.disk_probed.first()
    }

    /// 缓存探测可以跳过未命中的可见项，继续寻找后续热缓存；
    /// 实际生成仍保持正常可见顺序。
    pub fn next_candidate_where(
        &self,
        mut eligible: impl FnMut(&ThumbnailRequestKey) -> bool,
    ) -> Option<(ThumbnailRequestKey, AssetKind)> {
        let scope = self.scope?;
        self.interest.visible().iter().find_map(|asset| {
            let resource = self.interest.resource(*asset)?;
            let key = ThumbnailRequestKey {
                project: scope.project,
                asset: *asset,
                revision: resource.revision,
                project_revision: scope.revision,
                generation: scope.generation,
                profile: THUMBNAIL_PROFILE,
            };
            if self
                .memory
                .get(*asset)
                .is_some_and(|cached| cached.key == key)
                || self.memory.failed_at(*asset, key.revision)
                || !eligible(&key)
            {
                return None;
            }
            Some((key, resource.kind.clone()))
        })
    }

    pub fn trim(&mut self) {
        self.memory.trim(self.interest.visible());
    }

    pub fn fail(&mut self, key: &ThumbnailRequestKey, message: impl AsRef<str>) {
        self.memory.fail(key, message, self.interest.visible());
    }

    pub fn read_failed(&mut self, key: &ThumbnailRequestKey, error: &ProjectSessionPortError) {
        self.memory.read_failed(key, error, self.interest.visible());
    }

    pub fn mark_read_succeeded(&mut self, asset: AssetId) {
        self.memory.mark_read_succeeded(asset);
    }

    pub fn complete_gpu(&mut self, result: ThumbnailResult) -> bool {
        let Some(dependencies) = self.jobs.finish_gpu(&result.key) else {
            return false;
        };
        if !self.key_is_current(&result.key) {
            return false;
        }
        match result.result {
            Ok(raster) => {
                if let Err(error) = self.memory.install(
                    result.key.clone(),
                    raster,
                    dependencies,
                    self.interest.visible(),
                ) {
                    self.fail(&result.key, error);
                }
            }
            Err(error) => self.fail(&result.key, error),
        }
        true
    }

    pub fn complete_disk(&mut self, key: ThumbnailRequestKey, hit: ThumbnailCacheHit) {
        if self.key_is_current(&key) {
            // 派生字节损坏只算缓存未命中，不是资源永久失败。
            if self
                .memory
                .install(key, hit.raster, hit.dependencies, self.interest.visible())
                .is_ok()
            {
                self.cache_health.disk_hits = self.cache_health.disk_hits.saturating_add(1);
            }
        }
    }

    pub fn previews(
        &self,
        revision: Option<cell_project::ProjectRevision>,
    ) -> Vec<(AssetId, ImageRaster)> {
        self.interest
            .visible()
            .iter()
            .filter_map(|asset| {
                let cached = self.memory.get(*asset)?;
                (self.key_is_current(&cached.key) && revision == Some(cached.key.project_revision))
                    .then(|| (*asset, cached.raster.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_thumbnail::THUMBNAIL_EDGE;
    use db::ProjectId;

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }

    #[test]
    fn reset_revokes_pixels_but_retains_old_gpu_receipt_until_consumed() {
        let project = ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let target = asset(10);
        let revision = AssetRevisionId::from_bytes(11_u128.to_be_bytes()).unwrap();
        let mut coordinator = ThumbnailCoordinator::default();
        coordinator.set_scope(ThumbnailScope {
            project,
            revision: cell_project::ProjectRevision::new(7),
            generation: 0,
        });
        coordinator.set_visible(vec![target]);
        coordinator.set_projected_resources(BTreeMap::from([(
            target,
            ThumbnailResource {
                revision,
                kind: AssetKind::Model,
            },
        )]));
        let key = coordinator.next_candidate().unwrap().0;
        let raster = ImageRaster {
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
            pixels: vec![127; (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize].into(),
        };
        coordinator
            .jobs_mut()
            .begin_gpu(key.clone(), Default::default());
        assert!(coordinator.complete_gpu(ThumbnailResult {
            key: key.clone(),
            result: Ok(raster.clone()),
        }));
        assert!(coordinator.cache_contains(target));

        coordinator
            .jobs_mut()
            .begin_gpu(key.clone(), Default::default());
        coordinator.reset();
        assert!(!coordinator.cache_contains(target));
        assert!(coordinator.visible().is_empty());
        assert_eq!(coordinator.jobs().gpu_pending(), Some(&key));
        assert!(!coordinator.complete_gpu(ThumbnailResult {
            key: key.clone(),
            result: Ok(raster),
        }));
        assert!(coordinator.jobs().gpu_pending().is_none());
    }

    #[test]
    fn cache_miss_is_probed_once_per_exact_visible_revision() {
        let project = ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let target = asset(10);
        let revision = AssetRevisionId::from_bytes(11_u128.to_be_bytes()).unwrap();
        let mut coordinator = ThumbnailCoordinator::default();
        coordinator.set_scope(ThumbnailScope {
            project,
            revision: cell_project::ProjectRevision::new(7),
            generation: 0,
        });
        coordinator.set_visible(vec![target]);
        coordinator.set_projected_resources(BTreeMap::from([(
            target,
            ThumbnailResource {
                revision,
                kind: AssetKind::Model,
            },
        )]));
        let first = coordinator.next_cache_probe_candidate().unwrap().0;
        assert!(coordinator.mark_disk_miss(first.clone()));
        assert!(!coordinator.mark_disk_miss(first.clone()));
        assert!(coordinator.next_cache_probe_candidate().is_none());
        assert_eq!(coordinator.next_candidate().unwrap().0, first);

        coordinator.set_scope(ThumbnailScope {
            project,
            revision: cell_project::ProjectRevision::new(8),
            generation: 0,
        });
        coordinator.reauthorize_cache(coordinator.scope().unwrap(), |_| true);
        let second = coordinator.next_cache_probe_candidate().unwrap().0;
        assert_ne!(second.project_revision, first.project_revision);
        assert_eq!(coordinator.disk_probe_count(), 0);
        assert!(!coordinator.mark_disk_miss(first));
        assert!(coordinator.mark_disk_miss(second));
        coordinator.reset();
        assert_eq!(coordinator.disk_probe_count(), 0);
    }

    #[test]
    fn derived_cache_faults_are_observable_without_poisoning_source_generation() {
        let project = ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let target = asset(10);
        let revision = AssetRevisionId::from_bytes(11_u128.to_be_bytes()).unwrap();
        let mut coordinator = ThumbnailCoordinator::default();
        coordinator.set_scope(ThumbnailScope {
            project,
            revision: cell_project::ProjectRevision::new(7),
            generation: 0,
        });
        coordinator.set_visible(vec![target]);
        coordinator.set_projected_resources(BTreeMap::from([(
            target,
            ThumbnailResource {
                revision,
                kind: AssetKind::Model,
            },
        )]));
        let key = coordinator.next_cache_probe_candidate().unwrap().0;
        assert!(coordinator.record_cache_miss(key.clone(), Some("cache I/O denied".into())));
        assert_eq!(coordinator.cache_health().disk_read_errors, 1);
        assert_eq!(coordinator.cache_health().disk_misses, 0);
        assert_eq!(
            coordinator.cache_health().last_error.as_deref(),
            Some("cache I/O denied")
        );
        assert_eq!(
            coordinator.next_candidate().unwrap().0,
            key,
            "derived-cache failure must still allow source generation"
        );
        assert!(!coordinator.record_cache_miss(key, None));
        assert_eq!(coordinator.cache_health().disk_read_errors, 1);
        coordinator.record_cache_write(Some("quota"));
        coordinator.record_cache_write(None);
        assert_eq!(coordinator.cache_health().disk_write_errors, 1);
        assert_eq!(coordinator.cache_health().disk_writes, 1);
    }
}
