//! 特效文档的可丢弃烟火投影。系统身份决定场的复用，文档的播放头决定目标步。
use crate::particle_editor::{ParticleSelection, ParticleVisibilityFilter};
use cell_3d::{asset::LocalId, effects::*, runtime::PlaybackGroup};
use cell_fire::library::{
    fire_simulation::{FIXED_DT, FireSimulation},
    options::DebugField,
};
use render::fire_scene::{build_scene_with_ignition, grid, options};
use render::{
    fire_preview::{FirePreview, FirePreviewLimits},
    three_d::StaticCamera,
};
use std::{sync::Arc, time::Duration};
use web_time::Instant;

const STEP: Duration = Duration::from_nanos(16_666_667);
pub(super) const MAX_SIZE: [f32; 2] = [600., 430.];

const DEBUG_FIELDS: &[(DebugField, &str)] = &[
    (DebugField::Beauty, "正常"),
    (DebugField::Lifetime, "寿命"),
    (DebugField::Heat, "热量"),
    (DebugField::Smoke, "烟雾"),
    (DebugField::Velocity, "速度"),
    (DebugField::Flame, "火焰"),
    (DebugField::Fuel, "燃料"),
    (DebugField::Vorticity, "涡量"),
    (DebugField::Expansion, "膨胀"),
    (DebugField::Pressure, "压力"),
    (DebugField::Divergence, "散度"),
];

#[derive(Default, Clone, Copy)]
struct FireView {
    extinguished: bool,
    bricks: bool,
    debug_index: usize,
}

impl FireView {
    fn apply(self, scene: &mut FireSimulation) {
        scene.set_debug(DEBUG_FIELDS[self.debug_index].0);
        scene.show_bricks(self.bricks);
    }
}

struct FireLayer {
    id: LocalId,
    index: usize,
    visible: bool,
    view: FireView,
    settings: FireSimulationDefinition,
    local_to_world: [[f64; 4]; 4],
    wind: EffectWind,
    scene: FireSimulation,
    gpu: Option<(Arc<wgpu::Device>, FirePreview)>,
    tick: u32,
    restart: bool,
}

#[derive(Default)]
pub(super) struct FireEffectPreview {
    layers: Vec<FireLayer>,
    unsupported: bool,
    encoded: bool,
    last_present: Option<Instant>,
    accrued: Duration,
    sample: Option<(Instant, u32, u32)>,
    metrics: Option<(f64, f64)>,
}

impl FireEffectPreview {
    pub(super) fn fire_view_state(&self, index: usize) -> Option<(bool, bool, &'static str)> {
        let view = self.layers.iter().find(|layer| layer.index == index)?.view;
        Some((
            !view.extinguished,
            view.bricks,
            DEBUG_FIELDS[view.debug_index].1,
        ))
    }

    pub(super) fn toggle_fire_ignition(&mut self, index: usize) -> Result<(), String> {
        if let Some(layer) = self.layers.iter_mut().find(|layer| layer.index == index) {
            // 仅切换源，已发射的火焰和烟雾仍可继续流动。再点火会重新触发一次爆发。
            layer.scene = build_scene_with_ignition(
                &layer.settings,
                layer.scene.grid().seed,
                layer.view.extinguished,
                layer.wind,
            )?;
            layer.view.extinguished = !layer.view.extinguished;
            layer.view.apply(&mut layer.scene);
        }
        Ok(())
    }

    pub(super) fn toggle_fire_bricks(&mut self, index: usize) {
        if let Some(layer) = self.layers.iter_mut().find(|layer| layer.index == index) {
            layer.view.bricks = !layer.view.bricks;
            layer.view.apply(&mut layer.scene);
        }
    }

    pub(super) fn cycle_fire_debug(&mut self, index: usize) {
        if let Some(layer) = self.layers.iter_mut().find(|layer| layer.index == index) {
            layer.view.debug_index = (layer.view.debug_index + 1) % DEBUG_FIELDS.len();
            layer.view.apply(&mut layer.scene);
        }
    }

