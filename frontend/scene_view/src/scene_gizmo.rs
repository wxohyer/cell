//! Scene 局部操纵门面：定义变换工具与手柄类型、公共常量及几何状态，并拆分几何绘制、拖拽数学与单元测试子模块。
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
};

use crate::scene_helpers::GuideColors;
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

/// Gizmo 与变换操作的坐标系。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    #[default]
    Local,
    World,
}

impl Space {
    pub fn toggled(self) -> Self {
        match self {
            Self::Local => Self::World,
            Self::World => Self::Local,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "局部",
            Self::World => "世界",
        }
    }
}

/// 多对象变换时的枢轴参考点。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PivotMode {
    /// 选中对象的世界原点中位点。
    #[default]
    Median,
    /// 当前主选中对象（active）的原点。
    Active,
    /// 每个对象各自绕自身原点变换。
    IndividualOrigins,
}

impl PivotMode {
    pub fn next(self) -> Self {
        match self {
            Self::Median => Self::Active,
            Self::Active => Self::IndividualOrigins,
            Self::IndividualOrigins => Self::Median,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Median => "中位点",
            Self::Active => "活动对象",
            Self::IndividualOrigins => "各自原点",
        }
    }
}

/// 增量吸附配置（视图会话状态，不进入持久化文档）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapConfig {
    pub enabled: bool,
    pub translate_step: f64,
    pub rotate_step_deg: f64,
    pub scale_step: f64,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            translate_step: 0.25,
            rotate_step_deg: 15.0,
            scale_step: 0.1,
        }
    }
}

impl SnapConfig {
    /// 按给定步长量化标量；未启用或步长非正有限值时原样返回。
    pub fn snap_value(value: f64, step: f64, active: bool) -> f64 {
        if !active || !step.is_finite() || step <= 0.0 || !value.is_finite() {
            return value;
        }
        (value / step).round() * step
    }

    pub fn snap_translation(&self, delta: [f64; 3], override_active: Option<bool>) -> [f64; 3] {
        let active = override_active.unwrap_or(self.enabled);
        [
            Self::snap_value(delta[0], self.translate_step, active),
            Self::snap_value(delta[1], self.translate_step, active),
            Self::snap_value(delta[2], self.translate_step, active),
        ]
    }

    pub fn snap_rotation_radians(&self, radians: f64, override_active: Option<bool>) -> f64 {
        let active = override_active.unwrap_or(self.enabled);
        let step_rad = self.rotate_step_deg.to_radians();
        Self::snap_value(radians, step_rad, active)
    }

    pub fn snap_scale_factor(&self, factor: f64, override_active: Option<bool>) -> f64 {
        let active = override_active.unwrap_or(self.enabled);
        let snapped = Self::snap_value(factor, self.scale_step, active);
        if snapped.abs() < 1.0e-6 {
            factor
        } else {
            snapped
        }
    }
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
const WORLD_AXES: [V3; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
const RING_SEGMENTS: usize = 96;
const MIN_SCALE_ABS: f64 = 1e-4;
const MAX_SCALE_FACTOR: f64 = 1e6;

#[derive(Clone, Debug)]
/// 由冻结作者 TRS、父级仿射基底和相机构造的变换手柄几何，供绘制/命中/求解共用。
pub(crate) struct Geometry {
    entity: Option<SceneEntityId>,
    original: SceneTransform,
    parent: Affine3d,
    inverse_parent: Affine3d,
    projection: Projection,
    pivot: V3,
    axes: [V3; 3],
    local_axes: [V3; 3],
    length: f64,
    tool: Tool,
    space: Space,
    /// 当前坐标系下的旋转环基底；局部模式保留父级仿射形状，世界模式使用单位世界基底。
    basis: [V3; 3],
    local_basis: [V3; 3],
    forward: V3,
    relative_draws: Arc<OnceLock<Result<BTreeMap<DrawIdentity, Affine3d>, String>>>,
}

/// Projected move handles for a free-standing pose in an editor viewport.
pub struct ViewportMoveGizmo(Geometry);

impl ViewportMoveGizmo {
    pub fn new(
        transform: SceneTransform,
        parent: Affine3d,
        camera: StaticCamera,
        size: Vec2,
    ) -> Result<Self, String> {
        Geometry::from_pose(None, transform, parent, camera, size).map(Self)
    }

    pub fn pick_axis(&self, position: Vec2) -> Option<eui_components::ViewportTransformAxis> {
        use eui_components::ViewportTransformAxis;
        match self.0.hit(position)? {
            Handle::Axis(0) => Some(ViewportTransformAxis::X),
            Handle::Axis(1) => Some(ViewportTransformAxis::Y),
            Handle::Axis(2) => Some(ViewportTransformAxis::Z),
            _ => None,
        }
    }

    pub fn mesh(&self, palette: render::three_d::ViewportPalette) -> GizmoMesh {
        self.0.mesh(None, None, &palette.into())
    }
}

mod drag_and_math;
mod geometry;
mod modal;
mod multi;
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
pub(crate) use multi::MultiTransformContext;
