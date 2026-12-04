//! 持有刚性网格、发射器和力场参数，并生成求解器使用的世界坐标快照。

use super::{
    mesh_collider::MeshCollider,
    mesh_surface::MeshSurface,
    options::{self, Emission, EmitterOptions, ExplosionOptions, ForceOptions, Vec3},
};
use anyhow::{Result, ensure};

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

    pub fn position(self) -> Vec3 {
        self.0[3][..3]
            .try_into()
            .map(|p: [f64; 3]| p.map(|v| v as f32))
            .expect("三维平移")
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

#[derive(Clone, Debug)]
pub struct Source {
    pub id: ObjectId,
    pub shape: SourceShape,
    pub position: Vec3,
    pub emission: Emission,
    pub velocity: Vec3,
    pub velocity_response: f32,
    pub outward_speed: f32,
    pub variation: Option<[f32; 2]>,
}

struct MeshEmitter {
    surface: MeshSurface,
    cell_size: f32,
    samples: std::sync::Arc<[SurfaceSample]>,
}

pub struct Emitter {
    id: ObjectId,
    options: EmitterOptions,
    transform: RigidTransform,
    mesh: Option<MeshEmitter>,
}

impl Emitter {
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

    pub fn start(&mut self) {
        self.options.active = true;
    }
    pub fn stop(&mut self) {
        self.options.active = false;
    }
    pub fn position(&self) -> Vec3 {
        self.transform.position()
    }

    pub fn source(&self, include_inactive: bool) -> Option<Source> {
        if !self.options.active && !include_inactive {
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
        Some(Source {
            id: self.id,
            shape,
            position: self.position(),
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
    Box { size: Vec3 },
}

pub struct Collider {
    transform: RigidTransform,
    shape: ColliderShape,
}

enum ColliderShape {
    Analytic(AnalyticCollider),
    Mesh {
        collider: MeshCollider,
        vertices: Box<[[f64; 3]]>,
    },
}

pub enum ColliderFrame {
    Sphere {
        center: Vec3,
        radius: f32,
    },
    Box {
        center: Vec3,
        half_extents: Vec3,
        axes: [Vec3; 3],
    },
    Mesh {
        origin: [i32; 3],
        shape: [usize; 3],
        occupancy: Vec<u32>,
    },
}

impl Collider {
    pub fn analytic(shape: AnalyticCollider, transform: RigidTransform) -> Result<Self> {
        match shape {
            AnalyticCollider::Sphere { radius } => {
                options::number(radius, "碰撞球半径", 0.01, 32.0)?;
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
            },
            transform,
        })
    }

    pub fn set_transform(&mut self, transform: RigidTransform) {
        self.transform = transform;
    }

    pub fn frame(&mut self, voxel_size: f32) -> Result<ColliderFrame> {
        let transform = self.transform;
        let center = transform.position();
        Ok(match &mut self.shape {
            ColliderShape::Analytic(AnalyticCollider::Sphere { radius }) => ColliderFrame::Sphere {
                center,
                radius: *radius,
            },
            ColliderShape::Analytic(AnalyticCollider::Box { size }) => ColliderFrame::Box {
                center,
                half_extents: size.map(|value| value * 0.5),
                axes: [0, 1, 2].map(|column| [0, 1, 2].map(|row| transform.0[column][row] as f32)),
            },
            ColliderShape::Mesh { collider, vertices } => {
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
                let occupancy = collider.voxelize(to_box, extent, shape)?.to_vec();
                ColliderFrame::Mesh {
                    origin,
                    shape,
                    occupancy,
                }
            }
        })
    }
}
