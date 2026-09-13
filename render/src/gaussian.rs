//! Anisotropic Gaussian splats composed into a host-owned linear scene render pass.
//! Hosts call `prepare` only when the frozen cloud/camera changes. No device creation or submission.
use cell_3d::gaussian::{GaussianCloud, MAX_GAUSSIANS};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GaussianCamera {
    /// Column-major, WebGPU depth 0..1, operating on origin-relative positions.
    pub view_projection: [[f32; 4]; 4],
    pub origin: [f64; 3],
    /// Eye relative to origin; forward is a world-space unit direction.
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub viewport: [u32; 2],
}
#[derive(Debug, thiserror::Error)]
pub enum GaussianRenderError {
    #[error("Gaussian camera or relative coordinate is non-finite or invalid")]
    InvalidCamera,
    #[error("Gaussian GPU buffer exceeds device or 500000-splat budget")]
    Budget,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    view_projection: [[f32; 4]; 4],
    viewport: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    center_opacity: [f32; 4],
    covariance_a: [f32; 4],
    covariance_b: [f32; 4],
    color: [f32; 4],
}
pub struct GaussianRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    capacity: u64,
    count: u32,
}
impl GaussianRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gaussian.camera.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gaussian.camera"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gaussian.camera.bind"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gaussian.ellipse"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gaussian.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gaussian.pipeline.layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes =
            wgpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gaussian.elliptical.radiance"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_format.map(|format| wgpu::DepthStencilState {
                format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let instances = instance_buffer(device, 64);
        Self {
            pipeline,
            uniform,
            bind_group,
            instances,
            capacity: 64,
            count: 0,
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cloud: &GaussianCloud,
        camera: GaussianCamera,
    ) -> Result<(), GaussianRenderError> {
        self.count = 0;
        validate_camera(camera)?;
        let bytes = (cloud.len() as u64)
            .checked_mul(64)
            .ok_or(GaussianRenderError::Budget)?;
        if cloud.len() > MAX_GAUSSIANS || bytes > device.limits().max_buffer_size {
            return Err(GaussianRenderError::Budget);
        }
        let ordered = ordered_instances(cloud, camera)?;
        if bytes > self.capacity {
            self.instances = instance_buffer(device, bytes);
            self.capacity = bytes;
        }
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&Uniform {
                view_projection: camera.view_projection,
                viewport: [camera.viewport[0] as f32, camera.viewport[1] as f32, 0., 0.],
            }),
        );
        if !ordered.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&ordered));
        }
        self.count = ordered.len() as u32;
        Ok(())
    }
    /// Requires the same target format/depth format and single-sampling as `new`.
    /// The host must compose this before its scene tone map, after opaque geometry/floor.
    pub fn encode_in_linear_pass(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..self.count);
    }
    pub fn visible_count(&self) -> u32 {
        self.count
    }
    pub fn instance_bytes(&self) -> u64 {
        self.capacity
    }
}
fn instance_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gaussian.sorted.instances"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
fn validate_camera(camera: GaussianCamera) -> Result<(), GaussianRenderError> {
    let norm = camera.forward.iter().map(|v| v * v).sum::<f32>();
    if !camera
        .view_projection
        .iter()
        .flatten()
        .chain(camera.eye.iter())
        .chain(camera.forward.iter())
        .all(|v| v.is_finite())
        || !camera.origin.iter().all(|v| v.is_finite())
        || (norm - 1.).abs() > 1e-4
        || camera.viewport.contains(&0)
        || camera.viewport.iter().any(|v| *v > 8192)
    {
        return Err(GaussianRenderError::InvalidCamera);
    }
    Ok(())
}
fn ordered_instances(
    cloud: &GaussianCloud,
    camera: GaussianCamera,
) -> Result<Vec<Instance>, GaussianRenderError> {
    let mut order = Vec::with_capacity(cloud.len());
    for (index, splat) in cloud.splats().iter().enumerate() {
        let position: [f32; 3] =
            std::array::from_fn(|i| (splat.position[i] as f64 - camera.origin[i]) as f32);
        if !position.iter().all(|v| v.is_finite() && v.abs() <= 1e15) {
            return Err(GaussianRenderError::InvalidCamera);
        }
        let depth = (0..3)
            .map(|i| (position[i] - camera.eye[i]) * camera.forward[i])
            .sum::<f32>();
        if depth > 0. && splat.opacity >= 1. / 255. {
            order.push((index, depth, position));
        }
    }
    order.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(order
        .into_iter()
        .map(|(index, _, position)| {
            let splat = &cloud.splats()[index];
            let delta: [f32; 3] = std::array::from_fn(|i| position[i] - camera.eye[i]);
            let length = delta.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
            let rgb = splat
                .color(cloud.sh_degree(), delta.map(|v| v / length))
                .map(srgb_to_linear);
            let cov = splat.covariance();
            Instance {
                center_opacity: [position[0], position[1], position[2], splat.opacity],
                covariance_a: [cov[0], cov[1], cov[2], cov[3]],
                covariance_b: [cov[4], cov[5], 0., 0.],
                color: [rgb[0], rgb[1], rgb[2], 1.],
            }
        })
        .collect())
}
fn srgb_to_linear(value: f32) -> f32 {
    let v = value.clamp(0., 1.);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::gaussian::{GaussianSplat, SH_DC};
    fn point(z: f32, rgb: [f32; 3]) -> GaussianSplat {
        let mut sh = [[0.; 3]; 16];
        sh[0] = rgb.map(|v| (v - 0.5) / SH_DC);
        GaussianSplat {
            position: [0., 0., z],
            scale: [0.15, 0.04, 0.03],
            rotation_wxyz: [1., 0., 0., 0.],
            opacity: 0.8,
            sh,
        }
    }
    fn camera() -> GaussianCamera {
        GaussianCamera {
            view_projection: [
                [1., 0., 0., 0.],
                [0., 1., 0., 0.],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
            origin: [0.; 3],
            eye: [0.; 3],
            forward: [0., 0., 1.],
            viewport: [64, 64],
        }
    }
    #[test]
    fn camera_sort_reverses_with_view_and_converts_display_rgb_to_linear() {
        let cloud =
            GaussianCloud::new(vec![point(0.2, [0.5, 0., 0.]), point(0.8, [0., 0., 1.])], 0)
                .unwrap();
        let front = ordered_instances(&cloud, camera()).unwrap();
        assert_eq!(front[0].center_opacity[2], 0.8);
        assert!((front[1].color[0] - 0.214_041).abs() < 1e-5);
        let mut back = camera();
        back.eye = [0., 0., 1.];
        back.forward = [0., 0., -1.];
        let reversed = ordered_instances(&cloud, back).unwrap();
        assert_eq!(reversed[0].center_opacity[2], 0.2);
        back.forward = [0.; 3];
        assert!(validate_camera(back).is_err());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires a real GPU adapter and pixel readback"]
    fn gaussian_gpu_ellipse_alpha_sort_and_depth_occlusion() {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&Default::default())
                .await
                .expect("Gaussian GPU regression needs an adapter");
            eprintln!("Gaussian GPU: {:?}", adapter.get_info());
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();
            let mut renderer = GaussianRenderer::new(
                &device,
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
            );
            let cloud =
                GaussianCloud::new(vec![point(0.2, [1., 0., 0.]), point(0.8, [0., 0., 1.])], 0)
                    .unwrap();
            renderer.prepare(&device, &queue, &cloud, camera()).unwrap();
            let pixels = read_pixels(&device, &queue, &renderer, 1.).await;
            let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
            assert!(
                at(32, 32)[0] > at(32, 32)[2] * 2,
                "near red must composite over far blue"
            );
            assert!(
                at(38, 32)[3] > 20,
                "ellipse must extend along its major axis"
            );
            assert_eq!(
                at(32, 39)[3],
                0,
                "anisotropic minor axis cannot be a circular point sprite"
            );
            assert!(
                at(32, 32)[3] > at(38, 32)[3],
                "Gaussian opacity must decay away from center"
            );
            image::save_buffer(
                std::env::temp_dir().join("cell-gaussian-ellipse.png"),
                &pixels,
                64,
                64,
                image::ColorType::Rgba8,
            )
            .unwrap();
            let hidden = read_pixels(&device, &queue, &renderer, 0.1).await;
            assert!(
                hidden.iter().all(|v| *v == 0),
                "opaque scene depth must hide splats"
            );
            let mut rotated = point(0.4, [0., 1., 0.]);
            rotated.rotation_wxyz = [
                std::f32::consts::FRAC_1_SQRT_2,
                0.,
                0.,
                std::f32::consts::FRAC_1_SQRT_2,
            ];
            renderer
                .prepare(
                    &device,
                    &queue,
                    &GaussianCloud::new(vec![rotated], 0).unwrap(),
                    camera(),
                )
                .unwrap();
            let pixels = read_pixels(&device, &queue, &renderer, 1.).await;
            assert!(
                pixels[(39 * 64 + 32) * 4 + 3] > 20,
                "rotated covariance must rotate the ellipse"
            );
            assert_eq!(pixels[(32 * 64 + 39) * 4 + 3], 0);
            let mut invalid = camera();
            invalid.viewport = [0, 64];
            assert!(renderer.prepare(&device, &queue, &cloud, invalid).is_err());
            assert_eq!(
                renderer.visible_count(),
                0,
                "failed prepare cannot draw stale instances"
            );
        });
    }
    #[cfg(not(target_arch = "wasm32"))]
    async fn read_pixels(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        renderer: &GaussianRenderer,
        depth: f32,
    ) -> Vec<u8> {
        let size = wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gaussian regression output"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gaussian regression depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let depth_view = depth_texture.create_view(&Default::default());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64 * 64 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(depth),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.encode_in_linear_pass(&mut pass);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(64),
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = flume::bounded(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                tx.send(result).unwrap();
            });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        rx.recv_async().await.unwrap().unwrap();
        let pixels = buffer.slice(..).get_mapped_range().to_vec();
        buffer.unmap();
        pixels
    }
}
