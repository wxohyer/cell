use super::*;
use crate::{
    asset::{AssetError, AssetResult, require},
    runtime::TimeSample,
};
use std::{collections::BTreeMap, sync::Arc};
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParticleId {
    pub emitter: LocalId,
    pub cycle: i64,
    pub kind: u8,
    pub index: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleDraw {
    pub id: ParticleId,
    pub position: [f64; 3],
    pub size: f64,
    pub color: [f32; 4],
    pub output: EvaluatedOutput,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceDraw {
    pub id: LocalId,
    pub transform: [[f64; 4]; 4],
    pub geometry: SurfaceGeometry,
    pub color: [f32; 4],
    pub output: EvaluatedOutput,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluatedOutput {
    pub texture: LocalId,
    pub blend: BlendMode,
    pub intensity: f32,
    pub uv: UvTransform,
    pub time_seconds: f64,
    pub frame: Option<AtlasFrame>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasFrame {
    pub columns: u32,
    pub rows: u32,
    pub index: u32,
    pub padding_pixels: u32,
}
/// Immutable solver request. The GPU field belongs to a view, never to a snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct FireDraw {
    pub path_sampler: FirePathSampler,
    pub system: LocalId,
    pub definition: Arc<FireSimulationDefinition>,
    pub local_to_world: [[f64; 4]; 4],
    pub local_wind: EffectWind,
    pub seed: u32,
    pub tint: [f32; 4],
    /// Shared, immutable analytic trajectories for reconstructing intermediate fixed steps.
    /// Only mixed frames carry tracks. No GPU state or offsets enter the author asset.
    pub particle_tracks: Arc<[ParticleTrack]>,
    /// Render-only playback identity. A seek/replay changes the generation;
    /// natural wraps change only the cycle. The authored phase stays local.
    pub request_generation: u64,
    pub duration_ticks: u32,
    pub phase_ticks: f64,
    pub cycle: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectFrame {
    pub fire: Vec<FireDraw>,
    pub fluid: Vec<FluidDraw>,
    pub particles: Vec<ParticleDraw>,
    pub surfaces: Vec<SurfaceDraw>,
    pub volumes: Vec<VolumeDraw>,
}
#[derive(Clone, Debug)]
pub struct EffectInstance {
    pub enabled: bool,
    pub seed_override: Option<u32>,
    pub tint: [f64; 4],
    pub intensity: f64,
    pub anchors: BTreeMap<LocalId, [[f64; 4]; 4]>,
}
impl Default for EffectInstance {
    fn default() -> Self {
        Self {
            enabled: true,
            seed_override: None,
            tint: [1.; 4],
            intensity: 1.,
            anchors: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct EffectProgram {
    asset: EffectAsset,
    paths: BTreeMap<LocalId, Arc<CompiledPath>>,
    solids: BTreeMap<LocalId, Arc<[collision_groups::Solid]>>,
    forces: BTreeMap<LocalId, Arc<[FireForceField]>>,
    fire: Vec<(LocalId, bool, Arc<FireSimulationDefinition>)>,
    fluid: Vec<(LocalId, Arc<FluidSystemDefinition>)>,
}
#[derive(Clone, Debug, PartialEq)]
struct PathPoint {
    distance: f64,
    segment: usize,
    t: f64,
    tangent: [f64; 3],
    normal: [f64; 3],
}
#[derive(Clone, Debug, PartialEq)]
struct CompiledPath {
    transform: EffectTransform,
    segments: Vec<[[f64; 3]; 4]>,
    points: Vec<PathPoint>,
    length: f64,
}
impl EffectAsset {
    pub fn compile(&self) -> AssetResult<EffectProgram> {
        self.validate()?;
        let paths = self
            .paths
            .iter()
            .map(|p| (p.id.clone(), Arc::new(CompiledPath::new(p))))
            .collect();
        let mut bindings = BTreeMap::<LocalId, Vec<FireForceField>>::new();
        for force in self.force_fields.iter().filter(|f| f.object.enabled) {
            if let FireObjectKind::Force(field) = &force.object.kind {
                for target in &force.emitters {
                    if let ForceEmitter::Particle(id) = target {
                        bindings.entry(id.clone()).or_default().push(field.field);
                    }
                }
            }
        }
        Ok(EffectProgram {
            solids: self.particle_solids(),
            forces: bindings
                .into_iter()
                .map(|(id, fields)| (id, fields.into()))
                .collect(),
            asset: self.clone(),
            fire: self
                .systems
                .iter()
                .enumerate()
                .flat_map(|(index, s)| {
                    self.projected_fire_groups(index)
                        .into_iter()
                        .map(move |layer| (s.id.clone(), s.enabled, Arc::new(layer.into_owned())))
                })
                .collect(),
            fluid: self
                .systems
                .iter()
                .filter(|s| s.enabled)
                .filter_map(|s| {
                    s.fluid()
                        .map(|definition| (s.id.clone(), Arc::new(definition.clone())))
                })
                .collect(),
            paths,
        })
    }
}
impl EffectProgram {
    pub fn asset(&self) -> &EffectAsset {
        &self.asset
    }
    pub fn evaluate(
        &self,
        time: TimeSample,
        instance: &EffectInstance,
    ) -> AssetResult<EffectFrame> {
        self.evaluate_inner(time, instance, None)
    }

    pub fn evaluate_controlled(
        &self,
        time: TimeSample,
        instance: &EffectInstance,
        controls: &EffectControls,
    ) -> AssetResult<EffectFrame> {
        let bound = controls.bind(&self.asset, instance)?;
        self.evaluate_inner(time, &bound, Some(controls))
    }

    fn evaluate_inner(
        &self,
        time: TimeSample,
        instance: &EffectInstance,
        controls: Option<&EffectControls>,
    ) -> AssetResult<EffectFrame> {
        require(
            time.fraction.is_finite()
                && (0. ..1.).contains(&time.fraction)
                && time.absolute_tick.unsigned_abs() <= 1_000_000_000_000,
            "effect sample time",
        )?;
        require(
            instance
                .tint
                .iter()
                .all(|v| v.is_finite() && (0. ..=1.).contains(v))
                && instance.intensity.is_finite()
                && (0. ..=16.).contains(&instance.intensity),
            "effect instance appearance",
        )?;
        if !instance.anchors.is_empty() {
            require(
                instance.anchors.len() == self.asset.anchors.len()
                    && self
                        .asset
                        .anchors
                        .iter()
                        .all(|a| instance.anchors.contains_key(&a.id)),
                "incomplete effect anchor snapshot",
            )?;
        }
        for matrix in instance.anchors.values() {
            require(
                matrix
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() <= 1e8)
                    && matrix[0][3] == 0.
                    && matrix[1][3] == 0.
                    && matrix[2][3] == 0.
                    && matrix[3][3] == 1.,
                "effect anchor matrix",
            )?;
        }
        let mut frame = EffectFrame::default();
        let t = time.ticks();
        let d = self.asset.duration_ticks as f64;
        if !instance.enabled || (self.asset.play_mode == PlayMode::Once && (t < 0. || t >= d)) {
            return Ok(frame);
        }
        let phase = if self.asset.play_mode == PlayMode::Periodic {
            time.phase(self.asset.duration_ticks)
        } else {
            t
        };
        let cycle = if self.asset.play_mode == PlayMode::Periodic {
            time.cycle(self.asset.duration_ticks)
        } else {
            0
        };
        let seed = instance.seed_override.unwrap_or(self.asset.seed);
        let tint = std::array::from_fn(|i| {
            let gain = if i == 3 { 1. } else { instance.intensity };
            (instance.tint[i] * gain) as f32
        });
        for (system, definition) in &self.fluid {
            let local_to_world = self.anchor(&definition.anchor, instance);
            // Fire's vector-magnitude cap does not apply to liquid. Let the
            // receiver combine XZ acceleration with authored forces before clamping.
            let wind = FluidDraw::anchor_space(local_to_world)?
                .to_local(self.asset.wind.into())?
                .acceleration
                .unwrap_or_default();
            frame.fluid.push(FluidDraw {
                system: system.clone(),
                definition: definition.clone(),
                local_to_world,
                local_wind: EffectWind(wind.map(|v| v as f32)),
                seed,
                tint,
                phase_ticks: phase,
                cycle,
            });
        }
        for (system, authored_enabled, definition) in &self.fire {
            let fire_ctrl = controls.and_then(|c| c.fire_simulations.get(system));
            if !fire_ctrl
                .and_then(|c| c.enabled)
                .unwrap_or(*authored_enabled)
            {
                continue;
            }
            let has_emitter_overrides = controls
                .is_some_and(|c| c.fire_emitters.keys().any(|(sys_id, _)| sys_id == system));
            let has_sim_overrides = fire_ctrl.is_some_and(|c| c.has_definition_overrides());
            let effective_def = if has_sim_overrides || has_emitter_overrides {
                let mut cloned = (**definition).clone();
                if let Some(c) = controls {
                    c.apply_fire_overrides(system, &mut cloned, t);
                }
                Arc::new(cloned)
            } else {
                definition.clone()
            };
            let local_to_world = self.anchor(&effective_def.anchor, instance);
            let effective_wind = fire_ctrl
                .and_then(|c| c.wind)
                .unwrap_or(self.asset.wind)
                .in_local_space(local_to_world)?;
            let reset_gen = fire_ctrl.map_or(0, |c| c.reset_generation);
            let mut path_sampler = FirePathSampler::from_paths(&self.asset, &effective_def, |id| {
                self.paths.get(id).cloned()
            });
            if let Some(c) = controls.filter(|_| has_emitter_overrides) {
                for ((sys, id), control) in &c.fire_emitters {
                    if sys == system
                        && path_sampler.sources.contains_key(id)
                        && let Some(value) = control.path_progress
                    {
                        path_sampler.progress.insert(id.clone(), value);
                    }
                }
            }
            frame.fire.push(FireDraw {
                path_sampler,
                system: system.clone(),
                definition: effective_def,
                local_to_world,
                local_wind: effective_wind,
                seed,
                tint,
                particle_tracks: Arc::default(),
                request_generation: time.request_generation.wrapping_add(reset_gen),
                duration_ticks: self.asset.duration_ticks,
                phase_ticks: phase,
                cycle,
            });
        }
        let mut tracks = Vec::new();
        for (system, ps_enabled, e) in self
            .asset
            .systems
            .iter()
            .filter_map(|s| s.particles().map(|p| (&s.id, s.enabled, p)))
            .flat_map(|(id, enabled, system)| system.emitters.iter().map(move |e| (id, enabled, e)))
        {
            let ps_ctrl = controls.and_then(|c| c.particle_systems.get(system));
            if !ps_ctrl.and_then(|c| c.enabled).unwrap_or(ps_enabled) {
                continue;
            }
            let effective_wind = ps_ctrl.and_then(|c| c.wind).unwrap_or(self.asset.wind);
            let effective_time_scale = ps_ctrl.and_then(|c| c.time_scale).unwrap_or(1.0);
            let effective_lifetime =
                controls.map_or(e.lifetime_ticks, |c| c.emitter_lifetime_ticks(e));
            let effective_motion =
                controls.map_or_else(|| e.motion.clone(), |c| c.emitter_motion(e));
            let velocity_override = controls.and_then(|c| c.emitter_velocity_override(&e.id));
            let transform = controls.map_or(e.transform, |c| c.emitter_transform(e));
            let matrix = matrix_mul(self.anchor(&e.anchor, instance), transform.matrix());
            let matrix = match &effective_motion {
                Motion::Path { path, .. } if velocity_override.is_none() => {
                    matrix_mul(matrix, self.paths[path].transform.matrix())
                }
                _ => matrix,
            };
            let track = ParticleTrack {
                system: system.clone(),
                emitter: e.id.clone(),
                seed,
                lifetime_ticks: effective_lifetime,
                matrix,
                wind: effective_wind,
                collision: controls.map_or(e.collision, |c| c.emitter_collision(e)),
                solids: self.solids.get(&e.id).cloned(),
                forces: self.forces.get(&e.id).cloned(),
                motion: effective_motion,
                velocity_override,
                time_scale: effective_time_scale,
                path: match &e.motion {
                    Motion::Path { path, .. } => Some(self.paths[path].clone()),
                    Motion::Ballistic { .. } => None,
                },
            };
            let first_particle = frame.particles.len();
            let history = controls.and_then(|c| c.emitters.get(&e.id));
            for birth_cycle in if self.asset.play_mode == PlayMode::Periodic {
                cycle - 1..=cycle
            } else {
                0..=0
            } {
                let local_t = phase + (cycle - birth_cycle) as f64 * d;
                let rate = e.rate_per_second;
                let cycle_start = birth_cycle * i64::from(self.asset.duration_ticks);
                if let Some(history) = history.filter(|_| effective_time_scale > 0.0) {
                    history.births(
                        e,
                        cycle_start,
                        local_t,
                        effective_lifetime[1],
                        effective_time_scale,
                        |index, age| {
                            self.particle(
                                e,
                                &track,
                                birth_cycle,
                                0,
                                index,
                                age,
                                instance,
                                &mut frame,
                            );
                        },
                    )?;
                } else if rate > 0 && effective_time_scale > 0.0 {
                    let scaled_rate = (rate as f64 * effective_time_scale).clamp(1.0, 4096.0);
                    let life_window = effective_lifetime[1] as f64 / effective_time_scale;
                    let total = if (effective_time_scale - 1.0).abs() <= f64::EPSILON {
                        ((e.window[1] - e.window[0]) as u64 * rate as u64).div_ceil(120) as u32
                    } else {
                        ((e.window[1] - e.window[0]) as f64 * scaled_rate / 120.).ceil() as u32
                    };
                    let lo = ((((local_t - life_window - e.window[0] as f64) * scaled_rate / 120.)
                        .floor()
                        + 1.)
                        .max(0.) as u32)
                        .min(total);
                    let hi = (((local_t - e.window[0] as f64) * scaled_rate / 120.)
                        .floor()
                        .max(-1.) as i64
                        + 1)
                    .max(0)
                    .min(total as i64) as u32;
                    for k in lo..hi {
                        let age = if (effective_time_scale - 1.0).abs() <= f64::EPSILON {
                            (local_t * rate as f64
                                - (e.window[0] as u64 * rate as u64 + k as u64 * 120) as f64)
                                / rate as f64
                        } else {
                            (local_t * scaled_rate
                                - (e.window[0] as f64 * scaled_rate + k as f64 * 120.))
                                / scaled_rate
                        };
                        self.particle(e, &track, birth_cycle, 0, k, age, instance, &mut frame);
                    }
                }
                let mut index = 0;
                for b in &e.bursts {
                    let burst_age = local_t - b.tick as f64;
                    if history.is_none_or(|h| h.enabled_at(e, cycle_start + i64::from(b.tick)))
                        && burst_age >= 0.0
                        && burst_age * effective_time_scale < (effective_lifetime[1] as f64)
                    {
                        for k in 0..b.count {
                            self.particle(
                                e,
                                &track,
                                birth_cycle,
                                1,
                                index + k,
                                burst_age,
                                instance,
                                &mut frame,
                            );
                        }
                    }
                    index += b.count;
                }
            }
            if let Some(c) = controls {
                if let Some(bursts) = c.dynamic_bursts.get(&e.id) {
                    let max_life = f64::from(effective_lifetime[1]);
                    for b in bursts {
                        let age = t - b.tick as f64;
                        if age >= 0.0 && age * effective_time_scale < max_life {
                            for k in 0..b.count {
                                self.particle(
                                    e,
                                    &track,
                                    b.cycle,
                                    2,
                                    b.base_index.wrapping_add(k),
                                    age,
                                    instance,
                                    &mut frame,
                                );
                            }
                        }
                    }
                }
                let intensity = c.emitter_intensity(e);
                if intensity != e.output.intensity {
                    for particle in &mut frame.particles[first_particle..] {
                        particle.output.intensity = (intensity * instance.intensity) as f32;
                    }
                }
                let size_override = c.size_overrides.get(&e.id);
                let size = c.sizes.get(&e.id);
                let tint = c.tints.get(&e.id);
                if size_override.is_some() || size.is_some() || tint.is_some() {
                    let matrix_scale = (0..3)
                        .map(|i| matrix[i][0].hypot(matrix[i][1]).hypot(matrix[i][2]))
                        .fold(0., f64::max);
                    for particle in &mut frame.particles[first_particle..] {
                        if let Some(&abs_size) = size_override {
                            particle.size = abs_size * matrix_scale;
                        }
                        if let Some(size) = size {
                            particle.size *= size;
                        }
                        if let Some(tint) = tint {
                            particle.color = std::array::from_fn(|i| particle.color[i] * tint[i]);
                        }
                    }
                }
            }
            if !frame.fire.is_empty() && frame.particles.len() > first_particle {
                tracks.push(track);
            }
        }
        if !tracks.is_empty() {
            let tracks: Arc<[ParticleTrack]> = tracks.into();
            for draw in &mut frame.fire {
                draw.particle_tracks = tracks.clone();
            }
        }
        for s in &self.asset.surfaces {
            if phase < s.window[0] as f64 || phase >= s.window[1] as f64 {
                continue;
            }
            let elapsed = phase - s.window[0] as f64;
            let u = elapsed / (s.window[1] - s.window[0]) as f64;
            let mut transform = s.transform;
            let scale = sample_array(&s.scale_over_phase, u);
            for (v, m) in transform.scale.iter_mut().zip(scale) {
                *v *= m;
            }
            frame.surfaces.push(SurfaceDraw {
                id: s.id.clone(),
                transform: matrix_mul(self.anchor(&s.anchor, instance), transform.matrix()),
                geometry: s.geometry.clone(),
                color: color(sample_array(&s.color_over_phase, u), instance.tint),
                output: output(&s.output, elapsed / 120., u, instance.intensity),
            });
        }
        for volume in &self.asset.volumes {
            if phase >= f64::from(volume.window[0]) && phase < f64::from(volume.window[1]) {
                frame.volumes.push(super::volume_evaluate::evaluate_volume(
                    volume,
                    &self.asset,
                    phase,
                    seed,
                    instance,
                    |id| self.anchor(id, instance),
                )?);
            }
        }
        // Match the editor's active path space. A standalone curve uses the effect origin.
        for path in &self.asset.paths {
            let Some(render) = &path.render else { continue };
            let matrix = self
                .asset
                .emitters()
                .find(|e| matches!(&e.motion, Motion::Path {path: id, ..} if id == &path.id))
                .map_or_else(
                    || self.anchor(&self.asset.anchors[0].id, instance),
                    |e| {
                        let transform = controls.map_or(e.transform, |c| c.emitter_transform(e));
                        matrix_mul(self.anchor(&e.anchor, instance), transform.matrix())
                    },
                );
            let matrix = matrix_mul(matrix, path.transform.matrix());
            let scale = (0..3)
                .map(|i| matrix[i][0].hypot(matrix[i][1]).hypot(matrix[i][2]))
                .fold(0., f64::max);
            for (segment, points) in path.segments.iter().enumerate() {
                for step in usize::from(segment != 0)..=PATH_RENDER_STEPS {
                    let local = bezier(points, step as f64 / PATH_RENDER_STEPS as f64);
                    frame.particles.push(ParticleDraw {
                        id: ParticleId {
                            emitter: path.id.clone(),
                            cycle,
                            kind: PATH_RENDER_KIND,
                            index: (segment * PATH_RENDER_STEPS + step) as u32,
                        },
                        position: transform_point(matrix, local),
                        size: render.width * scale,
                        color: color([1.; 4], instance.tint),
                        output: EvaluatedOutput {
                            texture: render.texture.clone(),
                            blend: BlendMode::Alpha,
                            intensity: instance.intensity as f32,
                            uv: Default::default(),
                            time_seconds: phase / 120.,
                            frame: None,
                        },
                    });
                }
            }
        }
        if frame.particles.len() > MAX_PARTICLES {
            return Err(AssetError::Budget);
        }
        Ok(frame)
    }
    fn anchor(&self, id: &LocalId, instance: &EffectInstance) -> [[f64; 4]; 4] {
        instance.anchors.get(id).copied().unwrap_or_else(|| {
            self.asset
                .anchors
                .iter()
                .find(|a| &a.id == id)
                .expect("validated anchor")
                .preview_transform
                .matrix()
        })
    }
    #[allow(clippy::too_many_arguments)]
    fn particle(
        &self,
        e: &Emitter,
        track: &ParticleTrack,
        cycle: i64,
        kind: u8,
        index: u32,
        age: f64,
        instance: &EffectInstance,
        frame: &mut EffectFrame,
    ) {
        let lifetime = track.lifetime(kind, index);
        let effective_age = age * track.time_scale;
        if effective_age < 0. || effective_age >= lifetime as f64 {
            return;
        }
        let u = effective_age / lifetime as f64;
        let matrix = track.matrix;
        let scale = (0..3)
            .map(|i| matrix[i][0].hypot(matrix[i][1]).hypot(matrix[i][2]))
            .fold(0., f64::max);
        let Some(position) = track.sample(kind, index, effective_age, u) else {
            return;
        };
        frame.particles.push(ParticleDraw {
            id: ParticleId {
                emitter: e.id.clone(),
                cycle,
                kind,
                index,
            },
            position,
            size: sample_scalar(&e.size_over_life, u) * scale,
            color: color(sample_array(&e.color_over_life, u), instance.tint),
            output: output(&e.output, effective_age / 120., u, instance.intensity),
        });
    }
}
/// Frozen emitter kinematics. A later solver catch-up uses the same path,
/// RNG and wind as the original particle without evaluating the whole effect again.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleTrack {
    pub system: LocalId,
    pub emitter: LocalId,
    seed: u32,
    lifetime_ticks: [u32; 2],
    matrix: [[f64; 4]; 4],
    wind: EffectWind,
    collision: ParticleCollision,
    solids: Option<Arc<[collision_groups::Solid]>>,
    forces: Option<Arc<[FireForceField]>>,
    motion: Motion,
    velocity_override: Option<[f64; 3]>,
    time_scale: f64,
    path: Option<Arc<CompiledPath>>,
}

impl ParticleTrack {
    fn lifetime(&self, kind: u8, index: u32) -> u32 {
        let [min, max] = self.lifetime_ticks;
        min + random_word(self.seed, &self.emitter, kind, index, 0) % (max - min + 1)
    }

    pub fn position_at(&self, id: &ParticleId, seconds: f64) -> Option<[f64; 3]> {
        let age = seconds * f64::from(TICK_RATE) * self.time_scale;
        let lifetime = f64::from(self.lifetime(id.kind, id.index));
        if id.emitter != self.emitter || !(0.0..lifetime).contains(&age) {
            return None;
        }
        self.sample(id.kind, id.index, age, age / lifetime)
    }

    fn sample(&self, kind: u8, index: u32, age: f64, u: f64) -> Option<[f64; 3]> {
        let Some(solids) = &self.solids else {
            return Some(self.free_position(kind, index, age, u));
        };
        let lifetime = f64::from(self.lifetime(kind, index));
        collision_groups::sample_motion(solids, self.collision, u, |fraction| {
            // Preserve the exact input age before contact, without a divide/multiply round trip.
            let tick = if fraction == u {
                age
            } else {
                lifetime * fraction
            };
            self.free_position(kind, index, tick, fraction)
        })
    }

    fn free_position(&self, kind: u8, index: u32, age: f64, u: f64) -> [f64; 3] {
        let mut position = self.base_position(kind, index, age, u);
        let Some(fields) = &self.forces else {
            return position;
        };
        // Two-point Gauss integration of (t-s) a(x_base(s),s). The same frozen
        // path is used for seeks, solver catch-up, and every field, independent of FPS.
        let seconds = age / f64::from(TICK_RATE);
        for fraction in [0.21132486540518713, 0.7886751345948129] {
            let p = self.base_position(kind, index, age * fraction, u * fraction);
            let weight = 0.5 * seconds * seconds * (1. - fraction);
            for field in fields.iter() {
                let acceleration = force_acceleration(*field, p, seconds * fraction);
                for i in 0..3 {
                    position[i] += weight * acceleration[i];
                }
            }
        }
        position
    }

    fn base_position(&self, kind: u8, index: u32, age: f64, u: f64) -> [f64; 3] {
        let random = |c| random_unit(self.seed, &self.emitter, kind, index, c);
        let local = if let Some(vel) = self.velocity_override {
            let sec = age / 120.;
            let acc = match &self.motion {
                Motion::Ballistic { acceleration, .. } => *acceleration,
                Motion::Path { .. } => [0.0; 3],
            };
            std::array::from_fn(|i| vel[i] * sec + 0.5 * acc[i] * sec * sec)
        } else {
            match &self.motion {
                Motion::Path { radius, .. } => self.path.as_ref().expect("compiled path").sample(
                    u,
                    radius * random(1).sqrt(),
                    random(2) * std::f64::consts::TAU,
                ),
                Motion::Ballistic {
                    speed,
                    cone_degrees,
                    acceleration,
                } => {
                    let cos = 1. - random(1) * (1. - cone_degrees.to_radians().cos());
                    let sin = (1. - cos * cos).max(0.).sqrt();
                    let phi = random(2) * std::f64::consts::TAU;
                    let v = speed[0] + random(3) * (speed[1] - speed[0]);
                    let sec = age / 120.;
                    let dir = [sin * phi.cos(), sin * phi.sin(), cos];
                    std::array::from_fn(|i| dir[i] * v * sec + 0.5 * acceleration[i] * sec * sec)
                }
            }
        };
        let mut position = transform_point(self.matrix, local);
        if (self.velocity_override.is_some() || matches!(self.motion, Motion::Ballistic { .. }))
            && !self.wind.is_calm()
        {
            let seconds = age / f64::from(TICK_RATE);
            fields::FieldSample::from(self.wind).apply_uniform_acceleration(&mut position, seconds);
        }
        position
    }
}

fn color(a: [f64; 4], b: [f64; 4]) -> [f32; 4] {
    std::array::from_fn(|i| (a[i] * b[i]) as f32)
}
fn output(o: &EffectOutput, t: f64, u: f64, intensity: f64) -> EvaluatedOutput {
    let frame = o.flipbook.map(|f| {
        let local = match f.sampling {
            FlipbookSampling::Lifetime => (u * f.frame_count as f64).floor() as u32,
            FlipbookSampling::Fps { fps, wrap } => {
                let n = (t * fps as f64).floor() as u32;
                if wrap == UvAddress::Repeat {
                    n % f.frame_count
                } else {
                    n
                }
            }
        }
        .min(f.frame_count - 1);
        AtlasFrame {
            columns: f.columns,
            rows: f.rows,
            index: f.first_frame + local,
            padding_pixels: f.padding_pixels,
        }
    });
    EvaluatedOutput {
        texture: o.texture.clone(),
        blend: o.blend,
        intensity: (o.intensity * intensity) as f32,
        uv: o.uv.unwrap_or_default(),
        time_seconds: t,
        frame,
    }
}
fn bracket<T>(keys: &[CurveKey<T>], u: f64) -> (usize, f64) {
    let i = keys
        .partition_point(|k| k.u <= u)
        .saturating_sub(1)
        .min(keys.len() - 2);
    (
        i,
        ((u - keys[i].u) / (keys[i + 1].u - keys[i].u)).clamp(0., 1.),
    )
}
pub(super) fn sample_scalar(keys: &[CurveKey<f64>], u: f64) -> f64 {
    let (i, t) = bracket(keys, u);
    keys[i].value * (1. - t) + keys[i + 1].value * t
}
pub(super) fn sample_array<const N: usize>(keys: &[CurveKey<[f64; N]>], u: f64) -> [f64; N] {
    let (i, t) = bracket(keys, u);
    std::array::from_fn(|c| keys[i].value[c] * (1. - t) + keys[i + 1].value[c] * t)
}
/// teaching_v1 RNG: FNV-1a 32-bit over LE seed, UTF-8 ID length then bytes, kind,
/// LE spawn index and LE channel, followed by Murmur3 fmix32. Cycles deliberately omitted.
pub fn random_word(seed: u32, id: &LocalId, kind: u8, index: u32, channel: u32) -> u32 {
    let mut h = 2166136261u32;
    for b in seed
        .to_le_bytes()
        .into_iter()
        .chain((id.as_str().len() as u32).to_le_bytes())
        .chain(id.as_str().bytes())
        .chain([kind])
        .chain(index.to_le_bytes())
        .chain(channel.to_le_bytes())
    {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    h ^= h >> 16;
    h = h.wrapping_mul(0x85ebca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2ae35);
    h ^ (h >> 16)
}
fn random_unit(seed: u32, id: &LocalId, kind: u8, index: u32, channel: u32) -> f64 {
    random_word(seed, id, kind, index, channel) as f64 / 4294967296.
}
pub(crate) fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    sub(a, b).iter().map(|v| v * v).sum::<f64>().sqrt()
}
fn force_acceleration(field: FireForceField, p: [f64; 3], seconds: f64) -> [f64; 3] {
    let unit = |v: [f64; 3]| {
        if dot(v, v) > 1e-20 {
            normalize(v)
        } else {
            [0.; 3]
        }
    };
    match field {
        FireForceField::Wind {
            direction,
            strength,
        } => normalize(direction.map(f64::from)).map(|v| v * f64::from(strength)),
        FireForceField::Turbulence { strength, scale } => {
            let [x, y, z] = p.map(|v| v / f64::from(scale));
            let t = seconds * 2.;
            [
                (y + t).sin() - (z - t).cos(),
                (z + t).sin() - (x - t).cos(),
                (x + t).sin() - (y - t).cos(),
            ]
            .map(|v| v * 0.5 * f64::from(strength))
        }
        FireForceField::Radial {
            center,
            radius,
            strength,
        } => {
            let d = sub(p, center.map(f64::from));
            let weight = (1. - dot(d, d).sqrt() / f64::from(radius)).max(0.);
            unit(d).map(|v| v * weight * f64::from(strength))
        }
        FireForceField::Vortex {
            center,
            axis,
            radius,
            strength,
            lift,
            inward,
        } => {
            let d = sub(p, center.map(f64::from));
            let axis = normalize(axis.map(f64::from));
            let radial = sub(d, axis.map(|v| v * dot(d, axis)));
            let weight = (1. - dot(radial, radial).sqrt() / f64::from(radius)).max(0.);
            let outward = unit(radial);
            let tangent = cross(axis, outward);
            std::array::from_fn(|i| {
                weight
                    * (tangent[i] * f64::from(strength) + axis[i] * f64::from(lift)
                        - outward[i] * f64::from(inward))
            })
        }
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(a: [f64; 3]) -> [f64; 3] {
    let len = dot(a, a).sqrt();
    a.map(|v| v / len)
}
pub(super) fn bezier(s: &[[f64; 3]; 4], t: f64) -> [f64; 3] {
    let q = 1. - t;
    std::array::from_fn(|i| {
        q * q * q * s[0][i]
            + 3. * q * q * t * s[1][i]
            + 3. * q * t * t * s[2][i]
            + t * t * t * s[3][i]
    })
}
fn tangent(s: &[[f64; 3]; 4], t: f64) -> [f64; 3] {
    let q = 1. - t;
    std::array::from_fn(|i| {
        3. * q * q * (s[1][i] - s[0][i])
            + 6. * q * t * (s[2][i] - s[1][i])
            + 3. * t * t * (s[3][i] - s[2][i])
    })
}
pub(crate) fn validate_segment(s: &[[f64; 3]; 4]) -> AssetResult<()> {
    // A cusp can lie between LUT samples. Any zero vector derivative must also be a
    // root of its strongest scalar component, whose quadratic roots are bounded.
    let coefficients: [[f64; 3]; 3] = std::array::from_fn(|i| {
        [
            -s[0][i] + 3. * s[1][i] - 3. * s[2][i] + s[3][i],
            2. * (s[0][i] - 2. * s[1][i] + s[2][i]),
            s[1][i] - s[0][i],
        ]
    });
    let [a, b, c] = coefficients
        .into_iter()
        .max_by(|a, b| {
            a.iter()
                .map(|x| x.abs())
                .sum::<f64>()
                .total_cmp(&b.iter().map(|x| x.abs()).sum::<f64>())
        })
        .expect("three axes");
    let roots = if a.abs() < 1e-15 {
        if b.abs() < 1e-15 {
            [f64::NAN; 2]
        } else {
            [-c / b, f64::NAN]
        }
    } else {
        let discriminant = b * b - 4. * a * c;
        if discriminant < 0. {
            [f64::NAN; 2]
        } else {
            let root = discriminant.sqrt();
            [(-b - root) / (2. * a), (-b + root) / (2. * a)]
        }
    };
    for t in roots {
        if (0. ..=1.).contains(&t) {
            require(
                dot(tangent(s, t), tangent(s, t)) > 1e-18,
                "degenerate effect path interior tangent",
            )?;
        }
    }
    let mut previous = s[0];
    let mut total = 0.;
    for k in 0..=64 {
        let t = k as f64 / 64.;
        require(
            dot(tangent(s, t), tangent(s, t)) > 1e-18,
            "degenerate effect path tangent",
        )?;
        let p = bezier(s, t);
        total += distance(p, previous);
        previous = p;
    }
    require(total > 1e-9 && total.is_finite(), "degenerate effect path")
}
fn transported(normal: [f64; 3], a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let axis = cross(a, b);
    let c = dot(a, b).clamp(-1., 1.);
    if c < -0.999999 {
        return normal;
    }
    let v = cross(axis, normal);
    let vv = cross(axis, v);
    normalize(std::array::from_fn(|i| normal[i] + v[i] + vv[i] / (1. + c)))
}
impl CompiledPath {
    fn new(path: &EffectPath) -> Self {
        let mut points = Vec::new();
        let mut previous = path.segments[0][0];
        let mut length = 0.;
        let mut prev_tangent = normalize(tangent(&path.segments[0], 0.));
        let basis = if prev_tangent[1].abs() < 0.9 {
            [0., 1., 0.]
        } else {
            [1., 0., 0.]
        };
        let mut normal = normalize(cross(prev_tangent, basis));
        for (segment, s) in path.segments.iter().enumerate() {
            for k in 0..=64 {
                let t = k as f64 / 64.;
                let p = bezier(s, t);
                length += distance(p, previous);
                let tangent = normalize(tangent(s, t));
                normal = transported(normal, prev_tangent, tangent);
                points.push(PathPoint {
                    distance: length,
                    segment,
                    t,
                    tangent,
                    normal,
                });
                previous = p;
                prev_tangent = tangent;
            }
        }
        Self {
            transform: path.transform,
            segments: path.segments.clone(),
            points,
            length,
        }
    }
    fn sample(&self, u: f64, radius: f64, phi: f64) -> [f64; 3] {
        let d = u.clamp(0., 1.) * self.length;
        let i = self
            .points
            .partition_point(|p| p.distance <= d)
            .saturating_sub(1)
            .min(self.points.len() - 2);
        let a = &self.points[i];
        let b = &self.points[i + 1];
        let f = if b.distance > a.distance {
            (d - a.distance) / (b.distance - a.distance)
        } else {
            0.
        };
        let (segment, t) = if a.segment == b.segment {
            (a.segment, a.t + (b.t - a.t) * f)
        } else {
            (b.segment, b.t * f)
        };
        let p = bezier(&self.segments[segment], t);
        let tangent = normalize(tangent(&self.segments[segment], t));
        let n = transported(a.normal, a.tangent, tangent);
        let binormal = cross(tangent, n);
        std::array::from_fn(|i| p[i] + radius * (phi.cos() * n[i] + phi.sin() * binormal[i]))
    }
}
impl EffectTransform {
    pub fn matrix(&self) -> [[f64; 4]; 4] {
        let [x, y, z, w] = self.rotation;
        let [sx, sy, sz] = self.scale;
        [
            [
                (1. - 2. * (y * y + z * z)) * sx,
                2. * (x * y + w * z) * sx,
                2. * (x * z - w * y) * sx,
                0.,
            ],
            [
                2. * (x * y - w * z) * sy,
                (1. - 2. * (x * x + z * z)) * sy,
                2. * (y * z + w * x) * sy,
                0.,
            ],
            [
                2. * (x * z + w * y) * sz,
                2. * (y * z - w * x) * sz,
                (1. - 2. * (x * x + y * y)) * sz,
                0.,
            ],
            [
                self.translation[0],
                self.translation[1],
                self.translation[2],
                1.,
            ],
        ]
    }
}
pub fn matrix_mul(a: [[f64; 4]; 4], b: [[f64; 4]; 4]) -> [[f64; 4]; 4] {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}
pub fn transform_point(m: [[f64; 4]; 4], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[3][r] + (0..3).map(|k| m[k][r] * p[k]).sum::<f64>())
}

/// The same arc-length table drives the editor and every fixed solver step.
/// No changes to the simulator or its voxel state are required for path motion.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FirePathSampler {
    duration: u32,
    looping: bool,
    timed: BTreeMap<LocalId, ([u32; 2], [f32; 3], f32)>,
    ramp: Option<(FireColorRamp, [f32; 3], f32)>,
    sources: BTreeMap<LocalId, (FirePathMotion, f32, Arc<CompiledPath>)>,
    progress: BTreeMap<LocalId, f32>,
}
impl FirePathSampler {
    pub fn new(asset: &EffectAsset, definition: &FireSimulationDefinition) -> Self {
        Self::from_paths(asset, definition, |id| {
            asset
                .paths
                .iter()
                .find(|p| &p.id == id)
                .map(|p| Arc::new(CompiledPath::new(p)))
        })
    }
    fn from_paths(
        asset: &EffectAsset,
        definition: &FireSimulationDefinition,
        mut lookup: impl FnMut(&LocalId) -> Option<Arc<CompiledPath>>,
    ) -> Self {
        let sources: BTreeMap<_, _> = definition
            .objects
            .iter()
            .filter_map(|obj| {
                let motion = obj.motion.as_ref()?;
                let radius = match &obj.kind {
                    FireObjectKind::Emitter(e) => e.radius,
                    FireObjectKind::Collider(_) => 0.,
                    _ => return None,
                };
                Some((
                    obj.id.clone(),
                    (motion.clone(), radius, lookup(&motion.path)?),
                ))
            })
            .collect();
        let timed: BTreeMap<_, _> = definition
            .objects
            .iter()
            .filter_map(|o| {
                let FireObjectKind::Emitter(e) = &o.kind else {
                    return None;
                };
                Some((o.id.clone(), (e.emission_window?, e.position, e.radius)))
            })
            .collect();
        if timed.is_empty() && sources.is_empty() && definition.color_ramp.is_none() {
            return Self::default();
        }
        Self {
            duration: asset.duration_ticks,
            looping: asset.play_mode == PlayMode::Periodic,
            timed,
            ramp: definition
                .color_ramp
                .map(|r| (r, definition.flame.color, definition.flame.brightness)),
            sources,
            progress: BTreeMap::new(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.timed.is_empty() && self.sources.is_empty() && self.ramp.is_none()
    }
    pub fn appearance(&self, step: u64) -> Option<([f32; 3], f32)> {
        let (ramp, base, brightness) = self.ramp?;
        let [a, b] = ramp.window.map(f64::from);
        let u = ((self.tick(step) - a) / (b - a)).clamp(0., 1.) as f32;
        let t = u * u * (3. - 2. * u);
        Some((
            std::array::from_fn(|i| base[i] * (1. - t) + ramp.color[i] * t),
            brightness * (1. - t) + ramp.brightness * t,
        ))
    }
    fn tick(&self, step: u64) -> f64 {
        let tick = step.saturating_mul(u64::from(TICK_RATE) / 60);
        (if self.looping {
            tick % u64::from(self.duration.max(1))
        } else {
            tick
        }) as f64
    }
    /// A live progress change must not invalidate a running simulation.
    pub fn same_paths(&self, other: &Self) -> bool {
        self.duration == other.duration
            && self.looping == other.looping
            && self.timed == other.timed
            && self.ramp == other.ramp
            && self.sources == other.sources
    }

    pub fn has_progress_overrides(&self) -> bool {
        !self.progress.is_empty()
    }

    pub fn initial_trail(&self, object_id: &LocalId) -> Option<FireInitialTrail> {
        self.sources
            .get(object_id)
            .and_then(|(motion, _, _)| motion.initial_trail)
    }

    pub fn has_initial_trail(&self) -> bool {
        self.sources
            .values()
            .any(|(motion, _, _)| motion.initial_trail.is_some())
    }

    /// 沿历史路径采样开场拖尾轨迹段。开放路径在 t=0 起点处沿初始切线反向匀速外推，闭合循环路径按周期回卷。
    pub fn sample_trail_history(
        &self,
        object_id: &LocalId,
        elapsed_steps: u64,
        trail: FireInitialTrail,
        max_segments: usize,
    ) -> Vec<FireTrailSample> {
        let Some((motion, radius, path)) = self.sources.get(object_id) else {
            return Vec::new();
        };
        if !(trail.duration_seconds.is_finite() && trail.duration_seconds > 0.0) || max_segments == 0
        {
            return Vec::new();
        }
        let current_tick = self.tick(elapsed_steps);
        let segment_count = ((trail.duration_seconds * 16.0).ceil() as usize)
            .clamp(8, max_segments.clamp(1, 64));
        let duration_ticks = f64::from(trail.duration_seconds) * f64::from(TICK_RATE);
        let dt_seg = trail.duration_seconds / segment_count as f32;
        let sample_at = |tick_val: f64| -> ([f32; 3], f32) {
            let (pos, phase) =
                motion.pose_extrapolated(path, tick_val, self.looping, f64::from(self.duration));
            let clamped = phase.clamp(0.0, 1.0);
            let eased = (clamped * clamped * (3.0 - 2.0 * clamped)) as f32;
            let r = radius * (1.0 + (motion.end_scale - 1.0) * eased);
            (pos, r)
        };
        let mut samples = Vec::with_capacity(segment_count);
        for i in 0..segment_count {
            let u0 = i as f64 / segment_count as f64;
            let u1 = (i + 1) as f64 / segment_count as f64;
            let age0 = trail.duration_seconds * (1.0 - u0 as f32);
            let age1 = trail.duration_seconds * (1.0 - u1 as f32);
            let t0 = current_tick - duration_ticks * (1.0 - u0);
            let t1 = current_tick - duration_ticks * (1.0 - u1);
            let (p0, r0) = sample_at(t0);
            let (p1, r1) = sample_at(t1);
            let inv_dt = 1.0 / dt_seg.max(1e-4);
            let velocity = std::array::from_fn(|axis| (p1[axis] - p0[axis]) * inv_dt);
            samples.push(FireTrailSample {
                start: p0,
                end: p1,
                start_radius: r0,
                end_radius: r1,
                start_age: age0,
                end_age: age1,
                velocity,
            });
        }
        samples
    }

    pub fn sample(&self, object_id: &LocalId, elapsed_steps: u64) -> Option<([f32; 3], f32, bool)> {
        self.sample_pose(
            object_id,
            elapsed_steps,
            self.progress.get(object_id).copied().map(f64::from),
        )
    }

    /// Interpolate distances (not Cartesian positions) when catching up fixed steps
    /// between two presentations of the same path within a single cycle.
    pub fn sample_between(
        &self,
        previous: &Self,
        object_id: &LocalId,
        elapsed_steps: u64,
        alpha: f64,
    ) -> Option<([f32; 3], f32, bool)> {
        let progress = match (
            previous.progress.get(object_id),
            self.progress.get(object_id),
        ) {
            (Some(&a), Some(&b)) if alpha.is_finite() => {
                Some(f64::from(a) + (f64::from(b) - f64::from(a)) * alpha.clamp(0., 1.))
            }
            (_, v) => v.copied().map(f64::from),
        };
        self.sample_pose(object_id, elapsed_steps, progress)
    }

    fn sample_pose(
        &self,
        object_id: &LocalId,
        elapsed_steps: u64,
        progress: Option<f64>,
    ) -> Option<([f32; 3], f32, bool)> {
        let tick = self.tick(elapsed_steps);
        if let Some((window, position, radius)) = self.timed.get(object_id) {
            let [start, end] = window.map(f64::from);
            return Some((*position, *radius, (start..end).contains(&tick)));
        }
        let (motion, radius, path) = self.sources.get(object_id)?;
        let (center, phase) = match progress {
            Some(distance) => (FirePathMotion::point_at(path, distance), distance),
            None => motion.pose(path, tick),
        };
        let eased = (phase * phase * (3. - 2. * phase)) as f32;
        let r = radius * (1. + (motion.end_scale - 1.) * eased);
        let [start, end] = motion.window.map(f64::from);
        Some((center, r, (start..end).contains(&tick)))
    }
}

/// 历史路径采样得到的一段开场拖尾轨迹（处于烟火模拟局部坐标系）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireTrailSample {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub start_radius: f32,
    pub end_radius: f32,
    pub start_age: f32,
    pub end_age: f32,
    pub velocity: [f32; 3],
}

impl FirePathMotion {
    fn pose(&self, path: &CompiledPath, tick: f64) -> ([f32; 3], f64) {
        let motion = self;
        let [start, end] = motion.window.map(f64::from);
        let phase = ((tick - start) / (end - start)).clamp(0., 1.);
        let distance = self.distance_for_phase(phase);
        (Self::point_at(path, distance), phase)
    }

    fn distance_for_phase(&self, phase: f64) -> f64 {
        if self.progress.len() >= 2 {
            let x = phase * (self.progress.len() - 1) as f64;
            let i = (x as usize).min(self.progress.len() - 2);
            let a = f64::from(self.progress[i]);
            a + (f64::from(self.progress[i + 1]) - a) * (x - i as f64)
        } else {
            phase
        }
    }

    fn pose_extrapolated(
        &self,
        path: &CompiledPath,
        tick: f64,
        looping: bool,
        duration: f64,
    ) -> ([f32; 3], f64) {
        let [start, end] = self.window.map(f64::from);
        let span = (end - start).max(1.0);
        let resolved_tick = if looping && duration > 0.0 {
            let wrapped = tick.rem_euclid(duration);
            if wrapped >= start && wrapped <= end {
                wrapped
            } else {
                tick
            }
        } else {
            tick
        };
        if resolved_tick >= start && resolved_tick <= end {
            return self.pose(path, resolved_tick);
        }
        // 在起点之前或终点之外沿首尾切线匀速外推，确保开放路径 t=0 也能呈现完整历史拖尾。
        let eps = 0.01_f64;
        if resolved_tick < start {
            let p0 = Self::point_at(path, self.distance_for_phase(0.0));
            let p1 = Self::point_at(path, self.distance_for_phase(eps));
            let dt_ticks = resolved_tick - start;
            let factor = (dt_ticks / (eps * span)) as f32;
            let pos = std::array::from_fn(|axis| p0[axis] + (p1[axis] - p0[axis]) * factor);
            (pos, 0.0)
        } else {
            let p0 = Self::point_at(path, self.distance_for_phase(1.0 - eps));
            let p1 = Self::point_at(path, self.distance_for_phase(1.0));
            let dt_ticks = resolved_tick - end;
            let factor = (dt_ticks / (eps * span)) as f32;
            let pos = std::array::from_fn(|axis| p1[axis] + (p1[axis] - p0[axis]) * factor);
            (pos, 1.0)
        }
    }

    fn point_at(path: &CompiledPath, distance: f64) -> [f32; 3] {
        transform_point(path.transform.matrix(), path.sample(distance, 0., 0.)).map(|v| v as f32)
    }
}
impl EffectAsset {
    pub fn fire_collider_position(&self, index: usize, seconds: f64) -> Option<[f32; 3]> {
        let object = self.colliders.get(index)?;
        let FireObjectKind::Collider(c) = &object.kind else {
            return None;
        };
        let motion = object.motion.as_ref()?;
        let source = self.paths.iter().find(|p| p.id == motion.path)?;
        if !seconds.is_finite() || source.segments.is_empty() || object.validate_motion().is_err() {
            return None;
        }
        let path = CompiledPath::new(source);
        let (origin, _) = motion.pose(&path, 0.);
        let (point, _) = motion.pose(&path, seconds * f64::from(TICK_RATE));
        Some(std::array::from_fn(|i| {
            c.position[i] + point[i] - origin[i]
        }))
    }
}
