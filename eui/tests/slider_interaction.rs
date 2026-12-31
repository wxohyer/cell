use eui::*;
use input::{UiInputCollector, UiInputCommand, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(500.0, 220.0);

fn fixture() -> (UiRuntime, WidgetId, WidgetId, UiInputCollector) {
    let mut first = Slider::new(0.0, 100.0);
    first.set_step(Some(1.0));
    first.set_value(25.0);
    let mut second = Slider::new(0.0, 100.0);
    second.set_step(Some(1.0));
    second.set_value(50.0);
    let mut root = VBox::new();
    let a = root.push(first);
    let b = root.push(second);
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, a, b, UiInputCollector::default())
}
fn frame(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
}
fn value(runtime: &UiRuntime, id: WidgetId) -> f32 {
    runtime
        .scene()
        .with_widget(id, |w| w.as_any().downcast_ref::<Slider>().unwrap().value())
        .unwrap()
}
fn set_value(runtime: &mut UiRuntime, id: WidgetId, value: f32) {
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<Slider>()
            .unwrap()
            .set_value(value)
    });
}
fn point(runtime: &UiRuntime, id: WidgetId, fraction: f32) -> Vec2 {
    runtime
        .scene()
        .with_widget(id, |w| {
            let slider = w.as_any().downcast_ref::<Slider>().unwrap();
            let bounds = w.bounds();
            let padding = slider.style().padding.x;
            Vec2::new(
                bounds.min.x + padding + (bounds.width() - 2.0 * padding) * fraction,
                (bounds.min.y + bounds.max.y) * 0.5,
            )
        })
        .unwrap()
}
fn count(actions: &[UiAction], id: WidgetId, kind: UiActionKind) -> usize {
    actions
        .iter()
        .filter(|a| a.source == id && a.kind == kind)
        .count()
}
fn changed(actions: &[UiAction], id: WidgetId) -> Vec<f64> {
    actions
        .iter()
        .filter_map(|a| match (a.source == id, a.kind, &a.value) {
            (true, UiActionKind::ValueChanged, UiActionValue::Number(v)) => Some(*v),
            _ => None,
        })
        .collect()
}

#[test]
fn ordered_drag_begins_and_completes_once_in_one_batch_or_partitioned_frames() {
    for split in [false, true] {
        let (mut runtime, id, _, mut input) = fixture();
        input.pointer_moved(point(&runtime, id, 0.25));
        input.primary_pressed();
        let mut actions = Vec::new();
        if split {
            actions.extend(frame(&mut runtime, &mut input).actions);
        }
        for fraction in [0.4, 0.6, 0.8] {
            input.pointer_moved(point(&runtime, id, fraction));
            if split {
                actions.extend(frame(&mut runtime, &mut input).actions);
            }
        }
        input.primary_released();
        actions.extend(frame(&mut runtime, &mut input).actions);
        assert_eq!(value(&runtime, id), 80.0);
        for kind in [
            UiActionKind::Pressed,
            UiActionKind::EditStarted,
            UiActionKind::Released,
            UiActionKind::Completed,
            UiActionKind::EditConfirmed,
        ] {
            assert_eq!(count(&actions, id, kind), 1, "split={split}, {kind:?}");
        }
        assert_eq!(changed(&actions, id), vec![40.0, 60.0, 80.0]);
        assert_eq!(count(&actions, id, UiActionKind::EditCancelled), 0);
        let begin = actions
            .iter()
            .position(|a| a.kind == UiActionKind::EditStarted)
            .unwrap();
        let end = actions
            .iter()
            .position(|a| a.kind == UiActionKind::EditConfirmed)
            .unwrap();
        assert!(begin < end);
        assert!(frame(&mut runtime, &mut input).actions.is_empty());
    }
}

#[test]
fn alt_drag_uses_the_handle_press_as_anchor_even_with_a_single_move() {
    for split in [false, true] {
        let (mut runtime, id, _, mut input) = fixture();
        input.modifiers_input(input::UiModifiers {
            alt: true,
            ..Default::default()
        });
        input.pointer_moved(point(&runtime, id, 0.25));
        input.primary_pressed();
        if split {
            let down = frame(&mut runtime, &mut input);
            assert!(changed(&down.actions, id).is_empty());
        }
        input.pointer_moved(point(&runtime, id, 0.48));
        input.primary_released();
        let end = frame(&mut runtime, &mut input);
        assert!((value(&runtime, id) - 27.3).abs() < 1e-4);
        assert_eq!(changed(&end.actions, id).len(), 1);
        assert_eq!(count(&end.actions, id, UiActionKind::EditConfirmed), 1);
    }
}

