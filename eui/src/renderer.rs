use math::{Color32, Mesh, MeshBuilder, Rect, Stroke, Vec2};

use crate::font::{FontAtlas, TextLayout};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    pub color: Color32,
    pub width: f32,
}

impl StrokeStyle {
    pub fn new(color: Color32, width: f32) -> Self {
        Self { color, width }
    }
}

pub struct Renderer<'a> {
    builder: MeshBuilder,
    font: &'a mut FontAtlas,
}

impl<'a> Renderer<'a> {
    pub fn new(font: &'a mut FontAtlas) -> Self {
        Self {
            builder: MeshBuilder::new(),
            font,
        }
    }

    pub fn draw_rect(&mut self, rect: Rect, fill: Option<Color32>, stroke: Option<StrokeStyle>) {
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        self.builder.add_rect(rect, fill, stroke);
    }

    pub fn draw_text(&mut self, origin: Vec2, text: &str, color: Color32, font_size: f32) -> Rect {
        if text.is_empty() {
            return Rect::from_min_max(origin, origin);
        }

        let TextLayout { bounds, glyphs } = self.font.layout_text(text, font_size, origin);
        for glyph in glyphs {
            self.builder.add_glyph(math::GlyphQuad {
                min: glyph.rect.min,
                max: glyph.rect.max,
                uv_min: glyph.uv_min,
                uv_max: glyph.uv_max,
                color,
            });
        }
        bounds
    }

    pub fn into_mesh(self) -> Mesh {
        self.builder.finish()
    }
}
