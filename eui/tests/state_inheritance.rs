use std::{any::Any, cell::RefCell, rc::Rc};

use eui::*;
use math::{Rect, Vec2};

const SIZE: Vec2 = Vec2::new(480.0, 240.0);
const INACTIVE: [(WidgetVisibility, bool); 3] = [
    (WidgetVisibility::Hidden, true),
    (WidgetVisibility::Collapsed, true),
    (WidgetVisibility::Visible, false),
];

struct StateContainer {
    panel: Panel,
    visibility: WidgetVisibility,
    enabled: bool,
    events: Rc<RefCell<Vec<UiEventKind>>>,
}

impl StateContainer {
    fn new() -> Self {
        Self {
            panel: Panel::new(),
            visibility: WidgetVisibility::Visible,
            enabled: true,
            events: Rc::default(),
        }
    }
}

impl Widget for StateContainer {
    fn id(&self) -> WidgetId {
        self.panel.id()
    }
    fn preferred_size(&self) -> Vec2 {
        self.panel.preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.panel.layout(origin, size);
    }
    fn bounds(&self) -> Rect {
        self.panel.bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.visibility.is_visible() {
            self.panel.render(renderer);
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.panel.invalidation()
    }
    fn mark_clean(&mut self) {
        self.panel.mark_clean();
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        self.panel.visit_children(f);
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        self.panel.visit_children_mut(f);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            self.events.borrow_mut().push(event.kind.clone());
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            visibility: self.visibility,
            enabled: self.enabled,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
}

#[test]
fn hidden_and_disabled_ancestors_exclude_tab_and_programmatic_focus() {
    for (visibility, enabled) in INACTIVE {
        let mut container = StateContainer::new();
        container.visibility = visibility;
        container.enabled = enabled;
        let child = container.panel.push(TextInput::new());
        let mut root = Panel::new();
        root.push(container);
        let visible = root.push(TextInput::new());
        let mut runtime = UiRuntime::new(UiScene::new(root));
        runtime.focus_next();
        runtime.update(SIZE);
        assert_eq!(runtime.scene().focused_widget(), Some(visible));
        runtime.focus_widget(child);
        runtime.update(SIZE);
        assert_eq!(runtime.scene().focused_widget(), Some(visible));
        assert!(runtime.scene().with_widget(child, |_| ()).is_some());
        let tree = runtime.scene().semantics_tree().unwrap();
        if visibility.is_visible() {
            assert!(!tree.find(child).unwrap().enabled);
        } else {
            assert!(tree.find(child).is_none());
        }
    }
}

fn set_parent(runtime: &mut UiRuntime, parent: WidgetId, state: (WidgetVisibility, bool)) {
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(parent, |widget| {
            let container = widget
                .as_any_mut()
                .downcast_mut::<StateContainer>()
                .unwrap();
            (container.visibility, container.enabled) = state;
        })
        .unwrap();
}

#[test]
fn invalidating_parent_cancels_keyboard_preview_without_confirming_on_late_release() {
    for state in INACTIVE {
        let mut container = StateContainer::new();
        let parent = container.id();
        let mut slider = Slider::new(0., 100.);
        slider.set_value(25.);
        let child = container.panel.push(slider);
        let mut runtime = UiRuntime::new(UiScene::new(container));
        runtime.focus_widget(child);
        runtime.update(SIZE);
        let mut input = input::UiInputCollector::default();
        input.key_input(input::UiInputKey::ArrowRight, true, false);
        let preview = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
        assert!(
            preview
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::ValueChanged)
        );
        set_parent(&mut runtime, parent, state);
        let retired = runtime.update(SIZE);
        assert_eq!(runtime.scene().focused_widget(), None);
        assert_eq!(
            retired
                .actions
                .iter()
                .filter(|a| a.source == child)
                .map(|a| a.kind)
                .collect::<Vec<_>>(),
            [UiActionKind::EditCancelled],
            "{state:?}"
        );
        set_parent(&mut runtime, parent, (WidgetVisibility::Visible, true));
        runtime.focus_widget(child);
        input.key_input(input::UiInputKey::ArrowRight, false, false);
        let late = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
        assert!(!late.actions.iter().any(|a| a.source == child));
        assert_eq!(
            runtime.scene().with_widget(child, |w| w
                .as_any()
                .downcast_ref::<Slider>()
                .unwrap()
                .value()),
            Some(25.)
        );
    }
}

#[test]
fn invalidating_parent_discards_unsubmitted_number_buffer() {
    for state in INACTIVE {
        let mut container = StateContainer::new();
        let parent = container.id();
        let mut number = InputNumber::new();
        number.set_value(25.);
        let child = container.panel.push(number);
        let mut runtime = UiRuntime::new(UiScene::new(container));
        runtime.focus_widget(child);
        runtime.update(SIZE);
        let mut input = input::UiInputCollector::default();
        input.command(input::UiInputCommand::SelectAll);
        input.insert_text("42");
        let preview = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
        assert!(
            preview
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::EditStarted)
        );
        set_parent(&mut runtime, parent, state);
        let retired = runtime.update(SIZE);
        let mut actions = retired.actions.iter().filter(|a| a.source == child);
        let cancel = actions.next().unwrap();
        assert_eq!(cancel.kind, UiActionKind::EditCancelled);
        assert_eq!(cancel.value, UiActionValue::Number(25.));
        assert!(actions.next().is_none());
        set_parent(&mut runtime, parent, (WidgetVisibility::Visible, true));
        runtime.focus_widget(child);
        runtime.update(SIZE);
        input.command(input::UiInputCommand::SelectAll);
        runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
        let (_, snapshot) = runtime.scene().clipboard_offer().unwrap();
        assert_eq!(snapshot.selected_text.unwrap().parse::<f64>(), Ok(25.));
    }
}

