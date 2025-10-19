use std::collections::HashMap;
use std::sync::Arc;

use math::{
    Circle, Color32, CornerRadii, GlyphQuad, Rect, RoundedRect, Stroke, UiMesh, UiMeshBuilder,
    UiTexture, UiTextureFormat, Vec2,
};
use uuid::Uuid;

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

/// 表示可用于 UI 绘制的 RGBA 贴图资源。
#[derive(Clone, Debug)]
pub struct ImageSource {
    id: Uuid,
    format: UiTextureFormat,
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

impl ImageSource {
    /// 使用 RGBA 未预乘数据创建贴图资源。
    pub fn from_rgba_unmultiplied(width: u32, height: u32, data: impl Into<Vec<u8>>) -> Self {
        let pixels = data.into();
        assert_eq!(
            pixels.len(),
            (width as usize) * (height as usize) * 4,
            "image data length must be width * height * 4",
        );
        Self {
            id: Uuid::new_v4(),
            format: UiTextureFormat::Rgba8,
            width,
            height,
            pixels: Arc::<[u8]>::from(pixels),
        }
    }

    /// 使用共享像素数据创建贴图资源。
    pub fn from_rgba_arc(width: u32, height: u32, pixels: Arc<[u8]>) -> Self {
        assert_eq!(
            pixels.len(),
            (width as usize) * (height as usize) * 4,
            "image data length must be width * height * 4",
        );
        Self {
            id: Uuid::new_v4(),
            format: UiTextureFormat::Rgba8,
            width,
            height,
            pixels,
        }
    }

    /// 返回唯一标识。
    pub fn id(&self) -> Uuid {
        self.id
    }

    /// 返回像素尺寸。
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// 返回贴图格式。
    pub fn format(&self) -> UiTextureFormat {
        self.format
    }

    /// 返回共享像素数据。
    pub fn pixels(&self) -> Arc<[u8]> {
        self.pixels.clone()
    }

    fn to_ui_texture(&self) -> UiTexture {
        UiTexture {
            id: self.id.as_u128(),
            format: self.format,
            width: self.width,
            height: self.height,
            data: self.pixels.clone(),
        }
    }
}

/// 渲染器：收集所有 UI 几何并构建最终 Mesh
pub struct Renderer<'a> {
    builder: UiMeshBuilder,
    font: &'a mut FontAtlas,
    clip_stack: Vec<Rect>,
    texture_lookup: HashMap<u128, usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderCapture {
    vertex_start: usize,
    index_start: usize,
    glyph_start: usize,
    texture_len: usize,
}

impl<'a> Renderer<'a> {
    pub fn new(font: &'a mut FontAtlas) -> Self {
        Self {
            builder: UiMeshBuilder::new(),
            font,
            clip_stack: Vec::new(),
            texture_lookup: HashMap::new(),
        }
    }

    pub fn begin_capture(&self) -> RenderCapture {
        RenderCapture {
            vertex_start: self.builder.vertex_count(),
            index_start: self.builder.index_count(),
            glyph_start: self.builder.glyph_count(),
            texture_len: self.builder.texture_count(),
        }
    }

    pub fn end_capture(&mut self, capture: RenderCapture) -> UiMesh {
        let mesh = self.builder.split_since(
            capture.vertex_start,
            capture.index_start,
            capture.glyph_start,
            capture.texture_len,
        );
        self.rebuild_texture_lookup();
        mesh
    }

    pub fn draw_mesh(&mut self, mesh: &UiMesh) {
        self.builder.append_mesh(mesh);
        self.rebuild_texture_lookup();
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

    pub fn draw_image(
        &mut self,
        rect: Rect,
        image: &ImageSource,
        uv_min: Vec2,
        uv_max: Vec2,
        tint: Color32,
    ) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let texture_index = self.ensure_texture(image);
        let clip = self.current_clip();
        self.builder.add_quad_with_attributes(
            rect,
            tint,
            uv_min,
            uv_max,
            5.0,
            [texture_index as f32, 0.0, 0.0, 0.0],
            clip,
        );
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

    fn rebuild_texture_lookup(&mut self) {
        self.texture_lookup.clear();
        for (index, texture) in self.builder.textures().iter().enumerate() {
            self.texture_lookup.insert(texture.id, index);
        }
    }

    fn ensure_texture(&mut self, image: &ImageSource) -> usize {
        let key = image.id().as_u128();
        if let Some(&index) = self.texture_lookup.get(&key) {
            return index;
        }

        let texture = image.to_ui_texture();
        let id = texture.id;
        let index = self.builder.push_texture(texture);
        self.texture_lookup.insert(id, index);
        index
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
    fn draw_image_registers_texture() {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font);
        let mut pixels = Vec::with_capacity(16);
        for _ in 0..4 {
            pixels.extend_from_slice(&[255u8, 0, 0, 255]);
        }
        let image = ImageSource::from_rgba_unmultiplied(2, 2, pixels);
        renderer.draw_image(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(16.0, 16.0)),
            &image,
            Vec2::ZERO,
            Vec2::splat(1.0),
            Color32::white(),
        );
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.textures.len(), 1);
        assert_eq!(mesh.vertices.len(), 4);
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
        let mut texture_pixels = Vec::with_capacity(16);
        for _ in 0..4 {
            texture_pixels.extend_from_slice(&[0u8, 255, 0, 255]);
        }
        let image = ImageSource::from_rgba_unmultiplied(2, 2, texture_pixels);
        renderer.draw_image(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 8.0)),
            &image,
            Vec2::ZERO,
            Vec2::splat(1.0),
            Color32::white(),
        );
        let captured = renderer.end_capture(capture);
        assert!(!captured.vertices.is_empty());
        assert!(!captured.indices.is_empty());
        assert_eq!(captured.textures.len(), 1);

        renderer.draw_mesh(&captured);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.vertices.len(), captured.vertices.len());
        assert_eq!(mesh.indices.len(), captured.indices.len());
        assert_eq!(mesh.textures.len(), captured.textures.len());
    }
}
