//! A private premultiplied layer, two presentation slots and a half-rate motion pass.
//! All commands use the caller's encoder. No texture copy, readback or queue submission.
use super::{Binding, Frame, Layer, SimulationBackend, local_clip};
use crate::core::resource_budget::{PhysicalKey, ResourceClass, ResourceInfo, ResourceLease};
use cell_fire::{gpu_timing::GpuTiming, library::fire_simulation::FIXED_DT};
use std::sync::atomic::{AtomicU64, Ordering};
use wgpu::util::DeviceExt;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

struct Slot {
    premultiplied: wgpu::TextureView,
    opaque: wgpu::TextureView,
    motion: wgpu::TextureView,
}

pub(super) struct TemporalGpu {
    pub(super) size: [u32; 2],
    pub(super) lease: ResourceLease,
    pub(super) valid: bool,
    device: wgpu::Device,
    slots: [Slot; 2],
    front: usize,
    current: wgpu::TextureView,
    z: wgpu::TextureView,
    motion: wgpu::RenderPipeline,
    filter: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    timing: Option<GpuTiming>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Parameters {
    inverse: [[f32; 4]; 4],
    current: [[f32; 4]; 4],
    previous: [[f32; 4]; 4],
    grid: [f32; 4],
    frame: [f32; 4],
}

fn bytes([w, h]: [u32; 2]) -> Option<u64> {
    // Three RGBA16F and two opaque depths at full size; two motion targets and one depth at half.
    let full = u64::from(w) * u64::from(h);
    let half = u64::from(w.div_ceil(2)) * u64::from(h.div_ceil(2));
    full.checked_mul(32)?.checked_add(half.checked_mul(20)?)
}

impl TemporalGpu {
    pub(super) fn new(binding: &Binding, size: [u32; 2]) -> Option<Self> {
        let bytes = bytes(size)?;
        if bytes > binding.options.max_history_bytes || size.contains(&0) {
            return None;
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut digest = [0u8; 32];
        digest[..8].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_le_bytes());
        let mut representation = [0u8; 32];
        representation[..20].copy_from_slice(b"cell.fire.history.v1");
        let tx = binding.resources.allocation_transaction();
        let lease = binding
            .resources
            .budget()
            .reserve(
                &binding.consumer,
                PhysicalKey {
                    digest,
                    representation,
                },
                ResourceInfo {
                    class: ResourceClass::ViewTarget,
                    bytes,
                },
            )
            .ok()?
            .commit()
            .ok()?;
        drop(tx);
        let device = binding.resources.device();
        let texture = |label, format, divisor| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0].div_ceil(divisor),
                        height: size[1].div_ceil(divisor),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let slots = std::array::from_fn(|_| Slot {
            premultiplied: texture("fire.history.smoke", COLOR, 1),
            opaque: texture("fire.history.opaque", DEPTH, 1),
            motion: texture("fire.history.motion", COLOR, 2),
        });
        let current = texture("fire.history.current", COLOR, 1);
        let z = texture("fire.history.closest", DEPTH, 2);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("fire.history.sampler"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let motion = motion_pipeline(device);
        let filter = pipeline(
            device,
            "fire.history.resolve",
            include_str!("resolve.wgsl"),
            None,
            true,
        );
        let timing = GpuTiming::new(
            device,
            binding.resources.queue(),
            &["烟火运动", "烟火重投影"],
        );
        Some(Self {
            size,
            lease,
            valid: false,
            device: device.clone(),
            slots,
            front: 0,
            current,
            z,
            motion,
            filter,
            sampler,
            timing,
        })
    }

