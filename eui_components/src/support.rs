//! Shared internal geometry, color, and text-layout helpers for `eui_components`.

use eui::{color_from_srgb, color_from_srgb_rgba};
use math::{Color32, Rect, Vec2};

#[inline]
pub(crate) fn srgb(r: u8, g: u8, b: u8) -> Color32 {
    color_from_srgb(r, g, b)
}

#[inline]
pub(crate) fn srgb_alpha(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    color_from_srgb_rgba(r, g, b, a)
}

#[inline]
pub(crate) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

#[inline]
pub(crate) fn zero_at(point: Vec2) -> Rect {
    Rect::from_min_max(point, point)
}

#[inline]
pub(crate) fn rect_xywh(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

#[inline]
pub(crate) fn rect_xywh_clamped(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(x, y),
        Vec2::new(x + width.max(0.0), y + height.max(0.0)),
    )
}

#[inline]
pub(crate) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[inline]
pub(crate) fn finite_point(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

#[inline]
pub(crate) fn mul_alpha(color: Color32, factor: f32) -> Color32 {
    let [r, g, b, a] = color.to_rgba();
    Color32::from_rgba_unmultiplied(
        r,
        g,
        b,
        (f32::from(a) * factor.clamp(0.0, 1.0)).round() as u8,
    )
}

pub(crate) fn shift_x(layout: &mut eui::font::TextLayout, dx: f32) {
    layout.origin.x += dx;
    layout.bounds.min.x += dx;
    layout.bounds.max.x += dx;
    for glyph in &mut layout.glyphs {
        glyph.rect.min.x += dx;
        glyph.rect.max.x += dx;
    }
}

pub(crate) fn center_vertically(layout: &mut eui::font::TextLayout, cy: f32) {
    let ink = layout.glyphs.iter().fold(None::<(f32, f32)>, |acc, g| {
        Some(match acc {
            Some((t, b)) => (t.min(g.rect.min.y), b.max(g.rect.max.y)),
            None => (g.rect.min.y, g.rect.max.y),
        })
    });
    let dy = match ink {
        Some((t, b)) => cy - (t + b) * 0.5,
        None => cy - (layout.bounds.min.y + layout.bounds.max.y) * 0.5,
    };
    layout.origin.y += dy;
    layout.bounds.min.y += dy;
    layout.bounds.max.y += dy;
    for glyph in &mut layout.glyphs {
        glyph.rect.min.y += dy;
        glyph.rect.max.y += dy;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_srgb_tokens_remain_semantic_until_ui_mesh_upload() {
        assert_eq!(srgb(18, 18, 18).r(), 18);
        assert_eq!(srgb(210, 210, 210).r(), 210);
    }
}
