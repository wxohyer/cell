//! One disposable thumbnail presentation state: interest, memory policy and
//! read/GPU identities. The Host alone authorizes and performs actual I/O.
use std::collections::BTreeMap;

use cell_project::ProjectSessionPortError;
use db::{AssetId, AssetKind, AssetRevisionId};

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
pub struct ThumbnailCoordinator {
    scope: Option<ThumbnailScope>,
    interest: ThumbnailInterest,
    memory: ThumbnailMemoryPolicy,
    jobs: ThumbnailJobs,
}

impl ThumbnailCoordinator {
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
    }

    pub fn rebase_same_project(&mut self) {
        self.scope = None;
        self.interest.clear_resources();
        self.jobs.reset_view();
        self.memory.clear_failures();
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

    pub fn refilter_visible(&mut self, catalog: Option<&db::ResourceCatalog>) {
        self.interest
            .set_visible(visible_interest(self.interest.raw(), catalog));
    }

    pub fn set_projected_resources(&mut self, resources: BTreeMap<AssetId, ThumbnailResource>) {
        self.interest.set_projected_resources(resources);
    }

    pub fn reauthorize_cache(
        &mut self,
        scope: ThumbnailScope,
        current_revision: impl Fn(AssetId) -> Option<AssetRevisionId>,
    ) {
        self.memory
            .retain_authorized(scope, self.interest.resources(), current_revision);
    }

    pub fn key_is_current(&self, key: &ThumbnailRequestKey) -> bool {
        self.interest.key_is_current(self.scope, key)
    }

    pub fn next_candidate(&self) -> Option<(ThumbnailRequestKey, AssetKind)> {
        self.next_candidate_where(|_| true)
    }

    /// Cache probes can skip a cold visible item and still find a later warm
    /// item. Generation keeps the ordinary visible ordering.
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
            // Corrupt derived bytes are a miss, not a permanent resource failure.
            let _ = self
                .memory
                .install(key, hit.raster, hit.dependencies, self.interest.visible());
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
            .begin_gpu(key.clone(), BTreeMap::new());
        assert!(coordinator.complete_gpu(ThumbnailResult {
            key: key.clone(),
            result: Ok(raster.clone()),
        }));
        assert!(coordinator.cache_contains(target));

        coordinator
            .jobs_mut()
            .begin_gpu(key.clone(), BTreeMap::new());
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
}
