//! 路径追踪器 GPU 参数缓冲、降噪工作区与累积纹理目标资源封装。

use super::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct TraceParamsGpu {
    pub(super) cam_pos_ortho: [f32; 4],
    pub(super) cam_right_near: [f32; 4],
    pub(super) cam_up_far: [f32; 4],
    pub(super) cam_forward_clamp_dir: [f32; 4],
    pub(super) dims_tile: [u32; 4],
    pub(super) bounces: [u32; 4],
    pub(super) sampling_flags: [u32; 4],
    pub(super) env_and_clamp: [f32; 4],
    pub(super) env_cdf_info: [u32; 4],
    pub(super) light_offsets: [u32; 4],
    pub(super) light_tree_info: [u32; 4],
    pub(super) light_weights: [f32; 4],
    pub(super) shadow_catcher: [f32; 4],
    pub(super) dome_params: [f32; 4],
    pub(super) dome_center: [f32; 4],
    pub(super) pad: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct UtilityParamsGpu {
    pub(super) dims: [u32; 4],
    pub(super) chunk: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct ResolveParamsGpu {
    pub(super) sizes: [u32; 4],
    pub(super) modes: [u32; 4],
    pub(super) exposure: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct DenoiseParamsGpu {
    pub(super) dims_step: [u32; 4],
    pub(super) weights: [f32; 4],
}

pub(super) struct GpuDenoiseWorkspace {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) ping: ManagedTexture,
    pub(super) pong: ManagedTexture,
    pub(super) result_is_pong: bool,
    pub(super) cached_key: Option<(u32, u64, GpuDenoiseMode, u32)>,
}

impl GpuDenoiseWorkspace {
    pub(super) fn create(
        domain: &DeviceResources,
        consumer: &ConsumerLease,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let bytes_each = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(8))
            .ok_or("GPU denoise target byte overflow")?;
        let device = domain.device();
        let make = |label| -> Result<ManagedTexture, String> {
            let l = lease(domain, consumer, ResourceClass::ViewTarget, bytes_each)?;
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            Ok(ManagedTexture {
                texture,
                view,
                lease: l,
            })
        };
        Ok(Self {
            width,
            height,
            ping: make("render.pathtrace.denoise_ping")?,
            pong: make("render.pathtrace.denoise_pong")?,
            result_is_pong: false,
            cached_key: None,
        })
    }

    pub(super) fn pin_frame(&self, pins: &mut FramePins) -> Result<(), String> {
        pins.retain_resource(&self.ping.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.pong.lease)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(super) fn result_view(&self) -> &wgpu::TextureView {
        if self.result_is_pong {
            &self.pong.view
        } else {
            &self.ping.view
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct SnapshotPixelRecordGpu {
    pub(super) rgba: [f32; 4],
    pub(super) albedo_spp: [u32; 4],
    pub(super) normal_pad: [f32; 4],
    pub(super) catcher_pad: [f32; 4],
}

pub(super) struct ManagedBuffer {
    pub(super) buffer: wgpu::Buffer,
    pub(super) lease: ResourceLease,
}

pub(super) struct ManagedTexture {
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) lease: ResourceLease,
}

pub(super) struct AccumulationTargets {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) layers: u32,
    pub(super) output_tex: ManagedTexture,
    pub(super) sample_count_tex: ManagedTexture,
}

impl AccumulationTargets {
    pub(super) fn required_layers(debug_mode: u32, shadow_catcher: bool) -> u32 {
        if debug_mode != 0 {
            4
        } else if shadow_catcher {
            13
        } else {
            10
        }
    }

    pub(super) fn create(
        domain: &DeviceResources,
        consumer: &ConsumerLease,
        width: u32,
        height: u32,
        layers: u32,
    ) -> Result<Self, String> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err("Trace target dimensions must be in 1..=8192".into());
        }
        let device = domain.device();
        let output_bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(u64::from(layers) * 4))
            .ok_or("Trace output target byte overflow")?;
        let count_bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(4))
            .ok_or("Trace sample-count target byte overflow")?;

        let out_lease = lease(domain, consumer, ResourceClass::ViewTarget, output_bytes)?;
        let cnt_lease = lease(domain, consumer, ResourceClass::ViewTarget, count_bytes)?;

        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.output_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        let cnt_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("render.pathtrace.sample_count_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let cnt_view = cnt_tex.create_view(&wgpu::TextureViewDescriptor::default());

        Ok(Self {
            width,
            height,
            layers,
            output_tex: ManagedTexture {
                texture: out_tex,
                view: out_view,
                lease: out_lease,
            },
            sample_count_tex: ManagedTexture {
                texture: cnt_tex,
                view: cnt_view,
                lease: cnt_lease,
            },
        })
    }

    pub(super) fn pin_frame(&self, pins: &mut FramePins) -> Result<(), String> {
        pins.retain_resource(&self.output_tex.lease)
            .map_err(|e| e.to_string())?;
        pins.retain_resource(&self.sample_count_tex.lease)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

