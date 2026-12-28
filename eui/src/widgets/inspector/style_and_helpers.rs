//! InspectorStyle 样式配置与折叠/滚动/排版辅助函数实现。

use super::*;

/// 配置 Inspector 标题、属性行、分类与空状态的统一视觉参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InspectorStyle {
    pub min_size: Vec2,
    pub padding: Vec2,
    pub header_height: f32,
    pub category_height: f32,
    pub row_height: f32,
    pub row_spacing: f32,
    pub label_width: f32,
    pub editor_margin_y: f32,
    pub vector_gap: f32,
    pub description_height: f32,
    pub action_button_size: Vec2,
    pub control_corner_radius: f32,
    pub background: Color32,
    pub header_background: Color32,
    pub category_background: Color32,
    pub row_background: Color32,
    pub empty_background: Color32,
    pub border_color: Color32,
    pub row_separator: Color32,
    pub title_color: Color32,
    pub category_text_color: Color32,
    pub label_color: Color32,
    pub value_color: Color32,
    pub muted_color: Color32,
    pub accent_color: Color32,
    pub title_offset: Vec2,
    pub subtitle_offset: Vec2,
    pub title_font_size: f32,
    pub subtitle_font_size: f32,
    pub label_font_size: f32,
    pub value_font_size: f32,
    pub description_font_size: f32,
}

impl Default for InspectorStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl InspectorStyle {
    /// 从主题解析属性面板的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            min_size: Vec2::new(280.0, 480.0),
            padding: Vec2::new(10.0, 8.0),
            header_height: 124.0,
            category_height: 32.0,
            row_height: 36.0,
            row_spacing: 0.0,
            label_width: 112.0,
            editor_margin_y: 4.0,
            vector_gap: 3.0,
            description_height: 16.0,
            action_button_size: Vec2::new(24.0, 28.0),
            control_corner_radius: theme.metrics.corner_radius.min(4.0),
            background: palette.surface,
            header_background: palette.surface,
            category_background: palette.elevated,
            row_background: palette.surface,
            empty_background: palette.field,
            border_color: palette.border,
            row_separator: multiply_alpha(palette.border, 0.72),
            title_color: palette.text,
            category_text_color: palette.text,
            label_color: palette.muted,
            value_color: palette.text,
            muted_color: palette.muted,
            accent_color: theme.accent_ink(),
            title_offset: Vec2::new(12.0, 8.0),
            subtitle_offset: Vec2::new(12.0, 31.0),
            title_font_size: 15.0,
            subtitle_font_size: 10.5,
            label_font_size: 11.0,
            value_font_size: 11.0,
            description_font_size: 9.5,
        }
    }
}

pub(super) fn collapse_style(style: InspectorStyle) -> CollapseStyle {
    CollapseStyle {
        min_width: style.min_size.x,
        header_height: style.category_height,
        header_padding: Vec2::new(style.padding.x, 6.0),
        body_padding: Vec2::ZERO,
        font_size: 11.5,
        extra_font_size: 9.5,
        arrow_size: 10.0,
        arrow_stroke_width: 1.0,
        arrow_gap: 6.0,
        icon_size: 14.0,
        icon_gap: 6.0,
        border_width: 1.0,
        corner_radii: math::CornerRadii::ZERO,
        background: style.background,
        header_background: style.category_background,
        header_hover_background: style.empty_background,
        body_background: style.background,
        border_color: style.border_color,
        text_color: style.category_text_color,
        disabled_text_color: style.muted_color,
        extra_text_color: style.muted_color,
        arrow_color: style.muted_color,
        icon_color: style.accent_color,
        focus_color: style.accent_color,
    }
}

pub(super) fn apply_scroll_style(scroll: &mut ScrollView, style: InspectorStyle) {
    let target = scroll.style_mut();
    target.background = Some(style.background);
    target.border_color = None;
    target.border_width = 0.0;
    target.corner_radii = math::CornerRadii::ZERO;
    target.shadow = None;
    target.scrollbar.thumb_pressed_color =
        style.accent_color.with_alpha(ScrollbarStyle::PRESSED_ALPHA);
}

pub(super) fn empty_style(style: InspectorStyle, theme: &Theme) -> TypographyStyle {
    let mut target = TypographyStyle::from_theme(
        theme,
        super::super::TypographyVariant::Paragraph,
        TypographyTone::Secondary,
    );
    target.color = style.muted_color;
    target.font_size = 11.0;
    target.margin_top = 0.0;
    target.margin_bottom = 0.0;
    target.inline_padding = Vec2::new(14.0, 14.0);
    target.code_background = style.empty_background;
    target.code_border = style.border_color;
    target
}

pub(super) fn multiply_alpha(color: Color32, alpha: f32) -> Color32 {
    let [red, green, blue, source_alpha] = color.to_rgba();
    Color32::from_rgba_unmultiplied(
        red,
        green,
        blue,
        (f32::from(source_alpha) * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

pub(super) fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

pub(super) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}


impl InspectorStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.min_size == other.min_size
            && self.padding == other.padding
            && self.header_height == other.header_height
            && self.category_height == other.category_height
            && self.row_height == other.row_height
            && self.row_spacing == other.row_spacing
            && self.label_width == other.label_width
            && self.editor_margin_y == other.editor_margin_y
            && self.vector_gap == other.vector_gap
            && self.description_height == other.description_height
            && self.action_button_size == other.action_button_size
            && self.control_corner_radius == other.control_corner_radius
            && self.title_offset == other.title_offset
            && self.subtitle_offset == other.subtitle_offset
            && self.title_font_size == other.title_font_size
            && self.subtitle_font_size == other.subtitle_font_size
            && self.label_font_size == other.label_font_size
            && self.value_font_size == other.value_font_size
            && self.description_font_size == other.description_font_size
    }
}

