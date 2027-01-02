//! 特效文档的可丢弃烟火投影。系统身份和发射器集合决定场的复用，文档的播放头决定目标步。
use crate::particle_editor::{ParticleSelection, ParticleVisibilityFilter};
use cell_3d::{asset::LocalId, display::QualityProfile, effects::*, runtime::PlaybackGroup};
use cell_fire::library::{
    fire_simulation::{FIXED_DT, FireSimulation},
    options::DebugField,
};
use render::fire_scene::{FirePathBindings, build_scene_with_paths, grid, options};
use render::{
    fire_preview::{FireCheckpoint, FirePreview, FirePreviewLimits},
    three_d::StaticCamera,
};
use std::sync::Arc;
use web_time::Instant;

pub(super) const MAX_SIZE: [f32; 2] = [600., 430.];

// 单层最多保留一个返回点，超过预算时直接从头重算。
const CHECKPOINT_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const WARMUP: &[(u32, &str)] = &[
    (0, "预热关"),
    (30, "预热 0.5s"),
    (60, "预热 1s"),
    (120, "预热 2s"),
];

pub(crate) const DEBUG_FIELDS: &[(DebugField, &str)] = &[
    (DebugField::Beauty, "正常"),
    (DebugField::Lifetime, "寿命"),
    (DebugField::Heat, "温度"),
    (DebugField::Smoke, "密度"),
    (DebugField::Velocity, "速度"),
    (DebugField::IncidentLight, "光照"),
    (DebugField::SmokeShadow, "阴影"),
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
    warmup: usize,
}

impl FireView {
    fn apply(self, scene: &mut FireSimulation) {
        scene.set_debug(DEBUG_FIELDS[self.debug_index].0);
        scene.show_bricks(self.bricks);
    }
}

/// Fixed-step origin of this field, not a second playback clock. A field started
/// late replays just its current phase; a live field crosses wraps without rewind.
#[derive(Clone, Copy)]
struct FireRun {
    generation: u64,
    origin_seconds: f64,
}

type Behavior<'a> = (&'a EffectProgram, &'a [EffectControls]);
struct FireLayer {
    live: Option<Arc<FireSimulationDefinition>>,
    id: LocalId,
    index: usize,
    visible: bool,
    view: FireView,
    settings: FireSimulationDefinition,
    local_to_world: [[f64; 4]; 4],
    wind: EffectWind,
    scene: FireSimulation,
    sampler: FirePathSampler,
    paths: FirePathBindings,
    gpu: Option<(Arc<wgpu::Device>, FirePreview)>,
    tick: u64,
    seeded_initial_trail: bool,
    run: Option<FireRun>,
    restart: bool,
    caught_up: bool,
    checkpoint: Option<(u64, Option<FireRun>, Box<FireCheckpoint>)>,
    step_ms: Option<f64>,
}

impl FireLayer {
    fn warmup_steps(&self) -> u64 {
        if self.paths.only_moving() {
            0
        } else {
            u64::from(WARMUP[self.view.warmup].0)
        }
    }

    fn reconfigure_sources(&mut self) -> Result<(), String> {
        let elapsed = self.tick.saturating_sub(1).checked_sub(self.warmup_steps());
        self.paths.configure_step(
            &mut self.scene,
            &self.sampler,
            elapsed,
            !self.view.extinguished,
        )
    }

    fn playback(&self, clock: &PlaybackGroup) -> (u64, Option<FireRun>) {
        let warm = self.warmup_steps();
        let phase = clock.phase_seconds();
        if !clock.looping || !self.settings.has_continuous_emitter() {
            return (fixed_steps(phase) + warm, None);
        }
        let absolute = clock.time_seconds();
        let generation = clock.sample().request_generation;
        // A cancelled scrub can return to the previously parked, still warm run.
        let run = self
            .run
            .into_iter()
            .chain(self.checkpoint.as_ref().and_then(|(_, run, _)| *run))
            .find(|r| !self.restart && r.generation == generation && r.origin_seconds <= absolute)
            .unwrap_or(FireRun {
                generation,
                origin_seconds: absolute - phase,
            });
        // A period can be an odd number of 120 Hz ticks. Quantize only
        // after subtracting the origin, just as in the Scene/Player path.
        (fixed_steps(absolute - run.origin_seconds) + warm, Some(run))
    }

    fn target(&self, clock: &PlaybackGroup) -> u64 {
        self.playback(clock).0
    }

    fn publishable(&self) -> bool {
        // Keep the scene and other systems visible while the hidden field warms.
        // A late start must reach warmup + the requested phase, not merely warmup.
        !self.restart && (self.warmup_steps() == 0 || self.caught_up)
    }

