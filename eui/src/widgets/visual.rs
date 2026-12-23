//! 交互控件共享的内部视觉插值辅助函数。

use crate::font::{FontLoadError, FontRequest, MeasuredText, MeasurementStamp, TextLayoutOptions};
use crate::widgets::widget::text_measure::{layout_measurement_stamp, measure_with_request};
use math::{Color32, CornerRadii, Rect, Rgba, Vec2};
use std::{cell::RefCell, sync::Arc};

/// 控件私有的单槽 `MeasuredText` 缓存；按文本、字号、字体请求、布局选项与测量戳校验命中。
#[derive(Clone, Debug, Default)]
pub(crate) struct CachedMeasuredText {
    entry: RefCell<Option<CachedMeasuredTextEntry>>,
}

#[derive(Clone, Debug)]
struct CachedMeasuredTextEntry {
    text: String,
    font_size_bits: u32,
    request: FontRequest,
    options: TextLayoutOptions,
    measured: Arc<MeasuredText>,
}

impl CachedMeasuredText {
    pub(crate) fn get_or_measure(
        &self,
        renderer: &mut crate::Renderer,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Result<Arc<MeasuredText>, FontLoadError> {
        let stamp = renderer.measurement_stamp();
        if let Some(measured) = self.lookup(stamp, text, font_size, options, request) {
            return Ok(measured);
        }
        let measured = renderer.measure_text_with_request(text, font_size, options, request)?;
        self.store(text, font_size, options, request, &measured);
        Ok(measured)
    }

    /// 布局阶段的文本尺寸。命中控件保留结果时不访问共享 LRU，
    /// 避免文本数量超过其容量后每次重排都全部重新测量。
    pub(crate) fn layout_size(
        &self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Vec2 {
        if text.is_empty() {
            return Vec2::ZERO;
        }
        let stamp = layout_measurement_stamp();
        if let Some(measured) = self.lookup(stamp, text, font_size, options, request) {
            return measured.bounds.size();
        }
        measure_with_request(text, font_size, request, options).map_or(Vec2::ZERO, |measured| {
            self.store(text, font_size, options, request, &measured);
            measured.bounds.size()
        })
    }

    fn lookup(
        &self,
        stamp: MeasurementStamp,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
    ) -> Option<Arc<MeasuredText>> {
        self.entry
            .borrow()
            .as_ref()
            .filter(|cached| {
                cached.measured.stamp == stamp
                    && cached.font_size_bits == font_size.to_bits()
                    && cached.text == text
                    && cached.options == options
                    && cached.request == *request
            })
            .map(|cached| Arc::clone(&cached.measured))
    }

    fn store(
        &self,
        text: &str,
        font_size: f32,
        options: TextLayoutOptions,
        request: &FontRequest,
        measured: &Arc<MeasuredText>,
    ) {
        *self.entry.borrow_mut() = measured.is_reusable().then(|| CachedMeasuredTextEntry {
            text: text.to_owned(),
            font_size_bits: font_size.to_bits(),
            request: request.clone(),
            options,
            measured: Arc::clone(measured),
        });
    }
}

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

/// 绘制填充与内缩半个线宽的抗锯齿圆角边框（阴影跟随外边界），避免父级裁剪切掉半像素边框。
pub(crate) fn draw_rounded_frame_inset_stroke(
    renderer: &mut crate::Renderer,
    bounds: Rect,
    radii: CornerRadii,
    fill: Option<Color32>,
    stroke: Option<crate::StrokeStyle>,
    shadow: Option<crate::Shadow>,
) {
    let valid_stroke = stroke.filter(|style| style.width > 0.0 && style.color.a() > 0);
    if fill.is_some() || shadow.is_some() {
        renderer.draw_rounded_rect_with_shadow(bounds, radii, fill, None, shadow);
    }
    if let Some(stroke) = valid_stroke {
        let half = stroke.width * 0.5;
        let inner = Rect::from_min_max(
            bounds.min + Vec2::splat(half),
            bounds.max - Vec2::splat(half),
        );
        if inner.max.x > inner.min.x && inner.max.y > inner.min.y {
            renderer.draw_rounded_rect_aa(inner, radii.shrink(half), None, Some(stroke));
        }
    }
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

    #[test]
    fn cached_measured_text_reuses_arc_and_invalidates_on_key_change() {
        let mut atlas = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut atlas, None);
        let cache = CachedMeasuredText::default();
        let request = FontRequest::default();
        let options = TextLayoutOptions::default();

        let first = cache
            .get_or_measure(&mut renderer, "Hello", 14.0, options, &request)
            .expect("measure first");
        let second = cache
            .get_or_measure(&mut renderer, "Hello", 14.0, options, &request)
            .expect("measure cached");
        assert!(Arc::ptr_eq(&first, &second));

        let resized = cache
            .get_or_measure(&mut renderer, "Hello", 16.0, options, &request)
            .expect("measure resized");
        assert!(!Arc::ptr_eq(&first, &resized));

        let changed = cache
            .get_or_measure(&mut renderer, "World", 16.0, options, &request)
            .expect("measure changed");
        assert!(!Arc::ptr_eq(&resized, &changed));
    }
}
