//! 键盘启动的对象变换。相机、父级和初值在一次操作内冻结。

use super::*;
use drag_and_math::{normalize_quaternion, quaternion_product};
use eui_components::{ViewportTransformAxis as Axis, ViewportTransformKind as Kind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Lock {
    #[default]
    Free,
    Axis {
        axis: Axis,
        local: bool,
    },
    Plane {
        axis: Axis,
        local: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum ModalDelta {
    Identity,
    Translate {
        world_delta: V3,
    },
    Rotate {
        world_axis: V3,
        angle_rad: f64,
        local_axis: Option<usize>,
    },
    Scale {
        factor: f64,
        lock: Lock,
    },
}

pub struct ModalTransform {
    kind: Kind,
    original: SceneTransform,
    parent_inverse: Affine3d,
    local_axes: [V3; 3],
    projection: Projection,
    pivot: V3,
    pixel: Vec2,
    depth: f64,
    view_normal: V3,
    world_per_pixel: f64,
    start: Vec2,
    point: Vec2,
    lock: Lock,
    numeric: String,
    value: Result<SceneTransform, String>,
}

impl Geometry {
    pub(crate) fn begin_modal(
        &self,
        kind: Kind,
        camera: StaticCamera,
        size: Vec2,
        start: Vec2,
        pivot_world: Option<V3>,
    ) -> Result<ModalTransform, String> {
        ModalTransform::new_with_pivot(
            kind,
            self.original,
            self.parent,
            camera,
            size,
            start,
            pivot_world,
        )
    }
}

impl ModalTransform {
    pub fn new(
        kind: Kind,
        original: SceneTransform,
        parent: Affine3d,
        camera: StaticCamera,
        size: Vec2,
        start: Vec2,
    ) -> Result<Self, String> {
        Self::new_with_pivot(kind, original, parent, camera, size, start, None)
    }

    pub(crate) fn new_with_pivot(
        kind: Kind,
        original: SceneTransform,
        parent: Affine3d,
        camera: StaticCamera,
        size: Vec2,
        start: Vec2,
        pivot_world: Option<V3>,
    ) -> Result<Self, String> {
        original.validate().map_err(|error| error.to_string())?;
        let parent_inverse = inverse_linear(parent).ok_or("父变换不可逆或接近奇异")?;
        let rotation =
            Affine3d::from_scale_rotation_translation([1.; 3], original.rotation, [0.; 3]);
        let [x, y, z, _] = (parent * rotation).columns();
        let local_axes = [x, y, z].map(|axis| normalize(axis).unwrap_or([0.; 3]));
        let projection = Projection::new(camera, size)?;
        let pivot_point = pivot_world.unwrap_or_else(|| parent.transform_point(original.translation));
        let author_pivot = sub(pivot_point, camera.origin);
        let (pixel, depth) = projection
            .project(author_pivot)
            .unwrap_or((size * 0.5, 0.5));
        // 枢轴超出裁剪范围时，用视口中央的参考平面求鼠标增量。
        // 数值变换仍从原始作者位置、旋转和缩放开始计算。
        let pivot = projection.unproject(pixel, depth)?;
        let right = sub(
            projection.unproject(pixel + Vec2::new(32., 0.), depth)?,
            pivot,
        );
        Ok(Self {
            kind,
            original,
            parent_inverse,
            local_axes,
            projection,
            pivot,
            pixel,
            depth,
            view_normal: mul(camera.forward, -1.),
            world_per_pixel: norm(right) / 32.,
            start,
            point: start,
            lock: Lock::Free,
            numeric: String::new(),
            value: Ok(original),
        })
    }

    pub fn constrain(&mut self, axis: Axis, plane: bool) {
        let constructor: fn(Axis, bool) -> Lock = if plane && self.kind != Kind::Rotate {
            |axis, local| Lock::Plane { axis, local }
        } else {
            |axis, local| Lock::Axis { axis, local }
        };
        self.lock = if self.lock == constructor(axis, false) {
            constructor(axis, true)
        } else if self.lock == constructor(axis, true) {
            Lock::Free
        } else {
            constructor(axis, false)
        };
        self.recompute();
    }

    pub fn numeric(&mut self, ch: char) {
        if self.numeric.len() < 32 && (ch.is_ascii_digit() || matches!(ch, '.' | '-' | '+')) {
            let sign = matches!(ch, '-' | '+');
            if sign && self.numeric.starts_with(['-', '+']) {
                self.numeric.remove(0);
            }
            if sign {
                self.numeric.insert(0, ch);
            } else if ch != '.' || !self.numeric.contains('.') {
                self.numeric.push(ch);
            }
            self.recompute();
        }
    }

    pub fn backspace(&mut self) {
        self.numeric.pop();
        self.recompute();
    }

    pub fn update(&mut self, position: Vec2) {
        if finite_pixel(position) {
            self.point = position;
            self.recompute();
        }
    }

    pub fn candidate(&self) -> Option<SceneTransform> {
        self.value
            .as_ref()
            .ok()
            .copied()
            .filter(|value| *value != self.original)
    }

    pub fn value(&self) -> Result<SceneTransform, &str> {
        self.value.as_ref().copied().map_err(String::as_str)
    }

    /// 约束期间在对象枢轴处画出轴线，使用当前的全局或局部方向。
    pub(crate) fn draw_constraint(&self, mesh: &mut GizmoMesh, size: Vec2, colors: &GuideColors) {
        let draw = |mesh: &mut GizmoMesh, axis: Axis, local| {
            let direction = self.axis(axis, local);
            let step = mul(direction, self.world_per_pixel * 32.);
            let projected = self
                .projection
                .project(add(self.pivot, step))
                .or_else(|| self.projection.project(sub(self.pivot, step)));
            let Some((end, _)) = projected else { return };
            let delta = end - self.pixel;
            let length = delta.length();
            if !length.is_finite() || length < 1e-3 {
                return;
            }
            let span = (delta / length) * (size.length() + (self.pixel - size * 0.5).length());
            let index = axis.index();
            let color = colors.axes[index].map(|v| v * 0.9);
            line(mesh, self.pixel - span, self.pixel + span, 1.5, color);
        };
        match self.lock {
            Lock::Free => {}
            Lock::Axis { axis, local } => draw(mesh, axis, local),
            Lock::Plane { axis, local } => {
                for in_plane in [Axis::X, Axis::Y, Axis::Z] {
                    if in_plane != axis {
                        draw(mesh, in_plane, local);
                    }
                }
            }
        }
    }

    pub fn feedback(&self) -> String {
        let operation = match self.kind {
            Kind::Move => "平移",
            Kind::Rotate => "旋转",
            Kind::Scale => "缩放",
        };
        let axis_name = ["X", "Y", "Z"];
        let plane_name = ["YZ", "XZ", "XY"];
        let axis_mode = |local| if local { "局部" } else { "全局" };
        let constraint = match self.lock {
            Lock::Free => "自由".into(),
            Lock::Axis { axis, local } => {
                format!("{} {}", axis_mode(local), axis_name[axis.index()])
            }
            Lock::Plane { axis, local } => {
                format!("{} {}", axis_mode(local), plane_name[axis.index()])
            }
        };
        let value = if self.numeric.is_empty() {
            String::new()
        } else {
            format!(" · {}", self.numeric)
        };
        let hint = self
            .value
            .as_ref()
            .err()
            .map_or("左键或回车确认，Esc 取消", String::as_str);
        format!("{operation} · {constraint}{value}\n{hint}")
    }

    fn recompute(&mut self) {
        self.value = self.solve();
    }

    fn solve(&self) -> Result<SceneTransform, String> {
        let number = if self.numeric.is_empty() {
            if self.point == self.start {
                return Ok(self.original);
            }
            None
        } else {
            Some(self.numeric.parse::<f64>().map_err(|_| "请输入完整数值")?)
        };
        let mut value = self.original;
        match self.kind {
            Kind::Move => {
                let delta = self.translation(number)?;
                value.translation = add(
                    value.translation,
                    self.parent_inverse.transform_vector(delta),
                );
            }
            Kind::Rotate => {
                let normal = match self.lock {
                    Lock::Axis { axis, local } => self.axis(axis, local),
                    _ => self.view_normal,
                };
                let angle = number
                    .map(f64::to_radians)
                    .unwrap_or_else(|| self.rotation(normal));
                let reduced = angle.sin().atan2(angle.cos());
                if reduced.abs() > 1e-10 {
                    let axis = normalize(self.parent_inverse.transform_vector(normal))
                        .ok_or("旋转轴无法转换到父级空间")?;
                    let (sin, cos) = (reduced * 0.5).sin_cos();
                    let [x, y, z] = mul(axis, sin);
                    value.rotation =
                        normalize_quaternion(quaternion_product([x, y, z, cos], value.rotation))?;
                }
            }
            Kind::Scale => {
                let factor = number.unwrap_or_else(|| self.scale_factor());
                if !factor.is_finite() || factor == 0. {
                    return Err("缩放比例必须为非零有限值".into());
                }
                self.scale(&mut value, factor);
            }
        }
        value.validate().map_err(|error| error.to_string())?;
        Ok(value)
    }

    /// 计算当前模态状态对应的世界空间增量，供多选对象同步求解。
    pub(crate) fn delta(&self) -> Result<ModalDelta, String> {
        let number = if self.numeric.is_empty() {
            if self.point == self.start {
                return Ok(ModalDelta::Identity);
            }
            None
        } else {
            Some(self.numeric.parse::<f64>().map_err(|_| "请输入完整数值")?)
        };
        match self.kind {
            Kind::Move => Ok(ModalDelta::Translate {
                world_delta: self.translation(number)?,
            }),
            Kind::Rotate => {
                let (world_axis, local_axis) = match self.lock {
                    Lock::Axis { axis, local } => {
                        (self.axis(axis, local), local.then_some(axis.index()))
                    }
                    _ => (self.view_normal, None),
                };
                let angle_rad = number
                    .map(f64::to_radians)
                    .unwrap_or_else(|| self.rotation(world_axis));
                Ok(ModalDelta::Rotate {
                    world_axis,
                    angle_rad,
                    local_axis,
                })
            }
            Kind::Scale => {
                let factor = number.unwrap_or_else(|| self.scale_factor());
                if !factor.is_finite() || factor == 0. {
                    return Err("缩放比例必须为非零有限值".into());
                }
                Ok(ModalDelta::Scale {
                    factor,
                    lock: self.lock,
                })
            }
        }
    }

    pub(crate) fn axis(&self, axis: Axis, local: bool) -> V3 {
        let index = axis.index();
        if local {
            self.local_axes[index]
        } else {
            std::array::from_fn(|i| if i == index { 1. } else { 0. })
        }
    }

    pub(crate) fn plane_normal(&self, axis: Axis, local: bool) -> V3 {
        let index = axis.index();
        if !local {
            return self.axis(axis, false);
        }
        normalize(cross(
            self.local_axes[(index + 1) % 3],
            self.local_axes[(index + 2) % 3],
        ))
        .unwrap_or_else(|| self.axis(axis, true))
    }

    fn translation(&self, number: Option<f64>) -> Result<V3, String> {
        let screen_delta = || -> Result<V3, String> {
            Ok(sub(
                self.projection.unproject(self.point, self.depth)?,
                self.projection.unproject(self.start, self.depth)?,
            ))
        };
        let solve = |constraint: Constraint| -> Result<V3, String> {
            let start = constraint.solve(self.projection.ray(self.start)?, self.pivot)?;
            let point = constraint.solve(self.projection.ray(self.point)?, self.pivot)?;
            Ok(sub(point, start))
        };
        match self.lock {
            Lock::Axis { axis, local } => {
                let axis = self.axis(axis, local);
                if let Some(amount) = number {
                    return Ok(mul(axis, amount));
                }
                solve(Constraint::Axis(axis)).or_else(|_| {
                    Ok(mul(
                        axis,
                        f64::from(self.point.x - self.start.x) * self.world_per_pixel,
                    ))
                })
            }
            Lock::Plane { axis, local } => {
                let normal = self.plane_normal(axis, local);
                let reject = |delta| sub(delta, mul(normal, dot(delta, normal)));
                if let Some(amount) = number {
                    let first = if axis == Axis::X { Axis::Y } else { Axis::X };
                    let direction = self.axis(first, local);
                    return Ok(mul(direction, amount));
                }
                solve(Constraint::Plane(normal)).or_else(|_| screen_delta().map(reject))
            }
            Lock::Free => match number {
                Some(amount) => Ok([amount, 0., 0.]),
                None => screen_delta(),
            },
        }
    }

    fn rotation(&self, normal: V3) -> f64 {
        let ray_hit = |point| {
            let ray = self.projection.ray(point).ok()?;
            let direction = Constraint::Plane(normal).solve(ray, self.pivot).ok()?;
            normalize(direction)
        };
        if let Some((start, end)) = ray_hit(self.start).zip(ray_hit(self.point)) {
            return dot(normal, cross(start, end)).atan2(dot(start, end));
        }
        f64::from(self.point.x - self.start.x) / AXIS_PIXELS
    }

    fn scale_factor(&self) -> f64 {
        let initial = self.start - self.pixel;
        let current = self.point - self.pixel;
        let factor = if initial.length() >= 8. {
            let direction = if initial.dot(current) < 0. { -1. } else { 1. };
            f64::from(current.length() / initial.length()) * direction
        } else {
            1. + f64::from(self.point.x - self.start.x) / AXIS_PIXELS
        };
        factor
            .abs()
            .clamp(MIN_SCALE_ABS, MAX_SCALE_FACTOR)
            .copysign(factor)
    }

    fn scale(&self, value: &mut SceneTransform, factor: f64) {
        for (index, scale) in value.scale.iter_mut().enumerate() {
            let weight = match self.lock {
                Lock::Free => 1.,
                Lock::Axis { axis, local: true } => u8::from(index == axis.index()).into(),
                Lock::Plane { axis, local: true } => u8::from(index != axis.index()).into(),
                // 作品只存 TRS。将全局缩放投影到各局部轴，避免写入剪切矩阵。
                Lock::Axis { axis, local: false } => self.local_axes[index][axis.index()].powi(2),
                Lock::Plane { axis, local: false } => self.local_axes[index]
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| *i != axis.index())
                    .map(|(_, component)| component * component)
                    .sum(),
            };
            *scale *= 1. + (factor - 1.) * weight;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::three_d::OrbitCamera;

    #[test]
    fn constraint_lines_follow_the_active_axes() {
        let size = Vec2::new(800., 600.);
        let mut orbit = OrbitCamera::default();
        orbit.set_standard_view(render::three_d::StandardView::Front);
        let camera = orbit.camera(size).unwrap();
        let mut modal = ModalTransform::new(
            Kind::Move,
            SceneTransform::default(),
            Affine3d::IDENTITY,
            camera,
            size,
            size * 0.5,
        )
        .unwrap();
        let mut mesh = GizmoMesh::default();
        modal.draw_constraint(&mut mesh, size, &GuideColors::default());
        assert!(mesh.vertices.is_empty());
        modal.constrain(Axis::X, false);
        modal.draw_constraint(&mut mesh, size, &GuideColors::default());
        let one_axis = mesh.vertices.len();
        assert!(one_axis > 0);
        mesh.vertices.clear();
        modal.constrain(Axis::Z, true);
        modal.draw_constraint(&mut mesh, size, &GuideColors::default());
        assert_eq!(mesh.vertices.len(), 2 * one_axis);
    }

    #[test]
    fn rotated_object_guides_follow_local_axes_and_both_axes_of_each_plane() {
        let size = Vec2::new(800., 600.);
        let camera = OrbitCamera::default().camera(size).unwrap();
        let original = SceneTransform {
            rotation: normalize_quaternion([0.2, 0.3, 0.4, 1.]).unwrap(),
            ..Default::default()
        };
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            let mut modal = ModalTransform::new(
                Kind::Move,
                original,
                Affine3d::IDENTITY,
                camera,
                size,
                size * 0.5,
            )
            .unwrap();
            let mut global = GizmoMesh::default();
            modal.constrain(axis, false);
            modal.draw_constraint(&mut global, size, &GuideColors::default());
            let mut local = GizmoMesh::default();
            modal.constrain(axis, false);
            modal.draw_constraint(&mut local, size, &GuideColors::default());
            assert!(!global.vertices.is_empty());
            assert_eq!(global.vertices.len(), local.vertices.len());
            assert_eq!(global.vertices[0].color, local.vertices[0].color);
            assert_ne!(global.vertices[0].position, local.vertices[0].position);

            let mut plane = GizmoMesh::default();
            modal.constrain(axis, true);
            modal.draw_constraint(&mut plane, size, &GuideColors::default());
            assert_eq!(plane.vertices.len(), 2 * global.vertices.len());
            assert_ne!(
                plane.vertices[0].color,
                plane.vertices[global.vertices.len()].color
            );
        }
    }

    #[test]
    fn numeric_locks_preserve_author_space_and_invalid_input_cannot_confirm() {
        let size = Vec2::new(800., 600.);
        let camera = OrbitCamera::default().camera(size).unwrap();
        let start = size * 0.5;
        let parent =
            Affine3d::from_scale_rotation_translation([2., 3., 1.], [0., 0., 0., 1.], [0.; 3]);
        let mut movement = ModalTransform::new(
            Kind::Move,
            SceneTransform::default(),
            parent,
            camera,
            size,
            start,
        )
        .unwrap();
        movement.constrain(Axis::X, false);
        movement.numeric('4');
        assert_eq!(movement.candidate().unwrap().translation, [2., 0., 0.]);

        let mut rotation = ModalTransform::new(
            Kind::Rotate,
            SceneTransform::default(),
            parent,
            camera,
            size,
            start,
        )
        .unwrap();
        rotation.constrain(Axis::Z, false);
        rotation.numeric('9');
        rotation.numeric('0');
        let quaternion = rotation.candidate().unwrap().rotation;
        assert!((quaternion[2] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-10);

        let mut scale = ModalTransform::new(
            Kind::Scale,
            SceneTransform::default(),
            parent,
            camera,
            size,
            start,
        )
        .unwrap();
        scale.constrain(Axis::Y, true);
        scale.numeric('2');
        assert_eq!(scale.candidate().unwrap().scale, [2., 1., 2.]);
        scale.backspace();
        scale.numeric('0');
        assert!(scale.value().is_err());
        assert!(scale.candidate().is_none());
    }
}
