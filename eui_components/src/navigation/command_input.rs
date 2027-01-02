//! Command-oriented behavior layered on top of EUI AutoComplete.

use eui::{
    AutoComplete, AutoCompleteOption, AutoCompleteStyle, EventContext, LayoutConstraints,
    OverlayDescriptor, OverlayDismissReason, Renderer, Theme, UiActionKind, UiActionValue, UiEvent,
    UiEventKind, UiEventPhase, UiFocusNavigation, UiKey, UiSelectionKey, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Rect, Vec2};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandSuggestion {
    pub value: String,
    pub label: String,
    pub secondary: Option<String>,
    pub disabled: bool,
}

impl CommandSuggestion {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            secondary: None,
            disabled: false,
        }
    }

    pub fn from_value(value: impl Into<String>) -> Self {
        let value = value.into();
        Self::new(value.clone(), value)
    }

    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<CommandSuggestion> for AutoCompleteOption {
    fn from(suggestion: CommandSuggestion) -> Self {
        let mut option = AutoCompleteOption::new(suggestion.value, suggestion.label)
            .with_disabled(suggestion.disabled);
        if let Some(secondary) = suggestion.secondary {
            option = option.with_secondary(secondary);
        }
        option
    }
}

pub struct CommandInput {
    auto_complete: AutoComplete,
    history: Vec<String>,
    history_cursor: Option<usize>,
    history_draft: Option<String>,
    history_limit: usize,
}

impl Default for CommandInput {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandInput {
    pub fn new() -> Self {
        let mut auto_complete = AutoComplete::new();
        auto_complete.set_select_on_enter(false);
        Self {
            auto_complete,
            history: Vec::new(),
            history_cursor: None,
            history_draft: None,
            history_limit: 100,
        }
    }

    pub fn with_style(style: AutoCompleteStyle) -> Self {
        let mut input = Self::new();
        input.auto_complete = AutoComplete::with_style(style);
        input.auto_complete.set_select_on_enter(false);
        input
    }

    pub fn text(&self) -> &str {
        self.auto_complete.text()
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.auto_complete.set_text(text);
        self.history_cursor = None;
        self.history_draft = None;
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.auto_complete.set_placeholder(placeholder);
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        self.auto_complete.set_error(message);
    }

    pub fn clear_error(&mut self) {
        self.auto_complete.clear_error();
    }

    pub fn set_suggestions(&mut self, suggestions: Vec<CommandSuggestion>) {
        self.auto_complete
            .set_options(suggestions.into_iter().map(Into::into).collect());
    }

    pub fn suggestions(&self) -> &[AutoCompleteOption] {
        self.auto_complete.options()
    }

    pub fn accept_completion(&mut self) -> Option<String> {
        self.auto_complete.accept_highlighted()?;
        self.history_cursor = None;
        self.history_draft = None;
        Some(self.auto_complete.text().to_owned())
    }

    pub fn push_history(&mut self, command: impl Into<String>) {
        let command = command.into();
        if command.trim().is_empty() || self.history.last() == Some(&command) {
            self.history_cursor = None;
            self.history_draft = None;
            return;
        }
        self.history.push(command);
        if self.history.len() > self.history_limit {
            let remove = self.history.len() - self.history_limit;
            self.history.drain(..remove);
        }
        self.history_cursor = None;
        self.history_draft = None;
    }

    pub fn set_history(&mut self, history: impl IntoIterator<Item = String>) {
        self.history = history.into_iter().collect();
        if self.history.len() > self.history_limit {
            let remove = self.history.len() - self.history_limit;
            self.history.drain(..remove);
        }
        self.history_cursor = None;
        self.history_draft = None;
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn set_history_limit(&mut self, limit: usize) {
        self.history_limit = limit.max(1);
        if self.history.len() > self.history_limit {
            let remove = self.history.len() - self.history_limit;
            self.history.drain(..remove);
            if let Some(cursor) = self.history_cursor {
                let cursor = cursor.saturating_sub(remove);
                self.history_cursor = Some(cursor);
                self.auto_complete.set_text(self.history[cursor].clone());
            }
        }
    }

    pub fn auto_complete(&self) -> &AutoComplete {
        &self.auto_complete
    }

    pub fn auto_complete_mut(&mut self) -> &mut AutoComplete {
        &mut self.auto_complete
    }

    fn move_history(&mut self, delta: isize) -> bool {
        if self.history.is_empty() || self.auto_complete.is_open() {
            return false;
        }
        if self.history_cursor.is_none() {
            if delta >= 0 {
                return false;
            }
            self.history_draft = Some(self.text().to_owned());
        }
        let current = self.history_cursor.unwrap_or(self.history.len());
        let next = if delta < 0 {
            current.saturating_sub(1)
        } else {
            (current + 1).min(self.history.len())
        };
        if next == self.history.len() {
            self.history_cursor = None;
            self.auto_complete
                .set_text(self.history_draft.take().unwrap_or_default());
        } else {
            self.history_cursor = Some(next);
            self.auto_complete.set_text(self.history[next].clone());
        }
        self.auto_complete.set_options(Vec::new());
        true
    }
}

impl Widget for CommandInput {