#[test]
fn switching_to_alt_during_drag_uses_last_position_and_cancel_restores_baseline() {
    let (mut runtime, id, _, mut input) = fixture();
    input.pointer_moved(point(&runtime, id, 0.25));
    input.primary_pressed();
    input.pointer_moved(point(&runtime, id, 0.50));
    frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 50.0);
    input.modifiers_input(input::UiModifiers {
        alt: true,
        ..Default::default()
    });
    input.pointer_moved(point(&runtime, id, 0.70));
    frame(&mut runtime, &mut input);
    assert!((value(&runtime, id) - 52.0).abs() < 1e-4);
    input.key_input(UiInputKey::Escape, true, false);
    let cancel = frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 25.0);
    assert_eq!(count(&cancel.actions, id, UiActionKind::EditCancelled), 1);
    assert_eq!(count(&cancel.actions, id, UiActionKind::EditConfirmed), 0);
}

#[test]
fn captured_handle_keeps_grab_offset_and_does_not_edit_the_control_under_the_pointer() {
    let (mut runtime, id, other, mut input) = fixture();
    let grabbed = point(&runtime, id, 0.25) + Vec2::new(4.0, 0.0);
    input.pointer_moved(grabbed);
    input.primary_pressed();
    let down = frame(&mut runtime, &mut input);
    assert_eq!(
        value(&runtime, id),
        25.0,
        "grabbing the handle edge must not jump"
    );
    assert!(changed(&down.actions, id).is_empty());
    let destination = point(&runtime, other, 0.75) + Vec2::new(4.0, 0.0);
    input.pointer_moved(destination);
    input.primary_released();
    let released = frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 75.0);
    assert_eq!(value(&runtime, other), 50.0);
    assert!(released.actions.iter().all(|a| a.source != other));
    assert_eq!(count(&released.actions, id, UiActionKind::EditConfirmed), 1);
    input.pointer_moved(point(&runtime, other, 0.2));
    input.primary_pressed();
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, other), 20.0);
}

#[test]
fn unrelated_nonpointer_events_do_not_end_a_captured_drag() {
    let (mut runtime, id, _, mut input) = fixture();
    input.pointer_moved(point(&runtime, id, 0.25));
    input.primary_pressed();
    frame(&mut runtime, &mut input);
    input.insert_text("ignored");
    input.command(UiInputCommand::Copy);
    let unrelated = frame(&mut runtime, &mut input);
    for kind in [
        UiActionKind::Released,
        UiActionKind::EditConfirmed,
        UiActionKind::EditCancelled,
    ] {
        assert_eq!(count(&unrelated.actions, id, kind), 0);
    }
    assert!(frame(&mut runtime, &mut input).actions.is_empty());
    input.pointer_moved(point(&runtime, id, 0.9));
    input.primary_released();
    let end = frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 90.0);
    assert_eq!(count(&end.actions, id, UiActionKind::EditConfirmed), 1);
    assert_eq!(count(&end.actions, id, UiActionKind::EditStarted), 0);
}

#[test]
fn escape_window_blur_and_host_coordinate_loss_cancel_without_confirming_or_restarting() {
    for cancellation in 0..3 {
        let (mut runtime, id, _, mut input) = fixture();
        input.pointer_moved(point(&runtime, id, 0.25));
        input.primary_pressed();
        input.pointer_moved(point(&runtime, id, 0.8));
        frame(&mut runtime, &mut input);
        assert_eq!(value(&runtime, id), 80.0);
        match cancellation {
            0 => input.key_input(UiInputKey::Escape, true, false),
            1 => input.focus_lost(),
            _ => input.pointer_left(),
        }
        let cancel = frame(&mut runtime, &mut input);
        assert_eq!(value(&runtime, id), 25.0);
        assert_eq!(count(&cancel.actions, id, UiActionKind::EditCancelled), 1);
        assert_eq!(count(&cancel.actions, id, UiActionKind::Released), 0);
        assert_eq!(count(&cancel.actions, id, UiActionKind::EditConfirmed), 0);
        if cancellation == 1 {
            input.focus_gained();
            frame(&mut runtime, &mut input);
        }
        input.pointer_moved(point(&runtime, id, 0.95));
        input.primary_released();
        let held = frame(&mut runtime, &mut input);
        assert!(changed(&held.actions, id).is_empty());
        assert_eq!(count(&held.actions, id, UiActionKind::EditStarted), 0);
        assert_eq!(value(&runtime, id), 25.0);
    }
}

