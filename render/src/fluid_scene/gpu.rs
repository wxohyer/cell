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
        + u64::from(n).pow(2) * size_of::<[f32; 2]>() as u64
}

pub(super) fn estimate(requests: &[Request<'_>]) -> u64 {
    requests
        .iter()
        .map(|(_, d)| layer_bytes(d.definition.resolution, d.definition.tracer_count))
        .sum()
}

fn foam_hash(x: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (z as u32).wrapping_mul(0xd816_3841);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    ((h ^ (h >> 16)) & 65_535) as f32 / 65_535.
}

fn foam_noise(x: f32, z: f32) -> f32 {
    let i = x.floor() as i32;
    let j = z.floor() as i32;
    let smooth = |v: f32| v * v * (3. - 2. * v);
    let u = smooth(x - x.floor());
    let v = smooth(z - z.floor());
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    lerp(
        lerp(foam_hash(i, j), foam_hash(i + 1, j), u),
        lerp(foam_hash(i, j + 1), foam_hash(i + 1, j + 1), u),
        v,
    )
}

/// Band-limit breakup to the actual height-field spacing before upload.
fn foam_coverage(x: usize, z: usize, cell_size: f32, energy: f32) -> f32 {
    if energy <= 0.01 {
        return 0.;
    }
    let x = (x as f32 + 0.5) * cell_size;
    let z = (z as f32 + 0.5) * cell_size;
    let px = 0.83 * x - 0.56 * z;
    let pz = 0.56 * x + 0.83 * z;
    let noise_band = |x: f32, z: f32, frequency: f32| {
        let weight = (1. - cell_size * frequency).clamp(0., 1.);
        if weight > 0. {
            (foam_noise(x * frequency, z * frequency) - 0.5) * weight
        } else {
            0.
        }
    };
    let breakup = 0.33 * noise_band(px, pz, 3.5) + 0.19 * noise_band(pz + 13.4, 7.3 - px, 9.);
    let mask = ((energy + breakup - 0.15) / 0.49).clamp(0., 1.);
    energy * mask * mask * (3. - 2. * mask)
}

/// Signed depth and whitewater coverage from a completed solver step.
/// Uniform fast streams do not foam unless their front actually meets dry ground.
fn surface_samples(cells: &[cell_fluid::Cell], n: usize) -> Vec<[f32; 2]> {
    let cell_size = WIDTH / n as f32;
    let inverse_span = 0.5 / cell_size;
    let ramp = |value: f32, min: f32, max: f32| ((value - min) / (max - min)).clamp(0., 1.);
    cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if c.solid {
                return [-1., 0.];
            }
            if c.h <= cell_fluid::DRY {
                return [c.h, 0.];
            }
            let x = i % n;
            let z = i / n;
            let indices = [
                (x > 0).then(|| i - 1),
                (x + 1 < n).then(|| i + 1),
                (z > 0).then(|| i - n),
                (z + 1 < n).then(|| i + n),
            ];
            let [left, right, up, down] = indices.map(|j| {
                j.map(|j| cells[j])
                    .filter(|q| !q.solid && q.h > cell_fluid::DRY)
                    .unwrap_or(*c)
            });
            let compression = ((left.u - right.u) + (up.v - down.v)) * inverse_span;
            let front = indices
                .into_iter()
                .zip([-c.u, c.u, -c.v, c.v])
                .filter_map(|(j, flow)| {
                    j.filter(|&j| !cells[j].solid && cells[j].h <= cell_fluid::DRY)
                        .map(|_| flow)
                })
                .fold(0.0f32, f32::max);
            let depth_gate = ramp(c.h, 0.003, 0.075);
            let front_energy = front / (9.81 * c.h.max(0.015)).sqrt();
            let energy = (0.85 * ramp(compression, 0.72, 4.8)
                + 0.75 * ramp(front_energy, 0.72, 1.8))
            .min(1.)
                * depth_gate;
            [c.h, foam_coverage(x, z, cell_size, energy)]
        })
        .collect()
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
            let samples = surface_samples(l.sim.cells(), n as usize);
            let field = ctx.device().create_texture_with_data(
                ctx.queue(),
                &wgpu::TextureDescriptor {
                    label: Some("fluid.height_whitewater"),
                    size: wgpu::Extent3d {
                        width: n,
                        height: n,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rg32Float,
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

#[cfg(test)]
mod surface_tests {
    use super::*;
    use cell_fluid::Cell;

    #[test]
    fn whitewater_responds_to_convergence_not_uniform_speed() {
        let wet = Cell {
            h: 0.3,
            u: 5.,
            ..Default::default()
        };
        let mut cells = vec![wet; 64];
        assert!(surface_samples(&cells, 8).iter().all(|p| *p == [0.3, 0.]));
        let c = 36;
        cells[c - 1].u = 3.;
        cells[c + 1].u = -3.;
        assert!(surface_samples(&cells, 8)[c][1] > 0.18);
        cells[c - 1].u = -3.;
        cells[c + 1].u = 3.;
        assert_eq!(surface_samples(&cells, 8)[c][1], 0.);
        cells[c].solid = true;
        assert_eq!(surface_samples(&cells, 8)[c], [-1., 0.]);
        cells[c].solid = false;
        cells[c].h = 0.;
        assert_eq!(surface_samples(&cells, 8)[c], [0., 0.]);
    }

    #[test]
    fn whitewater_front_requires_fast_flow_toward_an_open_dry_cell() {
        let mut cells = vec![
            Cell {
                h: 0.09,
                u: 2.8,
                ..Default::default()
            };
            64
        ];
        let c = 36;
        cells[c + 1].h = 0.;
        assert!(surface_samples(&cells, 8)[c][1] > 0.35);
        cells[c + 1].solid = true;
        assert_eq!(surface_samples(&cells, 8)[c][1], 0.);
        cells[c + 1].solid = false;
        for q in &mut cells {
            q.u = -2.8;
        }
        assert_eq!(surface_samples(&cells, 8)[c][1], 0.);
    }
}
