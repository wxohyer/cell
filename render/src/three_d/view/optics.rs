//! Optional scene-linear optical stages. Targets and leases live on one view.
//! No persistent author state or wall-clock dependency.
use super::*;
use cell_fire::library::scene_volume_renderer::{HeatSource, heat_shader_source};
use wgpu::{BindingResource as Binding, TextureFormat as Format, TextureUsages as Usage};

/// Host-only controls. Set heat_strength or smoke_detail to zero for an isolated
/// comparison. Bloom admission separately follows the resolved DisplayRequest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireOptics {
    pub heat_strength: f32,
    pub smoke_detail: f32,
    pub bloom_threshold: f32,
    pub bloom_knee: f32,
    pub bloom_intensity: f32,
}

impl Default for FireOptics {
    fn default() -> Self {
        Self {
            heat_strength: 0.65,
            smoke_detail: 0.12,
            bloom_threshold: 1.,
            bloom_knee: 0.5,
            bloom_intensity: 0.12,
        }
    }
}

impl FireOptics {
    pub fn bounded(self) -> Self {
        let nonnegative = |value: f32, max| {
            if value.is_finite() {
                value.clamp(0., max)
            } else {
                0.
            }
        };
        let threshold = nonnegative(self.bloom_threshold, 64.);
        Self {
            heat_strength: nonnegative(self.heat_strength, 2.),
            smoke_detail: nonnegative(self.smoke_detail, 0.25),
            bloom_threshold: threshold,
            bloom_knee: nonnegative(self.bloom_knee, threshold),
            bloom_intensity: nonnegative(self.bloom_intensity, 1.),
        }
    }
}

impl StaticSceneView {
    pub fn set_fire_optics(&mut self, optics: FireOptics) {
        self.optics = optics.bounded();
    }
    pub fn fire_optics(&self) -> FireOptics {
        self.optics
    }
    pub fn set_bloom(&mut self, enabled: bool) {
        self.bloom_enabled = enabled;
    }
}

type Size = (u32, u32);
const HEAT_UNIFORM_BYTES: u64 = 80;
const BLOOM_UNIFORM_BYTES: u64 = 32;
fn half((w, h): Size) -> Size {
    (w.div_ceil(2), h.div_ceil(2))
}
fn pixels((w, h): Size) -> u64 {
    u64::from(w) * u64::from(h)
}

pub(super) fn heat_bytes(size: Size) -> u64 {
    pixels(size) * 10 + HEAT_UNIFORM_BYTES * crate::fire_scene::MAX_SCENE_FIRE_SYSTEMS as u64
}
pub(super) fn bloom_bytes(size: Size) -> u64 {
    pixels(half(size)) * 8 + BLOOM_UNIFORM_BYTES
}

fn image(
    device: &wgpu::Device,
    label: &'static str,
    size: Size,
    format: Format,
    usage: Usage,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | Usage::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn pipeline(
    device: &wgpu::Device,
    name: &'static str,
    source: &str,
    layout: Option<&wgpu::PipelineLayout>,
    format: Format,
    additive: bool,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(name),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("fullscreen"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(name),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: additive.then_some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        operation: wgpu::BlendOperation::Add,
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                }),
                write_mask: if format == Format::R16Float {
                    wgpu::ColorWrites::RED
                } else {
                    wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE
                },
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn binding(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    entries: &[(u32, Binding<'_>)],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene.optics"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries
            .iter()
            .map(|(binding, resource)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: resource.clone(),
            })
            .collect::<Vec<_>>(),
    })
}

