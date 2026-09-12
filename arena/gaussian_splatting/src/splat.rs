//! Instanced anisotropic Gaussian rasterization into Cell's linear overlay pass.
use crate::data::Gaussian;
use bytemuck::{Pod, Zeroable};
use render::{RenderContext, three_d::StaticCamera};
use std::sync::Arc;
use web_time::Instant;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuGaussian {
    center_opacity: [f32; 4],
    covariance_a: [f32; 4],
    covariance_b: [f32; 4],
    color: [f32; 4],
}

/// Six unique entries: xx, xy, xz, yy, yz, zz. Quaternion is normalized xyzw.
pub fn covariance(g: &Gaussian) -> [f32; 6] {
    let [x, y, z, w] = g.rotation;
    let r = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    let c = |a: usize, b: usize| {
        (0..3)
            .map(|i| r[a][i] * r[b][i] * g.scale[i] * g.scale[i])
            .sum()
    };
    [c(0, 0), c(0, 1), c(0, 2), c(1, 1), c(1, 2), c(2, 2)]
}

#[derive(Clone, Copy, Debug)]
pub struct SplatSettings {
    pub mip_filter: bool,
    pub opacity: f32,
    pub scale: f32,
}
impl Default for SplatSettings {
    fn default() -> Self {
        Self {
            mip_filter: true,
            opacity: 1.,
            scale: 1.,
        }
    }
}
#[derive(Default, Clone, Copy, Debug)]
pub struct SplatStats {
    pub point_count: usize,
    pub gpu_bytes: u64,
    pub sort_ms: f64,
    pub sort_upload_bytes: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    matrix: [[f32; 4]; 4],
    origin: [f32; 4],
    viewport: [f32; 4],
    settings: [f32; 4],
}

/// Each prepared binding owns its immutable uniform and index resources. Encoding two
/// views before submission cannot overwrite the first view's camera or ordering.
pub struct PreparedSplats {
    binding: wgpu::BindGroup,
    count: u32,
}
pub struct SplatRenderer {
    device: Arc<wgpu::Device>,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    cloud: wgpu::Buffer,
    centers: Vec<[f32; 3]>,
    sorted: Option<([f64; 3], wgpu::Buffer)>,
    pub stats: SplatStats,
}
impl SplatRenderer {
    pub fn new(context: &RenderContext<'_>, gaussians: &[Gaussian]) -> Result<Self, String> {
        let device = context.shared_device();
        let bytes = gaussians
            .len()
            .checked_mul(64)
            .ok_or("Gaussian size overflow")?;
        if gaussians.is_empty()
            || device.limits().max_storage_buffers_per_shader_stage < 2
            || gaussians.len() > 2_000_000
            || bytes as u64 > device.limits().max_buffer_size
            || bytes as u64 > u64::from(device.limits().max_storage_buffer_binding_size)
        {
            return Err("模型超出本设备的 Gaussian 缓冲预算".into());
        }
        let mut packed = Vec::with_capacity(gaussians.len());
        for g in gaussians {
            let c = covariance(g);
            let quaternion_norm: f32 = g.rotation.iter().map(|v| v * v).sum();
            if !g
                .position
                .iter()
                .chain(g.scale.iter())
                .chain(g.rotation.iter())
                .chain(g.color.iter())
                .chain(c.iter())
                .all(|v| v.is_finite())
                || g.scale.iter().any(|v| *v <= 0.)
                || g.color.iter().any(|v| !(0. ..=1.).contains(v))
                || (quaternion_norm - 1.).abs() > 1e-3
            {
                return Err("非法 Gaussian 参数".into());
            }
            packed.push(GpuGaussian {
                center_opacity: [g.position[0], g.position[1], g.position[2], g.color[3]],
                covariance_a: [c[0], c[1], c[2], c[3]],
                covariance_b: [c[4], c[5], 0., 0.],
                color: [g.color[0], g.color[1], g.color[2], 0.],
            });
        }
        let cloud = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Gaussian immutable covariance cloud"),
            contents: bytemuck::cast_slice(&packed),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let entries = [
            (
                0,
                wgpu::BufferBindingType::Uniform,
                Some(std::mem::size_of::<Uniform>() as u64),
            ),
            (
                1,
                wgpu::BufferBindingType::Storage { read_only: true },
                None,
            ),
            (
                2,
                wgpu::BufferBindingType::Storage { read_only: true },
                None,
            ),
        ]
        .map(|(binding, ty, min)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: min.and_then(wgpu::BufferSize::new),
            },
            count: None,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Gaussian bindings"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Gaussian layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Anisotropic Gaussian splats"),
            source: wgpu::ShaderSource::Wgsl(include_str!("splat.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Gaussian linear premultiplied overlay"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            device,
            pipeline,
            layout,
            cloud,
            centers: gaussians.iter().map(|g| g.position).collect(),
            sorted: None,
            stats: SplatStats {
                point_count: gaussians.len(),
                gpu_bytes: bytes as u64,
                ..Default::default()
            },
        })
    }

    pub fn prepare(
        &mut self,
        camera: StaticCamera,
        size: (u32, u32),
        settings: SplatSettings,
    ) -> Result<PreparedSplats, String> {
        if size.0 == 0
            || size.1 == 0
            || !camera
                .view_projection
                .iter()
                .flatten()
                .all(|v| v.is_finite())
            || camera.origin.iter().any(|v| !(*v as f32).is_finite())
            || (camera.forward.iter().map(|v| v * v).sum::<f64>() - 1.).abs() > 1e-3
            || !camera
                .origin
                .iter()
                .chain(camera.forward.iter())
                .all(|v| v.is_finite())
            || !settings.opacity.is_finite()
            || !(0. ..=2.).contains(&settings.opacity)
            || !settings.scale.is_finite()
            || !(0.05..=4.).contains(&settings.scale)
        {
            return Err("非法相机或 Gaussian 预览参数".into());
        }
        self.stats.sort_upload_bytes = 0;
        // Translation and focal-length changes do not change the ordering of center depths.
        if self
            .sorted
            .as_ref()
            .is_none_or(|(forward, _)| *forward != camera.forward)
        {
            let start = Instant::now();
            let indices = depth_order(&self.centers, camera.forward);
            self.stats.sort_ms = start.elapsed().as_secs_f64() * 1000.;
            self.stats.sort_upload_bytes = (indices.len() * 4) as u64;
            self.stats.gpu_bytes = (self.centers.len() * 68) as u64;
            let buffer = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Gaussian immutable per-direction depth order"),
                    contents: bytemuck::cast_slice(&indices),
                    usage: wgpu::BufferUsages::STORAGE,
                });
            self.sorted = Some((camera.forward, buffer));
        }
        let uniform = Uniform {
            matrix: camera.view_projection,
            origin: [
                camera.origin[0] as f32,
                camera.origin[1] as f32,
                camera.origin[2] as f32,
                0.,
            ],
            viewport: [
                size.0 as f32,
                size.1 as f32,
                if settings.mip_filter { 0.1 } else { 0.3 },
                settings.opacity,
            ],
            settings: [
                if settings.mip_filter { 1. } else { 0. },
                settings.scale,
                0.,
                0.,
            ],
        };
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Gaussian immutable per-view projection"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Gaussian prepared view"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.cloud.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.sorted.as_ref().unwrap().1.as_entire_binding(),
                },
            ],
        });
        Ok(PreparedSplats {
            binding,
            count: self.centers.len() as u32,
        })
    }
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, prepared: &PreparedSplats) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &prepared.binding, &[]);
        pass.draw(0..4, 0..prepared.count);
    }
}

