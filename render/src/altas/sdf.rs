use std::{
    borrow::Cow,
    env,
    path::{Component, Path, PathBuf},
};

/// SDF 纹理生成模块，负责输出填充 / 描边 / Glow 通道。
use anyhow::{Context, anyhow};
use flume::bounded;
use image::{ImageBuffer, Rgba, RgbaImage};
use wgpu::util::DeviceExt;

use super::GPU_READBACK_TIMEOUT;

const WORKGROUP_SIZE: (u32, u32) = (8, 8);
/// 输出 PNG 的相对目录。
const OUTPUT_DIR: &str = "assets/sdfs";

#[derive(Debug)]
pub struct SdfImage {
    pub name: String,
    pub image: RgbaImage,
}

#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum ShapeKind {
    Box = 0,
    Circle = 1,
    Triangle = 2,
    Hexagon = 3,
}

/// 用于描述单个 SDF 纹理的生成参数。
struct SdfShapeSpec {
    name: &'static str,
    resolution: (u32, u32),
    shape: ShapeKind,
    shape_data0: [f32; 4], // 形状主参数（如半径、宽高等）
    shape_data1: [f32; 4], // 额外参数（如四角圆角半径）
    glow_min: f32,         // Glow 起始距离
    glow_max: f32,         // Glow 终止距离
    stroke_thickness: f32, // 描边宽度
    stroke_relative: bool, // 描边是否按相对尺寸计算
    edge_softness: f32,    // 抗锯齿范围
}

