use std::f32::consts::PI;

use math::{Circle, Color32, GlyphQuad, MeshBuilder, Rect, Stroke, UiMesh, Vec2};

use crate::frame::Shadow;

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

    /// 绘制圆角矩形，支持填充与描边。
    pub fn draw_rounded_rect(
        &mut self,
        rect: Rect,
        rounding: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        let points = rounded_rect_points(rect, rounding, 8);
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        self.builder.add_polygon(&points, fill, stroke);
    }

    /// 绘制带阴影的圆角矩形。阴影参数为 [`Shadow`]，当颜色透明或模糊为零时将跳过阴影绘制。
    pub fn draw_rounded_rect_with_shadow(
        &mut self,
        rect: Rect,
        rounding: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        let points = rounded_rect_points(rect, rounding, 8);
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            self.builder.add_polygon_shadow(
                &points,
                shadow.offset,
                shadow.spread,
                shadow.blur,
                shadow.color,
            );
        }
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        self.builder.add_polygon(&points, fill, stroke);
    }

    /// 绘制圆形，指定中心、半径与可选的填充/描边
    pub fn draw_circle(
        &mut self,
        center: Vec2,
        radius: f32,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        if radius <= 0.0 {
            return;
        }

        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        self.builder
            .add_circle(Circle::new(center, radius), 32, fill, stroke);
    }

    pub fn layout_text(
        &mut self,
        text: &str,
        font_size: f32,
        origin: Vec2,
        max_width: Option<f32>,
    ) -> TextLayout {
        self.font.layout_text(text, font_size, origin, max_width)
    }

    /// 绘制文本：由 FontAtlas 布局，并将每个字形转为 Mesh 中的 glyph quad
    pub fn draw_text_layout(&mut self, layout: &TextLayout, color: Color32) {
        for glyph in &layout.glyphs {
            self.builder.add_glyph(GlyphQuad {
                min: glyph.rect.min,
                max: glyph.rect.max,
                uv_min: glyph.uv_min,
                uv_max: glyph.uv_max,
                color,
            });
        }
    }

    pub fn draw_text(
        &mut self,
        origin: Vec2,
        text: &str,
        color: Color32,
        font_size: f32,
        max_width: Option<f32>,
    ) -> TextLayout {
        if text.is_empty() {
            return TextLayout {
                bounds: Rect::from_min_max(origin, origin),
                glyphs: Vec::new(),
            };
        }

        let layout = self.layout_text(text, font_size, origin, max_width);
        self.draw_text_layout(&layout, color);
        layout
    }

    pub fn into_mesh(self) -> UiMesh {
        self.builder.finish()
    }
}

fn rounded_rect_points(rect: Rect, radius: f32, segments_per_corner: usize) -> Vec<Vec2> {
    let radius = radius
        .max(0.0)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    if radius <= f32::EPSILON {
        return vec![
            Vec2::new(rect.min.x, rect.min.y),
            Vec2::new(rect.max.x, rect.min.y),
            Vec2::new(rect.max.x, rect.max.y),
            Vec2::new(rect.min.x, rect.max.y),
        ];
    }

    let segments = segments_per_corner.max(1);
    let centers = [
        Vec2::new(rect.max.x - radius, rect.max.y - radius),
        Vec2::new(rect.max.x - radius, rect.min.y + radius),
        Vec2::new(rect.min.x + radius, rect.min.y + radius),
        Vec2::new(rect.min.x + radius, rect.max.y - radius),
    ];
    let angles = [
        (PI / 2.0, 0.0),
        (0.0, -PI / 2.0),
        (-PI / 2.0, -PI),
        (PI, PI / 2.0),
    ];

    let mut points = Vec::with_capacity(segments * 4);
    for (corner_index, ((start, end), center)) in angles.iter().zip(centers.iter()).enumerate() {
        for step in 0..=segments {
            if corner_index != 0 && step == 0 {
                continue;
            }
            let t = step as f32 / segments as f32;
            let angle = start + (end - start) * t;
            let offset = Vec2::new(angle.cos(), angle.sin()) * radius;
            points.push(*center + offset);
        }
    }

    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::FontAtlas;
    use crate::frame::Shadow;
    use math::{Color32, Rect, Vec2};

    #[test]
    fn draw_text_empty_returns_zero_rect() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font);
        let origin = Vec2::new(10.0, 10.0);
        let layout = r.draw_text(origin, "", math::Color32::white(), 12.0, None);
        assert_eq!(layout.bounds.min, origin);
        assert_eq!(layout.bounds.max, origin);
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
        r.draw_text(
            Vec2::new(2.0, 2.0),
            "Hi",
            math::Color32::white(),
            12.0,
            None,
        );
        let mesh = r.into_mesh();
        assert!(!mesh.vertices.is_empty() || !mesh.indices.is_empty());
    }

    #[test]
    fn draw_rounded_rect_with_shadow_generates_geometry() {
        let mut font = FontAtlas::default();
        let mut r = Renderer::new(&mut font);
        r.draw_rounded_rect_with_shadow(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 80.0)),
            12.0,
            Some(Color32::from_rgb(40, 44, 60)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(255, 255, 255, 80),
                2.0,
            )),
            Some(Shadow {
                offset: Vec2::new(6.0, 6.0),
                spread: 6.0,
                blur: 18.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
            }),
        );

        let mesh = r.into_mesh();
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.indices.is_empty());
    }
}
