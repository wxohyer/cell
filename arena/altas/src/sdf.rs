use std::{
    borrow::Cow,
    env,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, anyhow};
use flume::bounded;
use wgpu::util::DeviceExt;
use winit::{
    event_loop::EventLoop,
    window::{Window, WindowAttributes},
};

const WORKGROUP_SIZE: (u32, u32) = (8, 8);
const OUTPUT_DIR: &str = "assets/sdfs";

#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum ShapeKind {
    Box = 0,
    Circle = 1,
    Triangle = 2,
    Hexagon = 3,
}

struct SdfShapeSpec {
    name: &'static str,
    resolution: (u32, u32),
    shape: ShapeKind,
    shape_data0: [f32; 4],
    shape_data1: [f32; 4],
    glow_min: f32,
    glow_max: f32,
    stroke_thickness: f32,
    stroke_relative: bool,
    edge_softness: f32,
}

const SDF_SHAPES: &[SdfShapeSpec] = &[
    SdfShapeSpec {
        name: "sdf_box",
        resolution: (1024, 1024),
        shape: ShapeKind::Box,
        shape_data0: [0.75, 0.55, 0.0, 0.0], // half-width/height in normalized space
        shape_data1: [0.32, 0.12, 0.42, 0.08], // TL, TR, BR, BL corner radii
        glow_min: 6.0,
        glow_max: 96.0,
        stroke_thickness: 36.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_circle",
        resolution: (1024, 1024),
        shape: ShapeKind::Circle,
        shape_data0: [0.72, 0.0, 0.0, 0.0], // radius in normalized units
        shape_data1: [0.0; 4],
        glow_min: 4.0,
        glow_max: 80.0,
        stroke_thickness: 0.06, // relative thickness (will be scaled)
        stroke_relative: true,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_triangle",
        resolution: (1024, 896),
        shape: ShapeKind::Triangle,
        shape_data0: [0.85, 0.0, 0.0, 0.0], // height scale
        shape_data1: [0.0; 4],
        glow_min: 8.0,
        glow_max: 104.0,
        stroke_thickness: 42.0,
        stroke_relative: false,
        edge_softness: 1.5,
    },
    SdfShapeSpec {
        name: "sdf_hexagon",
        resolution: (1024, 1024),
        shape: ShapeKind::Hexagon,
        shape_data0: [0.78, 0.0, 0.0, 0.0], // radius in normalized units
        shape_data1: [0.0; 4],
        glow_min: 6.0,
        glow_max: 88.0,
        stroke_thickness: 0.045, // relative thickness
        stroke_relative: true,
        edge_softness: 1.5,
    },
];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SdfParams {
    resolution: [f32; 2],
    resolution_pad: [f32; 2],
    stroke_glow: [f32; 4], // stroke_thickness, glow_min, glow_max, edge_softness
    flags: [f32; 4],       // shape_kind, stroke_relative, unused, unused
    shape_data0: [f32; 4],
    shape_data1: [f32; 4],
}

pub async fn generate_sdfs() -> anyhow::Result<()> {
    let event_loop = EventLoop::new()?;
    let window = create_hidden_window(&event_loop)?;

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let window = Arc::new(window);
    let surface = instance
        .create_surface(window.clone())
        .context("failed to create surface")?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
        })
        .await
        .context("failed to acquire adapter")?;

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
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("sdf.wgsl"))),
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
        bind_group_layouts: &[&bind_group_layout],
        push_constant_ranges: &[],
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

    Ok(())
}

fn create_hidden_window(event_loop: &EventLoop<()>) -> anyhow::Result<Window> {
    let attrs = WindowAttributes::default()
        .with_visible(false)
        .with_title("sdf-generator");
    #[allow(deprecated)]
    let window = event_loop
        .create_window(attrs)
        .context("failed to create window")?;
    Ok(window)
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

        let dispatch_x = (resolution.0 + WORKGROUP_SIZE.0 - 1) / WORKGROUP_SIZE.0;
        let dispatch_y = (resolution.1 + WORKGROUP_SIZE.1 - 1) / WORKGROUP_SIZE.1;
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
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| anyhow!("device poll failed: {e}"))?;
    let map_result = receiver
        .recv_async()
        .await
        .context("map receiver dropped")?;
    map_result.context("map_async returned error")?;

    {
        let data = buffer_slice.get_mapped_range();
        let mut pixels = vec![0u8; (resolution.0 * resolution.1 * 4) as usize];

        for y in 0..resolution.1 as usize {
            let src_offset = y * padded_bytes_per_row as usize;
            let dst_offset = y * (resolution.0 as usize * 4);
            let row = &data[src_offset..src_offset + resolution.0 as usize * 4];
            pixels[dst_offset..dst_offset + resolution.0 as usize * 4].copy_from_slice(row);
        }

        let image = image::RgbaImage::from_vec(resolution.0, resolution.1, pixels)
            .context("failed to create SDF image buffer")?;
        write_image(spec.name, &image).context("failed to write image")?;
    }

    output_buffer.unmap();

    Ok(())
}

fn align_to(value: u32, alignment: u32) -> u32 {
    ((value + alignment - 1) / alignment) * alignment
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
