//! 稀疏烟火的 GPU 预览，场景、相机和呈现时钟由调用方持有。

use anyhow::{Context, Result, ensure};
use cell_fire::{
    engine::{
        pool_layout::{PoolLayout, PoolLimits},
        sparse_fluid::SparseFluid,
    },
    library::{
        fire_simulation::{FIXED_DT, FireSimulation, SimulationStats},
        options::SimulationGrid,
        scene_lights::ScenePointLight,
        scene_volume_renderer::SceneVolumeRenderer,
    },
};

pub use cell_fire::library::scene_volume_renderer::VolumeView;

pub const OPTIONAL_FEATURES: wgpu::Features =
    wgpu::Features::SHADER_F16.union(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);

#[derive(Clone, Copy, Debug)]
pub struct FirePreviewLimits {
    pub initial_brick_slots: u32,
    pub tile_capacity: u32,
}

impl FirePreviewLimits {
    pub const DEFAULT: Self = Self {
        initial_brick_slots: 512,
        tile_capacity: 128,
    };
}

impl Default for FirePreviewLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 同一个预览只保存运行中的 GPU 体积与合成资源。
pub struct FirePreview {
    device: wgpu::Device,
    queue: wgpu::Queue,
    limits: FirePreviewLimits,
    solver: Option<SparseFluid>,
    volume: SceneVolumeRenderer,
    format: wgpu::TextureFormat,
    material: Option<&'static str>,
    encoded_unconfirmed: bool,
}

