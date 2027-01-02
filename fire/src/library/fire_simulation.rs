//! 火焰对象的生命周期、固定时间步、爆发队列及渲染协调。

use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};

use super::{
    handles::{
        Collider, ColliderFrame, Emitter, EmitterMesh, EmitterPreview, Explosion, Force,
        MAX_TRAIL_SEGMENTS, ObjectId, RigidTransform, Source, SourceShape, TrailSegment,
    },
    options::{
        self, DebugField, Emission, EmitterOptions, ExplosionOptions, ForceOptions, SimulationGrid,
        SimulationOptions, Vec3,
    },
    scene_lights::LightAnchor,
    scene_volume_renderer::{SceneLighting, SceneVolumeRenderer, VolumeView},
};
use crate::engine::volume_lighting::RenderSource;

/// 仅供视口求解和渲染读取的数字草稿。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NumericPreview {
    Simulation(SimulationOptions),
    Emitter(ObjectId, EmitterOptions),
    Force(ObjectId, ForceOptions),
}

pub const FIXED_DT: f64 = 1.0 / 60.0;
/// 场景 GPU 归约按启用的发射器分组，每个发射器占一个槽位。
pub const MAX_SCENE_LIGHT_ANCHORS: usize = 32;

#[derive(Clone)]
pub struct ForceFrame {
    pub options: ForceOptions,
    /// None 作用于全局；空列表表示没有剩余目标。
    pub targets: Option<Vec<Source>>,
}

/// A single fixed step's transient rigid boundary. It never acquires an object ID
/// or enters PreviewConfiguration. Positions and velocities are simulation-local.
#[derive(Clone)]
pub struct SceneBoundary {
    pub(crate) shape: ColliderFrame,
    pub(crate) pivot: Vec3,
    pub(crate) linear: Vec3,
    pub(crate) angular: Vec3,
}

impl SceneBoundary {
    pub fn new(collider: &mut Collider, voxel_size: f32) -> Result<Self> {
        Ok(Self {
            pivot: collider.transform().position(),
            shape: collider.frame(voxel_size)?,
            linear: [0.; 3],
            angular: [0.; 3],
        })
    }

    /// Translation in m/s and angular velocity in radians/s around the collider origin.
    pub fn with_velocity(mut self, linear: Vec3, angular: Vec3) -> Result<Self> {
        ensure!(
            linear.iter().chain(&angular).all(|v| v.is_finite()),
            "碰撞速度无效"
        );
        self.linear = linear;
        self.angular = angular;
        Ok(self)
    }

    pub fn shape(&self) -> &ColliderFrame {
        &self.shape
    }
}

#[derive(Clone)]
pub struct SimulationFrame {
    pub options: SimulationOptions,
    pub sources: Vec<Source>,
    pub forces: Vec<ForceFrame>,
    pub colliders: Vec<ColliderFrame>,
    pub scene_boundaries: Vec<SceneBoundary>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SolverStats {
    pub memory_bytes: u64,
    pub grid_limited: bool,
    pub active_voxels: u64,
}

/// 稀疏求解器的宿主接口。几何和光照资源由求解器持有，渲染器按帧借用。
pub trait SimulationBackend {
    fn step(&mut self, frame: &SimulationFrame, dt: f32) -> Result<()>;
    fn seed_trail(
        &mut self,
        _frame: &SimulationFrame,
        _segments: &[TrailSegment],
        _relax_steps: u32,
        _dt: f32,
    ) -> Result<()> {
        Ok(())
    }
    fn reset(&mut self) -> Result<()>;
    fn set_debug(&mut self, field: DebugField);
    fn stats(&self) -> SolverStats;
    fn render_source(&self) -> RenderSource<'_>;
    fn render_source_with_bricks(&self) -> RenderSource<'_> {
        self.render_source()
    }
    fn velocity(&self) -> &wgpu::Texture;
    fn solver_field(&self) -> &wgpu::Texture;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SimulationStats {
    pub simulation_time: f64,
    pub dropped_time: f64,
    pub estimated_memory_bytes: u64,
    pub grid_limited: bool,
    pub active_voxels: u64,
}

struct Burst {
    owner: ObjectId,
    anchor: LightAnchor,
    options: ExplosionOptions,
}

pub struct FireSimulation {
    grid: SimulationGrid,
    options: SimulationOptions,
    emitters: BTreeMap<ObjectId, Emitter>,
    explosions: BTreeMap<ObjectId, Explosion>,
    forces: BTreeMap<ObjectId, Force>,
    colliders: BTreeMap<ObjectId, Collider>,
    pending: Vec<Burst>,
    bursts: Vec<(ObjectId, LightAnchor)>,
    next_id: ObjectId,
    accumulator: f64,
    dropped: f64,
    steps: u64,
    debug: DebugField,
    debug_bricks: bool,
    debug_voxels: bool,
}

/// 场景配置快照。恢复时保留当前对象标识分配进度，GPU 场和模拟时钟由宿主管理。
#[derive(Clone)]
pub struct PreviewConfiguration {
    next_id: ObjectId,
    grid: SimulationGrid,
    options: SimulationOptions,
    emitters: BTreeMap<ObjectId, Emitter>,
    explosions: BTreeMap<ObjectId, Explosion>,
    forces: BTreeMap<ObjectId, Force>,
    colliders: BTreeMap<ObjectId, Collider>,
}

impl PreviewConfiguration {
    pub fn grid(&self) -> SimulationGrid {
        self.grid
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectPose {
    pub position: Vec3,
    pub rotation: Option<Vec3>,
    pub movable: bool,
}

fn axis_angles([x, y, z]: Vec3) -> Vec3 {
    [
        0.0,
        (-z).atan2(x).to_degrees(),
        y.atan2(x.hypot(z)).to_degrees(),
    ]
}

fn angles_axis([roll, yaw, elevation]: Vec3) -> Vec3 {
    let (yaw_sin, yaw_cos) = yaw.to_radians().sin_cos();
    let (elevation_sin, elevation_cos) = elevation.to_radians().sin_cos();
    let (roll_sin, roll_cos) = roll.to_radians().sin_cos();
    let z = -yaw_sin * elevation_cos;
    [
        yaw_cos * elevation_cos,
        roll_cos * elevation_sin - roll_sin * z,
        roll_sin * elevation_sin + roll_cos * z,
    ]
}

impl FireSimulation {
    pub fn new(grid: SimulationGrid, options: SimulationOptions) -> Result<Self> {
        Ok(Self {
            grid: grid.validate()?,
            options: options.validate()?,
            emitters: BTreeMap::new(),
            explosions: BTreeMap::new(),
            forces: BTreeMap::new(),
            colliders: BTreeMap::new(),
            pending: Vec::new(),
            bursts: Vec::new(),
            next_id: 1,
            accumulator: 0.0,
            dropped: 0.0,
            steps: 0,
            debug: DebugField::Beauty,
            debug_bricks: false,
            debug_voxels: false,
        })
    }

    fn next_id(&mut self) -> Result<ObjectId> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).context("火焰对象标识已用尽")?;
        Ok(id)
    }

