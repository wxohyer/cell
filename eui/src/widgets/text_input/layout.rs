use crate::widgets::widget::WidgetSurface;
use super::*;

impl TextInput {
    pub(super) fn error_height(&self) -> f32 {
        if self.model.error.is_some() {
            self.style.error_gap + self.style.error_font_size * 1.2
        } else {
            0.0
        }
    }

    pub(super) fn set_layout_rect(&mut self, rect: Rect, field_height: f32) {
        if self.geometry.bounds != rect {
            self.geometry.bounds = rect;
            self.model.dirty = true;
        }
        let field = Rect::from_min_max(rect.min, Vec2::new(rect.max.x, rect.min.y + field_height));
        if self.geometry.field_bounds != field {
            self.geometry.field_bounds = field;
            self.model.dirty = true;
        }
        let clamped = self.edit.cursor.min(self.model.text.len());
        if self.edit.cursor != clamped {
            self.edit.cursor = clamped;
            self.model.dirty = true;
        }
        self.arrange_reveal();
        self.model.layout_dirty = false;
    }

    pub(super) fn preferred_size_impl(&self) -> Vec2 {
        Vec2::new(
            self.style.min_size.x,
            self.style.min_size.y + self.error_height(),
        )
    }

    pub(super) fn layout_impl(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size_impl();
        let size = Vec2::new(preferred.x.min(max_size.x), preferred.y.min(max_size.y));
        self.set_layout_rect(
            Rect::from_min_max(origin, origin + size),
            self.style.min_size.y.min(size.y),
        );
    }

    pub(super) fn measure_with_impl(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size_impl();
        if self.model.multiline
            && let Some(width) = input.known_outer_size[0]
        {
            let content_width = (width
                - self.style.padding.x * 2.0
                - self.decoration_widths().0
                - self.decoration_widths().1)
                .max(1.0);
            let text = super::super::widget::editing_text_layout_with_request(
                &self.display_text(&self.model.text),
                self.style.font_size,
                Some(content_width),
                &crate::FontRequest::default().with_weight(self.style.font_weight),
            );
            if let Ok(text) = text {
                let field_height =
                    (text.bounds.height() + self.style.padding.y * 2.0).max(self.style.min_size.y);
                size.y = field_height + self.error_height();
            }
        }
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }

    pub(super) fn arrange_in_slot_impl(&mut self, rect: Rect) {
        let previous_field = self.geometry.field_bounds;
        // 紧凑 Inspector／标题槽在校验失败后仍须可编辑。没有独立错误行空间时保留字段，
        // 通过错误边框和辅助功能描述传达失败。
        let error_height = if rect.height() >= self.style.min_size.y + self.error_height() {
            self.error_height()
        } else {
            0.0
        };
        self.set_layout_rect(rect, (rect.height() - error_height).max(0.0));
        // 布局变化后立即退役旧字段产生的光标，直到绘制刷新滚动后的文本几何。
        if self.geometry.field_bounds != previous_field {
            self.geometry.caret_rect.set(None);
        }
    }

    pub(super) fn arrange_reveal(&mut self) {
        let active = self.model.password && self.model.password_reveal;
        if active && self.reveal_button.is_none() {
            self.reveal_button = Some(Box::new(reveal::RevealButton::new(std::rc::Rc::clone(
                &self.model.password_visible,
            ))));
        }
        let rect = self.decoration_rect(DecorationAction::Reveal);
        if let Some(button) = &mut self.reveal_button {
            button.configure(&self.style);
            button.set_enabled(self.model.enabled && active);
            if let Some(rect) = rect {
                button.arrange_in_slot(rect);
            }
        }
    }

    /// 装饰配置变化后请求 Layout，刷新显隐按钮并使缓存光标几何失效。
    pub(super) fn decorations_changed(&mut self) {
        self.arrange_reveal();
        self.geometry.editing_geometry.borrow_mut().take();
        self.geometry.painted_geometry.borrow_mut().take();
        self.geometry.caret_rect.set(None);
        self.model.dirty = true;
        self.model.layout_dirty = true;
    }

