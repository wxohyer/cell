//! 可丢弃缩略图像素、失败/重试策略及优先淘汰隐藏项的有界 LRU。
//! 安装前，调用方须按 ProjectSession 校验精确键。
use std::collections::BTreeMap;

use crate::thumbnail_cache::ThumbnailDependencies;
use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};
use db::{AssetId, AssetRevisionId};

use crate::{
    asset_thumbnail::{THUMBNAIL_EDGE, ThumbnailRequestKey},
    image_decode::ImageRaster,
    thumbnail_interest::{ThumbnailResource, ThumbnailScope},
};

pub const CACHE_BYTES: usize = 16 * 1024 * 1024;
pub const CACHE_ENTRIES: usize = 128;
pub const TRANSIENT_RETRIES: u8 = 3;

/// 内存缩略图像素、原请求键、依赖及最近访问序号。
pub struct CachedThumbnail {
    pub key: ThumbnailRequestKey,
    pub raster: ImageRaster,
    pub dependencies: ThumbnailDependencies,
    touched: u64,
}

#[derive(Default)]
/// 有界缩略图 LRU、失败和重试策略，优先淘汰隐藏资源。
pub struct ThumbnailMemoryPolicy {
    cache: BTreeMap<AssetId, CachedThumbnail>,
    failures: BTreeMap<AssetId, (AssetRevisionId, String)>,
    retries: BTreeMap<AssetId, u8>,
    tick: u64,
}

impl ThumbnailMemoryPolicy {
    pub fn clear(&mut self) {
        self.cache.clear();
        self.clear_failures();
    }

    pub fn clear_failures(&mut self) {
        self.failures.clear();
        self.retries.clear();
    }

    pub fn get(&self, asset: AssetId) -> Option<&CachedThumbnail> {
        self.cache.get(&asset)
    }

    pub fn assets(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.cache.values().flat_map(|cached| {
            std::iter::once(cached.key.asset).chain(cached.dependencies.iter().map(|dep| dep.asset))
        })
    }

    pub fn contains(&self, asset: AssetId) -> bool {
        self.cache.contains_key(&asset)
    }

    pub fn failed_at(&self, asset: AssetId, revision: AssetRevisionId) -> bool {
        self.failures
            .get(&asset)
            .is_some_and(|(failed, _)| *failed == revision)
    }

    pub fn failure(&self, asset: AssetId) -> Option<&str> {
        self.failures
            .get(&asset)
            .map(|(_, message)| message.as_str())
    }

    pub fn retry_count(&self, asset: AssetId) -> u8 {
        self.retries.get(&asset).copied().unwrap_or(0)
    }

    pub fn mark_read_succeeded(&mut self, asset: AssetId) {
        self.retries.remove(&asset);
    }

    pub fn retain_authorized(
        &mut self,
        scope: ThumbnailScope,
        resources: &BTreeMap<AssetId, ThumbnailResource>,
        authorized: impl Fn(&crate::thumbnail_cache::ThumbnailDependency) -> bool,
    ) {
        self.cache.retain(|asset, cached| {
            resources
                .get(asset)
                .is_some_and(|resource| resource.revision == cached.key.revision)
                && cached.dependencies.iter().all(&authorized)
        });
        for cached in self.cache.values_mut() {
            cached.key.project_revision = scope.revision;
            cached.key.generation = scope.generation;
        }
        self.retries
            .retain(|asset, _| resources.contains_key(asset));
    }

    pub fn touch_visible(&mut self, visible: &[AssetId]) {
        self.tick = self.tick.wrapping_add(1);
        for asset in visible {
            if let Some(cached) = self.cache.get_mut(asset) {
                cached.touched = self.tick;
            }
        }
    }

    pub fn install(
        &mut self,
        key: ThumbnailRequestKey,
        raster: ImageRaster,
        dependencies: ThumbnailDependencies,
        visible: &[AssetId],
    ) -> Result<(), String> {
        let raster = validate_raster(raster)?;
        self.tick = self.tick.wrapping_add(1);
        self.failures.remove(&key.asset);
        self.retries.remove(&key.asset);
        self.cache.insert(
            key.asset,
            CachedThumbnail {
                key,
                raster,
                dependencies,
                touched: self.tick,
            },
        );
        self.trim(visible);
        Ok(())
    }

    pub fn fail(
        &mut self,
        key: &ThumbnailRequestKey,
        message: impl AsRef<str>,
        visible: &[AssetId],
    ) {
        self.failures.insert(
            key.asset,
            (key.revision, message.as_ref().chars().take(512).collect()),
        );
        self.retries.remove(&key.asset);
        self.trim(visible);
    }

