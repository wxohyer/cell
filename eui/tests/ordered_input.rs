use eui::*;
use input::{UiInputCollector, UiInputCommand, UiInputEventKind, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(500.0, 220.0);

fn text(runtime: &UiRuntime, id: WidgetId) -> String {
    runtime
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
}

#[test]
fn embedded_input_filter_uses_the_settled_focus_and_keeps_owner_transitions() {
    let mut panel = VBox::new();
    let first = panel.push(TextInput::new());
    let second = panel.push(TextInput::new());
    let mut runtime = UiRuntime::new(UiScene::new(panel));
    let size = Vec2::new(480., 160.);
    runtime.focus_widget(first);
    runtime.update(size);
    let mut collector = UiInputCollector::default();
    collector.key_input(UiInputKey::F2, true, false);
    collector.key_input(UiInputKey::Enter, true, false);
    let input = collector.next_frame_with_delta(None, 0.);
    let frame = runtime.update_with_input_filter(
        size,
        &input,
        None,
        Some(&mut |scene, event| match &event.kind {
            UiInputEventKind::Key {
                key: UiInputKey::F2,
                ..
            } => {
                assert_eq!(scene.focused_widget(), Some(first));
                assert!(scene.request_keyboard_focus(second));
                true
            }
            UiInputEventKind::Key {
                key: UiInputKey::Enter,
                ..
            } => {
                assert_eq!(scene.focused_widget(), Some(second));
                true
            }
            _ => false,
        }),
    );
    assert!(frame.ui_events.iter().any(|event| {
        event.widget == first
            && matches!(&event.event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out)
    }));
    assert!(frame.ui_events.iter().any(|event| {
        event.widget == second
            && matches!(&event.event.kind, UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::In)
    }));
    assert!(frame.ui_events.iter().all(|event| {
        !matches!(
            &event.event.kind,
            UiEventKind::Key(_) | UiEventKind::KeyState { .. }
        )
    }));
}

#[test]
fn imperative_edits_preserve_call_order_across_frame_partitions() {
    for split in [false, true] {
        for insert_first in [false, true] {
            let input = TextInput::new();
            let id = input.id();
            let mut runtime = UiRuntime::new(UiScene::new(input));
            runtime.focus_widget(id);
            runtime.update(SIZE);
            if insert_first {
                runtime.insert_text("a");
            } else {
                runtime.backspace();
            }
            if split {
                runtime.update(SIZE);
            }
            if insert_first {
                runtime.backspace();
            } else {
                runtime.insert_text("a");
            }
            runtime.update(SIZE);
            assert_eq!(text(&runtime, id), if insert_first { "" } else { "a" });
        }
    }
}

#[test]
fn platform_text_submit_paste_and_ime_are_ordered_and_not_replayed() {
    for split in [false, true] {
        let input = TextInput::new();
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.focus_widget(id);
        runtime.update(SIZE);
        let mut collector = UiInputCollector::default();
        collector.insert_text("before");
        if split {
            runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0));
        }
        collector.key_input(UiInputKey::Enter, true, false);
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0));
        let submitted = frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Submitted)
            .collect::<Vec<_>>();
        assert_eq!(submitted.len(), 1);
        assert_eq!(submitted[0].value, UiActionValue::Text("before".into()));
        collector.command(UiInputCommand::SelectAll);
        collector.command(UiInputCommand::Paste);
        collector.commit_text("字");
        collector.key_input(UiInputKey::Backspace, true, false);
        let mut frame = collector.next_frame_with_delta(None, 0.0);
        frame.supply_paste_text("pasted");
        runtime.update_with_input(SIZE, &frame);
        assert_eq!(text(&runtime, id), "pasted");
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0));
        assert!(frame.actions.is_empty());
        assert_eq!(text(&runtime, id), "pasted");
    }
}

#[test]
fn same_frame_clicks_route_text_to_each_new_focus() {
    for split in [false, true] {
        let mut root = VBox::new();
        let first = root.push(TextInput::new());
        let second = root.push(TextInput::new());
        let mut runtime = UiRuntime::new(UiScene::new(root));
        runtime.update(SIZE);
        for (id, value) in [(first, "first"), (second, "second")] {
            let position = runtime
                .scene()
                .with_widget(id, |w| w.bounds().min + Vec2::new(15.0, 15.0))
                .unwrap();
            runtime.pointer_moved(position);
            runtime.pointer_pressed();
            runtime.pointer_released();
            runtime.insert_text(value);
            if split {
                runtime.update(SIZE);
            }
        }
        runtime.update(SIZE);
        assert_eq!(text(&runtime, first), "first");
        assert_eq!(text(&runtime, second), "second");
    }
}

#[test]
fn same_frame_drag_keeps_move_before_release() {
    let mut outcomes = Vec::new();
    for split in [false, true] {
        let mut input = TextInput::new();
        input.set_text("abcdefghijk");
        let id = input.id();
        let mut runtime = UiRuntime::new(UiScene::new(input));
        runtime.update(SIZE);
        runtime.pointer_moved(Vec2::new(15.0, 15.0));
        runtime.pointer_pressed();
        if split {
            runtime.update(SIZE);
        }
        runtime.pointer_moved(Vec2::new(65.0, 15.0));
        if split {
            runtime.update(SIZE);
        }
        runtime.pointer_released();
        runtime.update(SIZE);
        outcomes.push(
            runtime
                .scene()
                .with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<TextInput>()
                        .unwrap()
                        .selection_range()
                })
                .unwrap(),
        );
    }
    assert!(
        outcomes[0]
            .as_ref()
            .is_some_and(|range| range.end > range.start)
    );
    assert_eq!(outcomes[0], outcomes[1]);
}

#[test]
fn popup_topology_settles_before_the_next_click_in_the_frame() {
    for split in [false, true] {
        let mut dropdown = Dropdown::new("Actions");
        dropdown.push(MenuEntry::item("copy", "Copy")).unwrap();
        let id = dropdown.id();
        let mut root = Panel::new();
        root.push(dropdown);
        let mut runtime = UiRuntime::new(UiScene::new(root));
        runtime.scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<Dropdown>()
                .unwrap()
                .set_open(true)
        });
        runtime.update(SIZE);
        let (trigger, popup) = runtime
            .scene()
            .with_widget(id, |w| {
                let dropdown = w.as_any().downcast_ref::<Dropdown>().unwrap();
                (
                    w.bounds().min + Vec2::splat(15.0),
                    dropdown.popup_bounds().unwrap().min + Vec2::splat(16.0),
                )
            })
            .unwrap();
        runtime.scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<Dropdown>()
                .unwrap()
                .set_open(false)
        });
        runtime.update(SIZE);
        runtime.pointer_moved(trigger);
        runtime.pointer_pressed();
        runtime.pointer_released();
        if split {
            runtime.update(SIZE);
        }
        runtime.pointer_moved(popup);
        runtime.pointer_pressed();
        runtime.pointer_released();
        let frame = runtime.update(SIZE);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.source == id && action.kind == UiActionKind::Activated)
                .count(),
            1
        );
        assert!(
            runtime
                .scene()
                .with_widget(id, |w| !w
                    .as_any()
                    .downcast_ref::<Dropdown>()
                    .unwrap()
                    .is_open())
                .unwrap()
        );
    }
}
