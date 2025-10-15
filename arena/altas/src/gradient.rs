use std::{
    borrow::Cow,
    env,
    path::{Component, Path, PathBuf},
};

/// 渐变纹理生成模块，最终会在 `assets/gradients` 下输出 PNG 图像。
use anyhow::{Context, anyhow, ensure};
use flume::bounded;
use wgpu::util::DeviceExt;

const WORKGROUP_SIZE: (u32, u32) = (8, 8);
/// 输出目录相对于 `arena/altas` 包的路径，可根据需要调整。
const OUTPUT_DIR: &str = "assets/gradients";
const MAX_STOPS: usize = 8;
const GRADIENT_UNIFORM_SIZE: usize = 416;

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
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("gradient.wgsl"))),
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
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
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
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..Default::default()
    });

    let request_variants = [
        wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: true,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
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

        let dispatch_x = (size.0 + WORKGROUP_SIZE.0 - 1) / WORKGROUP_SIZE.0;
        let dispatch_y = (size.1 + WORKGROUP_SIZE.1 - 1) / WORKGROUP_SIZE.1;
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
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| anyhow!("device poll failed: {e}"))?;
    let map_result = receiver
        .recv_async()
        .await
        .context("map receiver dropped")?;
    map_result.context("map_async returned error")?;

    {
        let data = buffer_slice.get_mapped_range();
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];

        for y in 0..size.1 as usize {
            let src_offset = y * padded_bytes_per_row as usize;
            let dst_offset = y * (size.0 as usize * 4);
            let row = &data[src_offset..src_offset + size.0 as usize * 4];
            pixels[dst_offset..dst_offset + size.0 as usize * 4].copy_from_slice(row);
        }

        let image = image::RgbaImage::from_vec(size.0, size.1, pixels)
            .context("failed to create image buffer")?;
        write_image(spec.name, &image).context("failed to write image")?;
    }

    output_buffer.unmap();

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

    write_image(spec.name, &image)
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
            for c in 0..4 {
                color[c] = current.color[c] + (next.color[c] - current.color[c]) * local_t;
            }
            return color;
        }
    }

    stops.last().unwrap().color
}

fn align_to(value: u32, alignment: u32) -> u32 {
    // 按照 WebGPU 的行对齐要求进行补齐。
    ((value + alignment - 1) / alignment) * alignment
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
    // 基础目录为当前 crate（arena/altas）所在位置。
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
