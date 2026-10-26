//! 从 ProjectSession 交给视图的已授权、不可变模型/Gaussian 数据。
use cell_3d::{animation::AnimationAsset, gaussian::GaussianCloud, projection::ResourceVersion};
use db::ProjectId;
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;

/// 仅供视图使用的暂停姿态身份；Host 从已授权模型数据解析片段。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelTracePose {
    pub clip: Option<ResourceVersion>,
    pub time: f64,
}

#[derive(Clone, Debug)]
/// 已授权动画资源的精确版本与共享片段。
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
/// 绑定项目和资源版本的不可变 Gaussian 点云。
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
