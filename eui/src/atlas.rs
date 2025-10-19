use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use math::{Rect, Vec2};

/// Shared reference to the UI texture atlas.
pub type SharedUiAtlas = Rc<RefCell<UiAtlas>>;

/// Unique identifier for built-in UI assets managed by the atlas.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum UiAssetId {
    FrameCorner,
    FrameEdgeHorizontal,
    FrameEdgeVertical,
    CheckboxBackground,
    CheckboxCheckmark,
    RadioOuter,
    RadioInner,
}

/// Represents a resolved atlas region with UV coordinates and pixel size.
#[derive(Clone, Copy, Debug)]
pub struct AtlasRegion {
    pub uv: Rect,
    pub size: Vec2,
}

/// Internal record for an allocated atlas slot.
#[derive(Clone, Debug)]
struct AtlasEntry {
    uv: Rect,
    size: Vec2,
}

/// Simple shelf-based atlas allocator tailored for UI assets.
pub struct UiAtlas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    entries: HashMap<&'static str, AtlasEntry>,
    dirty: bool,
}

const INITIAL_SIZE: u32 = 512;

impl UiAtlas {
    pub fn new() -> Self {
        let width = INITIAL_SIZE;
        let height = INITIAL_SIZE;
        Self {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            entries: HashMap::new(),
            dirty: true,
        }
    }

    pub fn default_shared() -> SharedUiAtlas {
        Rc::new(RefCell::new(Self::new()))
    }

    pub fn texture_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn texture_data(&self) -> &[u8] {
        &self.pixels
    }

    pub fn take_dirty(&mut self) -> bool {
        let dirty = self.dirty;
        self.dirty = false;
        dirty
    }

    pub fn ensure_asset(&mut self, id: UiAssetId) -> AtlasRegion {
        let name = id.name();
        if let Some(entry) = self.entries.get(name) {
            return AtlasRegion {
                uv: entry.uv,
                size: entry.size,
            };
        }

        let image = id.generate();
        let rect = self.allocate(image.width, image.height);
        self.write(rect, &image.pixels);

        let uv = Rect::from_min_max(
            Vec2::new(
                rect.min.x / self.width as f32,
                rect.min.y / self.height as f32,
            ),
            Vec2::new(
                rect.max.x / self.width as f32,
                rect.max.y / self.height as f32,
            ),
        );
        let size = Vec2::new(image.width as f32, image.height as f32);
        let entry = AtlasEntry { uv, size };
        self.entries.insert(name, entry.clone());

        AtlasRegion { uv, size }
    }

    fn allocate(&mut self, width: u32, height: u32) -> Rect {
        if width == 0 || height == 0 {
            return Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        }

        if width > self.width {
            self.grow(width.max(self.width * 2), self.height * 2);
        }

        if self.cursor_x + width > self.width {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }

        if self.cursor_y + height > self.height {
            let new_height = (self.height * 2).max(self.cursor_y + height);
            self.grow(self.width.max(width), new_height);
        }

        let min = Vec2::new(self.cursor_x as f32, self.cursor_y as f32);
        let max = Vec2::new(
            (self.cursor_x + width) as f32,
            (self.cursor_y + height) as f32,
        );
        let rect = Rect::from_min_max(min, max);

        self.cursor_x += width;
        self.row_height = self.row_height.max(height);
        rect
    }

    fn grow(&mut self, width: u32, height: u32) {
        if width <= self.width && height <= self.height {
            return;
        }

        let new_width = width.max(self.width);
        let new_height = height.max(self.height);
        let mut new_pixels = vec![0; (new_width * new_height * 4) as usize];

        for row in 0..self.height {
            let src_start = (row * self.width * 4) as usize;
            let src_end = src_start + (self.width * 4) as usize;
            let dst_start = (row * new_width * 4) as usize;
            let dst_end = dst_start + (self.width * 4) as usize;
            new_pixels[dst_start..dst_end].copy_from_slice(&self.pixels[src_start..src_end]);
        }

        self.width = new_width;
        self.height = new_height;
        self.pixels = new_pixels;
        self.dirty = true;
    }

    fn write(&mut self, rect: Rect, pixels: &[u8]) {
        let width = rect.width() as usize;
        let height = rect.height() as usize;
        if width == 0 || height == 0 {
            return;
        }

        let stride = self.width as usize * 4;
        for row in 0..height {
            let src_start = row * width * 4;
            let src_end = src_start + width * 4;
            let dst_row = rect.min.y as usize + row;
            let dst_start = dst_row * stride + rect.min.x as usize * 4;
            let dst_end = dst_start + width * 4;
            self.pixels[dst_start..dst_end].copy_from_slice(&pixels[src_start..src_end]);
        }
        self.dirty = true;
    }
}

struct GeneratedImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl UiAssetId {
    fn name(self) -> &'static str {
        match self {
            UiAssetId::FrameCorner => "ui.frame.corner",
            UiAssetId::FrameEdgeHorizontal => "ui.frame.edge.horizontal",
            UiAssetId::FrameEdgeVertical => "ui.frame.edge.vertical",
            UiAssetId::CheckboxBackground => "ui.checkbox.background",
            UiAssetId::CheckboxCheckmark => "ui.checkbox.checkmark",
            UiAssetId::RadioOuter => "ui.radio.outer",
            UiAssetId::RadioInner => "ui.radio.inner",
        }
    }

    fn generate(self) -> GeneratedImage {
        match self {
            UiAssetId::FrameCorner => generate_corner_texture(64, 18.0),
            UiAssetId::FrameEdgeHorizontal => generate_horizontal_edge_texture(256, 32),
            UiAssetId::FrameEdgeVertical => generate_vertical_edge_texture(32, 256),
            UiAssetId::CheckboxBackground => generate_checkbox_background(48, 48, 10.0),
            UiAssetId::CheckboxCheckmark => generate_checkbox_mark(32, 32),
            UiAssetId::RadioOuter => generate_radio_outer(48),
            UiAssetId::RadioInner => generate_radio_inner(28),
        }
    }
}

