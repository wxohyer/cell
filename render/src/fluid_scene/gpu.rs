use super::*;
use crate::{
    core::resource_budget::{ResourceClass, ResourceLease},
    three_d::StaticViewStats,
    ui::resources::UiResourceScope,
};
use cell_fluid::WIDTH;
use simulation::{Layer, Request};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    projection: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    tint: [f32; 4],
    baffle: [f32; 4],
    params: [f32; 4],
}

fn layer_bytes(n: u32) -> u64 {
    size_of::<Uniform>() as u64 + u64::from(n).pow(2) * size_of::<f32>() as u64
}

pub(super) fn estimate(requests: &[Request<'_>]) -> u64 {
    requests
        .iter()
        .map(|(_, d)| layer_bytes(d.definition.resolution))
        .sum()
}

struct SurfacePipeline(wgpu::RenderPipeline);

impl SurfacePipeline {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid.surface"),
            source: wgpu::ShaderSource::Wgsl(include_str!("surface.wgsl").into()),
        });
        Self(
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fluid.surface"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fragment"),
                    targets: &[Some(wgpu::TextureFormat::Rgba16Float.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            }),
        )
    }
}

pub(crate) struct PreparedFluid {
    pipeline: Arc<SurfacePipeline>,
    // The view can outlive the frame pins if encoding aborts before the
    // opaque pass. Keep its allocation charged until those bindings go away.
    draws: Vec<(wgpu::BindGroup, u32, ResourceLease)>,
}

impl PreparedFluid {
    pub(super) fn new(
        ctx: &RenderContext<'_>,
        consumer: &ConsumerLease,
        pins: &mut FramePins,
        camera: StaticCamera,
        layers: &[Layer],
    ) -> Result<Self, String> {
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer.clone())
            .map_err(|e| e.to_string())?;
        let pipeline = ctx
            .device_resources()
            .shared(|| SurfacePipeline::new(ctx.device()));
        let mut draws = Vec::with_capacity(layers.len());
        for l in layers {
            if l.draw.tint[3] <= 0. {
                continue;
            }
            let affine = math::core::Affine3d::from_columns(
                l.draw.local_to_world.map(|[x, y, z, _]| [x, y, z]),
            );
            let model = affine
                .relative_columns_f32(camera.origin)
                .ok_or("液面超出可绘制范围")?;
            let n = l.sim.n() as u32;
            let baffle = l
                .sim
                .baffles()
                .first()
                .map_or([0.; 4], |b| [b.min[0], b.min[1], b.max[0], b.max[1]]);
            let frame = Uniform {
                projection: camera.view_projection,
                model,
                tint: l.draw.tint,
                baffle,
                params: [
                    n as f32,
                    WIDTH,
                    cell_fluid::DRY,
                    (l.sim.stats().max_depth + 0.12).max(1.2),
                ],
            };
            let allocation = scope
                .allocate(ResourceClass::Effect, layer_bytes(n))
                .map_err(|e| e.to_string())?;
            pins.retain_resource(&allocation)
                .map_err(|e| e.to_string())?;
            let uniform = ctx
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("fluid.transform"),
                    contents: bytemuck::bytes_of(&frame),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let samples: Vec<f32> = l
                .sim
                .cells()
                .iter()
                .map(|c| if c.solid { -1. } else { c.h })
                .collect();
            let field = ctx.device().create_texture_with_data(
                ctx.queue(),
                &wgpu::TextureDescriptor {
                    label: Some("fluid.height"),
                    size: wgpu::Extent3d {
                        width: n,
                        height: n,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::R32Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(&samples),
            );
            let group = ctx.device().create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("fluid.surface"),
                layout: &pipeline.0.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            &field.create_view(&Default::default()),
                        ),
                    },
                ],
            });
            let vertices = (n + 2).pow(2) * 6 + 36 * l.sim.baffles().len() as u32;
            draws.push((group, vertices, allocation));
        }
        Ok(Self { pipeline, draws })
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, stats: &mut StaticViewStats) {
        pass.set_pipeline(&self.pipeline.0);
        for (group, count, _) in &self.draws {
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..*count, 0..1);
            stats.draw_calls += 1;
            stats.triangles += u64::from(*count) / 3;
        }
    }
}
