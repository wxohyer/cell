//! wgpu 三 pass：背景/画廊 -> 卡片网格(160x120) -> 确定性颗粒(9000 实例)。

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::{
    crumple::Crumple,
    sim::{Effect, State},
};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    g: [f32; 4],
    h: [f32; 4],
    // params[4..16]（前四项在 f.zw / g.xy，保持旧索引不变）
    p: [f32; 4],
    q: [f32; 4],
    r: [f32; 4],
}

impl Uniforms {
    fn from_state(s: &State, width: u32, height: u32) -> Self {
        Self {
            a: [width as f32, height as f32, s.time, s.effect as u8 as f32],
            b: [s.center[0], s.center[1], s.size[0], s.size[1]],
            c: [s.vel[0], s.vel[1], s.amp, s.phase],
            d: [
                s.progress,
                if s.dark { 1.0 } else { 0.0 },
                s.art,
                s.selected_param as f32,
            ],
            e: [
                s.grab_uv[0],
                s.grab_uv[1],
                s.canvas_offset[0],
                s.canvas_offset[1],
            ],
            // 揉纸桶位同 demo B=(0.82W, 0.52H)（桶中心在此下移 36px）
            f: if s.effect == Effect::PaperCrumpleDemo {
                [
                    width as f32 * 0.82,
                    height as f32 * 0.52 + 36.0,
                    s.params[0],
                    s.params[1],
                ]
            } else if s.effect == Effect::CrumpleDissolve {
                // 颗粒出生圆盘：舞台中心 + radius 参数
                [s.home[0], s.home[1], s.params[0], s.params[1]]
            } else {
                [s.trash[0], s.trash[1], s.params[0], s.params[1]]
            },
            g: [
                s.params[2],
                s.params[3],
                s.effect.params().len() as f32,
                0.0,
            ],
            // h.y = 揉团消解阶段进度（分段时长可调后由 CPU 算好传入颗粒 shader）
            h: [s.image_aspect, s.dissolve_phase(), 0.0, 0.0],
            p: [s.params[4], s.params[5], s.params[6], s.params[7]],
            q: [s.params[8], s.params[9], s.params[10], s.params[11]],
            r: [s.params[12], s.params[13], s.params[14], s.params[15]],
        }
    }
}

pub struct Renderer {
    crumple: Crumple,
    image_texture: wgpu::Texture,
    bg_pipeline: wgpu::RenderPipeline,
    trash_pipeline: wgpu::RenderPipeline,
    card_pipeline: wgpu::RenderPipeline,
    particle_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    card_vertices: wgpu::Buffer,
    card_indices: wgpu::Buffer,
    index_count: u32,
}

const GRID_X: u32 = 160;
const GRID_Y: u32 = 120;
pub const PARTICLES: u32 = 9000;

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let uniforms = Uniforms::zeroed();
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("uniform layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("card image sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // 占位 1x1 纹理，拖放图片后替换
        let placeholder = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("card image placeholder"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[255, 255, 255, 255],
        );
        let bind_group =
            Self::make_bind_group(device, &layout, &uniform_buffer, &placeholder, &sampler);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui_effects_lab shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vs),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let card_layout = wgpu::VertexBufferLayout {
            array_stride: 8,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            }],
        };
        let bg_pipeline = make("vs_bg", "fs_bg", &[]);
        let trash_pipeline = make("vs_bg", "fs_trash", &[]);
        let crumple = Crumple::new(device, format, &placeholder);
        let card_pipeline = make("vs_card", "fs_card", &[Some(card_layout)]);
        let particle_pipeline = make("vs_particle", "fs_particle", &[]);

        // 卡片网格顶点（uv）与索引
        let mut verts = Vec::with_capacity(((GRID_X + 1) * (GRID_Y + 1)) as usize);
        for y in 0..=GRID_Y {
            for x in 0..=GRID_X {
                verts.push([x as f32 / GRID_X as f32, y as f32 / GRID_Y as f32]);
            }
        }
        let mut indices = Vec::with_capacity((GRID_X * GRID_Y * 6) as usize);
        for y in 0..GRID_Y {
            for x in 0..GRID_X {
                let i = y * (GRID_X + 1) + x;
                indices.extend_from_slice(&[
                    i,
                    i + 1,
                    i + GRID_X + 1,
                    i + 1,
                    i + GRID_X + 2,
                    i + GRID_X + 1,
                ]);
            }
        }
        let card_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("card vertices"),
            contents: bytemuck::cast_slice(&verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let card_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("card indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            crumple,
            image_texture: placeholder,
            layout,
            sampler,
            bg_pipeline,
            trash_pipeline,
            card_pipeline,
            particle_pipeline,
            uniform_buffer,
            bind_group,
            card_vertices,
            card_indices,
            index_count: indices.len() as u32,
        }
    }

    fn make_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform_buffer: &wgpu::Buffer,
        texture: &wgpu::Texture,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("uniform+image bind group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    /// 拖放图片替换卡面（RGBA8）。
    pub fn set_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) {
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("card image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        );
        self.bind_group = Self::make_bind_group(
            device,
            &self.layout,
            &self.uniform_buffer,
            &texture,
            &self.sampler,
        );
        self.crumple.set_image(device, &texture);
        self.image_texture = texture;
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        state: &State,
        width: u32,
        height: u32,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        self.render_into(
            device,
            &mut encoder,
            queue,
            view,
            state,
            width,
            height,
            width,
            height,
        );
        queue.submit(std::iter::once(encoder.finish()));
    }

    /// 编码进宿主 encoder（EUI encode_gpu_frame 共存，不自行 submit）。
    #[allow(clippy::too_many_arguments)]
    pub fn render_into(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        state: &State,
        width: u32,
        height: u32,
        target_width: u32,
        target_height: u32,
    ) {
        let uniforms = Uniforms::from_state(state, width, height);
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui effects"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.bg_pipeline);
            pass.draw(0..3, 0..1);
            if !matches!(
                state.effect,
                Effect::PaperCrumpleDemo | Effect::CrumpleDissolve
            ) {
                pass.set_pipeline(&self.card_pipeline);
                pass.set_vertex_buffer(0, self.card_vertices.slice(..));
                pass.set_index_buffer(self.card_indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.index_count, 0, 0..1);
                pass.set_pipeline(&self.particle_pipeline);
                pass.draw(0..6, 0..PARTICLES);
            }
        }
        if matches!(
            state.effect,
            Effect::PaperCrumpleDemo | Effect::CrumpleDissolve
        ) {
            // demo z 序：lid(背景) < 纸团 < 桶身；揉团消解颗粒在纸团之上
            self.crumple.encode(
                device,
                queue,
                encoder,
                view,
                state,
                width as f32,
                height as f32,
                target_width,
                target_height,
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("trash body"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            if state.effect == Effect::PaperCrumpleDemo {
                pass.set_pipeline(&self.trash_pipeline);
                pass.draw(0..3, 0..1);
            } else {
                // 余烬颗粒压在纸团之上，消解衔接不被纸团遮挡
                pass.set_pipeline(&self.particle_pipeline);
                pass.draw(0..6, 0..PARTICLES);
            }
        }
    }
}

pub async fn request_device(
    surface: Option<&wgpu::Surface<'_>>,
) -> (wgpu::Instance, wgpu::Adapter, wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: false,
        })
        .await
        .expect("no wgpu adapter (cloud: set VK_ICD_FILENAMES to llvmpipe)");
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .expect("request_device failed");
    (instance, adapter, device, queue)
}