    pub(super) fn decoration_text_width(&self, text: &str) -> f32 {
        super::super::widget::editing_text_layout_with_request(
            text,
            self.style.font_size,
            None,
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        )
        .map_or(0.0, |layout| layout.bounds.width())
    }

    pub(super) fn icon_width(&self) -> f32 {
        self.style.font_size
    }

    pub(super) fn prefix_width(&self) -> f32 {
        self.model
            .prefix
            .as_deref()
            .filter(|s| !s.is_empty())
            .map_or(0.0, |s| self.decoration_text_width(s) + 4.0)
            + if self.model.prefix_icon.is_some() {
                self.icon_width() + 4.0
            } else {
                0.0
            }
    }

    pub(super) fn suffix_width(&self) -> f32 {
        self.model
            .suffix
            .as_deref()
            .filter(|s| !s.is_empty())
            .map_or(0.0, |s| self.decoration_text_width(s) + 4.0)
            + if self.model.suffix_icon.is_some() {
                self.icon_width() + 4.0
            } else {
                0.0
            }
    }

    pub(super) fn clear_available(&self) -> bool {
        self.model.allow_clear
            && self.model.enabled
            && (!self.model.read_only || self.model.clear_in_read_only)
            && !self.model.text.is_empty()
    }

    pub(super) fn reveal_available(&self) -> bool {
        self.model.password && self.model.password_reveal
    }

    pub(super) fn decoration_widths(&self) -> (f32, f32) {
        (
            self.prefix_width(),
            self.suffix_width()
                + if self.model.show_count {
                    self.decoration_text_width(&self.count_label()) + 8.0
                } else {
                    0.0
                }
                + if self.clear_available() {
                    self.icon_width() + 8.0
                } else {
                    0.0
                }
                + if self.reveal_available() {
                    self.icon_width() + 8.0
                } else {
                    0.0
                },
        )
    }

    /// 布局、绘制、滚动、命中测试和 IME 共用的唯一文本视口。
    pub(super) fn content_rect(&self) -> Rect {
        let (left, right) = self.decoration_widths();
        let min = self.geometry.field_bounds.min + self.style.padding;
        let max = self.geometry.field_bounds.max - self.style.padding;
        let x = (min.x + left).min(max.x.max(min.x));
        Rect::from_min_max(
            Vec2::new(x, min.y),
            Vec2::new((max.x - right).max(x), max.y.max(min.y)),
        )
    }

    pub(super) fn decoration_rect(&self, action: DecorationAction) -> Option<Rect> {
        let edge = self.geometry.field_bounds.max.x - self.style.padding.x;
        let width = self.icon_width() + 8.0;
        let right = match action {
            DecorationAction::Reveal if self.reveal_available() => edge,
            DecorationAction::Clear if self.clear_available() => {
                edge - if self.reveal_available() { width } else { 0.0 }
            }
            _ => return None,
        };
        Some(Rect::from_min_max(
            Vec2::new(
                (right - width).max(self.geometry.field_bounds.min.x),
                self.geometry.field_bounds.min.y,
            ),
            Vec2::new(
                right.max(self.geometry.field_bounds.min.x),
                self.geometry.field_bounds.max.y,
            ),
        ))
    }

    pub(super) fn collect_icon_requests_impl(&self, collector: &mut crate::IconRequestCollector) {
        let size = self.style.font_size;
        let y = self.geometry.field_bounds.min.y + (self.geometry.field_bounds.height() - size) * 0.5;
        if let Some(icon) = &self.model.prefix_icon {
            collector.request(
                icon,
                Rect::from_min_max(
                    Vec2::new(self.geometry.field_bounds.min.x + self.style.padding.x, y),
                    Vec2::new(
                        self.geometry.field_bounds.min.x + self.style.padding.x + size,
                        y + size,
                    ),
                ),
            );
        }
        if let Some(icon) = &self.model.suffix_icon {
            let x = self.content_rect().max.x
                + 4.0
                + self
                    .model
                    .suffix
                    .as_deref()
                    .map_or(0.0, |text| self.decoration_text_width(text) + 4.0);
            collector.request(
                icon,
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + size, y + size)),
            );
        }
    }
}
