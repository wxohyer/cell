//! 内联浮层触发器保留真实子节点路由，不暴露已裁剪输入。
use super::*;
use crate::widgets::widget::WidgetSurface;
use crate::widgets::{ScrollView, UiActionKind, overlay::OverlayDescriptor};
use crate::{Button, TextInput};
use std::{any::Any, cell::Cell, rc::Rc};
use uuid::Uuid;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w, y + h))
}

struct TriggerOwner {
    id: WidgetId,
    bounds: Rect,
    children: Vec<WidgetRef>,
    popup: Option<Rect>,
    trigger: Option<Rect>,
    clip: Option<Rect>,
    translation: Vec2,
    dismissals: Rc<Cell<usize>>,
}
impl TriggerOwner {
    fn new(bounds: Rect) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds,
            children: Vec::new(),
            popup: None,
            trigger: None,
            clip: None,
            translation: Vec2::ZERO,
            dismissals: Rc::new(Cell::new(0)),
        }
    }
}
impl Widget for TriggerOwner {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.bounds.size()
    }
    fn layout(&mut self, _origin: Vec2, _max_size: Vec2) {}
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        for child in &self.children {
            renderer.render_widget(child.as_ref());
        }
    }
    fn mark_clean(&mut self) {
        for child in &mut self.children {
            child.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in &self.children {
            visitor(child.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            visitor(child.as_mut());
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if true {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for TriggerOwner {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.popup
            .map(|bounds| OverlayDescriptor::popup(OverlayKind::CustomPopup, bounds))
    }
    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        self.trigger
    }
    fn dismiss_overlay(&mut self, _reason: OverlayDismissReason) -> Option<WidgetUpdate> {
        self.popup.take()?;
        self.dismissals.set(self.dismissals.get() + 1);
        Some(WidgetUpdate::default())
    }
}

impl crate::widgets::widget::WidgetSurface for TriggerOwner {
    fn children_translation(&self) -> Vec2 {
        self.translation
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        self.clip
    }
}

fn owner() -> (TriggerOwner, WidgetId, WidgetId) {
    let mut owner = TriggerOwner::new(rect(0.0, 0.0, 300.0, 240.0));
    let field = rect(20.0, 10.0, 140.0, 32.0);
    let mut input = TextInput::new();
    input.set_text("12:34:56");
    input.arrange(field);
    let input_id = input.id();
    let mut option = Button::new("Pick");
    option.arrange(rect(20.0, 80.0, 120.0, 32.0));
    let option_id = option.id();
    owner.trigger = Some(input.bounds());
    owner.popup = Some(rect(20.0, 60.0, 140.0, 100.0));
    owner.children = vec![Box::new(input), Box::new(option)];
    (owner, input_id, option_id)
}
fn pointer(scene: &mut UiScene, point: Vec2, down: bool) -> UiFrame {
    scene.update(
        Vec2::new(300.0, 240.0),
        UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: down,
                released: !down,
            }),
            pointer_pressed: down,
            ..Default::default()
        },
    )
}