/// Stable 16-bit counting sort. This is center-depth approximation, not per-pixel sorting.
pub fn depth_order(centers: &[[f32; 3]], forward: [f64; 3]) -> Vec<u32> {
    if centers.is_empty() {
        return vec![];
    }
    let depths: Vec<f64> = centers
        .iter()
        .map(|p| (0..3).map(|i| f64::from(p[i]) * forward[i]).sum())
        .collect();
    let lo = depths.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = depths.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if hi - lo <= f64::EPSILON {
        return (0..centers.len() as u32).collect();
    }
    let mut counts = vec![0usize; 65536];
    let keys: Vec<usize> = depths
        .iter()
        .map(|z| (((hi - *z) / (hi - lo) * 65535.).clamp(0., 65535.)) as usize)
        .collect();
    for k in &keys {
        counts[*k] += 1;
    }
    let mut offset = 0;
    for n in &mut counts {
        let size = *n;
        *n = offset;
        offset += size;
    }
    let mut order = vec![0; centers.len()];
    for (i, k) in keys.into_iter().enumerate() {
        order[counts[k]] = i as u32;
        counts[k] += 1;
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covariance_rotates_anisotropy_without_losing_variance() {
        let mut g = Gaussian {
            position: [0.; 3],
            scale: [2., 1., 0.5],
            rotation: [0., 0., 0., 1.],
            color: [1.; 4],
        };
        assert_eq!(covariance(&g), [4., 0., 0., 1., 0., 0.25]);
        g.rotation = [
            0.,
            0.,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ];
        let c = covariance(&g);
        assert!((c[0] - 1.).abs() < 1e-5 && (c[3] - 4.).abs() < 1e-5 && c[1].abs() < 1e-5);
    }
    #[test]
    fn far_to_near_sort_reverses_with_camera_and_keeps_ties_stable() {
        let points = [[0., 0., 1.], [0., 0., 3.], [1., 0., 3.], [0., 0., 2.]];
        assert_eq!(depth_order(&points, [0., 0., 1.]), [1, 2, 3, 0]);
        assert_eq!(depth_order(&points, [0., 0., -1.]), [0, 3, 1, 2]);
        assert_eq!(depth_order(&points, [0., 1., 0.]), [0, 1, 2, 3]);
    }
}
