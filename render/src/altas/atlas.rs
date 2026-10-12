#![allow(dead_code)]

use ahash::AHashMap;
use anyhow::{Context, anyhow, ensure};
use std::path::Path;
use std::sync::mpsc;

use super::GPU_READBACK_TIMEOUT;

const MAX_PAGE_DIM: u32 = 8192;
const COPY_ALIGNMENT: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Rect {
    fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn origin(&self) -> (u32, u32) {
        (self.x, self.y)
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    fn area(&self) -> u32 {
        self.w * self.h
    }

    fn fits(&self, width: u32, height: u32) -> bool {
        self.w >= width && self.h >= height
    }

    fn contains(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x + other.w <= self.x + self.w
            && other.y + other.h <= self.y + self.h
    }
}

/// Simple MaxRects allocator implementation (Best Short Side Fit heuristic).
#[derive(Debug)]
pub(crate) struct RectAllocator {
    width: u32,
    height: u32,
    free: Vec<Rect>,
}

impl RectAllocator {
    pub(crate) fn new(width: u32, height: u32) -> anyhow::Result<Self> {
        ensure!(width > 0 && height > 0, "allocator size must be positive");
        Ok(Self {
            width,
            height,
            free: vec![Rect::new(0, 0, width, height)],
        })
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn allocate(&mut self, width: u32, height: u32) -> Option<Rect> {
        if width == 0 || height == 0 || width > self.width || height > self.height {
            return None;
        }

        let mut best_idx: Option<usize> = None;
        let mut best_short_side = u32::MAX;
        let mut best_long_side = u32::MAX;

        for (idx, rect) in self.free.iter().enumerate() {
            if !rect.fits(width, height) {
                continue;
            }

            let leftover_h = rect.w - width;
            let leftover_v = rect.h - height;
            let short_side = leftover_h.min(leftover_v);
            let long_side = leftover_h.max(leftover_v);

            if short_side < best_short_side
                || (short_side == best_short_side && long_side < best_long_side)
            {
                best_idx = Some(idx);
                best_short_side = short_side;
                best_long_side = long_side;
            }
        }

        let best_idx = best_idx?;
        let chosen = self.free[best_idx];
        let placed = Rect::new(chosen.x, chosen.y, width, height);

        self.split_free_rectangles(placed);
        self.prune_free_list();

        Some(placed)
    }

    pub(crate) fn free(&mut self, rect: Rect) {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        self.free.push(rect);
        self.prune_free_list();
    }

    fn split_free_rectangles(&mut self, used: Rect) {
        let mut split = Vec::with_capacity(self.free.len() + 3);

        for free_rect in self.free.drain(..) {
            let free_right = free_rect.x + free_rect.w;
            let free_bottom = free_rect.y + free_rect.h;
            let used_right = used.x + used.w;
            let used_bottom = used.y + used.h;

            if used.x >= free_right
                || used_right <= free_rect.x
                || used.y >= free_bottom
                || used_bottom <= free_rect.y
            {
                split.push(free_rect);
                continue;
            }

            if used.x > free_rect.x {
                split.push(Rect::new(
                    free_rect.x,
                    free_rect.y,
                    used.x - free_rect.x,
                    free_rect.h,
                ));
            }
            if used_right < free_right {
                split.push(Rect::new(
                    used_right,
                    free_rect.y,
                    free_right - used_right,
                    free_rect.h,
                ));
            }
            if used.y > free_rect.y {
                split.push(Rect::new(
                    free_rect.x,
                    free_rect.y,
                    free_rect.w,
                    used.y - free_rect.y,
                ));
            }
            if used_bottom < free_bottom {
                split.push(Rect::new(
                    free_rect.x,
                    used_bottom,
                    free_rect.w,
                    free_bottom - used_bottom,
                ));
            }
        }

        self.free = split;
    }

    fn prune_free_list(&mut self) {
        // Remove fully contained rectangles
        let mut i = 0;
        while i < self.free.len() {
            let mut j = i + 1;
            let mut remove_i = false;
            while j < self.free.len() {
                if self.free[i].contains(&self.free[j]) {
                    self.free.swap_remove(j);
                } else if self.free[j].contains(&self.free[i]) {
                    self.free.swap_remove(i);
                    remove_i = true;
                    break;
                } else {
                    j += 1;
                }
            }
            if !remove_i {
                i += 1;
            }
        }
    }
}

pub struct AtlasPage {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub(crate) allocator: RectAllocator,
    pub size: (u32, u32),
    pub mip_level_count: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct AtlasEntry {
    pub page: u32,
    pub rect: (u32, u32, u32, u32), // x, y, w, h
    pub uv: [f32; 4],
}

pub struct TextureAtlas {
    pub pages: Vec<AtlasPage>,
    pub entries: AHashMap<String, AtlasEntry>,
    pub format: wgpu::TextureFormat,
    pub usage: wgpu::TextureUsages,
    max_page_size: (u32, u32),
    mip_level_count: u32,
}

impl TextureAtlas {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
        page_size: (u32, u32),
        mip_level_count: u32,
    ) -> anyhow::Result<Self> {
        ensure!(page_size.0 > 0 && page_size.1 > 0, "page size must be > 0");
        ensure!(
            page_size.0 <= MAX_PAGE_DIM && page_size.1 <= MAX_PAGE_DIM,
            "page size exceeds {MAX_PAGE_DIM}"
        );
        ensure!(mip_level_count > 0, "mip_level_count must be > 0");

        let mut atlas = Self {
            pages: Vec::new(),
            entries: AHashMap::default(),
            format,
            usage: usage
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            max_page_size: page_size,
            mip_level_count,
        };
        atlas.create_page(device)?;
        Ok(atlas)
    }

    /// Insert raw RGBA8 pixel data into the atlas under the provided key.
    pub fn insert_rgba8(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: impl Into<String>,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> anyhow::Result<AtlasEntry> {
        ensure!(
            data.len() as u32 == width * height * 4,
            "data len mismatch: expected {} got {}",
            width * height * 4,
            data.len()
        );
        self.insert_raw(device, queue, key, width, height, data, 4)
    }

    /// Insert arbitrary pixel data with specified bytes per pixel.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_raw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: impl Into<String>,
        width: u32,
        height: u32,
        data: &[u8],
        bytes_per_pixel: u32,
    ) -> anyhow::Result<AtlasEntry> {
        ensure!(width > 0 && height > 0, "texture dimensions must be > 0");
        ensure!(
            width <= self.max_page_size.0 && height <= self.max_page_size.1,
            "texture {}x{} exceeds page capacity {:?}",
            width,
            height,
            self.max_page_size
        );
        ensure!(bytes_per_pixel > 0, "bytes_per_pixel must be > 0");

        let key = key.into();
        if let Some(entry) = self.entries.get(&key) {
            return Ok(*entry);
        }

        let (page_index, rect) = self.allocate_rect(device, width, height)?;
        let page = &self.pages[page_index as usize];

        write_texture_with_alignment(
            queue,
            &page.texture,
            (rect.x, rect.y),
            (width, height),
            data,
            bytes_per_pixel,
        );

        let uv = self.compute_uv(page, &rect);
        let entry = AtlasEntry {
            page: page_index,
            rect: (rect.x, rect.y, rect.w, rect.h),
            uv,
        };
        self.entries.insert(key.clone(), entry);
        Ok(entry)
    }

    pub fn get(&self, key: &str) -> Option<&AtlasEntry> {
        self.entries.get(key)
    }

    pub fn remove(&mut self, key: &str) -> Option<AtlasEntry> {
        if let Some(entry) = self.entries.remove(key) {
            if let Some(page) = self.pages.get_mut(entry.page as usize) {
                let rect = Rect::new(entry.rect.0, entry.rect.1, entry.rect.2, entry.rect.3);
                page.allocator.free(rect);
            }
            Some(entry)
        } else {
            None
        }
    }

    /// Dump the given page to disk as a PNG image. Useful for debugging atlas layout.
    pub fn save_page_png(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        page_index: usize,
        path: impl AsRef<Path>,
    ) -> anyhow::Result<()> {
        let page = self
            .pages
            .get(page_index)
            .ok_or_else(|| anyhow!("page index {page_index} out of bounds"))?;

        ensure!(
            self.format.block_dimensions() == (1, 1),
            "save_page_png currently supports only 1x1 block formats"
        );
        let bytes_per_pixel = self
            .format
            .block_copy_size(None)
            .context("unable to determine texture block size")?;
        ensure!(
            bytes_per_pixel == 4,
            "save_page_png currently supports 4 byte texels (RGBA8)"
        );
        let row_bytes = page.size.0 * bytes_per_pixel;
        let aligned_row = align_to(row_bytes, COPY_ALIGNMENT);
        let buffer_size = aligned_row as u64 * page.size.1 as u64;

        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("atlas-readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("atlas-save-cmd"),
        });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &page.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(aligned_row),
                    rows_per_image: Some(page.size.1),
                },
            },
            wgpu::Extent3d {
                width: page.size.0,
                height: page.size.1,
                depth_or_array_layers: 1,
            },
        );

        queue.submit([encoder.finish()]);

        let buffer_slice = buffer.slice(..);
        let (sender, receiver) = mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = sender.send(res);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(GPU_READBACK_TIMEOUT),
            })
            .context("waiting for atlas GPU readback failed")?;

        receiver
            .recv_timeout(GPU_READBACK_TIMEOUT)
            .context("timed out waiting for atlas map_async result")?
            .context("mapping atlas readback buffer failed")?;

        let data = buffer_slice
            .get_mapped_range()
            .context("accessing atlas GPU readback range failed")?;
        let mut pixels = vec![0u8; (row_bytes * page.size.1) as usize];

        for row in 0..page.size.1 as usize {
            let src_offset = row * aligned_row as usize;
            let dst_offset = row * row_bytes as usize;
            pixels[dst_offset..dst_offset + row_bytes as usize]
                .copy_from_slice(&data[src_offset..src_offset + row_bytes as usize]);
        }
        drop(data);
        buffer.unmap();

        image::save_buffer(
            path,
            &pixels,
            page.size.0,
            page.size.1,
            image::ExtendedColorType::Rgba8,
        )
        .context("failed to save atlas page to png")?;

        Ok(())
    }

    fn allocate_rect(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> anyhow::Result<(u32, Rect)> {
        for (index, page) in self.pages.iter_mut().enumerate() {
            if let Some(rect) = page.allocator.allocate(width, height) {
                return Ok((index as u32, rect));
            }
        }

        self.create_page(device)?;
        let last_index = (self.pages.len() - 1) as u32;
        let rect = self
            .pages
            .last_mut()
            .unwrap()
            .allocator
            .allocate(width, height)
            .ok_or_else(|| anyhow!("failed to allocate rect after adding page"))?;
        Ok((last_index, rect))
    }

    fn create_page(&mut self, device: &wgpu::Device) -> anyhow::Result<()> {
        let size = self.max_page_size;
        let descriptor = wgpu::TextureDescriptor {
            label: Some("atlas-page"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: self.mip_level_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: self.usage,
            view_formats: &[],
        };
        let texture = device.create_texture(&descriptor);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let allocator = RectAllocator::new(size.0, size.1)?;

        self.pages.push(AtlasPage {
            texture,
            view,
            allocator,
            size,
            mip_level_count: self.mip_level_count,
        });
        Ok(())
    }

    fn compute_uv(&self, page: &AtlasPage, rect: &Rect) -> [f32; 4] {
        let inv_w = 1.0 / page.size.0 as f32;
        let inv_h = 1.0 / page.size.1 as f32;
        [
            rect.x as f32 * inv_w,
            rect.y as f32 * inv_h,
            (rect.x + rect.w) as f32 * inv_w,
            (rect.y + rect.h) as f32 * inv_h,
        ]
    }
}

fn write_texture_with_alignment(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    destination: (u32, u32),
    size: (u32, u32),
    data: &[u8],
    bytes_per_pixel: u32,
) {
    let (dst_x, dst_y) = destination;
    let (width, height) = size;
    let row_bytes = width * bytes_per_pixel;
    let aligned_row = align_to(row_bytes, COPY_ALIGNMENT);

    if aligned_row == row_bytes {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: dst_x,
                    y: dst_y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(aligned_row),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    } else {
        let mut staging = vec![0u8; aligned_row as usize * height as usize];
        for row in 0..height as usize {
            let dst_offset = row * aligned_row as usize;
            let src_offset = row * row_bytes as usize;
            staging[dst_offset..dst_offset + row_bytes as usize]
                .copy_from_slice(&data[src_offset..src_offset + row_bytes as usize]);
        }

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: dst_x,
                    y: dst_y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &staging,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(aligned_row),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

fn align_to(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment) * alignment
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    use image::GenericImageView;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::{SystemTime, UNIX_EPOCH};

    // Synchronous device polling and filesystem readback require the native host.
    #[cfg(not(target_arch = "wasm32"))]
    fn init_test_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = match instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
            {
                Ok(adapter) => adapter,
                Err(_) => return None,
            };

            (adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await)
                .ok()
        })
    }

    #[test]
    fn rect_allocator_simple() {
        let mut alloc = RectAllocator::new(64, 64).unwrap();
        let r1 = alloc.allocate(32, 32).unwrap();
        let r2 = alloc.allocate(16, 16).unwrap();
        assert_ne!(r1.x, r2.x);
        alloc.free(r1);
        let r3 = alloc.allocate(32, 32).unwrap();
        assert_eq!(r3.w, 32);
    }

    #[test]
    fn rect_allocator_splits_every_intersecting_free_rectangle() {
        let mut alloc = RectAllocator::new(100, 100).unwrap();

        alloc.allocate(60, 60).unwrap();
        alloc.allocate(40, 80).unwrap();

        assert!(alloc.allocate(100, 40).is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn atlas_insert_and_save_png() {
        let Some((device, queue)) = init_test_device() else {
            eprintln!("wgpu adapter unavailable; skipping atlas_insert_and_save_png test");
            return;
        };

        let mut atlas = TextureAtlas::new(
            &device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureUsages::empty(),
            (32, 32),
            1,
        )
        .unwrap();

        let expected_a = [
            [255u8, 0, 0, 255],
            [0u8, 255, 0, 255],
            [0u8, 0, 255, 255],
            [255u8, 255, 255, 255],
        ];
        let expected_b = [
            [255u8, 255, 255, 255],
            [0u8, 0, 255, 255],
            [0u8, 255, 0, 255],
            [255u8, 0, 0, 255],
        ];

        let img_a: Vec<u8> = expected_a.iter().flatten().copied().collect();
        let img_b: Vec<u8> = expected_b.iter().flatten().copied().collect();

        let entry_a = atlas
            .insert_rgba8(&device, &queue, "a", 2, 2, &img_a)
            .expect("insert image a");
        let entry_b = atlas
            .insert_rgba8(&device, &queue, "b", 2, 2, &img_b)
            .expect("insert image b");

        assert_ne!(entry_a.rect, entry_b.rect);

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let output_path = std::env::temp_dir().join(format!("atlas_test_{timestamp}.png"));

        atlas
            .save_page_png(&device, &queue, 0, &output_path)
            .expect("save atlas page");

        let img = image::open(&output_path).expect("load saved atlas");
        assert_eq!(img.dimensions(), (32, 32));
        let pixels = img.to_rgba8();

        let verify_block = |entry: &AtlasEntry, expected: &[[u8; 4]]| {
            let mut idx = 0;
            for y in 0..entry.rect.3 {
                for x in 0..entry.rect.2 {
                    let px = pixels.get_pixel(entry.rect.0 + x, entry.rect.1 + y).0;
                    assert_eq!(px, expected[idx], "pixel mismatch at ({x},{y})");
                    idx += 1;
                }
            }
        };

        verify_block(&entry_a, &expected_a);
        verify_block(&entry_b, &expected_b);

        std::fs::remove_file(output_path).ok();
    }
}
