//! Scene-local manipulation math. This module owns no author state, controller, or UI widget.
//! Rays and pivots stay camera-relative in f64; author changes are local TRS operations.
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
pub(crate) enum Tool {
    #[default]
    Move,
    Rotate,
    Scale,
    Universal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    Axis(usize),
    Plane(usize, usize),
    RotateAxis(usize),
    ScaleAxis(usize),
    ScaleUniform,
}
impl Handle {
    pub(crate) fn label(self) -> &'static str {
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
// At less than ~4 degrees from the view ray, tiny pointer changes are too unstable.
const MIN_AXIS_SIN2: f64 = 0.005;
const MIN_PLANE_COS: f64 = 0.07;
const PLANES: [(usize, usize); 3] = [(0, 1), (0, 2), (1, 2)];
const RING_SEGMENTS: usize = 96;
const MIN_SCALE_ABS: f64 = 1e-4;
const MAX_SCALE_FACTOR: f64 = 1e6;

#[derive(Clone, Debug)]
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
    /// Unnormalized parent × local-rotation basis: rings preserve the parent's affine shape.
    basis: [V3; 3],
    forward: V3,
    relative_draws: Arc<OnceLock<Result<BTreeMap<DrawIdentity, Affine3d>, String>>>,
}

impl Geometry {
    pub(crate) fn new(
        snapshot: &SceneResourceSnapshot,
        entity: SceneEntityId,
        camera: StaticCamera,
        size: Vec2,
    ) -> Result<Self, String> {
        let selected = snapshot.scene.entities.get(&entity).ok_or("实体不存在")?;
        // The formal Scene lookup accepts author entities and Prefab placement roots. Expanded
        // Prefab nodes use ProjectedEntityId::Prefab and never reach this author-ID entry point.
        let original = *snapshot.scene.transform(entity).ok_or("实体缺少变换")?;
        original.validate().map_err(|e| e.to_string())?;
        let parent = ancestor_world(&snapshot.scene, selected.parent)?;
        let inverse_parent = inverse_linear(parent).ok_or("父变换不可逆或接近奇异")?;
        let rotation =
            Affine3d::from_scale_rotation_translation([1.; 3], original.rotation, [0.; 3]);
        let basis = (parent * rotation).columns();
        let mut axes = [[0.; 3]; 3];
        for i in 0..3 {
            axes[i] = normalize(basis[i]).ok_or("局部轴不是有效方向")?;
        }
        let projection = Projection::new(camera, size)?;
        let pivot = sub(parent.transform_point(original.translation), camera.origin);
        let (pixel, depth) = projection.project(pivot).ok_or("实体原点在可用视锥外")?;
        let step = projection.unproject(Vec2::new(pixel.x, pixel.y + AXIS_PIXELS as f32), depth)?;
        let length = norm(sub(step, pivot));
        if !length.is_finite() || length <= 1e-12 {
            return Err("视口尺度不可解".into());
        }
        Ok(Self {
            entity,
            original,
            parent,
            inverse_parent,
            projection,
            pivot,
            axes,
            length,
            tool: Tool::Move,
            basis: [basis[0], basis[1], basis[2]],
            forward: camera.forward,
            relative_draws: Arc::new(OnceLock::new()),
        })
    }

    pub(crate) fn with_tool(mut self, tool: Tool) -> Self {
        self.tool = tool;
        self
    }

    /// The presented geometry follows the draft; the solver retains its frozen author basis.
    pub(crate) fn with_transform(&self, transform: SceneTransform) -> Result<Self, String> {
        transform.validate().map_err(|e| e.to_string())?;
        let delta = self.translation_delta(transform)?;
        let mut result = self.clone();
        result.pivot = add(self.pivot, delta);
        let rotation =
            Affine3d::from_scale_rotation_translation([1.; 3], transform.rotation, [0.; 3]);
        let basis = (self.parent * rotation).columns();
        for (axis, vector) in basis[..3].iter().enumerate() {
            result.basis[axis] = *vector;
            result.axes[axis] = normalize(*vector).ok_or("草稿局部轴不可解")?;
        }
        if let Some((pixel, depth)) = self.projection.project(result.pivot) {
            let step = self
                .projection
                .unproject(Vec2::new(pixel.x, pixel.y + AXIS_PIXELS as f32), depth)?;
            let length = norm(sub(step, result.pivot));
            if length.is_finite() && length > 1e-12 {
                result.length = length;
            }
        }
        Ok(result)
    }

    /// Arbitration is stable: uniform center, scale endpoints, move planes, move shafts, rings.
    /// Universal scale shafts are visual only so they do not steal the move shaft's hit region.
    pub(crate) fn hit(&self, point: Vec2) -> Option<Handle> {
        if !finite_pixel(point) {
            return None;
        }
        let start = self.projection.project(self.pivot)?.0;
        if matches!(self.tool, Tool::Scale | Tool::Universal) {
            if (point.x - start.x).abs() <= 8. && (point.y - start.y).abs() <= 8. {
                return Some(Handle::ScaleUniform);
            }
            let mut nearest = None;
            let mut distance = HIT_PIXELS;
            for axis in 0..3 {
                let Some(end) = self.scale_pixel(axis) else {
                    continue;
                };
                if pixel_distance(start, end) < 14. {
                    continue;
                }
                let d = if self.tool == Tool::Scale {
                    segment_distance(point, start, end)
                } else {
                    pixel_distance(point, end)
                };
                if d < distance {
                    nearest = Some(Handle::ScaleAxis(axis));
                    distance = d;
                }
            }
            if nearest.is_some() {
                return nearest;
            }
        }
        if matches!(self.tool, Tool::Move | Tool::Universal) {
            for (a, b) in PLANES {
                if let Some(p) = self.plane_pixels(a, b)
                    && (inside_triangle(point, p[0], p[1], p[2])
                        || inside_triangle(point, p[0], p[2], p[3]))
                {
                    return Some(Handle::Plane(a, b));
                }
            }
            let mut nearest = None;
            let mut distance = HIT_PIXELS;
            for axis in 0..3 {
                let Some(end) = self.axis_pixel(axis) else {
                    continue;
                };
                if pixel_distance(start, end) < 12. {
                    continue;
                }
                let d = segment_distance(point, start, end);
                if d < distance {
                    distance = d;
                    nearest = Some(Handle::Axis(axis));
                }
            }
            if nearest.is_some() {
                return nearest;
            }
        }
        if matches!(self.tool, Tool::Rotate | Tool::Universal) {
            let mut nearest = None;
            let mut distance = HIT_PIXELS;
            for axis in 0..3 {
                for segment in self.ring_segments(axis) {
                    let d = segment_distance(point, segment.0, segment.1);
                    if d < distance {
                        distance = d;
                        nearest = Some(Handle::RotateAxis(axis));
                    }
                }
            }
            return nearest;
        }
        None
    }

    pub(crate) fn begin(&self, handle: Handle, point: Vec2) -> Result<TransformDrag, String> {
        if !self.allows(handle) {
            return Err("当前工具不支持该手柄".into());
        }
        let ray = self.projection.ray(point)?;
        let operation = match handle {
            Handle::Axis(axis) => {
                let constraint = Constraint::Axis(self.axes[axis]);
                let start = constraint.solve(ray, self.pivot)?;
                DragOperation::Translate { constraint, start }
            }
            Handle::Plane(a, b) => {
                let constraint = Constraint::Plane(
                    normalize(cross(self.axes[a], self.axes[b])).ok_or("局部平面接近退化")?,
                );
                let start = constraint.solve(ray, self.pivot)?;
                DragOperation::Translate { constraint, start }
            }
            Handle::RotateAxis(axis) => {
                let (a, b) = ring_axes(axis);
                let normal =
                    normalize(cross(self.basis[a], self.basis[b])).ok_or("旋转平面接近退化")?;
                let inverse_rotation = rotation_inverse(self.original.rotation)?;
                let author_inverse = inverse_rotation * self.inverse_parent;
                // Drawing, picking and angle solving all use this same transformed author plane.
                let minimum_radius = self.ring_radius(axis) * 0.04;
                let initial = rotation_angle(
                    ray,
                    self.pivot,
                    normal,
                    author_inverse,
                    axis,
                    minimum_radius,
                )?;
                DragOperation::Rotate {
                    axis,
                    normal,
                    author_inverse,
                    initial,
                    previous: initial,
                    accumulated: 0.,
                    minimum_radius,
                }
            }
            Handle::ScaleAxis(axis) => {
                let direction = self.axes[axis];
                let start = dot(
                    Constraint::Axis(direction).solve(ray, self.pivot)?,
                    direction,
                );
                DragOperation::ScaleAxis {
                    axis,
                    direction,
                    start,
                    length: self.length,
                }
            }
            Handle::ScaleUniform => DragOperation::ScaleUniform { start: point },
        };
        Ok(TransformDrag {
            projection: self.projection.clone(),
            pivot: self.pivot,
            original: self.original,
            inverse_parent: self.inverse_parent,
            operation,
            handle,
            value: self.original,
            accumulated_degrees: 0.,
            scale_factor: 1.,
        })
    }

    fn allows(&self, handle: Handle) -> bool {
        match handle {
            Handle::Axis(a) => a < 3 && matches!(self.tool, Tool::Move | Tool::Universal),
            Handle::Plane(a, b) => {
                a < b && b < 3 && matches!(self.tool, Tool::Move | Tool::Universal)
            }
            Handle::RotateAxis(a) => a < 3 && matches!(self.tool, Tool::Rotate | Tool::Universal),
            Handle::ScaleAxis(a) => a < 3 && matches!(self.tool, Tool::Scale | Tool::Universal),
            Handle::ScaleUniform => matches!(self.tool, Tool::Scale | Tool::Universal),
        }
    }

