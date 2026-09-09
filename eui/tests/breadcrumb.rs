use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(360.0, 40.0);
fn item(key: &str, label: &str) -> BreadcrumbItem {
    BreadcrumbItem::new(UiSelectionKey::Text(key.into()), label)
}
fn setup(items: Vec<BreadcrumbItem>) -> (UiRuntime, WidgetId) {
    let breadcrumb = Breadcrumb::new(items);
    let id = breadcrumb.id();
    let mut parent = HBox::new();
    parent.push(breadcrumb);
    let mut runtime = UiRuntime::new(UiScene::new(parent));
    runtime.update(SIZE);
    (runtime, id)
}
fn bounds(runtime: &UiRuntime, id: WidgetId, index: usize) -> math::Rect {
    runtime
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Breadcrumb>()
                .unwrap()
                .item_bounds(index)
                .unwrap()
        })
        .unwrap()
}
fn edit(runtime: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut Breadcrumb)) {
    runtime.scene_mut().with_widget_mut(id, |widget| {
        f(widget.as_any_mut().downcast_mut::<Breadcrumb>().unwrap())
    });
}
fn assert_activation(frame: UiFrame, id: WidgetId, index: usize, key: &str) {
    assert_eq!(
        frame.actions,
        vec![
            UiAction::new(id, UiActionKind::Activated).with_value(UiActionValue::Selection {
                index,
                key: Some(UiSelectionKey::Text(key.into()))
            })
        ]
    );
}
fn click(runtime: &mut UiRuntime, point: Vec2) -> UiFrame {
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime.update(SIZE)
}

#[test]
fn pointer_routes_through_a_parent_and_reports_stable_key_once() {
    let (mut runtime, id) = setup(vec![item("root", "Root"), item("folder", "Folder")]);
    let point = bounds(&runtime, id, 1).min + Vec2::new(5.0, 5.0);
    assert_activation(click(&mut runtime, point), id, 1, "folder");
    assert!(runtime.update(SIZE).actions.is_empty());
    // A separator is not a navigation target.
    let gap = bounds(&runtime, id, 0).max + Vec2::new(4.0, -5.0);
    assert!(click(&mut runtime, gap).actions.is_empty());
}

#[test]
fn equal_items_keep_a_press_but_replaced_path_cannot_activate_the_new_target() {
    let items = vec![item("root", "Root"), item("old", "Folder")];
    let (mut runtime, id) = setup(items.clone());
    let point = bounds(&runtime, id, 1).min + Vec2::new(5.0, 5.0);
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    edit(&mut runtime, id, |crumb| crumb.set_items(items));
    runtime.pointer_released();
    assert_activation(runtime.update(SIZE), id, 1, "old");
    runtime.pointer_pressed();
    runtime.update(SIZE);
    edit(&mut runtime, id, |crumb| {
        crumb.set_items(vec![item("root", "Root"), item("new", "Folder")])
    });
    runtime.pointer_released();
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_activation(click(&mut runtime, point), id, 1, "new");
}

#[test]
fn escape_and_releasing_outside_cancel_without_navigation() {
    let (mut runtime, id) = setup(vec![item("root", "Root")]);
    let point = bounds(&runtime, id, 0).min + Vec2::new(5.0, 5.0);
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    let mut collector = UiInputCollector::default();
    collector.key_input(UiInputKey::Escape, true, false);
    assert!(
        runtime
            .update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0))
            .actions
            .is_empty()
    );
    runtime.pointer_released();
    assert!(runtime.update(SIZE).actions.is_empty());
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_moved(Vec2::new(350.0, 35.0));
    runtime.pointer_released();
    assert!(runtime.update(SIZE).actions.is_empty());
}

