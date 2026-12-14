//! Scene、Prefab 和运行视图共用的烟火呈现状态。只消费已接受的机械帧，
//! 只有收到该次呈现回执后才允许提交求解器命令。
use super::build_scene_with_ignition;
use super::lighting::{LightPacker, PackedLights};
use crate::{
    RenderContext,
    effects::EffectRenderInput,
    fire_preview::{FirePreview, FirePreviewLimits},
    three_d::StaticCamera,
};
use cell_3d::effects::{FireDraw, TICK_RATE};
use cell_fire::engine::scattering::transport::{MAX_MEDIA, SmokeTransport};
use cell_fire::library::fire_simulation::{FIXED_DT, FireSimulation};

/// Limit the number of independent sparse grids per view, including mounted prefabs.
pub const MAX_SCENE_FIRE_SYSTEMS: usize = cell_3d::effects::MAX_FIRE_SYSTEMS;
const _: () = assert!(MAX_SCENE_FIRE_SYSTEMS <= MAX_MEDIA);
const STEPS_PER_PRESENT: u32 = 3;

struct Layer {
    instance: u64,
    draw: FireDraw,
    scene: FireSimulation,
    gpu: FirePreview,
    lights: Option<PackedLights>,
    step: u32,
    cycle: i64,
}

/// Editing lighting must not rewind a burning volume. Keep the conservative
/// full comparison for all other changes to the simulation definition.
fn same_field(a: &FireDraw, b: &FireDraw) -> bool {
    if std::sync::Arc::ptr_eq(&a.definition, &b.definition) {
        return true;
    }
    let mut adjusted = (*a.definition).clone();
    adjusted.lighting = b.definition.lighting;
    adjusted.smoke.shadow_density = b.definition.smoke.shadow_density;
    adjusted.smoke.scattering = b.definition.smoke.scattering;
    adjusted == *b.definition
}

impl Layer {
    fn target(&self) -> u32 {
        (self.draw.phase_ticks / (f64::from(TICK_RATE) * FIXED_DT) + 1e-9).floor() as u32
    }

    fn rewind(&self) -> bool {
        self.cycle != self.draw.cycle || self.target() < self.step
    }

    fn presented(&mut self) -> Result<bool, String> {
        self.gpu.submitted();
        let target = self.target();
        let rewind = self.rewind();
        if rewind {
            self.gpu.reset(&mut self.scene).map_err(|e| e.to_string())?;
            // Reset clears pending bursts. Recreate their initial state on every replay.
            self.scene = build_scene_with_ignition(
                &self.draw.definition,
                self.draw.seed,
                true,
                self.draw.local_wind,
            )?;
            self.cycle = self.draw.cycle;
            self.step = 0;
        }
        let count = (target - self.step).min(STEPS_PER_PRESENT);
        for _ in 0..count {
            self.gpu.step(&mut self.scene).map_err(|e| e.to_string())?;
            self.step += 1;
        }
        // Even the final step must be drawn once if a seek ended on a paused frame.
        Ok(count != 0)
    }
}

#[derive(Default)]
pub struct SceneFireRenderer {
    layers: Vec<Layer>,
    packer: Option<LightPacker>,
    transport: Option<SmokeTransport>,
    encoded: bool,
    dirty: bool,
    warning: Option<String>,
    failed: bool,
}

impl SceneFireRenderer {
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
                .any(|l| l.rewind() || l.step != l.target())
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    fn disable(&mut self, reason: String) {
        if self.warning.as_ref() != Some(&reason) {
            log::warn!("{reason}");
            self.warning = Some(reason);
        }
        self.layers.clear();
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
    ) -> Result<bool, String> {
        self.encoded = false;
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
                    let scene = build_scene_with_ignition(
                        &draw.definition,
                        draw.seed,
                        true,
                        draw.local_wind,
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
                        gpu,
                        lights: None,
                        step: 0,
                        cycle: draw.cycle,
                    }
                };
                if draw.local_wind != layer.draw.local_wind {
                    let updated = build_scene_with_ignition(
                        &draw.definition,
                        draw.seed,
                        true,
                        draw.local_wind,
                    )?;
                    layer
                        .scene
                        .restore_preview_configuration(&updated.preview_configuration())
                        .map_err(|e| e.to_string())?;
                }
                if layer.draw.definition.lighting != draw.definition.lighting
                    || layer.draw.definition.smoke.scattering != draw.definition.smoke.scattering
                    || layer.draw.definition.smoke.shadow_density
                        != draw.definition.smoke.shadow_density
                {
                    layer
                        .scene
                        .configure(super::options(&draw.definition))
                        .map_err(|e| e.to_string())?;
                }
                layer.gpu.begin_scene_frame();
                layer.draw = draw.clone();
                next.push(layer);
            }
        }
        self.layers = next;
        // A non-luminous grid still receives directional and neighbouring fire light.
        let emits = |layer: &Layer| {
            let light = layer.draw.definition.lighting;
            light.illuminate_scene
                && light.intensity > 0.
                && layer.draw.tint[3] > 0.
                && layer.step != 0
                && !layer.rewind()
        };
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
                    && layer.draw.definition.smoke.density > 0.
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
                let receives = draw.definition.smoke.density > 0.;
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
                        let batch = packer.encode(context, encoder, lights, sums, camera, draw)?;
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
            transport.finish_frame(context.queue(), lights);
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
        // Composite the more distant grids first. The scene's opaque depth clips each ray.
        let distance = |l: &Layer| {
            let p = l.draw.local_to_world[3];
            (0..3)
                .map(|i| (p[i] - camera.origin[i]) * camera.forward[i])
                .sum::<f64>()
        };
        self.layers
            .sort_by(|a, b| distance(b).total_cmp(&distance(a)));
        for layer in &mut self.layers {
            if layer.step == 0 || layer.rewind() {
                continue;
            }
            layer
                .gpu
                .encode_transformed(
                    &layer.scene,
                    encoder,
                    camera,
                    layer.draw.local_to_world,
                    layer.draw.tint,
                    hdr,
                    depth,
                )
                .map_err(|e| e.to_string())?;
        }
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
