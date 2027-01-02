//! 持有刚性网格、发射器和力场参数，并生成求解器使用的世界坐标快照。

use std::sync::Arc;

use super::{
    mesh_collider::MeshCollider,
    mesh_surface::MeshSurface,
    options::{self, Emission, EmitterOptions, ExplosionOptions, ForceOptions, Vec3},
};
use anyhow::{Context, Result, ensure};

pub type ObjectId = u64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigidTransform([[f64; 4]; 4]);

impl Default for RigidTransform {
    fn default() -> Self {
        Self(std::array::from_fn(|column| {
            std::array::from_fn(|row| f64::from(column == row))
        }))
    }
}

impl RigidTransform {
    /// 列主序仿射矩阵只接受正交旋转和平移，排除缩放、剪切及镜像。
    pub fn new(columns: [[f64; 4]; 4]) -> Result<Self> {
        ensure!(
            columns.iter().flatten().all(|value| value.is_finite()),
            "刚性变换必须有限"
        );
        ensure!(
            columns[0][3] == 0.0
                && columns[1][3] == 0.0
                && columns[2][3] == 0.0
                && columns[3][3] == 1.0,
            "刚性变换必须是仿射矩阵"
        );
        // 矩阵构造、欧拉角构造和平移构造使用同一世界坐标范围。
        ensure!(
            columns[3][..3]
                .iter()
                .all(|value| (-1e6..=1e6).contains(value)),
            "世界坐标必须在 -1000000 到 1000000 之间"
        );
        let dot = |a: usize, b: usize| {
            (0..3)
                .map(|axis| columns[a][axis] * columns[b][axis])
                .sum::<f64>()
        };
        for a in 0..3 {
            for b in a..3 {
                ensure!(
                    (dot(a, b) - f64::from(a == b)).abs() <= 1e-5,
                    "刚性变换不允许缩放或剪切"
                );
            }
        }
        let [a, b, c, _] = columns;
        let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        ensure!((det - 1.0).abs() <= 1e-5, "刚性变换不允许镜像");
        Ok(Self(columns))
    }

    pub fn translation(value: Vec3) -> Result<Self> {
        options::vector(value, "世界坐标", -1e6, 1e6)?;
        let mut result = Self::default();
        result.0[3] = [value[0] as f64, value[1] as f64, value[2] as f64, 1.0];
        Ok(result)
    }

    pub fn euler_xyz(position: Vec3, rotation: Vec3) -> Result<Self> {
        options::vector(position, "发射器位置", -1e6, 1e6)?;
        options::vector(rotation, "发射器旋转角度", -360.0, 360.0)?;
        let [(sx, cx), (sy, cy), (sz, cz)] =
            rotation.map(|deg| f64::from(deg).to_radians().sin_cos());
        let [x, y, z] = position.map(f64::from);
        Self::new([
            [cy * cz, cx * sz + sx * sy * cz, sx * sz - cx * sy * cz, 0.0],
            [
                -cy * sz,
                cx * cz - sx * sy * sz,
                sx * cz + cx * sy * sz,
                0.0,
            ],
            [sy, -sx * cy, cx * cy, 0.0],
            [x, y, z, 1.0],
        ])
    }

    pub(super) fn rotated_world(mut self, axis: usize, degrees: f32) -> Self {
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let y = (axis + 1) % 3;
        let z = (axis + 2) % 3;
        for column in &mut self.0[..3] {
            (column[y], column[z]) = (
                column[y] * cos - column[z] * sin,
                column[y] * sin + column[z] * cos,
            );
        }
        self
    }

    pub(super) fn angles_xyz(self) -> Vec3 {
        let [x, y, z, _] = self.0;
        let pitch = z[0].clamp(-1.0, 1.0).asin();
        let (roll, yaw) = if z[0].abs() < 1.0 - 1e-10 {
            ((-z[1]).atan2(z[2]), (-y[0]).atan2(x[0]))
        } else {
            (y[2].atan2(y[1]), 0.0)
        };
        [roll, pitch, yaw].map(|angle| angle.to_degrees() as f32)
    }

    pub fn position(self) -> Vec3 {
        self.0[3][..3]
            .try_into()
            .map(|p: [f64; 3]| p.map(|v| v as f32))
            .expect("三维平移")
    }

    /// 将发射器局部坐标转换到世界坐标，供辅助线和场景工具复用。
    pub fn transform_point(self, point: Vec3) -> Vec3 {
        self.point(point.map(f64::from)).map(|value| value as f32)
    }

