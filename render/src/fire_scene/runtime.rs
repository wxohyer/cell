//! Scene、Prefab 和运行视图共用的烟火呈现状态。只消费已接受的机械帧，
//! 只有收到该次呈现回执后才允许提交求解器命令。
use super::collisions::{CollisionHistory, SceneBodies};
use super::lighting::{LightPacker, PackedLights};
use super::{FirePathBindings, build_scene_with_paths};
use crate::{
    RenderContext,
    effects::EffectRenderInput,
    fire_preview::{FirePreview, FirePreviewLimits},
    three_d::StaticCamera,
};
use cell_3d::{
    display::QualityProfile,
    effects::{FireDraw, TICK_RATE},
};
use cell_fire::engine::scattering::transport::{MAX_MEDIA, SmokeTransport};
use cell_fire::library::fire_simulation::{FIXED_DT, FireSimulation};
use cell_fire::library::scene_volume_renderer::joint::JointVolumeRenderer;
use std::sync::Arc;

mod path_progress;
use path_progress::ProgressHistory;

mod particles;
pub use particles::ParticleProjection;

mod temporal;
pub use temporal::{FireLayerStats, FireViewOptions, FireViewStats};

/// Limit the number of independent sparse grids per view, including mounted prefabs.
pub const MAX_SCENE_FIRE_SYSTEMS: usize = cell_3d::effects::MAX_FIRE_SYSTEMS;
const _: () = assert!(MAX_SCENE_FIRE_SYSTEMS <= MAX_MEDIA);
const STEPS_PER_PRESENT: u32 = 3;

struct Layer {
    instance: u64,
    draw: FireDraw,
    scene: FireSimulation,
    paths: FirePathBindings,
    progress: ProgressHistory,
    gpu: FirePreview,
    lights: Option<PackedLights>,
    bodies: Arc<SceneBodies>,
    collisions: CollisionHistory,
    step: u32,
    seeded_initial_trail: bool,
    run: Option<FireRun>,
    last_ray_budget: Option<FireRayBudget>,
    flow: particles::ParticleFlow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FireRayBudget {
    requested: QualityProfile,
    effective: QualityProfile,
    authored_steps: u32,
    ray_step_limit: Option<u32>,
    joint_limited: bool,
}

impl FireRayBudget {
    fn resolve(requested: QualityProfile, effective: QualityProfile, authored_steps: u32) -> Self {
        let ray_step_limit = match effective {
            QualityProfile::High => None,
            QualityProfile::Balanced => Some(authored_steps.div_ceil(2).max(8)),
            QualityProfile::Low => Some(authored_steps.div_ceil(4).max(8)),
        };
        Self {
            requested,
            effective,
            authored_steps,
            ray_step_limit,
            joint_limited: false,
        }
    }

    fn log(self, instance: u64, simulation_step: u32) {
        let profile_cap = Self::resolve(self.requested, self.effective, self.authored_steps)
            .ray_step_limit
            .unwrap_or(self.authored_steps);
        let reason = match (self.requested == self.effective, self.ray_step_limit) {
            _ if self.joint_limited => "joint_sample_target",
            (false, _) => "resolved_view_policy",
            (true, Some(limit)) if limit < profile_cap => "projected_lod",
            (true, Some(limit)) if limit >= self.authored_steps => "authored_minimum",
            (true, Some(_)) => "quality_sampling_budget",
            (true, None) => "authored_baseline",
        };
        log::debug!(
            target: "cell_fire_quality",
            "instance={instance} step={simulation_step} requested={:?} effective={:?} authored_ray_steps={} effective_ray_step_limit={} reason={reason}",
            self.requested,
            self.effective,
            self.authored_steps,
            self.ray_step_limit.unwrap_or(self.authored_steps),
        );
    }
}

/// Dynamic simulation/emitter parameter changes hot-update the live field in place
/// without rebuilding the sparse voxel grid. Grid topology, seed or emitter membership changes rebuild the field.
fn same_field(a: &FireDraw, b: &FireDraw) -> bool {
    a.path_sampler.same_paths(&b.path_sampler)
        && (std::sync::Arc::ptr_eq(&a.definition, &b.definition)
            || (a.definition.grid == b.definition.grid
                && a.definition.same_emitter_set(&b.definition)))
}

/// Per-field fixed-step origin. Only a presentation receipt can rebase an
/// existing solver; abandoned draw candidates cannot change this identity.
#[derive(Clone, Copy)]
struct FireRun {
    generation: u64,
    origin_cycle: i64,
    duration_ticks: u32,
}

struct FireTarget {
    ticks: f64,
    step: u32,
}

impl FireRun {
    fn start(draw: &FireDraw) -> Self {
        Self {
            generation: draw.request_generation,
            origin_cycle: draw.cycle,
            duration_ticks: draw.duration_ticks,
        }
    }