    pub(super) fn update(&mut self, asset: &EffectAsset) -> Result<(), String> {
        // 先检查所有替换，避免后面的系统无效时破坏已有场。
        let mut updates = Vec::new();
        for (index, system) in asset.systems.iter().enumerate() {
            let EffectSystemKind::FireSimulation(settings) = &system.kind else {
                continue;
            };
            if !system.enabled {
                continue;
            }
            let local_to_world = asset
                .anchors
                .iter()
                .find(|a| a.id == settings.anchor)
                .ok_or("烟火锚点不存在")?
                .preview_transform
                .matrix();
            let wind = asset
                .wind
                .in_local_space(local_to_world)
                .map_err(|e| e.to_string())?;
            let previous = self.layers.iter().find(|layer| layer.id == system.id);
            let view = previous.map(|layer| layer.view).unwrap_or_default();
            let reuse = previous.is_some_and(|layer| {
                layer.scene.grid() == grid(settings, asset.seed)
                    && layer.settings.grid.max_voxels == settings.grid.max_voxels
            });
            let scene = if !reuse
                || previous.is_some_and(|layer| layer.wind != wind)
                || previous.is_some_and(|layer| layer.settings.objects != settings.objects)
            {
                Some(build_scene_with_ignition(
                    settings,
                    asset.seed,
                    !view.extinguished,
                    wind,
                )?)
            } else {
                options(settings).validate().map_err(|e| e.to_string())?;
                None
            };
            updates.push((
                index,
                system,
                settings,
                reuse,
                scene,
                view,
                local_to_world,
                wind,
            ));
        }

        let mut layers = Vec::with_capacity(updates.len());
        for (index, system, settings, reuse, scene, view, local_to_world, wind) in updates {
            let mut layer = if reuse {
                let slot = self
                    .layers
                    .iter()
                    .position(|layer| layer.id == system.id)
                    .unwrap();
                let mut layer = self.layers.swap_remove(slot);
                if let Some(scene) = scene {
                    if layer.tick == 0 {
                        layer.scene = scene;
                    } else if bursts(&layer.settings).ne(bursts(settings)) {
                        // 一次性爆发属于初始条件。不能只热换对象配置，否则会丢失待发爆发。
                        layer.restart = true;
                        layer.scene = scene;
                    } else {
                        // 对象位置、作用范围和发射参数可在原流场上继续求解。
                        layer
                            .scene
                            .restore_preview_configuration(&scene.preview_configuration())
                            .map_err(|e| e.to_string())?;
                    }
                } else if &layer.settings != settings {
                    layer
                        .scene
                        .configure(options(settings))
                        .map_err(|e| e.to_string())?;
                }
                layer.settings.clone_from(settings);
                layer
            } else {
                FireLayer {
                    id: system.id.clone(),
                    index,
                    visible: true,
                    view,
                    settings: settings.clone(),
                    local_to_world,
                    wind,
                    scene: scene.expect("新网格已准备好场景"),
                    gpu: None,
                    tick: 0,
                    restart: false,
                }
            };
            layer.index = index;
            layer.local_to_world = local_to_world;
            layer.wind = wind;
            layer.view.apply(&mut layer.scene);
            layers.push(layer);
        }
        self.layers = layers;
        if self.layers.is_empty() {
            self.suspend();
        }
        Ok(())
    }

    pub(super) fn set_visibility(
        &mut self,
        asset: &EffectAsset,
        filter: &ParticleVisibilityFilter,
        selected: &ParticleSelection,
    ) {
        for layer in &mut self.layers {
            layer.visible = filter.is_system_visible(layer.index, selected, asset);
        }
        if !self.is_active() {
            self.suspend();
        }
    }

    pub(super) fn is_active(&self) -> bool {
        !self.unsupported && self.layers.iter().any(|layer| layer.visible)
    }

