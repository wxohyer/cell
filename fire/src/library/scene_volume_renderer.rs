//! 将稀疏体积合成到现有颜色目标，使用宿主提供的相机与不透明场景深度。

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};

use super::{
    options::{DebugField, SimulationGrid, SimulationOptions},
    scene_lights::{LightAnchor, LightSums, SceneLights},
    smoke_shadow::{SmokeGrid, SmokeParams},
};
use crate::engine::volume_lighting::{OpticalParameters, RenderSource, VolumeLighting};
use crate::gpu_timing::GpuTiming;

pub mod joint;

const MARCH: &str = concat!(
    include_str!("../engine/shaders/fire-emission.wgsl"),
    "\n",
    include_str!("../engine/shaders/pool.wgsl"),
    "\n",
    include_str!("../engine/shaders/volume-bricks.wgsl"),
    "\n",
    include_str!("../engine/shaders/volume-reconstruction.wgsl"),
    "\n",
    include_str!("../engine/shaders/volume-march.wgsl"),
);

mod optics;
pub use optics::{HeatSource, heat_shader_source};

const DEFAULT_MATERIAL: &str = r"
fn volumeMaterial(f: vec4f, albedo: vec3f, position: vec3f, params: vec4f) -> VolumeMaterial {
    return VolumeMaterial(f, albedo);
}
";

/// 逆视图投影矩阵按列存储，深度采用 WebGPU 的 0 到 1 约定。
pub struct VolumeView<'a> {
    pub inverse_view_projection: [[f32; 4]; 4],
    pub size: [u32; 2],
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub sunlight: [f32; 4],
    pub sunlight_color: [f32; 4],
    pub ambient: [f32; 4],
    /// 传给体积材质扩展的预览参数。默认材质不使用这些值。
    pub material_params: [f32; 4],
}