    /// None means the field cannot serve this sample and must replay locally.
    fn target(self, draw: &FireDraw, completed: u32) -> Option<FireTarget> {
        if self.generation != draw.request_generation || self.duration_ticks != draw.duration_ticks
        {
            return None;
        }
        let cycles = u64::try_from(draw.cycle.checked_sub(self.origin_cycle)?).ok()?;
        if cycles != 0 && !draw.definition.has_continuous_emitter() {
            return None;
        }
        // Unwrap ticks *before* converting to 60 Hz, including odd-length periods.
        let ticks = cycles.checked_mul(u64::from(self.duration_ticks))? as f64 + draw.phase_ticks;
        let step = (ticks / (f64::from(TICK_RATE) * FIXED_DT) + 1e-9).floor();
        if !(f64::from(completed)..=f64::from(u32::MAX)).contains(&step) {
            return None;
        }
        Some(FireTarget {
            ticks,
            step: step as u32,
        })
    }
}

impl Layer {
    fn target(&self) -> Option<FireTarget> {
        self.run
            .unwrap_or_else(|| FireRun::start(&self.draw))
            .target(&self.draw, self.step)
    }

    fn rewind(&self) -> bool {
        self.target().is_none()
    }

    fn camera_candidate(&self) -> bool {
        self.step != 0 && !self.rewind() && self.draw.tint[3] != 0.
    }

