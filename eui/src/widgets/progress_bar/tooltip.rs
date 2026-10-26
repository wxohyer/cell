//! 小圆的信息提示；通过 Scene 统一浮层栈定位和绘制，不接管焦点或指针。

use super::*;
use crate::widgets::widget::estimate_text_size;

impl ProgressBar {
    /// 实际分配直径不超过 20 px 时，将信息留给悬停提示和语义树。
    pub(super) fn small_circle_info(&self) -> bool {
        let diameter = self.bounds.width().min(self.bounds.height());
        self.config.kind != ProgressKind::Line
            && self.show_info()
            && diameter > 0.0
            && diameter <= 20.0
    }

    /// 隐藏信息和大尺寸圆环不会发布提示浮层。
    pub(super) fn tooltip_visible(&self) -> bool {
        self.tooltip_hovered && self.small_circle_info()
    }

    /// 自定义文字已经过 UTF-8 预算校验；默认值始终使用目标百分比。
    fn tooltip_text(&self) -> String {
        self.config
            .info_text
            .clone()
            .unwrap_or_else(|| format!("{:.0}%", self.percent()))
    }

    /// 提示优先放在上侧；不足时翻转到下侧，再钳制到实际场景视口。
    pub(super) fn tooltip_rect(&self) -> Rect {
        let viewport = self.tooltip_viewport;
        let font_size = 14.0;
        let measured = estimate_text_size(&self.tooltip_text(), font_size);
        let max_width = if viewport.width() > 0.0 {
            viewport.width().min(260.0)
        } else {
            260.0
        };
        let width = (measured.x + 16.0).max(40.0).min(max_width);
        let lines = (measured.x / (width - 16.0).max(1.0)).ceil().max(1.0);
        let max_height = if viewport.height() > 0.0 {
            viewport.height().min(160.0)
        } else {
            160.0
        };
        let height = (font_size * 1.3 * lines + 8.0).min(max_height);
        let size = Vec2::new(width, height);
        let center = self.bounds.min + self.bounds.size() * 0.5;
        let mut origin = Vec2::new(center.x - width * 0.5, self.bounds.min.y - height - 8.0);
        if viewport.width() > 0.0 && viewport.height() > 0.0 {
            if origin.y < viewport.min.y {
                origin.y = self.bounds.max.y + 8.0;
            }
            origin.x = origin
                .x
                .clamp(viewport.min.x, (viewport.max.x - width).max(viewport.min.x));
            origin.y = origin.y.clamp(
                viewport.min.y,
                (viewport.max.y - height).max(viewport.min.y),
            );
        }
        Rect::from_min_max(origin, origin + size)
    }

    /// 沿共享浮层通道绘制有界文字，继承外部裁剪并避免覆盖其他控件的输入。
    pub(super) fn render_tooltip(&self, renderer: &mut Renderer) {
        if !self.tooltip_visible() {
            return;
        }
        let rect = self.tooltip_rect();
        renderer.draw_rounded_rect_aa(rect, 4.0, Some(self.tooltip_background), None);
        let anchor = self.bounds.min + self.bounds.size() * 0.5;
        if rect.width() >= 16.0
            && (rect.max.y < self.bounds.min.y || rect.min.y > self.bounds.max.y)
        {
            let x = anchor.x.clamp(rect.min.x + 6.0, rect.max.x - 6.0);
            let y = if rect.max.y < anchor.y {
                rect.max.y
            } else {
                rect.min.y
            };
            let direction = if rect.max.y < anchor.y { 1.0 } else { -1.0 };
            renderer.draw_polygon_aa(
                &[
                    Vec2::new(x - 4.0, y),
                    Vec2::new(x, y + direction * 5.0),
                    Vec2::new(x + 4.0, y),
                ],
                Some(self.tooltip_background),
                None,
            );
        }
        renderer.push_clip(rect);
        renderer.draw_text(
            rect.min + Vec2::new(8.0, 4.0),
            &self.tooltip_text(),
            self.tooltip_foreground,
            14.0,
            Some((rect.width() - 16.0).max(1.0)),
        );
        renderer.pop_clip();
    }
}