/// 每种形状提供填充、相对描边和绝对描边三种导出结果。
const SDF_SHAPES: &[SdfShapeSpec] = &[
    // Box variants
    SdfShapeSpec {
        name: "sdf_box_fill",
        resolution: (1024, 1024),
        shape: ShapeKind::Box,
        shape_data0: [0.75, 0.55, 0.0, 0.0],
        shape_data1: [0.32, 0.12, 0.42, 0.08],
        glow_min: 6.0,
        glow_max: 96.0,
        stroke_thickness: 0.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_box_stroke_relative",
        resolution: (1024, 1024),
        shape: ShapeKind::Box,
        shape_data0: [0.75, 0.55, 0.0, 0.0],
        shape_data1: [0.32, 0.12, 0.42, 0.08],
        glow_min: 6.0,
        glow_max: 96.0,
        stroke_thickness: 0.06,
        stroke_relative: true,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_box_stroke_absolute",
        resolution: (1024, 1024),
        shape: ShapeKind::Box,
        shape_data0: [0.75, 0.55, 0.0, 0.0],
        shape_data1: [0.32, 0.12, 0.42, 0.08],
        glow_min: 6.0,
        glow_max: 96.0,
        stroke_thickness: 48.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    // Circle variants
    SdfShapeSpec {
        name: "sdf_circle_fill",
        resolution: (1024, 1024),
        shape: ShapeKind::Circle,
        shape_data0: [0.72, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 4.0,
        glow_max: 80.0,
        stroke_thickness: 0.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_circle_stroke_relative",
        resolution: (1024, 1024),
        shape: ShapeKind::Circle,
        shape_data0: [0.72, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 4.0,
        glow_max: 80.0,
        stroke_thickness: 0.06,
        stroke_relative: true,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_circle_stroke_absolute",
        resolution: (1024, 1024),
        shape: ShapeKind::Circle,
        shape_data0: [0.72, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 4.0,
        glow_max: 80.0,
        stroke_thickness: 48.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    // Triangle variants
    SdfShapeSpec {
        name: "sdf_triangle_fill",
        resolution: (1024, 896),
        shape: ShapeKind::Triangle,
        shape_data0: [0.85, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 8.0,
        glow_max: 104.0,
        stroke_thickness: 0.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_triangle_stroke_relative",
        resolution: (1024, 896),
        shape: ShapeKind::Triangle,
        shape_data0: [0.85, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 8.0,
        glow_max: 104.0,
        stroke_thickness: 0.05,
        stroke_relative: true,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_triangle_stroke_absolute",
        resolution: (1024, 896),
        shape: ShapeKind::Triangle,
        shape_data0: [0.85, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 8.0,
        glow_max: 104.0,
        stroke_thickness: 42.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    // Hexagon variants
    SdfShapeSpec {
        name: "sdf_hexagon_fill",
        resolution: (1024, 1024),
        shape: ShapeKind::Hexagon,
        shape_data0: [0.78, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 6.0,
        glow_max: 88.0,
        stroke_thickness: 0.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_hexagon_stroke_relative",
        resolution: (1024, 1024),
        shape: ShapeKind::Hexagon,
        shape_data0: [0.78, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 6.0,
        glow_max: 88.0,
        stroke_thickness: 0.045,
        stroke_relative: true,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_hexagon_stroke_absolute",
        resolution: (1024, 1024),
        shape: ShapeKind::Hexagon,
        shape_data0: [0.78, 0.0, 0.0, 0.0],
        shape_data1: [0.0; 4],
        glow_min: 6.0,
        glow_max: 88.0,
        stroke_thickness: 48.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
/// GPU Uniform 对应的参数结构体，字段顺序必须与 WGSL 中一致。
struct SdfParams {
    resolution: [f32; 2],
    resolution_pad: [f32; 2],
    stroke_glow: [f32; 4], // stroke_thickness, glow_min, glow_max, edge_softness
    flags: [f32; 4],       // shape_kind, stroke_relative, unused, unused
    shape_data0: [f32; 4],
    shape_data1: [f32; 4],
}

/// 遍历 `SDF_SHAPES`，调用 GPU 生成所有 SDF 图像。
pub async fn generate_sdfs() -> anyhow::Result<()> {
    if let Some(adapter) = select_adapter().await? {
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("sdf-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
            })
            .await
            .context("failed to request device")?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sdf-compute"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("../shaders/sdf.wgsl"))),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sdf-bgl"),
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
            label: Some("sdf-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sdf-compute-pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            cache: None,
            compilation_options: Default::default(),
        });

        for spec in SDF_SHAPES {
            generate_shape(&device, &queue, &pipeline, &bind_group_layout, spec)
                .await
                .with_context(|| format!("failed to generate {}", spec.name))?;
        }
    } else {
        log::warn!("未找到 GPU 适配器，将使用 CPU 生成 SDF 纹理（速度较慢）");
        for spec in SDF_SHAPES {
            cpu_generate_sdf(spec).with_context(|| format!("failed to generate {}", spec.name))?;
        }
    }

    Ok(())
}

async fn select_adapter() -> anyhow::Result<Option<wgpu::Adapter>> {
    // 只请求计算适配器，避免依赖窗口系统。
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

async fn generate_shape(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group_layout: &wgpu::BindGroupLayout,
    spec: &SdfShapeSpec,
) -> anyhow::Result<()> {
    let resolution = spec.resolution;
    let params = SdfParams {
        resolution: [resolution.0 as f32, resolution.1 as f32],
        resolution_pad: [0.0; 2],
        stroke_glow: [
            spec.stroke_thickness,
            spec.glow_min,
            spec.glow_max,
            spec.edge_softness,
        ],
        flags: [
            spec.shape as u32 as f32,
            if spec.stroke_relative { 1.0 } else { 0.0 },
            0.0,
            0.0,
        ],
        shape_data0: spec.shape_data0,
        shape_data1: spec.shape_data1,
    };

    // 构建 Uniform 缓冲，用于向 WGSL 传递形状参数。
    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{}-params", spec.name)),
        contents: bytemuck::bytes_of(&params),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(&format!("{}-texture", spec.name)),
        size: wgpu::Extent3d {
            width: resolution.0,
            height: resolution.1,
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

        let dispatch_x = resolution.0.div_ceil(WORKGROUP_SIZE.0);
        let dispatch_y = resolution.1.div_ceil(WORKGROUP_SIZE.1);
        pass.dispatch_workgroups(dispatch_x, dispatch_y, 1);
    }

    let padded_bytes_per_row = align_to(resolution.0 * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let output_buffer_size = (padded_bytes_per_row * resolution.1) as u64;

    let output_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("{}-staging-buffer", spec.name)),
        size: output_buffer_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    // 将 GPU 纹理数据拷贝回 CPU 内存。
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
                rows_per_image: Some(resolution.1),
            },
        },
        wgpu::Extent3d {
            width: resolution.0,
            height: resolution.1,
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
            .context("accessing sdf GPU readback range failed")?;
        let mut pixels = vec![0u8; (resolution.0 * resolution.1 * 4) as usize];

        for y in 0..resolution.1 as usize {
            let src_offset = y * padded_bytes_per_row as usize;
            let dst_offset = y * (resolution.0 as usize * 4);
            let row = &data[src_offset..src_offset + resolution.0 as usize * 4];
            pixels[dst_offset..dst_offset + resolution.0 as usize * 4].copy_from_slice(row);
        }

        image::RgbaImage::from_vec(resolution.0, resolution.1, pixels)
            .context("failed to create SDF image buffer")?
    };

    output_buffer.unmap();

    let final_image = if image_is_transparent(&image) {
        log::warn!("GPU SDF `{}` 输出为空，将回退到 CPU 渲染", spec.name);
        cpu_render_sdf(spec)?
    } else {
        image
    };

    write_image(spec.name, &final_image).context("failed to write image")?;

    Ok(())
}

fn align_to(value: u32, alignment: u32) -> u32 {
    // WebGPU 行对齐规则：bytes_per_row 必须是 alignment 的倍数。
    value.div_ceil(alignment) * alignment
}

fn write_image(name: &str, image: &image::RgbaImage) -> anyhow::Result<()> {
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
    // 保证目录总是位于当前 crate 内部。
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

fn cpu_generate_sdf(spec: &SdfShapeSpec) -> anyhow::Result<()> {
    let image = cpu_render_sdf(spec)?;
    write_image(spec.name, &image)
}

fn cpu_render_sdf(spec: &SdfShapeSpec) -> anyhow::Result<RgbaImage> {
    let (width, height) = spec.resolution;
    let mut image = image::RgbaImage::new(width, height);
    let min_dim = width.min(height) as f32;
    let pixel_scale = 0.5 * min_dim;
    let sample_count = SUPERSAMPLE_OFFSETS.len() as f32;
    let aspect = width as f32 / height as f32;

    for y in 0..height {
        for x in 0..width {
            let mut stroke_thickness = spec.stroke_thickness;
            if spec.stroke_relative {
                stroke_thickness *= min_dim;
            }

            let mut fill_accum = 0.0;
            let mut stroke_accum = 0.0;
            let mut glow_accum = 0.0;

            for &(ox, oy) in SUPERSAMPLE_OFFSETS {
                let uv = [
                    (x as f32 + 0.5 + ox) / width as f32,
                    (y as f32 + 0.5 + oy) / height as f32,
                ];

                let mut p = [uv[0] * 2.0 - 1.0, uv[1] * 2.0 - 1.0];
                p[0] *= aspect;

                let sdf = cpu_decode_shape_sdf(spec, p);
                let distance_px = sdf * pixel_scale;
                fill_accum += cpu_compute_fill(distance_px, spec.edge_softness);
                stroke_accum +=
                    cpu_compute_stroke(distance_px, stroke_thickness, spec.edge_softness);
                glow_accum += cpu_compute_glow(distance_px, spec.glow_min, spec.glow_max);
            }

            let fill = fill_accum / sample_count;
            let stroke = stroke_accum / sample_count;
            let glow = glow_accum / sample_count;

            let center_uv = [
                (x as f32 + 0.5) / width as f32,
                (y as f32 + 0.5) / height as f32,
            ];
            let mut center_p = [center_uv[0] * 2.0 - 1.0, center_uv[1] * 2.0 - 1.0];
            center_p[0] *= aspect;
            let center_sdf = cpu_decode_shape_sdf(spec, center_p);
            let distance_px = center_sdf * pixel_scale;
            let encoded = cpu_encode_sdf(
                distance_px,
                spec.glow_max - spec.glow_min + 2.0 * spec.edge_softness,
            );

            image.put_pixel(
                x,
                y,
                image::Rgba([
                    (fill.clamp(0.0, 1.0) * 255.0) as u8,
                    (stroke.clamp(0.0, 1.0) * 255.0) as u8,
                    (glow.clamp(0.0, 1.0) * 255.0) as u8,
                    (encoded.clamp(0.0, 1.0) * 255.0) as u8,
                ]),
            );
        }
    }

    Ok(image)
}

fn cpu_decode_shape_sdf(spec: &SdfShapeSpec, p: [f32; 2]) -> f32 {
    match spec.shape {
        ShapeKind::Box => cpu_sd_rounded_box(p, spec.shape_data0, spec.shape_data1),
        ShapeKind::Circle => cpu_sd_circle(p, spec.shape_data0[0]),
        ShapeKind::Triangle => cpu_sd_triangle(p, spec.shape_data0[0]),
        ShapeKind::Hexagon => cpu_sd_hexagon(p, spec.shape_data0[0]),
    }
}

fn cpu_sd_rounded_box(p: [f32; 2], half_size: [f32; 4], radii: [f32; 4]) -> f32 {
    let radius = cpu_select_radius(p, radii);
    let inner_extent = [
        (half_size[0] - radius).max(0.0),
        (half_size[1] - radius).max(0.0),
    ];
    let qx = p[0].abs() - inner_extent[0];
    let qy = p[1].abs() - inner_extent[1];
    let outside = [qx.max(0.0), qy.max(0.0)];
    let inside = qx.max(qy).min(0.0);
    (outside[0].hypot(outside[1])) + inside - radius
}

fn cpu_select_radius(p: [f32; 2], radii: [f32; 4]) -> f32 {
    if p[0] >= 0.0 {
        if p[1] >= 0.0 { radii[2] } else { radii[1] }
    } else if p[1] >= 0.0 {
        radii[3]
    } else {
        radii[0]
    }
}

fn cpu_sd_circle(p: [f32; 2], radius: f32) -> f32 {
    (p[0] * p[0] + p[1] * p[1]).sqrt() - radius
}

fn cpu_sd_triangle(p: [f32; 2], scale: f32) -> f32 {
    if scale <= 0.0 {
        return (p[0] * p[0] + p[1] * p[1]).sqrt();
    }
    let k = 3.0_f32.sqrt();
    let mut qx = p[0].abs();
    let mut qy = p[1];
    qx -= scale;
    qy += scale / k;
    if qx + k * qy > 0.0 {
        let new_x = (qx - k * qy) * 0.5;
        let new_y = (-k * qx - qy) * 0.5;
        qx = new_x;
        qy = new_y;
    }
    qx += scale;
    (-qx.max(qy).min(0.0)) + (qx.max(0.0).hypot(qy.max(0.0))) * qy.signum()
}

fn cpu_sd_hexagon(p: [f32; 2], radius: f32) -> f32 {
    let k = [-0.8660254_f32, 0.5_f32, 0.57735_f32];
    let mut qx = p[0].abs();
    let mut qy = p[1];
    qx -= 2.0 * (k[0] * qx + k[1] * qy).min(0.0) * k[0];
    qy -= 2.0 * (k[0] * qx + k[1] * qy).min(0.0) * k[1];
    qx -= (qx).clamp(-k[2] * radius, k[2] * radius);
    qy -= radius;
    qx.max(0.0).hypot(qy.max(0.0)) * qy.signum() + qx.min(qy).max(0.0)
}

fn cpu_compute_fill(distance_px: f32, edge_softness: f32) -> f32 {
    let aa = edge_softness.max(1.0);
    1.0 - smoothstep(-aa, aa, distance_px)
}

fn cpu_compute_stroke(distance_px: f32, stroke_thickness: f32, edge_softness: f32) -> f32 {
    if stroke_thickness <= 0.0 {
        return 0.0;
    }
    let aa = edge_softness.max(1.0);
    let inside = 1.0 - smoothstep(-aa, aa, distance_px);
    let normalized = (-distance_px / stroke_thickness.max(1e-3)).clamp(0.0, 1.0);
    (inside * (1.0 - normalized) * 2.0).clamp(0.0, 1.0)
}

fn cpu_compute_glow(distance_px: f32, glow_min: f32, glow_max: f32) -> f32 {
    if glow_max <= glow_min {
        return if distance_px <= glow_min { 1.0 } else { 0.0 };
    }
    let outside = distance_px.max(0.0);
    let t = (outside - glow_min) / (glow_max - glow_min);
    (1.0 - t).clamp(0.0, 1.0)
}

fn cpu_encode_sdf(distance_px: f32, range: f32) -> f32 {
    let scaled = (distance_px / range).clamp(-1.0, 1.0);
    0.5 + scaled * 0.5
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

const SUPERSAMPLE_OFFSETS: &[(f32, f32)] =
    &[(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)];

fn render_image<F>(width: u32, height: u32, mut sample: F) -> RgbaImage
where
    F: FnMut(f32, f32) -> [f32; 4],
{
    let sample_count = SUPERSAMPLE_OFFSETS.len() as f32;
    ImageBuffer::from_fn(width, height, |x, y| {
        let cx = x as f32 + 0.5;
        let cy = y as f32 + 0.5;
        let mut accum = [0.0; 4];
        for &(ox, oy) in SUPERSAMPLE_OFFSETS {
            let color = sample(cx + ox, cy + oy);
            for i in 0..4 {
                accum[i] += color[i];
            }
        }
        for channel in &mut accum {
            *channel /= sample_count;
        }
        Rgba(color_to_pixel(accum))
    })
}

fn apply_alpha(color: [f32; 4], coverage: f32) -> [f32; 4] {
    [
        color[0],
        color[1],
        color[2],
        (color[3] * coverage).clamp(0.0, 1.0),
    ]
}

fn blend(bottom: [f32; 4], top: [f32; 4]) -> [f32; 4] {
    let top_a = top[3];
    let bottom_a = bottom[3];
    let out_a = top_a + bottom_a * (1.0 - top_a);
    let mut out_rgb = [0.0; 3];
    if out_a > f32::EPSILON {
        for i in 0..3 {
            let top_c = top[i] * top_a;
            let bottom_c = bottom[i] * bottom_a;
            out_rgb[i] = (top_c + bottom_c * (1.0 - top_a)) / out_a;
        }
    }
    [out_rgb[0], out_rgb[1], out_rgb[2], out_a.clamp(0.0, 1.0)]
}

fn fill_alpha(dist: f32, softness: f32) -> f32 {
    if softness <= 0.0 {
        return if dist < 0.0 { 1.0 } else { 0.0 };
    }
    smoothstep(softness, -softness, dist)
}

fn stroke_alpha(dist: f32, half_width: f32, softness: f32) -> f32 {
    if half_width <= 0.0 {
        return 0.0;
    }
    let outer = fill_alpha(dist - half_width, softness);
    let inner = fill_alpha(dist + half_width, softness);
    (outer - inner).clamp(0.0, 1.0)
}

fn glow_alpha(dist: f32, inner: f32, outer: f32) -> f32 {
    if outer <= inner {
        return if dist <= inner { 1.0 } else { 0.0 };
    }
    if dist <= inner {
        1.0
    } else if dist >= outer {
        0.0
    } else {
        let t = (dist - inner) / (outer - inner);
        (1.0 - t).clamp(0.0, 1.0).powf(1.4)
    }
}

pub fn generate_ui_sdf_images() -> Vec<SdfImage> {
    let mut images = vec![
        SdfImage {
            name: "ui_circle_stroke_20".to_string(),
            image: render_circle_stroke(20, 3.0, [1.0, 1.0, 1.0, 1.0]),
        },
        SdfImage {
            name: "ui_circle_fill_stroke_20".to_string(),
            image: render_circle_fill_stroke(
                20,
                3.0,
                [0.88, 0.92, 0.96, 1.0],
                [1.0, 1.0, 1.0, 1.0],
            ),
        },
        SdfImage {
            name: "ui_slider_track".to_string(),
            image: render_slider_track(256, 32),
        },
        SdfImage {
            name: "ui_button_round_rect_outline".to_string(),
            image: render_round_rect_asset(
                220,
                72,
                18.0,
                Some([0.0, 0.0, 0.0, 0.0]),
                Some(([1.0, 1.0, 1.0, 1.0], 4.0)),
            ),
        },
        SdfImage {
            name: "ui_button_round_rect_filled".to_string(),
            image: render_round_rect_asset(
                220,
                72,
                18.0,
                Some([0.16, 0.27, 0.47, 1.0]),
                Some(([0.96, 0.99, 1.0, 1.0], 3.0)),
            ),
        },
    ];

    for &size in &[8u32, 16, 32, 64, 128] {
        images.push(SdfImage {
            name: format!("ui_corner_{size}"),
            image: render_corner(size, CornerVariant::Base),
        });
        images.push(SdfImage {
            name: format!("ui_corner_shadow_{size}"),
            image: render_corner(size, CornerVariant::Shadow),
        });
        images.push(SdfImage {
            name: format!("ui_corner_glow_{size}"),
            image: render_corner(size, CornerVariant::Glow),
        });
    }

    images
}

fn render_circle_stroke(size: u32, stroke_width: f32, color: [f32; 4]) -> RgbaImage {
    let radius = (size as f32 - 1.0) * 0.5 - stroke_width * 0.5;
    let center = (size as f32 - 1.0) * 0.5;
    let softness = 1.0;
    render_image(size, size, |x, y| {
        let dx = x - center;
        let dy = y - center;
        let dist = (dx * dx + dy * dy).sqrt() - radius;
        let stroke = stroke_alpha(dist, stroke_width * 0.5, softness);
        apply_alpha(color, stroke)
    })
}

fn render_circle_fill_stroke(
    size: u32,
    stroke_width: f32,
    fill_color: [f32; 4],
    stroke_color: [f32; 4],
) -> RgbaImage {
    let radius = (size as f32 - 1.0) * 0.5 - stroke_width * 0.5;
    let center = (size as f32 - 1.0) * 0.5;
    let softness = 1.0;
    render_image(size, size, |x, y| {
        let dx = x - center;
        let dy = y - center;
        let dist = (dx * dx + dy * dy).sqrt() - radius;
        let fill = fill_alpha(dist, softness);
        let stroke = stroke_alpha(dist, stroke_width * 0.5, softness);
        let base = [0.0, 0.0, 0.0, 0.0];
        let blended = blend(base, apply_alpha(fill_color, fill));
        blend(blended, apply_alpha(stroke_color, stroke))
    })
}

fn render_slider_track(width: u32, height: u32) -> RgbaImage {
    let radius = height as f32 * 0.5 - 1.0;
    let half_w = width as f32 * 0.5;
    let half_h = height as f32 * 0.5;
    render_image(width, height, |x, y| {
        let px = x - half_w + 0.5;
        let py = y - half_h + 0.5;
        let dist = rounded_rect_distance(px, py, half_w - 0.5, half_h - 0.5, radius);
        let fill = fill_alpha(dist, 1.5);
        let stroke = stroke_alpha(dist, 1.5, 1.5);
        let base = [0.0, 0.0, 0.0, 0.0];
        let fill_color = [0.82, 0.86, 0.92, 1.0];
        let stroke_color = [0.62, 0.68, 0.78, 1.0];
        let blended = blend(base, apply_alpha(fill_color, fill));
        blend(blended, apply_alpha(stroke_color, stroke))
    })
}

fn render_round_rect_asset(
    width: u32,
    height: u32,
    radius: f32,
    fill: Option<[f32; 4]>,
    stroke: Option<([f32; 4], f32)>,
) -> RgbaImage {
    let half_w = width as f32 * 0.5;
    let half_h = height as f32 * 0.5;
    let softness = 1.2;
    render_image(width, height, |x, y| {
        let px = x - half_w + 0.5;
        let py = y - half_h + 0.5;
        let dist = rounded_rect_distance(px, py, half_w - 0.5, half_h - 0.5, radius);
        let mut color = [0.0, 0.0, 0.0, 0.0];
        if let Some(fill_color) = fill {
            let fill_alpha = fill_alpha(dist, softness);
            color = blend(color, apply_alpha(fill_color, fill_alpha));
        }
        if let Some((stroke_color, stroke_width)) = stroke {
            let stroke_alpha = stroke_alpha(dist, stroke_width * 0.5, softness);
            color = blend(color, apply_alpha(stroke_color, stroke_alpha));
        }
        color
    })
}

fn rounded_rect_distance(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let kx = (px.abs() - (half_w - radius)).max(0.0);
    let ky = (py.abs() - (half_h - radius)).max(0.0);
    let outside = (kx * kx + ky * ky).sqrt();
    let inside = (px.abs() - (half_w - radius))
        .max(py.abs() - (half_h - radius))
        .min(0.0);
    outside + inside - radius
}

#[derive(Clone, Copy, Debug)]
enum CornerVariant {
    Base,
    Shadow,
    Glow,
}

fn render_corner(size: u32, variant: CornerVariant) -> RgbaImage {
    let radius = size as f32 - 1.0;
    let (margin_px, glow_outer) = match variant {
        CornerVariant::Base => (0.0, 0.0),
        CornerVariant::Shadow => (radius * 0.5 + 2.0, radius * 0.5),
        CornerVariant::Glow => (radius * 0.4 + 2.0, radius * 0.4),
    };

    let margin_px = margin_px.max(0.0).ceil();
    let expanded = size + margin_px as u32;
    let margin_offset = margin_px;
    let center = size as f32 - 0.5 + margin_offset;

    render_image(expanded, expanded, |x, y| {
        let dx = center - x;
        let dy = center - y;
        let dist = (dx * dx + dy * dy).sqrt() - radius;
        match variant {
            CornerVariant::Base => {
                let fill = fill_alpha(dist, 1.0);
                apply_alpha([1.0, 1.0, 1.0, 1.0], fill)
            }
            CornerVariant::Shadow => {
                if dist <= 0.0 {
                    [0.0, 0.0, 0.0, 0.0]
                } else {
                    let alpha = glow_alpha(dist, 0.0, glow_outer);
                    apply_alpha([0.0, 0.0, 0.0, 0.6], alpha)
                }
            }
            CornerVariant::Glow => {
                if dist <= 0.0 {
                    let fill = fill_alpha(-dist, 1.0);
                    apply_alpha([0.85, 0.95, 1.0, 1.0], fill)
                } else {
                    let alpha = glow_alpha(dist, 0.0, glow_outer);
                    apply_alpha([0.55, 0.75, 1.0, 0.8], alpha)
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdf_ui_assets_have_visible_content() {
        for asset in generate_ui_sdf_images() {
            let has_alpha = asset.image.pixels().any(|px| px[3] > 0);
            assert!(has_alpha, "SDF asset {} is empty", asset.name);
        }
    }

    #[test]
    fn circle_stroke_has_hollow_center() {
        let asset = generate_ui_sdf_images()
            .into_iter()
            .find(|a| a.name == "ui_circle_stroke_20")
            .expect("circle stroke");
        let center = asset.image.get_pixel(10, 10);
        assert!(
            center[3] < 8,
            "circle stroke center should be mostly transparent"
        );
    }

    #[test]
    fn corner_effects_fade_before_edges() {
        for variant in [CornerVariant::Shadow, CornerVariant::Glow] {
            let image = render_corner(64, variant);
            for x in 0..image.width() {
                assert_eq!(
                    image.get_pixel(x, 0)[3],
                    0,
                    "top edge alpha should be zero for {:?}",
                    variant
                );
            }
            for y in 0..image.height() {
                assert_eq!(
                    image.get_pixel(0, y)[3],
                    0,
                    "left edge alpha should be zero for {:?}",
                    variant
                );
            }
        }
    }

    #[test]
    fn supersampling_blends_step_edges() {
        let image = render_image(1, 1, |x, _| {
            if x < 0.5 {
                [0.0, 0.0, 0.0, 1.0]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            }
        });
        let alpha = image.get_pixel(0, 0)[3];
        assert!(
            (126..=129).contains(&alpha),
            "expected blended alpha around 128, got {}",
            alpha
        );
    }

    #[test]
    fn sdf_circle_fill_has_partial_edge_alpha() {
        let spec = SDF_SHAPES
            .iter()
            .find(|shape| shape.name == "sdf_circle_fill")
            .expect("circle fill spec");
        let image = cpu_render_sdf(spec).expect("cpu render");
        let x = ((spec.resolution.0 as f32) * 0.86).round() as u32;
        let y = spec.resolution.1 / 2;
        let fill_alpha = image.get_pixel(x, y)[0];
        assert!(
            (8..=247).contains(&fill_alpha),
            "expected anti-aliased edge alpha, got {}",
            fill_alpha
        );
    }
}
