//! 最基础的静态文本控件。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{
    SemanticsRole, Widget, WidgetId, WidgetSemantics, estimate_text_size_with_options,
};
use crate::{
    font::{FontFamilyList, FontRequest, FontRole, TextLayoutOptions},
    renderer::Renderer,
    style::Theme,
};

/// 基础文本展示控件，拥有内容字符串、样式和布局边界，不提供文本编辑状态。
#[derive(Clone, Debug)]
pub struct Text {
    id: WidgetId,
    content: String,
    style: TextStyle,
    bounds: Rect,
    text_cache: super::visual::CachedMeasuredText,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Text {
    /// 以调用方完整拥有的样式创建文本；后续主题切换不覆盖该样式。
    pub fn new(content: impl Into<String>, style: TextStyle) -> Self {
        Self::with_theme_ownership(content.into(), style, false)
    }

    /// 以默认主题创建文本并持续接受主题传播。
    pub fn themed(content: impl Into<String>) -> Self {
        Self::with_theme_ownership(
            content.into(),
            TextStyle::from_theme(&Theme::default()),
            true,
        )
    }

    fn with_theme_ownership(content: String, style: TextStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            style,
            bounds: Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            text_cache: super::visual::CachedMeasuredText::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn content(&self) -> &str {
        &self.content
    }

    /// 静默替换展示内容；变化请求 Layout 与重绘，不产生用户编辑 Action。
    pub fn set_content(&mut self, content: impl Into<String>) {
        let new_content = content.into();
        if self.content != new_content {
            self.content = new_content;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &TextStyle {
        &self.style
    }

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut TextStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }
}

impl Widget for Text {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        estimate_text_size_with_options(
            &self.content,
            self.style.font_size,
            &FontRequest {
                families: self.style.font_families.clone(),
                ..FontRequest::role(self.style.font_role)
            },
            TextLayoutOptions {
                line_height: self.style.line_height,
                ..TextLayoutOptions::default()
            },
        )
    }

    fn layout(&mut self, origin: Vec2, _max_size: Vec2) {
        let size = self.preferred_size();
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.content.is_empty() {
            return;
        }
        let request = FontRequest {
            families: self.style.font_families.clone(),
            ..FontRequest::role(self.style.font_role)
        };
        let options = TextLayoutOptions {
            line_height: self.style.line_height,
            ..TextLayoutOptions::default()
        };
        if let Ok(measured) = self.text_cache.get_or_measure(
            renderer,
            &self.content,
            self.style.font_size,
            options,
            &request,
        ) {
            let _ = renderer.draw_measured_text(&measured, self.bounds.min, self.style.color);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(TextStyle::from_theme(theme));
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Text {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
            self.layout_dirty = false;
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Text {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Text).with_label(self.content.clone())
    }
}

/// 文本控件的颜色、字号、行高与字体请求配置，不持有正文。
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub color: Color32,
    pub font_size: f32,
    pub line_height: f32,
    pub font_role: FontRole,
    pub font_families: Option<FontFamilyList>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl TextStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            color: theme.palette.text,
            font_size: theme.typography.text.font_size,
            line_height: theme.typography.text.line_height,
            font_role: theme.typography.text.font_role,
            font_families: None,
        }
    }
}

impl Text {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: TextStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: TextStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TextStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.line_height == other.line_height
            && self.font_role == other.font_role
            && self.font_families == other.font_families
    }
}

impl Text {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
