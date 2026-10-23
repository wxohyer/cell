//! A retained standard button owns pointer, keyboard and accessibility activation.
//! The shared cell is the sole presentation flag; the input alone owns the text.
use super::*;
use std::rc::Rc;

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
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.button.arrange_in_slot(rect)
    }
    fn layout_support(&self) -> crate::layout::LayoutSupport {
        self.button.layout_support()
    }
    fn is_focusable(&self) -> bool {
        self.button.is_focusable()
    }
    fn is_enabled(&self) -> bool {
        self.button.is_enabled()
    }
    fn activation_focus_policy(&self) -> crate::ActivationFocusPolicy {
        crate::ActivationFocusPolicy::Preserve
    }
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
    fn update_frame(&mut self, delta: f32, theme: MotionTheme) -> WidgetUpdate {
        self.button.update_frame(delta, theme)
    }
    fn render(&self, renderer: &mut Renderer) {
        // Standard Button paints its focus treatment; the shared flag selects the eye.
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
    fn is_dirty(&self) -> bool {
        self.button.is_dirty()
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.button.invalidation()
    }
    fn mark_clean(&mut self) {
        self.button.mark_clean()
    }
    fn needs_frame(&self) -> bool {
        self.button.needs_frame()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