    pub fn configure(&mut self, options: SimulationOptions) -> Result<()> {
        self.options = options.validate()?;
        Ok(())
    }

    pub fn options(&self) -> SimulationOptions {
        self.options
    }
    /// 检查临时参数能否应用于当前对象及其已分配的网格。
    pub fn validate_numeric_preview(&self, draft: NumericPreview) -> Option<NumericPreview> {
        use NumericPreview::*;
        match draft {
            Simulation(options) if options.grid.max_voxels == self.options().grid.max_voxels => {
                options.validate().ok().map(Simulation)
            }
            Emitter(id, options)
                if self
                    .emitter(id)
                    .is_some_and(|emitter| emitter.options().radius == options.radius) =>
            {
                options.validate().ok().map(|options| Emitter(id, options))
            }
            Force(id, options)
                if self.force(id).is_some_and(|force| {
                    std::mem::discriminant(&force.options().field)
                        == std::mem::discriminant(&options.field)
                }) =>
            {
                options.validate().ok().map(|options| Force(id, options))
            }
            _ => None,
        }
    }

    // 仅在求解与绘制期间覆盖配置，退出时用同一次交换复原。
    pub fn swap_numeric_preview(&mut self, draft: &mut NumericPreview) -> bool {
        let Some(validated) = self.validate_numeric_preview(*draft) else {
            return false;
        };
        *draft = validated;
        match draft {
            NumericPreview::Simulation(options) => std::mem::swap(&mut self.options, options),
            NumericPreview::Emitter(id, options) => {
                if let Some(emitter) = self.emitters.get_mut(id) {
                    emitter.swap_numeric_options(options);
                }
            }
            NumericPreview::Force(id, options) => {
                if let Some(force) = self.forces.get_mut(id) {
                    force.swap_options(options);
                }
            }
        }
        true
    }

    pub fn grid(&self) -> SimulationGrid {
        self.grid
    }

    /// 仅在宿主已准备好对应的新求解器后替换网格，保留场景对象和参数。
    pub fn replace_grid(&mut self, grid: SimulationGrid) -> Result<()> {
        let grid = grid.validate()?;
        if grid.voxel_size != self.grid.voxel_size || grid.seed != self.grid.seed {
            // 几何采样的偏移和密度取决于体素尺寸，准备齐全后才替换预览样本。
            let mut replacements = Vec::new();
            for (&id, emitter) in &self.emitters {
                if let Some(mesh) = emitter.sample_preview_grid(grid.voxel_size, grid.seed)? {
                    replacements.push((id, mesh));
                }
            }
            for (id, mesh) in replacements {
                self.emitters
                    .get_mut(&id)
                    .expect("预览发射器存在")
                    .replace_preview_mesh(mesh);
            }
        }
        self.grid = grid;
        self.reset_clock();
        Ok(())
    }

    pub fn preview_configuration(&self) -> PreviewConfiguration {
        PreviewConfiguration {
            next_id: self.next_id,
            grid: self.grid,
            options: self.options,
            emitters: self.emitters.clone(),
            explosions: self.explosions.clone(),
            forces: self.forces.clone(),
            colliders: self.colliders.clone(),
        }
    }

    pub fn restore_preview_configuration(&mut self, snapshot: &PreviewConfiguration) -> Result<()> {
        ensure!(
            self.grid == snapshot.grid,
            "恢复配置前须先准备相同的模拟网格"
        );
        self.next_id = self.next_id.max(snapshot.next_id);
        self.options = snapshot.options;
        self.emitters.clone_from(&snapshot.emitters);
        self.explosions.clone_from(&snapshot.explosions);
        self.forces.clone_from(&snapshot.forces);
        self.colliders.clone_from(&snapshot.colliders);
        self.pending.clear();
        self.bursts.clear();
        Ok(())
    }

    pub fn object_pose(&self, id: ObjectId) -> Option<ObjectPose> {
        use super::options::ForceField::*;
        if let Some(emitter) = self.emitter_preview(id) {
            return Some(ObjectPose {
                position: emitter.position,
                rotation: Some(emitter.rotation),
                movable: true,
            });
        }
        if let Some(collider) = self.colliders.get(&id) {
            let transform = collider.transform();
            return Some(ObjectPose {
                position: transform.position(),
                rotation: Some(transform.angles_xyz()),
                movable: true,
            });
        }
        let (position, rotation, movable) = match self.force(id)?.options().field {
            Vortex { center, axis, .. } => (center, Some(axis_angles(axis)), true),
            Radial { center, .. } => (center, None, true),
            Wind { direction, .. } => ([0.0, 0.6, 0.0], Some(axis_angles(direction)), false),
            Turbulence { .. } => return None,
        };
        Some(ObjectPose {
            position,
            rotation,
            movable,
        })
    }

    pub fn rotate_object_pose(
        &self,
        id: ObjectId,
        mut pose: ObjectPose,
        axis: usize,
        degrees: f32,
    ) -> Option<ObjectPose> {
        if axis >= 3 || !degrees.is_finite() {
            return None;
        }
        let rotation = pose.rotation?;
        if self.force(id).is_some() {
            let mut direction = angles_axis(rotation);
            let (sin, cos) = degrees.to_radians().sin_cos();
            let y = (axis + 1) % 3;
            let z = (axis + 2) % 3;
            (direction[y], direction[z]) = (
                direction[y] * cos - direction[z] * sin,
                direction[y] * sin + direction[z] * cos,
            );
            pose.rotation = Some(axis_angles(direction));
        } else {
            let transform = RigidTransform::euler_xyz(pose.position, rotation).ok()?;
            pose.rotation = Some(transform.rotated_world(axis, degrees).angles_xyz());
        }
        Some(pose)
    }