fn draw(
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    groups: &[wgpu::BindGroup],
    clear: bool,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("scene.optics"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: destination,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: if clear {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    for group in groups {
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

const POST: &str = include_str!("optics.wgsl");

pub(super) struct Heat {
    pub size: Size,
    background: wgpu::TextureView,
    field: wgpu::TextureView,
    sampler: wgpu::Sampler,
    project: wgpu::RenderPipeline,
    refract: wgpu::RenderPipeline,
}

impl Heat {
    pub fn new(device: &wgpu::Device, size: Size) -> Self {
        // The directory uses non-filterable R32Float / RGBA32Float.
        use wgpu::{BindingType as B, TextureSampleType as S, TextureViewDimension as D};
        let entries = (0..6)
            .map(|binding| {
                let ty = match binding {
                    0 => B::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    4 => B::Sampler(wgpu::SamplerBindingType::Filtering),
                    _ => B::Texture {
                        sample_type: if binding == 5 {
                            S::Depth
                        } else {
                            S::Float {
                                filterable: binding == 1,
                            }
                        },
                        view_dimension: if binding == 1 { D::D3 } else { D::D2 },
                        multisampled: false,
                    },
                };
                wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty,
                    count: None,
                }
            })
            .collect::<Vec<_>>();
        let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene.heat.fields"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene.heat.layout"),
            bind_group_layouts: &[Some(&group)],
            immediate_size: 0,
        });
        Self {
            size,
            background: image(
                device,
                "scene.heat.snapshot",
                size,
                Format::Rgba16Float,
                Usage::COPY_DST,
            ),
            field: image(
                device,
                "scene.heat.projected",
                size,
                Format::R16Float,
                Usage::RENDER_ATTACHMENT,
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            project: pipeline(
                device,
                "projectHeat",
                &heat_shader_source(),
                Some(&layout),
                Format::R16Float,
                true,
            ),
            refract: pipeline(
                device,
                "refractHeat",
                POST,
                None,
                Format::Rgba16Float,
                false,
            ),
        }
    }

    pub fn project(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sources: &[HeatSource],
        depth: &wgpu::TextureView,
    ) {
        let groups = sources
            .iter()
            .map(|s| {
                let [a, b, c, d] = s.clip_to_local;
                let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("scene.heat.projection"),
                    usage: wgpu::BufferUsages::UNIFORM,
                    contents: bytemuck::bytes_of(&[a, b, c, d, s.grid]),
                });
                binding(
                    device,
                    &self.project,
                    &[
                        (0, params.as_entire_binding()),
                        (1, Binding::TextureView(&s.field)),
                        (2, Binding::TextureView(&s.pages)),
                        (3, Binding::TextureView(&s.boxes)),
                        (4, Binding::Sampler(&self.sampler)),
                        (5, Binding::TextureView(depth)),
                    ],
                )
            })
            .collect::<Vec<_>>();
        draw(encoder, &self.field, &self.project, &groups, true);
    }

    pub fn snapshot(&self, encoder: &mut wgpu::CommandEncoder, hdr: &wgpu::TextureView) {
        encoder.copy_texture_to_texture(
            hdr.texture().as_image_copy(),
            self.background.texture().as_image_copy(),
            self.background.texture().size(),
        );
    }
    pub fn refract(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        let group = binding(
            device,
            &self.refract,
            &[
                (0, Binding::TextureView(&self.background)),
                (2, Binding::TextureView(&self.field)),
                (3, Binding::TextureView(depth)),
            ],
        );
        draw(encoder, hdr, &self.refract, &[group], false);
    }
}

pub(super) struct Bloom {
    pub size: Size,
    highlights: wgpu::TextureView,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
}
impl Bloom {
    pub fn new(device: &wgpu::Device, size: Size) -> Self {
        Self {
            size,
            highlights: image(
                device,
                "scene.bloom.half",
                half(size),
                Format::Rgba16Float,
                Usage::RENDER_ATTACHMENT,
            ),
            down: pipeline(device, "bright", POST, None, Format::Rgba16Float, false),
            up: pipeline(device, "glow", POST, None, Format::Rgba16Float, true),
        }
    }

    pub fn params(
        &self,
        device: &wgpu::Device,
        optics: FireOptics,
        rect: Option<[f32; 4]>,
    ) -> wgpu::Buffer {
        let rect = rect.unwrap_or([0., 0., self.size.0 as f32, self.size.1 as f32]);
        let curve = [
            optics.bloom_threshold,
            optics.bloom_knee,
            optics.bloom_intensity,
            0.,
        ];
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene.bloom.parameters"),
            usage: wgpu::BufferUsages::UNIFORM,
            contents: bytemuck::bytes_of(&[rect, curve]),
        })
    }

    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        params: &wgpu::Buffer,
        down: bool,
    ) {
        let (pipeline, src, dst) = if down {
            (&self.down, hdr, &self.highlights)
        } else {
            (&self.up, &self.highlights, hdr)
        };
        let group = binding(
            device,
            pipeline,
            &[
                (0, Binding::TextureView(src)),
                (1, params.as_entire_binding()),
            ],
        );
        draw(encoder, dst, pipeline, &[group], down);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpu;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fire_optics_bound_host_controls_and_account_odd_sizes() {
        let controls = FireOptics {
            heat_strength: f32::INFINITY,
            smoke_detail: 1.,
            bloom_threshold: 0.25,
            bloom_knee: 3.,
            bloom_intensity: -2.,
        }
        .bounded();
        assert_eq!(controls.heat_strength, 0.);
        assert_eq!(controls.smoke_detail, 0.25);
        assert_eq!(controls.bloom_knee, 0.25);
        assert_eq!(controls.bloom_intensity, 0.);
        assert_eq!(bloom_bytes((5, 3)), 3 * 2 * 8 + 32);
        assert_eq!(
            heat_bytes((5, 3)),
            5 * 3 * 10 + 80 * crate::fire_scene::MAX_SCENE_FIRE_SYSTEMS as u64
        );
    }
}
