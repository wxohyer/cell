//! 可丢弃的参数手柄；冻结求解器只返回候选，不持有作者状态。
//! 输入适配器先解析命中与局部位置，再发送编辑器意图。
use crate::scene_helpers::GuideColors;
use cell_3d::{
    document::SceneComponentKind,
    parametric::{Curve, CurvePointId, HandleSide, HandleType, SplineType},
};
use math::{Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, GizmoVertex, StaticCamera};
use std::collections::BTreeSet;

type V3 = [f64; 3];
type M4 = [[f64; 4]; 4];
const MIN_SIZE: f64 = 0.0001;
const MAX_SIZE: f64 = 100_000.;
const HIT_RADIUS: f32 = 9.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    Length,
    Width,
    Height,
    Radius,
    BottomRadius,
    TopRadius,
    MajorRadius,
    MinorRadius,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterHandle {
    Dimension(Dimension),
    BezierAnchor(CurvePointId),
    BezierTangent(CurvePointId, HandleSide),
    NurbsPoint(CurvePointId),
}

impl ParameterHandle {
    pub fn point_id(self) -> Option<CurvePointId> {
        match self {
            Self::BezierAnchor(id) | Self::BezierTangent(id, _) | Self::NurbsPoint(id) => Some(id),
            Self::Dimension(_) => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Dimension(Dimension::Length) => "长度 X",
            Self::Dimension(Dimension::Width) => "宽度 Z",
            Self::Dimension(Dimension::Height) => "高度 Y",
            Self::Dimension(Dimension::Radius) => "半径",
            Self::Dimension(Dimension::BottomRadius) => "底半径",
            Self::Dimension(Dimension::TopRadius) => "顶半径",
            Self::Dimension(Dimension::MajorRadius) => "主半径",
            Self::Dimension(Dimension::MinorRadius) => "管半径",
            Self::BezierAnchor(_) => "贝塞尔锚点",
            Self::BezierTangent(_, HandleSide::Left) => "左手柄",
            Self::BezierTangent(_, HandleSide::Right) => "右手柄",
            Self::NurbsPoint(_) => "控制点",
        }
    }
}

/// Blender 轴向/平面约束（X/Y/Z 或 Shift+X/Y/Z）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AxisConstraint {
    #[default]
    None,
    /// 锁定到单一局部轴（0=X, 1=Y, 2=Z）。
    Axis(usize),
    /// 锁定到排除该轴的平面（0=YZ, 1=XZ, 2=XY）。
    Plane(usize),
}

impl AxisConstraint {
    pub fn toggle_axis(self, axis: usize) -> Self {
        if self == Self::Axis(axis) {
            Self::None
        } else {
            Self::Axis(axis)
        }
    }
    pub fn toggle_plane(self, excluded_axis: usize) -> Self {
        if self == Self::Plane(excluded_axis) {
            Self::None
        } else {
            Self::Plane(excluded_axis)
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Axis(0) => " [X]",
            Self::Axis(1) => " [Y]",
            Self::Axis(2) => " [Z]",
            Self::Plane(0) => " [YZ]",
            Self::Plane(1) => " [XZ]",
            Self::Plane(2) => " [XY]",
            _ => "",
        }
    }
}

/// Blender 曲线编辑模式下的模态变换操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveModalOp {
    /// G：移动选中控制点。
    Grab,
    /// R：绕枢轴旋转选中控制点。
    Rotate,
    /// S：绕枢轴缩放选中控制点。
    Scale,
    /// Ctrl+T：调整选中控制点倾角（Tilt）。
    Tilt,
    /// Alt+S：缩放选中控制点半径（Radius）。
    Radius,
}

impl CurveModalOp {
    pub fn label(self) -> &'static str {
        match self {
            Self::Grab => "移动 (G)",
            Self::Rotate => "旋转 (R)",
            Self::Scale => "缩放 (S)",
            Self::Tilt => "倾角 (Ctrl+T)",
            Self::Radius => "半径缩放 (Alt+S)",
        }
    }
}

#[derive(Clone, Copy, Debug)]
/// 作者组件的一个稳定参数手柄，记录局部位置、轴/比例和可选点权重。
pub struct LocalHandle {
    pub handle: ParameterHandle,
    pub position: V3,
    /// NURBS 权重属于持久控制点，参与反馈，不使用无名索引标识。
    pub weight: Option<f64>,
    axis: Option<usize>,
    factor: f64,
}

/// 从真实作者组件生成有界手柄。
pub fn local_handles(kind: &SceneComponentKind) -> Vec<LocalHandle> {
    use Dimension::*;
    let mut result = Vec::new();
    let mut dimension = |kind, position, axis, factor| {
        result.push(LocalHandle {
            handle: ParameterHandle::Dimension(kind),
            position,
            weight: None,
            axis: Some(axis),
            factor,
        });
    };
    match kind {
        SceneComponentKind::PlaneMesh(v) => {
            dimension(Length, [v.length * 0.5, 0., 0.], 0, 2.);
            dimension(Width, [0., 0., v.width * 0.5], 2, 2.);
        }
        SceneComponentKind::GridMesh(v) => {
            dimension(Length, [v.length * 0.5, 0., 0.], 0, 2.);
            dimension(Width, [0., 0., v.width * 0.5], 2, 2.);
        }
        SceneComponentKind::CubeMesh(v) => {
            dimension(Length, [v.length * 0.5, 0., 0.], 0, 2.);
            dimension(Width, [0., 0., v.width * 0.5], 2, 2.);
            dimension(Height, [0., v.height * 0.5, 0.], 1, 2.);
        }
        SceneComponentKind::CircleMesh(v) => dimension(Radius, [v.radius, 0., 0.], 0, 1.),
        SceneComponentKind::UvSphereMesh(v) => dimension(Radius, [v.radius, 0., 0.], 0, 1.),
        SceneComponentKind::CylinderMesh(v) => {
            dimension(Radius, [v.radius, 0., 0.], 0, 1.);
            dimension(Height, [0., v.height * 0.5, 0.], 1, 2.);
        }
        SceneComponentKind::ConeMesh(v) => {
            dimension(BottomRadius, [v.bottom_radius, -v.height * 0.5, 0.], 0, 1.);
            dimension(TopRadius, [v.top_radius, v.height * 0.5, 0.], 0, 1.);
            // 高度手柄与零半径顶点手柄保持分离。
            dimension(
                Height,
                [-v.bottom_radius.max(v.top_radius), v.height * 0.5, 0.],
                1,
                2.,
            );
        }
        SceneComponentKind::TorusMesh(v) => {
            dimension(MajorRadius, [v.major_radius, 0., 0.], 0, 1.);
            dimension(MinorRadius, [v.major_radius, v.minor_radius, 0.], 1, 1.);
        }
        SceneComponentKind::Curve(curve) => {
            let mut count = 0usize;
            for spline in &curve.splines {
                match spline.spline_type {
                    SplineType::Bezier => {
                        for p in &spline.bezier_points {
                            if count >= cell_3d::parametric::MAX_CURVE_POINTS {
                                break;
                            }
                            count += 1;
                            for (handle, position) in [
                                (ParameterHandle::BezierAnchor(p.id), p.co),
                                (
                                    ParameterHandle::BezierTangent(p.id, HandleSide::Left),
                                    p.handle_left,
                                ),
                                (
                                    ParameterHandle::BezierTangent(p.id, HandleSide::Right),
                                    p.handle_right,
                                ),
                            ] {
                                result.push(LocalHandle {
                                    handle,
                                    position,
                                    weight: None,
                                    axis: None,
                                    factor: 1.,
                                });
                            }
                        }
                    }
                    SplineType::Nurbs | SplineType::Poly => {
                        for p in &spline.points {
                            if count >= cell_3d::parametric::MAX_CURVE_POINTS {
                                break;
                            }
                            count += 1;
                            result.push(LocalHandle {
                                handle: ParameterHandle::NurbsPoint(p.id),
                                position: [p.co[0], p.co[1], p.co[2]],
                                weight: (spline.spline_type == SplineType::Nurbs)
                                    .then_some(p.co[3]),
                                axis: None,
                                factor: 1.,
                            });
                        }
                    }
                }
            }
        }
        _ => {}
    }
    result
}