    pub(super) fn begin(&mut self, encoder: &mut wgpu::CommandEncoder) -> wgpu::TextureView {
        if let Some(timing) = &mut self.timing {
            timing.begin();
        }
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fire.history.clear"),
            color_attachments: &[Some(attachment(&self.current, false))],
            ..Default::default()
        }));
        self.current.clone()
    }

    pub(super) fn presented(&mut self) {
        self.front ^= 1;
        self.valid = true;
        if let Some(timing) = &mut self.timing {
            timing.submitted();
        }
    }

    fn motion_group(
        &self,
        depth: &wgpu::TextureView,
        layer: &Layer,
        now: &Frame,
        previous: Option<&Frame>,
    ) -> Option<wgpu::BindGroup> {
        let (record, stats) = now.find(layer)?;
        if !record.visible {
            return None;
        }
        let solver = layer.gpu.solver()?;
        let source = solver.render_source();
        if source.boxes.is_empty() {
            return None;
        }
        let (pages, boxes) = layer.gpu.motion_directory()?;
        let current = local_clip(now.camera, &layer.draw)?;
        let inverse = crate::fire_preview::scene_projection(now.camera, layer.draw.local_to_world)
            .ok()?
            .0;
        let (past, dt) = if let Some(prev) = previous
            && let Some((r, old)) = prev.find(layer)
        {
            (
                local_clip(prev.camera, &r.draw)?,
                (stats.simulation_step - old.simulation_step) as f32 * FIXED_DT as f32,
            )
        } else {
            (current, 0.)
        };
        let grid = layer.scene.grid();
        let params = Parameters {
            inverse,
            current: current.to_cols_array_2d(),
            previous: past.to_cols_array_2d(),
            grid: [
                grid.voxel_size,
                source.brick_cells.ilog2() as f32,
                grid.smoke_divisor as u32 as f32,
                grid.velocity_divisor as u32 as f32,
            ],
            frame: [
                self.size[0].div_ceil(2) as f32,
                self.size[1].div_ceil(2) as f32,
                source.boxes.len() as f32,
                dt,
            ],
        };
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fire.history.mapping"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let [pages, boxes, fields, smoke, velocity] =
            [pages, boxes, source.field, source.smoke, solver.velocity()]
                .map(|t| t.create_view(&Default::default()));
        use wgpu::BindingResource::{Sampler, TextureView as View};
        Some(group(
            &self.device,
            &self.motion,
            &[
                buffer.as_entire_binding(),
                View(&pages),
                View(&boxes),
                View(&fields),
                View(&smoke),
                View(&velocity),
                View(depth),
                Sampler(&self.sampler),
            ],
        ))
    }

    pub(super) fn resolve(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        layers: &[Layer],
        now: &Frame,
        previous: Option<&Frame>,
    ) {
        let next = &self.slots[self.front ^ 1];
        let previous = previous.filter(|_| self.valid && now.stats.history_reset.is_none());
        // Deterministic tie break when two projected depth samples coincide.
        let mut layers = layers.iter().collect::<Vec<_>>();
        layers.sort_by_key(|l| (l.instance, &l.draw.system));
        let groups = layers
            .into_iter()
            .filter_map(|l| self.motion_group(depth, l, now, previous))
            .collect::<Vec<_>>();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fire.history.motion"),
                color_attachments: &[Some(attachment(&next.motion, false))],
                depth_stencil_attachment: Some(depth_attachment(&self.z)),
                timestamp_writes: self.timing.as_ref().and_then(|t| t.render(0)),
                ..Default::default()
            });
            pass.set_pipeline(&self.motion);
            for group in &groups {
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.resolve_colors(encoder, hdr, depth, previous.is_some());
        if let Some(timing) = &mut self.timing {
            timing.finish(encoder);
        }
    }

    fn resolve_colors(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        history_valid: bool,
    ) {
        let last = &self.slots[self.front];
        let next = &self.slots[self.front ^ 1];
        let control = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("fire.history.control"),
                contents: bytemuck::bytes_of(&[u32::from(history_valid), 0, 0, 0]),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        use wgpu::BindingResource::{Sampler, TextureView as View};
        let binding = group(
            &self.device,
            &self.filter,
            &[
                control.as_entire_binding(),
                View(&self.current),
                View(&next.motion),
                View(depth),
                View(&last.premultiplied),
                View(&last.motion),
                View(&last.opaque),
                Sampler(&self.sampler),
            ],
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fire.history.resolve"),
            color_attachments: &[
                Some(attachment(&next.premultiplied, false)),
                Some(attachment(hdr, true)),
            ],
            depth_stencil_attachment: Some(depth_attachment(&next.opaque)),
            timestamp_writes: self.timing.as_ref().and_then(|t| t.render(1)),
            ..Default::default()
        });
        pass.set_pipeline(&self.filter);
        pass.set_bind_group(0, &binding, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn attachment(view: &wgpu::TextureView, preserve: bool) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: if preserve {
                wgpu::LoadOp::Load
            } else {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            },
            store: wgpu::StoreOp::Store,
        },
    }
}

fn depth_attachment(view: &wgpu::TextureView) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.),
            store: wgpu::StoreOp::Store,
        }),
        stencil_ops: None,
    }
}

fn group(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    bindings: &[wgpu::BindingResource<'_>],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("fire.history.inputs"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &bindings
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect::<Vec<_>>(),
    })
}

fn motion_pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    use wgpu::{BindingType as B, TextureSampleType as T, TextureViewDimension as D};
    let entries = (0..8)
        .map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: match binding {
                0 => B::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                7 => B::Sampler(wgpu::SamplerBindingType::Filtering),
                _ => B::Texture {
                    multisampled: false,
                    sample_type: match binding {
                        1 | 2 => T::Float { filterable: false },
                        6 => T::Depth,
                        _ => T::Float { filterable: true },
                    },
                    view_dimension: if matches!(binding, 3..=5) {
                        D::D3
                    } else {
                        D::D2
                    },
                },
            },
        })
        .collect::<Vec<_>>();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("fire.history.motion"),
        entries: &entries,
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("fire.history.motion"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let shader = [
        cell_fire::engine::shader_sources::VOLUME_ADDRESSES,
        include_str!("motion.wgsl"),
    ]
    .join("\n");
    pipeline(device, "fire.history.motion", &shader, Some(&layout), false)
}

fn pipeline(
    device: &wgpu::Device,
    label: &'static str,
    source: &str,
    layout: Option<&wgpu::PipelineLayout>,
    resolve: bool,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let targets = [
        Some(wgpu::ColorTargetState {
            format: COLOR,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(wgpu::ColorTargetState {
            format: COLOR,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN | wgpu::ColorWrites::BLUE,
        }),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("fullscreen"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("main"),
            targets: &targets[..if resolve { 2 } else { 1 }],
            compilation_options: Default::default(),
        }),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(if resolve {
                wgpu::CompareFunction::Always
            } else {
                wgpu::CompareFunction::Less
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: Default::default(),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_temporal_budget_counts_odd_sized_color_motion_and_depth() {
        assert_eq!(bytes([3, 5]), Some(15 * 32 + 6 * 20));
        assert_eq!(bytes([u32::MAX; 2]), None);
        assert!(bytes([1920, 1080]).unwrap() < 128 << 20);
        assert!(bytes([3840, 2160]).unwrap() > 128 << 20);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "gpu_tests.rs"]
mod gpu_tests;
