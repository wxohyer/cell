//! Effect 文档的实时烟火投影。GPU 场和播放时钟是可丢弃的视图状态。

use cell_3d::{
    effects::{FireDefinition, FireEmitterShape},
    projection::WorldBounds,
};
use cell_fire::{
    engine::pool_layout::{BrickSize, GridDivisor},
    library::{
        fire_simulation::FireSimulation,
        handles::{EmitterShape, RigidTransform},
        options::{Emission, EmitterOptions, SimulationGrid, SimulationOptions},
    },
};
use math::core::{Mat4, Vec3, Vec4};
use render::{
    fire_preview::{FirePreview, FirePreviewLimits, VolumeView},
    three_d::StaticCamera,
};
use std::{sync::Arc, time::Duration};
use web_time::Instant;

const STEP: Duration = Duration::from_nanos(16_666_667);
pub(super) const MAX_SIZE: [f32; 2] = [600., 430.];

pub(super) struct FireEffectPreview {
    settings: FireDefinition,
    scene: FireSimulation,
    gpu: Option<(Arc<wgpu::Device>, FirePreview)>,
    last_present: Option<Instant>,
    accrued: Duration,
    encoded: bool,
    reset: bool,
    single_step: bool,
    pub(super) playing: bool,
    tick: u64,
    sample: Option<(Instant, u64, u32)>,
    metrics: Option<(f64, f64)>,
}