    fn id(&self) -> WidgetId {
        self.auto_complete.id()
    }

    fn preferred_size(&self) -> Vec2 {
        self.auto_complete.preferred_size()
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.auto_complete.measure(constraints)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.auto_complete.layout(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.auto_complete.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        self.auto_complete.render(renderer);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.auto_complete.invalidation()
    }

    fn mark_clean(&mut self) {
        self.auto_complete.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.auto_complete.visit_children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.auto_complete.visit_children_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.auto_complete.apply_theme(theme);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.auto_complete.handle_event(ctx, event);
        if ctx.is_propagation_stopped()
            || ctx.current_target() != self.id()
            || ctx.phase() != UiEventPhase::Bubble
        {
            return;
        }
        match &event.kind {
            UiEventKind::FocusNavigation(UiFocusNavigation::Next)
                if self.auto_complete.is_open() =>
            {
                let index = self.auto_complete.highlighted();
                if let (Some(index), Some(value)) = (index, self.accept_completion()) {
                    ctx.emit_action_value(
                        UiActionKind::SelectionChanged,
                        UiActionValue::Selection {
                            index,
                            key: Some(UiSelectionKey::Text(value)),
                        },
                    );
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Zoom { .. }
            | UiEventKind::TouchpadScroll { .. }
            | UiEventKind::Keypad { .. }
            | UiEventKind::KeyState { .. }
            | UiEventKind::Modifiers(_)
            | UiEventKind::Frame { .. } => {}
            UiEventKind::Text(_) | UiEventKind::Ime(_) => {
                self.history_cursor = None;
                self.history_draft = None;
            }
            UiEventKind::Key(key) => match key.key {
                UiKey::ArrowUp => {
                    if self.move_history(-1) {
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
                UiKey::ArrowDown => {
                    if self.move_history(1) {
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
                UiKey::Enter => {
                    let command = self.text().trim().to_owned();
                    if !command.is_empty() {
                        self.push_history(command);
                    }
                }
                UiKey::Escape
                | UiKey::Space
                | UiKey::Backspace
                | UiKey::Delete
                | UiKey::ArrowLeft
                | UiKey::ArrowRight
                | UiKey::Home
                | UiKey::End
                | UiKey::PageUp
                | UiKey::PageDown => {}
            },
            UiEventKind::Pointer(_)
            | UiEventKind::Wheel(_)
            | UiEventKind::Focus(_)
            | UiEventKind::Command(_)
            | UiEventKind::FocusNavigation(_) => {}
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn eui::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn eui::ClipboardWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for CommandInput {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.auto_complete.overlay_descriptor()
    }

    fn dismiss_overlay(&mut self, reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        self.auto_complete.dismiss_overlay(reason)
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.auto_complete.prepare_overlay(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.auto_complete.render_overlay(renderer);
    }
}

impl eui::ClipboardWidget for CommandInput {
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        let output = self.auto_complete.descendant_clipboard_edited(source);
        if !output.actions.is_empty() {
            self.history_cursor = None;
            self.history_draft = None;
        }
        output
    }
}

impl eui::BoundedSemanticsWidget for CommandInput {

    fn semantics(&self) -> WidgetSemantics {
        self.auto_complete.semantics()
    }
}

impl eui::WidgetSurface for CommandInput {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        (&self.auto_complete as &dyn Widget).visit_all_children(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        (&mut self.auto_complete as &mut dyn Widget).visit_all_children_mut(visitor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_regression_shrinking_history_during_navigation_keeps_cursor_valid_and_restores_draft()
    {
        let mut input = CommandInput::new();
        input.set_history((0..5).map(|index| format!("command {index}")));
        input.set_text("draft 未提交");
        assert!(input.move_history(-1));
        assert_eq!(input.text(), "command 4");
        input.set_history_limit(1);
        assert!(input.move_history(-1));
        assert_eq!(input.text(), "command 4");
        assert!(input.move_history(1));
        assert_eq!(input.text(), "draft 未提交");
        assert!(input.move_history(-1));
        input.set_text("edited draft");
        assert!(input.move_history(-1));
        assert!(input.move_history(1));
        assert_eq!(input.text(), "edited draft");
        assert!(!input.move_history(1));
        assert_eq!(input.text(), "edited draft");

        input.set_history_limit(5);
        input.set_history((0..5).map(|index| format!("command {index}")));
        for _ in 0..5 {
            assert!(input.move_history(-1));
        }
        assert_eq!(input.text(), "command 0");
        input.set_history_limit(2);
        assert_eq!(input.text(), "command 3");
        assert!(input.move_history(-1));
        assert_eq!(input.text(), "command 3");
        assert!(input.move_history(1));
        assert_eq!(input.text(), "command 4");
        assert!(input.move_history(1));
        assert_eq!(input.text(), "edited draft");
    }

    #[test]
    fn audit_regression_history_limit_change_preserves_real_keyboard_route_and_draft() {
        let mut input = CommandInput::new();
        input.set_history((0..5).map(|index| format!("command {index}")));
        input.set_text("draft 未提交");
        let id = input.id();
        let editor = input.auto_complete().input_id();
        let mut scene = eui::UiScene::new(input);
        let size = Vec2::new(500., 160.);
        scene.update(size, eui::UiInput::default());
        scene.request_focus(editor);
        scene.update(size, eui::UiInput::default());
        let key = |scene: &mut eui::UiScene, key| {
            scene.update_with_event(
                size,
                eui::UiInput::default(),
                UiEventKind::Key(eui::UiKeyEvent {
                    key,
                    repeat_count: 1,
                    modifiers: Default::default(),
                }),
            );
        };
        key(&mut scene, UiKey::ArrowUp);
        scene
            .with_widget_mut_preserving_structure(id, |widget| {
                let input = widget.as_any_mut().downcast_mut::<CommandInput>().unwrap();
                assert_eq!(input.text(), "command 4");
                input.set_history_limit(1);
            })
            .unwrap();
        key(&mut scene, UiKey::ArrowUp);
        key(&mut scene, UiKey::ArrowDown);
        scene
            .with_widget(id, |widget| {
                let input = widget.as_any().downcast_ref::<CommandInput>().unwrap();
                assert_eq!(input.text(), "draft 未提交");
                assert_eq!(input.auto_complete().input_id(), editor);
            })
            .unwrap();
        assert_eq!(scene.duplicate_widget_ids().count(), 0);
    }

    #[test]
    fn scene_sees_one_wrapper_identity_and_routes_one_submission() {
        let mut input = CommandInput::new();
        input.set_text("render.fov");
        let id = input.id();
        let editor_id = input.auto_complete().input_id();
        let mut runtime = eui::UiRuntime::new(eui::UiScene::new(input));
        assert_eq!(runtime.scene().duplicate_widget_ids().count(), 0);
        assert!(
            runtime
                .scene()
                .with_widget(id, |w| w.as_any().is::<CommandInput>())
                .unwrap()
        );
        runtime.focus_widget(editor_id);
        runtime.update(Vec2::new(500.0, 200.0));
        runtime.submit_text();
        let frame = runtime.update(Vec2::new(500.0, 200.0));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == id && action.kind == eui::UiActionKind::Submitted)
                .count(),
            1
        );
        assert_eq!(
            runtime
                .scene()
                .with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<CommandInput>()
                    .unwrap()
                    .history()
                    .to_vec())
                .unwrap(),
            vec!["render.fov"]
        );
    }

    #[test]
    fn tab_style_accept_completion_keeps_input_focused_contract() {
        let mut input = CommandInput::new();
        input.set_suggestions(vec![CommandSuggestion::new("render.fov", "render.fov")]);
        input.auto_complete_mut().set_open(true);
        assert_eq!(input.accept_completion().as_deref(), Some("render.fov"));
        assert_eq!(input.text(), "render.fov");
        assert!(!input.auto_complete().is_open());
    }

    #[test]
    fn history_is_bounded_and_deduplicates_adjacent_commands() {
        let mut input = CommandInput::new();
        input.set_history_limit(2);
        input.push_history("a");
        input.push_history("a");
        input.push_history("b");
        input.push_history("c");
        assert_eq!(input.history(), &["b".to_owned(), "c".to_owned()]);
    }
}
