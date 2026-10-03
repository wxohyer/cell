//! Disposable parameter handles. The frozen solver returns candidates; it owns no author state.
//! The input adapter resolves a hit and a local position before sending an editor intent.
use cell_3d::{
    document::SceneComponentKind,
    parametric::{BezierShape, CurvePointId, HandleSide, NurbsShape},
};
use math::{Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, GizmoVertex, StaticCamera};

type V3 = [f64; 3];
type M4 = [[f64; 4]; 4];
const MIN_SIZE: f64 = 0.0001;
const MAX_SIZE: f64 = 100_000.;
const HIT_RADIUS: f32 = 9.;
const COLOR: [f32; 4] = [0.94, 0.69, 0.23, 1.];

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
            Self::NurbsPoint(_) => "NURBS 控制点",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LocalHandle {
    pub handle: ParameterHandle,
    pub position: V3,
    /// NURBS weight belongs to the point; it is included in feedback, never an anonymous index.
    pub weight: Option<f64>,
    axis: Option<usize>,
    factor: f64,
}

/// Bounded handles from the actual author component. Circle templates expose only their radius.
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
            // Keep the height handle separate from a zero-radius apex handle.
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
        SceneComponentKind::BezierCurve(v) => match &v.shape {
            BezierShape::Circle { radius } => dimension(Radius, [*radius, 0., 0.], 0, 1.),
            BezierShape::Free { points, .. } => {
                for p in points.iter().take(cell_3d::parametric::MAX_CURVE_POINTS) {
                    for (handle, position) in [
                        (ParameterHandle::BezierAnchor(p.id), p.position),
                        (
                            ParameterHandle::BezierTangent(p.id, HandleSide::Left),
                            add(p.position, p.handle_left),
                        ),
                        (
                            ParameterHandle::BezierTangent(p.id, HandleSide::Right),
                            add(p.position, p.handle_right),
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
        },
        SceneComponentKind::NurbsCurve(v) => match &v.shape {
            NurbsShape::Circle { radius } => dimension(Radius, [*radius, 0., 0.], 0, 1.),
            NurbsShape::Free { points, .. } => {
                for p in points.iter().take(cell_3d::parametric::MAX_CURVE_POINTS) {
                    result.push(LocalHandle {
                        handle: ParameterHandle::NurbsPoint(p.id),
                        position: p.position,
                        weight: Some(p.weight),
                        axis: None,
                        factor: 1.,
                    });
                }
            }
        },
        _ => {}
    }
    result
}

fn supports_curve_controls(kind: &SceneComponentKind) -> bool {
    matches!(
        kind,
        SceneComponentKind::BezierCurve(cell_3d::parametric::BezierCurve {
            shape: BezierShape::Free { .. },
            ..
        }) | SceneComponentKind::NurbsCurve(cell_3d::parametric::NurbsCurve {
            shape: NurbsShape::Free { .. },
            ..
        })
    )
}
fn visible_handles(kind: &SceneComponentKind, controls: bool) -> Vec<LocalHandle> {
    local_handles(kind)
        .into_iter()
        .filter(|handle| controls || handle.handle.point_id().is_none())
        .collect()
}

/// A device-independent edit, carrying a stable target and a position in local metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParameterIntent {
    Begin(ParameterHandle),
    UpdateLocalPosition(V3),
    Confirm,
    Cancel,
}

/// Candidate-only editor use case. The caller retains the Project/author revision lease.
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

/// Pure candidate solver. It preserves component identity, surface and point identities.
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
            let SceneComponentKind::BezierCurve(curve) = &mut candidate else {
                return Err("曲线类型不匹配".into());
            };
            let BezierShape::Free { points, .. } = &mut curve.shape else {
                return Err("圆模板需先转为可编辑控制点".into());
            };
            let point = points
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("控制点身份已失效")?;
            match handle {
                ParameterHandle::BezierAnchor(_) => point.position = position,
                ParameterHandle::BezierTangent(_, side) => point
                    .set_handle(side, sub(position, point.position))
                    .map_err(|e| e.to_string())?,
                _ => unreachable!(),
            }
        }
        ParameterHandle::NurbsPoint(id) => {
            let SceneComponentKind::NurbsCurve(curve) = &mut candidate else {
                return Err("曲线类型不匹配".into());
            };
            let NurbsShape::Free { points, .. } = &mut curve.shape else {
                return Err("圆模板需先转为可编辑控制点".into());
            };
            points
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("控制点身份已失效")?
                .position = position;
        }
    }
    if let SceneComponentKind::TorusMesh(v) = &candidate {
        if v.major_radius <= v.minor_radius {
            return Err("主半径必须大于管半径".into());
        }
    }
    if let SceneComponentKind::ConeMesh(v) = &candidate {
        if v.bottom_radius < MIN_SIZE && v.top_radius < MIN_SIZE {
            return Err("锥体至少一个半径必须为正".into());
        }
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
        (SceneComponentKind::BezierCurve(v), Radius) => match v.shape {
            BezierShape::Circle { radius } => radius,
            _ => return None,
        },
        (SceneComponentKind::NurbsCurve(v), Radius) => match v.shape {
            NurbsShape::Circle { radius } => radius,
            _ => return None,
        },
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
        (SceneComponentKind::BezierCurve(v), Radius) => match &mut v.shape {
            BezierShape::Circle { radius } => *radius = value,
            _ => return Err("圆模板参数已失效".into()),
        },
        (SceneComponentKind::NurbsCurve(v), Radius) => match &mut v.shape {
            NurbsShape::Circle { radius } => *radius = value,
            _ => return Err("圆模板参数已失效".into()),
        },
        _ => return Err("尺寸不属于当前组件".into()),
    }
    Ok(())
}

