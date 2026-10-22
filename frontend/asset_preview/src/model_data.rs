//! Authorized, immutable model/Gaussian data handed from ProjectSession to a view.
use cell_3d::{animation::AnimationAsset, gaussian::GaussianCloud, projection::ResourceVersion};
use db::ProjectId;
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;

/// View-only paused pose identity. The Host resolves the clip from authorized Model data.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelTracePose {
    pub clip: Option<ResourceVersion>,
    pub time: f64,
}

#[derive(Clone, Debug)]
pub struct ModelPreviewAnimation {
    pub version: ResourceVersion,
    pub clip: Arc<AnimationAsset>,
}

#[derive(Clone, Debug)]
pub enum ModelPreviewData {
    Mesh {
        snapshot: Arc<AssetResourceSnapshot>,
        animations: Vec<ModelPreviewAnimation>,
    },
    Gaussian(Arc<GaussianPreviewResource>),
    Effect(Arc<AssetResourceSnapshot>),
    Prefab(Arc<scene_editor::SceneResourceSnapshot>),
}

#[derive(Clone, Debug)]
pub struct GaussianPreviewResource {
    pub project: ProjectId,
    pub version: ResourceVersion,
    pub cloud: Arc<GaussianCloud>,
}
impl std::ops::Deref for GaussianPreviewResource {
    type Target = GaussianCloud;
    fn deref(&self) -> &Self::Target {
        &self.cloud
    }
}
