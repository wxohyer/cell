use math::{
    Circle, Color32, CornerRadii, GlyphQuad, Rect, RoundedRect, Stroke, UiMesh, UiMeshBuilder, Vec2,
};

use crate::frame::Shadow;

use crate::font::{FontAtlas, TextLayout};
use crate::image::{FillMethod, FillOrigin, ImageAtlas, ImageBrush, ImageType};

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
    images: &'a mut ImageAtlas,
    clip_stack: Vec<Rect>,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderCapture {
    vertex_start: usize,
    index_start: usize,
    glyph_start: usize,
}

impl<'a> Renderer<'a> {
    pub fn new(font: &'a mut FontAtlas, images: &'a mut ImageAtlas) -> Self {
        Self {
            builder: UiMeshBuilder::new(),
            font,
            images,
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

    pub fn draw_image(&mut self, rect: Rect, brush: &ImageBrush) {
        if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
            return;
        }

        let Some(region) = self.images.region(brush.image) else {
            return;
        };

        let uv = self.resolve_uv_rect(&region, brush);
        if uv.width().abs() <= f32::EPSILON || uv.height().abs() <= f32::EPSILON {
            return;
        }

        match brush.ty {
            ImageType::Simple => {
                self.draw_textured_quad_uv(rect, uv, brush.tint);
            }
            ImageType::Sliced => {
                self.draw_sliced_image(rect, uv, region.size, brush);
            }
            ImageType::Tiled => {
                self.draw_tiled_image(rect, uv, region.size, brush);
            }
            ImageType::Filled(method) => {
                self.draw_filled_image(rect, uv, brush, method);
            }
        }
    }

    fn draw_textured_quad_uv(&mut self, rect: Rect, uv: Rect, tint: Color32) {
        if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
            return;
        }
        let clip = self.current_clip();
        self.builder.add_quad_with_attributes(
            rect,
            tint,
            Vec2::new(uv.min.x, uv.min.y),
            Vec2::new(uv.max.x, uv.max.y),
            5.0,
            [0.0; 4],
            clip,
        );
    }

    fn resolve_uv_rect(&self, region: &crate::image::ImageRegion, brush: &ImageBrush) -> Rect {
        let mut uv_min = region.uv_min;
        let mut uv_max = region.uv_max;
        if let Some(custom) = brush.custom_uv {
            let size = region.uv_max - region.uv_min;
            uv_min = Vec2::new(
                region.uv_min.x + size.x * custom.min.x.clamp(0.0, 1.0),
                region.uv_min.y + size.y * custom.min.y.clamp(0.0, 1.0),
            );
            uv_max = Vec2::new(
                region.uv_min.x + size.x * custom.max.x.clamp(0.0, 1.0),
                region.uv_min.y + size.y * custom.max.y.clamp(0.0, 1.0),
            );
        }

        if brush.mirror.flip_u() {
            std::mem::swap(&mut uv_min.x, &mut uv_max.x);
        }
        if brush.mirror.flip_v() {
            std::mem::swap(&mut uv_min.y, &mut uv_max.y);
        }

        Rect::from_min_max(uv_min, uv_max)
    }