    /// Pure translation keeps its accepted-matrix delta path. Rotation/scale compose cached
    /// author-relative entity and model-node transforms, so a huge absolute origin cannot lose
    /// tiny model offsets and amplify that loss during scaling. Resources are never reloaded.
    pub(crate) fn overrides(
        &self,
        snapshot: &SceneResourceSnapshot,
        transform: SceneTransform,
    ) -> Result<BTreeMap<DrawIdentity, Affine3d>, String> {
        let delta = self.translation_delta(transform)?;
        let changes_linear =
            transform.rotation != self.original.rotation || transform.scale != self.original.scale;
        let relative_draws = if changes_linear {
            let ratios = std::array::from_fn(|i| transform.scale[i] / self.original.scale[i]);
            if !finite(ratios) {
                return Err("缩放比率超出有限范围".into());
            }
            Some(
                self.relative_draws
                    .get_or_init(|| author_relative_draws(snapshot, self.entity))
                    .as_ref()
                    .map_err(|e| e.clone())?,
            )
        } else {
            None
        };
        let selected_world = self.parent
            * Affine3d::from_scale_rotation_translation(
                transform.scale,
                transform.rotation,
                transform.translation,
            );
        let selected = ProjectedEntityId::Author(self.entity);
        let mut children: BTreeMap<ProjectedEntityId, Vec<ProjectedEntityId>> = BTreeMap::new();
        for entity in &snapshot.projection.entities {
            if let Some(parent) = entity.parent {
                children.entry(parent).or_default().push(entity.id);
            }
        }
        let mut descendants = BTreeSet::new();
        let mut pending = vec![selected];
        while let Some(id) = pending.pop() {
            if descendants.insert(id)
                && let Some(children) = children.get(&id)
            {
                pending.extend(children.iter().copied());
            }
        }
        let mut result = BTreeMap::new();
        for draw in &snapshot.projection.draws {
            if descendants.contains(&draw.entity) {
                let mut columns = draw.world.columns();
                if let Some(relative) = relative_draws {
                    columns = (selected_world
                        * *relative.get(&draw.id).ok_or("预览 draw 缺少作者相对变换")?)
                    .columns();
                } else if delta != [0.; 3] {
                    columns[3] = add(columns[3], delta);
                }
                let world = Affine3d::from_columns(columns);
                if !world.is_finite() {
                    return Err("临时预览变换超出有限范围".into());
                }
                result.insert(draw.id.clone(), world);
            }
        }
        Ok(result)
    }

    pub(crate) fn mesh(&self, hover: Option<Handle>, active: Option<Handle>) -> GizmoMesh {
        let mut mesh = GizmoMesh::default();
        let Some((start, _)) = self.projection.project(self.pivot) else {
            return mesh;
        };
        self.selection_frame(&mut mesh, start);
        if matches!(self.tool, Tool::Rotate | Tool::Universal) {
            for axis in 0..3 {
                let handle = Handle::RotateAxis(axis);
                for (a, b, back) in self.ring_segments(axis) {
                    let color =
                        handle_color(axis, handle, hover, active, if back { 0.36 } else { 1. });
                    outlined_line(&mut mesh, a, b, 1.8, color);
                }
                if (hover == Some(handle) || active == Some(handle))
                    && let Some((point, _)) = self
                        .projection
                        .project(self.ring_point(axis, std::f64::consts::FRAC_PI_4))
                {
                    axis_label(
                        &mut mesh,
                        axis,
                        point + Vec2::new(7., -12.),
                        handle_color(axis, handle, hover, active, 1.),
                    );
                }
            }
        }
        if matches!(self.tool, Tool::Move | Tool::Universal) {
            for (a, b) in PLANES {
                if let Some(p) = self.plane_pixels(a, b) {
                    let handle = Handle::Plane(a, b);
                    let color = handle_color(3 - a - b, handle, hover, active, 0.32);
                    triangle(&mut mesh, [p[0], p[1], p[2]], color);
                    triangle(&mut mesh, [p[0], p[2], p[3]], color);
                    let border = handle_color(3 - a - b, handle, hover, active, 0.8);
                    for i in 0..4 {
                        outlined_line(&mut mesh, p[i], p[(i + 1) % 4], 1.2, border);
                    }
                }
            }
            for axis in 0..3 {
                let Some(end) = self.axis_pixel(axis) else {
                    continue;
                };
                let len = pixel_distance(start, end);
                if len < 12. {
                    continue;
                }
                let direction = [
                    (end.x - start.x) as f64 / len,
                    (end.y - start.y) as f64 / len,
                ];
                let base = Vec2::new(
                    end.x - (direction[0] * 10.) as f32,
                    end.y - (direction[1] * 10.) as f32,
                );
                let left = Vec2::new(
                    base.x - (direction[1] * 4.5) as f32,
                    base.y + (direction[0] * 4.5) as f32,
                );
                let right = Vec2::new(
                    base.x + (direction[1] * 4.5) as f32,
                    base.y - (direction[0] * 4.5) as f32,
                );
                let color = handle_color(axis, Handle::Axis(axis), hover, active, 1.);
                outlined_line(&mut mesh, start, base, 2., color);
                for (a, b) in [(end, left), (left, right), (right, end)] {
                    line(
                        &mut mesh,
                        a,
                        b,
                        2.,
                        [
                            0.008 * color[3],
                            0.012 * color[3],
                            0.02 * color[3],
                            0.7 * color[3],
                        ],
                    );
                }
                triangle(&mut mesh, [end, left, right], color);
                if hover == Some(Handle::Axis(axis)) || active == Some(Handle::Axis(axis)) {
                    axis_label(&mut mesh, axis, end + Vec2::new(8., -12.), color);
                }
            }
            for (a, b) in PLANES {
                let handle = Handle::Plane(a, b);
                if (hover == Some(handle) || active == Some(handle))
                    && let Some(p) = self.plane_pixels(a, b)
                {
                    let center = (p[0] + p[2]) * 0.5 + Vec2::new(-6., -14.);
                    let color = handle_color(3 - a - b, handle, hover, active, 1.);
                    axis_label(&mut mesh, a, center, color);
                    axis_label(&mut mesh, b, center + Vec2::new(8., 0.), color);
                }
            }
        }
        if matches!(self.tool, Tool::Scale | Tool::Universal) {
            for axis in 0..3 {
                let Some(end) = self.scale_pixel(axis) else {
                    continue;
                };
                if pixel_distance(start, end) < 14. {
                    continue;
                }
                let handle = Handle::ScaleAxis(axis);
                let color = handle_color(axis, handle, hover, active, 1.);
                if self.tool == Tool::Scale {
                    outlined_line(&mut mesh, start, end, 2., color);
                }
                square(&mut mesh, end, 5., color);
                if hover == Some(handle) || active == Some(handle) {
                    axis_label(&mut mesh, axis, end + Vec2::new(8., 5.), color);
                }
            }
            let opacity = if active.is_some() && active != Some(Handle::ScaleUniform) {
                0.32
            } else {
                1.
            };
            let intensity =
                if active == Some(Handle::ScaleUniform) || hover == Some(Handle::ScaleUniform) {
                    0.96
                } else {
                    0.65
                };
            let color = [
                intensity * opacity,
                intensity * opacity,
                intensity * opacity,
                opacity,
            ];
            square(&mut mesh, start, 5.5, color);
            if hover == Some(Handle::ScaleUniform) || active == Some(Handle::ScaleUniform) {
                for axis in 0..3 {
                    axis_label(
                        &mut mesh,
                        axis,
                        start + Vec2::new(10. + axis as f32 * 8., 9.),
                        color,
                    );
                }
            }
        }
        mesh
    }

    /// A Unity/UE-style cyan corner frame establishes selection before the transform handles.
    /// It is screen-space presentation only and follows the selected entity's Draft transform.
    fn selection_frame(&self, mesh: &mut GizmoMesh, center: Vec2) {
        let extent = (0..3)
            .filter_map(|axis| self.axis_pixel(axis))
            .map(|point| point.distance(center))
            .fold(0.0_f32, f32::max)
            .mul_add(1.18, 10.)
            .clamp(38., 112.);
        let min = center - Vec2::splat(extent);
        let max = center + Vec2::splat(extent);
        let corner = (extent * 0.42).clamp(18., 42.);
        let glow = [0.012, 0.10, 0.24, 0.30];
        let bright = [0.06, 0.46, 0.86, 0.90];
        let corners = [
            (min, Vec2::new(1., 1.)),
            (Vec2::new(max.x, min.y), Vec2::new(-1., 1.)),
            (max, Vec2::new(-1., -1.)),
            (Vec2::new(min.x, max.y), Vec2::new(1., -1.)),
        ];
        for (origin, direction) in corners {
            let horizontal = origin + Vec2::new(direction.x * corner, 0.);
            let vertical = origin + Vec2::new(0., direction.y * corner);
            line(mesh, origin, horizontal, 7.0, glow);
            line(mesh, origin, vertical, 7.0, glow);
            outlined_line(mesh, origin, horizontal, 1.8, bright);
            outlined_line(mesh, origin, vertical, 1.8, bright);
        }
    }

