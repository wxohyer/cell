use math::{
    Circle, Color32, CornerRadii, GlyphQuad, Rect, RoundedRect, Stroke, UiMesh, UiMeshBuilder,
    UiPrimitiveKind, Vec2, Vertex,
};

use crate::frame::{FrameNinePatch, Shadow};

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

const MODE_UI_ATLAS_TEXTURE: f32 = 5.0;

/// 渲染器：收集所有 UI 几何并构建最终 Mesh
pub struct Renderer<'a> {
    builder: UiMeshBuilder,
    font: &'a mut FontAtlas,
    clip_stack: Vec<Rect>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderCapture {
    vertex_start: usize,
    index_start: usize,
    glyph_start: usize,
}

impl<'a> Renderer<'a> {
    pub fn new(font: &'a mut FontAtlas) -> Self {
        Self {
            builder: UiMeshBuilder::new(),
            font,
            clip_stack: Vec::new(),
        }
    }

    pub fn begin_capture(&self) -> RenderCapture {
        RenderCapture {
            vertex_start: self.builder.vertex_count(),
            index_start: self.builder.index_count(),
            glyph_start: self.builder.glyph_count(),
        }
    }

    pub fn end_capture(&mut self, capture: RenderCapture) -> UiMesh {
        self.builder.split_since(
            capture.vertex_start,
            capture.index_start,
            capture.glyph_start,
        )
    }

    pub fn draw_mesh(&mut self, mesh: &UiMesh) {
        self.builder.append_mesh(mesh);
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
        let clip = self.current_clip();
        self.builder.add_rect_with_clip(rect, fill, stroke, clip);
    }

    /// 绘制圆角矩形，支持填充与描边。
    pub fn draw_rounded_rect(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        let clip = self.current_clip();
        self.builder
            .add_rounded_rect_with_clip(rounded, 8, fill, stroke, clip);
    }

    /// 绘制折线，可选择闭合。主要用于勾选标记等轮廓绘制。
    pub fn draw_polyline(&mut self, points: &[Vec2], stroke: StrokeStyle, closed: bool) {
        if points.len() < 2 || stroke.width <= f32::EPSILON {
            return;
        }

        let stroke = Stroke::new(stroke.width, stroke.color);
        let clip = self.current_clip();
        self.builder
            .add_polyline_with_clip(points, stroke, closed, clip);
    }

