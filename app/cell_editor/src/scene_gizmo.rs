//! Scene-local manipulation math. This module owns no author state, controller, or UI widget.
//! Rays and pivots stay camera-relative in f64; author changes are local TRS translations.
use std::collections::{BTreeMap, BTreeSet};

use cell_3d::{
    document::{SceneDocument, SceneEntityId, SceneTransform},
    projection::{DrawIdentity, ProjectedEntityId},
};
use math::{Vec2, core::Affine3d};
use render::three_d::{GizmoMesh, GizmoVertex, StaticCamera};
use scene_editor::SceneResourceSnapshot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    #[default]
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handle {
    Axis(usize),
    Plane(usize, usize),
}
impl Handle {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Axis(0) => "X",
            Self::Axis(1) => "Y",
            Self::Axis(2) => "Z",
            Self::Plane(0, 1) => "XY",
            Self::Plane(0, 2) => "XZ",
            Self::Plane(1, 2) => "YZ",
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
        })
    }

    /// Only the visible pivot changes during a draft; the drag solver keeps its frozen geometry.
    pub(crate) fn with_translation(&self, transform: SceneTransform) -> Result<Self, String> {
        transform.validate().map_err(|e| e.to_string())?;
        let delta = self.translation_delta(transform)?;
        let mut result = self.clone();
        result.pivot = add(self.pivot, delta);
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

    pub(crate) fn hit(&self, point: Vec2) -> Option<Handle> {
        if !finite_pixel(point) {
            return None;
        }
        // Small plane squares win inside their actual polygon. Axis regions are wider than ink.
        for (a, b) in PLANES {
            if let Some(corners) = self.plane_pixels(a, b) {
                if inside_triangle(point, corners[0], corners[1], corners[2])
                    || inside_triangle(point, corners[0], corners[2], corners[3])
                {
                    return Some(Handle::Plane(a, b));
                }
            }
        }
        let start = self.projection.project(self.pivot)?.0;
        let mut nearest = None;
        let mut distance = HIT_PIXELS;
        for axis in 0..3 {
            let Some(end) = self.axis_pixel(axis) else {
                continue;
            };
            // Axes that collapse into the center have no meaningful screen-space hit target.
            if pixel_distance(start, end) < 12. {
                continue;
            }
            let d = segment_distance(point, start, end);
            if d < distance {
                distance = d;
                nearest = Some(Handle::Axis(axis));
            }
        }
        nearest
    }

    pub(crate) fn begin(&self, handle: Handle, point: Vec2) -> Result<TranslationDrag, String> {
        let constraint = match handle {
            Handle::Axis(axis) if axis < 3 => Constraint::Axis(self.axes[axis]),
            Handle::Plane(a, b) if a < b && b < 3 => Constraint::Plane(
                normalize(cross(self.axes[a], self.axes[b])).ok_or("局部平面接近退化")?,
            ),
            _ => return Err("无效手柄".into()),
        };
        let start = constraint.solve(self.projection.ray(point)?, self.pivot)?;
        Ok(TranslationDrag {
            projection: self.projection.clone(),
            pivot: self.pivot,
            original: self.original,
            inverse_parent: self.inverse_parent,
            constraint,
            start,
        })
    }

    /// Translate every expanded descendant draw, preserving model-node offsets and all linear
    /// terms. No inverse of the selected world matrix and no huge world-position subtraction.
    pub(crate) fn overrides(
        &self,
        snapshot: &SceneResourceSnapshot,
        transform: SceneTransform,
    ) -> Result<BTreeMap<DrawIdentity, Affine3d>, String> {
        let delta = self.translation_delta(transform)?;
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
                columns[3] = add(columns[3], delta);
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
        mesh
    }

    fn translation_delta(&self, transform: SceneTransform) -> Result<V3, String> {
        transform.validate().map_err(|e| e.to_string())?;
        if transform.rotation != self.original.rotation || transform.scale != self.original.scale {
            return Err("平移预览不能修改旋转或缩放".into());
        }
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

pub(crate) struct TranslationDrag {
    projection: Projection,
    pivot: V3,
    original: SceneTransform,
    inverse_parent: Affine3d,
    constraint: Constraint,
    start: V3,
}
impl TranslationDrag {
    pub(crate) fn update(&mut self, point: Vec2) -> Result<SceneTransform, String> {
        let current = self
            .constraint
            .solve(self.projection.ray(point)?, self.pivot)?;
        let delta = self
            .inverse_parent
            .transform_vector(sub(current, self.start));
        let mut value = self.original;
        value.translation = add(value.translation, delta);
        value.validate().map_err(|e| e.to_string())?;
        Ok(value)
    }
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
        let draft = geometry.with_translation(moved).unwrap();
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
}
