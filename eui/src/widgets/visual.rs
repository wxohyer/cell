//! 交互控件共享的内部视觉插值辅助函数。

use math::{Color32, CornerRadii, Rect, Rgba, Vec2};

pub(crate) fn lerp_color(from: Color32, to: Color32, amount: f32) -> Color32 {
    let from = Rgba::from(from).to_array();
    let to = Rgba::from(to).to_array();
    let amount = amount.clamp(0.0, 1.0);
    Color32::from(Rgba::from([
        from[0] + (to[0] - from[0]) * amount,
        from[1] + (to[1] - from[1]) * amount,
        from[2] + (to[2] - from[2]) * amount,
        from[3] + (to[3] - from[3]) * amount,
    ]))
}

pub(crate) fn multiply_alpha(color: Color32, amount: f32) -> Color32 {
    Color32::from(Rgba::from(color).multiply(amount.clamp(0.0, 1.0)))
}

pub(crate) fn expand_rect(rect: Rect, amount: f32) -> Rect {
    Rect::from_min_max(
        Vec2::new(rect.min.x - amount, rect.min.y - amount),
        Vec2::new(rect.max.x + amount, rect.max.y + amount),
    )
}

pub(crate) fn expand_radii(radii: CornerRadii, amount: f32) -> CornerRadii {
    CornerRadii::new(
        radii.top_left + amount,
        radii.top_right + amount,
        radii.bottom_right + amount,
        radii.bottom_left + amount,
    )
}

/// 统一的抗锯齿焦点环绘制：外扩矩形与圆角同步增大 `gap + width * 0.5`，按 `amount` 缩放透明度。
pub(crate) fn draw_focus_ring(
    renderer: &mut crate::Renderer,
    bounds: Rect,
    radii: CornerRadii,
    color: Color32,
    width: f32,
    gap: f32,
    amount: f32,
) {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 || width <= 0.0 {
        return;
    }
    let extent = gap.max(0.0) + width * 0.5;
    renderer.draw_rounded_rect_aa(
        expand_rect(bounds, extent),
        expand_radii(radii, extent),
        None,
        Some(crate::StrokeStyle::new(
            multiply_alpha(color, amount),
            width,
        )),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_and_alpha_are_clamped() {
        let from = Color32::from_rgb(0, 0, 0);
        let to = Color32::from_rgb(255, 255, 255);
        assert_eq!(lerp_color(from, to, -1.0), from);
        assert_eq!(lerp_color(from, to, 2.0), to);
        assert_eq!(multiply_alpha(to, 0.0).a(), 0);
        assert_eq!(multiply_alpha(to, 2.0).a(), 255);
    }

    #[test]
    fn focus_ring_expands_rect_and_radii_and_skips_zero_amount() {
        let mut atlas = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(110.0, 52.0));
        let radii = CornerRadii::same(6.0);
        let accent = Color32::from_rgb(0x85, 0xb6, 0xff);

        draw_focus_ring(&mut renderer, rect, radii, accent, 2.0, 2.0, 0.0);
        let empty = renderer.into_mesh();
        assert!(empty.vertices.is_empty());

        let mut renderer = crate::Renderer::new(&mut atlas, None);
        draw_focus_ring(&mut renderer, rect, radii, accent, 2.0, 2.0, 1.0);
        let mesh = renderer.into_mesh();
        assert!(!mesh.vertices.is_empty());
    }
}
