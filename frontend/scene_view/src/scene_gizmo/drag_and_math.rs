//! 场景变换手柄的拖拽手势求解、射线投影、四元数/矩阵运算与 2D 网格辅助绘制。

use super::*;

/// 冻结的一次操作手势；value 和反馈均为临时值，不执行作者写入。
pub(crate) struct TransformDrag {
    pub(super) projection: Projection,
    pub(super) pivot: V3,
    pub(super) original: SceneTransform,
    pub(super) inverse_parent: Affine3d,
    pub(super) operation: DragOperation,
    pub(super) handle: Handle,
    pub(super) value: SceneTransform,
    pub(super) local_translation_delta: V3,
    pub(super) last_world_translation_delta: V3,
    pub(super) accumulated_degrees: f64,
    pub(super) last_rotation_rad: f64,
    pub(super) last_rotation_world_axis: V3,
    pub(super) scale_factor: f64,
}

pub(super) enum DragOperation {
    Translate {
        constraint: Constraint,
        start: V3,
        space: Space,
    },
    Rotate {
        axis: usize,
        normal: V3,
        author_inverse: Affine3d,
        world_parent_axis: Option<V3>,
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
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn update(&mut self, point: Vec2) -> Result<SceneTransform, String> {
        self.update_with_snap(point, SnapConfig::default())
    }

    pub(crate) fn update_with_snap(
        &mut self,
        point: Vec2,
        snap: SnapConfig,
    ) -> Result<SceneTransform, String> {
        if !finite_pixel(point) {
            return Err("指针坐标不是有限值".into());
        }
        let mut value = self.original;
        match &mut self.operation {
            DragOperation::Translate {
                constraint,
                start,
                space,
            } => {
                let current = constraint.solve(self.projection.ray(point)?, self.pivot)?;
                let mut world_delta = sub(current, *start);
                let delta = match *space {
                    Space::World => {
                        if snap.enabled {
                            match self.handle {
                                Handle::Axis(axis) => {
                                    world_delta[axis] = SnapConfig::snap_value(
                                        world_delta[axis],
                                        snap.translate_step,
                                        true,
                                    );
                                }
                                Handle::Plane(a, b) => {
                                    world_delta[a] = SnapConfig::snap_value(
                                        world_delta[a],
                                        snap.translate_step,
                                        true,
                                    );
                                    world_delta[b] = SnapConfig::snap_value(
                                        world_delta[b],
                                        snap.translate_step,
                                        true,
                                    );
                                }
                                _ => {}
                            }
                        }
                        self.local_translation_delta = world_delta;
                        self.last_world_translation_delta = world_delta;
                        self.inverse_parent.transform_vector(world_delta)
                    }
                    Space::Local => {
                        let raw_delta = self.inverse_parent.transform_vector(world_delta);
                        let mut local_delta = rotation_inverse(self.original.rotation)?
                            .transform_vector(raw_delta);
                        let delta = if snap.enabled {
                            match self.handle {
                                Handle::Axis(axis) => {
                                    local_delta[axis] = SnapConfig::snap_value(
                                        local_delta[axis],
                                        snap.translate_step,
                                        true,
                                    );
                                }
                                Handle::Plane(a, b) => {
                                    local_delta[a] = SnapConfig::snap_value(
                                        local_delta[a],
                                        snap.translate_step,
                                        true,
                                    );
                                    local_delta[b] = SnapConfig::snap_value(
                                        local_delta[b],
                                        snap.translate_step,
                                        true,
                                    );
                                }
                                _ => {}
                            }
                            Affine3d::from_scale_rotation_translation(
                                [1.; 3],
                                self.original.rotation,
                                [0.; 3],
                            )
                            .transform_vector(local_delta)
                        } else {
                            raw_delta
                        };
                        self.local_translation_delta = local_delta;
                        self.last_world_translation_delta = if snap.enabled {
                            inverse_linear(self.inverse_parent)
                                .map(|parent| parent.transform_vector(delta))
                                .unwrap_or(world_delta)
                        } else {
                            world_delta
                        };
                        delta
                    }
                };
                if delta != [0.; 3] {
                    value.translation = add(value.translation, delta);
                }
            }
            DragOperation::Rotate {
                axis,
                normal,
                author_inverse,
                world_parent_axis,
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
                let effective_total = snap.snap_rotation_radians(total, None);
                // 重复同值采样和精确整圈保留原始位，
                // 包括有意保留的负四元数符号。
                let reduced = effective_total.sin().atan2(effective_total.cos());
                if reduced.abs() > 1e-10 && !(effective_total == 0. && angle == *initial) {
                    value.rotation = if let Some(rot_axis) = *world_parent_axis {
                        let sin_half = (reduced * 0.5).sin();
                        let delta = [
                            rot_axis[0] * sin_half,
                            rot_axis[1] * sin_half,
                            rot_axis[2] * sin_half,
                            (reduced * 0.5).cos(),
                        ];
                        normalize_quaternion(quaternion_product(delta, self.original.rotation))?
                    } else {
                        let mut delta = [0., 0., 0., (reduced * 0.5).cos()];
                        delta[*axis] = (reduced * 0.5).sin();
                        normalize_quaternion(quaternion_product(self.original.rotation, delta))?
                    };
                }
                value.validate().map_err(|e| e.to_string())?;
                *previous = angle;
                *accumulated = total;
                self.accumulated_degrees = effective_total.to_degrees();
                self.last_rotation_rad = effective_total;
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
                let raw_factor = bounded_scale_factor(self.original.scale, Some(*axis), exponent)?;
                let factor = if snap.enabled {
                    snap.snap_scale_factor(raw_factor, None).max(MIN_SCALE_ABS)
                } else {
                    raw_factor
                };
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
                let raw_factor = bounded_scale_factor(self.original.scale, None, exponent)?;
                let factor = if snap.enabled {
                    snap.snap_scale_factor(raw_factor, None).max(MIN_SCALE_ABS)
                } else {
                    raw_factor
                };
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
                let delta = self.local_translation_delta[axis];
                format!("平移 {} · Δ {:+.3}", self.handle.label(), delta)
            }
            Handle::Plane(a, b) => {
                let delta = self.local_translation_delta;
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

pub(super) fn bounded_scale_factor(scale: V3, axis: Option<usize>, exponent: f64) -> Result<f64, String> {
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
        // 已有的更小作者缩放合法；本次拖动以其初值为下界，
        // 按下或拖回起点不能引入跳变。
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

/// 在真实世界平面中求交，再在作者局部坐标中度量；
/// 显式求逆 P 和 R 以保留父级非均匀/负缩放与剪切。
pub(super) fn rotation_angle(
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
pub(super) fn ring_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    }
}
pub(super) fn rotation_inverse(rotation: [f64; 4]) -> Result<Affine3d, String> {
    // SceneTransform 容许微小四元数长度误差，因此存储矩阵未必完全正交，
    // 共轭或转置不等于精确逆矩阵。
    inverse_linear(Affine3d::from_scale_rotation_translation(
        [1.; 3], rotation, [0.; 3],
    ))
    .ok_or_else(|| "作者旋转矩阵不可逆".into())
}
pub(super) fn quaternion_product(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}
pub(super) fn normalize_quaternion(value: [f64; 4]) -> Result<[f64; 4], String> {
    let length = value.into_iter().fold(0_f64, |sum, v| sum.hypot(v));
    if !length.is_finite() || length < 1e-15 {
        return Err("旋转四元数不可解".into());
    }
    Ok(value.map(|v| v / length))
}

#[derive(Clone, Copy)]
/// 相机相对的双精度射线，使用偏移坐标减少大世界位置的精度损失。
pub(super) struct Ray {
    origin: V3,
    direction: V3,
}
pub(super) enum Constraint {
    Axis(V3),
    Plane(V3),
}
impl Constraint {
    pub(super) fn solve(&self, ray: Ray, pivot: V3) -> Result<V3, String> {
        let offset = sub(ray.origin, pivot);
        let result = match *self {
            Self::Axis(axis) => {
                let cosine = dot(ray.direction, axis);
                let sine2 = 1. - cosine * cosine;
                if sine2 < MIN_AXIS_SIN2 {
                    return Err("该轴接近观察方向，无法可靠平移；请旋转视图".into());
                }
                let amount = (dot(offset, axis) - cosine * dot(offset, ray.direction)) / sine2;
                // 返回偏移量，而非巨大的绝对世界点。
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
/// 冻结相机投影、逆矩阵与视口尺寸，统一屏幕位置和局部手势求解。
pub(super) struct Projection {
    matrix: M4,
    inverse: M4,
    size: Vec2,
}
impl Projection {
    pub(super) fn new(camera: StaticCamera, size: Vec2) -> Result<Self, String> {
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
    pub(super) fn project(&self, point: V3) -> Option<(Vec2, f64)> {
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
    pub(super) fn unproject(&self, point: Vec2, depth: f64) -> Result<V3, String> {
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
    pub(super) fn ray(&self, point: Vec2) -> Result<Ray, String> {
        let origin = self.unproject(point, 0.)?;
        // 内部深度足以恢复射线方向，并支持无限远平面。
        let end = self.unproject(point, 0.5)?;
        let direction = normalize(sub(end, origin)).ok_or("相机射线退化")?;
        Ok(Ray { origin, direction })
    }
}

pub(super) fn ancestor_world(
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

/// 只对父变换线性部分求逆，向量增量不能包含其平移。
pub(super) fn inverse_linear(value: Affine3d) -> Option<Affine3d> {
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
    // 与缩放相关的条件估计也拒绝极端各向异性父级。
    let max = [norm(a), norm(b), norm(c)]
        .into_iter()
        .fold(0_f64, f64::max);
    let inv_max = inverse.columns()[..3]
        .iter()
        .map(|v| norm(*v))
        .fold(0_f64, f64::max);
    (inverse.is_finite() && max * inv_max < 1e8).then_some(inverse)
}

pub(super) fn inverse4(matrix: M4) -> Option<M4> {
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
    let result = std::array::from_fn(|col| std::array::from_fn(|row| augmented[row][col + 4]));
    result
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(result)
}
pub(super) fn matrix_vector(matrix: M4, value: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|row| (0..4).map(|col| matrix[col][row] * value[col]).sum())
}
pub(super) fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub(super) fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn mul(a: V3, scalar: f64) -> V3 {
    a.map(|v| v * scalar)
}
pub(super) fn dot(a: V3, b: V3) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}
pub(super) fn norm(a: V3) -> f64 {
    a[0].hypot(a[1]).hypot(a[2])
}
pub(super) fn finite(a: V3) -> bool {
    a.iter().all(|v| v.is_finite())
}
pub(super) fn normalize(a: V3) -> Option<V3> {
    let length = norm(a);
    (length.is_finite() && length > 1e-15).then(|| mul(a, 1. / length))
}
pub(super) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(super) fn finite_pixel(p: Vec2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}
pub(super) fn pixel_distance(a: Vec2, b: Vec2) -> f64 {
    (a.x as f64 - b.x as f64).hypot(a.y as f64 - b.y as f64)
}
pub(super) fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let length2 = dx * dx + dy * dy;
    if length2 <= 1e-12 {
        return pixel_distance(p, a);
    }
    let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / length2).clamp(0., 1.);
    ((p.x - a.x) as f64 - t * dx).hypot((p.y - a.y) as f64 - t * dy)
}
pub(super) fn triangle_area(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    (b.x - a.x) as f64 * (c.y - a.y) as f64 - (b.y - a.y) as f64 * (c.x - a.x) as f64
}
pub(super) fn inside_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let signs = [
        triangle_area(a, b, p),
        triangle_area(b, c, p),
        triangle_area(c, a, p),
    ];
    signs.iter().all(|v| *v >= 0.) || signs.iter().all(|v| *v <= 0.)
}
pub(super) fn handle_color(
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
pub(super) fn triangle(mesh: &mut GizmoMesh, points: [Vec2; 3], color: [f32; 4]) {
    if !points.iter().copied().all(finite_pixel) {
        return;
    }
    mesh.vertices.extend(points.map(|p| GizmoVertex {
        position: [p.x, p.y],
        color,
    }));
}
pub(super) fn square(mesh: &mut GizmoMesh, center: Vec2, radius: f32, color: [f32; 4]) {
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
pub(super) fn axis_label(mesh: &mut GizmoMesh, axis: usize, origin: Vec2, color: [f32; 4]) {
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
pub(super) fn outlined_line(mesh: &mut GizmoMesh, a: Vec2, b: Vec2, width: f64, color: [f32; 4]) {
    // 窄暗色外缘使三条轴在明亮模型材质上仍清晰。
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
pub(super) fn line(mesh: &mut GizmoMesh, a: Vec2, b: Vec2, width: f64, color: [f32; 4]) {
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

