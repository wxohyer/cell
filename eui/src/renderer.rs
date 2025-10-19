use math::{
    Circle, Color32, CornerRadii, GlyphQuad, Rect, RoundedRect, Stroke, UiMesh, UiMeshBuilder, Vec2,
};

use crate::atlas::{AtlasRegion, UiAssetId, UiAtlas};
use crate::frame::{Frame, NinePatchDescriptor, Shadow};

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
    builder: UiMeshBuilder,
    font: &'a mut FontAtlas,
    atlas: &'a mut UiAtlas,
    clip_stack: Vec<Rect>,
    nine_patch_enabled: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderCapture {
    vertex_start: usize,
    index_start: usize,
    glyph_start: usize,
}

const MODE_UI_TEXTURE: f32 = 5.0;

impl<'a> Renderer<'a> {
    pub fn new(font: &'a mut FontAtlas, atlas: &'a mut UiAtlas) -> Self {
        Self {
            builder: UiMeshBuilder::new(),
            font,
            atlas,
            clip_stack: Vec::new(),
            nine_patch_enabled: true,
        }
    }

    /// Enable or disable nine-patch rendering for frames that provide descriptors.
    pub fn set_nine_patch_enabled(&mut self, enabled: bool) {
        self.nine_patch_enabled = enabled;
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

    /// Draws a frame using either the legacy fill/stroke pipeline or the nine-patch renderer.
    pub fn draw_frame(&mut self, frame: &Frame, rect: Rect) {
        if self.nine_patch_enabled {
            if let Some(descriptor) = frame.nine_patch() {
                let shadow = frame.shadow();
                if shadow.color.a() > 0
                    && (shadow.blur > 0.0
                        || shadow.spread.abs() > f32::EPSILON
                        || shadow.offset.length_squared() > f32::EPSILON)
                {
                    let rounded = RoundedRect::new(rect, frame.rounding());
                    self.builder.add_rounded_rect_shadow(
                        rounded,
                        8,
                        shadow.offset,
                        shadow.spread,
                        shadow.blur,
                        shadow.color,
                    );
                }
                self.draw_nine_patch(rect, descriptor, frame);
                if let Some(stroke) = frame
                    .stroke()
                    .filter(|stroke| stroke.width > f32::EPSILON)
                    .map(|stroke| StrokeStyle::new(stroke.color, stroke.width))
                {
                    self.draw_rounded_rect(rect, frame.rounding(), None, Some(stroke));
                }
                return;
            }
        }

        let stroke = frame
            .stroke()
            .filter(|stroke| stroke.width > f32::EPSILON)
            .map(|stroke| StrokeStyle::new(stroke.color, stroke.width));
        let shadow = frame.shadow();
        let shadow = if shadow.color.a() > 0
            && (shadow.blur > 0.0
                || shadow.spread.abs() > f32::EPSILON
                || shadow.offset.length_squared() > f32::EPSILON)
        {
            Some(shadow)
        } else {
            None
        };
        if frame.fill().is_some() || stroke.is_some() || shadow.is_some() {
            self.draw_rounded_rect_with_shadow(
                rect,
                frame.rounding(),
                frame.fill(),
                stroke,
                shadow,
            );
        }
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

    /// Draw a textured quad using the shared UI atlas.
    pub fn draw_sprite(&mut self, rect: Rect, asset: UiAssetId, tint: Color32) {
        let region = self.atlas.ensure_asset(asset);
        self.draw_textured_region(rect, &region, tint, false, false);
    }

    fn draw_nine_patch(&mut self, rect: Rect, descriptor: &NinePatchDescriptor, frame: &Frame) {
        let width = rect.width().max(0.0);
        let height = rect.height().max(0.0);
        if width <= f32::EPSILON || height <= f32::EPSILON {
            return;
        }

        let mut left = descriptor.border.left.max(0.0);
        let mut right = descriptor.border.right.max(0.0);
        let mut top = descriptor.border.top.max(0.0);
        let mut bottom = descriptor.border.bottom.max(0.0);

        if left + right > width {
            let scale = width / (left + right);
            left *= scale;
            right *= scale;
        }
        if top + bottom > height {
            let scale = height / (top + bottom);
            top *= scale;
            bottom *= scale;
        }

        let inner_rect = Rect::from_min_max(
            Vec2::new(rect.min.x + left, rect.min.y + bottom),
            Vec2::new(rect.max.x - right, rect.max.y - top),
        );
        if inner_rect.width() > f32::EPSILON && inner_rect.height() > f32::EPSILON {
            if let Some(color) = descriptor.center_fill.or(frame.fill()) {
                self.draw_rect(inner_rect, Some(color), None);
            }
        }

        let corner_region = self.atlas.ensure_asset(descriptor.corner_asset);
        let edge_h_region = self.atlas.ensure_asset(descriptor.edge_horizontal_asset);
        let edge_v_region = self.atlas.ensure_asset(descriptor.edge_vertical_asset);

        let corners = [
            (
                Rect::from_min_max(
                    Vec2::new(rect.min.x, rect.min.y),
                    Vec2::new(rect.min.x + left, rect.min.y + bottom),
                ),
                descriptor.corner_tints[0],
                false,
                false,
            ),
            (
                Rect::from_min_max(
                    Vec2::new(rect.max.x - right, rect.min.y),
                    Vec2::new(rect.max.x, rect.min.y + bottom),
                ),
                descriptor.corner_tints[1],
                true,
                false,
            ),
            (
                Rect::from_min_max(Vec2::new(rect.max.x - right, rect.max.y - top), rect.max),
                descriptor.corner_tints[2],
                true,
                true,
            ),
            (
                Rect::from_min_max(
                    Vec2::new(rect.min.x, rect.max.y - top),
                    Vec2::new(rect.min.x + left, rect.max.y),
                ),
                descriptor.corner_tints[3],
                false,
                true,
            ),
        ];

        for (corner_rect, tint, flip_x, flip_y) in corners {
            if tint.a() == 0 {
                continue;
            }
            if corner_rect.width() <= f32::EPSILON || corner_rect.height() <= f32::EPSILON {
                continue;
            }
            self.draw_textured_region(corner_rect, &corner_region, tint, flip_x, flip_y);
        }

        let edges = [
            (
                Rect::from_min_max(
                    Vec2::new(rect.min.x + left, rect.min.y),
                    Vec2::new(rect.max.x - right, rect.min.y + bottom),
                ),
                descriptor.edge_tints[0],
                &edge_h_region,
                false,
                false,
            ),
            (
                Rect::from_min_max(
                    Vec2::new(rect.max.x - right, rect.min.y + bottom),
                    Vec2::new(rect.max.x, rect.max.y - top),
                ),
                descriptor.edge_tints[1],
                &edge_v_region,
                false,
                false,
            ),
            (
                Rect::from_min_max(
                    Vec2::new(rect.min.x + left, rect.max.y - top),
                    Vec2::new(rect.max.x - right, rect.max.y),
                ),
                descriptor.edge_tints[2],
                &edge_h_region,
                false,
                true,
            ),
            (
                Rect::from_min_max(
                    Vec2::new(rect.min.x, rect.min.y + bottom),
                    Vec2::new(rect.min.x + left, rect.max.y - top),
                ),
                descriptor.edge_tints[3],
                &edge_v_region,
                true,
                false,
            ),
        ];

        for (edge_rect, tint, region, flip_x, flip_y) in edges {
            if tint.a() == 0 {
                continue;
            }
            if edge_rect.width() <= f32::EPSILON || edge_rect.height() <= f32::EPSILON {
                continue;
            }
            self.draw_textured_region(edge_rect, region, tint, flip_x, flip_y);
        }
    }

    fn draw_textured_region(
        &mut self,
        rect: Rect,
        region: &AtlasRegion,
        tint: Color32,
        flip_x: bool,
        flip_y: bool,
    ) {
        if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
            return;
        }
        let clip = self.current_clip();
        let mut uv_min = region.uv.min;
        let mut uv_max = region.uv.max;
        if flip_x {
            std::mem::swap(&mut uv_min.x, &mut uv_max.x);
        }
        if flip_y {
            std::mem::swap(&mut uv_min.y, &mut uv_max.y);
        }
        let corners = [
            (
                Vec2::new(rect.min.x, rect.min.y),
                Vec2::new(uv_min.x, uv_min.y),
            ),
            (
                Vec2::new(rect.max.x, rect.min.y),
                Vec2::new(uv_max.x, uv_min.y),
            ),
            (
                Vec2::new(rect.max.x, rect.max.y),
                Vec2::new(uv_max.x, uv_max.y),
            ),
            (
                Vec2::new(rect.min.x, rect.max.y),
                Vec2::new(uv_min.x, uv_max.y),
            ),
        ];
        self.builder
            .add_textured_quad_with_clip(corners, tint, MODE_UI_TEXTURE, [0.0; 4], clip);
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
    use crate::atlas::UiAtlas;
    use crate::font::FontAtlas;
    use crate::frame::Shadow;
    use math::{Color32, Rect, Vec2};

    #[test]
    fn draw_text_empty_returns_zero_rect() {
        let mut font = FontAtlas::default();
        let mut atlas = UiAtlas::new();
        let mut r = Renderer::new(&mut font, &mut atlas);
        let origin = Vec2::new(10.0, 10.0);
        let layout = r.draw_text(origin, "", math::Color32::white(), 12.0, None);
        assert_eq!(layout.bounds.min, origin);
        assert_eq!(layout.bounds.max, origin);
    }

    #[test]
    fn draw_rect_and_text_produces_mesh_vertices() {
        let mut font = FontAtlas::default();
        let mut atlas = UiAtlas::new();
        let mut r = Renderer::new(&mut font, &mut atlas);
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
        let mut atlas = UiAtlas::new();
        let mut r = Renderer::new(&mut font, &mut atlas);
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
        let mut atlas = UiAtlas::new();
        let mut renderer = Renderer::new(&mut font, &mut atlas);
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

    #[test]
    fn draw_frame_uses_nine_patch_assets() {
        let mut font = FontAtlas::default();
        let mut atlas = UiAtlas::new();
        let mut renderer = Renderer::new(&mut font, &mut atlas);
        let frame = Frame::none().with_nine_patch(NinePatchDescriptor::elevated());
        renderer.draw_frame(
            &frame,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 80.0)),
        );
        let mesh = renderer.into_mesh();
        assert!(!mesh.vertices.is_empty());
    }
}
