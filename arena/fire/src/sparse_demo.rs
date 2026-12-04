//! 稀疏营火试炼的窗口适配。地面和木柴先写入颜色、深度，烟火随后合成。

use std::sync::Arc;

use anyhow::{Context, Result};

use crate::{
    Turn,
    engine::sparse_fluid::SparseFluid,
    gpu::{TARGET_FORMAT, Uniform},
    gpu_timing::GpuTiming,
    library::{
        fire_simulation::{FIXED_DT, FireSimulation},
        options::DebugField,
        scene_volume_renderer::{SceneVolumeRenderer, VolumeView},
    },
};
use math::core::{Mat4, Point3, Vec3};

pub const OPTIONAL_FEATURES: wgpu::Features =
    wgpu::Features::SHADER_F16.union(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
pub(super) const BRICK_SLOTS: u32 = 512;

struct Depth {
    extent: [u32; 2],
    view: wgpu::TextureView,
}

pub struct SparseDemo {
    pub device: Arc<wgpu::Device>,
    queue: wgpu::Queue,
    solver: Option<SparseFluid>,
    volume: SceneVolumeRenderer,
    stage: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    stage_group: wgpu::BindGroup,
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("营地不透明场景"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("field.wgsl"),
                    include_str!("preview.wgsl"),
                    include_str!("opaque_stage.wgsl"),
                )
                .into(),
            ),
        });
        let stage = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("营地颜色与深度"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("opaque_stage"),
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
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("营地视口参数"),
            size: size_of::<Uniform>() as u64,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let stage_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("营地视口绑定"),
            layout: &stage.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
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
            stage,
            uniform,
            stage_group,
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
    ) -> Result<()> {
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
        let [x, y, z, _] = uniform.eye;
        if let Some(light) = self.volume.lights().point_lights([x, y, z], false).first() {
            let [x, y, z] = light.position;
            uniform.stage_light = [x, y, z, light.intensity];
        }
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("营地不透明背景"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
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
            pass.set_pipeline(&self.stage);
            pass.set_bind_group(0, &self.stage_group, &[]);
            pass.draw(0..3, 0..1);
        }
        let [fx, fy, fz, _] = uniform.forward;
        let [ux, uy, uz, _] = uniform.up;
        let camera = Mat4::look_to_rh(
            Point3::new(x, y, z),
            Vec3::new(fx, fy, fz),
            Vec3::new(ux, uy, uz),
        );
        let projection = Mat4::perspective_rh(
            40.0_f32.to_radians(),
            uniform.optics[0] / uniform.optics[1],
            0.05,
            100.0,
        );
        let inverse_view_projection = projection
            .mul_mat4(&camera)
            .inverse()
            .context("相机矩阵不可逆")?
            .to_cols_array_2d();
        let view = VolumeView {
            inverse_view_projection,
            size: extent,
            color: target,
            depth,
            sunlight: [0.30, 0.86, 0.41, 0.45],
            sunlight_color: [0.25, 0.28, 0.34, 1.0],
            ambient: [0.14, 0.16, 0.2, 1.0],
        };
        if let Some(solver) = &self.solver {
            scene.encode_volume(&self.queue, encoder, solver, &mut self.volume, &view)?;
        }
        if let Some(timing) = &mut self.timing {
            timing.finish(encoder);
        }
        Ok(())
    }

    /// 在主窗口提交之后更新下一帧仿真，保持视口编码回调只追加 GPU 命令。
    pub(super) fn submitted(
        &mut self,
        scene: &mut FireSimulation,
        turn: Option<Turn>,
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
        if self.solver.is_none() {
            self.solver = Some(SparseFluid::new(
                &self.device,
                &self.queue,
                scene.grid(),
                BRICK_SLOTS,
                128,
            )?);
        }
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
                Turn::Reset => scene.reset(solver, &mut self.volume)?,
                Turn::Step => {
                    scene.update(FIXED_DT, solver)?;
                }
            }
        }
        Ok(())
    }
}
