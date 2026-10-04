use std::{
    borrow::Cow,
    env,
    path::{Component, Path, PathBuf},
};

/// 渐变纹理生成模块，最终会在 `assets/gradients` 下输出 PNG 图像。
use anyhow::{Context, anyhow, ensure};
use flume::bounded;
use image::{ImageBuffer, Rgba, RgbaImage};
use wgpu::util::DeviceExt;

use super::GPU_READBACK_TIMEOUT;

const WORKGROUP_SIZE: (u32, u32) = (8, 8);
/// 输出目录相对于 `render` 包的路径，可根据需要调整。
const OUTPUT_DIR: &str = "assets/gradients";
const MAX_STOPS: usize = 8;
const GRADIENT_UNIFORM_SIZE: usize = 416;

#[derive(Debug)]
pub struct GradientImage {
    pub name: String,
    pub image: RgbaImage,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum GradientKind {
    Horizontal = 0,
    Vertical = 1,
    Radial = 2,
    Diagonal = 3,
}

/// 单个渐变配置项。
struct GradientSpec {
    name: &'static str,
    size: (u32, u32),
    kind: GradientKind,
    stops: &'static [GradientStopSpec],
}

/// 渐变色阶定义，用 t 表示位置（0 ~ 1）。
struct GradientStopSpec {
    t: f32,
    color: [f32; 4],
}

/// 预设的渐变清单，可根据需求增删。
const GRADIENTS: &[GradientSpec] = &[
    GradientSpec {
        name: "gradient_horizontal",
        size: (1024, 256),
        kind: GradientKind::Horizontal,
        stops: &[
            GradientStopSpec {
                t: 0.0,
                color: [0.078, 0.078, 0.196, 1.0],
            },
            GradientStopSpec {
                t: 1.0,
                color: [0.784, 0.843, 1.0, 1.0],
            },
        ],
    },
    GradientSpec {
        name: "gradient_vertical",
        size: (512, 1024),
        kind: GradientKind::Vertical,
        stops: &[
            GradientStopSpec {
                t: 0.0,
                color: [0.043, 0.196, 0.294, 1.0],
            },
            GradientStopSpec {
                t: 1.0,
                color: [0.933, 0.713, 0.133, 1.0],
            },
        ],
    },
    GradientSpec {
        name: "gradient_radial",
        size: (1024, 1024),
        kind: GradientKind::Radial,
        stops: &[
            GradientStopSpec {
                t: 0.0,
                color: [0.035, 0.035, 0.110, 1.0],
            },
            GradientStopSpec {
                t: 1.0,
                color: [0.878, 0.392, 0.392, 1.0],
            },
        ],
    },
    GradientSpec {
        name: "gradient_diagonal",
        size: (1024, 512),
        kind: GradientKind::Diagonal,
        stops: &[
            GradientStopSpec {
                t: 0.0,
                color: [0.035, 0.220, 0.392, 1.0],
            },
            GradientStopSpec {
                t: 1.0,
                color: [0.996, 0.666, 0.133, 1.0],
            },
        ],
    },
    GradientSpec {
        name: "gradient_sunset",
        size: (1024, 256),
        kind: GradientKind::Horizontal,
        stops: &[
            GradientStopSpec {
                t: 0.0,
                color: [0.051, 0.090, 0.278, 1.0],
            },
            GradientStopSpec {
                t: 0.35,
                color: [0.270, 0.098, 0.431, 1.0],
            },
            GradientStopSpec {
                t: 0.65,
                color: [0.941, 0.345, 0.251, 1.0],
            },
            GradientStopSpec {
                t: 1.0,
                color: [0.996, 0.839, 0.565, 1.0],
            },
        ],
    },
];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
/// 传递给 WGSL 的 Uniform 参数，需保持内存布局一致。
struct GradientParams {
    size: [f32; 2],
    stop_count: u32,
    kind: u32,
    _padding: [f32; 2],
    stops: [GradientStop; MAX_STOPS],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, Default)]
struct GradientStop {
    color: [f32; 4],
    position: f32,
    _pad: [f32; 3],
}

