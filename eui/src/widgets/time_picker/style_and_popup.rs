//! TimePicker 弹层绘制与 TimePickerStyle 样式定义实现。

use super::*;

pub(super) fn draw_centered(renderer: &mut Renderer, rect: Rect, text: &str, color: Color32, size: f32) {
    if rect.width() <= 0. || rect.height() <= 0. {
        return;
    }
    // 测量与绘制共用 Renderer 的字体所有权；失败时不绘制猜测文本，
    // 交由现有字体服务恢复。
    if let Ok(measured) = renderer.measure_text_with_request(
        text,
        size,
        Default::default(),
        &crate::FontRequest::default(),
    ) {
        let origin = Vec2::new(
            rect.min.x + (rect.width() - measured.bounds.width()) * 0.5,
            rect.min.y + (rect.height() - measured.bounds.height()) * 0.5,
        );
        let _ = renderer.draw_measured_text(&measured, origin, color);
    }
}
pub(crate) fn render_time_picker_popup(picker: &TimePicker, renderer: &mut Renderer) {
    if !picker.open {
        return;
    }
    let style = &picker.style;
    renderer.draw_rounded_rect_with_shadow(
        picker.popup_bounds,
        style.popup_corner_radii,
        Some(style.popup_background),
        Some(StrokeStyle::new(
            style.popup_border_color,
            style.border_width,
        )),
        Some(style.popup_shadow),
    );
    renderer.push_clip(picker.popup_bounds);
    for (index, column) in picker.visible_columns().into_iter().enumerate() {
        let rect = picker.column_rect(index);
        renderer.push_clip(rect);
        let values = picker.values_for(column);
        let offset = picker.scroll[column.slot()];
        let start = (offset / style.row_height).floor() as usize;
        for (row, value) in values.iter().copied().enumerate().skip(start) {
            let y = rect.min.y + row as f32 * style.row_height - offset;
            if y >= rect.max.y {
                break;
            }
            let row_rect = Rect::from_min_max(
                Vec2::new(rect.min.x + 3., y),
                Vec2::new((rect.max.x - 3.).max(rect.min.x + 3.), y + style.row_height),
            );
            let item = TimeItem { column, value };
            let enabled = picker.item_enabled(item);
            let selected = value == picker.item_value(column);
            let fill = if selected {
                Some(style.item_selected_background)
            } else if enabled && picker.hovered == Some(item) {
                Some(style.item_hover_background)
            } else {
                None
            };
            if let Some(fill) = fill {
                renderer.draw_rounded_rect(row_rect, CornerRadii::same(4.), Some(fill), None);
            }
            let label = match column {
                TimeColumn::Meridiem => {
                    if value == 0 {
                        "上午".to_owned()
                    } else {
                        "下午".to_owned()
                    }
                }
                _ => format!("{value:02}"),
            };
            draw_centered(
                renderer,
                row_rect,
                &label,
                if enabled {
                    style.text_color
                } else {
                    style.disabled_color
                },
                style.font_size,
            );
        }
        renderer.pop_clip();
        if index > 0 {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(rect.min.x, rect.min.y),
                    Vec2::new(rect.min.x + 1., rect.max.y),
                ),
                Some(style.popup_border_color),
                None,
            );
        }
    }
    if picker.show_now || picker.need_confirm {
        let y = (picker.popup_bounds.max.y - picker.footer_height()).max(picker.popup_bounds.min.y);
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(picker.popup_bounds.min.x, y),
                Vec2::new(picker.popup_bounds.max.x, y + 1.),
            ),
            Some(style.popup_border_color),
            None,
        );
        if picker.show_now {
            draw_centered(
                renderer,
                picker.now_bounds(),
                "此刻",
                if picker.is_user_value_allowed(TimeValue::now_local()) {
                    style.accent_color
                } else {
                    style.disabled_color
                },
                style.footer_font_size,
            );
        }
        if picker.need_confirm {
            let valid = !picker.text_error
                && !picker.input.has_pending_composition()
                && picker.is_user_value_allowed(picker.draft);
            renderer.draw_rounded_rect(
                picker.confirm_bounds(),
                CornerRadii::same(4.),
                Some(if valid {
                    style.accent_color
                } else {
                    style.item_hover_background
                }),
                None,
            );
            draw_centered(
                renderer,
                picker.confirm_bounds(),
                "确定",
                if valid {
                    style.confirm_text_color
                } else {
                    style.disabled_color
                },
                style.footer_font_size,
            );
        }
    }
    renderer.pop_clip();
}
/// 时间字段与候选面板的外观配置，不持有已提交时间或草稿。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimePickerStyle {
    pub input: TextInputStyle,
    pub popup_shadow: Shadow,
    pub disabled_color: Color32,
    pub size: Vec2,
    pub padding: Vec2,
    pub font_size: f32,
    pub text_color: Color32,
    pub placeholder_color: Color32,
    pub background: Color32,
    pub disabled_background: Color32,
    pub border_color: Color32,
    pub focus_border_color: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub icon_color: Color32,
    pub clear_color: Color32,
    pub popup_background: Color32,
    pub popup_border_color: Color32,
    pub popup_corner_radii: CornerRadii,
    pub popup_padding: Vec2,
    pub popup_gap: f32,
    pub column_width: f32,
    pub row_height: f32,
    pub visible_rows: usize,
    pub item_hover_background: Color32,
    pub item_selected_background: Color32,
    pub footer_height: f32,
    pub confirm_width: f32,
    pub footer_font_size: f32,
    pub accent_color: Color32,
    pub confirm_text_color: Color32,
}