    pub fn read_failed(
        &mut self,
        key: &ThumbnailRequestKey,
        error: &ProjectSessionPortError,
        visible: &[AssetId],
    ) {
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
                self.fail(key, "缩略图读取暂时不可用，请刷新项目后重试", visible);
            }
        } else {
            self.fail(key, error.provider_message(), visible);
        }
    }

    pub fn trim(&mut self, visible: &[AssetId]) {
        while self.cache.len() > CACHE_ENTRIES || self.bytes() > CACHE_BYTES {
            let victim = self
                .cache
                .iter()
                .min_by_key(|(asset, entry)| (visible.contains(asset), entry.touched))
                .map(|(asset, _)| *asset);
            let Some(victim) = victim else { break };
            self.cache.remove(&victim);
        }
        while self.failures.len() > CACHE_ENTRIES {
            let victim = self
                .failures
                .keys()
                .find(|asset| !visible.contains(asset))
                .copied();
            let Some(victim) = victim else { break };
            self.failures.remove(&victim);
        }
    }

    pub fn bytes(&self) -> usize {
        self.cache
            .values()
            .map(|entry| entry.raster.pixels.len())
            .sum()
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }
}

pub fn validate_raster(raster: ImageRaster) -> Result<ImageRaster, String> {
    if raster.width != THUMBNAIL_EDGE
        || raster.height != THUMBNAIL_EDGE
        || raster.pixels.len() != (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize
    {
        return Err("缩略图尺寸或像素长度不符合预览配置".into());
    }
    Ok(raster)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_thumbnail::THUMBNAIL_PROFILE;
    use db::{AssetKind, ProjectId};

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }

    fn key(value: u128) -> ThumbnailRequestKey {
        ThumbnailRequestKey {
            project: ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap(),
            asset: asset(value),
            revision: AssetRevisionId::from_bytes((value + 1000).to_be_bytes()).unwrap(),
            project_revision: cell_project::ProjectRevision::new(7),
            generation: 3,
            profile: THUMBNAIL_PROFILE,
        }
    }

    fn raster() -> ImageRaster {
        ImageRaster {
            pixels: vec![127; (THUMBNAIL_EDGE * THUMBNAIL_EDGE * 4) as usize].into(),
            width: THUMBNAIL_EDGE,
            height: THUMBNAIL_EDGE,
        }
    }

    #[test]
    fn dependency_head_controls_reauthorization_without_discarding_unrelated_pixels() {
        let root = key(10);
        let dependency = asset(99);
        let version = AssetRevisionId::from_bytes(200_u128.to_be_bytes()).unwrap();
        let scope = ThumbnailScope {
            project: root.project,
            revision: cell_project::ProjectRevision::new(8),
            generation: root.generation,
        };
        let resources = BTreeMap::from([(
            root.asset,
            ThumbnailResource {
                revision: root.revision,
                kind: AssetKind::Model,
            },
        )]);
        let mut policy = ThumbnailMemoryPolicy::default();
        policy
            .install(
                root.clone(),
                raster(),
                ThumbnailDependencies::from([crate::thumbnail_cache::ThumbnailDependency {
                    asset: dependency,
                    revision: version,
                    follows_head: true,
                }]),
                &[root.asset],
            )
            .unwrap();
        policy.retain_authorized(scope, &resources, |dep| {
            dep.asset == dependency && dep.revision == version
        });
        assert_eq!(
            policy.get(root.asset).unwrap().key.project_revision,
            scope.revision
        );
        policy.retain_authorized(scope, &resources, |_| false);
        assert!(!policy.contains(root.asset));
    }

    #[test]
    fn cancelled_read_is_retryable_and_transient_failures_cannot_starve_next_resource() {
        let first = key(10);
        let second = key(11);
        let mut policy = ThumbnailMemoryPolicy::default();
        let cancelled = ProjectSessionPortError::new(
            ProjectSessionErrorCode::Cancelled,
            "thumbnail",
            "cancelled",
        );
        policy.read_failed(&first, &cancelled, &[first.asset, second.asset]);
        assert_eq!(policy.retry_count(first.asset), 0);
        assert!(!policy.failed_at(first.asset, first.revision));
        let busy = ProjectSessionPortError::new(ProjectSessionErrorCode::Busy, "thumbnail", "busy");
        for _ in 0..TRANSIENT_RETRIES {
            policy.read_failed(&first, &busy, &[first.asset, second.asset]);
        }
        assert!(policy.failed_at(first.asset, first.revision));
        assert!(!policy.failed_at(second.asset, second.revision));
    }

    #[test]
    fn hidden_lru_evicts_before_visible_and_rejects_bad_raster() {
        let visible = key(10);
        let mut policy = ThumbnailMemoryPolicy::default();
        let pixels = raster();
        for value in 10..150 {
            policy
                .install(
                    key(value),
                    pixels.clone(),
                    ThumbnailDependencies::new(),
                    &[visible.asset],
                )
                .unwrap();
        }
        assert!(policy.bytes() <= CACHE_BYTES);
        assert!(policy.len() <= CACHE_ENTRIES);
        assert!(policy.contains(visible.asset));
        assert!(!policy.contains(asset(11)));
        let mut invalid = raster();
        invalid.width += 1;
        assert!(
            policy
                .install(
                    key(200),
                    invalid,
                    ThumbnailDependencies::new(),
                    &[visible.asset]
                )
                .is_err()
        );
        assert!(!policy.contains(asset(200)));
    }
}