fn optical_parameters(
    source: &RenderSource<'_>,
    grid: SimulationGrid,
    options: SimulationOptions,
    sunlight: [f32; 4],
) -> OpticalParameters {
    let shift = source.brick_cells.ilog2() as f32;
    let [r, g, b] = options.flame.color;
    let [sr, sg, sb] = options.smoke.color;
    OpticalParameters {
        grid: [grid.voxel_size, shift, 32.0, options.flame.opacity],
        optical: [
            options.smoke.density,
            options.flame.brightness,
            options.smoke.shadow_density,
            options.smoke.scattering,
        ],
        light: sunlight,
        smoke: [sr, sg, sb, options.flame.soot_glow],
        fire: [r, g, b, options.flame.temperature],
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SliceUniform {
    inverse_view_projection: [[f32; 4]; 4],
    optical: [f32; 4],
    light: [f32; 4],
    smoke: [f32; 4],
    fire: [f32; 4],
    grid: [f32; 4],
    scene_light: [f32; 4],
    ambient_light: [f32; 4],
    sampling: [f32; 4],
    material_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniform {
    slice: SliceUniform,
    viewport: [f32; 4],
    display: [f32; 4],
    divisors: [f32; 4],
    tint: [f32; 4],
}

struct VolumeGroups {
    textures: [wgpu::Texture; 10],
    depth: wgpu::TextureView,
    slices: Option<wgpu::BindGroup>,
    composite: wgpu::BindGroup,
}

/// 同一步的发光归约和烟密度。无发光的烟雾也能遮挡其他系统的火光。
#[derive(Default)]
pub struct SceneLighting {
    pub lights: Option<LightSums>,
    pub smoke: Option<SmokeGrid>,
}

pub struct SceneVolumeRenderer {
    smoke_params: Option<SmokeParams>,
    device: wgpu::Device,
    volume: wgpu::RenderPipeline,
    // The temporal layer owns its alpha. Direct rendering still honours the caller's mask.
    history_variant: Option<(wgpu::ShaderModule, wgpu::PipelineLayout)>,
    history_pipeline: Option<wgpu::RenderPipeline>,
    history_target: bool,
    slice_pipeline: wgpu::ComputePipeline,
    frame_uniform: wgpu::Buffer,
    slice_uniform: wgpu::Buffer,
    slices: Option<wgpu::Texture>,
    groups: Vec<VolumeGroups>,
    lighting: VolumeLighting,
    lights: SceneLights,
    debug: DebugField,
    debug_bricks: bool,
    debug_voxels: bool,
    tint: [f32; 4],
    camera_ray_step_limit: Option<u32>,
    scene_orders: u32,
    timing: Option<GpuTiming>,
}

impl SceneVolumeRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self> {
        Self::with_material(device, queue, target_format, None)
    }

    pub fn with_material(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        material_shader: Option<&str>,
    ) -> Result<Self> {
        Self::with_write_mask(
            device,
            queue,
            target_format,
            material_shader,
            wgpu::ColorWrites::ALL,
        )
    }

    /// 宿主可以保留场景 alpha，同时让体积的预乘 alpha 参与 RGB 合成。
    pub fn with_write_mask(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        material_shader: Option<&str>,
        write_mask: wgpu::ColorWrites,
    ) -> Result<Self> {
        let material = material_shader.unwrap_or(DEFAULT_MATERIAL);
        let make_shader = |label, parts: &[&str]| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(parts.join("\n").into()),
            })
        };
        let shader = make_shader(
            "体积合成",
            &[
                MARCH,
                material,
                include_str!("../engine/shaders/scene-volume.wgsl"),
                include_str!("scene_volume_pass.wgsl"),
            ],
        );
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let binding_layout: Vec<_> = (0..13)
            .map(|binding| {
                use wgpu::{BindingType as B, TextureSampleType as S, TextureViewDimension as D};
                let ty = match binding {
                    0 => B::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    2 => sampler,
                    _ => B::Texture {
                        sample_type: match binding {
                            7 | 8 => S::Float { filterable: false },
                            12 => S::Depth,
                            _ => S::Float { filterable: true },
                        },
                        view_dimension: if matches!(binding, 5 | 7 | 8 | 12) {
                            D::D2
                        } else {
                            D::D3
                        },
                        multisampled: false,
                    },
                };
                wgpu::BindGroupLayoutEntry {
                    binding,
                    ty,
                    count: None,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                }
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("体积合成绑定"),
            entries: &binding_layout,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("体积合成布局"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let volume = Self::pipeline(device, &shader, &layout, target_format, write_mask);
        let history_variant = (target_format == wgpu::TextureFormat::Rgba16Float
            && !write_mask.contains(wgpu::ColorWrites::ALPHA))
        .then_some((shader, layout));
        let slice_shader = make_shader(
            "半分辨率体积切片",
            &[
                MARCH,
                material,
                include_str!("../engine/shaders/volume-slices.wgsl"),
            ],
        );
        // 页表和包围盒以 textureLoad 读取，必须显式声明为非过滤纹理。
        let slice_layout: Vec<_> = (0..10)
            .map(|binding| {
                use wgpu::{BindingType as B, TextureSampleType as S, TextureViewDimension as D};
                let ty = match binding {
                    0 => B::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    2 => sampler,
                    6 => B::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: D::D3,
                    },
                    _ => B::Texture {
                        sample_type: S::Float {
                            filterable: !matches!(binding, 7 | 8),
                        },
                        view_dimension: if matches!(binding, 5 | 7 | 8) {
                            D::D2
                        } else {
                            D::D3
                        },
                        multisampled: false,
                    },
                };
                wgpu::BindGroupLayoutEntry {
                    binding,
                    ty,
                    count: None,
                    visibility: wgpu::ShaderStages::COMPUTE,
                }
            })
            .collect();
        let slice_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("半分辨率切片绑定"),
            entries: &slice_layout,
        });
        let slice_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("半分辨率切片布局"),
            bind_group_layouts: &[Some(&slice_layout)],
            immediate_size: 0,
        });
        let slice_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("半分辨率体积切片"),
            layout: Some(&slice_layout),
            module: &slice_shader,
            entry_point: Some("buildSlices"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = |size, label| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Ok(Self {
            device: device.clone(),
            volume,
            history_variant,
            history_pipeline: None,
            history_target: false,
            slice_pipeline,
            smoke_params: None,
            frame_uniform: uniform(size_of::<FrameUniform>() as u64, "体积帧参数"),
            slice_uniform: uniform(size_of::<SliceUniform>() as u64, "体积切片参数"),
            slices: None,
            groups: Vec::with_capacity(2),
            lighting: VolumeLighting::new(device, queue)?,
            lights: SceneLights::new(device)?,
            debug: DebugField::Beauty,
            debug_bricks: false,
            debug_voxels: false,
            tint: [1.; 4],
            camera_ray_step_limit: None,
            scene_orders: 3,
            timing: GpuTiming::new(device, queue, &["体积光照", "射线切片", "体积合成"]),
        })
    }

    fn pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        target_format: wgpu::TextureFormat,
        write_mask: wgpu::ColorWrites,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("体积合成"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("volume_vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("volume_fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    /// Only for a private transparent intermediate. The final HDR pass keeps host alpha.
    pub fn set_history_target(&mut self, enabled: bool) {
        self.history_target = enabled;
        if enabled && let Some((shader, layout)) = self.history_variant.take() {
            self.history_pipeline = Some(Self::pipeline(
                &self.device,
                &shader,
                &layout,
                wgpu::TextureFormat::Rgba16Float,
                wgpu::ColorWrites::ALL,
            ));
        }
    }

    /// Borrow after encoding this frame's volume. Rebind after every directory change.
    pub fn motion_directory(&self) -> Option<(&wgpu::Texture, &wgpu::Texture)> {
        let (pages, boxes, _, _) = self.lighting.render_textures()?;
        Some((pages, boxes))
    }

    pub fn set_debug(&mut self, field: DebugField) {
        self.debug = field;
    }

    /// RGB 调制辐亮度，alpha 淡出整个预乘体积。该参数不改变模拟场或光照缓存。
    pub fn set_instance_tint(&mut self, tint: [f32; 4]) {
        self.tint = tint;
    }

    /// Apply before both field preparation and the camera pass. The solver grid never changes.
    pub fn set_scene_orders(&mut self, orders: u32) {
        self.scene_orders = orders.clamp(1, 3);
    }

    fn light_grid(
        &self,
        authored: crate::engine::pool_layout::GridDivisor,
    ) -> crate::engine::pool_layout::GridDivisor {
        use crate::engine::pool_layout::GridDivisor::*;
        match (self.scene_orders, authored) {
            (1, _) => Quarter,
            (2, Full) => Half,
            _ => authored,
        }
    }

    /// A presentation-only cap shared by direct and half-resolution camera marching.
    /// The authored sampling setting, light transport and solver are unaffected.
    pub fn set_camera_ray_step_limit(&mut self, limit: Option<u32>) {
        self.camera_ray_step_limit = limit.map(|steps| steps.clamp(8, 1024));
    }

    pub fn show_bricks(&mut self, enabled: bool) {
        self.debug_bricks = enabled;
    }

    /// 在迎向相机的已分配砖块表面显示细网格，独立于砖块边线。
    pub fn show_voxel_grid(&mut self, enabled: bool) {
        self.debug_voxels = enabled;
    }

    pub fn submitted(&mut self) {
        if let Some(timing) = &mut self.timing {
            timing.submitted();
        }
    }

    pub fn invalidate(&mut self) {
        self.lighting.invalidate();
    }

    pub fn reset(&mut self) {
        self.lighting.invalidate();
        self.lights.reset();
    }

    /// Request scene fire scattering for the next volume pass only.
    pub fn scattering_target(&mut self) -> crate::engine::scattering::ScatteringTarget {
        self.lighting.set_transport(None);
        self.lighting.scattering_target()
    }

    pub fn transport_target(
        &mut self,
        transport: &crate::engine::scattering::transport::SmokeTransport,
    ) -> crate::engine::scattering::ScatteringTarget {
        self.lighting.set_transport(Some(transport));
        self.lighting.scattering_target()
    }

    pub fn lights(&self) -> &SceneLights {
        &self.lights
    }

    pub fn memory_bytes(&self) -> u64 {
        self.lighting.memory_bytes()
            + self.lights.memory_bytes()
            + self.frame_uniform.size()
            + self.smoke_params.as_ref().map_or(0, |p| p.buffer.size())
            + self.slice_uniform.size()
            + self.slices.as_ref().map_or(0, |slices| {
                u64::from(slices.width())
                    * u64::from(slices.height())
                    * u64::from(slices.depth_or_array_layers())
                    * 8
            })
    }

    /// 在场景几何绘制前准备本步的同一套页表和光学参数。
    /// 合成时复用页表和平滑烟密度，实际入射光等场景灯位确定后再计算。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_scene_lighting(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        anchors: &[LightAnchor],
        grid: SimulationGrid,
        options: SimulationOptions,
        sunlight: [f32; 4],
        smoke_slot: Option<u32>,
    ) -> Result<SceneLighting> {
        if source.boxes.is_empty() || (anchors.is_empty() && smoke_slot.is_none()) {
            return Ok(SceneLighting::default());
        }
        let optics = optical_parameters(source, grid, options, sunlight);
        self.lighting.prepare_fields(
            queue,
            encoder,
            source,
            optics,
            self.light_grid(options.rendering.lighting_divisor),
        )?;
        let smoke = smoke_slot.and_then(|slot| {
            SmokeGrid::prepare(
                &self.device,
                &mut self.smoke_params,
                source,
                &self.lighting,
                grid,
                slot,
            )
        });
        let lights = if anchors.is_empty() {
            None
        } else {
            self.lights.encode_sums(
                queue,
                encoder,
                source,
                &self.lighting,
                anchors,
                grid.voxel_size,
            )?
        };
        Ok(SceneLighting { lights, smoke })
    }

    // Both camera paths must consume this frame's pending scattering exactly once.
    #[allow(clippy::too_many_arguments)]
    fn prepare_camera(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        grid: SimulationGrid,
        options: SimulationOptions,
        view: &VolumeView<'_>,
        camera_ray_step_limit: Option<u32>,
        timed: bool,
    ) -> Result<SliceUniform> {
        let optics = optical_parameters(source, grid, options, view.sunlight);
        let [sr, sg, sb] = options.smoke.color;
        let scene_lit = self.lighting.has_scene_lighting();
        self.lighting.encode(
            queue,
            encoder,
            source,
            optics,
            self.light_grid(options.rendering.lighting_divisor),
            if timed {
                self.timing.as_ref().and_then(|timer| timer.compute(0))
            } else {
                None
            },
        )?;
        Ok(SliceUniform {
            inverse_view_projection: view.inverse_view_projection,
            optical: optics.optical,
            light: optics.light,
            // 相机与切片在烟雾向量的第四通道读取火焰消光。烟尘发光单独传入。
            smoke: [sr, sg, sb, options.flame.opacity],
            fire: optics.fire,
            grid: [
                grid.voxel_size,
                optics.grid[1],
                source.boxes.len() as f32,
                options.flame.opacity,
            ],
            // The scene key is already integrated into incident RGB. Empty
            // bricks have unit directional visibility, so suppress the preview key here.
            scene_light: if scene_lit {
                [0.; 4]
            } else {
                view.sunlight_color
            },
            ambient_light: view.ambient,
            sampling: [
                camera_ray_step_limit.map_or(options.rendering.ray_steps, |limit| {
                    options.rendering.ray_steps.min(limit)
                }) as f32,
                source.step as f32 / 60.0,
                options.rendering.filter as u8 as f32,
                options.flame.soot_glow,
            ],
            material_params: view.material_params,
        })
    }

    /// 在模拟之后编码光照、半分辨率切片和合成。编码器必须实际提交。
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        velocity: &wgpu::Texture,
        solver_field: &wgpu::Texture,
        grid: SimulationGrid,
        options: SimulationOptions,
        view: &VolumeView<'_>,
    ) -> Result<()> {
        if source.boxes.is_empty() {
            // No march will consume the pending light slots on this frame.
            self.lighting.invalidate();
            return Ok(());
        }
        if let Some(timing) = &mut self.timing {
            timing.begin();
        }
        let viewport = view.size;
        let limit = self.device.limits().max_texture_dimension_3d;
        ensure!(viewport.iter().all(|&value| value > 0), "体积视口不能为空");
        // 大视口可能超过三维切片上限，此时直接在最终像素上积分。
        let divisor = 5 - self.scene_orders;
        let half = (options.rendering.half_resolution || self.scene_orders < 3)
            && self.debug == DebugField::Beauty
            && viewport.iter().all(|edge| edge.div_ceil(divisor) <= limit);
        let [width, height, depth] = if half {
            [
                viewport[0].div_ceil(divisor),
                viewport[1].div_ceil(divisor),
                2 + 2 * self.scene_orders,
            ]
        } else {
            [1; 3]
        };
        if self.slices.as_ref().is_none_or(|slices| {
            [
                slices.width(),
                slices.height(),
                slices.depth_or_array_layers(),
            ] != [width, height, depth]
        }) {
            self.groups.clear();
            self.slices = Some(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("体积深度切片"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: depth,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
        }
        let slice = self.prepare_camera(
            queue,
            encoder,
            source,
            grid,
            options,
            view,
            self.camera_ray_step_limit,
            true,
        )?;
        let (pages, boxes, occupancy, incident) = self
            .lighting
            .render_textures()
            .context("体积光照资源不可用")?;
        let (fields, smoke) = if source.field == source.smoke {
            (source.field_scratch, source.field_scratch)
        } else {
            (source.field, source.smoke_scratch)
        };
        let (range, signed, _) = self.debug.scale();
        let frame = FrameUniform {
            slice,
            tint: self.tint,
            viewport: [viewport[0] as f32, viewport[1] as f32, 0.0, 0.0],
            display: [
                self.debug as u8 as f32,
                range,
                u8::from(signed) as f32,
                u8::from(half) as f32,
            ],
            divisors: [
                grid.smoke_divisor as u32 as f32,
                grid.velocity_divisor as u32 as f32,
                u8::from(self.debug_bricks) as f32,
                u8::from(self.debug_voxels) as f32,
            ],
        };
        queue.write_buffer(&self.frame_uniform, 0, bytemuck::bytes_of(&frame));
        let slices = self.slices.as_ref().context("体积切片尚未分配")?;
        let textures = [
            fields,
            incident,
            occupancy,
            &self.lighting.spectrum,
            slices,
            pages,
            boxes,
            smoke,
            velocity,
            solver_field,
        ];
        // 稀疏场随时间步交换纹理，复用对应的两组切片和合成绑定。
        let index = self.groups.iter().position(|groups| {
            &groups.depth == view.depth
                && groups.slices.is_some() == half
                && groups.textures.iter().eq(textures)
        });
        let groups = if let Some(index) = index {
            &self.groups[index]
        } else {
            let groups = self.prepare_groups(textures, view.depth, half);
            if self.groups.len() == 2 {
                self.groups.remove(0);
            }
            self.groups.push(groups);
            self.groups.last().expect("体积资源绑定已创建")
        };
        if let Some(group) = &groups.slices {
            queue.write_buffer(&self.slice_uniform, 0, bytemuck::bytes_of(&slice));
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("体积射线切片"),
                timestamp_writes: self.timing.as_ref().and_then(|timer| timer.compute(1)),
            });
            pass.set_pipeline(&self.slice_pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("合成烟火体积"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: view.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes: self.timing.as_ref().and_then(|timer| timer.render(2)),
            ..Default::default()
        });
        pass.set_pipeline(if self.history_target {
            self.history_pipeline.as_ref().unwrap_or(&self.volume)
        } else {
            &self.volume
        });
        pass.set_bind_group(0, &groups.composite, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        if let Some(timing) = &mut self.timing {
            timing.finish(encoder);
        }
        Ok(())
    }

    fn prepare_groups(
        &self,
        textures: [&wgpu::Texture; 10],
        depth: &wgpu::TextureView,
        half: bool,
    ) -> VolumeGroups {
        let views = textures.map(|texture| texture.create_view(&Default::default()));
        use wgpu::BindingResource as Binding;
        let shared = [
            Binding::TextureView(&views[0]),
            Binding::Sampler(&self.lighting.sampler),
            Binding::TextureView(&views[1]),
            Binding::TextureView(&views[2]),
            Binding::TextureView(&views[3]),
            Binding::TextureView(&views[4]),
            Binding::TextureView(&views[5]),
            Binding::TextureView(&views[6]),
            Binding::TextureView(&views[7]),
        ];
        let slices = half.then(|| {
            self.group(
                &self.slice_pipeline.get_bind_group_layout(0),
                self.slice_uniform.as_entire_binding(),
                &shared,
                &[],
            )
        });
        let composite = self.group(
            &self.volume.get_bind_group_layout(0),
            self.frame_uniform.as_entire_binding(),
            &shared,
            &[
                Binding::TextureView(&views[8]),
                Binding::TextureView(&views[9]),
                Binding::TextureView(depth),
            ],
        );
        VolumeGroups {
            textures: textures.map(Clone::clone),
            depth: depth.clone(),
            slices,
            composite,
        }
    }

    fn group(
        &self,
        layout: &wgpu::BindGroupLayout,
        uniform: wgpu::BindingResource<'_>,
        shared: &[wgpu::BindingResource<'_>],
        extra: &[wgpu::BindingResource<'_>],
    ) -> wgpu::BindGroup {
        let entries: Vec<_> = std::iter::once(uniform)
            .chain(shared.iter().cloned())
            .chain(extra.iter().cloned())
            .enumerate()
            .map(|(index, resource)| wgpu::BindGroupEntry {
                binding: index as u32,
                resource,
            })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("体积资源"),
            layout,
            entries: &entries,
        })
    }

    /// 体积命令提交后异步更新场景点光源。
    pub fn sample_lights(
        &mut self,
        queue: &wgpu::Queue,
        source: &RenderSource<'_>,
        anchors: &[LightAnchor],
        grid: SimulationGrid,
        options: SimulationOptions,
    ) -> Result<bool> {
        if !options.lighting.illuminate_scene || anchors.is_empty() {
            self.lights.reset();
            return Ok(false);
        }
        self.lights.sample(
            queue,
            source,
            &self.lighting,
            anchors,
            grid.voxel_size,
            options.lighting.intensity,
        )
    }
}