impl TimePickerStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            input: TextInputStyle::from_theme(theme),
            popup_shadow: Shadow {
                offset: Vec2::new(0., 4.),
                spread: 0.,
                blur: 12.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 48),
            },
            disabled_color: super::super::visual::multiply_alpha(palette.muted, 0.45),
            size: Vec2::new(190.0, 32.0),
            padding: Vec2::new(12.0, 0.0),
            font_size: theme.typography.text.font_size,
            text_color: palette.text,
            placeholder_color: palette.muted,
            background: palette.field,
            disabled_background: palette.surface,
            border_color: palette.border,
            focus_border_color: palette.accent,
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            icon_color: palette.muted,
            clear_color: palette.muted,
            popup_background: palette.elevated,
            popup_border_color: palette.border,
            popup_corner_radii: CornerRadii::same(metrics.overlay_corner_radius),
            popup_padding: Vec2::new(8.0, 8.0),
            popup_gap: 6.0,
            column_width: 56.0,
            row_height: 28.0,
            visible_rows: 8,
            item_hover_background: palette.surface,
            item_selected_background: super::super::visual::multiply_alpha(palette.accent, 0.14),
            footer_height: 36.0,
            confirm_width: 48.0,
            footer_font_size: 13.0,
            accent_color: palette.accent,
            confirm_text_color: palette.surface,
        }
    }
}

impl Default for TimePickerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl TimePicker {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    pub(super) fn apply_resolved_style(&mut self, style: TimePickerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.sync_input_style();
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: TimePickerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TimePickerStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.input.same_layout(&other.input)
            && self.size == other.size
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.popup_corner_radii == other.popup_corner_radii
            && self.popup_padding == other.popup_padding
            && self.popup_gap == other.popup_gap
            && self.column_width == other.column_width
            && self.row_height == other.row_height
            && self.visible_rows == other.visible_rows
            && self.footer_height == other.footer_height
            && self.confirm_width == other.confirm_width
            && self.footer_font_size == other.footer_font_size
    }
}

impl TimePicker {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl TimePickerStyle {
    pub fn from_theme_with(
        theme: &Theme,
        size: TimePickerSize,
        variant: TimePickerVariant,
    ) -> Self {
        let mut style = Self::from_theme(theme);
        let input = TextInputStyle::from_theme_with(theme, size, variant);
        style.size.y = input.min_size.y;
        style.padding = input.padding;
        style.font_size = input.font_size;
        style.corner_radii = input.corner_radii;
        style.input = input;
        style
    }
}
impl TimePicker {
    pub(crate) fn set_declarative_style_with(
        &mut self,
        style: TimePickerStyle,
        size: TimePickerSize,
        variant: TimePickerVariant,
        status: TimePickerStatus,
    ) {
        let metadata = self.size != size || self.variant != variant;
        self.size = size;
        self.variant = variant;
        self.status = status;
        self.set_declarative_style(style);
        self.sync_input_style();
        self.dirty |= metadata;
    }
}
pub(super) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