    /// 绘制带阴影的圆角矩形。阴影参数为 [`Shadow`]，当颜色透明或模糊为零时将跳过阴影绘制。
    pub fn draw_rounded_rect_with_shadow(
        &mut self,
        rect: Rect,
        rounding: impl Into<CornerRadii>,
        fill: Option<Color32>,
        stroke: Option<StrokeStyle>,
        shadow: Option<Shadow>,
    ) {
        let rounded = RoundedRect::new(rect, rounding.into());
        if let Some(shadow) = shadow.filter(|shadow| {
            shadow.color.a() > 0
                && (shadow.blur > 0.0
                    || shadow.spread.abs() > f32::EPSILON
                    || shadow.offset.length_squared() > f32::EPSILON)
        }) {
            self.builder.add_rounded_rect_shadow(
                rounded,
                8,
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
        let clip = self.current_clip();
        self.builder
            .add_rounded_rect_with_clip(rounded, 8, fill, stroke, clip);
    }

    pub fn draw_nine_patch(&mut self, fill_rect: Rect, patch: &FrameNinePatch) {
        let outer_rect = patch.overdraw.expand_rect(fill_rect);
        if outer_rect.max.x <= outer_rect.min.x || outer_rect.max.y <= outer_rect.min.y {
            return;
        }

        let clip = self.current_clip();
        let xs = [
            outer_rect.min.x,
            fill_rect.min.x,
            fill_rect.max.x,
            outer_rect.max.x,
        ];
        let ys = [
            outer_rect.min.y,
            fill_rect.min.y,
            fill_rect.max.y,
            outer_rect.max.y,
        ];

        let uv_min = Vec2::new(patch.uv[0], patch.uv[1]);
        let uv_max = Vec2::new(patch.uv[2], patch.uv[3]);
        let u_range = uv_max.x - uv_min.x;
        let v_range = uv_max.y - uv_min.y;
        if u_range <= f32::EPSILON || v_range <= f32::EPSILON {
            return;
        }

        let texture_width = patch.texture_size.x.max(f32::EPSILON);
        let texture_height = patch.texture_size.y.max(f32::EPSILON);
        let u_inner_min = uv_min.x + u_range * (patch.border.left / texture_width);
        let u_inner_max = uv_max.x - u_range * (patch.border.right / texture_width);
        let v_inner_min = uv_min.y + v_range * (patch.border.top / texture_height);
        let v_inner_max = uv_max.y - v_range * (patch.border.bottom / texture_height);
        if u_inner_min >= u_inner_max || v_inner_min >= v_inner_max {
            return;
        }

        let us = [uv_min.x, u_inner_min, u_inner_max, uv_max.x];
        let vs = [uv_min.y, v_inner_min, v_inner_max, uv_max.y];

        let mut vertices = Vec::with_capacity(16);
        for (iy, y) in ys.iter().enumerate() {
            for (ix, x) in xs.iter().enumerate() {
                let vertex = Vertex::new(Vec2::new(*x, *y), patch.tint)
                    .with_clip(clip)
                    .with_uv(Vec2::new(us[ix], vs[iy]))
                    .with_mode(MODE_UI_ATLAS_TEXTURE);
                vertices.push(vertex);
            }
        }

        let mut indices = Vec::with_capacity(54);
        for iy in 0..3 {
            for ix in 0..3 {
                let tl = (iy * 4 + ix) as u32;
                let tr = tl + 1;
                let bl = tl + 4;
                let br = bl + 1;
                indices.extend_from_slice(&[tl, bl, br, tl, br, tr]);
            }
        }

        self.builder
            .add_custom_geometry(&vertices, &indices, UiPrimitiveKind::Fill);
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
        let clip = self.current_clip();
        self.builder
            .add_circle_with_clip(Circle::new(center, radius), 32, fill, stroke, clip);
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
        let (clip_min, clip_max) = clip_bounds(self.current_clip());
        for glyph in &layout.glyphs {
            self.builder.add_glyph(GlyphQuad {
                min: glyph.rect.min,
                max: glyph.rect.max,
                uv_min: glyph.uv_min,
                uv_max: glyph.uv_max,
                color,
                clip_min,
                clip_max,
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

    pub fn push_clip(&mut self, rect: Rect) {
        let next = if let Some(current) = self.current_clip() {
            intersect_rect(current, rect)
        } else {
            rect
        };
        self.clip_stack.push(next);
    }

    pub fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    fn current_clip(&self) -> Option<Rect> {
        self.clip_stack.last().copied()
    }

    fn push_gradient_quad(
        &mut self,
        rect: Rect,
        mode: f32,
        data: [f32; 4],
        uv_min: Vec2,
        uv_max: Vec2,
    ) {
        let clip = self.current_clip();
        self.builder.add_quad_with_attributes(
            rect,
            Color32::from_rgba_unmultiplied(255, 255, 255, 255),
            uv_min,
            uv_max,
            mode,
            data,
            clip,
        );
    }

    pub fn draw_color_picker_palette(&mut self, rect: Rect, hue: f32, alpha: f32) {
        self.push_gradient_quad(
            rect,
            2.0,
            [hue, alpha, 0.0, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    pub fn draw_color_picker_hue_bar(&mut self, rect: Rect, alpha: f32) {
        self.push_gradient_quad(
            rect,
            3.0,
            [alpha, 0.0, 0.0, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }

    pub fn draw_color_picker_alpha_bar(
        &mut self,
        rect: Rect,
        hue: f32,
        saturation: f32,
        value: f32,
    ) {
        self.push_gradient_quad(
            rect,
            4.0,
            [hue, saturation, value, 0.0],
            Vec2::ZERO,
            Vec2::splat(1.0),
        );
    }
}

fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let mut min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
    if min.x > max.x {
        min.x = max.x;
    }
    if min.y > max.y {
        min.y = max.y;
    }
    Rect::from_min_max(min, max)
}

fn clip_bounds(clip: Option<Rect>) -> (Vec2, Vec2) {
    match clip {
        Some(rect) => (rect.min, rect.max),
        None => (
            Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
            Vec2::new(f32::INFINITY, f32::INFINITY),
        ),
    }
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

    #[test]
    fn capture_and_replay_mesh() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font);
        let capture = renderer.begin_capture();
        renderer.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
            Some(Color32::white()),
            None,
        );
        let captured = renderer.end_capture(capture);
        assert!(!captured.vertices.is_empty());
        assert!(!captured.indices.is_empty());

        renderer.draw_mesh(&captured);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.vertices.len(), captured.vertices.len());
        assert_eq!(mesh.indices.len(), captured.indices.len());
    }
}
