//! 从 ProjectSession 交给视图的已授权、不可变模型/Gaussian 数据。
use cell_3d::asset::{LocalId, ModelAsset};
use cell_3d::{animation::AnimationAsset, gaussian::GaussianCloud, projection::ResourceVersion};
use db::ProjectId;
use scene_editor::AssetResourceSnapshot;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// A saved default or an explicit, view-local request from the mode selector.
#[cfg(feature = "pathtrace")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelTraceActivation {
    ProjectDefault,
    ViewSelected,
}

/// 仅供视图使用的暂停姿态身份；Host 从已授权模型数据解析片段。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelTracePose {
    pub clip: Option<ResourceVersion>,
    pub time: f64,
    /// Effective hidden nodes in this view, including descendants.
    pub hidden_nodes: Arc<BTreeSet<LocalId>>,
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

/// Expand local visibility overrides once per toggle. Nodes may arrive in any order.
pub(crate) fn hidden_subtrees(model: &ModelAsset, roots: &BTreeSet<LocalId>) -> BTreeSet<LocalId> {
    if roots.is_empty() {
        return BTreeSet::new();
    }
    let mut children: BTreeMap<&LocalId, Vec<&LocalId>> = BTreeMap::new();
    for node in &model.nodes {
        if let Some(parent) = &node.parent {
            children.entry(parent).or_default().push(&node.id);
        }
    }
    let mut hidden = BTreeSet::new();
    let mut stack: Vec<_> = roots.iter().collect();
    while let Some(id) = stack.pop() {
        if hidden.insert(id.clone())
            && let Some(nodes) = children.get(id)
        {
            stack.extend(nodes);
        }
    }
    hidden
}

/// Set visual attachments on a private (possibly posed) copy of this exact source.
/// The node layout and all transforms remain available to animation and skinning.
pub fn apply_model_visibility(
    view: &mut ModelAsset,
    source: &ModelAsset,
    hidden: &BTreeSet<LocalId>,
) {
    for (node, original) in view.nodes.iter_mut().zip(&source.nodes) {
        debug_assert_eq!(node.id, original.id);
        if hidden.contains(&node.id) {
            node.mesh = None;
        } else {
            node.mesh.clone_from(&original.mesh);
        }
    }
    if let (Some(lighting), Some(original)) = (&mut view.lighting, &source.lighting) {
        lighting.bindings.clone_from(&original.bindings);
        lighting
            .bindings
            .retain(|binding| !hidden.contains(&binding.node));
    }
}
