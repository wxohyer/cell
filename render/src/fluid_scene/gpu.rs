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
    model: [[f32; 4]; 4],
    tint: [f32; 4],
    baffle: [f32; 4],
    params: [f32; 4],
    color_opacity: [f32; 4],
    absorption_roughness: [f32; 4],
    refraction_scale: [f32; 4],
}

fn layer_bytes(n: u32, markers: u32) -> u64 {
    size_of::<Uniform>() as u64
        + u64::from(markers) * size_of::<[f32; 3]>() as u64
        + u64::from(n).pow(2) * size_of::<f32>() as u64
}

pub(super) fn estimate(requests: &[Request<'_>]) -> u64 {
    requests
        .iter()
        .map(|(_, d)| layer_bytes(d.definition.resolution, d.definition.tracer_count))
        .sum()
}

struct SurfaceLayout(wgpu::BindGroupLayout);
impl SurfaceLayout {
    fn new(device: &wgpu::Device) -> Self {
        Self(
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("fluid.surface"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            }),
        )
    }
}

type Binding<'a> = (&'a wgpu::BindGroupLayout, &'a wgpu::BindGroup);
struct Pipeline<const REFRACT: bool, const MARKERS: bool>(wgpu::RenderPipeline);

impl<const REFRACT: bool, const MARKERS: bool> Pipeline<REFRACT, MARKERS> {
    fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        surface: &wgpu::BindGroupLayout,
        snapshot: Option<&wgpu::BindGroupLayout>,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fluid.surface"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../three_d/view_types.wgsl"),
                    "\n",
                    include_str!("surface.wgsl")
                )
                .into(),
            ),
        });
        let layouts = [Some(camera), Some(surface), snapshot];
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fluid.surface"),
            bind_group_layouts: &layouts[..if REFRACT { 3 } else { 2 }],
            immediate_size: 0,
        });
        let markers = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 3]>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
        })];
        Self(
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fluid.surface"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if MARKERS { "marker_vertex" } else { "vertex" }),
                    buffers: if MARKERS { &markers } else { &[] },
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if MARKERS {
                        "marker_fragment"
                    } else if REFRACT {
                        "surface"
                    } else {
                        "simple"
                    }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::TextureFormat::Rgba16Float.into())],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!MARKERS),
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

struct Draw {
    group: wgpu::BindGroup,
    surface: u32,
    walls: u32,
    markers: Option<(wgpu::Buffer, u32)>,
    _lease: ResourceLease,
}

pub(crate) struct PreparedFluid {
    layout: Arc<SurfaceLayout>,
    // The view can outlive the frame pins if encoding aborts before the
    // opaque pass. Keep its allocation charged until those bindings go away.
    draws: Vec<Draw>,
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
        let layout = ctx
            .device_resources()
            .shared(|| SurfaceLayout::new(ctx.device()));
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
                color_opacity: {
                    let [r, g, b] = l.draw.definition.surface.color;
                    [r, g, b, l.draw.definition.surface.opacity]
                },
                absorption_roughness: {
                    let [r, g, b] = l.draw.definition.surface.absorption;
                    [r, g, b, l.draw.definition.surface.roughness]
                },
                refraction_scale: [l.draw.definition.surface.refraction, model[1][1], 0., 0.],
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
                .allocate(
                    ResourceClass::Effect,
                    layer_bytes(n, l.draw.definition.tracer_count),
                )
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
                layout: &layout.0,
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
            let points: Vec<_> = l.tracer_positions().collect();
            let markers = (!points.is_empty()).then(|| {
                (
                    ctx.device()
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("fluid.tracers"),
                            contents: bytemuck::cast_slice(&points),
                            usage: wgpu::BufferUsages::VERTEX,
                        }),
                    points.len() as u32,
                )
            });
            draws.push(Draw {
                group,
                surface: (n + 2).pow(2) * 6,
                walls: 36 * l.sim.baffles().len() as u32,
                markers,
                _lease: allocation,
            });
        }
        Ok(Self { layout, draws })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    pub(crate) fn draw_opaque(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        stats: &mut StaticViewStats,
        resources: &crate::DeviceResources,
        camera: Binding<'_>,
        quality: cell_3d::display::QualityProfile,
    ) {
        let simple = quality == cell_3d::display::QualityProfile::Low;
        if !simple && self.draws.iter().all(|d| d.walls == 0) {
            return;
        }
        let pipeline = resources.shared(|| {
            Pipeline::<false, false>::new(resources.device(), camera.0, &self.layout.0, None)
        });
        pass.set_pipeline(&pipeline.0);
        pass.set_bind_group(0, camera.1, &[]);
        for d in &self.draws {
            let first = if simple { 0 } else { d.surface };
            let end = d.surface + d.walls;
            if first == end {
                continue;
            }
            pass.set_bind_group(1, &d.group, &[]);
            pass.draw(first..end, 0..1);
            stats.draw_calls += 1;
            stats.triangles += u64::from(end - first) / 3;
        }
        if simple {
            self.draw_markers(pass, stats, resources, camera);
        }
    }

    pub(crate) fn draw_water(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        stats: &mut StaticViewStats,
        resources: &crate::DeviceResources,
        camera: Binding<'_>,
        snapshot: Binding<'_>,
    ) {
        let pipeline = resources.shared(|| {
            Pipeline::<true, false>::new(
                resources.device(),
                camera.0,
                &self.layout.0,
                Some(snapshot.0),
            )
        });
        pass.set_pipeline(&pipeline.0);
        pass.set_bind_group(0, camera.1, &[]);
        pass.set_bind_group(2, snapshot.1, &[]);
        for d in &self.draws {
            pass.set_bind_group(1, &d.group, &[]);
            pass.draw(0..d.surface, 0..1);
            stats.draw_calls += 1;
            stats.triangles += u64::from(d.surface) / 3;
        }
        self.draw_markers(pass, stats, resources, camera);
    }

    fn draw_markers(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        stats: &mut StaticViewStats,
        resources: &crate::DeviceResources,
        camera: Binding<'_>,
    ) {
        if self.draws.iter().all(|d| d.markers.is_none()) {
            return;
        }
        let pipeline = resources.shared(|| {
            Pipeline::<false, true>::new(resources.device(), camera.0, &self.layout.0, None)
        });
        pass.set_pipeline(&pipeline.0);
        pass.set_bind_group(0, camera.1, &[]);
        for d in &self.draws {
            let Some((buffer, count)) = &d.markers else {
                continue;
            };
            pass.set_bind_group(1, &d.group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..6, 0..*count);
            stats.draw_calls += 1;
            stats.triangles += u64::from(*count) * 2;
        }
    }
}
