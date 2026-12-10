//! 可复用的只读三维 Scene 视图，以及临时 Gizmo/特效展示。
//!
//! Scene 作者编辑和 Prefab 资产预览共用本实现；
//! 本包不拥有 ProjectSession、作品持久化、历史或 GPU 队列提交。
pub mod scene_camera;
pub mod scene_effects;
pub mod scene_gizmo;
pub mod scene_helpers;
pub mod scene_interaction;
pub mod scene_preview;
pub mod scene_transform {
    pub use crate::scene_gizmo::ModalTransform;
}

pub mod runtime_overrides;

pub mod parametric_gizmo;

mod parametric_preparation;