/// 使用 GPU 或 CPU 生成渐变图。当不可用 GPU 时自动回退到 CPU 实现。
pub async fn generate_gradients() -> anyhow::Result<()> {
    if let Some(adapter) = select_adapter().await? {
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("gradient-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
            })
            .await
            .context("failed to request device")?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gradient-compute"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!(
                "../shaders/gradient.wgsl"
            ))),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gradient-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gradient-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("gradient-compute-pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            cache: None,
            compilation_options: Default::default(),
        });

        for spec in GRADIENTS {
            generate_gradient(&device, &queue, &pipeline, &bind_group_layout, spec)
                .await
                .with_context(|| format!("failed to generate {}", spec.name))?;
        }
    } else {
        log::warn!("未找到 GPU 适配器，将使用 CPU 进行渐变渲染（速度较慢）");
        for spec in GRADIENTS {
            cpu_generate_gradient(spec)
                .with_context(|| format!("failed to generate {}", spec.name))?;
        }
    }

    Ok(())
}

async fn select_adapter() -> anyhow::Result<Option<wgpu::Adapter>> {
    // 仅使用计算能力，不绑定窗口表面，避免多次创建 EventLoop 的限制。
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });

    let request_variants = [
        wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: true,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: true,
            compatible_surface: None,
        },
    ];

    let mut last_error: Option<wgpu::RequestAdapterError> = None;

    for options in request_variants {
        match instance.request_adapter(&options).await {
            Ok(adapter) => return Ok(Some(adapter)),
            Err(err) => last_error = Some(err),
        }
    }

    if let Some(err) = last_error {
        log::warn!(
            "request_adapter failed: {:?}; continue with CPU fallback",
            err
        );
    }

    Ok(None)
}

async fn generate_gradient(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group_layout: &wgpu::BindGroupLayout,
    spec: &GradientSpec,
) -> anyhow::Result<()> {
    let size = spec.size;
    ensure!(
        spec.stops.len() >= 2 && spec.stops.len() <= MAX_STOPS,
        "gradient `{}` requires 2..={} stops",
        spec.name,
        MAX_STOPS
    );
    let params = GradientParams {
        size: [size.0 as f32, size.1 as f32],
        stop_count: spec.stops.len() as u32,
        kind: spec.kind as u32,
        _padding: [0.0; 2],
        stops: build_stop_uniform(spec),
    };

    // 将参数写入 Uniform 缓冲区，供 WGSL 着色器读取。
    let raw_params = encode_gradient_uniform(&params);
    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{}-params", spec.name)),
        contents: &raw_params,
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("{}-texture", spec.name)),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });

    let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(&format!("{}-bind-group", spec.name)),
        layout: bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&texture_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform_buffer.as_entire_binding(),
            },
        ],
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some(&format!("{}-encoder", spec.name)),
    });

    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(&format!("{}-compute-pass", spec.name)),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);

        let dispatch_x = size.0.div_ceil(WORKGROUP_SIZE.0);
        let dispatch_y = size.1.div_ceil(WORKGROUP_SIZE.1);
        pass.dispatch_workgroups(dispatch_x, dispatch_y, 1);
    }

    let padded_bytes_per_row = align_to(size.0 * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let output_buffer_size = (padded_bytes_per_row * size.1) as u64;

    let output_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("{}-staging-buffer", spec.name)),
        size: output_buffer_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // 将 GPU 纹理拷贝到可读缓冲区，方便保存到磁盘。
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &output_buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(size.1),
            },
        },
        wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
    );

    queue.submit(Some(encoder.finish()));

    let buffer_slice = output_buffer.slice(..);
    let (sender, receiver) = bounded(1);
    buffer_slice.map_async(wgpu::MapMode::Read, move |res| {
        sender.send(res).ok();
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(GPU_READBACK_TIMEOUT),
        })
        .map_err(|e| anyhow!("device poll failed: {e}"))?;
    let map_result = receiver
        .try_recv()
        .context("map receiver did not complete")?;
    map_result.context("map_async returned error")?;

    let image = {
        let data = buffer_slice
            .get_mapped_range()
            .context("accessing gradient GPU readback range failed")?;
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];

        for y in 0..size.1 as usize {
            let src_offset = y * padded_bytes_per_row as usize;
            let dst_offset = y * (size.0 as usize * 4);
            let row = &data[src_offset..src_offset + size.0 as usize * 4];
            pixels[dst_offset..dst_offset + size.0 as usize * 4].copy_from_slice(row);
        }

        image::RgbaImage::from_vec(size.0, size.1, pixels)
            .context("failed to create image buffer")?
    };

    output_buffer.unmap();

    let final_image = if image_is_transparent(&image) {
        log::warn!("GPU 渐变 `{}` 输出为空，将回退到 CPU 渲染", spec.name);
        cpu_render_gradient(spec)?
    } else {
        image
    };

    write_image(spec.name, &final_image).context("failed to write image")?;

    Ok(())
}