    pub fn set_object_pose(&mut self, id: ObjectId, pose: ObjectPose) -> Result<()> {
        use super::options::ForceField::*;
        if let Some(mut emitter) = self.emitter_preview(id) {
            emitter.position = pose.position;
            emitter.rotation = pose.rotation.unwrap_or(emitter.rotation);
            return self.configure_emitter_preview(id, emitter);
        }
        if let Some(collider) = self.colliders.get_mut(&id) {
            collider.set_transform(RigidTransform::euler_xyz(
                pose.position,
                pose.rotation.unwrap_or(collider.transform().angles_xyz()),
            )?);
            return Ok(());
        }
        let force = self.force_mut(id).context("模拟对象不存在")?;
        let mut options = force.options();
        let direction = pose.rotation.map(angles_axis);
        match &mut options.field {
            Vortex { center, axis, .. } => {
                *center = pose.position;
                if let Some(direction) = direction {
                    *axis = direction;
                }
            }
            Radial { center, .. } => *center = pose.position,
            Wind {
                direction: axis, ..
            } => {
                if let Some(direction) = direction {
                    *axis = direction;
                }
            }
            Turbulence { .. } => anyhow::bail!("全局湍流无变换"),
        }
        force.configure(options)
    }

    pub fn add_emitter(
        &mut self,
        options: EmitterOptions,
        transform: RigidTransform,
    ) -> Result<ObjectId> {
        let id = self.next_id()?;
        self.emitters
            .insert(id, Emitter::sphere(id, options, transform)?);
        Ok(id)
    }

    pub fn add_mesh_emitter(
        &mut self,
        options: EmitterOptions,
        transform: RigidTransform,
        positions: &[[f64; 3]],
        indices: Option<&[u32]>,
    ) -> Result<ObjectId> {
        let id = self.next_id()?;
        self.emitters.insert(
            id,
            Emitter::mesh(
                id,
                options,
                transform,
                positions,
                indices,
                self.grid.voxel_size,
                self.grid.seed,
            )?,
        );
        Ok(id)
    }

    pub fn emitter(&self, id: ObjectId) -> Option<&Emitter> {
        self.emitters.get(&id)
    }
    pub fn emitter_mut(&mut self, id: ObjectId) -> Option<&mut Emitter> {
        self.emitters.get_mut(&id)
    }

    pub fn emitter_preview(&self, id: ObjectId) -> Option<EmitterPreview> {
        self.emitter(id)?.preview()
    }

    /// 原子更新临时发射器，保持对象标识及持续发射的力场关联。
    pub fn configure_emitter_preview(
        &mut self,
        id: ObjectId,
        preview: EmitterPreview,
    ) -> Result<()> {
        self.configure_emitter_preview_with_mesh(id, preview, None)
    }

    /// 原子更新预览和可选发射网格。切换到其他形状后仍保留此网格。
    pub fn configure_emitter_preview_with_mesh(
        &mut self,
        id: ObjectId,
        preview: EmitterPreview,
        mesh: Option<EmitterMesh>,
    ) -> Result<()> {
        ensure!(
            mesh.is_none() || preview.shape == super::handles::EmitterShape::Mesh,
            "替换发射网格需要使用网格形状"
        );
        let emitter = self.emitters.get_mut(&id).context("发射器不存在")?;
        emitter.configure_preview(preview, self.grid.voxel_size, self.grid.seed, mesh)?;
        if preview.burst_mode {
            for targets in self
                .forces
                .values_mut()
                .filter_map(|force| force.targets.as_mut())
            {
                targets.retain(|target| *target != id);
            }
        }
        Ok(())
    }

    pub fn set_emitter_sweep_previous(
        &mut self,
        id: ObjectId,
        previous: Option<(Vec3, f32)>,
    ) -> Result<()> {
        self.emitters
            .get_mut(&id)
            .context("发射器不存在")?
            .set_sweep_previous(previous)
    }

    pub fn clear_emitter_sweeps(&mut self) {
        for emitter in self.emitters.values_mut() {
            let _ = emitter.set_sweep_previous(None);
        }
    }

    /// 一次性将历史轨迹段直接注入流体初场并执行短松弛，实现开场即见长拖尾。
    pub fn seed_trail(
        &mut self,
        backend: &mut impl SimulationBackend,
        segments: &[TrailSegment],
        relax_steps: u32,
    ) -> Result<()> {
        ensure!(
            segments.len() <= MAX_TRAIL_SEGMENTS,
            "拖尾轨迹段数量超出上限"
        );
        for segment in segments {
            segment.validate()?;
        }
        if segments.is_empty() {
            return Ok(());
        }
        backend.set_debug(self.debug);
        let frame = self.collect_frame()?;
        let clamped_relax = relax_steps.min(6);
        backend.seed_trail(&frame, segments, clamped_relax, FIXED_DT as f32)?;
        self.steps = self.steps.saturating_add(1 + u64::from(clamped_relax));
        Ok(())
    }

    pub fn has_emitter_preview_mesh(&self, id: ObjectId) -> bool {
        self.emitters
            .get(&id)
            .is_some_and(Emitter::has_preview_mesh)
    }

    pub fn trigger_emitter_burst(&mut self, owner: ObjectId) -> Result<()> {
        let preview = self.emitter_preview(owner).context("发射器不存在")?;
        ensure!(preview.burst_mode, "发射器必须切换到爆发模式");
        self.queue_burst(owner, preview.position, preview.burst)
    }

    pub fn add_explosion(
        &mut self,
        options: ExplosionOptions,
        transform: RigidTransform,
    ) -> Result<ObjectId> {
        let id = self.next_id()?;
        self.explosions
            .insert(id, Explosion::new(options, transform)?);
        Ok(id)
    }