#[test]
fn overlay_trigger_routes_real_text_input_and_keeps_clipboard_and_caret() {
    let (owner, input, _) = owner();
    let dismissals = owner.dismissals.clone();
    let mut scene = UiScene::new(owner);
    scene.update(Vec2::new(300.0, 240.0), UiInput::default());
    assert_eq!(scene.hit_test_widget(Vec2::new(40.0, 24.0)), Some(input));
    let down = pointer(&mut scene, Vec2::new(40.0, 24.0), true);
    assert!(down.ui_events.iter().any(|record| record.widget == input && record.phase == UiEventPhase::Target
        && matches!(&record.event.kind, UiEventKind::Pointer(p) if p.kind == PointerEventKind::Down)));
    pointer(&mut scene, Vec2::new(40.0, 24.0), false);
    assert_eq!(dismissals.get(), 0);
    assert_eq!(scene.focused_widget(), Some(input));
    let edited = scene.update(
        Vec2::new(300.0, 240.0),
        UiInput {
            text_edit: Some(TextEditState {
                select_all: true,
                paste: Some("09:08:07".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    assert_eq!(
        scene
            .widget(input)
            .unwrap()
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .text(),
        "09:08:07"
    );
    assert!(edited.ime_position.is_some());
    assert_eq!(dismissals.get(), 0);
}

#[test]
fn overlay_trigger_popup_selection_routes_its_real_button() {
    let (owner, _, option) = owner();
    let dismissals = owner.dismissals.clone();
    let mut scene = UiScene::new(owner);
    scene.update(Vec2::new(300.0, 240.0), UiInput::default());
    pointer(&mut scene, Vec2::new(50.0, 92.0), true);
    let up = pointer(&mut scene, Vec2::new(50.0, 92.0), false);
    assert!(
        up.actions
            .iter()
            .any(|action| action.source == option && action.kind == UiActionKind::Activated)
    );
    assert_eq!(dismissals.get(), 0);
}

#[test]
fn overlay_trigger_gap_dismisses_and_blocks_underlying_button() {
    let (owner, _, _) = owner();
    let owner_id = owner.id;
    let dismissals = owner.dismissals.clone();
    let mut under = Button::new("Under");
    under.arrange(rect(20.0, 43.0, 100.0, 16.0));
    let under_id = under.id();
    let mut root = TriggerOwner::new(rect(0.0, 0.0, 300.0, 240.0));
    root.children = vec![Box::new(under), Box::new(owner)];
    let mut scene = UiScene::new(root);
    scene.update(Vec2::new(300.0, 240.0), UiInput::default());
    let down = pointer(&mut scene, Vec2::new(40.0, 50.0), true);
    assert_eq!(dismissals.get(), 1);
    assert!(
        down.ui_events
            .iter()
            .any(|e| e.widget == owner_id && e.phase == UiEventPhase::Target)
    );
    assert!(!down.ui_events.iter().any(|e| e.widget == under_id));
    let up = pointer(&mut scene, Vec2::new(40.0, 50.0), false);
    assert!(
        !up.actions
            .iter()
            .any(|a| a.source == under_id && a.kind == UiActionKind::Activated)
    );
}

#[test]
fn overlay_trigger_nested_translations_and_clips_limit_exception_and_child_fallback() {
    let (mut owner, input, _) = owner();
    owner.trigger = Some(rect(20.0, 10.0, 140.0, 32.0));
    let owner_id = owner.id;
    let mut inner = TriggerOwner::new(rect(0.0, 0.0, 300.0, 240.0));
    inner.translation = Vec2::new(-10.0, 5.0);
    inner.clip = Some(rect(40.0, 0.0, 60.0, 200.0));
    inner.children.push(Box::new(owner));
    let mut root = TriggerOwner::new(rect(0.0, 0.0, 300.0, 240.0));
    root.translation = Vec2::new(3.0, 4.0);
    root.clip = Some(rect(0.0, 20.0, 80.0, 100.0));
    root.children.push(Box::new(inner));
    let manager = collect_overlay_manager(&root);
    let entry = manager
        .entries()
        .iter()
        .find(|e| e.owner == owner_id)
        .unwrap();
    assert_eq!(entry.trigger_bounds, Some(rect(43.0, 20.0, 37.0, 31.0)));
    assert!(
        manager
            .topmost_outside_pointer_dismissible(Vec2::new(50.0, 25.0))
            .is_none()
    );
    assert!(
        manager
            .topmost_outside_pointer_dismissible(Vec2::new(25.0, 25.0))
            .is_some()
    );
    let index = WidgetTreeIndex::build(&root);
    assert_eq!(
        blocking_overlay_path_from_manager(&root, &index, &manager, Vec2::new(50.0, 25.0))
            .unwrap()
            .last(),
        Some(&input)
    );
    assert_eq!(
        blocking_overlay_path_from_manager(&root, &index, &manager, Vec2::new(25.0, 25.0))
            .unwrap()
            .last(),
        Some(&owner_id)
    );
}

#[test]
fn overlay_trigger_scrollview_hidden_field_does_not_exempt_or_route_to_input() {
    let (mut owner, input, _) = owner();
    owner.bounds = rect(0.0, 0.0, 600.0, 600.0);
    let owner_id = owner.id;
    let mut scroll = ScrollView::with_content(Box::new(owner));
    scroll.set_padding(Vec2::ZERO);
    let scroll_id = scroll.id();
    let mut scene = UiScene::new(scroll);
    let size = Vec2::new(300.0, 240.0);
    scene.update(size, UiInput::default());
    scene.with_widget_mut(scroll_id, |w| {
        w.as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap()
            .set_scroll_offset(Vec2::new(0.0, 30.0))
    });
    scene.update(size, UiInput::default());
    let entry = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|e| e.owner == owner_id)
        .unwrap();
    assert_eq!(entry.trigger_bounds.unwrap().min.y, 0.0);
    let hidden = Vec2::new(40.0, -5.0);
    assert!(
        scene
            .overlay_manager()
            .topmost_outside_pointer_dismissible(hidden)
            .is_some()
    );
    let path = blocking_overlay_path_from_manager(
        scene.root(),
        &scene.widget_index,
        scene.overlay_manager(),
        hidden,
    )
    .unwrap();
    assert_eq!(path.last(), Some(&owner_id));
    assert!(!path.contains(&input));
    let visible = Vec2::new(40.0, 5.0);
    assert!(
        scene
            .overlay_manager()
            .topmost_outside_pointer_dismissible(visible)
            .is_none()
    );
    assert_eq!(scene.hit_test_widget(visible), Some(input));
}
