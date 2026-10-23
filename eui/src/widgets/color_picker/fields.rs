//! Thin composite adapter: editing, stepping, formatting and clipboard remain owned
//! by the standard input widgets. Only their edit receipts are translated by the picker.
use super::super::{InputNumber, InputNumberStyle};
use super::*;
use crate::widgets::widget::EventContext;

#[derive(Clone, Debug)]
enum FieldControl {
    Text(TextInput),
    Number(InputNumber),
}

#[derive(Clone, Debug)]
pub(super) struct ColorField {
    control: FieldControl,
    receipts: Vec<UiAction>,
}

impl ColorField {
    pub(super) fn text_input() -> Self {
        let mut input = TextInput::new();
        input.set_submit_on_blur(true);
        let mut field = Self {
            control: FieldControl::Text(input),
            receipts: Vec::new(),
        };
        field.apply_theme(&Theme::default());
        field
    }
    pub(super) fn number(index: usize) -> Self {
        let mut input = InputNumber::new();
        input.set_step(1.);
        input.set_bounds(Some(0.), Some(if index == 4 { 360. } else { 100. }));
        input.set_format(if index >= 4 { "#.##" } else { "#" });
        let mut field = Self {
            control: FieldControl::Number(input),
            receipts: Vec::new(),
        };
        field.apply_theme(&Theme::default());
        field
    }
    fn inner(&self) -> &dyn Widget {
        match &self.control {
            FieldControl::Text(v) => v,
            FieldControl::Number(v) => v,
        }
    }
    fn inner_mut(&mut self) -> &mut dyn Widget {
        match &mut self.control {
            FieldControl::Text(v) => v,
            FieldControl::Number(v) => v,
        }
    }
    pub(super) fn numeric_value(&self) -> Option<f64> {
        match &self.control {
            FieldControl::Number(v) => Some(v.value()),
            _ => None,
        }
    }
    pub(super) fn set_suffix(&mut self, suffix: &str) {
        if let FieldControl::Number(input) = &mut self.control {
            input.set_suffix(suffix);
        }
    }
    pub(super) fn set_number(&mut self, value: f64, max: f64) {
        if let FieldControl::Number(v) = &mut self.control {
            v.set_bounds(Some(0.), Some(max));
            v.set_value(value);
        }
    }
    pub(super) fn text(&self) -> &str {
        match &self.control {
            FieldControl::Text(v) => v.text(),
            _ => "",
        }
    }
    pub(super) fn set_text_silent(&mut self, text: &str) {
        if let FieldControl::Text(v) = &mut self.control {
            v.set_text_silent(text);
        }
    }
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        match &mut self.control {
            FieldControl::Text(v) => v.set_enabled(enabled),
            FieldControl::Number(v) => v.set_enabled(enabled),
        }
    }
    pub(super) fn set_error(&mut self, error: &str) {
        match &mut self.control {
            FieldControl::Text(v) => v.set_error(error),
            FieldControl::Number(v) => v.set_error(error),
        }
    }
    pub(super) fn clear_error(&mut self) {
        match &mut self.control {
            FieldControl::Text(v) => v.clear_error(),
            FieldControl::Number(v) => v.clear_error(),
        }
    }
    pub(super) fn take_receipts(&mut self) -> Vec<UiAction> {
        std::mem::take(&mut self.receipts)
    }

    pub(super) fn readable_width(&self, sample: &str, minimum: f32) -> f32 {
        let (font_size, padding, chrome) = match &self.control {
            FieldControl::Text(input) => (input.style().font_size, input.style().padding.x, 0.),
            FieldControl::Number(input) => (
                input.style().font_size,
                input.style().padding.x,
                input.style().spinner_width,
            ),
        };
        // Retain a raster overhang margin in addition to the measured advance.
        // The minimum protects compact fields before a host font scope is installed.
        (estimate_text_size(sample, font_size).x + padding * 2. + chrome + 2.)
            .ceil()
            .max(minimum)
    }
}

impl Widget for ColorField {
    fn type_name(&self) -> &'static str {
        self.inner().type_name()
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        self.inner().bounded_semantics_child_count()
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.inner().bounded_semantics_child(index)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.inner_mut().bounded_semantics_child_mut(index)
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.inner().visit_children(visitor)
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.inner_mut().visit_children_mut(visitor)
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.inner().visit_all_children(visitor)
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.inner_mut().visit_all_children_mut(visitor)
    }
    fn id(&self) -> WidgetId {
        self.inner().id()
    }
    fn preferred_size(&self) -> Vec2 {
        self.inner().preferred_size()
    }
    fn layout_support(&self) -> crate::layout::LayoutSupport {
        self.inner().layout_support()
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.inner_mut().arrange_in_slot(rect);
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.inner_mut().layout(origin, size);
    }
    fn bounds(&self) -> Rect {
        self.inner().bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        self.inner().render(renderer);
    }
    fn is_dirty(&self) -> bool {
        self.inner().is_dirty()
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.inner().invalidation()
    }
    fn mark_clean(&mut self) {
        self.inner_mut().mark_clean();
    }
    fn is_focusable(&self) -> bool {
        self.inner().is_focusable()
    }
    fn is_enabled(&self) -> bool {
        self.inner().is_enabled()
    }
    fn semantics(&self) -> WidgetSemantics {
        self.inner().semantics()
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        self.inner().bounded_semantics(budget)
    }
    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.inner().ime_cursor_rect()
    }
    fn needs_frame(&self) -> bool {
        self.inner().needs_frame()
    }
    fn update_frame(&mut self, dt: f32, motion: MotionTheme) -> WidgetUpdate {
        self.inner_mut().update_frame(dt, motion)
    }
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        self.inner().clipboard_snapshot()
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        let mut update = self.inner_mut().apply_clipboard_edit(edit)?;
        self.receipts.append(&mut update.actions);
        Some(update)
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let mut update = self.inner_mut().perform_semantics_action(target, action)?;
        self.receipts.append(&mut update.actions);
        Some(update)
    }
    fn retire_text_edit_session(&mut self, suppress: bool) {
        self.receipts.clear();
        match &mut self.control {
            FieldControl::Text(v) => v.retire_text_edit_session(suppress),
            FieldControl::Number(v) => v.cancel_edit(),
        }
    }
    fn apply_theme(&mut self, theme: &Theme) {
        match &mut self.control {
            FieldControl::Text(v) => {
                let mut style = super::super::TextInputStyle::from_theme(theme);
                style.font_size = 12.;
                style.padding = Vec2::new(3., 2.);
                style.min_size = Vec2::new(0., 24.);
                style.corner_radii = CornerRadii::same(4.);
                *v.style_mut() = style;
            }
            FieldControl::Number(v) => {
                let mut style = InputNumberStyle::from_theme(theme);
                style.size.y = 24.;
                style.padding = Vec2::new(3., 2.);
                style.font_size = 12.;
                style.spinner_width = 10.;
                style.corner_radii = CornerRadii::same(4.);
                *v.style_mut() = style;
            }
        }
    }
    // Expose the standard control to introspection, keeping its stable identity.
    fn as_any(&self) -> &dyn std::any::Any {
        self.inner().as_any()
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self.inner_mut().as_any_mut()
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &crate::UiEvent) {
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        self.receipts.clear();
        let start = ctx.current_actions().len();
        self.inner_mut().handle_event(ctx, event);
        self.receipts
            .extend_from_slice(&ctx.current_actions()[start..]);
    }
}