    pub(super) fn prepare(
        &mut self,
        context: &render::core::context::RenderContext<'_>,
    ) -> Result<(), String> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let device = context.shared_device();
        // 无烟火能力的设备仍能播放同一文档内的粒子和表面。
        self.unsupported = !FirePreview::supported(&device);
        if self.unsupported {
            return Ok(());
        }
        for layer in self.layers.iter_mut().filter(|l| l.visible) {
            if layer
                .gpu
                .as_ref()
                .is_none_or(|(current, _)| !Arc::ptr_eq(current, &device))
            {
                let preview = FirePreview::new(
                    &device,
                    context.queue(),
                    wgpu::TextureFormat::Rgba16Float,
                    FirePreviewLimits::default(),
                )
                .map_err(|e| e.to_string())?;
                if layer.tick > 0 {
                    layer.scene = build_scene_with_ignition(
                        &layer.settings,
                        layer.scene.grid().seed,
                        !layer.view.extinguished,
                        layer.wind,
                    )?;
                    layer.view.apply(&mut layer.scene);
                    layer.tick = 0;
                    layer.restart = false;
                }
                layer.gpu = Some((device.clone(), preview));
            }
        }
        Ok(())
    }

    pub(super) fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Result<(), String> {
        for layer in self.layers.iter_mut().filter(|l| l.visible) {
            let (_, gpu) = layer.gpu.as_mut().ok_or("烟火 GPU 尚未就绪")?;
            if gpu.is_prepared() {
                gpu.encode_transformed(
                    &layer.scene,
                    encoder,
                    camera,
                    layer.local_to_world,
                    [1.; 4],
                    color,
                    depth,
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub(super) fn mark_encoded(&mut self, encoded: bool) {
        self.encoded = encoded && self.is_active();
    }

    pub(super) fn presented(
        &mut self,
        now: Instant,
        foreground: bool,
        clock: &mut PlaybackGroup,
    ) -> Result<bool, String> {
        if !std::mem::take(&mut self.encoded) {
            return Ok(false);
        }
        // 设备繁忙时不积压无限步数。粒子也只前进同样的时长。
        let elapsed = self
            .last_present
            .replace(now)
            .map_or(Duration::ZERO, |last| now - last);
        let mut changed = false;
        if clock.playing && foreground {
            self.accrued = (self.accrued + elapsed.min(STEP * 2)).min(STEP * 2);
            if self.accrued >= STEP {
                clock.advance(FIXED_DT).map_err(|e| e.to_string())?;
                self.accrued -= STEP;
                changed = true;
            }
        } else {
            self.accrued = Duration::ZERO;
        }
        let target = target_tick(clock);
        let mut steps = 0;
        for layer in self.layers.iter_mut().filter(|l| l.visible) {
            let (_, gpu) = layer.gpu.as_mut().ok_or("烟火 GPU 尚未就绪")?;
            gpu.submitted();
            gpu.prepare(&layer.scene).map_err(|e| e.to_string())?;
            if layer.restart || target < layer.tick {
                gpu.reset(&mut layer.scene).map_err(|e| e.to_string())?;
                // reset 会清除待发爆发，重建初始对象以保证回放一致。
                layer.scene = build_scene_with_ignition(
                    &layer.settings,
                    layer.scene.grid().seed,
                    !layer.view.extinguished,
                    layer.wind,
                )?;
                layer.view.apply(&mut layer.scene);
                layer.tick = 0;
                layer.restart = false;
                changed = true;
            }
            // 逆向逐帧、拖动时间轴或重显后分帧重放，避免阻塞交互线程。
            let count = (target - layer.tick).min(2);
            for _ in 0..count {
                gpu.step(&mut layer.scene).map_err(|e| e.to_string())?;
                layer.tick += 1;
            }
            steps = steps.max(count);
        }
        if !clock.playing || !foreground {
            self.sample = None;
            self.metrics = None;
        } else {
            let (start, frames, total) = self.sample.get_or_insert((now, 0, 0));
            *frames += 1;
            *total += steps;
            let seconds = (now - *start).as_secs_f64();
            if seconds >= 1. {
                self.metrics = Some((f64::from(*frames) / seconds, f64::from(*total) / seconds));
                self.sample = None;
                changed = true;
            }
        }
        Ok(changed || steps != 0)
    }

    pub(super) fn suspend(&mut self) {
        self.encoded = false;
        self.last_present = None;
        self.accrued = Duration::ZERO;
        self.sample = None;
        self.metrics = None;
    }

    pub(super) fn needs_present(&self, clock: &PlaybackGroup) -> bool {
        !self.unsupported
            && self
                .layers
                .iter()
                .any(|layer| layer.visible && (layer.restart || layer.tick != target_tick(clock)))
    }

    pub(super) fn status(&self) -> String {
        let count = self.layers.iter().filter(|layer| layer.visible).count();
        if count == 0 {
            return String::new();
        }
        if self.unsupported {
            return " · 当前 GPU 不支持实时烟火".into();
        }
        let mut status = format!(" · {count} 个烟火模拟");
        if let Some((fps, steps)) = self.metrics {
            status.push_str(&format!(" · {fps:.1} FPS · {steps:.1} 步/秒"));
        }
        status
    }
}

fn bursts(settings: &FireSimulationDefinition) -> impl Iterator<Item = (&LocalId, &FireEmitter)> {
    settings
        .objects
        .iter()
        .filter_map(|object| match &object.kind {
            FireObjectKind::Emitter(emitter) if object.enabled && emitter.burst_mode => {
                Some((&object.id, emitter))
            }
            _ => None,
        })
}

fn target_tick(clock: &PlaybackGroup) -> u32 {
    (clock.phase_seconds() / FIXED_DT + 1e-9).floor() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_wind_survives_reignition_without_mutating_local_forces() {
        let mut asset = ops::ParticlePreset::Fountain.build("wind");
        let i = ops::add_system(&mut asset, ops::SystemTemplate::FireSimulation).unwrap();
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        let original = asset.systems[i].clone();
        asset.wind = EffectWind([3., 4., 0.]);
        preview.update(&asset).unwrap();
        for _ in 0..2 {
            preview.toggle_fire_ignition(i).unwrap();
            let force = preview.layers[0].scene.force(2).unwrap().options();
            assert_eq!(
                force.field,
                cell_fire::library::options::ForceField::Wind {
                    direction: [0.6, 0.8, 0.],
                    strength: 5.
                }
            );
        }
        assert_eq!(asset.systems[i], original);
        asset.wind = EffectWind::default();
        preview.update(&asset).unwrap();
        assert!(preview.layers[0].scene.force(2).is_none());
    }

    #[test]
    fn field_identity_survives_reordering_and_numeric_edits_but_grid_changes_restart_it() {
        let mut asset = ops::ParticlePreset::Fountain.build("Preview");
        for id in ["a", "b"] {
            asset.systems.push(EffectSystem {
                id: LocalId::new(id).unwrap(),
                name: id.into(),
                enabled: true,
                kind: EffectSystemKind::FireSimulation(FireSimulationDefinition {
                    anchor: asset.anchors[0].id.clone(),
                    ..Default::default()
                }),
            });
        }
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        assert_eq!(preview.fire_view_state(0), None);
        preview.toggle_fire_ignition(2).unwrap();
        preview.toggle_fire_bricks(2);
        preview.cycle_fire_debug(2);
        assert_eq!(preview.fire_view_state(1), Some((true, false, "正常")));
        assert_eq!(preview.fire_view_state(2), Some((false, true, "寿命")));
        preview.layers[0].tick = 42;
        preview.layers[1].tick = 7;
        asset.systems.swap(1, 2);
        asset.systems[2].fire_mut().unwrap().motion.buoyancy = 5.25;
        preview.update(&asset).unwrap();
        assert_eq!(preview.layers[0].tick, 7);
        assert_eq!(preview.layers[1].tick, 42);
        assert_eq!(preview.layers[1].scene.options().motion.buoyancy, 5.25);
        let fire = asset.systems[2].fire_mut().unwrap();
        fire_object_ops::set_burst_mode(fire, 0, true).unwrap();
        preview.update(&asset).unwrap();
        assert!(preview.layers[1].restart);
        assert!(!preview.layers[0].restart);
        asset.systems[2].fire_mut().unwrap().grid.voxel_size = 0.05;
        preview.update(&asset).unwrap();
        assert_eq!(preview.layers[0].tick, 7);
        assert_eq!(preview.layers[1].tick, 0);
        assert_eq!(preview.fire_view_state(1), Some((false, true, "寿命")));
        asset.systems[1].fire_mut().unwrap().grid.voxel_size = 0.06;
        preview.update(&asset).unwrap();
        assert_eq!(preview.fire_view_state(1), Some((false, true, "寿命")));
        for _ in 1..DEBUG_FIELDS.len() {
            preview.cycle_fire_debug(1);
        }
        assert_eq!(preview.fire_view_state(1), Some((false, true, "正常")));
    }
}
