//! Optional benchmark evidence, executed after the timed frames.
use std::{path::PathBuf, time::Duration};

pub(super) fn capture(
    ctx: &render::RenderContext<'_>,
    texture: &wgpu::Texture,
    name: &str,
) -> Option<PathBuf> {
    let directory = std::env::var_os("CELL_BLUEPRINT_PAN_CAPTURE_DIR")?;
    let width = texture.width();
    let height = texture.height();
    let row_bytes = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = ctx.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("Blueprint pan evidence readback"),
        size: u64::from(row_bytes) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: Some(height),
            },
        },
        texture.size(),
    );
    let submission = ctx.queue().submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            tx.send(result).unwrap();
        });
    ctx.device()
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    let mapped = buffer
        .slice(..)
        .get_mapped_range()
        .expect("GPU readback range must be mapped");
    let pixels: Vec<u8> = mapped
        .chunks_exact(row_bytes as usize)
        .flat_map(|row| row[..(width * 4) as usize].iter().copied())
        .collect();
    drop(mapped);
    buffer.unmap();
    let directory = PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{name}.png"));
    image::save_buffer(&path, &pixels, width, height, image::ColorType::Rgba8).unwrap();
    Some(path)
}
