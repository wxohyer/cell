//! 共用的特效层级、属性、粒子曲线和时间轴。
pub mod collider_wire;
pub mod curve_panel;
pub mod curve_preview;
mod force_kind;
pub mod guides;
pub mod hierarchy;
pub mod inspector;
pub mod timeline;
mod transform;
mod ui_helpers;

pub use curve_panel::{ParticleCurveAction, ParticleCurvePanel};
pub use curve_preview::{ColorRampWidget, SizeCurveWidget};
pub use guides::build_particle_guides;
pub use hierarchy::{
    ParticleHierarchyAction, ParticleHierarchyPanel, ParticleSelection, ParticleVisibilityFilter,
};
pub use inspector::ParticleInspector;
pub use timeline::{ParticleTimelineAction, ParticleTimelineWidget};
pub use transform::ParticleTransformTarget;

#[cfg(test)]
mod tests;
