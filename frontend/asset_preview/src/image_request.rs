//! 可丢弃图像兴趣、有界 CPU 像素及重试策略；
//! Catalog/blob 读取授权和任务取消仅由 Host 负责。
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use cell_project::ProjectRevision;
use db::{AssetId, AssetRevisionId, ProjectId};

use crate::image_decode::ImagePreview;

pub const CACHE_BYTES: usize = 128 * 1024 * 1024;
const CACHE_ENTRIES: usize = 256;
const VISIBLE_INTEREST_LIMIT: usize = 192;
const TRANSIENT_RETRIES: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 图像读取兴趣的项目、项目修订及代际作用域。
pub struct ImageScope {
    pub project: ProjectId,
    pub revision: ProjectRevision,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// 绑定图像作用域、资产精确修订和完整预览需求的请求键。
pub struct ImageRequestKey {
    pub scope: ImageScope,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub full: bool,
}

/// 保留原精确请求键、解码预览和最近访问序号的 CPU 缓存项。
struct CachedImage {
    key: ImageRequestKey,
    preview: ImagePreview,
    touched: u64,
}

#[derive(Default)]
/// 管理可见/固定图像兴趣、有界 CPU 像素缓存和瞬时重试，不执行授权读取。
pub struct ImagePreviewInterest {
    visible: Vec<AssetId>,
    pinned: BTreeSet<AssetId>,
    cache: BTreeMap<AssetId, CachedImage>,
    failures: BTreeMap<AssetId, (AssetRevisionId, String)>,
    retries: BTreeMap<AssetId, u8>,
    tick: u64,
}

impl ImagePreviewInterest {
    pub fn reset(&mut self) {
        self.visible.clear();
        self.pinned.clear();
        self.cache.clear();
        self.clear_failures();
    }

    pub fn clear_failures(&mut self) {
        self.failures.clear();
        self.retries.clear();
    }

    pub fn set_visible(&mut self, assets: &[AssetId]) -> bool {
        let mut seen = BTreeSet::new();
        let visible = assets
            .iter()
            .copied()
            .filter(|asset| seen.insert(*asset))
            .take(VISIBLE_INTEREST_LIMIT)
            .collect::<Vec<_>>();
        if self.visible == visible {
            return false;
        }
        self.visible = visible;
        self.tick = self.tick.wrapping_add(1);
        for asset in &self.visible {
            if let Some(cached) = self.cache.get_mut(asset) {
                cached.touched = self.tick;
            }
        }
        true
    }

    pub fn visible(&self) -> &[AssetId] {
        &self.visible
    }
    pub fn is_visible(&self, asset: AssetId) -> bool {
        self.visible.contains(&asset)
    }
    pub fn pin(&mut self, asset: AssetId) {
        self.pinned.insert(asset);
    }
    pub fn unpin(&mut self, asset: AssetId) {
        self.pinned.remove(&asset);
    }
    pub fn is_pinned(&self, asset: AssetId) -> bool {
        self.pinned.contains(&asset)
    }

    pub fn preview(
        &self,
        asset: AssetId,
        scope: Option<ImageScope>,
        revision: Option<ProjectRevision>,
    ) -> Option<&ImagePreview> {
        let cached = self.cache.get(&asset)?;
        (Some(cached.key.scope) == scope && Some(cached.key.scope.revision) == revision)
            .then_some(&cached.preview)
    }

    pub fn cached_assets(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.cache.keys().copied()
    }
    pub fn cached_key(&self, asset: AssetId) -> Option<&ImageRequestKey> {
        self.cache.get(&asset).map(|entry| &entry.key)
    }
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }
    pub fn failure(&self, asset: AssetId) -> Option<&str> {
        self.failures.get(&asset).map(|(_, text)| text.as_str())
    }
    pub fn has_failure(&self, asset: AssetId) -> bool {
        self.failures.contains_key(&asset)
    }
    pub fn failures_empty(&self) -> bool {
        self.failures.is_empty()
    }
    pub fn retries_empty(&self) -> bool {
        self.retries.is_empty()
    }

    pub fn retain_versions(&mut self, current: impl Fn(AssetId) -> Option<AssetRevisionId>) {
        self.cache
            .retain(|asset, cached| current(*asset) == Some(cached.key.revision));
        self.failures
            .retain(|asset, (revision, _)| current(*asset) == Some(*revision));
        self.retries.retain(|asset, _| current(*asset).is_some());
    }

    /// Host 已证明完整的无关作者修订桥并复核 Catalog。
    /// 只有先前已授权且未变化的像素可移到新作用域；本方法不授予新来源读取权。
    pub fn advance_verified_scope(
        &mut self,
        from: ImageScope,
        to: ImageScope,
        unchanged: impl Fn(AssetId) -> Option<AssetRevisionId>,
    ) {
        self.cache.retain(|asset, entry| {
            from.project == to.project
                && from.generation == to.generation
                && entry.key.scope == from
                && unchanged(*asset) == Some(entry.key.revision)
        });
        for cached in self.cache.values_mut() {
            cached.key.scope = to;
        }
    }

