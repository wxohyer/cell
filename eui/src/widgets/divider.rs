//! 用于分隔面板区域的细线控件。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{SemanticsRole, Widget, WidgetId, WidgetSemantics};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 指定分隔线沿水平或垂直方向绘制。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividerOrientation {
    Horizontal,
    Vertical,
}

/// 按布局约束绘制水平或垂直分隔线，并保留方向与局部样式。
#[derive(Clone, Debug)]
pub struct Divider {
    id: WidgetId,
    bounds: Rect,
    style: DividerStyle,
    orientation: DividerOrientation,
    dirty: bool,
    layout_dirty: bool,
    theme_managed: bool,
    declarative_managed: bool,
}

impl Divider {
    /// 按默认主题创建指定方向的分隔线。
    pub fn new(orientation: DividerOrientation) -> Self {
        let mut divider = Self::with_style(orientation, DividerStyle::default());
        divider.theme_managed = true;
        divider
    }

    /// 按显式样式创建分隔线，不自动跟随主题。
    pub fn with_style(orientation: DividerOrientation, style: DividerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            orientation,
            dirty: true,
            layout_dirty: true,
            theme_managed: false,
            declarative_managed: false,
        }
    }

    pub fn orientation(&self) -> DividerOrientation {
        self.orientation
    }

    /// 切换分隔方向；变化时重新布局并绘制。
    pub fn set_orientation(&mut self, orientation: DividerOrientation) {
        if self.orientation != orientation {
            self.orientation = orientation;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &DividerStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut DividerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }
}

impl Widget for Divider {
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
        match self.orientation {
            DividerOrientation::Horizontal => Vec2::new(self.style.length, self.style.thickness),
            DividerOrientation::Vertical => Vec2::new(self.style.thickness, self.style.length),
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = match self.orientation {
            DividerOrientation::Horizontal => Vec2::new(
                self.style.length.min(max_size.x),
                self.style.thickness.min(max_size.y),
            ),
            DividerOrientation::Vertical => Vec2::new(
                self.style.thickness.min(max_size.x),
                self.style.length.min(max_size.y),
            ),
        };
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(color) = self.style.color {
            let rect = Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x + self.style.padding.x,
                    self.bounds.min.y + self.style.padding.y,
                ),
                Vec2::new(
                    self.bounds.max.x - self.style.padding.x,
                    self.bounds.max.y - self.style.padding.y,
                ),
            );
            renderer.draw_rect(rect, Some(color), None);
        }
        if let Some(border) = self.style.border_color {
            renderer.draw_rect(
                self.bounds,
                None,
                Some(StrokeStyle::new(border, self.style.border_width)),
            );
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
            self.apply_resolved_style(DividerStyle::from_theme(theme));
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
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Divider {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        match self.orientation {
            DividerOrientation::Horizontal => {
                size.x = input.known_outer_size[0].unwrap_or_else(|| {
                    if input.constraints.max.x.is_finite() {
                        input.constraints.max.x
                    } else {
                        size.x
                    }
                });
                size.y = input.known_outer_size[1].unwrap_or(size.y);
            }
            DividerOrientation::Vertical => {
                size.x = input.known_outer_size[0].unwrap_or(size.x);
                size.y = input.known_outer_size[1].unwrap_or_else(|| {
                    if (self.theme_managed || self.declarative_managed)
                        && (self.style.length - 120.0).abs() < f32::EPSILON
                    {
                        16.0
                    } else {
                        size.y
                    }
                });
            }
        }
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

impl crate::widgets::widget::BoundedSemanticsWidget for Divider {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Separator)
    }
}

/// 配置分隔线的粗细、长度、颜色、内边距与边框。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DividerStyle {
    pub thickness: f32,
    pub length: f32,
    pub color: Option<Color32>,
    pub padding: Vec2,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for DividerStyle {
    fn default() -> Self {
        Self {
            thickness: 1.0,
            length: 120.0,
            color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
            padding: Vec2::new(0.0, 0.0),
            border_color: None,
            border_width: 1.0,
        }
    }
}

impl DividerStyle {
    /// 从主题解析分隔线的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            thickness: 1.0,
            length: 120.0,
            color: Some(theme.palette.border),
            padding: Vec2::ZERO,
            border_color: None,
            border_width: 1.0,
        }
    }
}

impl Divider {
    fn apply_resolved_style(&mut self, style: DividerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: DividerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DividerStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.thickness == other.thickness
            && self.length == other.length
            && self.padding == other.padding
            && self.border_width == other.border_width
    }
}

impl Divider {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
