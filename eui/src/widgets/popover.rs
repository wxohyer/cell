//! 附着在目标控件附近的临时浮层。

use crate::geometry::rect_contains;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    widget::{SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate, WidgetVisibility},
};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 锚点定位后气泡箭头所处的边。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PopoverArrowEdge {
    #[default]
    Bottom,
    Top,
    None,
}

/// 基于锚点矩形与视口区域计算浮层位置：按可用空间自动选择上下/左右方向并钳制在视口安全边距内。
pub(crate) fn compute_anchored_overlay_rect(
    anchor: Rect,
    size: Vec2,
    viewport: Rect,
    gap: f32,
    margin: f32,
) -> (Rect, PopoverArrowEdge) {
    let vp_min_x = viewport.min.x + margin;
    let vp_min_y = viewport.min.y + margin;
    let vp_max_x = (viewport.max.x - margin).max(vp_min_x);
    let vp_max_y = (viewport.max.y - margin).max(vp_min_y);

    let space_above = (anchor.min.y - gap) - vp_min_y;
    let space_below = vp_max_y - (anchor.max.y + gap);
    let space_right = vp_max_x - (anchor.max.x + gap);
    let space_left = (anchor.min.x - gap) - vp_min_x;

    let anchor_cx = (anchor.min.x + anchor.max.x) * 0.5;
    let anchor_cy = (anchor.min.y + anchor.max.y) * 0.5;

    let (raw_min, edge) = if space_above >= size.y {
        (
            Vec2::new(anchor_cx - size.x * 0.5, anchor.min.y - gap - size.y),
            PopoverArrowEdge::Bottom,
        )
    } else if space_below >= size.y {
        (
            Vec2::new(anchor_cx - size.x * 0.5, anchor.max.y + gap),
            PopoverArrowEdge::Top,
        )
    } else if space_right >= size.x {
        (
            Vec2::new(anchor.max.x + gap, anchor_cy - size.y * 0.5),
            PopoverArrowEdge::None,
        )
    } else if space_left >= size.x {
        (
            Vec2::new(anchor.min.x - gap - size.x, anchor_cy - size.y * 0.5),
            PopoverArrowEdge::None,
        )
    } else if space_below >= space_above {
        (
            Vec2::new(anchor_cx - size.x * 0.5, anchor.max.y + gap),
            PopoverArrowEdge::Top,
        )
    } else {
        (
            Vec2::new(anchor_cx - size.x * 0.5, anchor.min.y - gap - size.y),
            PopoverArrowEdge::Bottom,
        )
    };

    let clamped_x = raw_min.x.clamp(vp_min_x, (vp_max_x - size.x).max(vp_min_x));
    let clamped_y = raw_min.y.clamp(vp_min_y, (vp_max_y - size.y).max(vp_min_y));
    let min = Vec2::new(clamped_x, clamped_y);
    (Rect::from_min_max(min, min + size), edge)
}