impl FireEffectPreview {
    pub(super) fn new(settings: &FireDefinition, seed: u32) -> Result<Self, String> {
        let grid = SimulationGrid {
            voxel_size: settings.grid.voxel_size,
            brick_size: BrickSize::Eight,
            velocity_divisor: GridDivisor::Half,
            seed,
            ..Default::default()
        };
        let mut options = SimulationOptions::default();
        options.grid.max_voxels = settings.grid.max_voxels;
        options.motion.buoyancy = settings.buoyancy;
        options.flame.brightness = settings.flame_brightness;
        let mut scene = FireSimulation::new(grid, options).map_err(|error| error.to_string())?;
        let emitter = &settings.emitter;
        let transform = RigidTransform::translation(emitter.position).map_err(|e| e.to_string())?;
        let id = scene
            .add_emitter(
                EmitterOptions {
                    radius: emitter.radius,
                    active: true,
                    emission: Emission {
                        flame: emitter.flame,
                        heat: emitter.heat,
                        smoke: emitter.smoke,
                        fuel: 0.,
                    },
                    velocity: None,
                },
                transform,
            )
            .map_err(|e| e.to_string())?;
        if emitter.shape == FireEmitterShape::Disk {
            let mut preview = scene.emitter_preview(id).ok_or("发射器未就绪")?;
            preview.shape = EmitterShape::Disk;
            scene
                .configure_emitter_preview(id, preview)
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            settings: settings.clone(),
            scene,
            gpu: None,
            last_present: None,
            accrued: Duration::ZERO,
            encoded: false,
            reset: false,
            single_step: false,
            playing: true,
            tick: 0,
            sample: None,
            metrics: None,
        })
    }

    pub(super) fn update(&mut self, settings: &FireDefinition, seed: u32) -> Result<(), String> {
        if settings == &self.settings && seed == self.scene.grid().seed {
            return Ok(());
        }
        if self.settings.grid != settings.grid
            || self.settings.emitter != settings.emitter
            || self.scene.grid().seed != seed
        {
            let mut replacement = Self::new(settings, seed)?;
            replacement.playing = self.playing;
            *self = replacement;
            return Ok(());
        }
        // 拖动只替换数值，复用当前流体、场纹理和 GPU 管线。
        let mut options = self.scene.options();
        options.motion.buoyancy = settings.buoyancy;
        options.flame.brightness = settings.flame_brightness;
        self.scene.configure(options).map_err(|e| e.to_string())?;
        self.settings = settings.clone();
        Ok(())
    }

    pub(super) fn bounds(settings: &FireDefinition) -> WorldBounds {
        let position = settings.emitter.position.map(f64::from);
        let radius = f64::from(settings.emitter.radius).max(0.25);
        WorldBounds {
            min: [
                position[0] - 2. * radius,
                position[1].min(0.),
                position[2] - 2. * radius,
            ],
            max: [
                position[0] + 2. * radius,
                position[1] + 5. * radius,
                position[2] + 2. * radius,
            ],
        }
    }

    pub(super) fn prepare(
        &mut self,
        context: &render::core::context::RenderContext<'_>,
    ) -> Result<(), String> {
        let device = context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|(current, _)| !Arc::ptr_eq(current, &device))
        {
            if !FirePreview::supported(&device) {
                return Err("当前 GPU 缺少实时烟火所需的存储纹理和着色器特性".into());
            }
            let preview = FirePreview::new(
                &device,
                context.queue(),
                wgpu::TextureFormat::Rgba16Float,
                FirePreviewLimits::default(),
            )
            .map_err(|e| e.to_string())?;
            self.gpu = Some((device, preview));
        }
        Ok(())
    }

    pub(super) fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        size: [u32; 2],
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Result<(), String> {
        let [a, b, c, d] = camera.view_projection.map(Vec4::from);
        let relative = Mat4::from_cols(a, b, c, d)
            .inverse()
            .ok_or("烟火视口相机矩阵不可逆")?;
        let [x, y, z] = camera.origin.map(|value| value as f32);
        let inverse = Mat4::translation(Vec3::new(x, y, z)).mul_mat4(&relative);
        let gpu = &mut self.gpu.as_mut().ok_or("烟火 GPU 尚未就绪")?.1;
        if !self.reset && gpu.is_prepared() {
            gpu.encode(
                &self.scene,
                encoder,
                &VolumeView {
                    inverse_view_projection: inverse.to_cols_array_2d(),
                    size,
                    color,
                    depth,
                    sunlight: [0.39036, 0.78072, 0.48795, 2.],
                    sunlight_color: [1.; 4],
                    ambient: [0.1, 0.1, 0.1, 0.15],
                    material_params: [0.; 4],
                },
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub(super) fn mark_encoded(&mut self, encoded: bool) {
        self.encoded = encoded;
    }

    pub(super) fn presented(&mut self, now: Instant, foreground: bool) -> Result<bool, String> {
        if !std::mem::take(&mut self.encoded) {
            return Ok(false);
        }
        let Some((_, gpu)) = self.gpu.as_mut() else {
            return Ok(false);
        };
        gpu.submitted();
        gpu.prepare(&self.scene).map_err(|e| e.to_string())?;
        let elapsed = self
            .last_present
            .replace(now)
            .map_or(Duration::ZERO, |last| now - last);
        if self.reset {
            gpu.reset(&mut self.scene).map_err(|e| e.to_string())?;
            self.reset = false;
            self.tick = 0;
            self.reset_clock();
            return Ok(true);
        }
        if self.playing {
            self.accrued = (self.accrued + elapsed.min(STEP * 2)).min(STEP * 2);
        }
        let single_step = self.single_step;
        if self.accrued >= STEP || single_step {
            gpu.step(&mut self.scene).map_err(|e| e.to_string())?;
            self.tick += 1;
            self.single_step = false;
            self.accrued = self.accrued.saturating_sub(STEP);
        }
        if !self.playing || !foreground {
            self.sample = None;
            return Ok(self.metrics.take().is_some() || single_step);
        }
        let Some((start, initial_tick, frames)) = &mut self.sample else {
            self.sample = Some((now, self.tick, 0));
            return Ok(false);
        };
        let seconds = (now - *start).as_secs_f64();
        if seconds < 1. {
            *frames += 1;
            return Ok(false);
        }
        self.metrics = Some((
            f64::from(*frames + 1) / seconds,
            (self.tick - *initial_tick) as f64 / seconds,
        ));
        self.sample = Some((now, self.tick, 0));
        Ok(true)
    }

    pub(super) fn reset_clock(&mut self) {
        self.last_present = None;
        self.accrued = Duration::ZERO;
        self.sample = None;
        self.metrics = None;
    }

    pub(super) fn suspend(&mut self) {
        self.encoded = false;
        self.reset_clock();
    }

    pub(super) fn stop(&mut self) {
        self.playing = false;
        self.single_step = false;
        self.reset = true;
    }

    pub(super) fn single_step(&mut self) {
        self.playing = false;
        self.single_step = true;
        self.reset_clock();
    }

    pub(super) fn needs_present(&self) -> bool {
        self.reset || self.single_step
    }

    pub(super) fn status(&self) -> String {
        let state = if self.playing { "播放中" } else { "暂停" };
        self.metrics.map_or_else(
            || format!("{state} · 第 {} 步", self.tick),
            |(fps, steps)| {
                format!(
                    "{state} · 第 {} 步 · {fps:.1} FPS · {steps:.1} 步/秒",
                    self.tick
                )
            },
        )
    }
}