#[derive(Clone)]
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
    /// Pure view configuration. It neither changes the component nor allocates point identities.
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
    /// Draw only edit helpers. Runtime Line/Tube output is generated in the domain pipeline.
    pub fn mesh(
        &self,
        candidate: Option<&SceneComponentKind>,
        hover: Option<ParameterHandle>,
        active: Option<ParameterHandle>,
    ) -> GizmoMesh {
        let component = candidate.unwrap_or(&self.original);
        let mut mesh = GizmoMesh::default();
        let handles = visible_handles(component, self.curve_controls);
        if self.curve_controls {
            if let SceneComponentKind::BezierCurve(curve) = component {
                if let BezierShape::Free { points, .. } = &curve.shape {
                    for point in points.iter().take(cell_3d::parametric::MAX_CURVE_POINTS) {
                        for offset in [point.handle_left, point.handle_right] {
                            self.local_line(
                                &mut mesh,
                                point.position,
                                add(point.position, offset),
                                [0.50, 0.36, 0.11, 0.6],
                            );
                        }
                    }
                }
            }
            if let SceneComponentKind::NurbsCurve(curve) = component {
                if let NurbsShape::Free {
                    points,
                    control_sequence,
                    ..
                } = &curve.shape
                {
                    for pair in control_sequence
                        .windows(2)
                        .take(cell_3d::parametric::MAX_CURVE_POINTS)
                    {
                        if let Some((a, b)) = points
                            .iter()
                            .find(|p| p.id == pair[0])
                            .zip(points.iter().find(|p| p.id == pair[1]))
                        {
                            self.local_line(
                                &mut mesh,
                                a.position,
                                b.position,
                                [0.50, 0.36, 0.11, 0.6],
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
            let color = if active == Some(h.handle) || hover == Some(h.handle) {
                [1., 0.91, 0.64, 1.]
            } else {
                COLOR
            };
            if let Some(axis) = h.axis {
                let mut start = h.position;
                start[axis] = 0.;
                self.local_line(&mut mesh, start, h.position, [0.70, 0.51, 0.16, 0.8]);
            }
            let radius = if matches!(h.handle, ParameterHandle::BezierTangent(..)) {
                4.
            } else {
                // Bounded visual weight indication; the actual weight is never changed by selection.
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
    fn local_line(&self, mesh: &mut GizmoMesh, a: V3, b: V3, color: [f32; 4]) {
        if let Some((a, b)) = self.project(a).zip(self.project(b)) {
            line(mesh, a.0, b.0, color);
        }
    }
    fn relative(&self, local: V3) -> V3 {
        // Rebase translation before adding small local lengths; large world origins stay precise.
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
                // An unsolvable dimension cannot hide the TRS centre or claim navigation.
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
                // A zero tangent stays selectable without inventing a world-space tangent direction.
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

pub struct ParameterDrag {
    geometry: ParameterGeometry,
    target: LocalHandle,
    start: V3,
}
impl ParameterDrag {
    /// Input-only pixel solver. Editor use cases consume the resulting local metre position.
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
            let normal = normalize(g.camera.forward).ok_or("观察方向退化")?;
            let denominator = dot(normal, direction);
            if denominator.abs() < 0.07 {
                return Err("控制点编辑平面接近平行观察方向".into());
            }
            let t = -dot(offset, normal) / denominator;
            if t < 0. {
                return Err("控制点编辑平面位于相机后方".into());
            }
            add(offset, mul(direction, t))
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
        for row in 0..4 {
            if row != col {
                let factor = augmented[row][col];
                for i in 0..8 {
                    augmented[row][i] -= factor * augmented[col][i]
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
    use cell_3d::parametric::{BezierHandleMode, CurvePreset, ParametricMeshKind};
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
    fn bezier_anchor_moves_offsets_together_and_mirrored_tangent_uses_domain_solver() {
        let mut original = CurvePreset::BezierCurve
            .default_curve(&mut SystemIdGenerator)
            .into_component();
        let SceneComponentKind::BezierCurve(curve) = &mut original else {
            unreachable!()
        };
        let BezierShape::Free { points, .. } = &mut curve.shape else {
            unreachable!()
        };
        points[0]
            .set_handle_mode(BezierHandleMode::Mirrored, HandleSide::Right)
            .unwrap();
        let point = points[0].clone();
        let translated = add(point.position, [0., 1., 0.]);
        let candidate = candidate_at(
            &original,
            ParameterHandle::BezierAnchor(point.id),
            translated,
        )
        .unwrap();
        let SceneComponentKind::BezierCurve(curve) = candidate else {
            unreachable!()
        };
        let BezierShape::Free { points, .. } = curve.shape else {
            unreachable!()
        };
        assert_eq!(points[0].id, point.id);
        assert_eq!(points[0].position, translated);
        assert_eq!(points[0].handle_left, point.handle_left);
        assert_eq!(points[0].handle_right, point.handle_right);
        let candidate = candidate_at(
            &original,
            ParameterHandle::BezierTangent(point.id, HandleSide::Right),
            add(point.position, [0., 1., 2.]),
        )
        .unwrap();
        let SceneComponentKind::BezierCurve(curve) = candidate else {
            unreachable!()
        };
        let BezierShape::Free { points, .. } = curve.shape else {
            unreachable!()
        };
        assert_eq!(points[0].handle_right, [0., 1., 2.]);
        assert_eq!(points[0].handle_left, [0., -1., -2.]);
    }
    #[test]
    fn nurbs_edit_preserves_ids_weights_knots_and_shared_closed_endpoint() {
        let original = CurvePreset::NurbsCircle
            .default_curve(&mut SystemIdGenerator)
            .make_editable(&mut SystemIdGenerator)
            .unwrap()
            .into_component();
        let SceneComponentKind::NurbsCurve(curve) = &original else {
            unreachable!()
        };
        let NurbsShape::Free {
            points,
            control_sequence,
            knots,
            ..
        } = &curve.shape
        else {
            unreachable!()
        };
        let first = points[0].clone();
        assert_eq!(control_sequence.first(), control_sequence.last());
        let candidate = candidate_at(
            &original,
            ParameterHandle::NurbsPoint(first.id),
            [1.5, 0.5, 0.],
        )
        .unwrap();
        let SceneComponentKind::NurbsCurve(next) = candidate else {
            unreachable!()
        };
        let NurbsShape::Free {
            points: next_points,
            control_sequence: next_sequence,
            knots: next_knots,
            ..
        } = next.shape
        else {
            unreachable!()
        };
        assert_eq!(next_sequence, *control_sequence);
        assert_eq!(next_knots, *knots);
        assert_eq!(next_points[0].id, first.id);
        assert_eq!(next_points[0].weight, first.weight);
        assert_eq!(next_points[0].position, [1.5, 0.5, 0.]);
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
        let SceneComponentKind::BezierCurve(curve) = &mut original else {
            unreachable!()
        };
        let BezierShape::Free { points, .. } = &mut curve.shape else {
            unreachable!()
        };
        let id = points[0].id;
        points[0].handle_left = [0.; 3];
        points[0].handle_right = [0.; 3];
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
    fn object_mode_hides_free_curve_control_handles_but_preserves_mesh_and_circle_sizes() {
        let size = Vec2::new(800., 600.);
        for preset in [CurvePreset::BezierCurve, CurvePreset::NurbsCurve] {
            let original = preset
                .default_curve(&mut SystemIdGenerator)
                .into_component();
            let handle = local_handles(&original)[0].handle;
            let object =
                ParameterGeometry::new(&original, Affine3d::IDENTITY, camera(size), size).unwrap();
            assert!(object.handles().is_empty());
            assert!(object.handle_pixel(handle).is_none());
            assert!(object.mesh(None, None, None).vertices.is_empty());
            let edit = object.clone().with_curve_controls(true);
            let point = edit.handle_pixel(handle).unwrap();
            assert_eq!(edit.hit(point), Some(handle));
            assert!(!edit.mesh(None, None, None).vertices.is_empty());
            assert!(edit.with_curve_controls(false).hit(point).is_none());
            assert_eq!(object.original, original);
        }
        let mesh = ParametricMeshKind::Cube.default_mesh().into_component();
        let geometry =
            ParameterGeometry::new(&mesh, Affine3d::IDENTITY, camera(size), size).unwrap();
        assert!(!geometry.handles().is_empty());
        for preset in [CurvePreset::BezierCircle, CurvePreset::NurbsCircle] {
            let curve = preset
                .default_curve(&mut SystemIdGenerator)
                .into_component();
            let geometry =
                ParameterGeometry::new(&curve, Affine3d::IDENTITY, camera(size), size).unwrap();
            assert_eq!(geometry.handles().len(), 1);
            assert!(!geometry.supports_curve_controls());
            assert!(
                geometry
                    .handle_pixel(ParameterHandle::Dimension(Dimension::Radius))
                    .is_some()
            );
        }
    }
}
