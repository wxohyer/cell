//! 浏览器缩略图的有界兴趣与只读资源投影。Host 提供 Catalog 已授权元数据，
//! 每次 I/O 请求及完成仍需按同一个 ProjectSession 复核。
use std::collections::{BTreeMap, BTreeSet};

use cell_project::ProjectRevision;
use db::{AssetId, AssetKind, AssetRevisionId, ProjectId, ResourceCatalog};

use crate::asset_thumbnail::{THUMBNAIL_PROFILE, ThumbnailRequestKey};

pub const VISIBLE_LIMIT: usize = 64;
pub const RAW_INTEREST_LIMIT: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 缩略图兴趣所属项目、项目修订及上下文代际。
pub struct ThumbnailScope {
    pub project: ProjectId,
    pub revision: ProjectRevision,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 缩略图可见兴趣的可选项目/修订和代际，用于复用未变元数据投影。
pub struct InterestContext {
    pub project: Option<ProjectId>,
    pub revision: Option<ProjectRevision>,
    pub generation: u64,
}

#[derive(Clone)]
/// 缩略图授权目录投影中的资源精确修订与种类。
pub struct ThumbnailResource {
    pub revision: AssetRevisionId,
    pub kind: AssetKind,
}

#[derive(Default)]
/// 管理原始/可见资源兴趣及有界元数据投影，不授予资源读取权限。
pub struct ThumbnailInterest {
    generation: u64,
    raw: Vec<AssetId>,
    context: Option<InterestContext>,
    visible: Vec<AssetId>,
    resources: BTreeMap<AssetId, ThumbnailResource>,
}

impl ThumbnailInterest {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn context(&self) -> Option<InterestContext> {
        self.context
    }

    pub fn raw(&self) -> &[AssetId] {
        &self.raw
    }

    pub fn visible(&self) -> &[AssetId] {
        &self.visible
    }

    pub fn resources(&self) -> &BTreeMap<AssetId, ThumbnailResource> {
        &self.resources
    }

    pub fn resource(&self, asset: AssetId) -> Option<&ThumbnailResource> {
        self.resources.get(&asset)
    }

    pub fn reset(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("asset thumbnail generation exhausted");
        self.raw.clear();
        self.context = None;
        self.visible.clear();
        self.resources.clear();
    }

    pub fn clear_resources(&mut self) {
        self.resources.clear();
    }

    pub fn clear_visible(&mut self) {
        self.visible.clear();
    }

    /// 重复的同值帧仅按兴趣数量处理，不克隆 Catalog。
    pub fn update(&mut self, assets: &[AssetId], context: InterestContext) -> bool {
        let bounded = &assets[..assets.len().min(RAW_INTEREST_LIMIT)];
        if self.context == Some(context) && self.raw == bounded {
            return false;
        }
        self.raw.clear();
        self.raw.extend_from_slice(bounded);
        self.context = Some(context);
        true
    }

    pub fn set_visible(&mut self, visible: Vec<AssetId>) -> bool {
        if self.visible == visible {
            return false;
        }
        self.visible = visible;
        true
    }

    /// Host 从同一个已授权 Catalog 快照取得这些条目。
    /// 它们只是可丢弃显示元数据，不是读取授权凭据。
    pub fn set_projected_resources(&mut self, resources: BTreeMap<AssetId, ThumbnailResource>) {
        self.resources = resources;
    }

    pub fn key_is_current(&self, scope: Option<ThumbnailScope>, key: &ThumbnailRequestKey) -> bool {
        scope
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
}

pub fn visible_interest(assets: &[AssetId], catalog: Option<&ResourceCatalog>) -> Vec<AssetId> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(value: u128) -> AssetId {
        AssetId::from_bytes(value.to_be_bytes()).unwrap()
    }

    #[test]
    fn repeated_interest_is_memoized_and_bounded() {
        let mut interest = ThumbnailInterest::default();
        let context = InterestContext {
            project: None,
            revision: None,
            generation: interest.generation(),
        };
        let ids = (1..=2048).map(asset).collect::<Vec<_>>();
        assert!(interest.update(&ids, context));
        assert_eq!(interest.raw().len(), RAW_INTEREST_LIMIT);
        assert!(!interest.update(&ids, context));
        let revision_changed = InterestContext {
            revision: Some(ProjectRevision::new(8)),
            ..context
        };
        assert!(interest.update(&ids, revision_changed));
        interest.reset();
        assert!(interest.raw().is_empty());
        assert_eq!(interest.generation(), 1);
    }

    #[test]
    fn visible_items_deduplicate_before_cap() {
        let ids = (1..=80)
            .flat_map(|value| [asset(value), asset(value)])
            .collect::<Vec<_>>();
        let visible = visible_interest(&ids, None);
        assert_eq!(visible.len(), VISIBLE_LIMIT);
        assert_eq!(visible[0], asset(1));
        assert_eq!(visible[VISIBLE_LIMIT - 1], asset(VISIBLE_LIMIT as u128));
    }
}
