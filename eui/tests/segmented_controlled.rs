use eui::*;
use math::Vec2;

const SIZE: Vec2 = Vec2::new(360., 80.);

fn setup(controlled: bool) -> (UiRuntime, WidgetId) {
    let mut control = SegmentedControl::from_items([
        SegmentItem::new("Start").with_selection_value(UiActionValue::Text("Start".into())),
        SegmentItem::new("End").with_selection_value(UiActionValue::Text("End".into())),
    ]);
    control.set_controlled(controlled);
    let id = control.id();
    let mut runtime = UiRuntime::new(UiScene::new(control));
    runtime.update(SIZE);
    (runtime, id)
}

fn read<T>(runtime: &UiRuntime, id: WidgetId, f: impl FnOnce(&SegmentedControl) -> T) -> T {
    runtime
        .scene()
        .with_widget(id, |widget| {
            f(widget.as_any().downcast_ref::<SegmentedControl>().unwrap())
        })
        .unwrap()
}

fn edit(runtime: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut SegmentedControl)) {
    runtime.scene_mut().with_widget_mut(id, |widget| {
        f(widget
            .as_any_mut()
            .downcast_mut::<SegmentedControl>()
            .unwrap());
    });
}

fn point(runtime: &UiRuntime, id: WidgetId, index: usize) -> Vec2 {
    read(runtime, id, |control| {
        let bounds = control
            .segment_bounds(control.segments()[index].id)
            .unwrap();
        (bounds.min + bounds.max) * 0.5
    })
}

fn click(runtime: &mut UiRuntime, point: Vec2) -> UiFrame {
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime.update(SIZE)
}

fn assert_one_end(frame: &UiFrame, id: WidgetId) {
    let selections: Vec<_> = frame
        .actions
        .iter()
        .filter(|action| action.source == id && action.kind == UiActionKind::SelectionChanged)
        .collect();
    assert_eq!(selections.len(), 1);
    assert_eq!(selections[0].value, UiActionValue::Text("End".into()));
}

#[test]
fn controlled_rejected_intent_can_be_retried_until_host_accepts() {
    let (mut runtime, id) = setup(true);
    let end = point(&runtime, id, 1);
    for _ in 0..2 {
        assert_one_end(&click(&mut runtime, end), id);
        assert_eq!(
            read(&runtime, id, SegmentedControl::selected_index),
            Some(0)
        );
    }
    edit(&mut runtime, id, |control| {
        control.set_selection(Some(control.segments()[1].id))
    });
    runtime.update(SIZE);
    assert_eq!(
        read(&runtime, id, SegmentedControl::selected_index),
        Some(1)
    );
    assert!(
        click(&mut runtime, end)
            .actions
            .iter()
            .all(|action| action.source != id || action.kind != UiActionKind::SelectionChanged)
    );
}

#[test]
fn mixed_none_and_invalid_host_identity_do_not_create_selection_or_actions() {
    let (mut runtime, id) = setup(true);
    edit(&mut runtime, id, |control| control.set_selection(None));
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(read(&runtime, id, SegmentedControl::selected), None);
    edit(&mut runtime, id, |control| {
        control.set_selection(Some(SegmentId::new()))
    });
    assert_eq!(read(&runtime, id, SegmentedControl::selected), None);
    let end = point(&runtime, id, 1);
    assert_one_end(&click(&mut runtime, end), id);
    assert_eq!(read(&runtime, id, SegmentedControl::selected), None);
}

#[test]
fn identical_host_projection_preserves_press_but_disabling_cancels_it() {
    let (mut runtime, id) = setup(true);
    let end = point(&runtime, id, 1);
    runtime.pointer_moved(end);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    edit(&mut runtime, id, |control| {
        control.set_selection(control.selected())
    });
    runtime.pointer_released();
    assert_one_end(&runtime.update(SIZE), id);
    runtime.pointer_pressed();
    runtime.update(SIZE);
    edit(&mut runtime, id, |control| control.set_enabled(false));
    runtime.pointer_released();
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        read(&runtime, id, SegmentedControl::selected_index),
        Some(0)
    );
}

#[test]
fn default_mode_still_accepts_locally_and_default_payload_keeps_stable_identity() {
    let control = SegmentedControl::new(["Start", "End"]);
    assert!(!control.is_controlled());
    let expected = control.segments()[1].id.as_uuid();
    let id = control.id();
    let mut runtime = UiRuntime::new(UiScene::new(control));
    runtime.update(SIZE);
    let end = point(&runtime, id, 1);
    let frame = click(&mut runtime, end);
    let action = frame
        .actions
        .iter()
        .find(|action| action.source == id && action.kind == UiActionKind::SelectionChanged)
        .unwrap();
    assert_eq!(
        action.value,
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::StableId(expected)),
        }
    );
    assert_eq!(
        read(&runtime, id, SegmentedControl::selected_index),
        Some(1)
    );
}

#[test]
fn controlled_reorder_remove_and_append_preserve_only_explicit_host_selection() {
    for controlled in [false, true] {
        let mut control = SegmentedControl::new(["A", "B", "C"]);
        control.set_controlled(controlled);
        let chosen = control.segments()[1].id;
        control.set_selected(chosen);
        let mut items = control.segments().to_vec();
        items.reverse();
        control.set_segments(items);
        assert_eq!(control.selected(), Some(chosen));
        control.remove_segment(chosen);
        if controlled {
            assert_eq!(control.selected(), None);
            control.push_segment(SegmentItem::new("D"));
            assert_eq!(control.selected(), None);
            let mut items = control.segments().to_vec();
            items.reverse();
            control.set_segments(items);
            assert_eq!(control.selected(), None);
        } else {
            assert!(
                control.selected().is_some(),
                "legacy neighbor fallback remains"
            );
        }
    }
}