    fn vector(self, vector: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|axis| {
            (0..3)
                .map(|column| self.0[column][axis] * vector[column])
                .sum()
        })
    }

    fn point(self, point: [f64; 3]) -> [f64; 3] {
        let direction = self.vector(point);
        std::array::from_fn(|axis| direction[axis] + self.0[3][axis])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_translation_respects_world_coordinate_limits() {
        let mut columns = RigidTransform::default().0;
        columns[3][0] = f64::MAX;
        assert!(RigidTransform::new(columns).is_err());
        columns[3][0] = 1_000_001.0;
        assert!(RigidTransform::new(columns).is_err());
        columns[3] = [-1_000_000.0, 0.0, 1_000_000.0, 1.0];
        assert_eq!(
            RigidTransform::new(columns).unwrap().position(),
            [-1_000_000.0, 0.0, 1_000_000.0]
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceSample {
    pub position: Vec3,
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub enum SourceShape {
    Sphere {
        radius: f32,
    },
    Mesh {
        area: f32,
        cell_size: f32,
        samples: std::sync::Arc<[SurfaceSample]>,
    },
}

/// 开场拖尾初场注入允许的最大轨迹段数。
pub const MAX_TRAIL_SEGMENTS: usize = 128;

/// 开场移动拖尾的一段历史轨迹，按起止位置、半径与年龄参数化。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailSegment {
    pub start: Vec3,
    pub end: Vec3,
    pub start_radius: f32,
    pub end_radius: f32,
    pub start_age: f32,
    pub end_age: f32,
    pub emission: Emission,
    pub velocity: Vec3,
    pub spread_rate: f32,
    pub turbulence: f32,
}

impl TrailSegment {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.start.iter().all(|v| v.is_finite()) && self.end.iter().all(|v| v.is_finite()),
            "拖尾轨迹端点坐标必须有限"
        );
        ensure!(
            self.start_radius.is_finite()
                && self.start_radius > 0.0
                && self.end_radius.is_finite()
                && self.end_radius > 0.0,
            "拖尾轨迹半径必须为正有限数"
        );
        ensure!(
            self.start_age.is_finite()
                && self.start_age >= 0.0
                && self.end_age.is_finite()
                && self.end_age >= 0.0,
            "拖尾轨迹年龄必须为非负有限数"
        );
        ensure!(
            self.velocity.iter().all(|v| v.is_finite()),
            "拖尾轨迹速度必须有限"
        );
        ensure!(
            self.spread_rate.is_finite() && (0.0..=10.0).contains(&self.spread_rate),
            "拖尾扩散速率无效"
        );
        ensure!(
            self.turbulence.is_finite() && (0.0..=4.0).contains(&self.turbulence),
            "拖尾扰动强度无效"
        );
        self.emission.validate()?;
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Source {
    pub id: ObjectId,
    pub shape: SourceShape,
    pub position: Vec3,
    pub previous_position: Option<Vec3>,
    pub previous_radius: Option<f32>,
    pub emission: Emission,
    pub velocity: Vec3,
    pub velocity_response: f32,
    pub outward_speed: f32,
    pub variation: Option<[f32; 2]>,
}

#[derive(Clone)]
pub(super) struct MeshEmitter {
    surface: MeshSurface,
    cell_size: f32,
    samples: std::sync::Arc<[SurfaceSample]>,
}

/// 连续发射的几何。盒体使用独立的三轴尺寸，其他形状使用发射器半径。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmitterShape {
    #[default]
    Sphere,
    Box,
    Disk,
    Torus,
    Mesh,
}

/// 临时预览的发射状态。持续和爆发各自保留发射量。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmitterPreview {
    pub options: EmitterOptions,
    pub position: Vec3,
    pub rotation: Vec3,
    pub shape: EmitterShape,
    pub size: Vec3,
    pub burst_mode: bool,
    pub burst: ExplosionOptions,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EmitterPreviewState {
    rotation: Vec3,
    shape: EmitterShape,
    size: Vec3,
    burst_mode: bool,
    burst: ExplosionOptions,
}

impl Default for EmitterPreviewState {
    fn default() -> Self {
        Self {
            rotation: [0.0; 3],
            shape: EmitterShape::Sphere,
            size: [1.0; 3],
            burst_mode: false,
            burst: ExplosionOptions::default(),
        }
    }
}

/// 可独立保存的发射网格，三角形使用发射器的局部坐标。
#[derive(Clone, Debug)]
pub struct EmitterMesh {
    pub triangles: Vec<[f64; 3]>,
    pub collides: bool,
}

#[derive(Clone)]
pub struct Emitter {
    id: ObjectId,
    options: EmitterOptions,
    transform: RigidTransform,
    mesh: Option<MeshEmitter>,
    preview: Option<EmitterPreviewState>,
    preview_geometry: Option<EmitterMesh>,
    preview_collider: Option<Collider>,
    sweep_previous: Option<(Vec3, f32)>,
}

impl Emitter {
    pub(super) fn duplicate(&self, id: ObjectId) -> Self {
        Self { id, ..self.clone() }
    }

    pub(crate) fn sphere(
        id: ObjectId,
        options: EmitterOptions,
        transform: RigidTransform,
    ) -> Result<Self> {
        Ok(Self {
            id,
            options: options.validate()?,
            transform,
            mesh: None,
            preview_geometry: None,
            preview_collider: None,
            sweep_previous: None,
            preview: Some(EmitterPreviewState {
                rotation: transform.angles_xyz(),
                ..EmitterPreviewState::default()
            }),
        })
    }

    pub(crate) fn mesh(
        id: ObjectId,
        options: EmitterOptions,
        transform: RigidTransform,
        positions: &[[f64; 3]],
        indices: Option<&[u32]>,
        cell_size: f32,
        seed: u32,
    ) -> Result<Self> {
        let mut emitter = Self::sphere(id, options, transform)?;
        let surface = MeshSurface::new(positions, indices, f64::from(cell_size), seed)?;
        let samples = Self::transform_samples(&surface, transform);
        emitter.preview = None;
        emitter.mesh = Some(MeshEmitter {
            surface,
            cell_size,
            samples,
        });
        Ok(emitter)
    }

    pub fn options(&self) -> EmitterOptions {
        self.options
    }

    pub(crate) fn swap_numeric_options(&mut self, options: &mut EmitterOptions) {
        std::mem::swap(&mut self.options.emission, &mut options.emission);
        std::mem::swap(&mut self.options.velocity, &mut options.velocity);
    }

    pub fn configure(&mut self, options: EmitterOptions) -> Result<()> {
        ensure!(
            self.mesh.is_none() || options.radius == self.options.radius,
            "网格发射器半径不可编辑"
        );
        self.options = options.validate()?;
        Ok(())
    }

    pub fn set_transform(&mut self, transform: RigidTransform) {
        if self.transform == transform {
            return;
        }
        self.transform = transform;
        if let Some(preview) = &mut self.preview {
            preview.rotation = transform.angles_xyz();
        }
        if let Some(collider) = &mut self.preview_collider {
            collider.set_transform(transform);
        }
        if let Some(mesh) = &mut self.mesh {
            mesh.samples = Self::transform_samples(&mesh.surface, transform);
        }
    }

    fn transform_samples(
        surface: &MeshSurface,
        transform: RigidTransform,
    ) -> std::sync::Arc<[SurfaceSample]> {
        surface
            .samples
            .iter()
            .map(|sample| SurfaceSample {
                position: transform.point(sample.position).map(|value| value as f32),
                weight: sample.weight as f32,
            })
            .collect()
    }

    pub fn preview(&self) -> Option<EmitterPreview> {
        let state = self.preview?;
        Some(EmitterPreview {
            options: self.options,
            position: self.position(),
            rotation: state.rotation,
            shape: state.shape,
            size: state.size,
            burst_mode: state.burst_mode,
            burst: state.burst,
        })
    }

    pub(crate) fn configure_preview(
        &mut self,
        preview: EmitterPreview,
        cell_size: f32,
        seed: u32,
        geometry: Option<EmitterMesh>,
    ) -> Result<()> {
        let previous = self
            .preview
            .ok_or_else(|| anyhow::anyhow!("外部网格发射器不支持形状预览替换"))?;
        let options = preview.options.validate()?;
        let burst = preview.burst.validate()?;
        options::vector(preview.size, "盒体发射尺寸", 0.01, 16.0)?;
        let transform = RigidTransform::euler_xyz(preview.position, preview.rotation)?;
        let geometry_changed = geometry.is_some()
            || previous.shape != preview.shape
            || match preview.shape {
                EmitterShape::Sphere => false,
                EmitterShape::Box | EmitterShape::Mesh => previous.size != preview.size,
                EmitterShape::Disk | EmitterShape::Torus => options.radius != self.options.radius,
            };
        if geometry_changed {
            let source = geometry.as_ref().or(self.preview_geometry.as_ref());
            let authored = Self::scaled_preview_triangles(source, preview.shape, preview.size);
            let mesh = Self::preview_mesh(
                preview.shape,
                preview.size,
                options.radius,
                transform,
                cell_size,
                seed,
                authored.as_deref(),
            )?;
            let collider = authored
                .as_deref()
                .filter(|_| source.is_some_and(|mesh| mesh.collides))
                .map(|triangles| Collider::mesh(triangles, None, transform))
                .transpose()?;
            self.mesh = mesh;
            self.preview_collider = collider;
            self.transform = transform;
        } else {
            self.set_transform(transform);
        }
        if let Some(geometry) = geometry {
            self.preview_geometry = Some(geometry);
        }
        self.options = options;
        self.preview = Some(EmitterPreviewState {
            rotation: preview.rotation,
            shape: preview.shape,
            size: preview.size,
            burst_mode: preview.burst_mode,
            burst,
        });
        Ok(())
    }

    pub(super) fn has_preview_mesh(&self) -> bool {
        self.preview_geometry.is_some()
    }

    pub(super) fn preview_collider_mut(&mut self) -> Option<&mut Collider> {
        if self.uses_burst() {
            return None;
        }
        self.preview_collider.as_mut()
    }

    fn scaled_preview_triangles(
        geometry: Option<&EmitterMesh>,
        shape: EmitterShape,
        size: Vec3,
    ) -> Option<Vec<[f64; 3]>> {
        let mesh = geometry?;
        (shape == EmitterShape::Mesh).then(|| Self::scale_triangles(&mesh.triangles, size))
    }

    fn scale_triangles(triangles: &[[f64; 3]], size: Vec3) -> Vec<[f64; 3]> {
        triangles
            .iter()
            .map(|point| std::array::from_fn(|axis| point[axis] * f64::from(size[axis])))
            .collect()
    }

    fn preview_mesh(
        shape: EmitterShape,
        size: Vec3,
        radius: f32,
        transform: RigidTransform,
        cell_size: f32,
        seed: u32,
        authored_triangles: Option<&[[f64; 3]]>,
    ) -> Result<Option<MeshEmitter>> {
        if shape == EmitterShape::Sphere {
            return Ok(None);
        }
        let generated;
        let triangles = if let Some(authored) = authored_triangles {
            authored
        } else {
            anyhow::ensure!(shape != EmitterShape::Mesh, "缺少发射网格几何");
            generated = super::emitter_geometry::triangles(shape, size, radius);
            &generated
        };
        let surface = MeshSurface::new(triangles, None, f64::from(cell_size), seed)?;
        let samples = Self::transform_samples(&surface, transform);
        Ok(Some(MeshEmitter {
            surface,
            cell_size,
            samples,
        }))
    }

    pub(super) fn sample_preview_grid(
        &self,
        cell_size: f32,
        seed: u32,
    ) -> Result<Option<MeshEmitter>> {
        let Some(preview) = self.preview else {
            return Ok(None);
        };
        Self::preview_mesh(
            preview.shape,
            preview.size,
            self.options.radius,
            self.transform,
            cell_size,
            seed,
            Self::scaled_preview_triangles(
                self.preview_geometry.as_ref(),
                preview.shape,
                preview.size,
            )
            .as_deref(),
        )
    }

    pub(super) fn replace_preview_mesh(&mut self, mesh: MeshEmitter) {
        self.mesh = Some(mesh);
    }

    pub(crate) fn uses_burst(&self) -> bool {
        self.preview.is_some_and(|preview| preview.burst_mode)
    }

    pub fn start(&mut self) {
        self.options.active = true;
    }
    pub fn stop(&mut self) {
        self.options.active = false;
    }
    pub fn position(&self) -> Vec3 {
        self.transform.position()
    }

    pub fn set_sweep_previous(&mut self, previous: Option<(Vec3, f32)>) -> Result<()> {
        if let Some((pos, radius)) = previous {
            ensure!(
                pos.iter().all(|v| v.is_finite()) && radius.is_finite() && radius > 0.0,
                "扫掠发射器上一步位置或半径无效"
            );
        }
        self.sweep_previous = previous;
        Ok(())
    }

    pub fn source(&self, include_inactive: bool) -> Option<Source> {
        if self.uses_burst() || (!self.options.active && !include_inactive) {
            return None;
        }
        let shape = match &self.mesh {
            None => SourceShape::Sphere {
                radius: self.options.radius,
            },
            Some(mesh) => SourceShape::Mesh {
                area: mesh.surface.surface_area as f32,
                cell_size: mesh.cell_size,
                samples: mesh.samples.clone(),
            },
        };
        let velocity = self.options.velocity.map_or([0.0; 3], |velocity| {
            self.transform
                .vector(velocity.direction.map(f64::from))
                .map(|value| value as f32 * velocity.speed)
        });
        let (previous_position, previous_radius) = match (&shape, self.sweep_previous) {
            (SourceShape::Sphere { .. }, Some((pos, radius))) => (Some(pos), Some(radius)),
            _ => (None, None),
        };
        Some(Source {
            id: self.id,
            shape,
            position: self.position(),
            previous_position,
            previous_radius,
            emission: self.options.emission,
            velocity,
            velocity_response: if self.options.velocity.is_some() {
                60.0
            } else {
                0.0
            },
            outward_speed: 0.0,
            variation: None,
        })
    }
}

#[derive(Clone)]
pub struct Explosion {
    pub(crate) options: ExplosionOptions,
    pub transform: RigidTransform,
}

impl Explosion {
    pub(crate) fn new(options: ExplosionOptions, transform: RigidTransform) -> Result<Self> {
        Ok(Self {
            options: options.validate()?,
            transform,
        })
    }

    pub fn options(&self) -> ExplosionOptions {
        self.options
    }
    pub fn configure(&mut self, options: ExplosionOptions) -> Result<()> {
        self.options = options.validate()?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Force {
    options: ForceOptions,
    pub(crate) targets: Option<Vec<ObjectId>>,
}

impl Force {
    pub(crate) fn new(options: ForceOptions, mut targets: Option<Vec<ObjectId>>) -> Result<Self> {
        if let Some(targets) = &mut targets {
            targets.sort_unstable();
            targets.dedup();
        }
        Ok(Self {
            options: options.validate()?,
            targets,
        })
    }

    pub fn options(&self) -> ForceOptions {
        self.options
    }
    pub(crate) fn swap_options(&mut self, options: &mut ForceOptions) {
        std::mem::swap(&mut self.options, options);
    }

    pub fn configure(&mut self, options: ForceOptions) -> Result<()> {
        ensure!(
            std::mem::discriminant(&self.options.field) == std::mem::discriminant(&options.field),
            "不能更改力场种类"
        );
        self.options = options.validate()?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnalyticCollider {
    Sphere { radius: f32 },
    Ellipsoid { radii: Vec3 },
    Box { size: Vec3 },
}

#[derive(Clone)]
pub struct Collider {
    transform: RigidTransform,
    shape: ColliderShape,
}

#[derive(Clone)]
enum ColliderShape {
    Analytic(AnalyticCollider),
    Mesh {
        collider: MeshCollider,
        vertices: Box<[[f64; 3]]>,
        cached_frame: Option<(f32, ColliderFrame)>,
    },
}

#[derive(Clone)]
pub enum ColliderFrame {
    Sphere {
        center: Vec3,
        radius: f32,
    },
    Ellipsoid {
        center: Vec3,
        radii: Vec3,
        axes: [Vec3; 3],
    },
    Box {
        center: Vec3,
        half_extents: Vec3,
        axes: [Vec3; 3],
    },
    Mesh {
        origin: [i32; 3],
        shape: [usize; 3],
        occupancy_words: Arc<[u32]>,
    },
}

impl Collider {
    pub fn analytic(shape: AnalyticCollider, transform: RigidTransform) -> Result<Self> {
        match shape {
            AnalyticCollider::Sphere { radius } => {
                options::number(radius, "碰撞球半径", 0.01, 32.0)?;
            }
            AnalyticCollider::Ellipsoid { radii } => {
                options::vector(radii, "碰撞椭球半径", 0.01, 32.0)?;
            }
            AnalyticCollider::Box { size } => {
                options::vector(size, "碰撞盒尺寸", 0.01, 64.0)?;
            }
        }
        Ok(Self {
            shape: ColliderShape::Analytic(shape),
            transform,
        })
    }

    pub fn mesh(
        positions: &[[f64; 3]],
        indices: Option<&[u32]>,
        transform: RigidTransform,
    ) -> Result<Self> {
        Ok(Self {
            shape: ColliderShape::Mesh {
                collider: MeshCollider::new(positions, indices)?,
                vertices: positions.into(),
                cached_frame: None,
            },
            transform,
        })
    }

    pub fn analytic_shape(&self) -> Option<AnalyticCollider> {
        match self.shape {
            ColliderShape::Analytic(shape) => Some(shape),
            ColliderShape::Mesh { .. } => None,
        }
    }

    pub fn configure_analytic_shape(&mut self, shape: AnalyticCollider) -> Result<bool> {
        let current = self
            .analytic_shape()
            .context("网格碰撞体不能切换解析形状")?;
        if current == shape {
            return Ok(false);
        }
        // 校验尺寸后替换形状，保留原有刚性变换和场景对象标识。
        self.shape = Self::analytic(shape, self.transform)?.shape;
        Ok(true)
    }

    pub(super) fn transform(&self) -> RigidTransform {
        self.transform
    }

    pub fn set_transform(&mut self, transform: RigidTransform) {
        if self.transform != transform {
            self.transform = transform;
            if let ColliderShape::Mesh { cached_frame, .. } = &mut self.shape {
                *cached_frame = None;
            }
        }
    }

    pub fn frame(&mut self, voxel_size: f32) -> Result<ColliderFrame> {
        let transform = self.transform;
        let center = transform.position();
        let axes = || [0, 1, 2].map(|column| [0, 1, 2].map(|row| transform.0[column][row] as f32));
        Ok(match &mut self.shape {
            ColliderShape::Analytic(AnalyticCollider::Sphere { radius }) => ColliderFrame::Sphere {
                center,
                radius: *radius,
            },
            ColliderShape::Analytic(AnalyticCollider::Ellipsoid { radii }) => {
                ColliderFrame::Ellipsoid {
                    center,
                    radii: *radii,
                    axes: axes(),
                }
            }
            ColliderShape::Analytic(AnalyticCollider::Box { size }) => ColliderFrame::Box {
                center,
                half_extents: size.map(|value| value * 0.5),
                axes: axes(),
            },
            ColliderShape::Mesh {
                collider,
                vertices,
                cached_frame,
            } => {
                if let Some((_, frame)) = cached_frame
                    .as_ref()
                    .filter(|(cell, _)| *cell == voxel_size)
                {
                    return Ok(frame.clone());
                }
                options::number(voxel_size, "体素边长", 0.002, 4.0)?;
                let cell = f64::from(voxel_size);
                let mut min = [f64::INFINITY; 3];
                let mut max = [f64::NEG_INFINITY; 3];
                for &vertex in vertices.iter() {
                    let point = transform.point(vertex);
                    for axis in 0..3 {
                        min[axis] = min[axis].min(point[axis]);
                        max[axis] = max[axis].max(point[axis]);
                    }
                }
                let lo = min.map(|value| (value / cell).floor() - 1.0);
                let hi = max.map(|value| (value / cell).ceil() + 1.0);
                ensure!(
                    lo.iter()
                        .chain(&hi)
                        .all(|&value| (i32::MIN as f64..=i32::MAX as f64).contains(&value)),
                    "碰撞网格超出世界体素坐标范围"
                );
                let origin = lo.map(|value| value as i32);
                let shape = std::array::from_fn(|axis| (hi[axis] - lo[axis]) as usize);
                let extent = shape.map(|value| value as f64 * cell);
                let mut to_box = transform.0;
                for axis in 0..3 {
                    to_box[3][axis] -= lo[axis] * cell;
                    if axis != 1 {
                        to_box[3][axis] -= extent[axis] * 0.5;
                    }
                }
                // 静态碰撞体只在刚性变换或网格尺寸变化时重新打包。
                let occupancy_words = collider
                    .voxelize(to_box, extent, shape)?
                    .chunks(32)
                    .map(|chunk| {
                        chunk.iter().enumerate().fold(0, |word, (bit, &filled)| {
                            word | (u32::from(filled != 0) << bit)
                        })
                    })
                    .collect();
                let frame = ColliderFrame::Mesh {
                    origin,
                    shape,
                    occupancy_words,
                };
                *cached_frame = Some((voxel_size, frame.clone()));
                frame
            }
        })
    }
}
