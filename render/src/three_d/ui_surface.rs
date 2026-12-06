//! Perspective-correct UI texture sampling in the scene's linear color and depth pass.
use super::StaticCamera;
use crate::core::{
    frame_resources::FrameResourceBudget,
    resource_budget::{FramePins, ResourceClass},
};
use crate::ui::{
    external_image::{ExternalImageEncoding, ExternalImageTarget},
    resources::UiResourceScope,
};
use bytemuck::{Pod, Zeroable};
use cell_3d::projection::ProjectedUiSurface;
use std::sync::Arc;
use wgpu::util::DeviceExt;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Vertex {
    clip: [f32; 4],
    uv: [f32; 2],
    section_distance: f32,
    encoded: f32,
}

pub struct UiWorldRenderer {
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
}
pub struct PreparedUiWorld {
    buffer: wgpu::Buffer,
    draws: Vec<(wgpu::BindGroup, std::ops::Range<u32>)>,
}
impl UiWorldRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene.ui_surface"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ui_surface.wgsl").into()),
        });
        let attributes =
            wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x2, 2 => Float32, 3 => Float32];
        let layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attributes,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene.ui_surface"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(layout)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene.ui_surface.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        Self { pipeline, sampler }
    }

    pub fn prepare(
        &self,
        ctx: &crate::core::context::RenderContext<'_>,
        consumer: &crate::core::resource_budget::ConsumerLease,
        camera: StaticCamera,
        panels: &[(&ProjectedUiSurface, Arc<ExternalImageTarget>)],
        resources: &mut FrameResourceBudget,
        pins: &mut FramePins,
    ) -> Result<Option<PreparedUiWorld>, String> {
        if panels.is_empty() {
            return Ok(None);
        }
        if panels.len() > 256 {
            return Err("world UI panel budget exceeded".into());
        }
        let mut vertices = Vec::new();
        let mut draws = Vec::new();
        let device = ctx.device();
        let layout = self.pipeline.get_bind_group_layout(0);
        let depth = |panel: &ProjectedUiSurface| {
            let center = panel.world.transform_point([0.; 3]);
            let relative = [
                center[0] - camera.origin[0],
                center[1] - camera.origin[1],
                center[2] - camera.origin[2],
                1.,
            ];
            let clip = |row: usize| {
                (0..4)
                    .map(|col| relative[col] * f64::from(camera.view_projection[col][row]))
                    .sum::<f64>()
            };
            clip(2) / clip(3)
        };
        let mut ordered = panels.iter().collect::<Vec<_>>();
        ordered.sort_by(|(a, _), (b, _)| depth(b).total_cmp(&depth(a)));
        for (panel, texture) in ordered {
            let mesh = panel.surface.geometry().map_err(|e| e.to_string())?;
            let start = vertices.len() as u32;
            for &index in &mesh.indices {
                let world = panel
                    .world
                    .transform_point(mesh.positions[index as usize].map(f64::from));
                let offset = [
                    world[0] - camera.origin[0],
                    world[1] - camera.origin[1],
                    world[2] - camera.origin[2],
                    1.,
                ];
                let clip = std::array::from_fn(|row| {
                    (0..4)
                        .map(|col| f64::from(camera.view_projection[col][row]) * offset[col])
                        .sum::<f64>() as f32
                });
                let section_distance = panel.section_plane.map_or(1., |s| {
                    ((0..3).map(|i| world[i] * s.plane[i]).sum::<f64>() + s.plane[3]) as f32
                });
                if !clip.iter().all(|v| v.is_finite()) || !section_distance.is_finite() {
                    return Err("world UI has invalid projected coordinates".into());
                }
                vertices.push(Vertex {
                    clip,
                    uv: mesh.uvs[index as usize],
                    section_distance,
                    encoded: if texture.encoding() == ExternalImageEncoding::LinearPremultiplied {
                        0.
                    } else {
                        1.
                    },
                });
            }
            texture.pin_frame(pins).map_err(|e| e.to_string())?;
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("scene.ui_surface.texture"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(texture.view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            draws.push((binding, start..vertices.len() as u32));
        }
        let bytes = bytemuck::cast_slice(&vertices);
        resources
            .reserve_dynamic_upload(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        resources
            .report_cpu_prepared(bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer.clone())
            .map_err(|e| e.to_string())?;
        let allocation = scope
            .allocate(ResourceClass::Geometry, bytes.len() as u64)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&allocation)
            .map_err(|e| e.to_string())?;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene.ui_surface.geometry"),
            contents: bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        Ok(Some(PreparedUiWorld { buffer, draws }))
    }

    pub fn encode(&self, pass: &mut wgpu::RenderPass<'_>, prepared: &PreparedUiWorld) {
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, prepared.buffer.slice(..));
        for (binding, range) in &prepared.draws {
            pass.set_bind_group(0, binding, &[]);
            pass.draw(range.clone(), 0..1);
        }
    }
}