#[test]
fn replaying_earlier_host_callbacks_does_not_replace_the_drag_baseline_or_lease() {
    let (mut runtime, id, _, mut input) = fixture();
    input.pointer_moved(point(&runtime, id, 0.25));
    input.primary_pressed();
    input.pointer_moved(point(&runtime, id, 0.4));
    input.pointer_moved(point(&runtime, id, 0.6));
    let moved = frame(&mut runtime, &mut input);
    assert_eq!(changed(&moved.actions, id), vec![40.0, 60.0]);
    for v in changed(&moved.actions, id) {
        set_value(&mut runtime, id, v as f32);
    }
    input.pointer_moved(point(&runtime, id, 0.8));
    let next = frame(&mut runtime, &mut input);
    assert_eq!(changed(&next.actions, id), vec![80.0]);
    assert_eq!(count(&next.actions, id, UiActionKind::EditStarted), 0);
    input.key_input(UiInputKey::Escape, true, false);
    frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 25.0);
}

#[test]
fn cancelled_keyboard_edit_ignores_auto_repeat_until_a_fresh_press() {
    let (mut runtime, id, _, mut input) = fixture();
    runtime.focus_widget(id);
    runtime.update(SIZE);
    input.key_input(UiInputKey::ArrowRight, true, false);
    input.key_input(UiInputKey::ArrowRight, true, true);
    let held = frame(&mut runtime, &mut input);
    assert_eq!(count(&held.actions, id, UiActionKind::EditStarted), 1);
    assert_eq!(changed(&held.actions, id), [26., 27.]);
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = frame(&mut runtime, &mut input);
    assert_eq!(
        count(&cancelled.actions, id, UiActionKind::EditCancelled),
        1
    );
    input.key_input(UiInputKey::Escape, false, false);
    input.key_input(UiInputKey::ArrowRight, true, true);
    input.key_input(UiInputKey::ArrowRight, false, false);
    let late = frame(&mut runtime, &mut input);
    assert!(late.actions.is_empty(), "{:?}", late.ui_events);
    assert_eq!(value(&runtime, id), 25.);
    input.key_input(UiInputKey::ArrowRight, true, false);
    input.key_input(UiInputKey::ArrowRight, false, false);
    let fresh = frame(&mut runtime, &mut input);
    assert_eq!(changed(&fresh.actions, id), [26.]);
    assert_eq!(count(&fresh.actions, id, UiActionKind::EditConfirmed), 1);
}

#[test]
fn track_press_reports_baseline_before_preview() {
    let (mut runtime, id, _, mut input) = fixture();
    input.pointer_moved(point(&runtime, id, 0.75));
    input.primary_pressed();
    input.primary_released();
    let click = frame(&mut runtime, &mut input);
    let start = click
        .actions
        .iter()
        .find(|a| a.kind == UiActionKind::EditStarted)
        .unwrap();
    assert_eq!(start.value, UiActionValue::Number(25.));
    assert_eq!(changed(&click.actions, id), [75.]);
    assert_eq!(count(&click.actions, id, UiActionKind::EditConfirmed), 1);
}