    pub fn explosion_mut(&mut self, id: ObjectId) -> Option<&mut Explosion> {
        self.explosions.get_mut(&id)
    }

    pub fn trigger(&mut self, owner: ObjectId, world_position: Option<Vec3>) -> Result<()> {
        let explosion = self.explosions.get(&owner).context("爆发对象不存在")?;
        let position = world_position.unwrap_or_else(|| explosion.transform.position());
        self.queue_burst(owner, position, explosion.options)
    }

    fn queue_burst(
        &mut self,
        owner: ObjectId,
        position: Vec3,
        options: ExplosionOptions,
    ) -> Result<()> {
        options::vector(position, "爆发位置", -1e6, 1e6)?;
        let id = self.next_id()?;
        self.pending.push(Burst {
            owner,
            anchor: LightAnchor {
                id,
                position,
                transient: true,
            },
            options,
        });
        Ok(())
    }

    pub fn add_force(
        &mut self,
        options: ForceOptions,
        targets: Option<Vec<ObjectId>>,
    ) -> Result<ObjectId> {
        self.validate_force_targets(targets.as_deref())?;
        let id = self.next_id()?;
        self.forces.insert(id, Force::new(options, targets)?);
        Ok(id)
    }

    fn validate_force_targets(&self, targets: Option<&[ObjectId]>) -> Result<()> {
        ensure!(
            targets
                .unwrap_or_default()
                .iter()
                .all(|id| self.emitters.contains_key(id)),
            "力场包含未知的发射器目标"
        );
        Ok(())
    }

    /// 同时验证力场参数和发射器关联，再替换现有力场。
    pub fn configure_force(
        &mut self,
        id: ObjectId,
        options: ForceOptions,
        targets: Option<Vec<ObjectId>>,
    ) -> Result<()> {
        self.validate_force_targets(targets.as_deref())?;
        let force = self.forces.get_mut(&id).context("未知的力场")?;
        *force = Force::new(options, targets)?;
        Ok(())
    }

    pub fn force(&self, id: ObjectId) -> Option<&Force> {
        self.forces.get(&id)
    }
    pub fn force_targets(&self, id: ObjectId) -> Option<&[ObjectId]> {
        self.force(id)?.targets.as_deref()
    }

    pub fn force_mut(&mut self, id: ObjectId) -> Option<&mut Force> {
        self.forces.get_mut(&id)
    }

    pub fn add_collider(&mut self, collider: Collider) -> Result<ObjectId> {
        let id = self.next_id()?;
        self.colliders.insert(id, collider);
        Ok(id)
    }

    pub fn collider(&self, id: ObjectId) -> Option<&Collider> {
        self.colliders.get(&id)
    }

    pub fn collider_mut(&mut self, id: ObjectId) -> Option<&mut Collider> {
        self.colliders.get_mut(&id)
    }

    /// 复制对象配置及网格，分配新的标识，不复制已排队的爆发。
    pub fn duplicate_object(&mut self, source: ObjectId) -> Result<ObjectId> {
        if self.emitters.contains_key(&source) {
            let id = self.next_id()?;
            self.emitters
                .insert(id, self.emitters[&source].duplicate(id));
            return Ok(id);
        }
        if let Some(force) = self.forces.get(&source) {
            return self.add_force(force.options(), force.targets.clone());
        }
        if let Some(collider) = self.colliders.get(&source) {
            return self.add_collider(collider.clone());
        }
        anyhow::bail!("模拟对象不存在")
    }

    pub fn remove(&mut self, id: ObjectId) -> bool {
        if self.emitters.remove(&id).is_some() {
            self.pending.retain(|event| event.owner != id);
            self.bursts.retain(|(owner, _)| *owner != id);
            for target in self
                .forces
                .values_mut()
                .filter_map(|force| force.targets.as_mut())
            {
                target.retain(|target| *target != id);
            }
            true
        } else if self.explosions.remove(&id).is_some() {
            self.pending.retain(|event| event.owner != id);
            self.bursts.retain(|(owner, _)| *owner != id);
            true
        } else {
            self.forces.remove(&id).is_some() || self.colliders.remove(&id).is_some()
        }
    }

    pub fn set_debug(&mut self, field: DebugField) {
        self.debug = field;
    }

    /// 显示当前 GPU 页表中已分配的砖块边线，可叠加在任意调试场上。
    pub fn show_bricks(&mut self, enabled: bool) {
        self.debug_bricks = enabled;
    }

    /// 在迎向相机的已分配砖块表面显示细网格，独立于砖块边线。
    pub fn show_voxel_grid(&mut self, enabled: bool) {
        self.debug_voxels = enabled;
    }

    fn collect_frame(&mut self) -> Result<SimulationFrame> {
        let mut sources: Vec<_> = self
            .emitters
            .values()
            .filter_map(|emitter| emitter.source(false))
            .collect();
        sources.extend(self.pending.iter().map(|event| {
            let options = event.options;
            Source {
                id: event.anchor.id,
                shape: SourceShape::Sphere {
                    radius: options.radius,
                },
                position: event.anchor.position,
                previous_position: None,
                previous_radius: None,
                emission: Emission {
                    flame: options.charge.flame,
                    heat: options.charge.heat / FIXED_DT as f32,
                    smoke: options.charge.smoke / FIXED_DT as f32,
                    fuel: options.charge.fuel / FIXED_DT as f32,
                },
                velocity: [0.0; 3],
                velocity_response: if options.outward_speed > 0.0 {
                    60.0
                } else {
                    0.0
                },
                outward_speed: options.outward_speed,
                variation: Some([options.variation_period, options.variation_strength]),
            }
        }));
        let forces = self
            .forces
            .values()
            .filter_map(|force| {
                let options = force.options();
                options.active.then(|| ForceFrame {
                    options,
                    targets: force.targets.as_ref().map(|targets| {
                        targets
                            .iter()
                            .filter_map(|id| self.emitters.get(id)?.source(true))
                            .collect()
                    }),
                })
            })
            .collect();
        let colliders = self
            .colliders
            .values_mut()
            .chain(
                self.emitters
                    .values_mut()
                    .filter_map(Emitter::preview_collider_mut),
            )
            .map(|collider| collider.frame(self.grid.voxel_size))
            .collect::<Result<_>>()?;
        Ok(SimulationFrame {
            options: self.options,
            sources,
            forces,
            colliders,
            scene_boundaries: Vec::new(),
        })
    }

