//! Per-view incident fire lighting. The host selects lights after camera admission.
//! Each source supplies camera-relative position, range and linear RGB intensity
//! in the first three vec4s. The point records never cross the CPU.

pub mod transport;

use bytemuck::{Pod, Zeroable};

pub const POINT_PROJECTION: &str = include_str!("shaders/point-projection.wgsl");
pub const MAX_SCATTER_LIGHTS: usize = 4;
const RECORD_BYTES: u64 = 3 * 16;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct SceneLamp {
    pub position_kind: [f32; 4],
    pub direction_range: [f32; 4],
    pub color_intensity: [f32; 4],
    /// cos(inner), cos(outer), reserved, one-based shadow layer.
    pub cone: [f32; 4],
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct ScatteringSpace {
    pub lamps: [SceneLamp; 4],
    pub local_to_view: [[f32; 4]; 4],
    pub view_to_local: [[f32; 4]; 4],
    /// Perspective eye (w=1) or orthographic forward vector (w=0).
    pub eye: [f32; 4],
    pub shadow_matrix: [[f32; 4]; 4],
    pub shadow_params: [f32; 4],
    /// One-based indices into the six-face depth array. Zero means unshadowed.
    pub shadow_slots: [u32; 4],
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
pub struct ScatteringTarget(
    pub(super) wgpu::Buffer,
    std::sync::Arc<std::sync::Mutex<Option<DepthViews>>>,
    pub(super) DepthViews,
    pub(super) wgpu::Sampler,
);

#[derive(Clone, PartialEq)]
pub(super) struct DepthViews(pub wgpu::TextureView, pub wgpu::TextureView);

impl ScatteringTarget {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let empty = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("烟雾无几何投影"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let fallback = DepthViews(
            empty.create_view(&Default::default()),
            empty.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self(
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("烟雾入射火光"),
                size: size_of::<ScatteringSpace>() as u64
                    + 16
                    + MAX_SCATTER_LIGHTS as u64 * RECORD_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            Default::default(),
            fallback,
            sampler,
        )
    }

    /// The renderer selects maps after the volume preview is prepared. Share only
    /// the final texture views with the sparse and diffuse passes of this frame.
    pub fn set_geometry(&self, maps: Option<(&wgpu::TextureView, &wgpu::TextureView)>) {
        *self.1.lock().expect("shadow views") = maps.map(|(a, b)| DepthViews(a.clone(), b.clone()));
    }

    pub(super) fn geometry(&self) -> DepthViews {
        self.1
            .lock()
            .expect("shadow views")
            .clone()
            .unwrap_or_else(|| self.2.clone())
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