    fn translation_delta(&self, transform: SceneTransform) -> Result<V3, String> {
        transform.validate().map_err(|e| e.to_string())?;
        let delta = self
            .parent
            .transform_vector(sub(transform.translation, self.original.translation));
        if !finite(delta) {
            return Err("平移增量超出有限范围".into());
        }
        Ok(delta)
    }
    fn axis_pixel(&self, axis: usize) -> Option<Vec2> {
        self.projection
            .project(add(self.pivot, mul(self.axes[axis], self.length)))
            .map(|v| v.0)
    }
    fn scale_pixel(&self, axis: usize) -> Option<Vec2> {
        let factor = if self.tool == Tool::Universal {
            0.54
        } else {
            1.
        };
        self.projection
            .project(add(self.pivot, mul(self.axes[axis], self.length * factor)))
            .map(|v| v.0)
    }
    fn ring_point(&self, axis: usize, angle: f64) -> V3 {
        let (a, b) = ring_axes(axis);
        let factor = self.ring_radius(axis);
        add(
            self.pivot,
            mul(
                add(
                    mul(self.basis[a], angle.cos()),
                    mul(self.basis[b], angle.sin()),
                ),
                factor,
            ),
        )
    }
    fn ring_radius(&self, axis: usize) -> f64 {
        let (a, b) = ring_axes(axis);
        let radius = self.length
            * if self.tool == Tool::Universal {
                0.73
            } else {
                1.
            };
        // The longest radius of an affine circle is the largest singular value of its two
        // basis vectors. A scaled 2×2 Gram calculation keeps skewed parents near 90px too.
        let scale = norm(self.basis[a]).max(norm(self.basis[b]));
        let va = mul(self.basis[a], 1. / scale);
        let vb = mul(self.basis[b], 1. / scale);
        let aa = dot(va, va);
        let bb = dot(vb, vb);
        let ab = dot(va, vb);
        let maximum = ((aa + bb + (aa - bb).hypot(2. * ab)) * 0.5).sqrt();
        radius / scale / maximum
    }
    fn ring_segments(&self, axis: usize) -> Vec<(Vec2, Vec2, bool)> {
        let mut result = Vec::with_capacity(RING_SEGMENTS);
        for i in 0..RING_SEGMENTS {
            let a = std::f64::consts::TAU * i as f64 / RING_SEGMENTS as f64;
            let b = std::f64::consts::TAU * (i + 1) as f64 / RING_SEGMENTS as f64;
            if let (Some((p, _)), Some((q, _))) = (
                self.projection.project(self.ring_point(axis, a)),
                self.projection.project(self.ring_point(axis, b)),
            ) {
                let back = dot(
                    sub(self.ring_point(axis, (a + b) * 0.5), self.pivot),
                    self.forward,
                ) > 0.;
                result.push((p, q, back));
            }
        }
        result
    }
    fn plane_pixels(&self, a: usize, b: usize) -> Option<[Vec2; 4]> {
        let mut result = [Vec2::ZERO; 4];
        for (i, (u, v)) in [(0.22, 0.22), (0.40, 0.22), (0.40, 0.40), (0.22, 0.40)]
            .into_iter()
            .enumerate()
        {
            let p = add(
                self.pivot,
                add(
                    mul(self.axes[a], self.length * u),
                    mul(self.axes[b], self.length * v),
                ),
            );
            result[i] = self.projection.project(p)?.0;
        }
        // A projected edge must never become an invisible wide hit target.
        if triangle_area(result[0], result[1], result[2]).abs() < 8. {
            return None;
        }
        Some(result)
    }
}

/// Derive only transforms for draws already present in the accepted projection. This does not
/// expand new draws or interpret material/visibility rules. Every local value comes from the
/// frozen author documents; no inverse absolute-world matrix can recover these small offsets.
/// The accepted projection currently rejects Prefab transform overrides and nested definitions;
/// material bindings do not alter this transform chain.
fn author_relative_draws(
    snapshot: &SceneResourceSnapshot,
    selected: SceneEntityId,
) -> Result<BTreeMap<DrawIdentity, Affine3d>, String> {
    let selected = ProjectedEntityId::Author(selected);
    let entities: BTreeMap<_, _> = snapshot
        .projection
        .entities
        .iter()
        .map(|e| (e.id, e))
        .collect();
    let mut children: BTreeMap<ProjectedEntityId, Vec<ProjectedEntityId>> = BTreeMap::new();
    for entity in &snapshot.projection.entities {
        if let Some(parent) = entity.parent {
            children.entry(parent).or_default().push(entity.id);
        }
    }
    let mut descendants = BTreeSet::new();
    let mut pending = vec![selected];
    while let Some(id) = pending.pop() {
        if descendants.insert(id)
            && let Some(children) = children.get(&id)
        {
            pending.extend(children.iter().copied());
        }
    }
    let instances: BTreeMap<_, _> = snapshot
        .scene
        .components
        .values()
        .filter_map(|component| {
            if let SceneComponentKind::PrefabInstance {
                instance, prefab, ..
            } = component.kind
            {
                Some((instance, prefab))
            } else {
                None
            }
        })
        .collect();
    let local_transform = |id| -> Result<SceneTransform, String> {
        let transform = match id {
            ProjectedEntityId::Author(id) => snapshot.scene.transform(id),
            ProjectedEntityId::Prefab { instance, entity } => instances
                .get(&instance)
                .and_then(|asset| snapshot.resources.prefabs.get(asset))
                .and_then(|prefab| prefab.document.scene.transform(entity)),
        };
        transform
            .copied()
            .ok_or_else(|| "预览实体缺少冻结的作者变换".into())
    };
    let mut relative_entities = BTreeMap::from([(selected, Affine3d::IDENTITY)]);
    let mut models = BTreeMap::new();
    let mut result = BTreeMap::new();
    for draw in &snapshot.projection.draws {
        if !descendants.contains(&draw.entity) {
            continue;
        }
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = draw.entity;
        while !relative_entities.contains_key(&current) {
            if !seen.insert(current) {
                return Err("预览层次包含循环".into());
            }
            chain.push((current, local_transform(current)?));
            current = entities
                .get(&current)
                .and_then(|e| e.parent)
                .ok_or("预览子树缺少父级")?;
        }
        let mut relative = relative_entities[&current];
        for (id, transform) in chain.into_iter().rev() {
            relative = relative
                * Affine3d::from_scale_rotation_translation(
                    transform.scale,
                    transform.rotation,
                    transform.translation,
                );
            relative_entities.insert(id, relative);
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = models.entry(draw.geometry.model)
        {
            let model = snapshot
                .resources
                .models
                .get(&draw.geometry.model.asset)
                .filter(|model| model.version == draw.geometry.model)
                .ok_or("预览 draw 缺少冻结的 Model")?;
            entry.insert(model_node_transforms(&model.document)?);
        }
        let model_local = models[&draw.geometry.model]
            .get(&draw.id.node)
            .ok_or("预览 draw 缺少 Model 节点")?;
        let relative = relative_entities[&draw.entity] * *model_local;
        if !relative.is_finite() {
            return Err("预览作者相对变换超出有限范围".into());
        }
        result.insert(draw.id.clone(), relative);
    }
    Ok(result)
}

fn model_node_transforms(
    model: &cell_3d::asset::ModelAsset,
) -> Result<BTreeMap<cell_3d::asset::LocalId, Affine3d>, String> {
    let nodes: BTreeMap<_, _> = model.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut transforms = BTreeMap::new();
    for node in &model.nodes {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = Some(&node.id);
        while let Some(id) = current {
            if transforms.contains_key(id) {
                break;
            }
            if !seen.insert(id) {
                return Err("Model 节点包含循环".into());
            }
            let node = nodes.get(id).ok_or("Model 节点缺少父级")?;
            chain.push(*node);
            current = node.parent.as_ref();
        }
        let mut parent = current
            .map(|id| transforms[id])
            .unwrap_or(Affine3d::IDENTITY);
        for node in chain.into_iter().rev() {
            let t = node.transform;
            parent = parent
                * Affine3d::from_scale_rotation_translation(t.scale, t.rotation, t.translation);
            if !parent.is_finite() {
                return Err("Model 相对变换超出有限范围".into());
            }
            transforms.insert(node.id.clone(), parent);
        }
    }
    Ok(transforms)
}

/// Frozen, one-operation gesture. `value` and feedback are transient and have no author writes.
pub(crate) struct TransformDrag {
    projection: Projection,
    pivot: V3,
    original: SceneTransform,
    inverse_parent: Affine3d,
    operation: DragOperation,
    handle: Handle,
    value: SceneTransform,
    accumulated_degrees: f64,
    scale_factor: f64,
}

enum DragOperation {
    Translate {
        constraint: Constraint,
        start: V3,
    },
    Rotate {
        axis: usize,
        normal: V3,
        author_inverse: Affine3d,
        initial: f64,
        previous: f64,
        accumulated: f64,
        minimum_radius: f64,
    },
    ScaleAxis {
        axis: usize,
        direction: V3,
        start: f64,
        length: f64,
    },
    ScaleUniform {
        start: Vec2,
    },
}
impl TransformDrag {
    pub(crate) fn update(&mut self, point: Vec2) -> Result<SceneTransform, String> {
        if !finite_pixel(point) {
            return Err("指针坐标不是有限值".into());
        }
        let mut value = self.original;
        match &mut self.operation {
            DragOperation::Translate { constraint, start } => {
                let current = constraint.solve(self.projection.ray(point)?, self.pivot)?;
                let delta = self.inverse_parent.transform_vector(sub(current, *start));
                if delta != [0.; 3] {
                    value.translation = add(value.translation, delta);
                }
            }
            DragOperation::Rotate {
                axis,
                normal,
                author_inverse,
                initial,
                previous,
                accumulated,
                minimum_radius,
            } => {
                let angle = rotation_angle(
                    self.projection.ray(point)?,
                    self.pivot,
                    *normal,
                    *author_inverse,
                    *axis,
                    *minimum_radius,
                )?;
                let step = (angle - *previous).sin().atan2((angle - *previous).cos());
                let total = *accumulated + step;
                if !total.is_finite() {
                    return Err("旋转角度超出有限范围".into());
                }
                // Repeated identical samples and exact full turns preserve the original bits,
                // including a deliberately negative quaternion sign.
                let reduced = total.sin().atan2(total.cos());
                if reduced.abs() > 1e-10 && !(total == 0. && angle == *initial) {
                    let mut delta = [0., 0., 0., (reduced * 0.5).cos()];
                    delta[*axis] = (reduced * 0.5).sin();
                    value.rotation =
                        normalize_quaternion(quaternion_product(self.original.rotation, delta))?;
                }
                value.validate().map_err(|e| e.to_string())?;
                *previous = angle;
                *accumulated = total;
                self.accumulated_degrees = total.to_degrees();
            }
            DragOperation::ScaleAxis {
                axis,
                direction,
                start,
                length,
            } => {
                let current = dot(
                    Constraint::Axis(*direction).solve(self.projection.ray(point)?, self.pivot)?,
                    *direction,
                );
                let exponent = (current - *start) / *length * std::f64::consts::LN_2;
                let factor = bounded_scale_factor(self.original.scale, Some(*axis), exponent)?;
                if factor != 1. {
                    value.scale[*axis] = self.original.scale[*axis] * factor;
                }
                self.scale_factor = factor;
            }
            DragOperation::ScaleUniform { start } => {
                let distance = ((point.x as f64 - start.x as f64)
                    - (point.y as f64 - start.y as f64))
                    / std::f64::consts::SQRT_2;
                let exponent = distance / AXIS_PIXELS * std::f64::consts::LN_2;
                let factor = bounded_scale_factor(self.original.scale, None, exponent)?;
                if factor != 1. {
                    value.scale = self.original.scale.map(|v| v * factor);
                }
                self.scale_factor = factor;
            }
        }
        value.validate().map_err(|e| e.to_string())?;
        self.value = value;
        Ok(value)
    }

    pub(crate) fn feedback(&self) -> String {
        match self.handle {
            Handle::Axis(axis) => {
                let delta = self.value.translation[axis] - self.original.translation[axis];
                format!("平移 {} · Δ {:+.3}", self.handle.label(), delta)
            }
            Handle::Plane(a, b) => {
                let delta = sub(self.value.translation, self.original.translation);
                format!(
                    "平移 {} · Δ [{:+.3}, {:+.3}]",
                    self.handle.label(),
                    delta[a],
                    delta[b]
                )
            }
            Handle::RotateAxis(_) => format!(
                "旋转 {} · {:+.1}°",
                self.handle.label(),
                self.accumulated_degrees
            ),
            Handle::ScaleAxis(_) | Handle::ScaleUniform => {
                format!("缩放 {} · ×{:.3}", self.handle.label(), self.scale_factor)
            }
        }
    }
}

fn bounded_scale_factor(scale: V3, axis: Option<usize>, exponent: f64) -> Result<f64, String> {
    if !exponent.is_finite() {
        return Err("缩放位移超出有限范围".into());
    }
    if exponent == 0. {
        return Ok(1.);
    }
    let mut minimum = 1. / MAX_SCALE_FACTOR;
    let mut maximum = MAX_SCALE_FACTOR;
    for (i, value) in scale.into_iter().enumerate() {
        if axis.is_some_and(|axis| axis != i) {
            continue;
        }
        let magnitude = value.abs();
        // A pre-existing smaller author scale is legal. Its initial value becomes this drag's
        // lower bound, so pressing or dragging back to the start cannot introduce a jump.
        minimum = minimum.max(MIN_SCALE_ABS.min(magnitude) / magnitude);
        maximum = maximum.min(f64::MAX / magnitude);
    }
    let factor = exponent
        .clamp(-MAX_SCALE_FACTOR.ln(), MAX_SCALE_FACTOR.ln())
        .exp()
        .clamp(minimum, maximum);
    if factor.is_finite() && factor > 0. {
        Ok(factor)
    } else {
        Err("缩放比率不可解".into())
    }
}

/// Plane intersection is solved in the actual world plane, then measured in author local
/// coordinates. Inverting P and R explicitly keeps nonuniform/negative parent scale and shear.
fn rotation_angle(
    ray: Ray,
    pivot: V3,
    normal: V3,
    author_inverse: Affine3d,
    axis: usize,
    minimum_radius: f64,
) -> Result<f64, String> {
    let offset = Constraint::Plane(normal).solve(ray, pivot)?;
    let local = author_inverse.transform_vector(offset);
    let (a, b) = ring_axes(axis);
    let radius = local[a].hypot(local[b]);
    if !radius.is_finite() || radius <= minimum_radius {
        return Err("指针接近旋转中心，角度无法可靠求解".into());
    }
    Ok(local[b].atan2(local[a]))
}
fn ring_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    }
}
fn rotation_inverse(rotation: [f64; 4]) -> Result<Affine3d, String> {
    // SceneTransform accepts a small quaternion length tolerance. The stored matrix therefore
    // need not be exactly orthogonal: conjugation/transposition is not its exact inverse.
    inverse_linear(Affine3d::from_scale_rotation_translation(
        [1.; 3], rotation, [0.; 3],
    ))
    .ok_or_else(|| "作者旋转矩阵不可逆".into())
}
fn quaternion_product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}
fn normalize_quaternion(value: [f64; 4]) -> Result<[f64; 4], String> {
    let length = value.into_iter().fold(0_f64, |sum, v| sum.hypot(v));
    if !length.is_finite() || length < 1e-15 {
        return Err("旋转四元数不可解".into());
    }
    Ok(value.map(|v| v / length))
}