    pub fn needs_read(&self, asset: AssetId, full: bool) -> bool {
        !self
            .cache
            .get(&asset)
            .is_some_and(|entry| !full || entry.key.full)
            && !self.failures.contains_key(&asset)
    }

    pub fn install(&mut self, key: ImageRequestKey, mut preview: ImagePreview) {
        if !key.full {
            preview.preview = preview.thumbnail.clone();
            preview.vector = None;
        }
        self.tick = self.tick.wrapping_add(1);
        self.cache.insert(
            key.asset,
            CachedImage {
                key: key.clone(),
                preview,
                touched: self.tick,
            },
        );
        self.failures.remove(&key.asset);
        self.retries.remove(&key.asset);
    }

    pub fn fail(&mut self, asset: AssetId, revision: AssetRevisionId, message: String) {
        self.failures.insert(asset, (revision, message));
    }

    pub fn transient_failure(&mut self, key: &ImageRequestKey) {
        let attempts = self.retries.entry(key.asset).or_default();
        *attempts = attempts.saturating_add(1);
        if *attempts >= TRANSIENT_RETRIES {
            self.fail(
                key.asset,
                key.revision,
                "图片读取暂时不可用，请刷新项目后重试".into(),
            );
        }
    }

    pub fn cache_bytes(&self) -> usize {
        self.cache
            .values()
            .map(|entry| {
                entry.preview.thumbnail.pixels.len()
                    + entry
                        .preview
                        .vector
                        .as_ref()
                        .map_or(0, |source| source.0.cost())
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

    pub fn trim(&mut self, active: Option<AssetId>) {
        for (asset, cached) in &mut self.cache {
            if Some(*asset) != active && cached.key.full {
                cached.key.full = false;
                cached.preview.preview = cached.preview.thumbnail.clone();
                cached.preview.vector = None;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_decode::ImageRaster;

    fn id(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }

    fn key(asset: AssetId, revision: u128, full: bool) -> ImageRequestKey {
        ImageRequestKey {
            scope: ImageScope {
                project: ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap(),
                revision: ProjectRevision::new(7),
                generation: 0,
            },
            asset,
            revision: AssetRevisionId::from_bytes(revision.to_be_bytes()).unwrap(),
            full,
        }
    }

    fn preview() -> ImagePreview {
        let small = ImageRaster {
            pixels: vec![1; 4].into(),
            width: 1,
            height: 1,
        };
        let large = ImageRaster {
            pixels: vec![2; 16].into(),
            width: 2,
            height: 2,
        };
        ImagePreview {
            vector: None,
            thumbnail: small,
            preview: large,
            source_size: (2, 2),
            format: "RGBA".into(),
            color_info: "sRGB".into(),
            note: String::new(),
        }
    }

    #[test]
    fn interest_is_bounded_and_deduplicated() {
        let mut interest = ImagePreviewInterest::default();
        let assets = (1..=250).map(id).collect::<Vec<_>>();
        assert!(interest.set_visible(&[vec![id(1)], assets].concat()));
        assert_eq!(interest.visible().len(), VISIBLE_INTEREST_LIMIT);
        assert_eq!(interest.visible()[0], id(1));
        assert!(!interest.set_visible(interest.visible().to_vec().as_slice()));
        interest.pin(id(1));
        assert!(interest.is_pinned(id(1)));
        interest.reset();
        assert!(interest.visible().is_empty());
        assert!(!interest.is_pinned(id(1)));
    }

    #[test]
    fn inactive_full_raster_demotes_and_new_revision_retires_cache_and_failure() {
        let mut interest = ImagePreviewInterest::default();
        let image = id(1);
        let first = key(image, 10, true);
        interest.install(first.clone(), preview());
        assert_eq!(interest.cache_bytes(), 20);
        assert!(!interest.needs_read(image, true));
        interest.trim(None);
        assert_eq!(interest.cache_bytes(), 4);
        assert!(interest.needs_read(image, true));
        assert!(!interest.needs_read(image, false));

        interest.fail(image, first.revision, "old failure".into());
        interest.retain_versions(|_| Some(key(image, 11, true).revision));
        assert_eq!(interest.cache_len(), 0);
        assert!(interest.failure(image).is_none());
        assert!(interest.needs_read(image, true));
    }

    #[test]
    fn transient_read_failures_are_bounded_and_success_clears_them() {
        let mut interest = ImagePreviewInterest::default();
        let request = key(id(1), 10, false);
        for _ in 0..TRANSIENT_RETRIES - 1 {
            interest.transient_failure(&request);
            assert!(interest.failure(request.asset).is_none());
        }
        interest.transient_failure(&request);
        assert!(interest.has_failure(request.asset));
        interest.install(request.clone(), preview());
        assert!(interest.failure(request.asset).is_none());
        assert!(interest.retries_empty());
    }
}
