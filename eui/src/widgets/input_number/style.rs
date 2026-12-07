use super::*;

/// 配置数字输入框的尺寸、文本、装饰、步进按钮与状态颜色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputNumberStyle {
    pub size: Vec2,
    pub corner_radii: CornerRadii,
    pub background_color: Color32,
    pub background_hover: Color32,
    pub background_focus: Color32,
    pub background_read_only: Color32,
    pub background_disabled: Color32,
    pub text_color: Color32,
    pub text_read_only: Color32,
    pub text_disabled: Color32,
    pub font_size: f32,
    pub padding: Vec2,
    pub spinner_width: f32,
    pub spinner_background: Color32,
    pub spinner_hover_background: Color32,
    pub spinner_pressed_background: Color32,
    pub spinner_icon_color: Color32,
    pub spinner_separator_color: Color32,
    pub border_color: Color32,
    pub focused_border_color: Color32,
    pub border_error: Color32,
    pub border_disabled: Color32,
    pub border_width: f32,
    pub separator_width: f32,
    pub caret_color: Color32,
    pub caret_width: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub error_color: Color32,
    pub error_font_size: f32,
    pub error_gap: f32,
    pub drag_sensitivity: f32,
    /// 为兼容保留的旧样式键；拖动增量不再叠加到文本上。
    pub drag_delta_color: Color32,
}

impl InputNumberStyle {
    /// 从主题解析数字字段与步进按钮的默认视觉参数。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            size: Vec2::new(246.0, 34.0),
            corner_radii: CornerRadii::same(metrics.corner_radius),
            background_color: palette.field,
            background_hover: palette.elevated,
            background_focus: palette.field,
            background_read_only: multiply_alpha(palette.field, 0.75),
            background_disabled: multiply_alpha(palette.field, 0.65),
            text_color: palette.text,
            text_read_only: palette.muted,
            text_disabled: multiply_alpha(palette.muted, 0.55),
            font_size: 14.0,
            padding: Vec2::new(10.0, 6.0),
            spinner_width: 22.0,
            spinner_background: palette.surface,
            spinner_hover_background: multiply_alpha(palette.surface, 0.86),
            spinner_pressed_background: palette.elevated,
            spinner_icon_color: multiply_alpha(
                if theme.mode == crate::style::ThemeMode::Light {
                    Color32::from_rgb(0, 0, 0)
                } else {
                    Color32::from_rgb(255, 255, 255)
                },
                0.45,
            ),
            spinner_separator_color: palette.border,
            border_color: palette.border,
            focused_border_color: palette.accent,
            border_error: palette.danger,
            border_disabled: multiply_alpha(palette.border, 0.55),
            border_width: 1.0,
            separator_width: 1.0,
            caret_color: palette.accent,
            caret_width: 1.5,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
            error_color: palette.danger,
            error_font_size: 12.0,
            error_gap: 4.0,
            drag_sensitivity: 8.0,
            drag_delta_color: palette.text,
        }
    }
}

impl Default for InputNumberStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}


impl InputNumber {
    pub(super) fn apply_resolved_style(&mut self, style: InputNumberStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: InputNumberStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl InputNumberStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.corner_radii == other.corner_radii
            && self.font_size == other.font_size
            && self.padding == other.padding
            && self.spinner_width == other.spinner_width
            && self.border_width == other.border_width
            && self.separator_width == other.separator_width
            && self.caret_width == other.caret_width
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
            && self.error_font_size == other.error_font_size
            && self.error_gap == other.error_gap
            && self.drag_sensitivity == other.drag_sensitivity
    }
}

impl InputNumber {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