    /// 每次调用至多接受一个固定步。GPU 求解失败时保留爆发队列以便调用方重试。
    pub fn update(
        &mut self,
        delta_seconds: f64,
        backend: &mut impl SimulationBackend,
    ) -> Result<bool> {
        self.update_with_boundaries(delta_seconds, backend, &[])
    }

    /// Only the supplied step sees these boundaries. A deletion is an empty input;
    /// resetting or sampling the author configuration cannot resurrect a scene body.
    pub fn update_with_boundaries(
        &mut self,
        delta_seconds: f64,
        backend: &mut impl SimulationBackend,
        boundaries: &[SceneBoundary],
    ) -> Result<bool> {
        ensure!(boundaries.len() <= 32, "场景碰撞体超出预算");
        ensure!(
            delta_seconds.is_finite() && delta_seconds >= 0.0,
            "仿真时间增量无效"
        );
        backend.set_debug(self.debug);
        let accumulated = self.accumulator + delta_seconds;
        ensure!(accumulated.is_finite(), "仿真时间累积溢出");
        if accumulated + 1e-12 < FIXED_DT {
            self.accumulator = accumulated;
            return Ok(false);
        }
        let rest = (accumulated - FIXED_DT).max(0.0);
        let remainder = rest % FIXED_DT;
        let dropped = self.dropped + rest - remainder;
        ensure!(dropped.is_finite(), "丢弃的仿真时间累积溢出");
        let next_step = self.steps.checked_add(1).context("仿真步数已用尽")?;
        let mut frame = self.collect_frame()?;
        frame.scene_boundaries.extend_from_slice(boundaries);
        backend.step(&frame, FIXED_DT as f32)?;
        self.accumulator = remainder;
        self.dropped = dropped;
        self.steps = next_step;
        if self.options.lighting.illuminate_scene {
            self.bursts
                .extend(self.pending.iter().map(|event| (event.owner, event.anchor)));
            if self.bursts.len() > MAX_SCENE_LIGHT_ANCHORS {
                let drop_count = self.bursts.len() - MAX_SCENE_LIGHT_ANCHORS;
                self.bursts.drain(..drop_count);
            }
        } else {
            self.bursts.clear();
        }
        self.pending.clear();
        Ok(true)
    }

    pub fn encode_volume(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        backend: &impl SimulationBackend,
        renderer: &mut SceneVolumeRenderer,
        view: &VolumeView<'_>,
    ) -> Result<()> {
        renderer.set_debug(self.debug);
        renderer.show_bricks(self.debug_bricks);
        renderer.show_voxel_grid(self.debug_voxels);
        let source = self.render_source(backend);
        renderer.encode(
            queue,
            encoder,
            &source,
            backend.velocity(),
            backend.solver_field(),
            self.grid,
            self.options,
            view,
        )
    }

    fn scene_light_anchors(&self) -> Result<Vec<LightAnchor>> {
        // 爆发只在求解器中注入一次。归约始终使用作者发射器位置，
        // 避免依赖独立试炼的异步读回和临时爆发回收时机。
        let anchors: Vec<_> = self
            .emitters
            .iter()
            .filter(|(_, emitter)| emitter.options().active)
            .take(MAX_SCENE_LIGHT_ANCHORS + 1)
            .map(|(&id, emitter)| LightAnchor {
                id,
                position: emitter.position(),
                transient: emitter.uses_burst(),
            })
            .collect();
        ensure!(
            anchors.len() <= MAX_SCENE_LIGHT_ANCHORS,
            "场景烟火光源锚点超过上限"
        );
        Ok(anchors)
    }

    /// 在绘制场景表面前向同一帧追加发光归约和可选烟影源，无需提交或回读。
    /// 后续 `encode_volume` 需使用同一步模拟和相同的局部光向、强度；
    /// 放弃帧时宿主应调用 `renderer.invalidate()`。
    pub fn encode_scene_lighting(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        backend: &impl SimulationBackend,
        renderer: &mut SceneVolumeRenderer,
        sunlight: [f32; 4],
        smoke_slot: Option<u32>,
    ) -> Result<SceneLighting> {
        let anchors =
            if self.options.lighting.illuminate_scene && self.options.lighting.intensity > 0.0 {
                self.scene_light_anchors()?
            } else {
                Vec::new()
            };
        renderer.encode_scene_lighting(
            queue,
            encoder,
            &self.render_source(backend),
            &anchors,
            self.grid,
            self.options,
            sunlight,
            smoke_slot,
        )
    }

    pub fn update_lighting(
        &mut self,
        queue: &wgpu::Queue,
        backend: &impl SimulationBackend,
        renderer: &mut SceneVolumeRenderer,
    ) -> Result<bool> {
        self.bursts
            .retain(|(_, anchor)| !renderer.lights().finished(anchor.id));
        let anchors = self
            .emitters
            .iter()
            .filter(|(_, emitter)| !emitter.uses_burst())
            .map(|(&id, emitter)| LightAnchor {
                id,
                position: emitter.position(),
                transient: false,
            })
            .chain(self.bursts.iter().map(|(_, anchor)| *anchor))
            .collect::<Vec<_>>();
        renderer.sample_lights(
            queue,
            &self.render_source(backend),
            &anchors,
            self.grid,
            self.options,
        )
    }