fn supports_curve_controls(kind: &SceneComponentKind) -> bool {
    matches!(kind, SceneComponentKind::Curve(_))
}

fn visible_handles(kind: &SceneComponentKind, controls: bool) -> Vec<LocalHandle> {
    local_handles(kind)
        .into_iter()
        .filter(|handle| controls || handle.handle.point_id().is_none())
        .collect()
}

/// Blender 贝塞尔手柄 4 色规范。
fn handle_type_color(colors: &GuideColors, handle_type: HandleType) -> [f32; 4] {
    let [red, green, blue] = colors.axes;
    match handle_type {
        HandleType::Free => red,
        HandleType::Auto => colors.guide,
        HandleType::Vector => green,
        HandleType::Aligned => std::array::from_fn(|i| (red[i] + blue[i]) * 0.5),
    }
    .map(|v| v * 0.9)
}

/// 设备无关编辑，携带稳定目标和以局部米为单位的位置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParameterIntent {
    Begin(ParameterHandle),
    UpdateLocalPosition(V3),
    Confirm,
    Cancel,
}

/// 只生成候选的编辑用例；Project/作者修订租约由调用方持有。
#[derive(Default)]
pub struct ParameterDraft {
    original: Option<SceneComponentKind>,
    handle: Option<ParameterHandle>,
    value: Option<SceneComponentKind>,
}
impl ParameterDraft {
    pub fn candidate(&self) -> Option<&SceneComponentKind> {
        self.value.as_ref()
    }
    pub fn active_handle(&self) -> Option<ParameterHandle> {
        self.handle
    }
    pub fn apply(
        &mut self,
        original: &SceneComponentKind,
        intent: ParameterIntent,
    ) -> Result<Option<SceneComponentKind>, String> {
        match intent {
            ParameterIntent::Begin(handle) => {
                if !local_handles(original).iter().any(|v| v.handle == handle) {
                    return Err("参数手柄或控制点身份已失效".into());
                }
                self.original = Some(original.clone());
                self.handle = Some(handle);
                self.value = None;
            }
            ParameterIntent::UpdateLocalPosition(position) => {
                let original = self.original.as_ref().ok_or("参数编辑尚未开始")?;
                let candidate =
                    candidate_at(original, self.handle.ok_or("参数手柄已失效")?, position)?;
                self.value = (candidate != *original).then_some(candidate);
            }
            ParameterIntent::Confirm => {
                self.original = None;
                self.handle = None;
                return Ok(self.value.take());
            }
            ParameterIntent::Cancel => {
                self.original = None;
                self.handle = None;
                self.value = None;
            }
        }
        Ok(None)
    }
}

/// 纯候选求解器，保留组件、表面和控制点身份。
pub fn candidate_at(
    original: &SceneComponentKind,
    handle: ParameterHandle,
    position: V3,
) -> Result<SceneComponentKind, String> {
    if !finite(position) {
        return Err("参数手柄坐标不是有限值".into());
    }
    let local = local_handles(original)
        .into_iter()
        .find(|v| v.handle == handle)
        .ok_or("参数手柄或控制点身份已失效")?;
    let mut candidate = original.clone();
    match handle {
        ParameterHandle::Dimension(dimension) => {
            let axis = local.axis.ok_or("尺寸约束缺失")?;
            let delta = (position[axis] - local.position[axis]) * local.factor;
            let value = dimension_value(original, dimension).ok_or("尺寸不属于当前组件")? + delta;
            let zero_allowed = matches!(dimension, Dimension::TopRadius | Dimension::BottomRadius);
            if !value.is_finite()
                || value < if zero_allowed { 0. } else { MIN_SIZE }
                || value > MAX_SIZE
            {
                return Err("尺寸超出合法范围".into());
            }
            set_dimension(&mut candidate, dimension, value)?;
        }
        ParameterHandle::BezierAnchor(id) | ParameterHandle::BezierTangent(id, _) => {
            let SceneComponentKind::Curve(curve) = &mut candidate else {
                return Err("曲线类型不匹配".into());
            };
            let mut found = false;
            for spline in &mut curve.splines {
                if spline.spline_type != SplineType::Bezier {
                    continue;
                }
                if let Some(point) = spline.bezier_points.iter_mut().find(|p| p.id == id) {
                    match handle {
                        ParameterHandle::BezierAnchor(_) => {
                            let delta = sub(position, point.co);
                            point.translate(delta);
                        }
                        ParameterHandle::BezierTangent(_, side) => {
                            point
                                .set_handle(side, position)
                                .map_err(|e| e.to_string())?;
                        }
                        _ => unreachable!(),
                    }
                    spline.recalc_handles();
                    found = true;
                    break;
                }
            }
            if !found {
                return Err("控制点身份已失效".into());
            }
        }
        ParameterHandle::NurbsPoint(id) => {
            let SceneComponentKind::Curve(curve) = &mut candidate else {
                return Err("曲线类型不匹配".into());
            };
            let mut found = false;
            for spline in &mut curve.splines {
                if let Some(point) = spline.points.iter_mut().find(|p| p.id == id) {
                    point.co[0] = position[0];
                    point.co[1] = position[1];
                    point.co[2] = position[2];
                    found = true;
                    break;
                }
            }
            if !found {
                return Err("控制点身份已失效".into());
            }
        }
    }
    if let SceneComponentKind::TorusMesh(v) = &candidate
        && v.major_radius <= v.minor_radius
    {
        return Err("主半径必须大于管半径".into());
    }
    if let SceneComponentKind::ConeMesh(v) = &candidate
        && v.bottom_radius < MIN_SIZE
        && v.top_radius < MIN_SIZE
    {
        return Err("锥体至少一个半径必须为正".into());
    }
    Ok(candidate)
}

fn dimension_value(kind: &SceneComponentKind, dimension: Dimension) -> Option<f64> {
    use Dimension::*;
    Some(match (kind, dimension) {
        (SceneComponentKind::PlaneMesh(v), Length) => v.length,
        (SceneComponentKind::PlaneMesh(v), Width) => v.width,
        (SceneComponentKind::CubeMesh(v), Length) => v.length,
        (SceneComponentKind::CubeMesh(v), Width) => v.width,
        (SceneComponentKind::CubeMesh(v), Height) => v.height,
        (SceneComponentKind::GridMesh(v), Length) => v.length,
        (SceneComponentKind::GridMesh(v), Width) => v.width,
        (SceneComponentKind::CircleMesh(v), Radius) => v.radius,
        (SceneComponentKind::UvSphereMesh(v), Radius) => v.radius,
        (SceneComponentKind::CylinderMesh(v), Radius) => v.radius,
        (SceneComponentKind::CylinderMesh(v), Height) => v.height,
        (SceneComponentKind::ConeMesh(v), Height) => v.height,
        (SceneComponentKind::ConeMesh(v), BottomRadius) => v.bottom_radius,
        (SceneComponentKind::ConeMesh(v), TopRadius) => v.top_radius,
        (SceneComponentKind::TorusMesh(v), MajorRadius) => v.major_radius,
        (SceneComponentKind::TorusMesh(v), MinorRadius) => v.minor_radius,
        _ => return None,
    })
}