fn build_stop_uniform(spec: &GradientSpec) -> [GradientStop; MAX_STOPS] {
    let mut stops = [GradientStop::default(); MAX_STOPS];
    for (idx, stop) in spec.stops.iter().enumerate() {
        stops[idx] = GradientStop {
            color: stop.color,
            position: stop.t,
            _pad: [0.0; 3],
        };
    }
    stops
}

fn encode_gradient_uniform(params: &GradientParams) -> [u8; GRADIENT_UNIFORM_SIZE] {
    let mut raw = [0u8; GRADIENT_UNIFORM_SIZE];
    let bytes = bytemuck::bytes_of(params);
    raw[..bytes.len()].copy_from_slice(bytes);
    raw
}

fn cpu_generate_gradient(spec: &GradientSpec) -> anyhow::Result<()> {
    let image = cpu_render_gradient(spec)?;
    write_image(spec.name, &image)
}

fn cpu_render_gradient(spec: &GradientSpec) -> anyhow::Result<RgbaImage> {
    ensure!(
        spec.stops.len() >= 2,
        "gradient `{}` requires at least two stops for CPU path",
        spec.name
    );

    let size = spec.size;
    let mut image = image::RgbaImage::new(size.0, size.1);

    for y in 0..size.1 {
        for x in 0..size.0 {
            let uv = [
                (x as f32 + 0.5) / size.0 as f32,
                (y as f32 + 0.5) / size.1 as f32,
            ];
            let mut t = match spec.kind {
                GradientKind::Horizontal => uv[0],
                GradientKind::Vertical => uv[1],
                GradientKind::Radial => {
                    let dx = uv[0] - 0.5;
                    let dy = uv[1] - 0.5;
                    ((dx * dx + dy * dy).sqrt()) / 0.5
                }
                GradientKind::Diagonal => {
                    let dir = 1.0_f32 / (2.0_f32).sqrt();
                    (uv[0] + uv[1]) * dir
                }
            };
            t = t.clamp(0.0, 1.0);
            let color = sample_color(spec.stops, t);
            image.put_pixel(
                x,
                y,
                image::Rgba([
                    (color[0].clamp(0.0, 1.0) * 255.0) as u8,
                    (color[1].clamp(0.0, 1.0) * 255.0) as u8,
                    (color[2].clamp(0.0, 1.0) * 255.0) as u8,
                    (color[3].clamp(0.0, 1.0) * 255.0) as u8,
                ]),
            );
        }
    }

    Ok(image)
}

fn sample_color(stops: &[GradientStopSpec], t: f32) -> [f32; 4] {
    if stops.len() == 1 {
        return stops[0].color;
    }

    for i in 0..stops.len() - 1 {
        let current = &stops[i];
        let next = &stops[i + 1];
        if t <= next.t || i == stops.len() - 2 {
            let denom = (next.t - current.t).max(1e-5);
            let local_t = ((t - current.t) / denom).clamp(0.0, 1.0);
            let mut color = [0.0; 4];
            for (channel, value) in color.iter_mut().enumerate() {
                *value = current.color[channel]
                    + (next.color[channel] - current.color[channel]) * local_t;
            }
            return color;
        }
    }

    stops.last().unwrap().color
}

fn align_to(value: u32, alignment: u32) -> u32 {
    // 按照 WebGPU 的行对齐要求进行补齐。
    value.div_ceil(alignment) * alignment
}

fn write_image(name: &str, image: &image::RgbaImage) -> anyhow::Result<()> {
    // 将缓冲区中的像素写入磁盘 PNG 文件。
    let output_dir = resolve_output_dir(OUTPUT_DIR)?;
    std::fs::create_dir_all(&output_dir).context("failed to create assets directory")?;

    let path = output_dir.join(format!("{name}.png"));
    image
        .save(&path)
        .with_context(|| format!("failed to save image to {}", path.display()))?;
    log::info!("saved {}", path.display());
    Ok(())
}

fn resolve_output_dir(raw: &str) -> anyhow::Result<PathBuf> {
    // 基础目录为当前 crate（render）所在位置。
    let base_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target_path = Path::new(raw);
    if target_path.is_absolute() {
        let mut normalized = PathBuf::new();
        for component in target_path.components() {
            match component {
                Component::RootDir | Component::Prefix(_) => continue,
                Component::CurDir => continue,
                Component::ParentDir => continue,
                Component::Normal(segment) => normalized.push(segment),
            }
        }
        return Ok(base_dir.join(normalized));
    }

    Ok(base_dir.join(target_path))
}

fn image_is_transparent(image: &RgbaImage) -> bool {
    image.pixels().all(|px| px[3] == 0)
}