fn generate_corner_texture(size: u32, radius: f32) -> GeneratedImage {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let radius = radius.max(1.0);
    let softness = 1.5;
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) as usize * 4;
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let dx = (size as f32 - px).max(0.0);
            let dy = (size as f32 - py).max(0.0);
            let dist = (dx * dx + dy * dy).sqrt() - radius;
            let alpha = smoothstep(softness, -softness, dist);
            let glow = smoothstep(radius * 0.8, radius * 1.05, (dx * dx + dy * dy).sqrt());
            let base = 0.82 + glow * 0.18;
            let color = (base * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    GeneratedImage {
        width: size,
        height: size,
        pixels,
    }
}

fn generate_horizontal_edge_texture(width: u32, height: u32) -> GeneratedImage {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        let v = y as f32 / (height - 1).max(1) as f32;
        let alpha = smoothstep(0.0, 1.0, 1.0 - v) * 0.9;
        for x in 0..width {
            let idx = (y * width + x) as usize * 4;
            let glow = smoothstep(0.0, 0.5, v) * 0.25;
            let base = 0.75 + glow;
            let color = (base * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    GeneratedImage {
        width,
        height,
        pixels,
    }
}

fn generate_vertical_edge_texture(width: u32, height: u32) -> GeneratedImage {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let u = x as f32 / (width - 1).max(1) as f32;
            let alpha = smoothstep(0.0, 1.0, 1.0 - u) * 0.9;
            let glow = smoothstep(0.0, 0.5, u) * 0.25;
            let base = 0.75 + glow;
            let idx = (y * width + x) as usize * 4;
            let color = (base * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    GeneratedImage {
        width,
        height,
        pixels,
    }
}

fn generate_checkbox_background(width: u32, height: u32, radius: f32) -> GeneratedImage {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let half_w = (width as f32 - 1.0) * 0.5;
    let half_h = (height as f32 - 1.0) * 0.5;
    for y in 0..height {
        for x in 0..width {
            let idx = (y * width + x) as usize * 4;
            let px = x as f32 - half_w;
            let py = y as f32 - half_h;
            let dist = rounded_rect_distance(px, py, half_w, half_h, radius);
            let fill = smoothstep(2.0, -2.0, dist);
            let border = smoothstep(1.0, -1.0, dist + 2.0) - smoothstep(1.5, -1.5, dist);
            let base = 0.18 + fill * 0.2 + border * 0.4;
            let alpha = (fill.max(border) * 255.0).round().clamp(0.0, 255.0) as u8;
            let color = (base * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = alpha;
        }
    }
    GeneratedImage {
        width,
        height,
        pixels,
    }
}

fn generate_checkbox_mark(width: u32, height: u32) -> GeneratedImage {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let idx = (y * width + x) as usize * 4;
            let fx = x as f32 / (width - 1).max(1) as f32;
            let fy = y as f32 / (height - 1).max(1) as f32;
            let diag1 = (fy - (0.2 + fx * 0.6)).abs();
            let diag2 = (fy - (0.8 - fx * 0.4)).abs();
            let mask = smoothstep(0.18, 0.0, diag1.min(diag2));
            let color = (0.95 * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = (mask * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    GeneratedImage {
        width,
        height,
        pixels,
    }
}

fn generate_radio_outer(size: u32) -> GeneratedImage {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let radius = (size as f32 - 2.0) * 0.5;
    let thickness = radius * 0.35;
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) as usize * 4;
            let px = x as f32 - (size as f32 - 1.0) * 0.5;
            let py = y as f32 - (size as f32 - 1.0) * 0.5;
            let dist = (px * px + py * py).sqrt();
            let ring = smoothstep(radius + 1.5, radius - 1.5, dist)
                * (1.0 - smoothstep(radius - thickness + 1.5, radius - thickness - 1.5, dist));
            let glow = smoothstep(radius * 1.2, radius * 0.8, dist);
            let base = 0.75 + glow * 0.2;
            let color = (base * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = (ring * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    GeneratedImage {
        width: size,
        height: size,
        pixels,
    }
}

fn generate_radio_inner(size: u32) -> GeneratedImage {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let radius = (size as f32 - 2.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) as usize * 4;
            let px = x as f32 - (size as f32 - 1.0) * 0.5;
            let py = y as f32 - (size as f32 - 1.0) * 0.5;
            let dist = (px * px + py * py).sqrt();
            let fill = smoothstep(radius + 1.0, radius - 1.0, dist);
            let color = (0.95 * 255.0) as u8;
            pixels[idx] = color;
            pixels[idx + 1] = color;
            pixels[idx + 2] = color;
            pixels[idx + 3] = (fill * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    GeneratedImage {
        width: size,
        height: size,
        pixels,
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rounded_rect_distance(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let kx = (px.abs() - (half_w - radius)).max(0.0);
    let ky = (py.abs() - (half_h - radius)).max(0.0);
    (kx * kx + ky * ky).sqrt() - radius
}
