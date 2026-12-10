//! Scene 局部操纵门面：定义变换工具与手柄类型、公共常量及几何状态，并拆分几何绘制、拖拽数学与单元测试子模块。
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

use cell_3d::{
    document::{SceneComponentKind, SceneDocument, SceneEntityId, SceneTransform},
    projection::{DrawIdentity, ProjectedEntityId},
};
use math::{Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, GizmoVertex, StaticCamera};
use scene_editor::SceneResourceSnapshot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Move,
    Rotate,
    Scale,
    Universal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Axis(usize),
    Plane(usize, usize),
    RotateAxis(usize),
    ScaleAxis(usize),
    ScaleUniform,
}
impl Handle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Axis(0) | Self::RotateAxis(0) | Self::ScaleAxis(0) => "X",
            Self::Axis(1) | Self::RotateAxis(1) | Self::ScaleAxis(1) => "Y",
            Self::Axis(2) | Self::RotateAxis(2) | Self::ScaleAxis(2) => "Z",
            Self::Plane(0, 1) => "XY",
            Self::Plane(0, 2) => "XZ",
            Self::Plane(1, 2) => "YZ",
            Self::ScaleUniform => "XYZ",
            _ => "无效手柄",
        }
    }
}

type V3 = [f64; 3];
type M4 = [[f64; 4]; 4];
const AXIS_PIXELS: f64 = 90.;
const HIT_PIXELS: f64 = 7.;
// 与视线夹角小于约 4 度时，微小指针变化会导致求解不稳定。
const MIN_AXIS_SIN2: f64 = 0.005;
const MIN_PLANE_COS: f64 = 0.07;
const PLANES: [(usize, usize); 3] = [(0, 1), (0, 2), (1, 2)];
const RING_SEGMENTS: usize = 96;
const MIN_SCALE_ABS: f64 = 1e-4;
const MAX_SCALE_FACTOR: f64 = 1e6;

#[derive(Clone, Debug)]
/// 由冻结作者 TRS、父级仿射基底和相机构造的变换手柄几何，供绘制/命中/求解共用。
pub(crate) struct Geometry {
    entity: SceneEntityId,
    original: SceneTransform,
    parent: Affine3d,
    inverse_parent: Affine3d,
    projection: Projection,
    pivot: V3,
    axes: [V3; 3],
    length: f64,
    tool: Tool,
    /// 未归一化的父变换×局部旋转基底；旋转环保留父级仿射形状。
    basis: [V3; 3],
    forward: V3,
    relative_draws: Arc<OnceLock<Result<BTreeMap<DrawIdentity, Affine3d>, String>>>,
}

mod drag_and_math;
mod geometry;
mod modal;
#[cfg(test)]
mod tests;

pub(crate) use drag_and_math::TransformDrag;
use drag_and_math::{
    Constraint, DragOperation, Projection, add, ancestor_world, axis_label, cross, dot, finite,
    finite_pixel, handle_color, inside_triangle, inverse_linear, line, mul, norm, normalize,
    outlined_line, pixel_distance, ring_axes, rotation_angle, rotation_inverse, segment_distance,
    square, sub, triangle, triangle_area,
};
#[cfg(test)]
use drag_and_math::{bounded_scale_factor, normalize_quaternion, quaternion_product};
pub use modal::ModalTransform;