/// 文本提示浮层，拥有显示内容、派生文本位置与可见状态，向场景登记弹层策略。
#[derive(Clone, Debug)]
pub struct Popover {
    id: WidgetId,
    bounds: Rect,
    anchor_rect: Option<Rect>,
    arrow_edge: PopoverArrowEdge,
    style: PopoverStyle,
    content: String,
    text_origin: Vec2,
    text_cache: super::visual::CachedMeasuredText,
    visible: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Popover {
    /// 创建主题管理、初始隐藏的文本浮层。
    pub fn new(content: impl Into<String>) -> Self {
        Self::themed(
            content.into(),
            PopoverStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(content: impl Into<String>, style: PopoverStyle) -> Self {
        Self::themed(content.into(), style, false)
    }

    fn themed(content: String, style: PopoverStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            anchor_rect: None,
            arrow_edge: PopoverArrowEdge::Bottom,
            style,
            content,
            text_origin: Vec2::ZERO,
            text_cache: super::visual::CachedMeasuredText::default(),
            visible: false,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 设置触发控件的屏幕坐标矩形；布局时将自动贴近锚点、按可用空间翻转并限制在视口内。
    pub fn set_anchor_rect(&mut self, anchor: Option<Rect>) {
        if self.anchor_rect != anchor {
            self.anchor_rect = anchor;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 查询当前绑定的锚点矩形。
    pub fn anchor_rect(&self) -> Option<Rect> {
        self.anchor_rect
    }

    /// 查询当前解析的箭头方向。
    pub fn arrow_edge(&self) -> PopoverArrowEdge {
        self.arrow_edge
    }

    /// 静默切换可见性；变化时请求 Layout 与重绘并返回 true，不发出关闭 Action。
    pub fn set_visible(&mut self, visible: bool) -> bool {
        if self.visible == visible {
            return false;
        }
        self.visible = visible;
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    /// 查询浮层当前是否显示。
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// 静默替换内容并刷新文本位置；内容变化请求 Layout 与重绘。
    pub fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.update_text_origin();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &PopoverStyle {
        &self.style
    }

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut PopoverStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn update_text_origin(&mut self) {
        let body = self.body_rect();
        let origin = Vec2::new(
            body.min.x + self.style.padding.x,
            body.min.y + self.style.padding.y,
        );
        if (self.text_origin - origin).length_squared() > f32::EPSILON {
            self.text_origin = origin;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn effective_arrow_size(&self) -> Vec2 {
        if self.arrow_edge == PopoverArrowEdge::None {
            return Vec2::ZERO;
        }
        let width = self
            .style
            .arrow_size
            .x
            .max(0.0)
            .min((self.bounds.max.x - self.bounds.min.x).max(0.0));
        let height = self
            .style
            .arrow_size
            .y
            .max(0.0)
            .min((self.bounds.max.y - self.bounds.min.y).max(0.0));
        Vec2::new(width, height)
    }

    fn body_rect(&self) -> Rect {
        let arrow_height = self.effective_arrow_size().y;
        match self.arrow_edge {
            PopoverArrowEdge::Bottom => Rect::from_min_max(
                self.bounds.min,
                Vec2::new(self.bounds.max.x, self.bounds.max.y - arrow_height),
            ),
            PopoverArrowEdge::Top => Rect::from_min_max(
                Vec2::new(self.bounds.min.x, self.bounds.min.y + arrow_height),
                self.bounds.max,
            ),
            PopoverArrowEdge::None => self.bounds,
        }
    }

    fn content_max_width(&self) -> f32 {
        let body = self.body_rect();
        (body.width() - self.style.padding.x * 2.0).max(0.0)
    }

    fn arrow_tip_x(&self, body: Rect, half_w: f32) -> f32 {
        let desired = self
            .anchor_rect
            .map(|a| (a.min.x + a.max.x) * 0.5)
            .unwrap_or_else(|| (body.min.x + body.max.x) * 0.5);
        let inset = self
            .style
            .corner_radii
            .bottom_left
            .max(self.style.corner_radii.top_left)
            + half_w;
        let min_x = (body.min.x + inset).min((body.min.x + body.max.x) * 0.5);
        let max_x = (body.max.x - inset).max(min_x);
        desired.clamp(min_x, max_x)
    }

    /// 按正文矩形及实际三角箭头判断几何包含关系，不额外检查可见性。
    pub fn contains_point(&self, point: Vec2) -> bool {
        let body = self.body_rect();
        if rect_contains(body, point) {
            return true;
        }

        let arrow = self.effective_arrow_size();
        if arrow.x <= 0.0 || arrow.y <= 0.0 {
            return false;
        }

        let half_width = arrow.x * 0.5;
        let center_x = self.arrow_tip_x(body, half_width);
        match self.arrow_edge {
            PopoverArrowEdge::Bottom => {
                if point.y < body.max.y || point.y > body.max.y + arrow.y {
                    return false;
                }
                let dy = point.y - body.max.y;
                let allowance = half_width * (1.0 - dy / arrow.y);
                (point.x - center_x).abs() <= allowance
            }
            PopoverArrowEdge::Top => {
                if point.y > body.min.y || point.y < body.min.y - arrow.y {
                    return false;
                }
                let dy = body.min.y - point.y;
                let allowance = half_width * (1.0 - dy / arrow.y);
                (point.x - center_x).abs() <= allowance
            }
            PopoverArrowEdge::None => false,
        }
    }
}

impl Widget for Popover {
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
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        let (new_bounds, new_edge) = if let Some(anchor) = self.anchor_rect {
            let viewport = Rect::from_min_max(origin, origin + max_size);
            compute_anchored_overlay_rect(anchor, size, viewport, 8.0, 8.0)
        } else {
            (
                Rect::from_min_max(origin, origin + size),
                PopoverArrowEdge::Bottom,
            )
        };
        if self.bounds != new_bounds || self.arrow_edge != new_edge {
            self.bounds = new_bounds;
            self.arrow_edge = new_edge;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.update_text_origin();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        let arrow = self.effective_arrow_size();
        let body = self.body_rect();

        let border = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));

        if arrow.x > 0.0 && arrow.y > 0.0 && self.arrow_edge != PopoverArrowEdge::None {
            let tip_x = self.arrow_tip_x(body, arrow.x * 0.5);
            let contour = popover_bubble_contour(
                body,
                self.style.corner_radii,
                arrow,
                self.arrow_edge,
                tip_x,
            );
            renderer.draw_polygon_with_shadow(
                &contour,
                Some(self.style.background_color),
                border,
                self.style.shadow,
            );
        } else {
            renderer.draw_rounded_rect_with_shadow(
                body,
                self.style.corner_radii,
                Some(self.style.background_color),
                border,
                self.style.shadow,
            );
        }

        if !self.content.is_empty()
            && let Ok(measured) = self.text_cache.get_or_measure(
                renderer,
                &self.content,
                self.style.font_size,
                crate::font::TextLayoutOptions {
                    max_width: Some(self.content_max_width()),
                    ..Default::default()
                },
                &crate::FontRequest::default(),
            )
        {
            let _ = renderer.draw_measured_text(&measured, self.text_origin, self.style.text_color);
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
            self.apply_resolved_style(PopoverStyle::from_theme(theme));
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            visibility: {
                if self.visible {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                }
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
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

impl crate::widgets::widget::WidgetSurface for Popover {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

impl crate::widgets::widget::OverlayWidget for Popover {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::Popover,
            bounds: self.bounds,
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::overlay::OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.visible && self.anchor_rect.is_some() {
            self.layout(viewport.min, viewport.size());
        }
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        self.anchor_rect.is_some()
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        self.set_visible(false).then(|| {
            WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed))
        })
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Popover {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label(self.content.clone())
    }
}

/// 生成顶部或底部带箭头的单一闭合圆角气泡轮廓（顺时针），确保填充、边框与阴影连续无接缝。
fn popover_bubble_contour(
    rect: Rect,
    radii: CornerRadii,
    arrow: Vec2,
    edge: PopoverArrowEdge,
    tip_x: f32,
) -> Vec<Vec2> {
    const ARC_SEGMENTS: usize = 6;
    let max_r = (rect.width() * 0.5).min(rect.height() * 0.5).max(0.0);
    let tl = radii.top_left.clamp(0.0, max_r);
    let tr = radii.top_right.clamp(0.0, max_r);
    let br = radii.bottom_right.clamp(0.0, max_r);
    let bl = radii.bottom_left.clamp(0.0, max_r);

    let mut pts = Vec::with_capacity((ARC_SEGMENTS + 1) * 4 + 3);
    let push_arc = |pts: &mut Vec<Vec2>, center: Vec2, r: f32, start: f32, end: f32| {
        if r <= f32::EPSILON {
            pts.push(center);
            return;
        }
        for i in 0..=ARC_SEGMENTS {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let a = start + (end - start) * t;
            pts.push(Vec2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        }
    };

    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + tl, rect.min.y + tl),
        tl,
        std::f32::consts::PI,
        std::f32::consts::PI * 1.5,
    );
    if edge == PopoverArrowEdge::Top && arrow.y > 0.0 {
        let min_x = rect.min.x + tl;
        let max_x = rect.max.x - tr;
        let half_w = (arrow.x * 0.5).min(((max_x - min_x) * 0.5).max(0.0));
        if half_w > 0.0 {
            let cx = tip_x.clamp(min_x + half_w, (max_x - half_w).max(min_x + half_w));
            pts.push(Vec2::new(cx - half_w, rect.min.y));
            pts.push(Vec2::new(cx, rect.min.y - arrow.y));
            pts.push(Vec2::new(cx + half_w, rect.min.y));
        }
    }
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - tr, rect.min.y + tr),
        tr,
        std::f32::consts::PI * 1.5,
        std::f32::consts::TAU,
    );
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - br, rect.max.y - br),
        br,
        0.0,
        std::f32::consts::FRAC_PI_2,
    );

    if edge == PopoverArrowEdge::Bottom && arrow.y > 0.0 {
        let min_x = rect.min.x + bl;
        let max_x = rect.max.x - br;
        let half_w = (arrow.x * 0.5).min(((max_x - min_x) * 0.5).max(0.0));
        if half_w > 0.0 {
            let cx = tip_x.clamp(min_x + half_w, (max_x - half_w).max(min_x + half_w));
            pts.push(Vec2::new(cx + half_w, rect.max.y));
            pts.push(Vec2::new(cx, rect.max.y + arrow.y));
            pts.push(Vec2::new(cx - half_w, rect.max.y));
        }
    }

    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + bl, rect.max.y - bl),
        bl,
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
    );
    pts
}

/// 文本提示浮层的尺寸、留边、箭头、文字和表面外观配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopoverStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<crate::frame::Shadow>,
    pub arrow_size: Vec2,
}

impl PopoverStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            size: Vec2::new(220.0, 148.0),
            padding: Vec2::new(16.0, 16.0),
            background_color: theme.palette.elevated,
            text_color: theme.palette.text,
            font_size: theme.typography.text.font_size,
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 64),
            }),
            arrow_size: Vec2::new(18.0, 10.0),
        }
    }
}

impl Default for PopoverStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl Popover {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: PopoverStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: PopoverStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl PopoverStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.arrow_size == other.arrow_size
    }
}

impl Popover {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_popover_follows_runtime_theme() {
        let mut popover = Popover::new("Details");
        popover.apply_theme(&Theme::light());
        assert_eq!(
            popover.style().background_color,
            Theme::light().palette.elevated
        );
        assert_eq!(popover.style().text_color, Theme::light().palette.text);
    }
}
