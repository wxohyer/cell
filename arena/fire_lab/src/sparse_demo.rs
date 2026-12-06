//! 稀疏火焰试炼的窗口适配。舞台先写入颜色、深度，烟火随后合成。

use std::sync::Arc;

use anyhow::{Context, Result};

use crate::{
    Turn,
    engine::{
        pool_layout::{PoolLayout, PoolLimits},
        sparse_fluid::SparseFluid,
    },
    gpu::{TARGET_FORMAT, Uniform},
    gpu_timing::GpuTiming,
    hdr_output::{HDR_FORMAT, HdrOutput},
    library::{
        fire_simulation::FireSimulation,
        options::{DebugField, SimulationGrid},
        scene_volume_renderer::{SceneVolumeRenderer, VolumeView},
    },
    native_stage::{Assets, NativeStage},
    recipe::RecipeRuntime,
};
use math::core::{Mat4, Point3, Vec3};

pub const OPTIONAL_FEATURES: wgpu::Features =
    wgpu::Features::SHADER_F16.union(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
pub(super) const BRICK_SLOTS: u32 = 512;

struct Depth {
    extent: [u32; 2],
    view: wgpu::TextureView,
}

struct Stage {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl Stage {
    fn new(
        device: &wgpu::Device,
        uniform: &wgpu::Buffer,
        source: &'static str,
        entry: &str,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("火焰预览不透明舞台"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("舞台颜色与深度"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry),
                targets: &[Some(TARGET_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("火焰预览舞台绑定"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self { pipeline, group }
    }
}

pub struct SparseDemo {
    pub device: Arc<wgpu::Device>,
    queue: wgpu::Queue,
    solver: Option<SparseFluid>,
    volume: SceneVolumeRenderer,
    volume_shader: Option<&'static str>,
    hdr: Option<HdrOutput>,
    wireframe: Option<crate::wireframe::Wireframe>,
    campfire_stage: Option<Stage>,
    native_stage: Option<NativeStage>,
    recipe_stage: Option<Stage>,
    uniform: wgpu::Buffer,
    depth: Option<Depth>,
    encoded_unconfirmed: bool,
    last_error: Option<String>,
    timing: Option<GpuTiming>,
}

impl SparseDemo {
    pub fn supported(device: &wgpu::Device) -> bool {
        device.features().contains(OPTIONAL_FEATURES)
            && device.limits().max_storage_buffers_per_shader_stage >= 8
            && device.limits().max_storage_textures_per_shader_stage >= 4
    }

    pub fn new(device: Arc<wgpu::Device>, queue: &wgpu::Queue) -> Result<Self> {
        let volume = SceneVolumeRenderer::new(&device, queue, TARGET_FORMAT)?;
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("营地视口参数"),
            size: size_of::<Uniform>() as u64,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let timing = GpuTiming::new(&device, queue, &["不透明场景"]);
        #[cfg(not(target_arch = "wasm32"))]
        if crate::gpu_timing::requested() && timing.is_none() {
            crate::gpu_timing::report("GPU 时间戳功能不可用");
        }
        Ok(Self {
            device,
            queue: queue.clone(),
            solver: None,
            volume,
            volume_shader: None,
            hdr: None,
            wireframe: None,
            campfire_stage: None,
            native_stage: None,
            recipe_stage: None,
            uniform,
            depth: None,
            encoded_unconfirmed: false,
            last_error: None,
            timing,
        })
    }

    pub(super) fn encode(
        &mut self,
        scene: &mut FireSimulation,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        mut uniform: Uniform,
        debug: DebugField,
        recipe: &RecipeRuntime,
        assets: Option<Assets>,
        wireframe_vertices: &Arc<[[f32; 3]]>,
    ) -> Result<()> {
        let volume_shader = assets.and_then(|assets| assets.volume_shader);
        if assets.is_some() != self.hdr.is_some() || self.volume_shader != volume_shader {
            let hdr = assets.is_some().then(|| HdrOutput::new(&self.device));
            let format = if hdr.is_some() {
                HDR_FORMAT
            } else {
                TARGET_FORMAT
            };
            self.volume = SceneVolumeRenderer::with_material(
                &self.device,
                &self.queue,
                format,
                volume_shader,
            )?;
            self.volume_shader = volume_shader;
            self.hdr = hdr;
            self.wireframe = None;
        }
        // 重新载入营火预设也可能切换网格，必须在体积编码前更新求解器。
        if self.solver.is_some() {
            self.ensure_solver(scene)?;
        }
        scene.set_debug(debug);
        if self.encoded_unconfirmed {
            // 宿主放弃上一命令编码器时，光照缓存必须重新编码。
            self.volume.invalidate();
        }
        self.encoded_unconfirmed = true;
        if let Some(timing) = &mut self.timing {
            timing.begin();
        }

        let extent = [uniform.control[1], uniform.control[2]];
        if let Some(hdr) = &mut self.hdr {
            hdr.resize(&self.device, extent);
        }
        let color = self.hdr.as_ref().map_or(target, HdrOutput::view);
        if self
            .depth
            .as_ref()
            .is_none_or(|depth| depth.extent != extent)
        {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("营地不透明深度"),
                size: wgpu::Extent3d {
                    width: extent[0],
                    height: extent[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.depth = Some(Depth {
                extent,
                view: texture.create_view(&Default::default()),
            });
        }
        let depth = &self.depth.as_ref().context("营地深度未初始化")?.view;
        uniform.control[3] = u32::from(scene.options().grid.ground);
        recipe.setup_stage(scene, &mut uniform);
        let [x, y, z, _] = uniform.eye;
        let appearance = recipe.appearance(scene);
        let beauty = debug == DebugField::Beauty;
        let mut point_lights = if scene.options().lighting.illuminate_scene {
            self.volume.lights().point_lights([x, y, z], false)
        } else {
            Vec::new()
        };
        if beauty
            && scene.options().lighting.illuminate_scene
            && let Some(light) = appearance.overlay_light
        {
            point_lights.insert(0, light);
        }
        if let Some(light) = point_lights.first() {
            let [x, y, z] = light.position;
            uniform.stage_light = [x, y, z, light.intensity];
        }
        let [fx, fy, fz, _] = uniform.forward;
        let [ux, uy, uz, _] = uniform.up;
        let camera = Mat4::look_to_rh(
            Point3::new(x, y, z),
            Vec3::new(fx, fy, fz),
            Vec3::new(ux, uy, uz),
        );
        let projection = Mat4::perspective_rh(
            uniform.optics[1].atan() * 2.0,
            uniform.optics[0] / uniform.optics[1],
            0.05,
            if assets.is_some() { 250.0 } else { 100.0 },
        );
        let view_projection = projection.mul_mat4(&camera);
        let inverse_view_projection = view_projection
            .inverse()
            .context("相机矩阵不可逆")?
            .to_cols_array_2d();
        if let Some(assets) = assets {
            if self
                .native_stage
                .as_ref()
                .is_none_or(|stage| !stage.matches(assets))
            {
                self.native_stage = Some(NativeStage::new(&self.device, &self.queue, assets)?);
            }
            self.native_stage
                .as_mut()
                .expect("原生舞台已初始化")
                .prepare(
                    &self.device,
                    &self.queue,
                    recipe.kind(),
                    view_projection,
                    uniform,
                    &point_lights,
                    recipe.stage_pose(),
                    if beauty { appearance.overlay } else { [0.; 4] },
                )?;
        }
        let wireframe = if wireframe_vertices.is_empty() {
            None
        } else {
            let format = if self.hdr.is_some() {
                HDR_FORMAT
            } else {
                TARGET_FORMAT
            };
            let wireframe = self
                .wireframe
                .get_or_insert_with(|| crate::wireframe::Wireframe::new(&self.device, format));
            wireframe.prepare(
                &self.device,
                &self.queue,
                wireframe_vertices,
                view_projection,
            );
            Some(wireframe)
        };
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("营地不透明背景"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.timing.as_ref().and_then(|timer| timer.render(0)),
                ..Default::default()
            });
            if let Some(stage) = self.native_stage.as_ref().filter(|_| assets.is_some()) {
                stage.draw(&mut pass);
            } else {
                let stage = if recipe.uses_campfire_stage() {
                    self.campfire_stage.get_or_insert_with(|| {
                        Stage::new(
                            &self.device,
                            &self.uniform,
                            concat!(
                                include_str!("field.wgsl"),
                                include_str!("preview.wgsl"),
                                include_str!("opaque_stage.wgsl"),
                            ),
                            "opaque_stage",
                        )
                    })
                } else {
                    self.recipe_stage.get_or_insert_with(|| {
                        Stage::new(
                            &self.device,
                            &self.uniform,
                            concat!(
                                include_str!("field.wgsl"),
                                include_str!("preview.wgsl"),
                                include_str!("recipe_stage.wgsl"),
                            ),
                            "opaque_recipe_stage",
                        )
                    })
                };
                pass.set_pipeline(&stage.pipeline);
                pass.set_bind_group(0, &stage.group, &[]);
                pass.draw(0..3, 0..1);
            }
            // 线框读取模型深度，烟火随后与线框和舞台一起合成。
            if let Some(wireframe) = wireframe {
                wireframe.draw(&mut pass);
            }
        }
        // 网页体积只接收最亮的方向光和 AmbientLight。日光关掉时仍保留火焰自发光。
        let (sunlight, sunlight_color, ambient) = if recipe.sky_enabled()
            && let Some([sunlight, color, ambient]) = appearance.volume_light
        {
            (sunlight, color, ambient)
        } else if assets.is_some() {
            if recipe.sky_enabled() {
                ([0.39036, 0.78072, 0.48795, 3.0], [1.0; 4], [0.0; 4])
            } else {
                ([0.0, 1.0, 0.0, 0.0], [0.0; 4], [0.0; 4])
            }
        } else {
            (
                [0.30, 0.86, 0.41, 0.45],
                [0.25, 0.28, 0.34, 1.0],
                [0.14, 0.16, 0.2, 1.0],
            )
        };
        let view = VolumeView {
            inverse_view_projection,
            size: extent,
            color,
            depth,
            sunlight,
            sunlight_color,
            ambient,
            material_params: appearance.volume_material,
        };
        // 切换场景的复位随呈现回执提交，当前帧只绘制新舞台。
        if uniform.control[0] == 0
            && let Some(solver) = &self.solver
        {
            scene.encode_volume(&self.queue, encoder, solver, &mut self.volume, &view)?;
        }
        if let Some(hdr) = &self.hdr {
            hdr.display(encoder, target);
        }
        if let Some(timing) = &mut self.timing {
            timing.finish(encoder);
        }
        Ok(())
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
        // 默认营火仍预分配 512 砖块，较大的砖块按相同的体素预算缩减槽数。
        let slots = u64::from((max_voxels / cells_per_brick).clamp(1, BRICK_SLOTS))
            .min(layout.max_voxels() / u64::from(cells_per_brick)) as u32;
        SparseFluid::new(&self.device, &self.queue, grid, slots, 128)
    }

    fn ensure_solver(&mut self, scene: &FireSimulation) -> Result<()> {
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

    /// 候选求解器初始化成功后一起切换网格和 GPU 体积，避免混用新旧砖块布局。
    pub(super) fn reconfigure_grid(
        &mut self,
        scene: &mut FireSimulation,
        grid: SimulationGrid,
    ) -> Result<()> {
        if grid == scene.grid() {
            return Ok(());
        }
        let solver = self.create_solver(grid, scene.options().grid.max_voxels)?;
        scene.replace_grid(grid)?;
        self.volume.reset();
        self.solver = Some(solver);
        Ok(())
    }

    /// 在主窗口提交之后更新下一帧仿真，保持视口编码回调只追加 GPU 命令。
    pub(super) fn submitted(
        &mut self,
        scene: &mut FireSimulation,
        turn: Option<Turn>,
        recipe: &mut RecipeRuntime,
    ) -> Result<()> {
        if self.encoded_unconfirmed
            && let Some(timing) = &mut self.timing
        {
            timing.submitted();
        }
        if self.encoded_unconfirmed {
            self.volume.submitted();
        }
        self.encoded_unconfirmed = false;
        self.ensure_solver(scene)?;
        let solver = self.solver.as_mut().context("稀疏求解器未初始化")?;
        let error = scene
            .update_lighting(&self.queue, solver, &mut self.volume)
            .err()
            .map(|error| error.to_string());
        if self.last_error != error {
            if let Some(error) = &error {
                eprintln!("营地光照 · {error}");
            }
            self.last_error = error;
        }
        if let Some(turn) = turn {
            match turn {
                Turn::Reset => {
                    scene.reset(solver, &mut self.volume)?;
                    recipe.reset();
                }
                Turn::Step => recipe.step(scene, solver)?,
            }
        }
        Ok(())
    }
}
