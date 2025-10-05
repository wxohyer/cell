use math::{Color32, GlyphQuad, MeshBuilder, Rect, Stroke, UiMesh, Vec2};

use crate::font::{FontAtlas, TextLayout};

/// 描边样式，封装颜色与宽度，方便调用 MeshBuilder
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

/// 渲染器：收集所有 UI 几何并构建最终 Mesh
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

    /// 绘制矩形，可选填充与描边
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

    /// 绘制文本：由 FontAtlas 布局，并将每个字形转为 Mesh 中的 glyph quad
    pub fn draw_text(&mut self, origin: Vec2, text: &str, color: Color32, font_size: f32) -> Rect {
        if text.is_empty() {
            return Rect::from_min_max(origin, origin);
        }

        let TextLayout { bounds, glyphs } = self.font.layout_text(text, font_size, origin);
        for glyph in glyphs {
            self.builder.add_glyph(GlyphQuad {
                min: glyph.rect.min,
                max: glyph.rect.max,
                uv_min: glyph.uv_min,
                uv_max: glyph.uv_max,
                color,
            });
        }
        bounds
    }

    pub fn into_mesh(self) -> UiMesh {
        self.builder.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontAtlas;
    use math::Vec2;

    #[test]
    fn draw_text_empty_returns_zero_rect() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font);
        let origin = Vec2::new(10.0, 10.0);
        let rect = r.draw_text(origin, "", math::Color32::white(), 12.0);
        assert_eq!(rect.min, origin);
        assert_eq!(rect.max, origin);
    }

    #[test]
    fn draw_rect_and_text_produces_mesh_vertices() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font);
        r.draw_rect(
            math::Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)),
            Some(math::Color32::white()),
            None,
        );
        r.draw_text(Vec2::new(2.0, 2.0), "Hi", math::Color32::white(), 12.0);
        let mesh = r.into_mesh();
        assert!(!mesh.vertices.is_empty() || !mesh.indices.is_empty());
    }
}