#[test]
fn double_click_reset_has_a_single_balanced_edit_and_cancel_is_not_a_click() {
    let (mut runtime, id, _, mut input) = fixture();
    runtime
        .scene_mut()
        .with_widget_mut_as::<Slider, _>(id, |s| s.set_default_value(Some(75.)));
    input.pointer_moved(point(&runtime, id, 0.25));
    input.primary_pressed();
    input.key_input(UiInputKey::Escape, true, false);
    input.key_input(UiInputKey::Escape, false, false);
    input.primary_released();
    let cancel = frame(&mut runtime, &mut input);
    assert_eq!(count(&cancel.actions, id, UiActionKind::EditCancelled), 1);
    input.primary_pressed();
    input.primary_released();
    let single = frame(&mut runtime, &mut input);
    assert!(changed(&single.actions, id).is_empty());
    assert_eq!(count(&single.actions, id, UiActionKind::EditStarted), 1);
    assert_eq!(count(&single.actions, id, UiActionKind::EditConfirmed), 1);
    input.primary_pressed();
    input.primary_released();
    let reset = frame(&mut runtime, &mut input);
    use UiActionKind::*;
    assert_eq!(
        reset.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
        [EditStarted, ValueChanged, Completed, EditConfirmed]
    );
    assert_eq!(reset.actions[0].value, UiActionValue::Number(25.));
    assert_eq!(reset.actions[3].value, UiActionValue::Number(75.));
}

#[test]
fn keyboard_repeats_preview_one_decimal_step_lease_until_key_release() {
    let mut slider = Slider::new(0.0, 1.0);
    slider.set_step(Some(0.1));
    slider.set_value(0.2);
    let id = slider.id();
    let mut runtime = UiRuntime::new(UiScene::new(slider));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.key_input(UiInputKey::ArrowRight, true, false);
    let down = frame(&mut runtime, &mut input);
    assert_eq!(
        changed(&down.actions, id),
        vec![0.3],
        "event uses f32 shortest decimal, not a widened binary tail"
    );
    assert_eq!(count(&down.actions, id, UiActionKind::EditStarted), 1);
    assert_eq!(count(&down.actions, id, UiActionKind::EditConfirmed), 0);
    input.key_input(UiInputKey::ArrowRight, true, true);
    let repeat = frame(&mut runtime, &mut input);
    assert_eq!(changed(&repeat.actions, id), vec![0.4]);
    assert_eq!(count(&repeat.actions, id, UiActionKind::EditStarted), 0);
    input.key_input(UiInputKey::ArrowLeft, false, false);
    let other_release = frame(&mut runtime, &mut input);
    assert_eq!(
        count(&other_release.actions, id, UiActionKind::EditConfirmed),
        0
    );
    input.key_input(UiInputKey::ArrowRight, false, false);
    let up = frame(&mut runtime, &mut input);
    assert_eq!(
        up.ui_events
            .iter()
            .filter(|record| record.widget == id
                && record.phase == UiEventPhase::Target
                && matches!(
                    &record.event.kind,
                    UiEventKind::KeyState {
                        key: UiInputKey::ArrowRight,
                        pressed: false,
                        ..
                    }
                ))
            .count(),
        1
    );
    assert!(up.ui_events.iter().all(|record| record.widget != id
        || record.phase != UiEventPhase::Target
        || !matches!(record.event.kind, UiEventKind::Key(_))));
    assert!(changed(&up.actions, id).is_empty());
    assert_eq!(count(&up.actions, id, UiActionKind::EditConfirmed), 1);
    assert_eq!(value(&runtime, id), 0.4);
}

#[test]
fn finite_degenerate_ranges_tiny_values_and_normalization_do_not_need_layout() {
    let mut fixed = Slider::new(3.0, 3.0);
    fixed.set_value(20.0);
    assert_eq!(fixed.value(), 3.0);
    let mut reversed = Slider::new(10.0, -10.0);
    reversed.set_value(-5.0);
    assert_eq!(reversed.value(), -5.0);
    reversed.set_value(f32::NAN);
    assert_eq!(reversed.value(), -5.0);
    let mut tiny = Slider::new(0.0, 1.0);
    tiny.set_value(2e-18);
    assert_eq!(tiny.value().to_bits(), 2e-18_f32.to_bits());
    tiny.layout(Vec2::ZERO, Vec2::new(240.0, 40.0));
    tiny.mark_clean();
    tiny.set_value(3e-18);
    assert_eq!(tiny.value().to_bits(), 3e-18_f32.to_bits());
    assert_eq!(tiny.invalidation(), WidgetInvalidation::Paint);
    tiny.set_step(Some(f32::INFINITY));
    assert_eq!(tiny.normalize_value(0.37), 0.37);
}