fn color_to_pixel(color: [f32; 4]) -> [u8; 4] {
    [
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn create_gradient_image<F>(width: u32, height: u32, mut sample: F) -> RgbaImage
where
    F: FnMut(f32, f32) -> [f32; 4],
{
    ImageBuffer::from_fn(width, height, |x, y| {
        let u = (x as f32 + 0.5) / width.max(1) as f32;
        let v = (y as f32 + 0.5) / height.max(1) as f32;
        Rgba(color_to_pixel(sample(u, v)))
    })
}

pub fn generate_ui_gradient_images() -> Vec<GradientImage> {
    let mut images = Vec::new();

    images.push(GradientImage {
        name: "ui_gradient_horizontal".to_string(),
        image: create_gradient_image(256, 256, |u, _| {
            let start = [0.09, 0.11, 0.30, 1.0];
            let end = [0.76, 0.84, 1.0, 1.0];
            lerp_color(start, end, u)
        }),
    });

    images.push(GradientImage {
        name: "ui_gradient_vertical".to_string(),
        image: create_gradient_image(256, 256, |_, v| {
            let start = [0.05, 0.23, 0.45, 1.0];
            let end = [0.95, 0.73, 0.24, 1.0];
            lerp_color(start, end, v)
        }),
    });

    images.push(GradientImage {
        name: "ui_gradient_diagonal".to_string(),
        image: create_gradient_image(256, 256, |u, v| {
            let start = [0.08, 0.34, 0.60, 1.0];
            let end = [0.99, 0.63, 0.19, 1.0];
            let t = ((u + v) * 0.5).clamp(0.0, 1.0);
            lerp_color(start, end, t)
        }),
    });

    images.push(GradientImage {
        name: "ui_gradient_radial".to_string(),
        image: create_gradient_image(256, 256, |u, v| {
            let center = [0.5, 0.5];
            let dx = u - center[0];
            let dy = v - center[1];
            let dist = (dx * dx + dy * dy).sqrt().min(1.0);
            let start = [0.05, 0.05, 0.14, 1.0];
            let end = [0.96, 0.45, 0.36, 1.0];
            lerp_color(start, end, dist)
        }),
    });

    images.push(GradientImage {
        name: "ui_gradient_soft_line".to_string(),
        image: create_gradient_image(256, 32, |_, v| {
            let center = 0.5;
            let dist = (v - center).abs();
            let span = 0.5;
            let alpha = ((span - dist) / span).clamp(0.0, 1.0).powf(1.5);
            [1.0, 1.0, 1.0, alpha]
        }),
    });

    images.push(GradientImage {
        name: "ui_gradient_edge_glow".to_string(),
        image: create_gradient_image(256, 32, |_, v| {
            let glow_width = 0.25;
            let edge = if v < 0.5 { v } else { 1.0 - v };
            let intensity = ((glow_width - edge).clamp(0.0, glow_width) / glow_width).powf(1.2);
            [0.95, 0.82, 0.35, intensity]
        }),
    });

    images.push(GradientImage {
        name: "ui_gradient_edge_shadow".to_string(),
        image: create_gradient_image(256, 32, |_, v| {
            let shadow_width = 0.25;
            let edge = if v < 0.5 { v } else { 1.0 - v };
            let intensity =
                ((shadow_width - edge).clamp(0.0, shadow_width) / shadow_width).powf(1.8);
            [0.05, 0.08, 0.12, intensity]
        }),
    });

    images
}

fn lerp_color(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let clamped = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * clamped,
        a[1] + (b[1] - a[1]) * clamped,
        a[2] + (b[2] - a[2]) * clamped,
        a[3] + (b[3] - a[3]) * clamped,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_gradients_have_visible_pixels() {
        for gradient in generate_ui_gradient_images() {
            let has_alpha = gradient
                .image
                .pixels()
                .any(|px| px[3] > 0 && (px[0] > 0 || px[1] > 0 || px[2] > 0));
            assert!(
                has_alpha,
                "gradient {} was fully transparent",
                gradient.name
            );
        }
    }

    #[test]
    fn soft_line_is_brighter_in_center() {
        let soft_line = generate_ui_gradient_images()
            .into_iter()
            .find(|g| g.name == "ui_gradient_soft_line")
            .expect("soft line gradient");

        let height = soft_line.image.height();
        let mid_alpha = soft_line.image.get_pixel(128, height / 2)[3];
        let edge_alpha = soft_line.image.get_pixel(128, 0)[3];
        assert!(
            mid_alpha > edge_alpha,
            "soft line center should be more opaque"
        );
    }
}