impl FirePreview {
    pub fn supported(device: &wgpu::Device) -> bool {
        device.features().contains(OPTIONAL_FEATURES)
            && device.limits().max_storage_buffers_per_shader_stage >= 8
            && device.limits().max_storage_textures_per_shader_stage >= 4
    }

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        limits: FirePreviewLimits,
    ) -> Result<Self> {
        ensure!(Self::supported(device), "设备缺少稀疏烟火预览所需能力");
        ensure!(
            limits.initial_brick_slots > 0
                && (1..=device.limits().max_texture_dimension_2d.min(4096))
                    .contains(&limits.tile_capacity),
            "稀疏烟火预览容量无效"
        );
        validate_format(device, format)?;
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            limits,
            solver: None,
            volume: SceneVolumeRenderer::new(device, queue, format)?,
            format,
            material: None,
            encoded_unconfirmed: false,
        })
    }

    /// 改用调用方的合成格式和可选体积材质，保留已模拟的烟火场。
    pub fn set_volume_material(
        &mut self,
        format: wgpu::TextureFormat,
        material: Option<&'static str>,
    ) -> Result<()> {
        if (self.format, self.material) != (format, material) {
            validate_format(&self.device, format)?;
            let volume =
                SceneVolumeRenderer::with_material(&self.device, &self.queue, format, material)?;
            self.volume = volume;
            self.format = format;
            self.material = material;
            self.encoded_unconfirmed = false;
        }
        Ok(())
    }

    pub fn is_prepared(&self) -> bool {
        self.solver.is_some()
    }

    /// 使设备上的布局与场景网格一致。初始化或换网格会提交一次旋度噪声生成，
    /// 宿主应在确认主帧提交后调用，随后共享编码回调可以直接调用 `encode`。
    pub fn prepare(&mut self, scene: &FireSimulation) -> Result<()> {
        if self
            .solver
            .as_ref()
            .is_none_or(|solver| solver.grid() != scene.grid())
        {
            self.solver = Some(self.create_solver(scene.grid(), scene.options().grid.max_voxels)?);
            self.volume.reset();
        }
        Ok(())
    }

    /// 候选求解器初始化成功后一起切换网格和 GPU 体积。
    pub fn reconfigure_grid(
        &mut self,
        scene: &mut FireSimulation,
        grid: SimulationGrid,
    ) -> Result<()> {
        if grid != scene.grid() {
            let solver = self.create_solver(grid, scene.options().grid.max_voxels)?;
            scene.replace_grid(grid)?;
            self.volume.reset();
            self.solver = Some(solver);
        }
        Ok(())
    }

    /// 将体积合成追加到宿主的线性颜色目标。每次调用按目标尺寸复用内部切片。
    /// 宿主自行提交编码器，并在成功后调用 `submitted`。
    pub fn encode(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        view: &VolumeView<'_>,
    ) -> Result<()> {
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        ensure!(
            solver.grid() == scene.grid(),
            "稀疏烟火预览网格与场景不匹配"
        );
        validate_targets(self.format, view)?;
        if self.encoded_unconfirmed {
            // 上次编码器被宿主放弃时，重新生成依赖真实提交的光照缓存。
            self.volume.invalidate();
        }
        self.encoded_unconfirmed = true;
        scene.encode_volume(&self.queue, encoder, solver, &mut self.volume, view)
    }

    pub fn submitted(&mut self) {
        if self.encoded_unconfirmed {
            self.volume.submitted();
            self.encoded_unconfirmed = false;
        }
    }

    pub fn point_lights(&self, eye: [f32; 3], clustered: bool) -> Vec<ScenePointLight> {
        self.volume.lights().point_lights(eye, clustered)
    }

    /// 主帧提交后由宿主显式调用。引擎按队列顺序提交点光源采样和异步回读。
    pub fn update_lighting(&mut self, scene: &mut FireSimulation) -> Result<bool> {
        self.prepare(scene)?;
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        scene.update_lighting(&self.queue, solver, &mut self.volume)
    }

    /// 主帧提交后由宿主显式推进固定步，引擎提交求解命令。
    pub fn step(&mut self, scene: &mut FireSimulation) -> Result<bool> {
        self.step_with(scene, |scene, solver| scene.update(FIXED_DT, solver))
    }

    pub fn step_with<T>(
        &mut self,
        scene: &mut FireSimulation,
        step: impl FnOnce(&mut FireSimulation, &mut SparseFluid) -> Result<T>,
    ) -> Result<T> {
        self.prepare(scene)?;
        step(scene, self.solver.as_mut().context("稀疏烟火预览尚未准备")?)
    }

    /// 在切换场景或播放重启时清空 GPU 体积并归零模拟时钟。
    pub fn reset(&mut self, scene: &mut FireSimulation) -> Result<()> {
        self.prepare(scene)?;
        let solver = self.solver.as_mut().context("稀疏烟火预览尚未准备")?;
        scene.reset(solver, &mut self.volume)
    }

    pub fn stats(&self, scene: &FireSimulation) -> Option<SimulationStats> {
        self.solver
            .as_ref()
            .map(|solver| scene.stats(solver, &self.volume))
    }

    fn create_solver(&self, grid: SimulationGrid, max_voxels: u32) -> Result<SparseFluid> {
        let grid = grid.validate()?;
        let layout = PoolLayout::new(
            grid.brick_size,
            grid.velocity_divisor,
            PoolLimits::from(&self.device.limits()),
        )
        .context("设备无法容纳稀疏砖块池")?;
        let cells_per_brick = (grid.brick_size as u32).pow(3);
        let slots =
            u64::from((max_voxels / cells_per_brick).clamp(1, self.limits.initial_brick_slots))
                .min(layout.max_voxels() / u64::from(cells_per_brick)) as u32;
        SparseFluid::new(
            &self.device,
            &self.queue,
            grid,
            slots,
            self.limits.tile_capacity,
        )
    }
}

fn validate_format(device: &wgpu::Device, format: wgpu::TextureFormat) -> Result<()> {
    let features = format.guaranteed_format_features(device.features());
    ensure!(
        features
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
            && features
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::BLENDABLE),
        "稀疏烟火预览要求可混合的颜色目标"
    );
    Ok(())
}

fn validate_targets(format: wgpu::TextureFormat, view: &VolumeView<'_>) -> Result<()> {
    use wgpu::{TextureFormat, TextureUsages};

    let color = view.color.texture();
    let depth = view.depth.texture();
    ensure!(
        color.format() == format
            && color.usage().contains(TextureUsages::RENDER_ATTACHMENT)
            && depth.format() == TextureFormat::Depth32Float
            && depth.usage().contains(TextureUsages::TEXTURE_BINDING),
        "稀疏烟火预览的颜色或深度目标不兼容"
    );
    ensure!(
        !view.size.contains(&0)
            && [color, depth].into_iter().all(|texture| {
                texture.sample_count() == 1 && [texture.width(), texture.height()] == view.size
            }),
        "稀疏烟火预览要求同尺寸的单采样目标"
    );
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "fire_preview_gpu_tests.rs"]
mod gpu_tests;