#[test]
fn page_keys_use_two_steps_and_home_end_reach_both_endpoints() {
    let (mut runtime, id, _, mut input) = fixture();
    runtime.focus_widget(id);
    runtime.update(SIZE);
    for (key, expected) in [
        (UiInputKey::Home, 0.0),
        (UiInputKey::PageUp, 2.0),
        (UiInputKey::PageDown, 0.0),
        (UiInputKey::End, 100.0),
        (UiInputKey::ArrowLeft, 99.0),
        (UiInputKey::ArrowUp, 100.0),
    ] {
        input.key_input(key.clone(), true, false);
        let preview = frame(&mut runtime, &mut input);
        assert_eq!(value(&runtime, id), expected, "{key:?}");
        assert_eq!(count(&preview.actions, id, UiActionKind::EditStarted), 1);
        assert_eq!(count(&preview.actions, id, UiActionKind::EditConfirmed), 0);
        input.key_input(key.clone(), false, false);
        let committed = frame(&mut runtime, &mut input);
        assert_eq!(
            count(&committed.actions, id, UiActionKind::EditConfirmed),
            1
        );
    }
}

#[test]
fn range_handles_confirm_independently_and_cancel_restores_the_pair() {
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_step(Some(1.0));
    slider.set_range_values([20.0, 80.0]);
    let id = slider.id();
    let mut runtime = UiRuntime::new(UiScene::new(slider));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    for (from, to, expected) in [(0.2, 0.3, [30.0, 80.0]), (0.8, 0.9, [30.0, 90.0])] {
        input.pointer_moved(point(&runtime, id, from));
        input.primary_pressed();
        input.pointer_moved(point(&runtime, id, to));
        input.primary_released();
        let committed = frame(&mut runtime, &mut input);
        assert_eq!(
            runtime
                .scene()
                .with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<Slider>()
                    .unwrap()
                    .range_values())
                .unwrap(),
            Some(expected)
        );
        assert_eq!(
            count(&committed.actions, id, UiActionKind::EditConfirmed),
            1
        );
        assert!(committed.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::EditConfirmed
            && a.value
                == UiActionValue::Range {
                    start: expected[0] as f64,
                    end: expected[1] as f64
                }));
    }
    input.pointer_moved(point(&runtime, id, 0.3));
    input.primary_pressed();
    input.pointer_moved(point(&runtime, id, 0.6));
    frame(&mut runtime, &mut input);
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = frame(&mut runtime, &mut input);
    assert_eq!(
        runtime
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Slider>()
                .unwrap()
                .range_values())
            .unwrap(),
        Some([30.0, 90.0])
    );
    assert_eq!(
        count(&cancelled.actions, id, UiActionKind::EditCancelled),
        1
    );
    assert_eq!(
        count(&cancelled.actions, id, UiActionKind::EditConfirmed),
        0
    );
}

#[test]
fn marks_only_pointer_and_keyboard_use_declared_stops() {
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_marks(vec![
        SliderMark::new(0.0, "zero"),
        SliderMark::new(25.0, "quarter"),
        SliderMark::new(60.0, "sixty"),
        SliderMark::new(100.0, "max"),
    ]);
    slider.set_marks_only(true);
    let id = slider.id();
    let mut runtime = UiRuntime::new(UiScene::new(slider));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.pointer_moved(point(&runtime, id, 0.47));
    input.primary_pressed();
    input.primary_released();
    let click = frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 60.0);
    assert_eq!(count(&click.actions, id, UiActionKind::EditConfirmed), 1);
    input.key_input(UiInputKey::ArrowLeft, true, false);
    input.key_input(UiInputKey::ArrowLeft, false, false);
    let left = frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 25.0);
    assert_eq!(count(&left.actions, id, UiActionKind::EditConfirmed), 1);

    input.modifiers_input(input::UiModifiers {
        alt: true,
        ..Default::default()
    });
    input.pointer_moved(point(&runtime, id, 0.25));
    input.primary_pressed();
    input.pointer_moved(point(&runtime, id, 0.55));
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert_eq!(value(&runtime, id), 60.0, "Alt must not bypass marks");
}