    fn presented(&mut self) -> Result<bool, String> {
        self.gpu.submitted();
        if self.rewind() {
            self.gpu.reset(&mut self.scene).map_err(|e| e.to_string())?;
            // Reset clears pending bursts. Recreate their initial state on every replay.
            (self.scene, self.paths) = build_scene_with_paths(
                &self.draw.definition,
                self.draw.seed,
                true,
                self.draw.local_wind,
                &self.draw.path_sampler,
            )?;
            self.collisions = CollisionHistory::default();
            self.flow.reset_history();
            self.progress = ProgressHistory::default();
            self.run = None;
            self.step = 0;
            self.seeded_initial_trail = false;
        }
        // Even the first run origin must come from a presented draw. A newly
        // allocated layer may have been prepared, then deferred, at another time.
        let target = self.target().ok_or("烟火目标时间无效")?;
        self.run.get_or_insert_with(|| FireRun::start(&self.draw));
        let mut seeded_now = false;
        if self.step == 0
            && !self.seeded_initial_trail
            && self.draw.path_sampler.has_initial_trail()
        {
            self.seeded_initial_trail = true;
            let (segments, relax_steps) = self.paths.collect_initial_trail(
                &self.scene,
                &self.draw.path_sampler,
                u64::from(target.step),
            );
            if !segments.is_empty() {
                self.paths.configure_step(
                    &mut self.scene,
                    &self.draw.path_sampler,
                    Some(u64::from(target.step)),
                    true,
                )?;
                self.gpu
                    .seed_trail(&mut self.scene, &segments, relax_steps)
                    .map_err(|e| e.to_string())?;
                self.step = target.step.max(1);
                seeded_now = true;
            }
        }
        let count = target.step.saturating_sub(self.step).min(STEPS_PER_PRESENT);
        if count == 0 {
            // A paused edit changes the next starting pose, never the simulation time.
            self.collisions
                .step(&self.bodies, self.draw.local_to_world, self.scene.grid(), 0);
        }
        for _ in 0..count {
            let (sampler, previous) = self.progress.interval(&self.draw, &target, self.step);
            self.paths.configure_between(
                &mut self.scene,
                sampler,
                Some(u64::from(self.step)),
                true,
                previous,
            )?;
            let mut boundaries = self.collisions.step(
                &self.bodies,
                self.draw.local_to_world,
                self.scene.grid(),
                target.step - self.step,
            );
            self.paths.append_boundaries(
                &self.draw.path_sampler,
                Some(u64::from(self.step)),
                self.scene.grid(),
                &mut boundaries,
            )?;
            self.gpu
                .step_with(&mut self.scene, |scene, solver| {
                    scene.update_with_boundaries(FIXED_DT, solver, &boundaries)
                })
                .map_err(|e| e.to_string())?;
            self.step += 1;
            self.flow
                .step(&self.gpu, &self.draw, target.ticks, self.step);
        }
        self.progress.record(&self.draw, &target, self.step);
        // Even the final step must be drawn once if a seek ended on a paused frame.
        let readback = self.flow.capture(&self.gpu);
        Ok(seeded_now || count != 0 || readback)
    }
}

#[derive(Default)]
pub struct SceneFireRenderer {
    layers: Vec<Layer>,
    bodies: Arc<SceneBodies>,
    quality: Option<(QualityProfile, QualityProfile)>,
    packer: Option<LightPacker>,
    transport: Option<SmokeTransport>,
    joint: Option<JointVolumeRenderer>,
    history: temporal::History,
    encoded: bool,
    dirty: bool,
    warning: Option<String>,
    failed: bool,
}

impl SceneFireRenderer {
    /// Stage the matching mechanical sample. A pending streamed upload may
    /// replace this candidate, but only prepared layers see the accepted snapshot.
    pub fn stage_colliders(&mut self, bodies: Arc<SceneBodies>) {
        self.bodies = bodies;
    }

    pub fn pending(&self) -> bool {
        self.dirty || self.needs_redraw()
    }

    /// The host asks after encoding, before presentation. Only a successfully
    /// encoded view can advance. Hidden or deferred views never request a loop.
    pub fn needs_redraw(&self) -> bool {
        self.encoded
            && self
                .layers
                .iter()
                .any(|l| l.target().is_none_or(|t| l.step != t.step) || l.flow.pending())
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning
            .as_deref()
            .or_else(|| self.layers.iter().find_map(|l| l.collisions.warning()))
    }

    fn disable(&mut self, reason: String) {
        if self.warning.as_ref() != Some(&reason) {
            log::warn!("{reason}");
            self.warning = Some(reason);
        }
        self.history = Default::default();
        self.layers.clear();
        self.joint = None;
        self.transport = None;
        self.dirty = false;
        self.encoded = false;
        self.failed = true;
    }

