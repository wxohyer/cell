//! Per-view, depth-tested geometry masks and separable screen-space outline composition.
use super::{SceneHighlight, view};
use std::sync::Arc;
use wgpu::util::DeviceExt;

pub(super) struct OutlineRenderer {
    pub selected: Vec<wgpu::RenderPipeline>,
    pub hovered: Vec<wgpu::RenderPipeline>,
    layout: wgpu::BindGroupLayout,
    horizontal: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
}
pub(super) struct OutlineTargets {
    pub mask: wgpu::TextureView,
    horizontal: wgpu::TextureView,
    mask_binding: wgpu::BindGroup,
    composite_binding: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    pub size: (u32, u32),
}
impl OutlineRenderer {
    pub fn new(
        device: &Arc<wgpu::Device>,
        camera: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout,
        skin: &wgpu::BindGroupLayout,
    ) -> Self {
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene.outline.layout"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    count: None,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(16),
                    },
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene.outline"),
            source: wgpu::ShaderSource::Wgsl(include_str!("outline.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene.outline.pipeline-layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            selected: view::pipelines_for(
                device,
                camera,
                material,
                skin,
                Some(SceneHighlight::Selected),
            ),
            hovered: view::pipelines_for(
                device,
                camera,
                material,
                skin,
                Some(SceneHighlight::Hovered),
            ),
            horizontal: pipeline("fs_horizontal", wgpu::TextureFormat::Rgba8Unorm, None),
            composite: pipeline(
                "fs_composite",
                wgpu::TextureFormat::Rgba8UnormSrgb,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            layout,
        }
    }
    pub fn targets(&self, device: &wgpu::Device, size: (u32, u32)) -> OutlineTargets {
        let texture = || {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("scene.outline.mask-or-filter"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let mask = texture();
        let horizontal = texture();
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene.outline.scale"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let binding = |second: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene.outline.binding"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mask),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(second),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            })
        };
        let mask_binding = binding(&mask);
        let composite_binding = binding(&horizontal);
        OutlineTargets {
            mask,
            horizontal,
            mask_binding,
            composite_binding,
            uniform,
            size,
        }
    }
    pub fn filter(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        targets: &OutlineTargets,
        logical: math::Vec2,
    ) {
        let scale = [
            (targets.size.0 as f32 / logical.x).clamp(0.25, 4.),
            (targets.size.1 as f32 / logical.y).clamp(0.25, 4.),
            0.,
            0.,
        ];
        let upload = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene.outline.scale-upload"),
            contents: bytemuck::cast_slice(&scale),
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        encoder.copy_buffer_to_buffer(&upload, 0, &targets.uniform, 0, 16);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene.outline.horizontal"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.horizontal,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.horizontal);
        pass.set_bind_group(0, &targets.mask_binding, &[]);
        pass.draw(0..3, 0..1);
    }
    pub fn composite<'a>(&'a self, targets: &'a OutlineTargets, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_pipeline(&self.composite);
        pass.set_bind_group(0, &targets.composite_binding, &[]);
        pass.draw(0..3, 0..1);
    }
}