#[test]
fn disabled_item_is_skipped_by_keyboard_and_cannot_be_clicked_or_accessibly_activated() {
    let (mut runtime, id) = setup(vec![
        item("root", "Root"),
        item("disabled", "Disabled").with_enabled(false),
        item("last", "Last"),
    ]);
    let disabled_node = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(id)
        .unwrap()
        .children[1]
        .clone();
    assert!(!disabled_node.enabled);
    assert!(
        !disabled_node
            .semantics
            .actions
            .contains(&SemanticsActionKind::Activate)
    );
    assert!(
        !disabled_node
            .semantics
            .actions
            .contains(&SemanticsActionKind::Focus)
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: disabled_node.id,
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    let point = bounds(&runtime, id, 1).min + Vec2::new(5.0, 5.0);
    assert!(click(&mut runtime, point).actions.is_empty());
    runtime.focus_widget(id);
    runtime.move_right();
    runtime.submit_text();
    assert_activation(runtime.update(SIZE), id, 2, "last");
    runtime.move_left();
    runtime.activate();
    assert_activation(runtime.update(SIZE), id, 0, "root");
    edit(&mut runtime, id, |crumb| crumb.set_enabled(false));
    runtime.activate();
    assert!(runtime.update(SIZE).actions.is_empty());
    let point = bounds(&runtime, id, 0).min + Vec2::new(5.0, 5.0);
    assert!(click(&mut runtime, point).actions.is_empty());
}

#[test]
fn accessible_buttons_preserve_identity_on_rename_and_reorder() {
    let (mut runtime, id) = setup(vec![item("a", "A"), item("b", "B")]);
    let original = runtime
        .scene()
        .semantics_tree()
        .unwrap()
        .find(id)
        .unwrap()
        .children[1]
        .id;
    edit(&mut runtime, id, |crumb| {
        crumb.set_items(vec![item("b", "Renamed"), item("a", "A")])
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    let tree = runtime.scene().semantics_tree().unwrap();
    assert_eq!(tree.find(id).unwrap().children[0].id, original);
    assert_eq!(
        tree.find(original).unwrap().semantics.label.as_deref(),
        Some("Renamed")
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: original,
        action: SemanticsAction::Focus,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: original,
        action: SemanticsAction::Activate,
    });
    assert_activation(runtime.update(SIZE), id, 0, "b");
    edit(&mut runtime, id, |crumb| {
        crumb.set_items(vec![item("a", "A")])
    });
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: original,
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
}

#[test]
fn disabling_during_a_press_cancels_it_even_after_reenable() {
    let (mut runtime, id) = setup(vec![item("root", "Root")]);
    let point = bounds(&runtime, id, 0).min + Vec2::new(5.0, 5.0);
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    edit(&mut runtime, id, |crumb| crumb.set_enabled(false));
    runtime.update(SIZE);
    edit(&mut runtime, id, |crumb| crumb.set_enabled(true));
    runtime.pointer_released();
    assert!(runtime.update(SIZE).actions.is_empty());
}

#[test]
fn keyboard_end_and_home_reveal_clipped_items_and_activate_their_keys() {
    let crumb = Breadcrumb::new(vec![
        item("root", "Root"),
        item("long", "An unusually long folder name"),
        item("leaf", "Leaf"),
    ]);
    let id = crumb.id();
    let mut runtime = UiRuntime::new(UiScene::new(crumb));
    let size = Vec2::new(65.0, 26.0);
    runtime.update(size);
    assert!(
        runtime
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Breadcrumb>()
                .unwrap()
                .item_bounds(2))
            .unwrap()
            .is_none()
    );
    runtime.focus_widget(id);
    runtime.move_to_end();
    runtime.activate();
    assert_activation(runtime.update(size), id, 2, "leaf");
    let rect = bounds(&runtime, id, 2);
    assert!(rect.min.x >= 0.0 && rect.max.x <= size.x);
    runtime.move_to_start();
    runtime.submit_text();
    assert_activation(runtime.update(size), id, 0, "root");
    assert_eq!(bounds(&runtime, id, 0).min.x, 0.0);
}

#[test]
fn empty_and_zero_width_are_safe_and_expose_no_click_targets() {
    for items in [Vec::new(), vec![item("root", "Root")]] {
        let mut crumb = Breadcrumb::new(items);
        crumb.layout(Vec2::new(10.0, 20.0), Vec2::ZERO);
        assert_eq!(crumb.bounds().size(), Vec2::ZERO);
        assert!(crumb.item_bounds(0).is_none());
        assert!(crumb.semantics_children().is_empty());
    }
    let (mut runtime, id) = setup(Vec::new());
    runtime.focus_widget(id);
    runtime.activate();
    assert!(runtime.update(SIZE).actions.is_empty());
}

#[test]
fn theme_updates_managed_styles_and_preserves_explicit_rust_style() {
    let mut managed = Breadcrumb::new(vec![item("root", "Root")]);
    managed.mark_clean();
    managed.apply_theme(&Theme::light());
    assert_eq!(managed.style().text, Theme::light().palette.text);
    assert_eq!(managed.invalidation(), WidgetInvalidation::Paint);
    let custom = BreadcrumbStyle {
        padding: 11.0,
        text: math::Color32::from_rgb(200, 30, 150),
        ..BreadcrumbStyle::default()
    };
    let mut explicit = Breadcrumb::default().with_style(custom);
    explicit.apply_theme(&Theme::light());
    assert_eq!(*explicit.style(), custom);
}

#[test]
fn secondary_release_does_not_complete_a_primary_press() {
    let (mut runtime, id) = setup(vec![item("root", "Root")]);
    let point = bounds(&runtime, id, 0).min + Vec2::new(5.0, 5.0);
    let mut input = UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    input.secondary_released();
    assert!(
        runtime
            .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
            .actions
            .is_empty()
    );
    input.primary_released();
    assert_activation(
        runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0)),
        id,
        0,
        "root",
    );
}

#[test]
fn another_button_down_cancels_the_old_press_and_a_fresh_click_still_works() {
    let (mut runtime, id) = setup(vec![item("root", "Root")]);
    let point = bounds(&runtime, id, 0).min + Vec2::new(5.0, 5.0);
    let mut input = UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    input.secondary_pressed();
    input.secondary_released();
    let frame = runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
    assert!(frame.actions.is_empty());
    assert!(frame.ui_events.iter().any(|record| record.widget == id
        && matches!(record.event.kind,
        UiEventKind::Pointer(pointer) if pointer.kind==PointerEventKind::Cancel)));
    input.primary_released();
    assert!(
        runtime
            .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
            .actions
            .is_empty()
    );
    input.primary_pressed();
    input.primary_released();
    assert_activation(
        runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0)),
        id,
        0,
        "root",
    );
}

#[test]
fn window_focus_loss_cancels_captured_press() {
    let (mut runtime, id) = setup(vec![item("root", "Root")]);
    let point = bounds(&runtime, id, 0).min + Vec2::new(5.0, 5.0);
    let mut input = UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0));
    input.focus_lost();
    assert!(
        runtime
            .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
            .actions
            .is_empty()
    );
    input.focus_gained();
    input.primary_released();
    assert!(
        runtime
            .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
            .actions
            .is_empty()
    );
}