    fn apply_quality(&mut self, quality: QualityProfile) -> Result<(), String> {
        let mut opts = self.scene.options();
        opts.rendering = options(&self.settings).rendering;
        if quality != QualityProfile::High {
            let cap = if quality == QualityProfile::Low {
                64
            } else {
                128
            };
            opts.rendering.ray_steps = opts.rendering.ray_steps.min(cap);
            opts.rendering.half_resolution = true;
        }
        if opts != self.scene.options() {
            self.scene.configure(opts).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    // 只有已提交的帧能切换求解器，快照与活动场从不共享可写纹理。
    fn advance_to(
        &mut self,
        clock: &PlaybackGroup,
        realtime: bool,
        behavior: Option<Behavior<'_>>,
    ) -> Result<(u32, bool), String> {
        let (target, run) = self.playback(clock);
        let warm = self.warmup_steps();
        let (_, gpu) = self.gpu.as_mut().ok_or("烟火 GPU 尚未就绪")?;
        gpu.submitted();
        gpu.prepare(&self.scene).map_err(|e| e.to_string())?;
        let mut changed = false;
        if self.restart || target < self.tick {
            let (initial, paths) = build_scene_with_paths(
                &self.settings,
                self.scene.grid().seed,
                !self.view.extinguished,
                self.wind,
                &self.sampler,
            )?;
            self.paths = paths;
            self.live = None;
            if behavior.is_none()
                && !clock.playing
                && !self.restart
                && self.checkpoint.is_none()
                && gpu
                    .stats(&self.scene)
                    .is_some_and(|stats| stats.estimated_memory_bytes <= CHECKPOINT_BYTES)
            {
                let old = std::mem::replace(&mut self.scene, initial);
                self.checkpoint = gpu
                    .park_field(old)
                    .map(|field| (self.tick, self.run, Box::new(field)));
                gpu.prepare(&self.scene).map_err(|e| e.to_string())?;
            } else {
                gpu.reset(&mut self.scene).map_err(|e| e.to_string())?;
                self.scene = initial;
            }
            self.view.apply(&mut self.scene);
            self.tick = 0;
            self.seeded_initial_trail = false;
            self.step_ms = None;
            self.restart = false;
            changed = true;
        }
        if self
            .checkpoint
            .as_ref()
            .is_some_and(|(tick, _, _)| *tick <= target && *tick > self.tick)
            && let Some((tick, _, field)) = self.checkpoint.take()
        {
            self.scene = gpu.restore_field(*field).map_err(|e| e.to_string())?;
            self.view.apply(&mut self.scene);
            self.tick = tick;
            self.step_ms = None;
            changed = true;
        }
        if self.tick == 0
            && !self.seeded_initial_trail
            && !self.view.extinguished
            && self.sampler.has_initial_trail()
        {
            self.seeded_initial_trail = true;
            let (segments, relax_steps) =
                self.paths
                    .collect_initial_trail(&self.scene, &self.sampler, target);
            if !segments.is_empty() {
                self.paths
                    .configure_step(&mut self.scene, &self.sampler, Some(target), true)?;
                let start = Instant::now();
                gpu.seed_trail(&mut self.scene, &segments, relax_steps)
                    .map_err(|e| e.to_string())?;
                self.step_ms = Some(start.elapsed().as_secs_f64() * 1000.0);
                self.tick = target.max(1);
                self.caught_up = true;
                changed = true;
            }
        }
        let count = steps_due(self.tick, target, realtime && self.tick >= warm);
        if count > 0 {
            let start = Instant::now();
            for _ in 0..count {
                if let Some((program, samples)) = behavior {
                    let tick = self.tick.saturating_sub(warm) * 2;
                    let duration = u64::from(program.asset().duration_ticks).max(1);
                    let local = if clock.looping {
                        tick % duration
                    } else {
                        tick.min(duration)
                    };
                    let time = cell_3d::runtime::TimeSample::from_ticks(local as f64, 0)
                        .map_err(|e| e.to_string())?;
                    let controls = samples
                        .get((local / 2) as usize)
                        .ok_or("蓝图采样时长与预览不匹配")?;
                    let frame = program
                        .evaluate_controlled(time, &EffectInstance::default(), controls)
                        .map_err(|e| e.to_string())?;
                    let draw = frame.fire.into_iter().find(|d| {
                        d.system == self.id && d.definition.same_emitter_set(&self.settings)
                    });
                    let previous = self.live.as_deref().unwrap_or(&self.settings);
                    let current =
                        draw.as_ref()
                            .map(|d| d.definition.clone())
                            .unwrap_or_else(|| {
                                let mut silent = self.settings.clone();
                                for obj in &mut silent.objects {
                                    if matches!(obj.kind, FireObjectKind::Emitter(_)) {
                                        obj.enabled = false;
                                    }
                                }
                                Arc::new(silent)
                            });
                    if let Some(draw) = draw {
                        self.sampler = draw.path_sampler;
                        self.local_to_world = draw.local_to_world;
                        self.wind = draw.local_wind;
                    }
                    if current.objects != previous.objects || self.live.is_none() {
                        let (updated, paths) = build_scene_with_paths(
                            &current,
                            self.scene.grid().seed,
                            !self.view.extinguished,
                            self.wind,
                            &self.sampler,
                        )?;
                        self.scene
                            .restore_preview_configuration(&updated.preview_configuration())
                            .map_err(|e| e.to_string())?;
                        paths.trigger_new_bursts(&self.paths, &mut self.scene)?;
                        self.paths = paths;
                    }
                    let mut next = options(&current);
                    next.rendering = self.scene.options().rendering;
                    self.scene.configure(next).map_err(|e| e.to_string())?;
                    self.live = Some(current);
                }
                self.paths.configure_step(
                    &mut self.scene,
                    &self.sampler,
                    self.tick.checked_sub(warm),
                    !self.view.extinguished,
                )?;
                let mut boundaries = Vec::new();
                self.paths.append_boundaries(
                    &self.sampler,
                    self.tick.checked_sub(warm),
                    self.scene.grid(),
                    &mut boundaries,
                )?;
                let advanced = gpu
                    .step_with(&mut self.scene, |scene, solver| {
                        scene.update_with_boundaries(FIXED_DT, solver, &boundaries)
                    })
                    .map_err(|e| e.to_string())?;
                if !advanced {
                    return Err("烟火求解器未完成固定步".into());
                }
                self.tick += 1;
            }
            self.step_ms = Some(start.elapsed().as_secs_f64() * 1000. / f64::from(count));
        }
        self.run = run;
        self.caught_up = self.tick == target;
        Ok((count, changed))
    }
}

#[derive(Default)]
pub(super) struct FireEffectPreview {
    layers: Vec<FireLayer>,
    quality: Option<QualityProfile>,
    unsupported: bool,
    sample: Option<(Instant, u32, u32)>,
    metrics: Option<(f64, f64)>,
}

impl FireEffectPreview {
    pub(super) fn quality(&self) -> QualityProfile {
        self.quality.unwrap_or(QualityProfile::High)
    }

    pub(super) fn set_quality(&mut self, quality: QualityProfile) {
        self.quality = Some(quality);
    }

    pub(super) fn warmup_label(&self, index: usize) -> Option<&'static str> {
        let layer = self.layers.iter().find(|l| l.index == index)?;
        let choice = if self
            .layers
            .iter()
            .filter(|l| l.index == index)
            .all(|l| l.paths.only_moving())
        {
            0
        } else {
            layer.view.warmup
        };
        Some(WARMUP[choice].1)
    }

    pub(super) fn set_warmup(&mut self, index: usize, choice: usize) {
        if choice >= WARMUP.len()
            || !self
                .layers
                .iter()
                .any(|l| l.index == index && !l.paths.only_moving())
        {
            return;
        }
        let mut changed = false;
        for layer in self
            .layers
            .iter_mut()
            .filter(|l| l.index == index && l.view.warmup != choice)
        {
            layer.view.warmup = choice;
            if layer.paths.only_moving() {
                continue;
            }
            changed = true;
            layer.restart = true;
            layer.checkpoint = None;
        }
        if changed {
            self.suspend();
        }
    }

    pub(super) fn diagnostics(&self, index: usize, clock: &PlaybackGroup) -> Option<String> {
        let layer = self.layers.iter().find(|l| l.index == index)?;
        if self.unsupported {
            return Some("当前设备不支持实时烟火".into());
        }
        if !layer.visible {
            return Some("烟火已隐藏".into());
        }
        let quality = match self.quality() {
            QualityProfile::High => "高",
            QualityProfile::Balanced => "中",
            QualityProfile::Low => "低",
        };
        let layers = self.layers.iter().filter(|l| l.index == index);
        let count = layers.clone().count();
        let mut info = String::new();
        for (i, layer) in layers.enumerate() {
            if count > 1 {
                if i > 0 {
                    info.push('\n');
                }
                info.push_str(&format!("第 {} 组 · ", i + 1));
            }
            let target = layer.target(clock);
            let warm = layer.warmup_steps();
            let stage = if warm > 0 && (layer.restart || layer.tick < warm) {
                "预热"
            } else if layer.restart || layer.tick != target {
                "重算"
            } else {
                "模拟"
            };
            info.push_str(&format!(
                "{} · {quality}档 · {stage} {}/{target} 步",
                DEBUG_FIELDS[layer.view.debug_index].1, layer.tick
            ));
            if let Some(stats) = layer
                .gpu
                .as_ref()
                .and_then(|(_, gpu)| gpu.stats(&layer.scene))
            {
                info.push_str(&format!(
                    " · {} 体素{} · {:.1} MiB",
                    stats.active_voxels,
                    if stats.grid_limited {
                        "（网格受限）"
                    } else {
                        ""
                    },
                    stats.estimated_memory_bytes as f64 / 1048576.
                ));
            }
            if let Some(ms) = layer.step_ms {
                info.push_str(&format!(" · CPU {ms:.2} ms/步"));
            }
        }
        Some(info)
    }

    pub(super) fn restart_playback(&mut self) {
        self.suspend();
        for layer in &mut self.layers {
            layer.checkpoint = None;
            layer.restart |= layer.tick != 0;
        }
    }

    pub(super) fn release_checkpoints(&mut self) {
        for layer in &mut self.layers {
            layer.checkpoint = None;
        }
    }

    pub(super) fn fire_view_state(&self, index: usize) -> Option<(bool, bool, &'static str)> {
        let view = self.layers.iter().find(|layer| layer.index == index)?.view;
        Some((
            !view.extinguished,
            view.bricks,
            DEBUG_FIELDS[view.debug_index].1,
        ))
    }

    pub(super) fn toggle_fire_ignition(&mut self, index: usize) -> Result<(), String> {
        let mut replacements = Vec::new();
        for layer in self.layers.iter_mut().filter(|layer| layer.index == index) {
            // 仅切换源，已发射的火焰和烟雾仍可继续流动。再点火会重新触发一次爆发。
            let (mut scene, paths) = build_scene_with_paths(
                &layer.settings,
                layer.scene.grid().seed,
                layer.view.extinguished,
                layer.wind,
                &layer.sampler,
            )?;
            paths.configure_step(
                &mut scene,
                &layer.sampler,
                layer
                    .tick
                    .saturating_sub(1)
                    .checked_sub(layer.warmup_steps()),
                layer.view.extinguished,
            )?;
            replacements.push((layer, scene, paths));
        }
        for (layer, scene, paths) in replacements {
            layer.scene = scene;
            layer.paths = paths;
            layer.live = None;
            layer.checkpoint = None;
            layer.view.extinguished = !layer.view.extinguished;
            layer.view.apply(&mut layer.scene);
        }
        Ok(())
    }

    fn update_system_view(&mut self, index: usize, mut update: impl FnMut(&mut FireView)) {
        for layer in self.layers.iter_mut().filter(|layer| layer.index == index) {
            update(&mut layer.view);
            layer.view.apply(&mut layer.scene);
        }
    }

    pub(super) fn toggle_fire_bricks(&mut self, index: usize) {
        self.update_system_view(index, |view| view.bricks = !view.bricks);
    }

    pub(super) fn set_debug(&mut self, index: usize, choice: usize) {
        if choice >= DEBUG_FIELDS.len() {
            return;
        }
        self.update_system_view(index, |view| view.debug_index = choice);
    }

    pub(super) fn cycle_fire_debug(&mut self, index: usize) {
        self.update_system_view(index, |view| {
            view.debug_index = (view.debug_index + 1) % DEBUG_FIELDS.len();
        });
    }

    pub(super) fn update(&mut self, asset: &EffectAsset) -> Result<(), String> {
        // 先检查所有替换，避免后面的系统无效时破坏已有场。
        let mut updates = Vec::new();
        for (index, system) in asset.systems.iter().enumerate() {
            if !system.enabled {
                continue;
            }
            // 分组或合并时继承系统视图设置，模拟场只能按发射器集合复用。
            let view = self
                .layers
                .iter()
                .find(|layer| layer.id == system.id)
                .map(|layer| layer.view)
                .unwrap_or_default();
            for projected in asset.projected_fire_groups(index) {
                let settings = projected.as_ref();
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
                let previous = self.layers.iter().find(|layer| {
                    layer.id == system.id && layer.settings.same_emitter_set(settings)
                });

                let sampler = FirePathSampler::new(asset, settings);
                let reuse = previous.is_some_and(|layer| {
                    layer.sampler.same_paths(&sampler)
                        && layer.scene.grid() == grid(settings, asset.seed)
                        && layer.settings.grid.max_voxels == settings.grid.max_voxels
                });
                let scene = if !reuse
                    || previous.is_some_and(|layer| layer.wind != wind)
                    || previous.is_some_and(|layer| layer.settings.objects != settings.objects)
                {
                    Some(build_scene_with_paths(
                        settings,
                        asset.seed,
                        !view.extinguished,
                        wind,
                        &sampler,
                    )?)
                } else {
                    options(settings).validate().map_err(|e| e.to_string())?;
                    None
                };
                updates.push((
                    index,
                    system,
                    projected,
                    sampler,
                    reuse,
                    scene,
                    view,
                    local_to_world,
                    wind,
                ));
            }
        }

        let mut layers = Vec::with_capacity(updates.len());
        for (index, system, projected, sampler, reuse, scene, view, local_to_world, wind) in updates
        {
            let settings = projected.as_ref();
            let mut layer = if reuse {
                let slot = self
                    .layers
                    .iter()
                    .position(|layer| {
                        layer.id == system.id && layer.settings.same_emitter_set(settings)
                    })
                    .unwrap();
                let mut layer = self.layers.swap_remove(slot);
                layer.sampler = sampler;
                if layer.settings != *settings
                    || layer.wind != wind
                    || layer.local_to_world != local_to_world
                {
                    layer.checkpoint = None;
                }
                if let Some((scene, paths)) = scene {
                    let warm = layer.warmup_steps();
                    layer.paths = paths;
                    if layer.tick == 0 {
                        layer.scene = scene;
                    } else if warm != layer.warmup_steps()
                        || bursts(&layer.settings).ne(bursts(settings))
                    {
                        // 一次性爆发属于初始条件。不能只热换对象配置，否则会丢失待发爆发。
                        layer.restart = true;
                        layer.scene = scene;
                    } else {
                        // 对象位置、作用范围和发射参数可在原流场上继续求解。
                        layer
                            .scene
                            .restore_preview_configuration(&scene.preview_configuration())
                            .map_err(|e| e.to_string())?;
                        layer.reconfigure_sources()?;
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
                let (scene, paths) = scene.expect("新网格已准备好场景");
                FireLayer {
                    live: None,
                    id: system.id.clone(),
                    index,
                    visible: true,
                    view,
                    settings: projected.into_owned(),
                    local_to_world,
                    wind,
                    scene,
                    paths,
                    sampler,
                    gpu: None,
                    tick: 0,
                    seeded_initial_trail: false,
                    run: None,
                    restart: false,
                    caught_up: false,
                    checkpoint: None,
                    step_ms: None,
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
            if !layer.visible {
                layer.checkpoint = None;
                layer.run = None;
            }
        }
        if !self.is_active() {
            self.suspend();
        }
    }

    pub(super) fn ready_for_audio(&self) -> bool {
        !self.is_active()
            || self
                .layers
                .iter()
                .filter(|layer| layer.visible)
                .all(|layer| {
                    layer.publishable()
                        && layer.tick > 0
                        && layer.gpu.as_ref().is_some_and(|(_, gpu)| gpu.is_prepared())
                })
    }

    pub(super) fn is_active(&self) -> bool {
        !self.unsupported && self.layers.iter().any(|layer| layer.visible)
    }

    pub(super) fn prepare(
        &mut self,
        context: &render::core::context::RenderContext<'_>,
        show_fire_grid: bool,
    ) -> Result<(), String> {
        if self.layers.is_empty() {
            return Ok(());
        }
        let device = context.shared_device();
        // 无烟火能力的设备仍能播放同一文档内的粒子和表面。
        self.unsupported = !FirePreview::supported(&device);
        if self.unsupported {
            self.release_checkpoints();
            return Ok(());
        }
        for layer in self.layers.iter_mut().filter(|l| l.visible) {
            if layer
                .gpu
                .as_ref()
                .is_none_or(|(current, _)| !Arc::ptr_eq(current, &device))
            {
                layer.checkpoint = None;
                layer.run = None;
                layer.caught_up = false;
                layer.step_ms = None;
                let preview = FirePreview::new(
                    &device,
                    context.queue(),
                    wgpu::TextureFormat::Rgba16Float,
                    FirePreviewLimits::default(),
                )
                .map_err(|e| e.to_string())?;
                if layer.tick > 0 {
                    (layer.scene, layer.paths) = build_scene_with_paths(
                        &layer.settings,
                        layer.scene.grid().seed,
                        !layer.view.extinguished,
                        layer.wind,
                        &layer.sampler,
                    )?;
                    layer.view.apply(&mut layer.scene);
                    layer.tick = 0;
                    layer.restart = false;
                }
                layer.gpu = Some((device.clone(), preview));
            }
            layer.scene.show_voxel_grid(show_fire_grid);
        }
        Ok(())
    }

    pub(super) fn lights_references(&self) -> bool {
        self.is_active()
            && self.layers.iter().any(|layer| {
                let light = layer.scene.options().lighting;
                layer.visible && light.illuminate_scene && light.intensity > 0.
            })
    }

    pub(super) fn lighting_fields(
        &mut self,
    ) -> impl Iterator<Item = (&mut FirePreview, &FireSimulation, [[f64; 4]; 4])> {
        self.layers
            .iter_mut()
            .filter(|layer| layer.visible && layer.publishable() && layer.tick > 0)
            .filter_map(|layer| {
                Some((
                    &mut layer.gpu.as_mut()?.1,
                    &layer.scene,
                    layer.local_to_world,
                ))
            })
    }

    pub(super) fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Result<(), String> {
        let quality = self.quality();
        for layer in self
            .layers
            .iter_mut()
            .filter(|l| l.visible && l.publishable())
        {
            layer.apply_quality(quality)?;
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

    pub(super) fn presented(
        &mut self,
        now: Instant,
        foreground: bool,
        clock: &PlaybackGroup,
        realtime: bool,
        behavior: Option<Behavior<'_>>,
    ) -> Result<bool, String> {
        if !self.is_active() {
            return Ok(false);
        }
        let mut changed = false;
        let mut steps = 0;
        for layer in self.layers.iter_mut().filter(|l| l.visible) {
            let (count, replaced) = layer.advance_to(clock, realtime, behavior)?;
            changed |= replaced;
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
        self.sample = None;
        self.metrics = None;
    }

    pub(super) fn needs_present(&self, clock: &PlaybackGroup) -> bool {
        !self.unsupported
            && self
                .layers
                .iter()
                .any(|layer| layer.visible && (layer.restart || layer.tick != layer.target(clock)))
    }

    pub(super) fn status(&self) -> String {
        let count = self
            .layers
            .chunk_by(|a, b| a.index == b.index)
            .filter(|group| group[0].visible)
            .count();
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

// Bound GPU submissions per layer and presentation. Outstanding steps carry
// over: the field cursor only advances after a real solver step.
fn steps_due(tick: u64, target: u64, realtime: bool) -> u32 {
    let budget = if realtime { 8 } else { 2 };
    target.saturating_sub(tick).min(budget) as u32
}

fn fixed_steps(seconds: f64) -> u64 {
    (seconds / FIXED_DT + 1e-9).floor() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_soundtrack_frames_preserve_every_source_and_boundary_step() {
        let mut tick = 228;
        let mut sampled = Vec::new();
        // A slow presentation crosses a short emission window, then the
        // following frame finishes the remaining work at the same target.
        for (target, expected) in [(234, 234), (246, 242), (246, 246)] {
            let count = steps_due(tick, target, true);
            sampled.extend(tick..tick + u64::from(count));
            tick += u64::from(count);
            assert_eq!(tick, expected);
        }
        assert_eq!(sampled, (228..246).collect::<Vec<_>>());
        assert_eq!(steps_due(246, 246, true), 0);
        assert_eq!(steps_due(0, 480, false), 2);
    }

    #[test]
    fn moving_fire_rebinds_on_edits_and_only_warms_stationary_sources() {
        let mut asset = ops::ParticlePreset::Fountain.build("moving");
        let i = ops::add_system(&mut asset, ops::SystemTemplate::FireSimulation).unwrap();
        let path = ops::add_scene_path(&mut asset, false).unwrap();
        let object = &mut asset.systems[i].fire_mut().unwrap().objects[0];
        object.kind = FireObjectKind::Emitter(FireEmitter {
            shape: FireShape::Sphere,
            radius: 0.3,
            ..Default::default()
        });
        object.motion = Some(FirePathMotion {
            progress: Vec::new(),
            path: asset.paths[path].id.clone(),
            window: [0, 20],
            end_scale: 0.5,
            initial_trail: None,
        });
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        preview.set_warmup(i, 2);
        let mut clock = PlaybackGroup::new(f64::from(asset.duration_ticks) / 120.).unwrap();
        clock.seek(5. / 60.).unwrap();
        assert_eq!(preview.warmup_label(i), Some(WARMUP[0].1));
        let layer = &mut preview.layers[0];
        assert_eq!(layer.target(&clock), 5);
        assert!(!layer.restart);
        let frame = asset
            .compile()
            .unwrap()
            .evaluate(
                cell_3d::runtime::TimeSample::from_ticks(10., 0).unwrap(),
                &EffectInstance::default(),
            )
            .unwrap();
        assert_eq!(frame.fire[0].path_sampler, layer.sampler);
        layer.tick = layer.target(&clock);
        layer.reconfigure_sources().unwrap();
        let mid = layer.scene.emitter_preview(1).unwrap();
        assert!(mid.options.active);
        for active in [false, true] {
            preview.toggle_fire_ignition(i).unwrap();
            let source = preview.layers[0].scene.emitter_preview(1).unwrap();
            assert_eq!(source.options.active, active);
            assert_eq!(source.position, mid.position);
            assert_eq!(source.options.radius, mid.options.radius);
        }
        let FireObjectKind::Emitter(emitter) =
            &mut asset.systems[i].fire_mut().unwrap().objects[0].kind
        else {
            unreachable!()
        };
        emitter.emission.heat = 5.;
        preview.update(&asset).unwrap();
        let layer = &preview.layers[0];
        assert_eq!(layer.tick, 5);
        let updated = layer.scene.emitter_preview(1).unwrap();
        assert_eq!(updated.options.emission.heat, 5.);
        assert_eq!(updated.position, mid.position);
        asset.paths[path].transform.translation[0] += 0.5;
        preview.update(&asset).unwrap();
        assert_eq!(preview.layers[0].tick, 0);
        asset.systems[i]
            .fire_mut()
            .unwrap()
            .objects
            .push(FireObject::new(
                LocalId::new("fixed").unwrap(),
                "固定源",
                FireObjectKind::Emitter(FireEmitter::default()),
            ));
        preview.update(&asset).unwrap();
        preview.set_warmup(i, 2);
        let layer = &mut preview.layers[0];
        assert_eq!(layer.target(&clock), 65);
        for (tick, active) in [(60, false), (61, true), (71, false)] {
            layer.tick = tick;
            layer.reconfigure_sources().unwrap();
            assert_eq!(
                layer.scene.emitter_preview(1).unwrap().options.active,
                active
            );
            assert!(layer.scene.emitter_preview(2).unwrap().options.active);
        }
    }

    #[test]
    fn continuous_fire_crosses_wraps_but_seek_and_late_start_are_phase_local() {
        let asset = crate::effect_preview::tests::mixed_effect();
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        let layer = &mut preview.layers[0];
        let mut clock = PlaybackGroup::new(2.).unwrap();
        clock.playing = true;
        clock.advance(119. / 60.).unwrap();
        (layer.tick, layer.run) = layer.playback(&clock);
        assert_eq!(layer.tick, 119);
        clock.advance(1. / 60.).unwrap();
        assert_eq!(layer.target(&clock), 120);
        clock.advance(360.25).unwrap();
        assert_eq!(layer.target(&clock), 21735);
        assert_eq!(preview.layers[1].target(&clock), 15);
        clock.seek(0.5).unwrap();
        assert_eq!(preview.layers[0].target(&clock), 30);
        clock.step_frame(false);
        assert_eq!(preview.layers[0].target(&clock), 29);
        clock.reset();
        assert_eq!(preview.layers[0].target(&clock), 0);
    }

    #[test]
    fn independent_force_matches_player_and_rebinds_live_fields_by_system() {
        let mut asset = crate::effect_preview::tests::mixed_effect();
        let target = |index: usize| ForceEmitter::Fire {
            system: asset.systems[index].id.clone(),
            object: asset.systems[index].fire().unwrap().objects[0].id.clone(),
        };
        let left = target(1);
        let right = target(2);
        asset.force_fields.push(EffectForce {
            object: FireObject::new(
                LocalId::new("wind").unwrap(),
                "风",
                FireObjectKind::Force(FireForce::default()),
            ),
            emitters: vec![left],
        });
        let mut preview = FireEffectPreview::default();
        let check =
            |preview: &mut FireEffectPreview, asset: &EffectAsset, active: Option<usize>| {
                preview.update(asset).unwrap();
                let frame = asset
                    .compile()
                    .unwrap()
                    .evaluate(
                        cell_3d::runtime::TimeSample::from_ticks(0., 0).unwrap(),
                        &EffectInstance::default(),
                    )
                    .unwrap();
                assert_eq!(preview.layers.len(), 2);
                for (i, layer) in preview.layers.iter().enumerate() {
                    let draw = frame
                        .fire
                        .iter()
                        .find(|draw| draw.system == layer.id)
                        .unwrap();
                    assert_eq!(&layer.settings, draw.definition.as_ref());
                    if active == Some(i) {
                        assert_eq!(layer.scene.force_targets(2), Some([1].as_slice()));
                    } else {
                        assert!(layer.scene.force(2).is_none());
                    }
                }
            };
        check(&mut preview, &asset, Some(0));
        preview.layers[0].tick = 4;
        preview.layers[1].tick = 4;
        asset.force_fields[0].emitters = vec![right];
        check(&mut preview, &asset, Some(1));
        preview.toggle_fire_ignition(2).unwrap();
        assert_eq!(
            preview.layers[1].scene.force_targets(2),
            Some([1].as_slice())
        );
        asset.force_fields[0].object.enabled = false;
        check(&mut preview, &asset, None);
        asset.force_fields[0].object.enabled = true;
        asset.force_fields[0].emitters.clear();
        check(&mut preview, &asset, None);
        assert!(
            asset
                .systems
                .iter()
                .filter_map(EffectSystem::fire)
                .all(|sim| sim.objects.len() == 1)
        );
    }

    #[test]
    fn late_start_quantizes_after_subtracting_a_half_step_cycle_origin() {
        let mut clock = PlaybackGroup::new(15. / 120.).unwrap();
        clock.playing = true;
        clock.advance(16. / 120.).unwrap(); // cycle 1, phase 1 tick
        clock.speed = 0.5;
        let asset = crate::effect_preview::tests::mixed_effect();
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        let layer = &mut preview.layers[0];
        let (tick, run) = layer.playback(&clock);
        layer.run = run;
        assert_eq!(tick, 0);
        for local_tick in 2..=31 {
            clock.advance(FIXED_DT).unwrap();
            assert_eq!(layer.target(&clock), local_tick / 2);
        }
    }

    #[test]
    fn soundtrack_waits_only_for_visible_supported_fields() {
        let mut preview = FireEffectPreview::default();
        assert!(preview.ready_for_audio());
        preview
            .update(&crate::effect_preview::tests::mixed_effect())
            .unwrap();
        assert!(!preview.ready_for_audio());
        preview.unsupported = true;
        assert!(preview.ready_for_audio());
        preview.unsupported = false;
        for layer in &mut preview.layers {
            layer.visible = false;
        }
        assert!(preview.ready_for_audio());
    }

    #[test]
    fn only_visible_luminous_systems_enable_reference_lighting() {
        let mut asset = crate::effect_preview::tests::mixed_effect();
        for system in &mut asset.systems {
            if let Some(fire) = system.fire_mut() {
                fire.lighting.illuminate_scene = false;
            }
        }
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        assert!(!preview.lights_references());
        let light = &mut asset.systems[1].fire_mut().unwrap().lighting;
        light.illuminate_scene = true;
        light.intensity = 1.;
        preview.update(&asset).unwrap();
        assert!(preview.lights_references());
        // A live transition can override lighting without editing the asset.
        let mut options = preview.layers[0].scene.options();
        options.lighting.intensity = 0.;
        preview.layers[0].scene.configure(options).unwrap();
        assert!(!preview.lights_references());
        options.lighting.intensity = 1.;
        preview.layers[0].scene.configure(options).unwrap();
        assert!(preview.lights_references());
        preview.layers[0].visible = false;
        assert!(!preview.lights_references());
        preview.layers[0].visible = true;
        asset.systems[1].fire_mut().unwrap().lighting.intensity = 0.;
        preview.update(&asset).unwrap();
        assert!(!preview.lights_references());
    }

    #[test]
    fn burst_only_fire_repeats_and_prewarm_never_publishes_a_partial_field() {
        let mut asset = crate::effect_preview::tests::mixed_effect();
        fire_object_ops::set_burst_mode(asset.systems[1].fire_mut().unwrap(), 0, true).unwrap();
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        let mut clock = PlaybackGroup::new(2.).unwrap();
        clock.playing = true;
        let layer = &mut preview.layers[0];
        (layer.tick, layer.run) = layer.playback(&clock);
        clock.advance(2.25).unwrap();
        assert_eq!(layer.target(&clock), 15);
        layer.caught_up = true;
        preview.set_warmup(1, 1);
        let layer = &mut preview.layers[0];
        assert!(
            !layer.publishable(),
            "the previous field is no longer current"
        );
        layer.restart = false;
        for step in 0..=45 {
            layer.tick = step;
            layer.caught_up = layer.tick == layer.target(&clock);
            assert_eq!(layer.publishable(), step == 45);
        }
    }

    #[test]
    fn quality_and_warmup_follow_the_system_through_reorder_and_loop() {
        let mut asset = crate::effect_preview::tests::mixed_effect();
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        preview.set_warmup(1, 2);
        preview.set_debug(1, 6);
        asset.systems.swap(1, 2);
        preview.update(&asset).unwrap();
        let layer = &mut preview.layers[1];
        assert_eq!(layer.index, 2);
        assert_eq!(
            DEBUG_FIELDS[layer.view.debug_index].0,
            DebugField::SmokeShadow
        );
        let mut clock = PlaybackGroup::new(2.).unwrap();
        clock.playing = true;
        clock.advance(2.25).unwrap();
        assert_eq!(layer.target(&clock), 75);
        layer.tick = 75;
        layer.restart = false;
        let original = options(&layer.settings);
        for (quality, cap) in [
            (QualityProfile::Balanced, 128),
            (QualityProfile::Low, 64),
            (QualityProfile::High, 1024),
        ] {
            layer.apply_quality(quality).unwrap();
            assert_eq!(
                layer.scene.options().rendering.ray_steps,
                cap.min(original.rendering.ray_steps)
            );
            assert_eq!(layer.tick, 75);
            assert!(!layer.restart);
        }
        assert_eq!(layer.scene.options(), original);
        preview.restart_playback();
        clock.reset();
        assert!(preview.layers[1].restart);
        assert_eq!(preview.layers[1].target(&clock), 60);
        assert_eq!(preview.layers[0].target(&clock), 0);
    }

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

    #[test]
    fn collider_groups_share_view_controls_but_reuse_only_matching_emitter_fields() {
        let mut asset = ops::ParticlePreset::Fountain.build("独立碰撞预览");
        let index = ops::add_system(&mut asset, ops::SystemTemplate::FireSimulation).unwrap();
        let collider = ops::add_collider(&mut asset, ops::ColliderPrimitive::Sphere).unwrap();
        let system = &mut asset.systems[index];
        let id = system.id.clone();
        let fire = system.fire_mut().unwrap();
        let mut second = fire.objects[0].clone();
        second.id = LocalId::new("second_emitter").unwrap();
        second.name = "另一个发射器".to_string();
        let target = ForceEmitter::Fire {
            system: id,
            object: second.id.clone(),
        };
        fire.objects.push(second);
        let mut preview = FireEffectPreview::default();
        preview.update(&asset).unwrap();
        assert_eq!(preview.layers.len(), 1);
        preview.set_warmup(index, 1);
        preview.set_debug(index, 2);
        preview.toggle_fire_bricks(index);
        preview.toggle_fire_ignition(index).unwrap();
        asset
            .set_collider_selected(collider, target.clone(), true)
            .unwrap();
        preview.update(&asset).unwrap();
        assert_eq!(preview.layers.len(), 2);
        assert!(preview.status().contains("1 个烟火模拟"));
        for layer in &preview.layers {
            assert!(layer.view.bricks && layer.view.extinguished);
            assert_eq!((layer.view.warmup, layer.view.debug_index), (1, 2));
        }
        preview.toggle_fire_bricks(index);
        preview.toggle_fire_ignition(index).unwrap();
        preview.set_debug(index, 3);
        preview.cycle_fire_debug(index);
        preview.set_warmup(index, 2);
        for layer in &mut preview.layers {
            assert!(!layer.view.bricks && !layer.view.extinguished);
            assert_eq!((layer.view.warmup, layer.view.debug_index), (2, 4));
            assert!(layer.restart);
            layer.tick = if layer
                .settings
                .objects
                .iter()
                .any(|o| matches!(&o.kind, FireObjectKind::Collider(_)))
            {
                12
            } else {
                5
            };
        }
        preview.layers.reverse();
        preview.update(&asset).unwrap();
        let mut ticks = Vec::new();
        for layer in &preview.layers {
            ticks.push(layer.tick);
            assert_eq!(
                layer.tick == 12,
                layer
                    .settings
                    .objects
                    .iter()
                    .any(|o| matches!(&o.kind, FireObjectKind::Collider(_)))
            );
        }
        ticks.sort_unstable();
        assert_eq!(ticks, vec![5, 12]);
        asset
            .set_collider_selected(collider, target, false)
            .unwrap();
        preview.update(&asset).unwrap();
        assert_eq!(preview.layers.len(), 1);
        assert_eq!(preview.layers[0].tick, 0);
        assert_eq!(preview.layers[0].view.warmup, 2);
    }
}
