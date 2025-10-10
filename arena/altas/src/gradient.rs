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
const OUTPUT_DIR: &str = "assets/gradients";

#[repr(u32)]
#[derive(Clone, Copy, Debug)]
enum GradientKind {
    Horizontal = 0,
    Vertical = 1,
    Radial = 2,
    Diagonal = 3,
}

struct GradientSpec {
    name: &'static str,
    size: (u32, u32),
    kind: GradientKind,
    color_a: [f32; 4],
    color_b: [f32; 4],
}

const GRADIENTS: &[GradientSpec] = &[
    GradientSpec {
        name: "gradient_horizontal",
        size: (1024, 256),
        kind: GradientKind::Horizontal,
        color_a: [0.078, 0.078, 0.196, 1.0],
        color_b: [0.784, 0.843, 1.0, 1.0],
    },
    GradientSpec {
        name: "gradient_vertical",
        size: (512, 1024),
        kind: GradientKind::Vertical,
        color_a: [0.043, 0.196, 0.294, 1.0],
        color_b: [0.933, 0.713, 0.133, 1.0],
    },
    GradientSpec {
        name: "gradient_radial",
        size: (1024, 1024),
        kind: GradientKind::Radial,
        color_a: [0.035, 0.035, 0.110, 1.0],
        color_b: [0.878, 0.392, 0.392, 1.0],
    },
    GradientSpec {
        name: "gradient_diagonal",
        size: (1024, 512),
        kind: GradientKind::Diagonal,
        color_a: [0.035, 0.220, 0.392, 1.0],
        color_b: [0.996, 0.666, 0.133, 1.0],
    },
];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GradientParams {
    size: [f32; 2],
    kind: u32,
    _padding: u32,
    color_a: [f32; 4],
    color_b: [f32; 4],
}

pub async fn generate_gradients() -> anyhow::Result<()> {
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

    Ok(())
}

fn create_hidden_window(event_loop: &EventLoop<()>) -> anyhow::Result<Window> {
    let attrs = WindowAttributes::default()
        .with_visible(false)
        .with_title("gradient-generator");
    #[allow(deprecated)]
    let window = event_loop
        .create_window(attrs)
        .context("failed to create window")?;
    Ok(window)
}

async fn generate_gradient(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    bind_group_layout: &wgpu::BindGroupLayout,
    spec: &GradientSpec,
) -> anyhow::Result<()> {
    let size = spec.size;
    let params = GradientParams {
        size: [size.0 as f32, size.1 as f32],
        kind: spec.kind as u32,
        _padding: 0,
        color_a: spec.color_a,
        color_b: spec.color_b,
    };

    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(&format!("{}-params", spec.name)),
        contents: bytemuck::bytes_of(&params),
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
