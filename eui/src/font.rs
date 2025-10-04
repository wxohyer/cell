use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use fontdue::layout::{CoordinateSystem, GlyphPosition, Layout, LayoutSettings, TextStyle};
use fontdue::{Font, FontSettings};

use math::{Rect, Vec2};

const INITIAL_ATLAS_SIZE: u32 = 512;

#[derive(Clone, Debug)]
pub struct TextGlyph {
    pub rect: Rect,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
}

#[derive(Clone, Debug)]
pub struct TextLayout {
    pub bounds: Rect,
    pub glyphs: Vec<TextGlyph>,
}

#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
struct GlyphKey {
    glyph_index: usize,
    px_key: u16,
}

#[derive(Clone, Debug)]
struct GlyphInfo {
    uv_min: Vec2,
    uv_max: Vec2,
    size: Vec2,
    bearing: Vec2,
}

pub type SharedFontAtlas = Rc<RefCell<FontAtlas>>;

pub struct FontAtlas {
    font: Font,
    atlas: Vec<u8>,
    width: u32,
    height: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    glyphs: HashMap<GlyphKey, GlyphInfo>,
    dirty: bool,
}

impl FontAtlas {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let font = Font::from_bytes(bytes, FontSettings::default())
            .expect("failed to load font from bytes");
        let width = INITIAL_ATLAS_SIZE;
        let height = INITIAL_ATLAS_SIZE;
        Self {
            font,
            atlas: vec![0; (width * height) as usize],
            width,
            height,
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            glyphs: HashMap::new(),
            dirty: true,
        }
    }

    pub fn default_shared() -> SharedFontAtlas {
        Rc::new(RefCell::new(Self::default()))
    }

    pub fn layout_text(&mut self, text: &str, font_size: f32, origin: Vec2) -> TextLayout {
        let mut layout = Layout::new(CoordinateSystem::PositiveYDown);
        layout.reset(&LayoutSettings {
            max_width: None,
            max_height: None,
            ..Default::default()
        });
        layout.append(
            &[&self.font],
            &TextStyle {
                text,
                px: font_size,
                font_index: 0,
                user_data: 0,
            },
        );

        let mut glyph_quads = Vec::new();
        let mut min = Vec2::new(f32::MAX, f32::MAX);
        let mut max = Vec2::new(f32::MIN, f32::MIN);

        for glyph in layout.glyphs() {
            if glyph.width == 0 || glyph.height == 0 {
                continue;
            }

            let info = self.get_or_insert(glyph);
            let x = origin.x + glyph.x + info.bearing.x;
            let y = origin.y + glyph.y + info.bearing.y;
            let rect =
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + info.size.x, y + info.size.y));

            min.x = min.x.min(rect.min.x);
            min.y = min.y.min(rect.min.y);
            max.x = max.x.max(rect.max.x);
            max.y = max.y.max(rect.max.y);

            glyph_quads.push(TextGlyph {
                rect,
                uv_min: info.uv_min,
                uv_max: info.uv_max,
            });
        }

        if glyph_quads.is_empty() {
            return TextLayout {
                bounds: Rect::from_min_max(origin, origin),
                glyphs: glyph_quads,
            };
        }

        TextLayout {
            bounds: Rect::from_min_max(min, max),
            glyphs: glyph_quads,
        }
    }

    pub fn texture_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn texture_data(&self) -> &[u8] {
        &self.atlas
    }

    pub fn take_dirty(&mut self) -> bool {
        let dirty = self.dirty;
        self.dirty = false;
        dirty
    }

    fn get_or_insert(&mut self, glyph: &GlyphPosition<usize>) -> &GlyphInfo {
        let key = GlyphKey {
            glyph_index: glyph.key.glyph_index as usize,
            px_key: (glyph.key.px * 64.0).round() as u16,
        };

        if !self.glyphs.contains_key(&key) {
            let (metrics, bitmap) = self
                .font
                .rasterize_indexed(glyph.key.glyph_index, glyph.key.px);
            self.insert_glyph(key, &metrics, &bitmap);
        }

        self.glyphs.get(&key).unwrap()
    }

    fn insert_glyph(&mut self, key: GlyphKey, metrics: &fontdue::Metrics, bitmap: &[u8]) {
        let width = metrics.width as u32;
        let height = metrics.height as u32;
        if width == 0 || height == 0 {
            self.glyphs.insert(
                key,
                GlyphInfo {
                    uv_min: Vec2::new(0.0, 0.0),
                    uv_max: Vec2::new(0.0, 0.0),
                    size: Vec2::new(0.0, 0.0),
                    bearing: Vec2::new(metrics.xmin as f32, metrics.ymin as f32),
                },
            );
            return;
        }

        if self.cursor_x + width >= self.width {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }
        while self.cursor_y + height >= self.height {
            self.grow_atlas();
        }

        for row in 0..height {
            let dst_index = ((self.cursor_y + row) * self.width + self.cursor_x) as usize;
            let src_index = (row * width) as usize;
            self.atlas[dst_index..dst_index + width as usize]
                .copy_from_slice(&bitmap[src_index..src_index + width as usize]);
        }

        let uv_min = Vec2::new(
            self.cursor_x as f32 / self.width as f32,
            self.cursor_y as f32 / self.height as f32,
        );
        let uv_max = Vec2::new(
            (self.cursor_x + width) as f32 / self.width as f32,
            (self.cursor_y + height) as f32 / self.height as f32,
        );

        self.glyphs.insert(
            key,
            GlyphInfo {
                uv_min,
                uv_max,
                size: Vec2::new(width as f32, height as f32),
                bearing: Vec2::new(metrics.xmin as f32, metrics.ymin as f32),
            },
        );

        self.cursor_x += width + 1;
        self.row_height = self.row_height.max(height + 1);
        self.dirty = true;
    }

    fn grow_atlas(&mut self) {
        let new_height = self.height * 2;
        let mut new_atlas = vec![0; (self.width * new_height) as usize];
        for row in 0..self.height {
            let src_start = (row * self.width) as usize;
            let src_end = src_start + self.width as usize;
            let dst_start = (row * self.width) as usize;
            let dst_end = dst_start + self.width as usize;
            new_atlas[dst_start..dst_end].copy_from_slice(&self.atlas[src_start..src_end]);
        }
        self.atlas = new_atlas;
        self.height = new_height;
        self.dirty = true;
    }
}

impl Default for FontAtlas {
    fn default() -> Self {
        Self::from_bytes(include_bytes!("../assets/simsun.ttf"))
    }
}
