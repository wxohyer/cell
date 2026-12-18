//! Shared, view-local smoke transport. No history or CPU readback. The two
//! radiance atlases alternate as source and destination across three dispatches.
use super::{Pod, ScatteringTarget, Zeroable};
use crate::library::smoke_shadow::{SmokeGrid, SmokePacker};

pub const MAX_MEDIA: usize = 4;
const EDGE: u32 = 32;
pub(crate) const COMMON: &str = concat!(
    include_str!("../shaders/point-projection.wgsl"),
    "\n",
    include_str!("../shaders/incident.wgsl"),
    "\n",
    include_str!("../shaders/transport-common.wgsl"),
);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Medium {
    pub to_grid: [[f32; 4]; 4],
    pub from_grid: [[f32; 4]; 4],
    pub size_shadow: [f32; 4],
    /// Linear single-scattering albedo including the volume material factor,
    /// then the extinction coefficient used for indirect paths.
    pub albedo_density: [f32; 4],
    pub soft_radius: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Media {
    info: [u32; 4],
    grids: [Medium; MAX_MEDIA],
}

#[derive(Clone)]
pub(crate) struct TransportInput {
    pub params: wgpu::Buffer,
    pub density: wgpu::TextureView,
    pub indirect: wgpu::TextureView,
}

fn atlas(
    device: &wgpu::Device,
    edge: u32,
    count: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("烟雾散射"),
            size: wgpu::Extent3d {
                width: edge,
                height: edge,
                depth_or_array_layers: edge * count,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

impl TransportInput {
    pub(crate) fn new(device: &wgpu::Device, count: u32) -> Self {
        let edge = if count == 0 { 1 } else { EDGE };
        Self {
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("烟雾散射区域"),
                size: size_of::<Media>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            density: atlas(
                device,
                edge,
                count.max(1),
                crate::library::smoke_shadow::smoke_atlas_format(device),
            ),
            indirect: atlas(device, edge, count.max(1), wgpu::TextureFormat::Rgba16Float),
        }
    }
}

pub struct SmokeTransport {
    device: wgpu::Device,
    packer: SmokePacker,
    sampler: wgpu::Sampler,
    pub(crate) input: TransportInput,
    scratch: wgpu::TextureView,
    kernels: [wgpu::ComputePipeline; 3],
    frame: Media,
    lights: Option<ScatteringTarget>,
}

impl SmokeTransport {
    pub fn new(device: &wgpu::Device) -> Self {
        let source = [COMMON, include_str!("../shaders/transport.wgsl")].join("\n");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("烟雾多次散射"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let kernels = ["inject", "secondOrder", "indirect"].map(|name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        Self {
            device: device.clone(),
            packer: SmokePacker::new(device),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            input: TransportInput::new(device, MAX_MEDIA as u32),
            scratch: atlas(
                device,
                EDGE,
                MAX_MEDIA as u32,
                wgpu::TextureFormat::Rgba16Float,
            ),
            kernels,
            frame: Media::zeroed(),
            lights: None,
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame = Media::zeroed();
        self.lights = None;
    }

    /// Add a participating medium and return its one-based shader identity.
    pub fn pack(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        grid: &SmokeGrid,
        medium: Medium,
    ) -> Option<u32> {
        let slot = self.frame.info[0];
        *self.frame.grids.get_mut(slot as usize)? = medium;
        self.packer.encode_slab(
            &self.device,
            encoder,
            grid,
            &self.sampler,
            &self.input.density,
            slot,
            EDGE,
        );
        self.frame.info[0] += 1;
        Some(slot + 1)
    }

    /// Every receiver has the same admitted view-space lights. Local tint
    /// compensation belongs to the final direct pass only.
    pub fn finish_frame(&mut self, queue: &wgpu::Queue, lights: ScatteringTarget, orders: u32) {
        self.frame.info[1] = orders.clamp(1, 3);
        queue.write_buffer(&self.input.params, 0, bytemuck::bytes_of(&self.frame));
        self.lights = Some(lights);
    }

    pub fn encode(&mut self, encoder: &mut wgpu::CommandEncoder) {
        use wgpu::BindingResource::{Sampler, TextureView};
        let Some(lights) = self.lights.take() else {
            return;
        };
        let orders = self.frame.info[1];
        if self.frame.info[0] == 0 || orders < 2 {
            return;
        }
        for (i, kernel) in self.kernels.iter().take(orders as usize).enumerate() {
            let output = if (i == 1) == (orders == 3) {
                &self.scratch
            } else {
                &self.input.indirect
            };
            let source = match i {
                0 => (18, lights.0.as_entire_binding()),
                1 if orders == 3 => (21, TextureView(&self.input.indirect)),
                _ => (21, TextureView(&self.scratch)),
            };
            let maps = lights.geometry();
            let mut entries = vec![
                (2, Sampler(&self.sampler)),
                (3, TextureView(output)),
                (19, self.input.params.as_entire_binding()),
                (20, TextureView(&self.input.density)),
                source,
            ];
            if i == 0 {
                entries.extend([
                    (22, TextureView(&maps.0)),
                    (23, TextureView(&maps.1)),
                    (24, Sampler(&lights.3)),
                ]);
            }
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("烟雾散射阶次"),
                layout: &kernel.get_bind_group_layout(0),
                entries: &entries
                    .into_iter()
                    .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                    .collect::<Vec<_>>(),
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("烟雾散射阶次"),
                timestamp_writes: None,
            });
            pass.set_pipeline(kernel);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(EDGE / 4, EDGE / 4, EDGE / 4 * self.frame.info[0]);
        }
    }
}