fn set_dimension(
    kind: &mut SceneComponentKind,
    dimension: Dimension,
    value: f64,
) -> Result<(), String> {
    use Dimension::*;
    match (kind, dimension) {
        (SceneComponentKind::PlaneMesh(v), Length) => v.length = value,
        (SceneComponentKind::PlaneMesh(v), Width) => v.width = value,
        (SceneComponentKind::CubeMesh(v), Length) => v.length = value,
        (SceneComponentKind::CubeMesh(v), Width) => v.width = value,
        (SceneComponentKind::CubeMesh(v), Height) => v.height = value,
        (SceneComponentKind::GridMesh(v), Length) => v.length = value,
        (SceneComponentKind::GridMesh(v), Width) => v.width = value,
        (SceneComponentKind::CircleMesh(v), Radius) => v.radius = value,
        (SceneComponentKind::UvSphereMesh(v), Radius) => v.radius = value,
        (SceneComponentKind::CylinderMesh(v), Radius) => v.radius = value,
        (SceneComponentKind::CylinderMesh(v), Height) => v.height = value,
        (SceneComponentKind::ConeMesh(v), Height) => v.height = value,
        (SceneComponentKind::ConeMesh(v), BottomRadius) => v.bottom_radius = value,
        (SceneComponentKind::ConeMesh(v), TopRadius) => v.top_radius = value,
        (SceneComponentKind::TorusMesh(v), MajorRadius) => v.major_radius = value,
        (SceneComponentKind::TorusMesh(v), MinorRadius) => v.minor_radius = value,
        _ => return Err("尺寸不属于当前组件".into()),
    }
    Ok(())
}