#[derive(Clone, Copy)]
struct Ray {
    origin: V3,
    direction: V3,
}
enum Constraint {
    Axis(V3),
    Plane(V3),
}
impl Constraint {
    fn solve(&self, ray: Ray, pivot: V3) -> Result<V3, String> {
        let offset = sub(ray.origin, pivot);
        let result = match *self {
            Self::Axis(axis) => {
                let cosine = dot(ray.direction, axis);
                let sine2 = 1. - cosine * cosine;
                if sine2 < MIN_AXIS_SIN2 {
                    return Err("该轴接近观察方向，无法可靠平移；请旋转视图".into());
                }
                let amount = (dot(offset, axis) - cosine * dot(offset, ray.direction)) / sine2;
                // Return an offset, not a large absolute world point.
                mul(axis, amount)
            }
            Self::Plane(normal) => {
                let denominator = dot(normal, ray.direction);
                if denominator.abs() < MIN_PLANE_COS {
                    return Err("该平面接近平行观察方向，无法可靠平移；请旋转视图".into());
                }
                let t = -dot(offset, normal) / denominator;
                if t < 0. {
                    return Err("平移平面位于相机后方".into());
                }
                add(offset, mul(ray.direction, t))
            }
        };
        if finite(result) {
            Ok(result)
        } else {
            Err("平移求解超出有限范围".into())
        }
    }
}

#[derive(Clone, Debug)]
struct Projection {
    matrix: M4,
    inverse: M4,
    size: Vec2,
}
impl Projection {
    fn new(camera: StaticCamera, size: Vec2) -> Result<Self, String> {
        if !finite_pixel(size) || size.x < 1. || size.y < 1. || !finite(camera.origin) {
            return Err("视口或相机无效".into());
        }
        let matrix = camera.view_projection.map(|column| column.map(f64::from));
        let inverse = inverse4(matrix).ok_or("相机投影不可逆")?;
        Ok(Self {
            matrix,
            inverse,
            size,
        })
    }
    fn project(&self, point: V3) -> Option<(Vec2, f64)> {
        let clip = matrix_vector(self.matrix, [point[0], point[1], point[2], 1.]);
        if !clip.iter().all(|v| v.is_finite()) || clip[3] <= 1e-12 {
            return None;
        }
        let depth = clip[2] / clip[3];
        if !(0. ..=1.).contains(&depth) {
            return None;
        }
        let pixel = Vec2::new(
            ((clip[0] / clip[3] + 1.) * self.size.x as f64 * 0.5) as f32,
            ((1. - clip[1] / clip[3]) * self.size.y as f64 * 0.5) as f32,
        );
        finite_pixel(pixel).then_some((pixel, depth))
    }
    fn unproject(&self, point: Vec2, depth: f64) -> Result<V3, String> {
        if !finite_pixel(point) {
            return Err("指针坐标不是有限值".into());
        }
        let h = matrix_vector(
            self.inverse,
            [
                2. * point.x as f64 / self.size.x as f64 - 1.,
                1. - 2. * point.y as f64 / self.size.y as f64,
                depth,
                1.,
            ],
        );
        if !h.iter().all(|v| v.is_finite()) || h[3].abs() < 1e-15 {
            return Err("相机射线不可解".into());
        }
        let p = [h[0] / h[3], h[1] / h[3], h[2] / h[3]];
        if finite(p) {
            Ok(p)
        } else {
            Err("相机射线超出有限范围".into())
        }
    }
    fn ray(&self, point: Vec2) -> Result<Ray, String> {
        let origin = self.unproject(point, 0.)?;
        // An interior depth is enough to recover the direction, and also supports infinite far.
        let end = self.unproject(point, 0.5)?;
        let direction = normalize(sub(end, origin)).ok_or("相机射线退化")?;
        Ok(Ray { origin, direction })
    }
}

fn ancestor_world(
    scene: &SceneDocument,
    mut entity: Option<SceneEntityId>,
) -> Result<Affine3d, String> {
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    while let Some(id) = entity {
        if !seen.insert(id) {
            return Err("父级层次包含循环".into());
        }
        let node = scene.entities.get(&id).ok_or("父级实体不存在")?;
        let transform = *scene.transform(id).ok_or("父级缺少变换")?;
        transform.validate().map_err(|e| e.to_string())?;
        chain.push(transform);
        entity = node.parent;
    }
    let mut world = Affine3d::IDENTITY;
    for transform in chain.into_iter().rev() {
        world = world
            * Affine3d::from_scale_rotation_translation(
                transform.scale,
                transform.rotation,
                transform.translation,
            );
    }
    if world.is_finite() {
        Ok(world)
    } else {
        Err("父级变换超出有限范围".into())
    }
}

/// Invert only the parent's linear part: vector deltas must never include its translation.
fn inverse_linear(value: Affine3d) -> Option<Affine3d> {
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
    // Scale-aware condition estimate rejects extremely anisotropic parents too.
    let max = [norm(a), norm(b), norm(c)]
        .into_iter()
        .fold(0_f64, f64::max);
    let inv_max = inverse.columns()[..3]
        .iter()
        .map(|v| norm(*v))
        .fold(0_f64, f64::max);
    (inverse.is_finite() && max * inv_max < 1e8).then_some(inverse)
}