    fn draw_filled_image(&mut self, rect: Rect, uv: Rect, brush: &ImageBrush, method: FillMethod) {
        let amount = brush.fill.clamped_amount();
        if amount <= f32::EPSILON {
            return;
        }

        let origin_min = matches!(brush.fill.origin, FillOrigin::Min);
        let invert = brush.fill.invert;

        let mut draw_rect = rect;
        let mut draw_uv = uv;

        match method {
            FillMethod::Horizontal => {
                let mut start_from_min = origin_min;
                if invert {
                    start_from_min = !start_from_min;
                }
                let width = rect.width() * amount;
                if start_from_min {
                    draw_rect.max.x = draw_rect.min.x + width;
                    let u_span = uv.width();
                    draw_uv.max.x = if uv.width() >= 0.0 {
                        draw_uv.min.x + u_span * amount
                    } else {
                        draw_uv.min.x - u_span.abs() * amount
                    };
                } else {
                    draw_rect.min.x = draw_rect.max.x - width;
                    let u_span = uv.width();
                    draw_uv.min.x = if uv.width() >= 0.0 {
                        draw_uv.max.x - u_span * amount
                    } else {
                        draw_uv.max.x + u_span.abs() * amount
                    };
                }
            }
            FillMethod::Vertical => {
                let mut start_from_min = origin_min;
                if invert {
                    start_from_min = !start_from_min;
                }
                let height = rect.height() * amount;
                if start_from_min {
                    draw_rect.max.y = draw_rect.min.y + height;
                    let v_span = uv.height();
                    draw_uv.max.y = if uv.height() >= 0.0 {
                        draw_uv.min.y + v_span * amount
                    } else {
                        draw_uv.min.y - v_span.abs() * amount
                    };
                } else {
                    draw_rect.min.y = draw_rect.max.y - height;
                    let v_span = uv.height();
                    draw_uv.min.y = if uv.height() >= 0.0 {
                        draw_uv.max.y - v_span * amount
                    } else {
                        draw_uv.max.y + v_span.abs() * amount
                    };
                }
            }
        }

        self.draw_textured_quad_uv(draw_rect, draw_uv, brush.tint);
    }

    fn draw_sliced_image(&mut self, rect: Rect, uv: Rect, region_size: Vec2, brush: &ImageBrush) {
        let slice = brush.nine_slice;
        if slice.is_empty() {
            self.draw_textured_quad_uv(rect, uv, brush.tint);
            return;
        }

        let mut left = slice.left.max(0.0);
        let mut right = slice.right.max(0.0);
        let mut top = slice.top.max(0.0);
        let mut bottom = slice.bottom.max(0.0);

        let total_h = left + right;
        if total_h > rect.width() && total_h > f32::EPSILON {
            let scale = rect.width() / total_h;
            left *= scale;
            right *= scale;
        }
        let total_v = top + bottom;
        if total_v > rect.height() && total_v > f32::EPSILON {
            let scale = rect.height() / total_v;
            top *= scale;
            bottom *= scale;
        }

        let region_w = region_size.x.max(1.0);
        let region_h = region_size.y.max(1.0);
        let uv_w = uv.width();
        let uv_h = uv.height();

        let u0 = uv.min.x;
        let u1 = uv.min.x + uv_w * (slice.left / region_w);
        let u2 = uv.max.x - uv_w * (slice.right / region_w);
        let u3 = uv.max.x;

        let v0 = uv.min.y;
        let v1 = uv.min.y + uv_h * (slice.top / region_h);
        let v2 = uv.max.y - uv_h * (slice.bottom / region_h);
        let v3 = uv.max.y;

        let x0 = rect.min.x;
        let x1 = rect.min.x + left;
        let x2 = rect.max.x - right;
        let x3 = rect.max.x;

        let y0 = rect.min.y;
        let y1 = rect.min.y + top;
        let y2 = rect.max.y - bottom;
        let y3 = rect.max.y;

        let xs = [x0, x1, x2, x3];
        let ys = [y0, y1, y2, y3];
        let us = [u0, u1, u2, u3];
        let vs = [v0, v1, v2, v3];

        for row in 0..3 {
            for col in 0..3 {
                let tile_rect = Rect::from_min_max(
                    Vec2::new(xs[col], ys[row]),
                    Vec2::new(xs[col + 1], ys[row + 1]),
                );
                if tile_rect.width() <= f32::EPSILON || tile_rect.height() <= f32::EPSILON {
                    continue;
                }
                let tile_uv = Rect::from_min_max(
                    Vec2::new(us[col], vs[row]),
                    Vec2::new(us[col + 1], vs[row + 1]),
                );
                self.draw_textured_quad_uv(tile_rect, tile_uv, brush.tint);
            }
        }
    }