#[test]
fn vertical_reverse_changes_pointer_mapping_and_reverse_arrows_but_not_home_end() {
    for reverse in [false, true] {
        let mut slider = Slider::new(0.0, 100.0);
        slider.set_step(Some(1.0));
        slider.set_orientation(SliderOrientation::Vertical);
        slider.set_reverse(reverse);
        slider.set_value(25.0);
        let id = slider.id();
        let mut runtime = UiRuntime::new(UiScene::new(slider));
        runtime.update(SIZE);
        let position = |runtime: &UiRuntime, fraction: f32| {
            runtime
                .scene()
                .with_widget(id, |w| {
                    let slider = w.as_any().downcast_ref::<Slider>().unwrap();
                    let bounds = w.bounds();
                    let t = if reverse { fraction } else { 1.0 - fraction };
                    Vec2::new(
                        (bounds.min.x + bounds.max.x) * 0.5,
                        bounds.min.y
                            + slider.style().padding.y
                            + (bounds.height() - 2.0 * slider.style().padding.y) * t,
                    )
                })
                .unwrap()
        };
        let mut input = UiInputCollector::default();
        input.pointer_moved(position(&runtime, 0.25));
        input.primary_pressed();
        input.pointer_moved(position(&runtime, 0.75));
        input.primary_released();
        frame(&mut runtime, &mut input);
        assert_eq!(value(&runtime, id), 75.0, "reverse={reverse}");
        for (key, expected) in [
            (UiInputKey::ArrowRight, if reverse { 74.0 } else { 76.0 }),
            (UiInputKey::Home, 0.0),
            (UiInputKey::End, 100.0),
        ] {
            input.key_input(key.clone(), true, false);
            input.key_input(key.clone(), false, false);
            frame(&mut runtime, &mut input);
            assert_eq!(value(&runtime, id), expected, "reverse={reverse}, {key:?}");
        }
    }
}

#[test]
fn range_accessibility_children_update_the_addressed_handle_with_typed_actions() {
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_range_values([20.0, 80.0]);
    let id = slider.id();
    assert_eq!(slider.semantics().role, SemanticsRole::Group);
    let children = slider.semantics_children();
    assert_eq!(children.len(), 2);
    assert_ne!(children[0].id, children[1].id);
    assert!(
        children
            .iter()
            .all(|child| child.semantics.role == SemanticsRole::Slider)
    );
    let upper = children[1].id;
    let mut runtime = UiRuntime::new(UiScene::new(slider));
    runtime.update(SIZE);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: upper,
        action: SemanticsAction::SetValue("90".into()),
    });
    let updated = runtime.update(SIZE);
    assert_eq!(
        runtime
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Slider>()
                .unwrap()
                .range_values())
            .unwrap(),
        Some([20.0, 90.0])
    );
    assert_eq!(count(&updated.actions, id, UiActionKind::EditConfirmed), 1);
    assert_eq!(updated.actions[0].kind, UiActionKind::EditStarted);
    assert_eq!(
        updated.actions[0].value,
        UiActionValue::Range {
            start: 20.,
            end: 80.
        }
    );
    assert!(updated.actions.iter().any(|a| a.source == id
        && a.kind == UiActionKind::ValueChanged
        && a.value
            == UiActionValue::Range {
                start: 20.0,
                end: 90.0
            }));
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: upper,
        action: SemanticsAction::SetValue("NaN".into()),
    });
    assert!(runtime.update(SIZE).actions.is_empty());
}

