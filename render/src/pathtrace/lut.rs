//! Device-shared GPU lookup tables:
//! 1. `TurquinLut`: `32 × 32 × 31` `Rgba16Float` 3D multiscatter directional albedo LUT,
//!    initialized once per `DeviceResources` via a single GPU compute dispatch (< 0.5 ms).
//! 2. `BlueNoiseLut`: `64 × 64` `Rgba8Unorm` spatiotemporally decorrelated R2/golden-ratio dither
//!    texture for low-discrepancy dithered Sobol sampling.
use crate::core::device_resources::DeviceResources;
use std::sync::Arc;

pub const TURQUIN_LUT_WIDTH: u32 = 32;
pub const TURQUIN_LUT_HEIGHT: u32 = 32;
pub const TURQUIN_LUT_DEPTH: u32 = 31;
pub const BLUE_NOISE_DIM: u32 = 64;

pub(crate) struct SharedTraceLuts {
    pub turquin_view: wgpu::TextureView,
    pub blue_noise_view: wgpu::TextureView,
    pub linear_clamp_sampler: wgpu::Sampler,
}

impl SharedTraceLuts {
    pub fn acquire(domain: &DeviceResources) -> Arc<Self> {
        let device = domain.device().clone();
        let queue = domain.queue().clone();
        domain.shared(move || Self::create(&device, &queue))
    }

    fn create(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let turquin_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.turquin_lut"),
            size: wgpu::Extent3d {
                width: TURQUIN_LUT_WIDTH,
                height: TURQUIN_LUT_HEIGHT,
                depth_or_array_layers: TURQUIN_LUT_DEPTH,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let storage_view = turquin_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.pathtrace.turquin_lut.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/turquin_lut.wgsl").into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.pathtrace.turquin_lut.bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba16Float,
                    view_dimension: wgpu::TextureViewDimension::D3,
                },
                count: None,
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.pathtrace.turquin_lut.pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("render.pathtrace.turquin_lut.pipeline"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("generate_turquin_lut"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.pathtrace.turquin_lut.bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&storage_view),
            }],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("render.pathtrace.turquin_lut.init"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("render.pathtrace.turquin_lut.pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(
                TURQUIN_LUT_WIDTH.div_ceil(8),
                TURQUIN_LUT_HEIGHT.div_ceil(8),
                TURQUIN_LUT_DEPTH,
            );
        }
        queue.submit(Some(encoder.finish()));

        // Deterministic 64 × 64 4-channel Blue-Noise / R2 + Interleaved Gradient Noise dither tile.
        let mut bn_bytes = vec![0u8; (BLUE_NOISE_DIM * BLUE_NOISE_DIM * 4) as usize];
        for y in 0..BLUE_NOISE_DIM {
            for x in 0..BLUE_NOISE_DIM {
                let idx = ((y * BLUE_NOISE_DIM + x) * 4) as usize;
                let fx = x as f64 + 0.5;
                let fy = y as f64 + 0.5;
                // Interleaved gradient noise + R2 quasi-random spatial dither across 4 channels.
                let ign0 = (52.9829189 * (0.06711056 * fx + 0.00583715 * fy).fract()).fract();
                let ign1 = (52.9829189
                    * (0.06711056 * (fy + 17.0) + 0.00583715 * (fx + 31.0)).fract())
                .fract();
                let r2_a = (0.7548776662466927 * fx + 0.5698402909980532 * fy).fract();
                let r2_b =
                    (0.5698402909980532 * fx + 0.7548776662466927 * fy + 0.38196601125).fract();
                // Triangular-remap mix for blue-spectrum high-frequency energy concentration.
                let c0 = (ign0 + r2_a * 0.5).fract();
                let c1 = (ign1 + r2_b * 0.5).fract();
                let c2 = (c0 + 0.6180339887498949).fract();
                let c3 = (c1 + 0.6180339887498949).fract();
                bn_bytes[idx] = (c0 * 255.0).round() as u8;
                bn_bytes[idx + 1] = (c1 * 255.0).round() as u8;
                bn_bytes[idx + 2] = (c2 * 255.0).round() as u8;
                bn_bytes[idx + 3] = (c3 * 255.0).round() as u8;
            }
        }
        let blue_noise_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.blue_noise"),
            size: wgpu::Extent3d {
                width: BLUE_NOISE_DIM,
                height: BLUE_NOISE_DIM,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &blue_noise_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bn_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(BLUE_NOISE_DIM * 4),
                rows_per_image: Some(BLUE_NOISE_DIM),
            },
            wgpu::Extent3d {
                width: BLUE_NOISE_DIM,
                height: BLUE_NOISE_DIM,
                depth_or_array_layers: 1,
            },
        );

        let linear_clamp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.pathtrace.lut_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        Self {
            turquin_view: turquin_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            blue_noise_view: blue_noise_tex.create_view(&wgpu::TextureViewDescriptor::default()),
            linear_clamp_sampler,
        }
    }
}