#[test]
fn submit_on_blur_distinguishes_user_navigation_from_parent_invalidation() {
    for state in INACTIVE.into_iter().map(Some).chain([None]) {
        let mut container = StateContainer::new();
        let parent = container.id();
        let mut field = TextInput::new();
        field.set_submit_on_blur(true);
        let child = container.panel.push(field);
        let next = container.panel.push(TextInput::new());
        let mut runtime = UiRuntime::new(UiScene::new(container));
        runtime.focus_widget(child);
        runtime.update(SIZE);
        if let Some(state) = state {
            set_parent(&mut runtime, parent, state);
        } else {
            runtime.focus_widget(next);
        }
        let frame = runtime.update(SIZE);
        assert_eq!(
            frame
                .actions
                .iter()
                .any(|a| a.source == child && a.kind == UiActionKind::Submitted),
            state.is_none(),
            "{state:?}"
        );
    }
}

#[test]
fn removing_a_captured_child_does_not_transfer_its_release_to_a_replacement() {
    let mut container = StateContainer::new();
    let parent = container.id();
    let child = container.panel.push(Button::new("old"));
    let mut runtime = UiRuntime::new(UiScene::new(container));
    runtime.update(SIZE);
    let bounds = runtime.scene().with_widget(child, |w| w.bounds()).unwrap();
    runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
    runtime.pointer_pressed();
    let down = runtime.update(SIZE);
    assert!(
        down.actions
            .iter()
            .any(|a| a.source == child && a.kind == UiActionKind::Pressed)
    );
    let replacement = runtime
        .scene_mut()
        .with_widget_mut(parent, |widget| {
            let panel = &mut widget
                .as_any_mut()
                .downcast_mut::<StateContainer>()
                .unwrap()
                .panel;
            panel.clear();
            panel.push(Button::new("new"))
        })
        .unwrap();
    runtime.pointer_released();
    let release = runtime.update(SIZE);
    assert_ne!(runtime.scene().focused_widget(), Some(child));
    assert!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(child)
            .is_none()
    );
    assert!(
        !release
            .actions
            .iter()
            .any(|a| a.source == child || a.source == replacement)
    );
    runtime.pointer_pressed();
    runtime.update(SIZE);
    runtime.pointer_released();
    let click = runtime.update(SIZE);
    assert!(
        click
            .actions
            .iter()
            .any(|a| a.source == replacement && a.kind == UiActionKind::Activated)
    );
}

#[test]
fn state_change_through_preserving_structure_cancels_capture_and_focus() {
    let mut container = StateContainer::new();
    let child = container.panel.push(TextInput::new());
    let parent = container.id();
    let events = container.events.clone();
    let mut runtime = UiRuntime::new(UiScene::new(container));
    runtime.focus_widget(child);
    runtime.update(SIZE);
    runtime.pointer_moved(Vec2::new(22.0, 22.0));
    runtime.pointer_pressed();
    runtime.update(SIZE);
    events.borrow_mut().clear();
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(parent, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<StateContainer>()
                .unwrap()
                .enabled = false;
        });
    runtime.update(SIZE);
    assert_eq!(runtime.scene().focused_widget(), None);
    let events = events.borrow();
    assert!(
        events.iter().any(
            |kind| matches!(kind, UiEventKind::Pointer(p) if p.kind == PointerEventKind::Cancel)
        )
    );
    assert!(
        events
            .iter()
            .any(|kind| matches!(kind, UiEventKind::Focus(f) if f.kind == UiFocusEventKind::Out))
    );
    assert!(
        !runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(child)
            .unwrap()
            .enabled
    );
}

#[test]
fn hiding_an_ancestor_removes_its_modal_from_the_global_stack() {
    let mut container = StateContainer::new();
    container.visibility = WidgetVisibility::Hidden;
    let mut modal = Modal::new(Box::new(Label::new("Hidden dialog")));
    modal.set_visible(true);
    container.panel.push(modal);
    let mut runtime = UiRuntime::new(UiScene::new(container));
    runtime.update(SIZE);
    assert!(runtime.scene().overlay_manager().entries().is_empty());
}
