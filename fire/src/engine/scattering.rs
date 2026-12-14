//! Per-view incident fire lighting. The host selects lights after camera admission.
//! Each source supplies camera-relative position, range and linear RGB intensity
//! in the first three vec4s. The point records never cross the CPU.

pub mod transport;

use bytemuck::{Pod, Zeroable};

pub const MAX_SCATTER_LIGHTS: usize = 4;
const RECORD_BYTES: u64 = 3 * 16;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct ScatteringSpace {
    pub local_to_view: [[f32; 4]; 4],
    pub view_to_local: [[f32; 4]; 4],
    /// Perspective eye (w=1) or orthographic forward vector (w=0).
    pub eye: [f32; 4],
    pub tint: [f32; 4],
    /// Toward the dominant directional light, plus its RGB irradiance.
    pub sun: [f32; 4],
    pub irradiance: [f32; 4],
    /// Shadow multiplier, squared soft source radius, scene mode, one-based medium slot.
    pub attenuation: [f32; 4],
}

pub struct IncidentSource<'a> {
    pub buffer: &'a wgpu::Buffer,
    pub offset: u64,
    pub local: bool,
}

#[derive(Clone)]
pub struct ScatteringTarget(pub(super) wgpu::Buffer);

impl ScatteringTarget {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        Self(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("烟雾入射火光"),
            size: size_of::<ScatteringSpace>() as u64
                + 16
                + MAX_SCATTER_LIGHTS as u64 * RECORD_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }))
    }

    /// One volume renderer per view, using the same submission as the light reduction.
    pub fn encode<'a>(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        space: &ScatteringSpace,
        sources: impl Iterator<Item = IncidentSource<'a>>,
    ) {
        // 0 = unused, 1 = external, 2 = already tinted by this instance.
        let mut kinds = [0u32; MAX_SCATTER_LIGHTS];
        let offset = size_of::<ScatteringSpace>() as u64;
        for (slot, source) in sources.take(MAX_SCATTER_LIGHTS).enumerate() {
            kinds[slot] = if source.local { 2 } else { 1 };
            encoder.copy_buffer_to_buffer(
                source.buffer,
                source.offset,
                &self.0,
                offset + 16 + slot as u64 * RECORD_BYTES,
                RECORD_BYTES,
            );
        }
        queue.write_buffer(&self.0, 0, bytemuck::bytes_of(space));
        queue.write_buffer(&self.0, offset, bytemuck::bytes_of(&kinds));
    }
}