#[test]
fn range_tab_navigation_visits_both_handles_before_the_next_widget() {
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_step(Some(1.0));
    slider.set_range_values([20.0, 80.0]);
    let mut root = VBox::new();
    let id = root.push(slider);
    let next = root.push(Button::new("Next"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    for upper in [false, true] {
        if upper {
            input.key_input(UiInputKey::Tab, true, false);
            input.key_input(UiInputKey::Tab, false, false);
            frame(&mut runtime, &mut input);
            assert_eq!(runtime.scene().focused_widget(), Some(id));
        }
        input.key_input(UiInputKey::ArrowRight, true, false);
        input.key_input(UiInputKey::ArrowRight, false, false);
        let committed = frame(&mut runtime, &mut input);
        assert_eq!(
            runtime
                .scene()
                .with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<Slider>()
                    .unwrap()
                    .range_values())
                .unwrap(),
            Some(if upper { [21.0, 81.0] } else { [21.0, 80.0] })
        );
        assert_eq!(
            count(&committed.actions, id, UiActionKind::EditConfirmed),
            1
        );
    }
    input.key_input(UiInputKey::Tab, true, false);
    input.key_input(UiInputKey::Tab, false, false);
    frame(&mut runtime, &mut input);
    assert_eq!(runtime.scene().focused_widget(), Some(next));
}

#[test]
fn dragging_a_marks_only_range_keeps_its_span_and_both_declared_endpoints() {
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_marks(vec![
        SliderMark::new(0.0, "0"),
        SliderMark::new(20.0, "20"),
        SliderMark::new(30.0, "30"),
        SliderMark::new(50.0, "50"),
        SliderMark::new(60.0, "60"),
        SliderMark::new(100.0, "100"),
    ]);
    slider.set_marks_only(true);
    slider.set_range_values([20.0, 50.0]);
    slider.set_draggable_track(true);
    let id = slider.id();
    let mut runtime = UiRuntime::new(UiScene::new(slider));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    let centers = runtime
        .scene()
        .with_widget(id, |w| {
            w.semantics_children()
                .into_iter()
                .map(|child| (child.bounds.min + child.bounds.max) * 0.5)
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(centers.len(), 2);
    let origin = (centers[0] + centers[1]) * 0.5;
    let one_stop = Vec2::new((centers[1].x - centers[0].x) / 3.0, 0.0);
    input.pointer_moved(origin);
    input.primary_pressed();
    input.pointer_moved(origin + one_stop);
    frame(&mut runtime, &mut input);
    let pair = || {
        runtime
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<Slider>()
                    .unwrap()
                    .range_values()
                    .unwrap()
            })
            .unwrap()
    };
    assert_eq!(pair(), [30.0, 60.0]);
    input.pointer_moved(origin + one_stop * 2.0);
    input.primary_released();
    let committed = frame(&mut runtime, &mut input);
    let pair = runtime
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<Slider>()
                .unwrap()
                .range_values()
                .unwrap()
        })
        .unwrap();
    assert_eq!(
        pair,
        [30.0, 60.0],
        "an invalid 40/70 pair must not be rounded independently"
    );
    assert_eq!(pair[1] - pair[0], 30.0);
    assert_eq!(
        count(&committed.actions, id, UiActionKind::EditConfirmed),
        1
    );
}

#[test]
fn marks_and_step_grid_form_one_pointer_and_keyboard_stop_sequence() {
    let mut slider = Slider::new(0.0, 100.0);
    slider.set_step(Some(10.0));
    slider.set_marks(vec![
        SliderMark::new(26.0, "26"),
        SliderMark::new(37.0, "37"),
    ]);
    slider.set_value(20.0);
    let id = slider.id();
    let mut runtime = UiRuntime::new(UiScene::new(slider));
    runtime.update(SIZE);
    let mut input = UiInputCollector::default();
    input.pointer_moved(point(&runtime, id, 0.37));
    input.primary_pressed();
    input.primary_released();
    let mark = frame(&mut runtime, &mut input);
    assert_eq!(
        value(&runtime, id),
        37.0,
        "a declared mark is selectable even off the step grid"
    );
    assert_eq!(changed(&mark.actions, id), vec![37.0]);
    for (key, expected) in [
        (UiInputKey::ArrowRight, 40.0),
        (UiInputKey::Home, 0.0),
        (UiInputKey::ArrowRight, 10.0),
        (UiInputKey::ArrowRight, 20.0),
        (UiInputKey::ArrowRight, 26.0),
        (UiInputKey::ArrowRight, 30.0),
        (UiInputKey::ArrowRight, 37.0),
        (UiInputKey::PageUp, 50.0),
        (UiInputKey::PageDown, 37.0),
    ] {
        input.key_input(key.clone(), true, false);
        input.key_input(key.clone(), false, false);
        let committed = frame(&mut runtime, &mut input);
        assert_eq!(value(&runtime, id), expected, "{key:?}");
        assert_eq!(
            count(&committed.actions, id, UiActionKind::EditConfirmed),
            1
        );
    }
    runtime.scene_mut().with_widget_mut(id, |w| {
        let slider = w.as_any_mut().downcast_mut::<Slider>().unwrap();
        slider.set_marks_only(true);
        assert_eq!(
            slider.normalize_value(31.5),
            37.0,
            "an exact midpoint chooses the upper declared stop"
        );
    });
}