fn inverse4(matrix: M4) -> Option<M4> {
    if !matrix.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let mut augmented = [[0.; 8]; 4];
    for row in 0..4 {
        for col in 0..4 {
            augmented[row][col] = matrix[col][row];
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
            *value /= divisor;
        }
        for row in 0..4 {
            if row != col {
                let factor = augmented[row][col];
                for i in 0..8 {
                    augmented[row][i] -= factor * augmented[col][i];
                }
            }
        }
    }
    let result = std::array::from_fn(|col| std::array::from_fn(|row| augmented[row][col + 4]));
    result
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(result)
}
fn matrix_vector(matrix: M4, value: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|row| (0..4).map(|col| matrix[col][row] * value[col]).sum())
}
fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V3, scalar: f64) -> V3 {
    a.map(|v| v * scalar)
}
fn dot(a: V3, b: V3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
fn norm(a: V3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
fn finite(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}
fn normalize(a: V3) -> Option<V3> {
    let length = norm(a);
    (length.is_finite() && length > 1e-15).then(|| mul(a, 1. / length))
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn finite_pixel(p: Vec2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}
fn pixel_distance(a: Vec2, b: Vec2) -> f64 {
    (a.x as f64 - b.x as f64).hypot(a.y as f64 - b.y as f64)
}
fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let length2 = dx * dx + dy * dy;
    if length2 <= 1e-12 {
        return pixel_distance(p, a);
    }
    let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / length2).clamp(0., 1.);
    ((p.x - a.x) as f64 - t * dx).hypot((p.y - a.y) as f64 - t * dy)
}
fn triangle_area(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    (b.x - a.x) as f64 * (c.y - a.y) as f64 - (b.y - a.y) as f64 * (c.x - a.x) as f64
}
fn inside_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let signs = [
        triangle_area(a, b, p),
        triangle_area(b, c, p),
        triangle_area(c, a, p),
    ];
    signs.iter().all(|v| *v >= 0.) || signs.iter().all(|v| *v <= 0.)
}
fn handle_color(
    axis: usize,
    handle: Handle,
    hover: Option<Handle>,
    active: Option<Handle>,
    alpha: f32,
) -> [f32; 4] {
    let rgb = [[228., 119., 128.], [121., 199., 156.], [121., 167., 232.]][axis];
    let selected = active == Some(handle) || (active.is_none() && hover == Some(handle));
    let opacity = alpha
        * if active.is_some() && active != Some(handle) {
            0.32
        } else {
            1.
        };
    let mut color = [0.; 4];
    for i in 0..3 {
        let srgb: f32 = rgb[i] / 255.;
        let linear = if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        };
        color[i] = (if selected {
            linear * 0.55 + 0.45
        } else {
            linear
        }) * opacity;
    }
    color[3] = opacity;
    color
}
fn triangle(mesh: &mut GizmoMesh, points: [Vec2; 3], color: [f32; 4]) {
    if !points.iter().copied().all(finite_pixel) {
        return;
    }
    mesh.vertices.extend(points.map(|p| GizmoVertex {
        position: [p.x, p.y],
        color,
    }));
}
fn square(mesh: &mut GizmoMesh, center: Vec2, radius: f32, color: [f32; 4]) {
    let p = [
        center + Vec2::new(-radius, -radius),
        center + Vec2::new(radius, -radius),
        center + Vec2::new(radius, radius),
        center + Vec2::new(-radius, radius),
    ];
    triangle(mesh, [p[0], p[1], p[2]], color);
    triangle(mesh, [p[0], p[2], p[3]], color);
    let border = [
        0.008 * color[3],
        0.012 * color[3],
        0.02 * color[3],
        0.8 * color[3],
    ];
    for i in 0..4 {
        line(mesh, p[i], p[(i + 1) % 4], 1.5, border);
    }
}
fn axis_label(mesh: &mut GizmoMesh, axis: usize, origin: Vec2, color: [f32; 4]) {
    let strokes: &[([f32; 2], [f32; 2])] = match axis {
        0 => &[([0., 0.], [5., 7.]), ([5., 0.], [0., 7.])],
        1 => &[
            ([0., 0.], [2.5, 3.5]),
            ([5., 0.], [2.5, 3.5]),
            ([2.5, 3.5], [2.5, 7.]),
        ],
        _ => &[
            ([0., 0.], [5., 0.]),
            ([5., 0.], [0., 7.]),
            ([0., 7.], [5., 7.]),
        ],
    };
    for (a, b) in strokes {
        outlined_line(
            mesh,
            origin + Vec2::new(a[0], a[1]),
            origin + Vec2::new(b[0], b[1]),
            1.2,
            color,
        );
    }
}
fn outlined_line(mesh: &mut GizmoMesh, a: Vec2, b: Vec2, width: f64, color: [f32; 4]) {
    // A narrow dark halo keeps all three axes readable on bright model materials.
    line(
        mesh,
        a,
        b,
        width + 2.,
        [
            0.008 * color[3],
            0.012 * color[3],
            0.02 * color[3],
            0.7 * color[3],
        ],
    );
    line(mesh, a, b, width, color);
}
fn line(mesh: &mut GizmoMesh, a: Vec2, b: Vec2, width: f64, color: [f32; 4]) {
    let length = pixel_distance(a, b);
    if !length.is_finite() || length < 1e-6 {
        return;
    }
    let x = ((b.y - a.y) as f64 * width * 0.5 / length) as f32;
    let y = ((a.x - b.x) as f64 * width * 0.5 / length) as f32;
    let p = [
        Vec2::new(a.x + x, a.y + y),
        Vec2::new(b.x + x, b.y + y),
        Vec2::new(b.x - x, b.y - y),
        Vec2::new(a.x - x, a.y - y),
    ];
    triangle(mesh, [p[0], p[1], p[2]], color);
    triangle(mesh, [p[0], p[2], p[3]], color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        asset::LocalId,
        projection::{
            PrimitiveKey, ProjectedComponentId, ProjectedEntity, ResourceVersion, SceneProjection,
            StaticDraw,
        },
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use render::three_d::{OrbitCamera, StandardView};

    fn fixture(
        parent_transform: SceneTransform,
        child_transform: SceneTransform,
    ) -> (SceneResourceSnapshot, SceneEntityId) {
        let mut ids = SequenceIdGenerator::new(1);
        let mut scene = SceneDocument::new("Gizmo");
        let parent = scene.create_entity(&mut ids, None, "Parent").unwrap();
        let child = scene
            .create_entity(&mut ids, Some(parent), "Child")
            .unwrap();
        scene.set_transform(parent, parent_transform).unwrap();
        scene.set_transform(child, child_transform).unwrap();
        let mut projection = SceneProjection::default();
        for id in [parent, child] {
            projection.entities.push(ProjectedEntity {
                id: ProjectedEntityId::Author(id),
                parent: scene.entities[&id].parent.map(ProjectedEntityId::Author),
                name: String::new(),
                world: ancestor_world(&scene, Some(id)).unwrap(),
                active: true,
            });
        }
        (
            SceneResourceSnapshot {
                project: ids.generate(),
                project_revision: cell_project::ProjectRevision::INITIAL,
                scene_asset: ids.generate(),
                author_revision: 0,
                author_dirty: false,
                scene,
                resources: Default::default(),
                materials: Default::default(),
                textures: Default::default(),
                animations: Default::default(),
                blocks: Default::default(),
                current_versions: Default::default(),
                projection,
                stats: Default::default(),
            },
            child,
        )
    }
    fn front_camera(size: Vec2) -> StaticCamera {
        let mut camera = OrbitCamera::default();
        camera.set_standard_view(StandardView::Front);
        camera.camera(size).unwrap()
    }
    fn close(a: V3, b: V3) {
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-6, "{a:?} != {b:?}");
        }
    }

    #[test]
    fn orthographic_axes_are_90_logical_pixels_at_different_viewport_sizes() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        for size in [
            Vec2::new(800., 600.),
            Vec2::new(1600., 1200.),
            Vec2::new(390., 700.),
        ] {
            let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
            let start = geometry.projection.project(geometry.pivot).unwrap().0;
            for axis in [0, 1] {
                assert!(
                    (pixel_distance(start, geometry.axis_pixel(axis).unwrap()) - 90.).abs() < 0.001
                );
            }
            assert!(!geometry.mesh(None, None).vertices.is_empty());
        }
    }

    #[test]
    fn selected_entity_mesh_includes_a_cyan_corner_frame() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let geometry = Geometry::new(
            &snapshot,
            entity,
            front_camera(Vec2::new(900., 700.)),
            Vec2::new(900., 700.),
        )
        .unwrap();
        assert!(
            geometry
                .mesh(None, None)
                .vertices
                .iter()
                .any(|vertex| { vertex.color == [0.06, 0.46, 0.86, 0.90] })
        );
    }

    #[test]
    fn perspective_and_orthographic_round_trip_drag_to_known_world_displacement() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(900., 700.);
        for camera in [
            OrbitCamera::default().camera(size).unwrap(),
            front_camera(size),
        ] {
            let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
            let start = geometry
                .projection
                .project(add(geometry.pivot, mul(geometry.axes[0], 0.3)))
                .unwrap()
                .0;
            let end = geometry
                .projection
                .project(add(geometry.pivot, mul(geometry.axes[0], 0.7)))
                .unwrap()
                .0;
            let mut drag = geometry.begin(Handle::Axis(0), start).unwrap();
            close(drag.update(end).unwrap().translation, [0.4, 0., 0.]);
            close(drag.update(start).unwrap().translation, [0.; 3]);
        }
    }

    #[test]
    fn negative_nonuniform_parent_and_rotated_child_use_exact_inverse_vector() {
        let h = std::f64::consts::FRAC_PI_8;
        let parent = SceneTransform {
            scale: [-2., 3., 0.5],
            ..Default::default()
        };
        let child = SceneTransform {
            rotation: [0., 0., h.sin(), h.cos()],
            scale: [-3., -2., 4.],
            ..Default::default()
        };
        let (snapshot, entity) = fixture(parent, child);
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
        assert!(geometry.axes[0][0] < 0. && geometry.axes[0][1] > 0.);
        // Parent anisotropy makes the transformed local axes nonorthogonal: retain that shear.
        assert!(dot(geometry.axes[0], geometry.axes[1]).abs() > 0.1);
        let start = geometry.projection.project(geometry.pivot).unwrap().0;
        let end = geometry
            .projection
            .project(add(geometry.pivot, geometry.axes[0]))
            .unwrap()
            .0;
        let result = geometry
            .begin(Handle::Axis(0), start)
            .unwrap()
            .update(end)
            .unwrap();
        close(
            geometry.parent.transform_vector(result.translation),
            geometry.axes[0],
        );
        assert_eq!(result.rotation, child.rotation);
        assert_eq!(result.scale, child.scale);
    }

    #[test]
    fn plane_drag_preserves_unselected_axis_and_near_parallel_constraints_reject() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
        let start = geometry.projection.project(geometry.pivot).unwrap().0;
        let end = geometry
            .projection
            .project(add(geometry.pivot, [0.5, 0.7, 0.]))
            .unwrap()
            .0;
        close(
            geometry
                .begin(Handle::Plane(0, 1), start)
                .unwrap()
                .update(end)
                .unwrap()
                .translation,
            [0.5, 0.7, 0.],
        );
        assert!(geometry.begin(Handle::Axis(2), start).is_err());
        assert!(geometry.begin(Handle::Plane(0, 2), start).is_err());
        assert!(geometry.begin(Handle::Axis(3), start).is_err());
    }

    #[test]
    fn hover_is_wider_than_line_and_plane_square_wins() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
        let origin = geometry.projection.project(geometry.pivot).unwrap().0;
        assert_eq!(
            geometry.hit(Vec2::new(origin.x + 65., origin.y + 5.)),
            Some(Handle::Axis(0))
        );
        assert_eq!(
            geometry.hit(Vec2::new(origin.x + 65., origin.y + 10.)),
            None
        );
        assert_eq!(
            geometry.hit(Vec2::new(origin.x + 28., origin.y - 28.)),
            Some(Handle::Plane(0, 1))
        );
    }

    #[test]
    fn invalid_and_ill_conditioned_inputs_never_produce_nan_mesh_or_transform() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(800., 600.);
        let camera = front_camera(size);
        assert!(Geometry::new(&snapshot, entity, camera, Vec2::ZERO).is_err());
        assert!(
            Geometry::new(
                &snapshot,
                entity,
                StaticCamera {
                    view_projection: [[0.; 4]; 4],
                    ..camera
                },
                size
            )
            .is_err()
        );
        let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
        let mut drag = geometry
            .begin(Handle::Axis(0), Vec2::new(400., 300.))
            .unwrap();
        assert!(drag.update(Vec2::new(f32::NAN, 0.)).is_err());
        assert!(drag.update(Vec2::new(f32::INFINITY, 0.)).is_err());
        for vertex in geometry
            .mesh(Some(Handle::Axis(0)), Some(Handle::Axis(0)))
            .vertices
        {
            assert!(
                vertex
                    .position
                    .iter()
                    .chain(&vertex.color)
                    .all(|v| v.is_finite())
            );
            assert!(vertex.color[..3].iter().all(|v| *v <= vertex.color[3]));
        }
        let (bad, entity) = fixture(
            SceneTransform {
                scale: [1e-12, 1., 1.],
                ..Default::default()
            },
            SceneTransform::default(),
        );
        assert!(
            Geometry::new(&bad, entity, camera, size)
                .unwrap_err()
                .contains("奇异")
        );
    }

    #[test]
    fn large_world_origin_drag_remains_small_and_preview_moves_only_expanded_subtree() {
        let origin = [1e12, -1e12, 1e12];
        let (mut snapshot, entity) = fixture(
            SceneTransform {
                translation: origin,
                ..Default::default()
            },
            SceneTransform::default(),
        );
        let size = Vec2::new(800., 600.);
        let camera = StaticCamera {
            origin,
            ..front_camera(size)
        };
        let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
        let start = Vec2::new(400., 300.);
        let end = geometry.projection.project([0.125, 0., 0.]).unwrap().0;
        let moved = geometry
            .begin(Handle::Axis(0), start)
            .unwrap()
            .update(end)
            .unwrap();
        close(moved.translation, [0.125, 0., 0.]);
        let mut ids = SequenceIdGenerator::new(100);
        let nested = ProjectedEntityId::Prefab {
            instance: ids.generate(),
            entity: ids.generate(),
        };
        let unrelated = snapshot.projection.entities[0].id;
        snapshot.projection.entities.push(ProjectedEntity {
            id: nested,
            parent: Some(ProjectedEntityId::Author(entity)),
            name: String::new(),
            world: Affine3d::IDENTITY,
            active: true,
        });
        for id in [ProjectedEntityId::Author(entity), nested, unrelated] {
            let world = Affine3d::from_scale_rotation_translation(
                [-2., 3., 4.],
                [0., 0., 0., 1.],
                add(origin, [2., 3., 4.]),
            );
            snapshot.projection.draws.push(StaticDraw {
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: LocalId::new("node").unwrap(),
                    primitive: LocalId::new("mesh").unwrap(),
                },
                entity: id,
                geometry: PrimitiveKey {
                    model: ResourceVersion {
                        asset: ids.generate(),
                        revision: ids.generate(),
                    },
                    primitive: LocalId::new("mesh").unwrap(),
                },
                world,
                material: None,
                cast_shadows: true,
                receive_shadows: true,
                skin_palette: None,
            });
        }
        let overrides = geometry.overrides(&snapshot, moved).unwrap();
        assert_eq!(overrides.len(), 2);
        for draw in &snapshot.projection.draws[..2] {
            let after = overrides[&draw.id].columns();
            assert_eq!(after[..3], draw.world.columns()[..3]);
            close(sub(after[3], draw.world.columns()[3]), [0.125, 0., 0.]);
        }
        assert!(!overrides.contains_key(&snapshot.projection.draws[2].id));
        let draft = geometry.with_transform(moved).unwrap();
        close(draft.pivot, [0.125, 0., 0.]);
        close(geometry.pivot, [0.; 3]);
    }

    #[test]
    fn prefab_placement_root_is_an_editable_author_entity() {
        let (mut snapshot, _) = fixture(SceneTransform::default(), SceneTransform::default());
        let mut ids = SequenceIdGenerator::new(100);
        let prefab = ids.generate();
        let placement = snapshot
            .scene
            .instantiate_prefab(&mut ids, None, prefab, "Placement")
            .unwrap();
        assert!(snapshot.scene.entities[&placement].prefab_source.is_some());
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, placement, front_camera(size), size).unwrap();
        let transformed = geometry
            .begin(Handle::Axis(0), Vec2::new(400., 300.))
            .unwrap()
            .update(Vec2::new(450., 300.))
            .unwrap();
        assert!(transformed.translation[0] > 0.);
        assert_eq!(
            snapshot.scene.transform(placement).unwrap().translation,
            [0.; 3]
        );
    }

    fn ring_pixel(geometry: &Geometry, axis: usize, degrees: f64) -> Vec2 {
        geometry
            .projection
            .project(geometry.ring_point(axis, degrees.to_radians()))
            .unwrap()
            .0
    }
    fn quaternion_close(a: [f64; 4], b: [f64; 4]) {
        let ra = Affine3d::from_scale_rotation_translation([1.; 3], a, [0.; 3]);
        let rb = Affine3d::from_scale_rotation_translation([1.; 3], b, [0.; 3]);
        for i in 0..3 {
            close(ra.columns()[i], rb.columns()[i]);
        }
    }
    fn insert_test_model(
        snapshot: &mut SceneResourceSnapshot,
        draw: usize,
        transform: SceneTransform,
    ) {
        use cell_3d::{
            asset::{CoordinateSystem, ModelAsset, ModelNode, Transform},
            projection::Versioned,
        };
        let draw = &snapshot.projection.draws[draw];
        snapshot.resources.models.insert(
            draw.geometry.model.asset,
            Arc::new(Versioned {
                version: draw.geometry.model,
                document: ModelAsset {
                    lighting: None,
                    skinning: None,
                    coordinates: CoordinateSystem::RightHandedYUpMeters,
                    blocks: vec![],
                    meshes: vec![],
                    material_slots: vec![],
                    nodes: vec![ModelNode {
                        id: draw.id.node.clone(),
                        name: String::new(),
                        parent: None,
                        mesh: None,
                        transform: Transform {
                            translation: transform.translation,
                            rotation: transform.rotation,
                            scale: transform.scale,
                        },
                    }],
                },
            }),
        );
    }

    #[test]
    fn rotation_rings_solve_in_author_local_space_under_reflection_and_shear() {
        let h = std::f64::consts::FRAC_PI_8;
        let parent = SceneTransform {
            scale: [-2., 3., 0.6],
            ..Default::default()
        };
        let original = SceneTransform {
            rotation: [0., 0., h.sin(), h.cos()],
            scale: [-3., 2., -1.],
            ..Default::default()
        };
        let (snapshot, entity) = fixture(parent, original);
        let size = Vec2::new(1000., 800.);
        let geometry = Geometry::new(
            &snapshot,
            entity,
            OrbitCamera::default().camera(size).unwrap(),
            size,
        )
        .unwrap()
        .with_tool(Tool::Rotate);
        for axis in 0..3 {
            let start = ring_pixel(&geometry, axis, 25.);
            let mut drag = geometry.begin(Handle::RotateAxis(axis), start).unwrap();
            let mut value = original;
            for degrees in [40., 65., 90., 115.] {
                value = drag.update(ring_pixel(&geometry, axis, degrees)).unwrap();
            }
            let mut q = [0., 0., 0., std::f64::consts::FRAC_1_SQRT_2];
            q[axis] = std::f64::consts::FRAC_1_SQRT_2;
            quaternion_close(value.rotation, quaternion_product(original.rotation, q));
            assert_eq!(value.translation, original.translation);
            assert_eq!(value.scale, original.scale);
            assert!((value.rotation.iter().map(|v| v * v).sum::<f64>() - 1.).abs() < 1e-12);
            assert!(drag.feedback().contains("+90.0°"));
        }
        // A local circle is intentionally an affine ellipse, not a normalized-axis circle.
        assert!(
            (norm(sub(geometry.ring_point(2, 0.), geometry.pivot))
                - norm(sub(
                    geometry.ring_point(2, std::f64::consts::FRAC_PI_2),
                    geometry.pivot
                )))
            .abs()
                < 1e-6
        );
        assert!(dot(geometry.basis[0], geometry.basis[1]).abs() > 1.);
    }

    #[test]
    fn rotation_unwraps_multiple_turns_and_full_turn_restores_quaternion_sign() {
        let original = SceneTransform {
            rotation: [0., 0., 0., -1.],
            ..Default::default()
        };
        let (snapshot, entity) = fixture(SceneTransform::default(), original);
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
            .unwrap()
            .with_tool(Tool::Rotate);
        let start = ring_pixel(&geometry, 2, 170.);
        let mut drag = geometry.begin(Handle::RotateAxis(2), start).unwrap();
        assert_eq!(drag.update(start).unwrap(), original);
        for step in 1..=36 {
            drag.update(ring_pixel(&geometry, 2, 170. + step as f64 * 20.))
                .unwrap();
        }
        // Screen coordinates are periodic, and two complete turns are a semantic no-op.
        assert_eq!(drag.value, original);
        assert!(drag.feedback().contains("+720.0°"));
        for step in 1..=4 {
            drag.update(ring_pixel(&geometry, 2, 890. - step as f64 * 20.))
                .unwrap();
        }
        assert!(drag.feedback().contains("+640.0°"));
    }

    #[test]
    fn rotate_projection_rejection_and_mode_filter_do_not_mutate_drag() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
            .unwrap()
            .with_tool(Tool::Rotate);
        let center = Vec2::new(400., 300.);
        assert!(geometry.begin(Handle::RotateAxis(0), center).is_err());
        assert!(geometry.begin(Handle::RotateAxis(2), center).is_err());
        assert!(geometry.begin(Handle::Axis(0), center).is_err());
        let start = ring_pixel(&geometry, 2, 20.);
        let mut drag = geometry.begin(Handle::RotateAxis(2), start).unwrap();
        assert!(drag.update(Vec2::new(f32::NAN, 0.)).is_err());
        assert!(drag.update(center).is_err());
        assert_eq!(drag.update(start).unwrap(), geometry.original);
    }

    #[test]
    fn rotation_radius_rejection_scales_with_parent_not_absolute_author_units() {
        let (snapshot, entity) = fixture(
            SceneTransform {
                scale: [1e12; 3],
                ..Default::default()
            },
            SceneTransform::default(),
        );
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
            .unwrap()
            .with_tool(Tool::Rotate);
        let mut drag = geometry
            .begin(Handle::RotateAxis(2), ring_pixel(&geometry, 2, 0.))
            .unwrap();
        let value = drag.update(ring_pixel(&geometry, 2, 30.)).unwrap();
        quaternion_close(
            value.rotation,
            [
                0.,
                0.,
                (15_f64).to_radians().sin(),
                (15_f64).to_radians().cos(),
            ],
        );
    }

    #[test]
    fn axis_scale_uses_frozen_local_axis_and_keeps_other_channels_and_signs() {
        let original = SceneTransform {
            scale: [-2., 3., -4.],
            ..Default::default()
        };
        let parent = SceneTransform {
            scale: [-2., 3., 0.5],
            ..Default::default()
        };
        let (snapshot, entity) = fixture(parent, original);
        let size = Vec2::new(1000., 800.);
        let geometry = Geometry::new(
            &snapshot,
            entity,
            OrbitCamera::default().camera(size).unwrap(),
            size,
        )
        .unwrap()
        .with_tool(Tool::Scale);
        for axis in 0..3 {
            let point = |factor| {
                geometry
                    .projection
                    .project(add(
                        geometry.pivot,
                        mul(geometry.axes[axis], geometry.length * factor),
                    ))
                    .unwrap()
                    .0
            };
            let start = point(0.25);
            let mut drag = geometry.begin(Handle::ScaleAxis(axis), start).unwrap();
            assert_eq!(drag.update(start).unwrap(), original);
            let doubled = drag.update(point(1.25)).unwrap();
            assert!((doubled.scale[axis] / original.scale[axis] - 2.).abs() < 1e-6);
            assert_eq!(doubled.translation, original.translation);
            assert_eq!(doubled.rotation, original.rotation);
            for other in 0..3 {
                if other != axis {
                    assert_eq!(doubled.scale[other], original.scale[other]);
                }
            }
            let crossed_pivot = drag.update(point(-0.75)).unwrap();
            assert!(crossed_pivot.scale[axis] / original.scale[axis] > 0.);
            assert!((crossed_pivot.scale[axis] / original.scale[axis] - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn uniform_scale_preserves_ratios_with_tiny_values_and_has_finite_bounds() {
        let original = SceneTransform {
            scale: [-1e-200, 2e-100, -3.],
            ..Default::default()
        };
        let (snapshot, entity) = fixture(SceneTransform::default(), original);
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
            .unwrap()
            .with_tool(Tool::Scale);
        let start = Vec2::new(400., 300.);
        let mut drag = geometry.begin(Handle::ScaleUniform, start).unwrap();
        assert_eq!(drag.update(start).unwrap(), original);
        assert_eq!(drag.update(Vec2::new(-1e20, 1e20)).unwrap(), original);
        let grown = drag.update(Vec2::new(500., 200.)).unwrap();
        let factor = grown.scale[0] / original.scale[0];
        assert!(factor > 1.);
        for i in 0..3 {
            assert!((grown.scale[i] / original.scale[i] - factor).abs() < 1e-12);
        }
        let largest = drag.update(Vec2::new(f32::MAX, -f32::MAX)).unwrap();
        assert!(largest.scale.iter().all(|v| v.is_finite() && *v != 0.));
        assert!(largest.scale[0] / original.scale[0] <= MAX_SCALE_FACTOR * (1. + 1e-14));
        assert_eq!(drag.update(start).unwrap(), original);
        assert_eq!(
            bounded_scale_factor([f64::MAX, 2., -3.], None, 100.).unwrap(),
            1.
        );
        assert!(bounded_scale_factor([1.; 3], None, f64::NAN).is_err());
    }

    #[test]
    fn universal_arbitration_keeps_every_handle_reachable_and_center_wins() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(1000., 800.);
        let geometry = Geometry::new(
            &snapshot,
            entity,
            OrbitCamera::default().camera(size).unwrap(),
            size,
        )
        .unwrap()
        .with_tool(Tool::Universal);
        let center = geometry.projection.project(geometry.pivot).unwrap().0;
        assert_eq!(geometry.hit(center), Some(Handle::ScaleUniform));
        for axis in 0..3 {
            assert_eq!(
                geometry.hit(geometry.scale_pixel(axis).unwrap()),
                Some(Handle::ScaleAxis(axis))
            );
            assert_eq!(
                geometry.hit(geometry.axis_pixel(axis).unwrap()),
                Some(Handle::Axis(axis))
            );
            let sample = (0..360)
                .map(|degree| ring_pixel(&geometry, axis, degree as f64))
                .find(|p| geometry.hit(*p) == Some(Handle::RotateAxis(axis)))
                .unwrap_or_else(|| panic!("rotation axis {axis} is unreachable"));
            assert!(geometry.begin(Handle::RotateAxis(axis), sample).is_ok());
        }
        for (a, b) in PLANES {
            let p = geometry.plane_pixels(a, b).unwrap();
            assert_eq!(geometry.hit((p[0] + p[2]) * 0.5), Some(Handle::Plane(a, b)));
        }
        let mut drag = geometry.begin(Handle::ScaleUniform, center).unwrap();
        let next = geometry.axis_pixel(0).unwrap();
        let value = drag.update(next).unwrap();
        assert_eq!(value.translation, geometry.original.translation);
        assert_eq!(value.rotation, geometry.original.rotation);
    }

    #[test]
    fn all_tools_emit_finite_premultiplied_meshes_with_bounded_vertex_counts() {
        let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
        let size = Vec2::new(800., 600.);
        for camera in [
            front_camera(size),
            OrbitCamera::default().camera(size).unwrap(),
        ] {
            for tool in [Tool::Move, Tool::Rotate, Tool::Scale, Tool::Universal] {
                let geometry = Geometry::new(&snapshot, entity, camera, size)
                    .unwrap()
                    .with_tool(tool);
                let mesh = geometry.mesh(Some(Handle::RotateAxis(0)), Some(Handle::ScaleUniform));
                assert!(!mesh.vertices.is_empty());
                assert!(mesh.vertices.len() < render::three_d::MAX_GIZMO_VERTICES);
                for vertex in mesh.vertices {
                    assert!(
                        vertex
                            .position
                            .iter()
                            .chain(&vertex.color)
                            .all(|v| v.is_finite())
                    );
                    assert!(
                        vertex.color[..3]
                            .iter()
                            .all(|v| *v >= 0. && *v <= vertex.color[3])
                    );
                }
            }
        }
    }

    #[test]
    fn full_trs_overrides_match_direct_composition_and_noop_keeps_all_matrix_bits() {
        let h = std::f64::consts::FRAC_PI_8;
        let parent = SceneTransform {
            translation: [3., 2., 1.],
            scale: [-2., 3., 0.5],
            ..Default::default()
        };
        let original = SceneTransform {
            translation: [0.1, 0.2, 0.3],
            rotation: [0., 0., h.sin(), h.cos()],
            scale: [-2., 3., 4.],
        };
        let (mut snapshot, entity) = fixture(parent, original);
        let size = Vec2::new(800., 600.);
        // Center the frozen camera at the selected pivot so the entire hierarchy is visible.
        let world_parent =
            ancestor_world(&snapshot.scene, snapshot.scene.entities[&entity].parent).unwrap();
        let camera = StaticCamera {
            origin: world_parent.transform_point(original.translation),
            ..front_camera(size)
        };
        let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
        let model_local = Affine3d::from_scale_rotation_translation(
            [0.6, -0.7, 0.8],
            [h.sin(), 0., 0., h.cos()],
            [0.25, 1., -0.5],
        );
        let world = world_parent
            * Affine3d::from_scale_rotation_translation(
                original.scale,
                original.rotation,
                original.translation,
            )
            * model_local;
        let mut ids = SequenceIdGenerator::new(100);
        let id = DrawIdentity {
            component: ProjectedComponentId::Author(ids.generate()),
            node: LocalId::new("node").unwrap(),
            primitive: LocalId::new("mesh").unwrap(),
        };
        snapshot.projection.draws.push(StaticDraw {
            id: id.clone(),
            entity: ProjectedEntityId::Author(entity),
            geometry: PrimitiveKey {
                model: ResourceVersion {
                    asset: ids.generate(),
                    revision: ids.generate(),
                },
                primitive: LocalId::new("mesh").unwrap(),
            },
            world,
            material: None,
            cast_shadows: true,
            receive_shadows: true,
            skin_palette: None,
        });
        insert_test_model(
            &mut snapshot,
            0,
            SceneTransform {
                scale: [0.6, -0.7, 0.8],
                rotation: [h.sin(), 0., 0., h.cos()],
                translation: [0.25, 1., -0.5],
            },
        );
        assert_eq!(geometry.overrides(&snapshot, original).unwrap()[&id], world);
        let changed = SceneTransform {
            translation: [0.3, 0.5, 0.6],
            rotation: [h.sin(), 0., 0., h.cos()],
            scale: [-4., 1.5, 6.],
        };
        let expected = world_parent
            * Affine3d::from_scale_rotation_translation(
                changed.scale,
                changed.rotation,
                changed.translation,
            )
            * model_local;
        let actual = geometry.overrides(&snapshot, changed).unwrap()[&id];
        for i in 0..4 {
            close(actual.columns()[i], expected.columns()[i]);
        }
        let presented = geometry.with_transform(changed).unwrap();
        let expected_axis = normalize(world_parent.transform_vector(
            Affine3d::from_scale_rotation_translation([1.; 3], changed.rotation, [0.; 3]).columns()
                [0],
        ))
        .unwrap();
        close(presented.axes[0], expected_axis);
        assert_eq!(geometry.original, original);
    }

    #[test]
    fn accepted_quaternion_tolerance_uses_actual_matrix_inverse_for_preview_and_rings() {
        let k = (1. + 5e-7_f64).sqrt() * std::f64::consts::FRAC_1_SQRT_2;
        let original = SceneTransform {
            rotation: [0., 0., k, k],
            scale: [-2., 3., 4.],
            ..Default::default()
        };
        original.validate().unwrap();
        let (mut snapshot, entity) = fixture(SceneTransform::default(), original);
        let size = Vec2::new(800., 600.);
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
            .unwrap()
            .with_tool(Tool::Rotate);
        let local = Affine3d::from_scale_rotation_translation(
            [1.2, -0.7, 0.3],
            [0., 0., 0., 1.],
            [2., 3., 4.],
        );
        let world = Affine3d::from_scale_rotation_translation(
            original.scale,
            original.rotation,
            original.translation,
        ) * local;
        let mut ids = SequenceIdGenerator::new(100);
        let id = DrawIdentity {
            component: ProjectedComponentId::Author(ids.generate()),
            node: LocalId::new("node").unwrap(),
            primitive: LocalId::new("mesh").unwrap(),
        };
        snapshot.projection.draws.push(StaticDraw {
            id: id.clone(),
            entity: ProjectedEntityId::Author(entity),
            geometry: PrimitiveKey {
                model: ResourceVersion {
                    asset: ids.generate(),
                    revision: ids.generate(),
                },
                primitive: LocalId::new("mesh").unwrap(),
            },
            world,
            material: None,
            cast_shadows: true,
            receive_shadows: true,
            skin_palette: None,
        });
        let changed = SceneTransform {
            scale: original.scale.map(|v| v * 2.),
            ..original
        };
        insert_test_model(
            &mut snapshot,
            0,
            SceneTransform {
                scale: [1.2, -0.7, 0.3],
                translation: [2., 3., 4.],
                ..Default::default()
            },
        );
        let expected = Affine3d::from_scale_rotation_translation(
            changed.scale,
            changed.rotation,
            changed.translation,
        ) * local;
        let actual = geometry.overrides(&snapshot, changed).unwrap()[&id];
        for (a, b) in actual
            .columns()
            .into_iter()
            .flatten()
            .zip(expected.columns().into_iter().flatten())
        {
            assert!(
                (a - b).abs() < 1e-10,
                "preview {a} differs from authoritative composition {b}"
            );
        }
        assert_eq!(geometry.overrides(&snapshot, original).unwrap()[&id], world);
        let start = ring_pixel(&geometry, 2, 10.);
        let mut drag = geometry.begin(Handle::RotateAxis(2), start).unwrap();
        assert_eq!(drag.update(start).unwrap(), original);
        let rotated = drag.update(ring_pixel(&geometry, 2, 70.)).unwrap();
        let expected_q = normalize_quaternion(quaternion_product(
            original.rotation,
            [0., 0., 0.5, 3_f64.sqrt() * 0.5],
        ))
        .unwrap();
        quaternion_close(rotated.rotation, expected_q);
    }

    #[test]
    fn large_origin_rotation_scale_preserve_tiny_author_prefab_and_model_offsets() {
        use cell_3d::{document::PrefabDocument, projection::Versioned};
        let origin = [1e12, -1e12, 1e12];
        let (mut snapshot, selected) = fixture(
            SceneTransform {
                translation: origin,
                ..Default::default()
            },
            SceneTransform::default(),
        );
        let mut ids = SequenceIdGenerator::new(100);
        let child = snapshot
            .scene
            .create_entity(&mut ids, Some(selected), "Small author offset")
            .unwrap();
        let child_trs = SceneTransform {
            translation: [0.000125, 0.00025, 0.000375],
            ..Default::default()
        };
        snapshot.scene.set_transform(child, child_trs).unwrap();
        let prefab_asset = ids.generate();
        let placement = snapshot
            .scene
            .instantiate_prefab(
                &mut ids,
                Some(selected),
                prefab_asset,
                "Small Prefab offset",
            )
            .unwrap();
        let placement_trs = SceneTransform {
            translation: [-0.00025, 0.000375, 0.],
            ..Default::default()
        };
        snapshot
            .scene
            .set_transform(placement, placement_trs)
            .unwrap();
        let instance = snapshot.scene.entities[&placement]
            .prefab_source
            .as_ref()
            .unwrap()
            .instance;
        let mut prefab = PrefabDocument::new(prefab_asset, "Definition");
        let definition_trs = SceneTransform {
            translation: [0.00005, 0.0001, -0.0002],
            ..Default::default()
        };
        prefab
            .scene
            .set_transform(prefab.root, definition_trs)
            .unwrap();
        let expanded = ProjectedEntityId::Prefab {
            instance,
            entity: prefab.root,
        };
        snapshot.resources.prefabs.insert(
            prefab_asset,
            Arc::new(Versioned {
                version: ResourceVersion {
                    asset: prefab_asset,
                    revision: ids.generate(),
                },
                document: prefab,
            }),
        );
        let matrix = |t: SceneTransform| {
            Affine3d::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
        };
        let world_root = matrix(SceneTransform {
            translation: origin,
            ..Default::default()
        });
        for (entity, parent, local) in [
            (
                ProjectedEntityId::Author(child),
                ProjectedEntityId::Author(selected),
                matrix(child_trs),
            ),
            (
                ProjectedEntityId::Author(placement),
                ProjectedEntityId::Author(selected),
                matrix(placement_trs),
            ),
            (
                expanded,
                ProjectedEntityId::Author(placement),
                matrix(placement_trs) * matrix(definition_trs),
            ),
        ] {
            snapshot.projection.entities.push(ProjectedEntity {
                id: entity,
                parent: Some(parent),
                name: String::new(),
                world: world_root * local,
                active: true,
            });
        }
        let model_trs = SceneTransform {
            translation: [0.001, 0.002, 0.003],
            ..Default::default()
        };
        let model = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let relatives = [
            matrix(child_trs) * matrix(model_trs),
            matrix(placement_trs) * matrix(definition_trs) * matrix(model_trs),
        ];
        for (entity, relative) in [ProjectedEntityId::Author(child), expanded]
            .into_iter()
            .zip(relatives)
        {
            snapshot.projection.draws.push(StaticDraw {
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: LocalId::new("node").unwrap(),
                    primitive: LocalId::new("mesh").unwrap(),
                },
                entity,
                geometry: PrimitiveKey {
                    model,
                    primitive: LocalId::new("mesh").unwrap(),
                },
                world: world_root * relative,
                material: None,
                cast_shadows: true,
                receive_shadows: true,
                skin_palette: None,
            });
        }
        insert_test_model(&mut snapshot, 0, model_trs);
        let size = Vec2::new(800., 600.);
        let camera = StaticCamera {
            origin,
            ..front_camera(size)
        };
        let geometry = Geometry::new(&snapshot, selected, camera, size).unwrap();
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let changed = SceneTransform {
            rotation: [0., 0., c, c],
            scale: [1e6; 3],
            ..Default::default()
        };
        let overrides = geometry.overrides(&snapshot, changed).unwrap();
        for (draw, relative) in snapshot.projection.draws.iter().zip(relatives) {
            let expected = world_root * matrix(changed) * relative;
            let actual = overrides[&draw.id];
            for i in 0..4 {
                close(actual.columns()[i], expected.columns()[i]);
            }
            let quantized_offset = sub(draw.world.columns()[3], origin);
            let naive = add(origin, matrix(changed).transform_vector(quantized_offset));
            assert!(
                norm(sub(naive, expected.columns()[3])) > 1.,
                "fixture must expose amplified world-origin quantization"
            );
        }
        let second = SceneTransform {
            scale: [2., 3., 4.],
            ..changed
        };
        // Subsequent drafts reuse the frozen local cache and still compose the new complete TRS.
        let overrides = geometry.overrides(&snapshot, second).unwrap();
        for (draw, relative) in snapshot.projection.draws.iter().zip(relatives) {
            let expected = world_root * matrix(second) * relative;
            for i in 0..4 {
                close(overrides[&draw.id].columns()[i], expected.columns()[i]);
            }
        }
    }
}
