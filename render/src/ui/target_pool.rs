//! Dedicated GPU render target pool for UI offscreen surfaces and spatial UI targets.
//!
//! Keeps UI-owned offscreen textures isolated from [`super::external_image::ExternalImageRegistry`],
//! which is reserved for external producers (3D viewports, pathtracer outputs, media, thumbnails).

use std::sync::Arc;

use cell_graphics::paint_image::ExternalImageId;

use super::external_image::{
    ExternalImageEncoding, ExternalImageError, ExternalImageLimits, ExternalImageRegistry,
    ExternalImageTarget, RegisteredImage,
};
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{ConsumerLease, FramePins, ResourceBudgetError},
};

/// Capacity limits for UI-owned offscreen render targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiTargetPoolLimits {
    pub max_targets: usize,
    pub max_bytes: u64,
    pub max_dimension: u32,
}

impl Default for UiTargetPoolLimits {
    fn default() -> Self {
        Self {
            max_targets: 64,
            max_bytes: 256 * 1024 * 1024,
            max_dimension: 8192,
        }
    }
}

/// Live occupancy statistics of [`UiTargetPool`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiTargetPoolStats {
    pub targets: usize,
    pub bytes: u64,
}

/// Allocation descriptor for a UI offscreen render target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiTargetDesc {
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
    pub encoding: ExternalImageEncoding,
    pub mip_level_count: u32,
    pub label: &'static str,
}

impl UiTargetDesc {
    pub fn window_layer(width: u32, height: u32, format: wgpu::TextureFormat) -> Self {
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };
        Self {
            width,
            height,
            format,
            encoding,
            mip_level_count: 1,
            label: "render.ui.surface.target",
        }
    }

    pub fn spatial_surface(
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        generate_mipmaps: bool,
    ) -> Self {
        let mip_level_count = if generate_mipmaps {
            width.max(height).max(1).ilog2() + 1
        } else {
            1
        };
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };
        Self {
            width,
            height,
            format,
            encoding,
            mip_level_count,
            label: "render.ui.spatial.target",
        }
    }
}

/// Pool and binding registry exclusively for UI offscreen render targets.
#[derive(Debug)]
pub struct UiTargetPool {
    registry: ExternalImageRegistry,
}

impl UiTargetPool {
    pub fn with_consumer(
        domain: Arc<DeviceResources>,
        consumer: ConsumerLease,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        limits: UiTargetPoolLimits,
    ) -> Result<Self, ExternalImageError> {
        let registry = ExternalImageRegistry::with_consumer(
            domain,
            consumer,
            layout,
            sampler,
            ExternalImageLimits {
                max_images: limits.max_targets,
                max_bytes: limits.max_bytes,
                max_dimension: limits.max_dimension,
            },
        )?;
        Ok(Self { registry })
    }

    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        self.registry.pin_frame(pins)
    }

    pub fn revision(&self) -> u64 {
        self.registry.revision()
    }

    pub(crate) fn pin_target(
        &self,
        id: ExternalImageId,
        pins: &mut FramePins,
    ) -> Result<(), ResourceBudgetError> {
        self.registry.pin_image(id, pins)
    }

    pub(crate) fn create_candidate(
        &mut self,
        desc: UiTargetDesc,
    ) -> Result<Arc<ExternalImageTarget>, ExternalImageError> {
        self.registry.create_target_candidate_with_options(
            desc.width,
            desc.height,
            desc.format,
            desc.encoding,
            desc.mip_level_count,
            desc.label,
        )
    }

    pub(crate) fn stage_registration(
        &mut self,
        id: ExternalImageId,
        target: Arc<ExternalImageTarget>,
    ) -> Result<Option<RegisteredImage>, ExternalImageError> {
        self.registry.stage_registration(id, target)
    }

    pub(crate) fn restore_registration(
        &mut self,
        id: ExternalImageId,
        previous: Option<RegisteredImage>,
    ) {
        self.registry.restore_registration(id, previous);
    }

    pub fn unregister(&mut self, id: ExternalImageId) -> Option<Arc<ExternalImageTarget>> {
        self.registry.unregister(id)
    }

    pub fn get(&self, id: ExternalImageId) -> Option<&Arc<ExternalImageTarget>> {
        self.registry.get(id)
    }

    pub(crate) fn bind_group(&self, id: ExternalImageId) -> Option<&wgpu::BindGroup> {
        self.registry.bind_group(id)
    }

    pub fn stats(&self) -> UiTargetPoolStats {
        let stats = self.registry.stats();
        UiTargetPoolStats {
            targets: stats.images,
            bytes: stats.bytes,
        }
    }
}

const MIPMAP_SHADER: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_mip(@builtin(vertex_index) idx: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uv = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(2.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(pos[idx], 0.0, 1.0);
    out.uv = uv[idx];
    return out;
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;

@fragment
fn fs_mip(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(src_tex, src_sampler, in.uv);
}
"#;

/// Lightweight GPU mipmap generator for spatial UI offscreen render targets.
pub(crate) struct MipmapGenerator {
    shader: wgpu::ShaderModule,
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: std::collections::HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl MipmapGenerator {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.mipmap.shader"),
            source: wgpu::ShaderSource::Wgsl(MIPMAP_SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.mipmap.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.mipmap.pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.ui.mipmap.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            shader,
            bind_group_layout,
            pipeline_layout,
            sampler,
            pipelines: std::collections::HashMap::new(),
        }
    }

    pub(crate) fn encode_mipmaps(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &ExternalImageTarget,
    ) {
        let mip_count = target.mip_level_count();
        if mip_count <= 1 {
            return;
        }
        let format = target.format();
        let pipeline = self.pipelines.entry(format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("render.ui.mipmap.pipeline"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_mip"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_mip"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        for level in 1..mip_count {
            let src_view = target.mip_view(level - 1);
            let dst_view = target.mip_view(level);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("render.ui.mipmap.bind_group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&src_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render.ui.mipmap.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
