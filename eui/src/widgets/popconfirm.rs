//! 带确认/取消操作的浮层提示控件。

use crate::geometry::rect_contains;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    widget::{
        EventContext, PointerEventKind, SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiKey,
        Widget, WidgetId, WidgetSemantics, WidgetUpdate, WidgetVisibility, estimate_text_size,
    },
};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 文本确认浮层，拥有消息、确认／取消按钮命中区域和可见状态；用户结果通过 Action 报告。
#[derive(Clone, Debug)]
pub struct Popconfirm {
    id: WidgetId,
    bounds: Rect,
    anchor_rect: Option<Rect>,
    style: PopconfirmStyle,
    message: String,
    confirm_text: String,
    cancel_text: String,
    message_origin: Vec2,
    confirm_bounds: Rect,
    cancel_bounds: Rect,
    visible: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Popconfirm {
    /// 创建主题管理、初始隐藏的确认浮层，默认按钮文案为确定／取消。
    pub fn new(message: impl Into<String>) -> Self {
        Self::themed(
            message.into(),
            PopconfirmStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
    pub fn with_style(message: impl Into<String>, style: PopconfirmStyle) -> Self {
        Self::themed(message.into(), style, false)
    }

    fn themed(message: String, style: PopconfirmStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            anchor_rect: None,
            style,
            message,
            confirm_text: "确定".to_string(),
            cancel_text: "取消".to_string(),
            message_origin: Vec2::ZERO,
            confirm_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            cancel_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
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

    /// 静默切换显示状态；变化时请求 Layout 与重绘并返回 true，不冒充用户确认或取消。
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

    /// 静默替换消息并刷新文本位置；变化请求 Layout 与重绘。
    pub fn set_message(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.message != message {
            self.message = message;
            self.update_message_origin();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 静默替换确认与取消文案；任一文案变化请求 Layout 与重绘。
    pub fn set_button_labels(&mut self, confirm: impl Into<String>, cancel: impl Into<String>) {
        let confirm = confirm.into();
        let cancel = cancel.into();
        if self.confirm_text != confirm {
            self.confirm_text = confirm;
            self.dirty = true;
            self.layout_dirty = true;
        }
        if self.cancel_text != cancel {
            self.cancel_text = cancel;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &PopconfirmStyle {
        &self.style
    }

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut PopconfirmStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn update_message_origin(&mut self) {
        let origin = Vec2::new(
            self.bounds.min.x + self.style.padding.x,
            self.bounds.min.y + self.style.padding.y,
        );
        if (self.message_origin - origin).length_squared() > f32::EPSILON {
            self.message_origin = origin;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn update_button_rects(&mut self) {
        let button_size = Vec2::new(self.style.button_width, self.style.button_height);
        let spacing = self.style.button_spacing;
        let confirm_min = Vec2::new(
            self.bounds.max.x - self.style.padding.x - button_size.x,
            self.bounds.max.y - self.style.padding.y - button_size.y,
        );
        let confirm_rect = Rect::from_min_max(confirm_min, confirm_min + button_size);
        let cancel_min = Vec2::new(confirm_min.x - spacing - button_size.x, confirm_min.y);
        let cancel_rect = Rect::from_min_max(cancel_min, cancel_min + button_size);
        if self.confirm_bounds != confirm_rect {
            self.confirm_bounds = confirm_rect;
            self.dirty = true;
            self.layout_dirty = true;
        }
        if self.cancel_bounds != cancel_rect {
            self.cancel_bounds = cancel_rect;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
}

impl Widget for Popconfirm {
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

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.visible || ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Frame { .. }
            | UiEventKind::Zoom { .. }
            | UiEventKind::KeyState { .. }
            | UiEventKind::Modifiers(_) => {}
            UiEventKind::Pointer(pointer) => match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up => {
                    ctx.release_pointer();
                    let action = if rect_contains(self.confirm_bounds, pointer.position) {
                        Some(UiActionKind::Confirmed)
                    } else if rect_contains(self.cancel_bounds, pointer.position) {
                        Some(UiActionKind::Cancelled)
                    } else {
                        None
                    };
                    if let Some(action) = action {
                        self.set_visible(false);
                        ctx.emit_action(action);
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
                PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            },
            UiEventKind::Key(key) if matches!(key.key, UiKey::Enter | UiKey::Space) => {
                self.set_visible(false);
                ctx.emit_action(UiActionKind::Confirmed);
                ctx.request_paint();
                ctx.stop_propagation();
            }
            UiEventKind::Key(_)
            | UiEventKind::Keypad { .. }
            | UiEventKind::FocusNavigation(_)
            | UiEventKind::Wheel(_)
            | UiEventKind::TouchpadScroll { .. }
            | UiEventKind::Text(_)
            | UiEventKind::Ime(_)
            | UiEventKind::Focus(_)
            | UiEventKind::Command(_) => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x),
            self.style.size.y.min(max_size.y),
        );
        let new_bounds = if let Some(anchor) = self.anchor_rect {
            let viewport = Rect::from_min_max(origin, origin + max_size);
            super::popover::compute_anchored_overlay_rect(anchor, size, viewport, 8.0, 8.0).0
        } else {
            Rect::from_min_max(origin, origin + size)
        };
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.update_message_origin();
        self.update_button_rects();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }

        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radii,
            Some(self.style.background_color),
            self.style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width)),
            self.style.shadow,
        );

        renderer.draw_text(
            self.message_origin,
            &self.message,
            self.style.text_color,
            self.style.font_size,
            None,
        );

        self.draw_button(renderer, self.cancel_bounds, &self.cancel_text, false);
        self.draw_button(renderer, self.confirm_bounds, &self.confirm_text, true);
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
            self.apply_resolved_style(PopconfirmStyle::from_theme(theme));
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.visible { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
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
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Popconfirm {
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

impl crate::widgets::widget::OverlayWidget for Popconfirm {

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::Popconfirm,
            bounds: self.bounds,
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::overlay::OverlayDismissPolicy::POPUP,
            focus_scope: true,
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

impl crate::widgets::widget::BoundedSemanticsWidget for Popconfirm {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label(self.message.clone())
    }
}

impl Popconfirm {
    fn draw_button(&self, renderer: &mut Renderer, rect: Rect, label: &str, primary: bool) {
        let color = if primary {
            self.style.primary_button_color
        } else {
            self.style.secondary_button_color
        };
        renderer.draw_rounded_rect(
            rect,
            CornerRadii::same(self.style.button_height * 0.5),
            Some(color),
            Some(StrokeStyle::new(
                self.style.button_border_color,
                self.style.button_border_width,
            )),
        );
        let text_size = estimate_text_size(label, self.style.button_font_size);
        let origin = Vec2::new(
            rect.min.x + (rect.width() - text_size.x) * 0.5,
            rect.min.y + (rect.height() - text_size.y) * 0.5,
        );
        renderer.draw_text(
            origin,
            label,
            if primary {
                self.style.primary_button_text_color
            } else {
                self.style.secondary_button_text_color
            },
            self.style.button_font_size,
            None,
        );
    }
}

/// 确认浮层的尺寸、文本、边框、阴影及按钮外观配置，不持有确认结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopconfirmStyle {
    pub size: Vec2,
    pub padding: Vec2,
    pub background_color: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<crate::frame::Shadow>,
    pub button_width: f32,
    pub button_height: f32,
    pub button_spacing: f32,
    pub button_font_size: f32,
    pub primary_button_color: Color32,
    pub primary_button_text_color: Color32,
    pub secondary_button_color: Color32,
    pub secondary_button_text_color: Color32,
    pub button_border_color: Color32,
    pub button_border_width: f32,
}

impl PopconfirmStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            size: Vec2::new(260.0, 160.0),
            padding: Vec2::new(18.0, 18.0),
            background_color: palette.elevated,
            text_color: palette.text,
            font_size: theme.typography.text.font_size,
            border_color: Some(palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0.0, 8.0),
                spread: 0.0,
                blur: 24.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 96),
            }),
            button_width: 96.0,
            button_height: theme.metrics.control_height_compact,
            button_spacing: 12.0,
            button_font_size: theme.typography.text.font_size,
            primary_button_color: palette.accent,
            primary_button_text_color: palette.on_accent,
            secondary_button_color: palette.surface,
            secondary_button_text_color: palette.text,
            button_border_color: palette.border,
            button_border_width: 1.0,
        }
    }
}

impl Default for PopconfirmStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}


impl Popconfirm {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: PopconfirmStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: PopconfirmStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl PopconfirmStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.button_width == other.button_width
            && self.button_height == other.button_height
            && self.button_spacing == other.button_spacing
            && self.button_font_size == other.button_font_size
            && self.button_border_width == other.button_border_width
    }
}

impl Popconfirm {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PointerState, UiActionKind, UiInput, UiScene};

    #[test]
    fn managed_popconfirm_follows_theme_and_pointer_confirmation_uses_routed_action() {
        let mut confirm = Popconfirm::new("Delete?");
        confirm.set_visible(true);
        confirm.apply_theme(&Theme::light());
        assert_eq!(
            confirm.style().background_color,
            Theme::light().palette.elevated
        );
        let mut scene = UiScene::new(confirm);
        let size = Vec2::new(400.0, 260.0);
        scene.update(size, UiInput::default());
        let point = Vec2::new(260.0 - 18.0 - 48.0, 160.0 - 18.0 - 16.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: point,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(
            frame
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Confirmed)
        );
    }
}