    fn render_source<'a>(&self, backend: &'a impl SimulationBackend) -> RenderSource<'a> {
        if self.debug_bricks || self.debug_voxels {
            backend.render_source_with_bricks()
        } else {
            backend.render_source()
        }
    }

    pub fn stats(
        &self,
        backend: &impl SimulationBackend,
        renderer: &SceneVolumeRenderer,
    ) -> SimulationStats {
        let solver = backend.stats();
        SimulationStats {
            simulation_time: self.steps as f64 * FIXED_DT,
            dropped_time: self.dropped,
            estimated_memory_bytes: solver.memory_bytes.saturating_add(renderer.memory_bytes()),
            grid_limited: solver.grid_limited,
            active_voxels: solver.active_voxels,
        }
    }

    pub fn reset(
        &mut self,
        backend: &mut impl SimulationBackend,
        renderer: &mut SceneVolumeRenderer,
    ) -> Result<()> {
        backend.reset()?;
        renderer.reset();
        self.reset_clock();
        Ok(())
    }

    fn reset_clock(&mut self) {
        self.pending.clear();
        self.bursts.clear();
        self.accumulator = 0.0;
        self.dropped = 0.0;
        self.steps = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::pool_layout::{BrickSize, GridDivisor};

    #[test]
    fn scene_light_anchors_include_burst_emitters_without_waiting_for_a_readback() {
        let mut scene =
            FireSimulation::new(SimulationGrid::default(), SimulationOptions::default()).unwrap();
        let fire = EmitterOptions::preset(options::EmitterKind::Fire);
        let add = |scene: &mut FireSimulation, x| {
            scene
                .add_emitter(fire, RigidTransform::translation([x, 1., 0.]).unwrap())
                .unwrap()
        };
        let steady = add(&mut scene, 1.);
        let stopped = add(&mut scene, 2.);
        scene.emitter_mut(stopped).unwrap().stop();
        let burst = add(&mut scene, 3.);
        let mut preview = scene.emitter_preview(burst).unwrap();
        preview.burst_mode = true;
        scene.configure_emitter_preview(burst, preview).unwrap();
        // 多次触发不能增加光源槽位，热换配置清空爆发队列也不能移除锚点。
        for _ in 0..2 {
            scene.trigger_emitter_burst(burst).unwrap();
        }
        assert_eq!(scene.scene_light_anchors().unwrap().len(), 2);
        scene
            .restore_preview_configuration(&scene.preview_configuration())
            .unwrap();
        let anchors = scene.scene_light_anchors().unwrap();
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].id, steady);
        assert_eq!(anchors[1].id, burst);
        assert_eq!(anchors[1].position, [3., 1., 0.]);
        for _ in 2..MAX_SCENE_LIGHT_ANCHORS {
            add(&mut scene, 0.);
        }
        assert_eq!(
            scene.scene_light_anchors().unwrap().len(),
            MAX_SCENE_LIGHT_ANCHORS
        );
        scene.emitter_mut(stopped).unwrap().start();
        assert!(scene.scene_light_anchors().is_err());
    }

    #[test]
    fn preview_modes_keep_the_emitter_identity_and_queue_one_burst() {
        use crate::library::{handles::EmitterShape, options::VelocityOptions};

        let mut simulation =
            FireSimulation::new(SimulationGrid::default(), SimulationOptions::default()).unwrap();
        let id = simulation
            .add_emitter(
                EmitterOptions::preset(options::EmitterKind::Fire),
                RigidTransform::translation([1.0, 2.0, 3.0]).unwrap(),
            )
            .unwrap();
        let force = simulation
            .add_force(
                ForceOptions {
                    active: true,
                    field: options::ForceField::Wind {
                        direction: [1.0, 0.0, 0.0],
                        strength: 0.2,
                    },
                },
                Some(vec![id]),
            )
            .unwrap();
        let mut preview = simulation.emitter_preview(id).unwrap();
        preview.rotation = [0.0, 90.0, 0.0];
        preview.options.velocity = Some(VelocityOptions {
            direction: [1.0, 0.0, 0.0],
            speed: 2.0,
        });
        for shape in [EmitterShape::Box, EmitterShape::Disk, EmitterShape::Torus] {
            preview.shape = shape;
            simulation.configure_emitter_preview(id, preview).unwrap();
            let frame = simulation.collect_frame().unwrap();
            let [source] = frame.sources.as_slice() else {
                panic!("连续模式应保留一个发射器")
            };
            assert_eq!(source.id, id);
            assert_eq!(source.position, preview.position);
            assert!((source.velocity[2] + 2.0).abs() < 1e-5);
            assert!(
                matches!(&source.shape, SourceShape::Mesh { samples, .. } if !samples.is_empty())
            );
        }
        let invalid = EmitterPreview {
            size: [0.0; 3],
            ..preview
        };
        assert!(simulation.configure_emitter_preview(id, invalid).is_err());
        assert_eq!(simulation.emitter_preview(id), Some(preview));

        let grid = SimulationGrid {
            voxel_size: 0.1,
            ..simulation.grid()
        };
        simulation.replace_grid(grid).unwrap();
        let frame = simulation.collect_frame().unwrap();
        assert!(matches!(
            frame.sources[0].shape,
            SourceShape::Mesh { cell_size, .. } if cell_size == grid.voxel_size
        ));
        assert_eq!(simulation.emitter_preview(id), Some(preview));

        preview.burst_mode = true;
        preview.burst.charge.heat = 3.0;
        simulation.configure_emitter_preview(id, preview).unwrap();
        assert!(simulation.collect_frame().unwrap().sources.is_empty());
        assert_eq!(
            simulation.force(force).unwrap().targets.as_deref(),
            Some([].as_slice())
        );
        simulation.trigger_emitter_burst(id).unwrap();
        let frame = simulation.collect_frame().unwrap();
        let [burst] = frame.sources.as_slice() else {
            panic!("触发仅入队一次爆发")
        };
        assert_ne!(burst.id, id);
        assert_eq!(burst.position, preview.position);
        assert!((burst.emission.heat * FIXED_DT as f32 - 3.0).abs() < 1e-5);
        assert!(simulation.remove(id));
        assert!(simulation.collect_frame().unwrap().sources.is_empty());
    }

    #[test]
    fn authored_mesh_tracks_the_preview_and_grid() {
        use crate::library::{emitter_geometry, handles::EmitterShape};

        let mut simulation =
            FireSimulation::new(SimulationGrid::default(), SimulationOptions::default()).unwrap();
        let id = simulation
            .add_emitter(
                EmitterOptions::preset(options::EmitterKind::Fire),
                RigidTransform::default(),
            )
            .unwrap();
        let mut preview = simulation.emitter_preview(id).unwrap();
        preview.shape = EmitterShape::Mesh;
        assert!(simulation.configure_emitter_preview(id, preview).is_err());
        assert_eq!(
            simulation.emitter_preview(id).unwrap().shape,
            EmitterShape::Sphere
        );
        let triangles = emitter_geometry::triangles(EmitterShape::Box, [1.0; 3], 1.0);
        simulation
            .configure_emitter_preview_with_mesh(
                id,
                preview,
                Some(EmitterMesh {
                    triangles,
                    collides: true,
                }),
            )
            .unwrap();

        let check_mesh = |simulation: &mut FireSimulation, expected_area: f32| {
            let frame = simulation.collect_frame().unwrap();
            assert!(matches!(
                frame.sources[0].shape,
                SourceShape::Mesh { area, cell_size, .. }
                    if (area - expected_area).abs() < 1e-5 && cell_size == simulation.grid().voxel_size
            ));
            let [
                ColliderFrame::Mesh {
                    origin,
                    shape,
                    occupancy_words,
                },
            ] = frame.colliders.as_slice()
            else {
                panic!("发射器应提供同一网格的碰撞体")
            };
            assert!(occupancy_words.iter().any(|&word| word != 0));
            (*origin, *shape)
        };
        let (origin, shape) = check_mesh(&mut simulation, 6.0);
        preview.position[0] = simulation.grid().voxel_size * 10.0;
        simulation.configure_emitter_preview(id, preview).unwrap();
        let (moved_origin, _) = check_mesh(&mut simulation, 6.0);
        assert!((9..=11).contains(&(moved_origin[0] - origin[0])));

        preview.shape = EmitterShape::Sphere;
        simulation.configure_emitter_preview(id, preview).unwrap();
        assert!(simulation.collect_frame().unwrap().colliders.is_empty());
        preview.shape = EmitterShape::Mesh;
        preview.size = [2.0; 3];
        simulation.configure_emitter_preview(id, preview).unwrap();
        let (_, scaled_shape) = check_mesh(&mut simulation, 24.0);
        assert!(scaled_shape[0] > shape[0]);

        simulation
            .replace_grid(SimulationGrid {
                voxel_size: 0.1,
                ..simulation.grid()
            })
            .unwrap();
        check_mesh(&mut simulation, 24.0);
        preview.burst_mode = true;
        simulation.configure_emitter_preview(id, preview).unwrap();
        assert!(simulation.collect_frame().unwrap().colliders.is_empty());
    }

    #[test]
    fn copying_and_removing_a_collider_changes_solver_geometry() {
        use crate::library::handles::AnalyticCollider;

        let mut simulation =
            FireSimulation::new(SimulationGrid::default(), SimulationOptions::default()).unwrap();
        let shape = Collider::analytic(
            AnalyticCollider::Sphere { radius: 0.4 },
            RigidTransform::translation([0.0, 0.8, 0.0]).unwrap(),
        )
        .unwrap();
        let original = simulation.add_collider(shape).unwrap();
        let copy = simulation.duplicate_object(original).unwrap();
        assert_ne!(original, copy);
        assert_eq!(simulation.collect_frame().unwrap().colliders.len(), 2);
        assert!(simulation.remove(original));
        assert!(matches!(
            simulation.collect_frame().unwrap().colliders.as_slice(),
            [ColliderFrame::Sphere {
                center: [0.0, 0.8, 0.0],
                radius: 0.4
            }]
        ));
        assert!(simulation.remove(copy));
        assert!(simulation.collect_frame().unwrap().colliders.is_empty());
    }

    #[test]
    fn restoring_a_snapshot_preserves_ids_and_rejects_a_different_grid() {
        let grid = SimulationGrid::default();
        let options = SimulationOptions::default();
        let mut source = FireSimulation::new(grid, options).unwrap();
        let emitter = EmitterOptions::preset(options::EmitterKind::Fire);
        let id = source
            .add_emitter(emitter, RigidTransform::default())
            .unwrap();
        let snapshot = source.preview_configuration();
        let mut target = FireSimulation::new(grid, options).unwrap();
        target.restore_preview_configuration(&snapshot).unwrap();
        let next = target
            .add_emitter(emitter, RigidTransform::default())
            .unwrap();
        assert!(next > id);

        target
            .replace_grid(SimulationGrid {
                voxel_size: 0.123,
                ..grid
            })
            .unwrap();
        assert!(target.restore_preview_configuration(&snapshot).is_err());
        assert!(target.emitter(next).is_some());
    }

    #[test]
    fn grid_replacement_preserves_objects_and_discards_old_fluid_state() {
        let initial_grid = SimulationGrid::default();
        let mut options = SimulationOptions::default();
        options.motion.buoyancy = 1.0;
        let mut simulation = FireSimulation::new(initial_grid, options).unwrap();
        let transform = RigidTransform::translation([0.0, 1.0, 0.0]).unwrap();
        let emitter_options = EmitterOptions::preset(options::EmitterKind::Fire);
        let emitter = simulation.add_emitter(emitter_options, transform).unwrap();
        let force_options = ForceOptions {
            active: true,
            field: options::ForceField::Turbulence {
                strength: 0.5,
                scale: 2.0,
            },
        };
        let force = simulation
            .add_force(force_options, Some(vec![emitter]))
            .unwrap();
        let explosion = simulation
            .add_explosion(ExplosionOptions::default(), transform)
            .unwrap();
        simulation.trigger(explosion, None).unwrap();
        simulation.steps = 120;

        let invalid = SimulationGrid {
            voxel_size: f32::NAN,
            ..initial_grid
        };
        assert!(simulation.replace_grid(invalid).is_err());
        assert_eq!(simulation.grid(), initial_grid);
        assert_eq!(simulation.steps, 120);
        assert_eq!(simulation.pending.len(), 1);

        let grid = SimulationGrid {
            voxel_size: 0.1,
            brick_size: BrickSize::ThirtyTwo,
            velocity_divisor: GridDivisor::Full,
            smoke_divisor: GridDivisor::Quarter,
            scalar_correction: false,
            ..initial_grid
        };
        simulation.replace_grid(grid).unwrap();
        assert_eq!(simulation.grid(), grid);
        assert_eq!(simulation.steps, 0);
        assert!(simulation.pending.is_empty());
        assert_eq!(simulation.options().motion.buoyancy, 1.0);
        assert_eq!(
            simulation.emitter(emitter).unwrap().options(),
            emitter_options
        );
        assert_eq!(
            simulation.emitter(emitter).unwrap().position(),
            [0.0, 1.0, 0.0]
        );
        let force = simulation.force(force).unwrap();
        assert_eq!(force.options(), force_options);
        assert_eq!(force.targets.as_deref(), Some(&[emitter][..]));
    }

    #[test]
    fn swept_emitter_propagates_previous_pose_and_clears_on_reset() {
        let mut simulation =
            FireSimulation::new(SimulationGrid::default(), SimulationOptions::default()).unwrap();
        let emitter = simulation
            .add_emitter(
                EmitterOptions {
                    radius: 0.25,
                    ..EmitterOptions::preset(crate::library::options::EmitterKind::Fire)
                },
                RigidTransform::translation([2.0, 1.0, 0.0]).unwrap(),
            )
            .unwrap();
        simulation
            .set_emitter_sweep_previous(emitter, Some(([0.0, 1.0, 0.0], 0.2)))
            .unwrap();
        let source = simulation
            .emitter(emitter)
            .unwrap()
            .source(false)
            .expect("active sphere emitter");
        assert_eq!(source.previous_position, Some([0.0, 1.0, 0.0]));
        assert_eq!(source.previous_radius, Some(0.2));

        assert!(
            simulation
                .set_emitter_sweep_previous(emitter, Some(([0.0, 1.0, 0.0], 0.0)))
                .is_err()
        );
        simulation.clear_emitter_sweeps();
        let cleared = simulation.emitter(emitter).unwrap().source(false).unwrap();
        assert_eq!(cleared.previous_position, None);
        assert_eq!(cleared.previous_radius, None);
    }

    #[test]
    fn trail_segment_validation_rejects_bad_values_and_counts() {
        let valid = TrailSegment {
            start: [0.0, 1.0, 0.0],
            end: [1.0, 1.0, 0.0],
            start_radius: 0.2,
            end_radius: 0.25,
            start_age: 1.0,
            end_age: 0.0,
            emission: Emission::default(),
            velocity: [5.0, 0.0, 0.0],
            spread_rate: 0.4,
            turbulence: 0.5,
        };
        valid.validate().unwrap();
        assert!(
            TrailSegment {
                start_radius: 0.0,
                ..valid
            }
            .validate()
            .is_err()
        );
        assert!(
            TrailSegment {
                start_age: -0.1,
                ..valid
            }
            .validate()
            .is_err()
        );
        assert!(
            TrailSegment {
                spread_rate: 20.0,
                ..valid
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    #[ignore = "需要支持 SHADER_F16 的真实 GPU 设备以验证着色器编译与首帧 <20ms 耗时"]
    fn seed_trail_gpu_smoke_and_latency() {
        use std::future::Future;
        use std::pin::pin;
        use std::task::{Context, Poll, Wake, Waker};

        struct ThreadWaker(std::thread::Thread);
        impl Wake for ThreadWaker {
            fn wake(self: std::sync::Arc<Self>) {
                self.0.unpark();
            }
        }
        fn block_on<F: Future>(fut: F) -> F::Output {
            let waker = Waker::from(std::sync::Arc::new(ThreadWaker(std::thread::current())));
            let mut cx = Context::from_waker(&waker);
            let mut fut = pin!(fut);
            loop {
                match fut.as_mut().poll(&mut cx) {
                    Poll::Ready(val) => return val,
                    Poll::Pending => std::thread::park(),
                }
            }
        }

        let instance = wgpu::Instance::default();
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("GPU adapter");
        let features = wgpu::Features::SHADER_F16
            | (adapter.features() & wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("seed_trail_test"),
            required_features: features,
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .expect("GPU device");

        // 使用与 three_d 作品默认烟火一致的网格规格（0.08m 体素、8³ 砖块、262,144 体素预算）。
        let grid = SimulationGrid {
            voxel_size: 0.08,
            brick_size: crate::engine::pool_layout::BrickSize::Eight,
            ..SimulationGrid::default()
        };
        let mut options = SimulationOptions::default();
        options.grid.max_voxels = 262_144;
        let mut sim = FireSimulation::new(grid, options).unwrap();
        let mut solver =
            crate::engine::sparse_fluid::SparseFluid::new(&device, &queue, grid, 512, 128).unwrap();

        let segments: Vec<TrailSegment> = (0..24)
            .map(|i| {
                let u0 = i as f32 / 24.0;
                let u1 = (i + 1) as f32 / 24.0;
                TrailSegment {
                    start: [-6.0 + u0 * 6.0, 1.0 + (u0 * 3.14).sin() * 0.6, 0.0],
                    end: [-6.0 + u1 * 6.0, 1.0 + (u1 * 3.14).sin() * 0.6, 0.0],
                    start_radius: 0.22,
                    end_radius: 0.22,
                    start_age: 2.0 * (1.0 - u0),
                    end_age: 2.0 * (1.0 - u1),
                    emission: Emission {
                        flame: 1.0,
                        heat: 8.0,
                        smoke: 2.0,
                        fuel: 0.0,
                    },
                    velocity: [3.0, 0.0, 0.0],
                    spread_rate: 0.35,
                    turbulence: 0.6,
                }
            })
            .collect();

        // Warm up once, then measure reset + seed_trail + GPU finish.
        sim.seed_trail(&mut solver, &segments, 2).unwrap();
        let _ = device.poll(wgpu::PollType::wait_indefinitely());

        solver.reset().unwrap();
        let start = std::time::Instant::now();
        sim.seed_trail(&mut solver, &segments, 2).unwrap();
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let boxes = solver.render_source().boxes.len();
        println!("seed_trail_gpu_smoke_and_latency: {elapsed_ms:.2} ms, render_boxes={boxes}");
        assert!(boxes > 0, "首帧应立即产出非空渲染包围盒");
        assert!(
            elapsed_ms < 20.0,
            "首帧 seed_trail + 2 步松弛耗时 {elapsed_ms:.2} ms 超过 20 ms 预算"
        );
    }
}