    fn draw_tiled_image(&mut self, rect: Rect, uv: Rect, region_size: Vec2, brush: &ImageBrush) {
        let slice = brush.nine_slice;
        if slice.is_empty() {
            self.tile_rect(rect, uv, region_size, (true, true), brush.tint);
            return;
        }

        let mut left = slice.left.max(0.0);
        let mut right = slice.right.max(0.0);
        let mut top = slice.top.max(0.0);
        let mut bottom = slice.bottom.max(0.0);

        if left + right > rect.width() && (left + right) > f32::EPSILON {
            let scale = rect.width() / (left + right);
            left *= scale;
            right *= scale;
        }
        if top + bottom > rect.height() && (top + bottom) > f32::EPSILON {
            let scale = rect.height() / (top + bottom);
            top *= scale;
            bottom *= scale;
        }

        let region_w = region_size.x.max(1.0);
        let region_h = region_size.y.max(1.0);
        let uv_w = uv.width();
        let uv_h = uv.height();

        let u0 = uv.min.x;
        let u1 = uv.min.x + uv_w * (slice.left / region_w);
        let u2 = uv.max.x - uv_w * (slice.right / region_w);
        let u3 = uv.max.x;

        let v0 = uv.min.y;
        let v1 = uv.min.y + uv_h * (slice.top / region_h);
        let v2 = uv.max.y - uv_h * (slice.bottom / region_h);
        let v3 = uv.max.y;

        let x0 = rect.min.x;
        let x1 = rect.min.x + left;
        let x2 = rect.max.x - right;
        let x3 = rect.max.x;

        let y0 = rect.min.y;
        let y1 = rect.min.y + top;
        let y2 = rect.max.y - bottom;
        let y3 = rect.max.y;

        let scale_x = if region_size.x > 0.0 {
            rect.width() / region_size.x
        } else {
            1.0
        };
        let scale_y = if region_size.y > 0.0 {
            rect.height() / region_size.y
        } else {
            1.0
        };

        // Corners
        self.draw_textured_quad_uv(
            Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x1, y1)),
            Rect::from_min_max(Vec2::new(u0, v0), Vec2::new(u1, v1)),
            brush.tint,
        );
        self.draw_textured_quad_uv(
            Rect::from_min_max(Vec2::new(x2, y0), Vec2::new(x3, y1)),
            Rect::from_min_max(Vec2::new(u2, v0), Vec2::new(u3, v1)),
            brush.tint,
        );
        self.draw_textured_quad_uv(
            Rect::from_min_max(Vec2::new(x0, y2), Vec2::new(x1, y3)),
            Rect::from_min_max(Vec2::new(u0, v2), Vec2::new(u1, v3)),
            brush.tint,
        );
        self.draw_textured_quad_uv(
            Rect::from_min_max(Vec2::new(x2, y2), Vec2::new(x3, y3)),
            Rect::from_min_max(Vec2::new(u2, v2), Vec2::new(u3, v3)),
            brush.tint,
        );

        // Edges
        let edge_tile_w = (region_size.x - slice.horizontal()).max(1.0) * scale_x;
        let edge_tile_h = (region_size.y - slice.vertical()).max(1.0) * scale_y;

        self.tile_rect(
            Rect::from_min_max(Vec2::new(x1, y0), Vec2::new(x2, y1)),
            Rect::from_min_max(Vec2::new(u1, v0), Vec2::new(u2, v1)),
            Vec2::new(edge_tile_w, top.max(1.0)),
            (brush.tiling.tile_h(), false),
            brush.tint,
        );
        self.tile_rect(
            Rect::from_min_max(Vec2::new(x1, y2), Vec2::new(x2, y3)),
            Rect::from_min_max(Vec2::new(u1, v2), Vec2::new(u2, v3)),
            Vec2::new(edge_tile_w, bottom.max(1.0)),
            (brush.tiling.tile_h(), false),
            brush.tint,
        );
        self.tile_rect(
            Rect::from_min_max(Vec2::new(x0, y1), Vec2::new(x1, y2)),
            Rect::from_min_max(Vec2::new(u0, v1), Vec2::new(u1, v2)),
            Vec2::new(left.max(1.0), edge_tile_h),
            (false, brush.tiling.tile_v()),
            brush.tint,
        );
        self.tile_rect(
            Rect::from_min_max(Vec2::new(x2, y1), Vec2::new(x3, y2)),
            Rect::from_min_max(Vec2::new(u2, v1), Vec2::new(u3, v2)),
            Vec2::new(right.max(1.0), edge_tile_h),
            (false, brush.tiling.tile_v()),
            brush.tint,
        );

        // Center
        self.tile_rect(
            Rect::from_min_max(Vec2::new(x1, y1), Vec2::new(x2, y2)),
            Rect::from_min_max(Vec2::new(u1, v1), Vec2::new(u2, v2)),
            Vec2::new(edge_tile_w, edge_tile_h),
            (brush.tiling.tile_h(), brush.tiling.tile_v()),
            brush.tint,
        );
    }

    fn tile_rect(
        &mut self,
        rect: Rect,
        uv: Rect,
        tile_size: Vec2,
        tile_axes: (bool, bool),
        tint: Color32,
    ) {
        if rect.width() <= f32::EPSILON || rect.height() <= f32::EPSILON {
            return;
        }

        let mut y = rect.min.y;
        let step_y = if tile_axes.1 && tile_size.y > f32::EPSILON {
            tile_size.y
        } else {
            rect.height()
        };
        while y < rect.max.y - f32::EPSILON {
            let remaining_y = rect.max.y - y;
            let current_h = if tile_axes.1 {
                remaining_y.min(step_y)
            } else {
                remaining_y
            };
            let v_range = if tile_axes.1 && step_y > 0.0 {
                let factor = current_h / step_y;
                if uv.height() >= 0.0 {
                    (uv.min.y, uv.min.y + uv.height() * factor)
                } else {
                    (uv.min.y, uv.min.y - uv.height().abs() * factor)
                }
            } else {
                (uv.min.y, uv.max.y)
            };

            let mut x = rect.min.x;
            let step_x = if tile_axes.0 && tile_size.x > f32::EPSILON {
                tile_size.x
            } else {
                rect.width()
            };

            while x < rect.max.x - f32::EPSILON {
                let remaining_x = rect.max.x - x;
                let current_w = if tile_axes.0 {
                    remaining_x.min(step_x)
                } else {
                    remaining_x
                };
                let u_range = if tile_axes.0 && step_x > 0.0 {
                    let factor = current_w / step_x;
                    if uv.width() >= 0.0 {
                        (uv.min.x, uv.min.x + uv.width() * factor)
                    } else {
                        (uv.min.x, uv.min.x - uv.width().abs() * factor)
                    }
                } else {
                    (uv.min.x, uv.max.x)
                };

                let tile_rect =
                    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + current_w, y + current_h));
                let tile_uv = Rect::from_min_max(
                    Vec2::new(u_range.0, v_range.0),
                    Vec2::new(u_range.1, v_range.1),
                );
                self.draw_textured_quad_uv(tile_rect, tile_uv, tint);

                if !tile_axes.0 {
                    break;
                }
                x += current_w;
            }

            if !tile_axes.1 {
                break;
            }
            y += current_h;
        }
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
    use crate::image::ImageAtlas;
    use math::{Color32, Rect, Vec2};

    #[test]
    fn draw_text_empty_returns_zero_rect() {
        let mut font = FontAtlas::default();
        let mut images = ImageAtlas::default();
        let mut r = Renderer::new(&mut font, &mut images);
        let origin = Vec2::new(10.0, 10.0);
        let layout = r.draw_text(origin, "", math::Color32::white(), 12.0, None);
        assert_eq!(layout.bounds.min, origin);
        assert_eq!(layout.bounds.max, origin);
    }

    #[test]
    fn draw_rect_and_text_produces_mesh_vertices() {
        let mut font = FontAtlas::default();
        let mut images = ImageAtlas::default();
        let mut r = Renderer::new(&mut font, &mut images);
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
        let mut images = ImageAtlas::default();
        let mut r = Renderer::new(&mut font, &mut images);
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
        let mut images = ImageAtlas::default();
        let mut renderer = Renderer::new(&mut font, &mut images);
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