    /// Reuse only a matching instance and system. Changes of camera, pose, tint or
    /// clock never allocate a second field. Removing a component retires its layers.
    pub fn prepare(
        &mut self,
        context: &RenderContext<'_>,
        inputs: &[EffectRenderInput<'_>],
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        view: &mut crate::three_d::StaticSceneView,
        requested_quality: QualityProfile,
    ) -> Result<bool, String> {
        self.abandon_candidate();
        let optics = view.fire_optics();
        self.history.optics = [
            optics.heat_strength.to_bits(),
            optics.smoke_detail.to_bits(),
        ];
        view.clear_effect_lighting();
        let count: usize = inputs.iter().map(|i| i.frame.fire.len()).sum();
        if count == 0 {
            *self = Self::default();
            return Ok(false);
        }
        if count > MAX_SCENE_FIRE_SYSTEMS {
            return Err("场景烟火模拟超出预算".into());
        }
        if self.failed {
            return Ok(false);
        }
        if !FirePreview::supported(context.device()) {
            self.disable("当前 GPU 不支持实时烟火，其他特效仍可播放".into());
            return Ok(false);
        }
        self.quality = Some((
            requested_quality,
            view.applied_raster_quality()
                .unwrap_or(QualityProfile::High),
        ));
        let orders = match self.quality.map(|q| q.1) {
            Some(QualityProfile::Balanced) => 2,
            Some(QualityProfile::Low) => 1,
            _ => 3,
        };
        let mut next = Vec::with_capacity(count);
        for input in inputs {
            for draw in &input.frame.fire {
                let instance = input.instance_id;
                let mut layer = if let Some(i) = self.layers.iter().position(|l| {
                    l.instance == instance
                        && l.draw.system == draw.system
                        && l.draw.seed == draw.seed
                        && same_field(&l.draw, draw)
                }) {
                    self.layers.swap_remove(i)
                } else {
                    let (scene, paths) = build_scene_with_paths(
                        &draw.definition,
                        draw.seed,
                        true,
                        draw.local_wind,
                        &draw.path_sampler,
                    )?;
                    let gpu = FirePreview::new(
                        context.device(),
                        context.queue(),
                        wgpu::TextureFormat::Rgba16Float,
                        FirePreviewLimits::default(),
                    )
                    .map_err(|e| e.to_string())?;
                    Layer {
                        instance,
                        draw: draw.clone(),
                        scene,
                        paths,
                        progress: ProgressHistory::default(),
                        gpu,
                        lights: None,
                        bodies: self.bodies.clone(),
                        collisions: CollisionHistory::default(),
                        last_ray_budget: None,
                        flow: Default::default(),
                        step: 0,
                        seeded_initial_trail: false,
                        run: None,
                    }
                };
                if draw.local_wind != layer.draw.local_wind
                    || layer.draw.definition.objects != draw.definition.objects
                {
                    let (updated, paths) = build_scene_with_paths(
                        &draw.definition,
                        draw.seed,
                        true,
                        draw.local_wind,
                        &draw.path_sampler,
                    )?;
                    layer
                        .scene
                        .restore_preview_configuration(&updated.preview_configuration())
                        .map_err(|e| e.to_string())?;
                    paths.trigger_new_bursts(&layer.paths, &mut layer.scene)?;
                    layer.paths = paths;
                    layer.paths.configure_step(
                        &mut layer.scene,
                        &draw.path_sampler,
                        Some(u64::from(layer.step.saturating_sub(1))),
                        true,
                    )?;
                }
                if layer.draw.definition.lighting != draw.definition.lighting
                    || layer.draw.definition.smoke != draw.definition.smoke
                    || layer.draw.definition.motion != draw.definition.motion
                    || layer.draw.definition.flame != draw.definition.flame
                    || layer.draw.definition.fuel != draw.definition.fuel
                {
                    layer
                        .scene
                        .configure(super::options(&draw.definition))
                        .map_err(|e| e.to_string())?;
                }
                layer.bodies = self.bodies.clone();
                layer.gpu.begin_scene_frame();
                layer.gpu.set_scene_orders(orders);
                layer.flow.stage(draw, &input.frame.particles);
                layer.draw = draw.clone();
                next.push(layer);
            }
        }
        // Keep emitter admission, scattering slots and the coefficient sum
        // independent of snapshot iteration order and camera motion.
        next.sort_by(|a, b| (a.instance, &a.draw.system).cmp(&(b.instance, &b.draw.system)));
        self.layers = next;
        let ready = self
            .layers
            .iter()
            .filter(|l| l.step != 0 && !l.rewind() && l.draw.tint[3] > 0.)
            .count();
        if ready < 2 {
            self.joint = None;
        } else if self.joint.is_none() {
            self.joint = Some(
                JointVolumeRenderer::new(context.device(), context.queue())
                    .map_err(|e| e.to_string())?,
            );
        }
        // A non-luminous grid still receives directional and neighbouring fire light.
        let emits = |layer: &Layer| {
            let light = layer.scene.options().lighting;
            light.illuminate_scene
                && light.intensity > 0.
                && layer.draw.tint[3] > 0.
                && layer.step != 0
                && !layer.rewind()
        };
        let optics = view.fire_optics();
        for layer in &mut self.layers {
            if layer.step != 0
                && !layer.rewind()
                && layer.draw.tint[3] > 0.
                && let Some(heat) = layer
                    .gpu
                    .prepare_optics(&layer.scene, encoder, camera, &layer.draw, optics)
                    .map_err(|e| e.to_string())?
            {
                view.heat_sources.push(heat);
            }
        }
        if let Some(transport) = &mut self.transport {
            transport.begin_frame();
        }
        let mut shared_lights = None;
        if view.accepts_effect_lights() {
            let has_fire_light = self.layers.iter().any(emits);
            let has_receiver = self.layers.iter().any(|layer| {
                layer.step != 0
                    && !layer.rewind()
                    && layer.draw.tint[3] > 0.
                    && layer.scene.options().smoke.density > 0.
            });
            for layer in &mut self.layers {
                let draw = &layer.draw;
                if layer.step == 0 || layer.rewind() || draw.tint[3] == 0. {
                    continue;
                }
                let caster_slot = view
                    .smoke_slot()
                    .filter(|_| draw.definition.smoke.shadow_density > 0.);
                let slot = caster_slot.filter(|_| has_fire_light);
                let receives = layer.scene.options().smoke.density > 0.;
                let mut own_batch = None;
                let mut medium = 0;
                // Surface shadows have their own admission and slot numbering.
                // A non-caster can still scatter light toward other media.
                let participates = has_receiver && (receives || caster_slot.is_some());
                let sample_slot = slot.or_else(|| participates.then_some(0));
                if sample_slot.is_some() || emits(layer) {
                    let prepared = layer
                        .gpu
                        .encode_scene_lighting(
                            &layer.scene,
                            encoder,
                            camera,
                            draw.local_to_world,
                            sample_slot,
                        )
                        .map_err(|e| e.to_string())?;
                    if let Some(grid) = prepared.smoke {
                        if participates {
                            let transport = self
                                .transport
                                .get_or_insert_with(|| SmokeTransport::new(context.device()));
                            medium = transport
                                .pack(encoder, &grid, view.smoke_medium(&grid, camera, draw)?)
                                .ok_or("场景散射烟域超出预算")?;
                        }
                        if slot.is_some() {
                            view.add_smoke(grid, camera, draw)?;
                        }
                    }
                    if let Some(sums) = prepared.lights {
                        let packer = self
                            .packer
                            .get_or_insert_with(|| LightPacker::new(context.device()));
                        let lights = layer
                            .lights
                            .get_or_insert_with(|| PackedLights::new(context.device()));
                        let batch = packer.pack(
                            context,
                            encoder,
                            lights,
                            sums,
                            camera,
                            super::lighting::LightSource {
                                local_to_world: draw.local_to_world,
                                tint: draw.tint,
                                intensity: layer.scene.options().lighting.intensity,
                            },
                        )?;
                        own_batch = Some(view.gpu_light_batches.len());
                        view.gpu_light_batches.push(batch);
                    }
                }
                if receives
                    && medium != 0
                    && let Some(transport) = &self.transport
                {
                    let target = layer.gpu.scattering_target(transport);
                    shared_lights.get_or_insert_with(|| target.clone());
                    view.receive_fire_light(target, draw, camera, own_batch, medium)?;
                }
            }
        }
        if let (Some(transport), Some(lights)) = (&mut self.transport, shared_lights) {
            transport.finish_frame(context.queue(), lights, orders);
        } else {
            self.transport = None;
        }
        Ok(true)
    }

    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Result<(), String> {
        if let Some(transport) = &mut self.transport {
            transport.encode(encoder);
        }
        let mut media = Vec::new();
        let mut slots = [0usize; MAX_MEDIA];
        let (requested, effective) = self
            .quality
            .unwrap_or((QualityProfile::High, QualityProfile::High));
        let destination = hdr;
        let target = self.history.start(
            encoder,
            camera,
            destination,
            (requested, effective),
            &self.layers,
        );
        let hdr = target.as_ref().unwrap_or(destination);
        for layer in self.layers.iter_mut().filter(|l| l.camera_candidate()) {
            layer
                .gpu
                .set_history_target(target.is_some() && self.joint.is_none());
            let (slot, budget) = self.history.budget(layer);
            if self.joint.is_some() {
                if let Some(domain) = layer
                    .gpu
                    .prepare_joint_transformed(
                        &layer.scene,
                        encoder,
                        camera,
                        layer.draw.local_to_world,
                        layer.draw.tint,
                        hdr,
                        depth,
                        budget.ray_step_limit,
                    )
                    .map_err(|e| e.to_string())?
                {
                    slots[media.len()] = slot;
                    media.push(domain);
                }
            } else {
                layer
                    .gpu
                    .encode_transformed_with_ray_limit(
                        &layer.scene,
                        encoder,
                        camera,
                        layer.draw.local_to_world,
                        layer.draw.tint,
                        hdr,
                        depth,
                        budget.ray_step_limit,
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        if let Some(joint) = &mut self.joint {
            let indices = &slots[..media.len()];
            self.history.plan_joint(&mut media, indices)?;
            joint.set_history_target(target.is_some());
            let inverse = crate::fire_preview::scene_inverse(camera).map_err(|e| e.to_string())?;
            joint
                .encode(encoder, inverse.to_cols_array_2d(), hdr, depth, &media)
                .map_err(|e| e.to_string())?;
        }
        for layer in self.layers.iter_mut().filter(|l| l.camera_candidate()) {
            let (_, budget) = self.history.budget(layer);
            if layer.last_ray_budget != Some(budget) {
                budget.log(layer.instance, layer.step);
                layer.last_ray_budget = Some(budget);
            }
        }
        self.history.finish(
            encoder,
            destination,
            depth,
            &self.layers,
            self.transport.is_some(),
            self.joint.as_ref().map_or(0, |j| j.memory_bytes()),
        );
        Ok(())
    }

    pub fn mark_encoded(&mut self, success: bool) {
        self.encoded = success && !self.layers.is_empty();
        if success {
            self.dirty = false;
        }
    }

    pub fn presented(&mut self) {
        if !std::mem::take(&mut self.encoded) {
            return;
        }
        self.history.presented();
        self.dirty = false;
        for layer in &mut self.layers {
            match layer.presented() {
                Ok(redraw) => self.dirty |= redraw,
                Err(e) => {
                    self.disable(format!("烟火求解失败，其他特效仍可播放。{e}"));
                    self.dirty = true;
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_quality_keeps_high_authored_and_limits_camera_rays_by_effective_tier() {
        use QualityProfile::*;
        for (authored, medium, low) in [(8, 8, 8), (9, 8, 8), (129, 65, 33), (1024, 512, 256)] {
            assert_eq!(
                FireRayBudget::resolve(High, High, authored).ray_step_limit,
                None
            );
            assert_eq!(
                FireRayBudget::resolve(High, Balanced, authored).ray_step_limit,
                Some(medium)
            );
            assert_eq!(
                FireRayBudget::resolve(High, Low, authored).ray_step_limit,
                Some(low)
            );
        }
    }
}
