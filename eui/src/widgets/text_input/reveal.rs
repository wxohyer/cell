//! 保留的标准按钮负责指针、键盘和辅助技术激活；
//! 共享 Cell 只保存显示标志，文本仅由输入框拥有。
use crate::widgets::widget::WidgetExt;
use super::*;
use std::rc::Rc;

/// 密码显隐的保留标准按钮包装，拥有按钮交互状态并共享显示标志；真实文本只由 TextInput 保存。
#[derive(Clone, Debug)]
pub(super) struct RevealButton {
    button: super::super::Button,
    visible: Rc<Cell<bool>>,
}
impl RevealButton {
    pub(super) fn new(visible: Rc<Cell<bool>>) -> Self {
        let mut button = super::super::Button::new("");
        button.set_kind(super::super::ButtonKind::Text);
        button.set_semantics_label(Some("显示密码".into()));
        button.set_activation_focus_policy(crate::ActivationFocusPolicy::Preserve);
        Self { button, visible }
    }
    pub(super) fn rebind(&mut self, visible: Rc<Cell<bool>>) {
        self.visible = visible;
    }
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.button.set_enabled(enabled);
    }
    pub(super) fn configure(&mut self, style: &TextInputStyle) {
        let mut button = super::super::ButtonStyle::from_theme_kind(
            &Theme::default(),
            super::super::ButtonKind::Text,
        );
        let transparent = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        for state in [
            &mut button.normal,
            &mut button.hover,
            &mut button.focus,
            &mut button.pressed,
            &mut button.disabled,
        ] {
            state.background = transparent;
            state.border_color = None;
            state.text_color = style.placeholder_color;
        }
        button.padding = Vec2::ZERO;
        button.min_size = Vec2::ZERO;
        button.font_size = style.font_size;
        button.border_width = 0.0;
        button.shadow = None;
        if self.button.style() != &button {
            self.button
                .set_declarative_style(button, super::super::ButtonSize::Medium);
        }
    }
    pub(super) fn toggle(visible: &Cell<bool>) {
        visible.set(!visible.get());
    }
}
impl Widget for RevealButton {
    fn id(&self) -> WidgetId {
        self.button.id()
    }
    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.button.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.button.layout(origin, size)
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let start = ctx.current_actions().len();
        self.button.handle_event(ctx, event);
        if ctx.current_actions()[start..]
            .iter()
            .any(|action| action.kind == UiActionKind::Activated)
        {
            Self::toggle(&self.visible);
            ctx.request_paint();
        }
    }
    fn render(&self, renderer: &mut Renderer) {
        // 标准 Button 绘制焦点效果；共享显示标志决定眼睛图标。
        self.button.render(renderer);
        let rect = self.bounds();
        let size = self.button.style().font_size;
        renderer.push_clip(rect);
        let icon = crate::IconRef::from_static(if self.visible.get() {
            "cell/actions/visibility"
        } else {
            "cell/actions/hidden"
        });
        let origin = Vec2::new(
            rect.min.x + (rect.width() - size) * 0.5,
            rect.min.y + (rect.height() - size) * 0.5,
        );
        renderer.draw_icon(
            &icon,
            Rect::from_min_max(origin, origin + Vec2::splat(size)),
            self.button.style().normal.text_color,
        );
        renderer.pop_clip();
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.button.invalidation()
    }
    fn mark_clean(&mut self) {
        self.button.mark_clean()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.button.is_focusable() { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            layout_support: self.button.layout_support(),
            enabled: self.button.is_enabled(),
            activation_focus_policy: crate::ActivationFocusPolicy::Preserve,
            needs_frame: self.button.needs_frame(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for RevealButton {
    fn semantics(&self) -> WidgetSemantics {
        let mut semantics = self.button.semantics();
        semantics.label = Some(
            if self.visible.get() {
                "隐藏密码"
            } else {
                "显示密码"
            }
            .into(),
        );
        semantics.selected = Some(self.visible.get());
        semantics
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        let mut semantics = self.button.bounded_semantics(budget)?;
        semantics.label = budget.copy_optional_text(Some(if self.visible.get() {
            "隐藏密码"
        } else {
            "显示密码"
        }))?;
        semantics.selected = Some(self.visible.get());
        Ok(semantics)
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
}

impl crate::widgets::widget::WidgetSurface for RevealButton {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.button.arrange_in_slot(rect)
    }
    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        let rect = self.bounds();
        let size = self.button.style().font_size;
        let origin = Vec2::new(
            rect.min.x + (rect.width() - size) * 0.5,
            rect.min.y + (rect.height() - size) * 0.5,
        );
        collector.request(
            &crate::IconRef::from_static(if self.visible.get() {
                "cell/actions/visibility"
            } else {
                "cell/actions/hidden"
            }),
            Rect::from_min_max(origin, origin + Vec2::splat(size)),
        );
    }
}
