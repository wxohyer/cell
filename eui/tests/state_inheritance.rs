use std::{any::Any, cell::RefCell, rc::Rc};

use eui::*;
use math::{Rect, Vec2};

const SIZE: Vec2 = Vec2::new(480.0, 240.0);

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
    for (visibility, enabled) in [
        (WidgetVisibility::Hidden, true),
        (WidgetVisibility::Collapsed, true),
        (WidgetVisibility::Visible, false),
    ] {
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
