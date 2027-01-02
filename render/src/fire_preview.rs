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
        scene_volume_renderer::{SceneVolumeRenderer, joint::JointMedium},
    },
};
use math::core::{Affine3d, Mat4, Vec4};

use crate::three_d::StaticCamera;
pub use cell_fire::library::scene_volume_renderer::VolumeView;

/// 稀疏烟火求解与渲染的最低必需特性（WebGPU 与原生均支持）。
pub const REQUIRED_FEATURES: wgpu::Features = wgpu::Features::SHADER_F16;

/// 优先请求的可选特性：原生适配器额外启用窄半精度存储纹理以节省显存，WebGPU 缺少时自动回退到 `Rgba16Float`。
pub const OPTIONAL_FEATURES: wgpu::Features =
    REQUIRED_FEATURES.union(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);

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

/// 仅用于同一预览的回退。整个求解器连同待发事件一起移动，不回读体素。
pub struct FireCheckpoint {
    device: wgpu::Device,
    solver: SparseFluid,
    scene: FireSimulation,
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
    lighting_prepared: bool,
}

impl FirePreview {
    pub fn supported(device: &wgpu::Device) -> bool {
        device.features().contains(REQUIRED_FEATURES)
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
            volume: create_volume(device, queue, format, None)?,
            format,
            material: None,
            encoded_unconfirmed: false,
            lighting_prepared: false,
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
            let volume = create_volume(&self.device, &self.queue, format, material)?;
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

    pub(crate) fn prepare_optics(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        draw: &cell_3d::effects::FireDraw,
        optics: crate::three_d::FireOptics,
    ) -> Result<Option<cell_fire::library::scene_volume_renderer::HeatSource>> {
        use cell_fire::library::fire_simulation::SimulationBackend;
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        self.volume
            .set_flow_detail(solver.velocity(), optics.smoke_detail);
        if optics.heat_strength == 0. {
            return Ok(None);
        }
        let (inverse, sunlight) = scene_projection(camera, draw.local_to_world)?;
        self.encoded_unconfirmed = true;
        self.lighting_prepared = true;
        self.volume.prepare_heat(
            &self.queue,
            encoder,
            &solver.render_source(),
            scene.grid(),
            scene.options(),
            sunlight,
            inverse,
            draw.tint[3].clamp(0., 1.) * optics.heat_strength,
        )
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
        self.encode_tinted(scene, encoder, view, [1.; 4])
    }

    /// 将局部烟火场投影到 Scene / Prefab 的线性 HDR 目标，使用宿主不透明深度。
    /// 锚点矩阵按列存储，RGB 已乘实例强度，alpha 控制整个体积的淡入淡出。
    /// 同一实例在一次提交中只能编码一个视图。
    #[allow(clippy::too_many_arguments)]
    pub fn encode_transformed(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        local_to_world: [[f64; 4]; 4],
        tint: [f32; 4],
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) -> Result<()> {
        self.encode_transformed_with_ray_limit(
            scene,
            encoder,
            camera,
            local_to_world,
            tint,
            color,
            depth,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_transformed_with_ray_limit(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        local_to_world: [[f64; 4]; 4],
        tint: [f32; 4],
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        ray_step_limit: Option<u32>,
    ) -> Result<()> {
        let (view, tint) = self.transformed_view(camera, local_to_world, tint, color, depth)?;
        self.volume.set_camera_ray_step_limit(ray_step_limit);
        let result = self.encode_tinted(scene, encoder, &view, tint);
        self.volume.set_camera_ray_step_limit(None);
        result
    }

    fn transformed_view<'a>(
        &self,
        camera: StaticCamera,
        local_to_world: [[f64; 4]; 4],
        mut tint: [f32; 4],
        color: &'a wgpu::TextureView,
        depth: &'a wgpu::TextureView,
    ) -> Result<(VolumeView<'a>, [f32; 4])> {
        ensure!(
            self.format == wgpu::TextureFormat::Rgba16Float,
            "场景烟火要求线性 HDR 目标"
        );
        ensure!(
            tint.iter().all(|v| v.is_finite() && *v >= 0.),
            "烟火实例颜色无效"
        );
        tint[3] = tint[3].min(1.);
        let (inverse_view_projection, sunlight) = scene_projection(camera, local_to_world)?;
        let view = VolumeView {
            inverse_view_projection,
            size: [color.texture().width(), color.texture().height()],
            color,
            depth,
            sunlight,
            sunlight_color: [0.; 4],
            ambient: [0.1, 0.1, 0.1, 0.15],
            material_params: [0.; 4],
        };
        Ok((view, tint))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_joint_transformed(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        local_to_world: [[f64; 4]; 4],
        tint: [f32; 4],
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        ray_step_limit: Option<u32>,
    ) -> Result<Option<JointMedium>> {
        let (view, tint) = self.transformed_view(camera, local_to_world, tint, color, depth)?;
        let mut matrix = scene_to_local(camera, local_to_world)?
            .columns()
            .map(|[x, y, z]| [x as f32, y as f32, z as f32, 0.]);
        matrix[3][3] = 1.;
        self.begin_volume(scene, &view)?;
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        self.volume.prepare_joint(
            &self.queue,
            encoder,
            scene,
            solver,
            &view,
            matrix,
            tint,
            ray_step_limit,
        )
    }

    pub(crate) fn scattering_target(
        &mut self,
        transport: &cell_fire::engine::scattering::transport::SmokeTransport,
    ) -> cell_fire::engine::scattering::ScatteringTarget {
        // Discard pending scene lighting if the host abandons this encoder.
        self.encoded_unconfirmed = true;
        self.lighting_prepared = true;
        self.volume.transport_target(transport)
    }

    /// A host can abandon the encoder after preparing lights but before the
    /// overlay. A subsequent unlit frame must not inherit that preparation.
    pub(crate) fn set_scene_orders(&mut self, orders: u32) {
        self.volume.set_scene_orders(orders);
    }

    pub(crate) fn begin_scene_frame(&mut self) {
        if self.encoded_unconfirmed {
            self.volume.invalidate();
            self.encoded_unconfirmed = false;
        }
        self.lighting_prepared = false;
    }

    /// Prepare the emission reduction before drawing opaque geometry. The
    /// volume pass reuses these same lighting tiles in this command encoder.
    pub(crate) fn encode_scene_lighting(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        camera: StaticCamera,
        local_to_world: [[f64; 4]; 4],
        smoke_slot: Option<u32>,
    ) -> Result<cell_fire::library::scene_volume_renderer::SceneLighting> {
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        ensure!(
            solver.grid() == scene.grid(),
            "稀疏烟火预览网格与场景不匹配"
        );
        let (_, sunlight) = scene_projection(camera, local_to_world)?;
        self.encoded_unconfirmed = true;
        self.lighting_prepared = true;
        scene.encode_scene_lighting(
            &self.queue,
            encoder,
            solver,
            &mut self.volume,
            sunlight,
            smoke_slot,
        )
    }

    fn encode_tinted(
        &mut self,
        scene: &FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        view: &VolumeView<'_>,
        tint: [f32; 4],
    ) -> Result<()> {
        self.begin_volume(scene, view)?;
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        self.volume.set_instance_tint(tint);
        scene.encode_volume(&self.queue, encoder, solver, &mut self.volume, view)
    }

    fn begin_volume(&mut self, scene: &FireSimulation, view: &VolumeView<'_>) -> Result<()> {
        let solver = self.solver.as_ref().context("稀疏烟火预览尚未准备")?;
        ensure!(
            solver.grid() == scene.grid(),
            "稀疏烟火预览网格与场景不匹配"
        );
        validate_targets(self.format, view)?;
        let prepared = std::mem::take(&mut self.lighting_prepared);
        if self.encoded_unconfirmed && !prepared {
            // 上次编码器被宿主放弃时，重新生成依赖真实提交的光照缓存。
            self.volume.invalidate();
        }
        self.encoded_unconfirmed = true;
        Ok(())
    }

    pub fn submitted(&mut self) {
        if self.encoded_unconfirmed {
            self.lighting_prepared = false;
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

    /// 一次性写入历史拖尾初场并执行短松弛，实现开场即见长拖尾。
    pub fn seed_trail(
        &mut self,
        scene: &mut FireSimulation,
        segments: &[cell_fire::library::handles::TrailSegment],
        relax_steps: u32,
    ) -> Result<()> {
        self.prepare(scene)?;
        let solver = self.solver.as_mut().context("稀疏烟火预览尚未准备")?;
        scene.seed_trail(solver, segments, relax_steps)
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

    pub(crate) fn solver(&self) -> Option<&SparseFluid> {
        self.solver.as_ref()
    }

    pub(crate) fn motion_directory(&self) -> Option<(&wgpu::Texture, &wgpu::Texture)> {
        self.volume.motion_directory()
    }

    pub(crate) fn set_history_target(&mut self, enabled: bool) {
        self.volume.set_history_target(enabled);
    }

    pub fn stats(&self, scene: &FireSimulation) -> Option<SimulationStats> {
        self.solver
            .as_ref()
            .map(|solver| scene.stats(solver, &self.volume))
    }

    /// 呈现完成后将当前场移出，下一次 prepare 从初始条件重新分配。
    pub fn park_field(&mut self, scene: FireSimulation) -> Option<FireCheckpoint> {
        let solver = self.solver.take()?;
        self.volume.reset();
        Some(FireCheckpoint {
            device: self.device.clone(),
            solver,
            scene,
        })
    }

    pub fn restore_field(&mut self, checkpoint: FireCheckpoint) -> Result<FireSimulation> {
        ensure!(self.device == checkpoint.device, "烟火快照设备已变化");
        self.solver = Some(checkpoint.solver);
        self.volume.reset();
        Ok(checkpoint.scene)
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

fn create_volume(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    material: Option<&str>,
) -> Result<SceneVolumeRenderer> {
    // 与粒子合成相同，场景的 HDR alpha 归宿主管理。
    let mask = if format == wgpu::TextureFormat::Rgba16Float {
        wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE
    } else {
        wgpu::ColorWrites::ALL
    };
    SceneVolumeRenderer::with_write_mask(device, queue, format, material, mask)
}

/// 将相机相对坐标变换到求解器局部空间。体积合成和烟影共用该矩阵，
/// 因此非均匀缩放、镜像或父级剪切都不需要另行估算射线长度。
pub(crate) fn scene_to_local(
    camera: StaticCamera,
    mut local_to_world: [[f64; 4]; 4],
) -> Result<Affine3d> {
    ensure!(
        local_to_world.map(|col| col[3]) == [0., 0., 0., 1.],
        "烟火锚点必须为仿射变换"
    );
    for (t, origin) in local_to_world[3][..3].iter_mut().zip(camera.origin) {
        *t -= origin;
    }
    Affine3d::from_columns(local_to_world.map(|[x, y, z, _]| [x, y, z]))
        .try_inverse()
        .context("烟火锚点不可逆")
}

pub(crate) fn scene_inverse(camera: StaticCamera) -> Result<Mat4> {
    let [a, b, c, d] = camera.view_projection.map(Vec4::from);
    Mat4::from_cols(a, b, c, d)
        .try_inverse()
        .context("烟火相机不可逆")
}

pub(crate) fn scene_projection(
    camera: StaticCamera,
    local_to_world: [[f64; 4]; 4],
) -> Result<([[f32; 4]; 4], [f32; 4])> {
    let to_local = scene_to_local(camera, local_to_world)?;
    let inverse = scene_inverse(camera)?;
    let offset = to_local.columns()[3];
    let clip_to_local = inverse.to_cols_array_2d().map(|[x, y, z, w]| {
        let [x, y, z] = to_local.transform_vector([x, y, z].map(f64::from));
        let weight = f64::from(w);
        [
            (x + weight * offset[0]) as f32,
            (y + weight * offset[1]) as f32,
            (z + weight * offset[2]) as f32,
            w,
        ]
    });
    ensure!(
        clip_to_local.iter().flatten().all(|v| v.is_finite()),
        "烟火投影超出浮点范围"
    );
    // 与独立效果预览相同的世界光向，随实例旋转到求解器空间。
    let [x, y, z] = to_local.transform_vector([4., 8., 5.]);
    let length = x.hypot(y).hypot(z);
    ensure!(length.is_finite() && length > 0., "烟火光照方向无效");
    Ok((
        clip_to_local,
        [
            (x / length) as f32,
            (y / length) as f32,
            (z / length) as f32,
            2.,
        ],
    ))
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
