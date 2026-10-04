//! Reproducible offscreen evidence using the same scene producer as the interactive viewer.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    pollster::block_on(capture())
}
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
async fn capture() -> anyhow::Result<()> {
    use cell_graphics::paint_image::ExternalImageId;
    use gaussian_splatting::{
        host,
        scene::{LabScene, OccluderPlacement},
    };
    use math::Vec2;
    use render::{RenderContext, UiMeshRenderer};
    use std::{path::PathBuf, sync::Arc};
    let args: Vec<_> = std::env::args().collect();
    let output = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("captures"));
    std::fs::create_dir_all(&output)?;
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await?;
    let info = adapter.get_info();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await?;
    let ctx = RenderContext::new(instance, device, queue, None, None);
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let (cloud, label) = host::initial_cloud().map_err(anyhow::Error::msg)?;
    let mut scene = LabScene::new(cloud, label.clone()).map_err(anyhow::Error::msg)?;
    let width = 1280u32;
    let height = 960u32;
    let size = Vec2::new(width as f32, height as f32);
    let image = ExternalImageId::new();
    let mut ui = UiMeshRenderer::new_with_format(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut records = Vec::new();
    for (name, occluder) in [
        ("model", OccluderPlacement::Hidden),
        ("mesh-front", OccluderPlacement::Front),
        ("mesh-intersection", OccluderPlacement::Middle),
        ("mesh-behind", OccluderPlacement::Back),
    ] {
        scene.settings.occluder = occluder;
        let start = std::time::Instant::now();
        let mut encoder = ctx.device().create_command_encoder(&Default::default());
        let mut pins = ctx.device_resources().new_frame()?;
        scene
            .encode(
                &mut eui_winit::UiGpuFrame {
                    resources: &mut render::core::frame_resources::FrameResourceBudget::new(
                        Default::default(),
                    ),
                    context: &ctx,
                    encoder: &mut encoder,
                    pins: &mut pins,
                    images: ui.external_images_mut(),
                    logical_size: size,
                    physical_size: (width, height),
                    scale_factor: 1.,
                },
                image,
                size,
            )
            .map_err(anyhow::Error::msg)?;
        let target = ui.external_images_mut().get(image).unwrap().clone();
        let stride = (width * 4).div_ceil(256) * 256;
        let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("Gaussian capture readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target.texture(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        ctx.device_resources()
            .submit_tracked(encoder.finish(), pins)?;
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(30)),
        })?;
        rx.recv_timeout(std::time::Duration::from_secs(30))??;
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped");
        let rgba: Vec<u8> = mapped
            .chunks(stride as usize)
            .flat_map(|row| row[..(width * 4) as usize].iter().copied())
            .collect();
        drop(mapped);
        buffer.unmap();
        let path = output.join(format!("{name}.png"));
        image::save_buffer(&path, &rgba, width, height, image::ColorType::Rgba8)?;
        let m = scene.metrics();
        records.push(serde_json::json!({"image":path,"point_count":m.point_count,"gaussian_gpu_bytes":m.gpu_bytes,"sort_ms":m.sort_ms,"sort_upload_bytes":m.sort_upload_bytes,"mesh_draw_calls":m.mesh_draw_calls,"encode_submit_readback_ms":elapsed}));
    }
    if let Some(error) = scope.pop().await {
        anyhow::bail!("GPU validation: {error}");
    }
    let report = serde_json::json!({"model":label,"adapter":format!("{info:?}"),"width":width,"height":height,"note":"End-to-end timings include encoding, submission, waiting and readback; not GPU timestamps. First frame includes resource and pipeline setup.","frames":records});
    std::fs::write(
        output.join("capture.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