#[derive(Clone)]
/// 冻结组件、相机和仿射基底的参数手柄几何，用于一致绘制、命中与局部求解。
pub struct ParameterGeometry {
    original: SceneComponentKind,
    world: Affine3d,
    inverse_linear: Affine3d,
    camera: StaticCamera,
    size: Vec2,
    inverse_projection: M4,
    handles: Vec<LocalHandle>,
    curve_controls: bool,
}
impl ParameterGeometry {
    pub fn new(
        kind: &SceneComponentKind,
        world: Affine3d,
        camera: StaticCamera,
        size: Vec2,
    ) -> Result<Self, String> {
        if !finite(camera.origin)
            || !finite(camera.forward)
            || !world.is_finite()
            || !size.x.is_finite()
            || !size.y.is_finite()
            || size.x < 1.
            || size.y < 1.
        {
            return Err("参数手柄视口或变换无效".into());
        }
        let inverse_linear = inverse_affine_linear(world).ok_or("参数手柄变换不可逆或接近奇异")?;
        let inverse_projection =
            inverse4(camera.view_projection.map(|c| c.map(f64::from))).ok_or("相机投影不可逆")?;
        Ok(Self {
            original: kind.clone(),
            world,
            inverse_linear,
            camera,
            size,
            inverse_projection,
            handles: visible_handles(kind, false),
            curve_controls: false,
        })
    }
    pub fn supports_curve_controls(&self) -> bool {
        supports_curve_controls(&self.original)
    }
    /// 纯视图配置，不修改组件或分配控制点身份。
    pub fn with_curve_controls(mut self, enabled: bool) -> Self {
        self.curve_controls = enabled && self.supports_curve_controls();
        self.handles = visible_handles(&self.original, self.curve_controls);
        self
    }
    pub fn handles(&self) -> &[LocalHandle] {
        &self.handles
    }
    pub fn handle_pixel(&self, handle: ParameterHandle) -> Option<Vec2> {
        let local = self.handles.iter().find(|v| v.handle == handle)?;
        self.display_pixel(local, &self.handles).map(|v| v.0)
    }
    pub fn hit(&self, position: Vec2) -> Option<ParameterHandle> {
        if !position.x.is_finite() || !position.y.is_finite() {
            return None;
        }
        self.handles
            .iter()
            .filter_map(|handle| {
                let (pixel, depth) = self.display_pixel(handle, &self.handles)?;
                let distance = (pixel - position).length_squared();
                (distance <= HIT_RADIUS * HIT_RADIUS).then_some((handle.handle, distance, depth))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
            .map(|v| v.0)
    }
    pub fn feedback(&self, handle: ParameterHandle) -> String {
        let Some(h) = self.handles.iter().find(|h| h.handle == handle) else {
            return "参数手柄已失效".into();
        };
        if let Some(weight) = h.weight {
            format!(
                "{} · {} · 权重 {:.4}",
                handle.label(),
                handle.point_id().unwrap(),
                weight
            )
        } else if let Some(point) = handle.point_id() {
            format!("{} · {}", handle.label(), point)
        } else {
            format!("{} · 局部米制", handle.label())
        }
    }
    pub fn begin(&self, handle: ParameterHandle, position: Vec2) -> Result<ParameterDrag, String> {
        let target = *self
            .handles
            .iter()
            .find(|v| v.handle == handle)
            .ok_or("参数手柄已失效")?;
        let mut drag = ParameterDrag {
            geometry: self.clone(),
            target,
            start: [0.; 3],
        };
        drag.start = drag.solve(position)?;
        Ok(drag)
    }
    /// 启动 Blender 风格的曲线模态变换（G/R/S/Ctrl+T/Alt+S）。
    pub fn begin_curve_modal(
        &self,
        base_curve: Curve,
        op: CurveModalOp,
        selected: BTreeSet<CurvePointId>,
        start_pixel: Vec2,
    ) -> Result<CurveModalSolver, String> {
        let pivot_local = base_curve
            .selection_pivot(&selected)
            .ok_or("请先选择至少一个控制点")?;
        let start_world_hit = self.solve_view_plane(pivot_local, start_pixel)?;
        let pivot_pixel = self
            .project(pivot_local)
            .map(|(p, _)| p)
            .unwrap_or(self.size * 0.5);
        Ok(CurveModalSolver {
            geometry: self.clone(),
            base_curve,
            op,
            selected,
            pivot_local,
            pivot_pixel,
            start_pixel,
            start_world_hit,
            constraint: AxisConstraint::None,
            numeric_input: String::new(),
        })
    }
    /// 仅绘制编辑辅助图形；运行 Line/Tube 由领域管线生成。
    pub fn mesh(
        &self,
        candidate: Option<&SceneComponentKind>,
        hover: Option<ParameterHandle>,
        active: Option<ParameterHandle>,
    ) -> GizmoMesh {
        let mut selected = BTreeSet::new();
        if let Some(id) = active.and_then(ParameterHandle::point_id) {
            selected.insert(id);
        }
        self.mesh_with_selection(candidate, hover, active, &selected)
    }
    pub fn mesh_with_selection(
        &self,
        candidate: Option<&SceneComponentKind>,
        hover: Option<ParameterHandle>,
        active: Option<ParameterHandle>,
        selected_points: &BTreeSet<CurvePointId>,
    ) -> GizmoMesh {
        self.mesh_with_colors(
            &GuideColors::default(),
            candidate,
            hover,
            active,
            selected_points,
        )
    }

    pub(crate) fn mesh_with_colors(
        &self,
        colors: &GuideColors,
        candidate: Option<&SceneComponentKind>,
        hover: Option<ParameterHandle>,
        active: Option<ParameterHandle>,
        selected_points: &BTreeSet<CurvePointId>,
    ) -> GizmoMesh {
        let component = candidate.unwrap_or(&self.original);
        let mut mesh = GizmoMesh::default();
        let handles = visible_handles(component, self.curve_controls);
        if self.curve_controls
            && let SceneComponentKind::Curve(curve) = component
        {
            for spline in &curve.splines {
                match spline.spline_type {
                    SplineType::Bezier => {
                        for point in spline
                            .bezier_points
                            .iter()
                            .take(cell_3d::parametric::MAX_CURVE_POINTS)
                        {
                            self.local_line(
                                &mut mesh,
                                point.co,
                                point.handle_left,
                                handle_type_color(colors, point.handle_left_type),
                            );
                            self.local_line(
                                &mut mesh,
                                point.co,
                                point.handle_right,
                                handle_type_color(colors, point.handle_right_type),
                            );
                        }
                    }
                    SplineType::Nurbs | SplineType::Poly => {
                        let pts = &spline.points;
                        for pair in pts.windows(2).take(cell_3d::parametric::MAX_CURVE_POINTS) {
                            self.local_line(
                                &mut mesh,
                                [pair[0].co[0], pair[0].co[1], pair[0].co[2]],
                                [pair[1].co[0], pair[1].co[1], pair[1].co[2]],
                                colors.guide.map(|v| v * 0.65),
                            );
                        }
                        if spline.use_cyclic_u && pts.len() >= 2 {
                            let first = pts.first().unwrap();
                            let last = pts.last().unwrap();
                            self.local_line(
                                &mut mesh,
                                [last.co[0], last.co[1], last.co[2]],
                                [first.co[0], first.co[1], first.co[2]],
                                colors.guide.map(|v| v * 0.65),
                            );
                        }
                    }
                }
            }
        }
        for h in &handles {
            let Some((pixel, _)) = self.display_pixel(h, &handles) else {
                continue;
            };
            let is_selected = h
                .handle
                .point_id()
                .is_some_and(|id| selected_points.contains(&id));
            let color = if active == Some(h.handle) || hover == Some(h.handle) {
                colors.hover
            } else if is_selected {
                colors.selection
            } else {
                colors.guide
            };
            if let Some(axis) = h.axis {
                let mut start = h.position;
                start[axis] = 0.;
                self.local_line(&mut mesh, start, h.position, colors.guide.map(|v| v * 0.8));
            }
            let radius = if matches!(h.handle, ParameterHandle::BezierTangent(..)) {
                4.
            } else {
                // 有界的可视权重提示；选择本身不改变实际权重。
                5.5 + h.weight.map_or(0., |w| w.log2().clamp(-1.5, 1.5) as f32)
            };
            marker(
                &mut mesh,
                pixel,
                radius,
                matches!(h.handle, ParameterHandle::BezierTangent(..)),
                color,
            );
        }
        mesh
    }
    fn solve_view_plane(&self, pivot_local: V3, pixel: Vec2) -> Result<V3, String> {
        let origin = self.unproject(pixel, 0.)?;
        let direction =
            normalize(sub(self.unproject(pixel, 0.5)?, origin)).ok_or("相机射线退化")?;
        let pivot = self.relative(pivot_local);
        let offset = sub(origin, pivot);
        let normal = normalize(self.camera.forward).ok_or("观察方向退化")?;
        let denominator = dot(normal, direction);
        if denominator.abs() < 0.07 {
            return Err("控制点编辑平面接近平行观察方向".into());
        }
        let t = -dot(offset, normal) / denominator;
        if t < 0. {
            return Err("控制点编辑平面位于相机后方".into());
        }
        let result = add(offset, mul(direction, t));
        finite(result)
            .then_some(result)
            .ok_or("参数拖动求解失败".into())
    }
    fn local_line(&self, mesh: &mut GizmoMesh, a: V3, b: V3, color: [f32; 4]) {
        if let Some((a, b)) = self.project(a).zip(self.project(b)) {
            line(mesh, a.0, b.0, color);
        }
    }
    fn relative(&self, local: V3) -> V3 {
        // 先重定位平移再加局部小长度，保持巨大世界原点附近的精度。
        add(
            sub(self.world.columns()[3], self.camera.origin),
            self.world.transform_vector(local),
        )
    }
    fn display_pixel(&self, handle: &LocalHandle, handles: &[LocalHandle]) -> Option<(Vec2, f64)> {
        if let Some(axis) = handle.axis {
            let axis = normalize(self.world.columns()[axis])?;
            let forward = normalize(self.camera.forward)?;
            let cosine = dot(axis, forward);
            if 1. - cosine * cosine < 0.005 {
                // 不可求解的尺寸不能遮蔽 TRS 中心或抢占导航。
                return None;
            }
        }
        let (mut pixel, depth) = self.project(handle.position)?;
        if let ParameterHandle::BezierTangent(id, side) = handle.handle {
            let anchor = handles
                .iter()
                .find(|h| h.handle == ParameterHandle::BezierAnchor(id))?;
            let anchor_pixel = self.project(anchor.position)?.0;
            if (pixel - anchor_pixel).length_squared() < 9. {
                // 零切线仍可选中，不凭空生成世界空间切线方向。
                pixel =
                    anchor_pixel + Vec2::new(if side == HandleSide::Left { -16. } else { 16. }, 0.);
            }
        }
        Some((pixel, depth))
    }
    fn project(&self, local: V3) -> Option<(Vec2, f64)> {
        let p = self.relative(local);
        let clip = matrix_vector(
            self.camera.view_projection.map(|c| c.map(f64::from)),
            [p[0], p[1], p[2], 1.],
        );
        if !clip.iter().all(|v| v.is_finite()) || clip[3] <= 1e-12 {
            return None;
        }
        let depth = clip[2] / clip[3];
        if !(0. ..=1.).contains(&depth) {
            return None;
        }
        let pixel = Vec2::new(
            ((clip[0] / clip[3] + 1.) * f64::from(self.size.x) * 0.5) as f32,
            ((1. - clip[1] / clip[3]) * f64::from(self.size.y) * 0.5) as f32,
        );
        (pixel.x.is_finite() && pixel.y.is_finite()).then_some((pixel, depth))
    }
    fn unproject(&self, pixel: Vec2, depth: f64) -> Result<V3, String> {
        if !pixel.x.is_finite() || !pixel.y.is_finite() {
            return Err("参数手柄坐标不是有限值".into());
        }
        let h = matrix_vector(
            self.inverse_projection,
            [
                2. * f64::from(pixel.x) / f64::from(self.size.x) - 1.,
                1. - 2. * f64::from(pixel.y) / f64::from(self.size.y),
                depth,
                1.,
            ],
        );
        if !h.iter().all(|v| v.is_finite()) || h[3].abs() < 1e-15 {
            return Err("相机射线不可解".into());
        }
        Ok([h[0] / h[3], h[1] / h[3], h[2] / h[3]])
    }
}

/// Blender 风格曲线模态变换求解器（G/R/S/Ctrl+T/Alt+S）。
pub struct CurveModalSolver {
    geometry: ParameterGeometry,
    base_curve: Curve,
    op: CurveModalOp,
    selected: BTreeSet<CurvePointId>,
    pivot_local: V3,
    pivot_pixel: Vec2,
    start_pixel: Vec2,
    start_world_hit: V3,
    constraint: AxisConstraint,
    numeric_input: String,
}

impl CurveModalSolver {
    pub fn op(&self) -> CurveModalOp {
        self.op
    }
    pub fn constraint(&self) -> AxisConstraint {
        self.constraint
    }
    pub fn base_curve(&self) -> &Curve {
        &self.base_curve
    }
    pub fn numeric_input(&self) -> &str {
        &self.numeric_input
    }
    pub fn numeric_value(&self) -> Option<f64> {
        if self.numeric_input.is_empty()
            || self.numeric_input == "-"
            || self.numeric_input == "."
            || self.numeric_input == "-."
        {
            return None;
        }
        self.numeric_input
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    }
    pub fn push_numeric_char(&mut self, ch: char) -> bool {
        match ch {
            '-' => {
                if self.numeric_input.starts_with('-') {
                    self.numeric_input.remove(0);
                } else if self.numeric_input.len() < 16 {
                    self.numeric_input.insert(0, '-');
                }
                true
            }
            '.' => {
                if !self.numeric_input.contains('.') && self.numeric_input.len() < 16 {
                    self.numeric_input.push('.');
                    true
                } else {
                    false
                }
            }
            c if c.is_ascii_digit() => {
                if self.numeric_input.len() < 16 {
                    self.numeric_input.push(c);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
    pub fn pop_numeric_char(&mut self) -> bool {
        self.numeric_input.pop().is_some()
    }
    pub fn toggle_axis(&mut self, axis: usize) {
        self.constraint = self.constraint.toggle_axis(axis);
    }
    pub fn toggle_plane(&mut self, excluded_axis: usize) {
        self.constraint = self.constraint.toggle_plane(excluded_axis);
    }
    pub fn feedback(&self) -> String {
        if !self.numeric_input.is_empty() {
            let unit = match self.op {
                CurveModalOp::Grab => "m",
                CurveModalOp::Rotate | CurveModalOp::Tilt => "°",
                CurveModalOp::Scale | CurveModalOp::Radius => "×",
            };
            format!(
                "{}{} = {}{} · Enter 确认 · Backspace 退格 · Esc 取消",
                self.op.label(),
                self.constraint.label(),
                self.numeric_input,
                unit
            )
        } else {
            format!(
                "{}{} · 拖动或输入数值 · 左键/Enter 确认 · 右键/Esc 取消 · X/Y/Z 轴向锁定",
                self.op.label(),
                self.constraint.label()
            )
        }
    }
    /// 按 Blender 数值直输求解候选曲线（Grab=米，Rotate/Tilt=角度°，Scale/Radius=倍率）。
    pub fn solve_numeric(&self, value: f64) -> SceneComponentKind {
        let mut next = self.base_curve.clone();
        match self.op {
            CurveModalOp::Grab => {
                let mut delta = [0.0; 3];
                match self.constraint {
                    AxisConstraint::Axis(a) => delta[a] = value,
                    AxisConstraint::Plane(excluded) => {
                        delta[if excluded == 0 { 1 } else { 0 }] = value;
                    }
                    AxisConstraint::None => delta[0] = value,
                }
                next.translate_points(&self.selected, delta);
            }
            CurveModalOp::Rotate => {
                let axis = self.rotation_axis();
                next.rotate_points(&self.selected, self.pivot_local, axis, value.to_radians());
            }
            CurveModalOp::Scale => {
                let scale = match self.constraint {
                    AxisConstraint::None => [value, value, value],
                    AxisConstraint::Axis(a) => {
                        let mut v = [1.0; 3];
                        v[a] = value;
                        v
                    }
                    AxisConstraint::Plane(excluded) => {
                        let mut v = [value; 3];
                        v[excluded] = 1.0;
                        v
                    }
                };
                next.scale_points(&self.selected, self.pivot_local, scale);
            }
            CurveModalOp::Tilt => {
                next.adjust_tilt(&self.selected, value.to_radians());
            }
            CurveModalOp::Radius => {
                next.scale_radius(&self.selected, value.max(0.001));
            }
        }
        next.into_component()
    }
    pub fn solve(&self, pixel: Vec2) -> Result<SceneComponentKind, String> {
        if let Some(value) = self.numeric_value() {
            return Ok(self.solve_numeric(value));
        }
        let mut next = self.base_curve.clone();
        match self.op {
            CurveModalOp::Grab => {
                let hit = self.geometry.solve_view_plane(self.pivot_local, pixel)?;
                let world_delta = sub(hit, self.start_world_hit);
                let mut local_delta = self.geometry.inverse_linear.transform_vector(world_delta);
                match self.constraint {
                    AxisConstraint::None => {}
                    AxisConstraint::Axis(a) => {
                        for i in 0..3 {
                            if i != a {
                                local_delta[i] = 0.0;
                            }
                        }
                    }
                    AxisConstraint::Plane(excluded) => {
                        local_delta[excluded] = 0.0;
                    }
                }
                next.translate_points(&self.selected, local_delta);
            }
            CurveModalOp::Rotate => {
                let angle = self.screen_angle_delta(pixel);
                let axis = self.rotation_axis();
                next.rotate_points(&self.selected, self.pivot_local, axis, angle);
            }
            CurveModalOp::Scale => {
                let s = self.screen_scale_ratio(pixel);
                let scale = match self.constraint {
                    AxisConstraint::None => [s, s, s],
                    AxisConstraint::Axis(a) => {
                        let mut v = [1.0; 3];
                        v[a] = s;
                        v
                    }
                    AxisConstraint::Plane(excluded) => {
                        let mut v = [s; 3];
                        v[excluded] = 1.0;
                        v
                    }
                };
                next.scale_points(&self.selected, self.pivot_local, scale);
            }
            CurveModalOp::Tilt => {
                let angle = self.screen_angle_delta(pixel);
                next.adjust_tilt(&self.selected, angle);
            }
            CurveModalOp::Radius => {
                let factor = self.screen_scale_ratio(pixel).max(0.01);
                next.scale_radius(&self.selected, factor);
            }
        }
        Ok(next.into_component())
    }
    /// 绘制 Blender 风格的轴向/平面锁定辅助线与旋转/缩放枢轴连线。
    pub fn overlay_mesh(&self, cursor: Option<Vec2>) -> GizmoMesh {
        self.overlay_mesh_with_colors(cursor, &GuideColors::default())
    }

    pub(crate) fn overlay_mesh_with_colors(
        &self,
        cursor: Option<Vec2>,
        colors: &GuideColors,
    ) -> GizmoMesh {
        let mut mesh = GizmoMesh::default();
        let draw_axis = |mesh: &mut GizmoMesh, axis: usize| {
            let Some((p0, _)) = self.geometry.project(self.pivot_local) else {
                return;
            };
            let mut unit = [0.0; 3];
            unit[axis] = 0.05;
            let p1 = self
                .geometry
                .project(add(self.pivot_local, unit))
                .or_else(|| self.geometry.project(sub(self.pivot_local, unit)))
                .map(|(p, _)| p);
            let Some(p1) = p1 else {
                return;
            };
            let delta = p1 - p0;
            let len = delta.length();
            if !len.is_finite() || len < 1e-4 {
                return;
            }
            let dir = delta / len;
            let span = self.geometry.size.x.max(self.geometry.size.y) * 1.5;
            line(
                mesh,
                p0 - dir * span,
                p0 + dir * span,
                colors.axes[axis].map(|v| v * 0.85),
            );
        };
        match self.constraint {
            AxisConstraint::Axis(a) if a < 3 => draw_axis(&mut mesh, a),
            AxisConstraint::Plane(excluded) if excluded < 3 => {
                for axis in 0..3 {
                    if axis != excluded {
                        draw_axis(&mut mesh, axis);
                    }
                }
            }
            _ => {}
        }
        if matches!(
            self.op,
            CurveModalOp::Rotate
                | CurveModalOp::Scale
                | CurveModalOp::Tilt
                | CurveModalOp::Radius
        ) {
            marker(&mut mesh, self.pivot_pixel, 4.5, true, colors.hover);
            if let Some(cursor) = cursor {
                line(
                    &mut mesh,
                    self.pivot_pixel,
                    cursor,
                    colors.wire.map(|v| v * 0.6),
                );
            }
        }
        mesh
    }
    fn rotation_axis(&self) -> V3 {
        match self.constraint {
            AxisConstraint::Axis(0) => [1.0, 0.0, 0.0],
            AxisConstraint::Axis(1) => [0.0, 1.0, 0.0],
            AxisConstraint::Axis(2) => [0.0, 0.0, 1.0],
            _ => normalize(
                self.geometry
                    .inverse_linear
                    .transform_vector(self.geometry.camera.forward),
            )
            .unwrap_or([0.0, 0.0, 1.0]),
        }
    }
    fn screen_angle_delta(&self, pixel: Vec2) -> f64 {
        let a = self.start_pixel - self.pivot_pixel;
        let b = pixel - self.pivot_pixel;
        let a_angle = f64::from(a.y).atan2(f64::from(a.x));
        let b_angle = f64::from(b.y).atan2(f64::from(b.x));
        let mut delta = b_angle - a_angle;
        while delta > std::f64::consts::PI {
            delta -= std::f64::consts::TAU;
        }
        while delta < -std::f64::consts::PI {
            delta += std::f64::consts::TAU;
        }
        delta
    }
    fn screen_scale_ratio(&self, pixel: Vec2) -> f64 {
        let start_dist = f64::from((self.start_pixel - self.pivot_pixel).length()).max(16.0);
        let current_dist = f64::from((pixel - self.pivot_pixel).length());
        (current_dist / start_dist).clamp(0.01, 100.0)
    }
}

/// 一次参数手柄拖动的冻结几何、目标和起点，仅求局部候选位置。
pub struct ParameterDrag {
    geometry: ParameterGeometry,
    target: LocalHandle,
    start: V3,
}
impl ParameterDrag {
    /// 仅用于输入的像素求解器；编辑用例消费求得的局部米制位置。
    pub fn local_position(&self, pixel: Vec2) -> Result<V3, String> {
        let difference = sub(self.solve(pixel)?, self.start);
        let local_delta = self.geometry.inverse_linear.transform_vector(difference);
        let position = add(self.target.position, local_delta);
        finite(position)
            .then_some(position)
            .ok_or("参数拖动超出有限范围".into())
    }
    pub fn update(&self, pixel: Vec2) -> Result<SceneComponentKind, String> {
        candidate_at(
            &self.geometry.original,
            self.target.handle,
            self.local_position(pixel)?,
        )
    }
    fn solve(&self, pixel: Vec2) -> Result<V3, String> {
        let g = &self.geometry;
        let origin = g.unproject(pixel, 0.)?;
        let direction = normalize(sub(g.unproject(pixel, 0.5)?, origin)).ok_or("相机射线退化")?;
        let pivot = g.relative(self.target.position);
        let offset = sub(origin, pivot);
        let result = if let Some(axis) = self.target.axis {
            let axis = normalize(g.world.columns()[axis]).ok_or("尺寸轴退化")?;
            let cosine = dot(direction, axis);
            let sine2 = 1. - cosine * cosine;
            if sine2 < 0.005 {
                return Err("尺寸轴接近观察方向，请旋转视图".into());
            }
            mul(
                axis,
                (dot(offset, axis) - cosine * dot(offset, direction)) / sine2,
            )
        } else {
            return g.solve_view_plane(self.target.position, pixel);
        };
        finite(result)
            .then_some(result)
            .ok_or("参数拖动求解失败".into())
    }
}

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V3, s: f64) -> V3 {
    a.map(|v| v * s)
}
fn dot(a: V3, b: V3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
fn finite(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}
fn normalize(a: V3) -> Option<V3> {
    let n = norm(a);
    (n.is_finite() && n > 1e-15).then(|| mul(a, 1. / n))
}
fn inverse_affine_linear(value: Affine3d) -> Option<Affine3d> {
    let [a, b, c, _] = value.columns();
    let determinant = dot(a, cross(b, c));
    let scale = norm(a) * norm(b) * norm(c);
    if !scale.is_finite() || scale <= 0. || determinant.abs() / scale < 1e-8 {
        return None;
    }
    let rows = [
        mul(cross(b, c), 1. / determinant),
        mul(cross(c, a), 1. / determinant),
        mul(cross(a, b), 1. / determinant),
    ];
    let inverse = Affine3d::from_columns([
        [rows[0][0], rows[1][0], rows[2][0]],
        [rows[0][1], rows[1][1], rows[2][1]],
        [rows[0][2], rows[1][2], rows[2][2]],
        [0.; 3],
    ]);
    let max = [norm(a), norm(b), norm(c)]
        .into_iter()
        .fold(0_f64, f64::max);
    let inv_max = inverse.columns()[..3]
        .iter()
        .map(|v| norm(*v))
        .fold(0_f64, f64::max);
    (inverse.is_finite() && max * inv_max < 1e8).then_some(inverse)
}
fn matrix_vector(matrix: M4, value: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|r| (0..4).map(|c| matrix[c][r] * value[c]).sum())
}
fn inverse4(matrix: M4) -> Option<M4> {
    if !matrix.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let mut augmented = [[0.; 8]; 4];
    for row in 0..4 {
        for col in 0..4 {
            augmented[row][col] = matrix[col][row]
        }
        augmented[row][row + 4] = 1.;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|a, b| {
            augmented[*a][col]
                .abs()
                .total_cmp(&augmented[*b][col].abs())
        })?;
        augmented.swap(col, pivot);
        let divisor = augmented[col][col];
        if divisor.abs() < 1e-30 {
            return None;
        }
        for value in &mut augmented[col] {
            *value /= divisor
        }
        let pivot_row = augmented[col];
        for (row, values) in augmented.iter_mut().enumerate() {
            if row != col {
                let factor = values[col];
                for (value, pivot) in values.iter_mut().zip(pivot_row) {
                    *value -= factor * pivot;
                }
            }
        }
    }
    let inverse = std::array::from_fn(|c| std::array::from_fn(|r| augmented[r][c + 4]));
    inverse
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(inverse)
}
fn triangle(mesh: &mut GizmoMesh, points: [Vec2; 3], color: [f32; 4]) {
    mesh.vertices.extend(points.map(|p| GizmoVertex {
        position: [p.x, p.y],
        color,
    }));
}
fn marker(mesh: &mut GizmoMesh, p: Vec2, r: f32, diamond: bool, color: [f32; 4]) {
    let offsets = if diamond {
        [[0., -r], [r, 0.], [0., r], [-r, 0.]]
    } else {
        [[-r, -r], [r, -r], [r, r], [-r, r]]
    };
    let points = offsets.map(|o| p + Vec2::new(o[0], o[1]));
    triangle(mesh, [points[0], points[1], points[2]], color);
    triangle(mesh, [points[0], points[2], points[3]], color);
}
fn line(mesh: &mut GizmoMesh, a: Vec2, b: Vec2, color: [f32; 4]) {
    let delta = b - a;
    let length = delta.length();
    if !length.is_finite() || length < 1e-6 {
        return;
    }
    let normal = Vec2::new(-delta.y / length, delta.x / length) * 0.75;
    let points = [a + normal, b + normal, b - normal, a - normal];
    triangle(mesh, [points[0], points[1], points[2]], color);
    triangle(mesh, [points[0], points[2], points[3]], color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::parametric::{CurvePreset, HandleType, ParametricMeshKind};
    use cell_id::SystemIdGenerator;
    use render::three_d::{OrbitCamera, StandardView};

    fn camera(size: Vec2) -> StaticCamera {
        let mut camera = OrbitCamera::default();
        camera.set_standard_view(StandardView::Front);
        camera.camera(size).unwrap()
    }

    #[test]
    fn all_eight_meshes_expose_size_handles_and_preserve_non_size_parameters() {
        for kind in ParametricMeshKind::ALL {
            let original = kind.default_mesh().into_component();
            let handles = local_handles(&original);
            assert!(!handles.is_empty(), "{kind:?}");
            for h in handles {
                let ParameterHandle::Dimension(dimension) = h.handle else {
                    unreachable!()
                };
                let mut position = h.position;
                position[h.axis.unwrap()] += 0.125;
                let candidate = candidate_at(&original, h.handle, position).unwrap();
                let before = dimension_value(&original, dimension).unwrap();
                let after = dimension_value(&candidate, dimension).unwrap();
                assert_eq!(after, before + h.factor * 0.125);
                assert_eq!(
                    cell_3d::parametric::ParametricMesh::from_component(&candidate)
                        .unwrap()
                        .kind(),
                    kind
                );
                assert_eq!(
                    cell_3d::parametric::ParametricMesh::from_component(&candidate)
                        .unwrap()
                        .surface(),
                    cell_3d::parametric::ParametricMesh::from_component(&original)
                        .unwrap()
                        .surface()
                );
            }
        }
    }

    #[test]
    fn hundred_updates_only_change_candidate_confirm_yields_once_and_cancel_yields_nothing() {
        let original = ParametricMeshKind::Plane.default_mesh().into_component();
        let saved = original.clone();
        let handle = ParameterHandle::Dimension(Dimension::Length);
        let mut draft = ParameterDraft::default();
        assert!(
            draft
                .apply(&original, ParameterIntent::Begin(handle))
                .unwrap()
                .is_none()
        );
        for i in 1..=100 {
            assert!(
                draft
                    .apply(
                        &original,
                        ParameterIntent::UpdateLocalPosition([1. + f64::from(i) * 0.01, 0., 0.])
                    )
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(original, saved);
        assert_eq!(
            dimension_value(draft.candidate().unwrap(), Dimension::Length),
            Some(4.)
        );
        assert!(
            draft
                .apply(&original, ParameterIntent::Confirm)
                .unwrap()
                .is_some()
        );
        assert!(
            draft
                .apply(&original, ParameterIntent::Confirm)
                .unwrap()
                .is_none()
        );
        draft
            .apply(&original, ParameterIntent::Begin(handle))
            .unwrap();
        draft
            .apply(
                &original,
                ParameterIntent::UpdateLocalPosition([2., 0., 0.]),
            )
            .unwrap();
        draft.apply(&original, ParameterIntent::Cancel).unwrap();
        assert!(draft.candidate().is_none());
        assert!(
            draft
                .apply(&original, ParameterIntent::Confirm)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn bezier_anchor_moves_handles_together_and_aligned_tangent_keeps_collinearity() {
        let mut original = CurvePreset::BezierCurve
            .default_curve(&mut SystemIdGenerator)
            .into_component();
        let SceneComponentKind::Curve(curve) = &mut original else {
            unreachable!()
        };
        let point = curve.splines[0].bezier_points[0].clone();
        assert_eq!(point.handle_left_type, HandleType::Aligned);
        assert_eq!(point.handle_right_type, HandleType::Aligned);

        let translated = add(point.co, [0., 1., 0.]);
        let candidate = candidate_at(
            &original,
            ParameterHandle::BezierAnchor(point.id),
            translated,
        )
        .unwrap();
        let SceneComponentKind::Curve(next) = candidate else {
            unreachable!()
        };
        let moved = &next.splines[0].bezier_points[0];
        assert_eq!(moved.id, point.id);
        assert_eq!(moved.co, translated);
        assert!(norm(sub(moved.handle_left, add(point.handle_left, [0., 1., 0.]))) < 1e-12);
        assert!(norm(sub(moved.handle_right, add(point.handle_right, [0., 1., 0.]))) < 1e-12);

        let new_right = add(point.co, [0., 1., 2.]);
        let candidate = candidate_at(
            &original,
            ParameterHandle::BezierTangent(point.id, HandleSide::Right),
            new_right,
        )
        .unwrap();
        let SceneComponentKind::Curve(next) = candidate else {
            unreachable!()
        };
        let updated = &next.splines[0].bezier_points[0];
        assert!(norm(sub(updated.handle_right, new_right)) < 1e-12);
        let right_dir = normalize(sub(updated.handle_right, updated.co)).unwrap();
        let left_dir = normalize(sub(updated.handle_left, updated.co)).unwrap();
        assert!((dot(right_dir, left_dir) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn nurbs_and_path_edits_preserve_ids_weights_and_cyclic_flags() {
        for preset in [CurvePreset::NurbsCircle, CurvePreset::Path] {
            let original = preset
                .default_curve(&mut SystemIdGenerator)
                .into_component();
            let SceneComponentKind::Curve(curve) = &original else {
                unreachable!()
            };
            let first = curve.splines[0].points[0].clone();
            let cyclic = curve.splines[0].use_cyclic_u;
            let candidate = candidate_at(
                &original,
                ParameterHandle::NurbsPoint(first.id),
                [1.5, 0.5, 0.],
            )
            .unwrap();
            let SceneComponentKind::Curve(next) = candidate else {
                unreachable!()
            };
            assert_eq!(next.splines[0].use_cyclic_u, cyclic);
            assert_eq!(next.splines[0].points[0].id, first.id);
            assert_eq!(next.splines[0].points[0].co[3], first.co[3]);
            assert_eq!(
                [
                    next.splines[0].points[0].co[0],
                    next.splines[0].points[0].co[1],
                    next.splines[0].points[0].co[2],
                ],
                [1.5, 0.5, 0.]
            );
        }
    }

    #[test]
    fn projected_drag_respects_negative_nonuniform_affine_scale() {
        let original = ParametricMeshKind::Cube.default_mesh().into_component();
        let size = Vec2::new(800., 600.);
        let world =
            Affine3d::from_scale_rotation_translation([-2., 3., 0.5], [0., 0., 0., 1.], [0.; 3]);
        let geometry = ParameterGeometry::new(&original, world, camera(size), size).unwrap();
        let handle = ParameterHandle::Dimension(Dimension::Length);
        let start = geometry.handle_pixel(handle).unwrap();
        assert_eq!(geometry.hit(start), Some(handle));
        let destination = geometry.project([1.5, 0., 0.]).unwrap().0;
        let solver = geometry.begin(handle, start).unwrap();
        let candidate = solver.update(destination).unwrap();
        assert!((dimension_value(&candidate, Dimension::Length).unwrap() - 3.).abs() < 1e-5);
        assert_eq!(geometry.original, original);
        assert!(
            !geometry
                .mesh(Some(&candidate), None, Some(handle))
                .vertices
                .is_empty()
        );
    }

    #[test]
    fn degenerate_transforms_and_invalid_dimensions_fail_without_replacing_draft() {
        let original = ParametricMeshKind::Torus.default_mesh().into_component();
        let size = Vec2::new(800., 600.);
        assert!(
            ParameterGeometry::new(
                &original,
                Affine3d::from_scale_rotation_translation([0., 1., 1.], [0., 0., 0., 1.], [0.; 3]),
                camera(size),
                size
            )
            .is_err()
        );
        let mut draft = ParameterDraft::default();
        draft
            .apply(
                &original,
                ParameterIntent::Begin(ParameterHandle::Dimension(Dimension::MinorRadius)),
            )
            .unwrap();
        draft
            .apply(
                &original,
                ParameterIntent::UpdateLocalPosition([1., 0.3, 0.]),
            )
            .unwrap();
        let usable = draft.candidate().cloned();
        assert!(
            draft
                .apply(
                    &original,
                    ParameterIntent::UpdateLocalPosition([1., 1., 0.])
                )
                .is_err()
        );
        assert_eq!(draft.candidate(), usable.as_ref());
        assert!(
            candidate_at(
                &original,
                ParameterHandle::Dimension(Dimension::MinorRadius),
                [1., f64::NAN, 0.]
            )
            .is_err()
        );
    }

    #[test]
    fn zero_bezier_tangents_remain_selectable_separately_from_anchor() {
        let mut original = CurvePreset::BezierCurve
            .default_curve(&mut SystemIdGenerator)
            .into_component();
        let SceneComponentKind::Curve(curve) = &mut original else {
            unreachable!()
        };
        let p0 = &mut curve.splines[0].bezier_points[0];
        let id = p0.id;
        p0.handle_left = p0.co;
        p0.handle_right = p0.co;
        let size = Vec2::new(800., 600.);
        let geometry = ParameterGeometry::new(&original, Affine3d::IDENTITY, camera(size), size)
            .unwrap()
            .with_curve_controls(true);
        for handle in [
            ParameterHandle::BezierAnchor(id),
            ParameterHandle::BezierTangent(id, HandleSide::Left),
            ParameterHandle::BezierTangent(id, HandleSide::Right),
        ] {
            let pixel = geometry.handle_pixel(handle).unwrap();
            assert_eq!(geometry.hit(pixel), Some(handle));
        }
    }

    #[test]
    fn stale_control_point_identity_is_rejected_even_for_an_equal_position() {
        let first = CurvePreset::NurbsCurve
            .default_curve(&mut SystemIdGenerator)
            .into_component();
        let second = CurvePreset::NurbsCurve
            .default_curve(&mut SystemIdGenerator)
            .into_component();
        let stale = local_handles(&first)[0].handle;
        assert!(candidate_at(&second, stale, [-1., 0., 0.]).is_err());
        let mut draft = ParameterDraft::default();
        assert!(draft.apply(&second, ParameterIntent::Begin(stale)).is_err());
        assert!(draft.candidate().is_none());
        assert!(draft.active_handle().is_none());
    }

    #[test]
    fn object_mode_hides_all_five_curve_presets_control_handles_until_edit_mode() {
        let size = Vec2::new(800., 600.);
        for preset in CurvePreset::ALL {
            let original = preset
                .default_curve(&mut SystemIdGenerator)
                .into_component();
            let handle = local_handles(&original)[0].handle;
            let object =
                ParameterGeometry::new(&original, Affine3d::IDENTITY, camera(size), size).unwrap();
            assert!(object.supports_curve_controls());
            assert!(object.handles().is_empty());
            assert!(object.handle_pixel(handle).is_none());
            assert!(object.mesh(None, None, None).vertices.is_empty());
            let edit = object.clone().with_curve_controls(true);
            let point = edit.handle_pixel(handle).unwrap();
            assert!(edit.hit(point).is_some());
            assert!(!edit.mesh(None, None, None).vertices.is_empty());
            assert!(edit.with_curve_controls(false).hit(point).is_none());
            assert_eq!(object.original, original);
        }
        let mesh = ParametricMeshKind::Cube.default_mesh().into_component();
        let geometry =
            ParameterGeometry::new(&mesh, Affine3d::IDENTITY, camera(size), size).unwrap();
        assert!(!geometry.handles().is_empty());
    }

    #[test]
    fn curve_modal_grab_with_axis_lock_moves_only_selected_axis() {
        let curve = CurvePreset::Path.default_curve(&mut SystemIdGenerator);
        let original = curve.clone().into_component();
        let p0 = curve.splines[0].points[0].id;
        let selected: BTreeSet<_> = [p0].into_iter().collect();
        let size = Vec2::new(800., 600.);
        let geometry = ParameterGeometry::new(&original, Affine3d::IDENTITY, camera(size), size)
            .unwrap()
            .with_curve_controls(true);
        let start = geometry
            .handle_pixel(ParameterHandle::NurbsPoint(p0))
            .unwrap();
        let mut solver = geometry
            .begin_curve_modal(curve.clone(), CurveModalOp::Grab, selected, start)
            .unwrap();
        solver.toggle_axis(0);
        let candidate = solver.solve(start + Vec2::new(40., -30.)).unwrap();
        let SceneComponentKind::Curve(moved) = candidate else {
            unreachable!()
        };
        assert!((moved.splines[0].points[0].co[0] - curve.splines[0].points[0].co[0]).abs() > 0.05);
        assert!((moved.splines[0].points[0].co[1] - curve.splines[0].points[0].co[1]).abs() < 1e-6);
        assert!((moved.splines[0].points[0].co[2] - curve.splines[0].points[0].co[2]).abs() < 1e-6);
        for palette in [
            render::three_d::ViewportPalette::dark(),
            render::three_d::ViewportPalette::light(),
        ] {
            let colors = GuideColors::from(palette);
            let mesh = solver.overlay_mesh_with_colors(Some(start + Vec2::new(40., -30.)), &colors);
            assert!(!mesh.vertices.is_empty());
            for vertex in mesh.vertices {
                assert_eq!(vertex.color, colors.axes[0].map(|v| v * 0.85));
                assert!(
                    vertex.color[..3]
                        .iter()
                        .all(|v| (0. ..=vertex.color[3]).contains(v))
                );
            }
        }
    }

    #[test]
    fn curve_modal_numeric_input_supports_grab_rotate_scale_and_negation() {
        let curve = CurvePreset::Path.default_curve(&mut SystemIdGenerator);
        let original = curve.clone().into_component();
        let all: BTreeSet<_> = curve.point_ids().into_iter().collect();
        let p0 = curve.splines[0].points[0].id;
        let size = Vec2::new(800., 600.);
        let geometry = ParameterGeometry::new(&original, Affine3d::IDENTITY, camera(size), size)
            .unwrap()
            .with_curve_controls(true);
        let start = geometry
            .handle_pixel(ParameterHandle::NurbsPoint(p0))
            .unwrap();

        // G X 2.5 -> - -> Backspace -> exact -2.0 on X
        let mut grab = geometry
            .begin_curve_modal(curve.clone(), CurveModalOp::Grab, all.clone(), start)
            .unwrap();
        grab.toggle_axis(0);
        for ch in ['2', '.', '5', '-'] {
            assert!(grab.push_numeric_char(ch));
        }
        assert_eq!(grab.numeric_input(), "-2.5");
        assert_eq!(grab.numeric_value(), Some(-2.5));
        assert!(grab.feedback().contains("-2.5m"));
        let SceneComponentKind::Curve(moved) = grab.solve(start).unwrap() else {
            unreachable!()
        };
        assert!((moved.splines[0].points[0].co[0] - (curve.splines[0].points[0].co[0] - 2.5)).abs() < 1e-9);
        assert!((moved.splines[0].points[0].co[1] - curve.splines[0].points[0].co[1]).abs() < 1e-9);
        assert!(grab.pop_numeric_char());
        assert_eq!(grab.numeric_input(), "-2.");
        assert_eq!(grab.numeric_value(), Some(-2.0));

        // R Z 90 -> rotates around Z by 90°
        let mut rot = geometry
            .begin_curve_modal(curve.clone(), CurveModalOp::Rotate, all.clone(), start)
            .unwrap();
        rot.toggle_axis(2);
        for ch in ['9', '0'] {
            assert!(rot.push_numeric_char(ch));
        }
        let SceneComponentKind::Curve(rotated) = rot.solve(start).unwrap() else {
            unreachable!()
        };
        // Path starts at [-2, 0, 0]; rotating +90° around Z around pivot [0,0,0] moves it to [0, -2, 0] or [0, 2, 0]
        assert!(rotated.splines[0].points[0].co[0].abs() < 1e-6);
        assert!((rotated.splines[0].points[0].co[1].abs() - 2.0).abs() < 1e-6);
        assert!(!rot.overlay_mesh(Some(start + Vec2::new(20., 20.))).vertices.is_empty());

        // S 2 -> doubles distance from pivot
        let mut scale = geometry
            .begin_curve_modal(curve.clone(), CurveModalOp::Scale, all, start)
            .unwrap();
        assert!(scale.push_numeric_char('2'));
        let SceneComponentKind::Curve(scaled) = scale.solve(start).unwrap() else {
            unreachable!()
        };
        assert!((scaled.splines[0].points[0].co[0] - curve.splines[0].points[0].co[0] * 2.0).abs() < 1e-9);
    }
}
