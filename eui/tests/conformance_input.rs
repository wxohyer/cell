//! 公共输入合同回归：按钮身份、单选取消/语义，以及数字取消的有序绑定回收。
use eui::*;
use input::{UiInputCollector, UiInputCommand, UiInputKey};
use math::{Color32, Vec2};
use std::collections::BTreeMap;

const SIZE: Vec2 = Vec2::new(400., 200.);
fn frame(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
#[derive(Clone, Copy, Debug)]
enum PressableKind {
    Button,
    Checkbox,
    Radio,
}
fn pressable(kind: PressableKind) -> (UiRuntime, WidgetId) {
    let root: Box<dyn Widget> = match kind {
        PressableKind::Button => Box::new(Button::new("执行")),
        PressableKind::Checkbox => Box::new(Checkbox::new("勾选")),
        PressableKind::Radio => Box::new(RadioButton::new("选项")),
    };
    let id = root.id();
    let mut runtime = UiRuntime::new(UiScene::from_boxed(root));
    runtime.update(SIZE);
    (runtime, id)
}
fn center(runtime: &UiRuntime, id: WidgetId) -> Vec2 {
    runtime
        .scene()
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap()
}
fn activations(frame: &UiFrame, id: WidgetId, kind: PressableKind) -> usize {
    let action = match kind {
        PressableKind::Button => UiActionKind::Activated,
        PressableKind::Checkbox => UiActionKind::ValueChanged,
        PressableKind::Radio => UiActionKind::SelectionChanged,
    };
    frame
        .actions
        .iter()
        .filter(|a| a.source == id && a.kind == action)
        .count()
}
fn primary_click(runtime: &mut UiRuntime, input: &mut UiInputCollector, id: WidgetId) -> UiFrame {
    input.pointer_moved(center(runtime, id));
    input.primary_pressed();
    input.primary_released();
    frame(runtime, input)
}
#[test]
fn primary_click_activates_once_and_secondary_is_inert_for_all_pressable_controls() {
    for kind in [
        PressableKind::Button,
        PressableKind::Checkbox,
        PressableKind::Radio,
    ] {
        let (mut runtime, id) = pressable(kind);
        let mut input = UiInputCollector::default();
        input.pointer_moved(center(&runtime, id));
        input.secondary_pressed();
        assert_eq!(
            activations(&frame(&mut runtime, &mut input), id, kind),
            0,
            "{kind:?} secondary down"
        );
        input.secondary_released();
        assert_eq!(
            activations(&frame(&mut runtime, &mut input), id, kind),
            0,
            "{kind:?} secondary up"
        );
        assert_eq!(
            activations(&primary_click(&mut runtime, &mut input, id), id, kind),
            1,
            "{kind:?} primary click"
        );
        assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 0);
    }
}
#[test]
fn mixed_buttons_never_complete_a_cancelled_primary_press_or_steal_a_new_primary_release() {
    for kind in [
        PressableKind::Button,
        PressableKind::Checkbox,
        PressableKind::Radio,
    ] {
        for primary_up_first in [false, true] {
            let (mut runtime, id) = pressable(kind);
            let mut input = UiInputCollector::default();
            input.pointer_moved(center(&runtime, id));
            input.primary_pressed();
            assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 0);
            input.secondary_pressed();
            assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 0);
            if primary_up_first {
                input.primary_released();
            } else {
                input.secondary_released();
            }
            assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 0);
            if primary_up_first {
                input.secondary_released();
            } else {
                input.primary_released();
            }
            assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 0);
            assert_eq!(
                activations(&primary_click(&mut runtime, &mut input, id), id, kind),
                1
            );
        }
        // A fresh Primary Down can own the gesture while the secondary button is held.
        let (mut runtime, id) = pressable(kind);
        let mut input = UiInputCollector::default();
        input.pointer_moved(center(&runtime, id));
        input.secondary_pressed();
        frame(&mut runtime, &mut input);
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        input.secondary_released();
        assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 0);
        input.primary_released();
        assert_eq!(activations(&frame(&mut runtime, &mut input), id, kind), 1);
    }
}
#[test]
fn radio_escape_or_focus_retirement_cancels_pointer_but_fresh_primary_still_selects() {
    for blur in [false, true] {
        let mut root = VBox::new();
        let id = root.push(RadioButton::new("选项"));
        let other = root.push(Button::new("下一项"));
        let mut runtime = UiRuntime::new(UiScene::new(root));
        runtime.update(SIZE);
        let mut input = UiInputCollector::default();
        input.pointer_moved(center(&runtime, id));
        input.primary_pressed();
        frame(&mut runtime, &mut input);
        if blur {
            runtime.focus_widget(other);
        } else {
            input.key_input(UiInputKey::Escape, true, false);
        }
        let cancelled = frame(&mut runtime, &mut input);
        assert_eq!(activations(&cancelled, id, PressableKind::Radio), 0);
        input.key_input(UiInputKey::Escape, false, false);
        input.primary_released();
        assert_eq!(
            activations(&frame(&mut runtime, &mut input), id, PressableKind::Radio),
            0
        );
        assert!(
            !runtime
                .scene()
                .with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<RadioButton>()
                    .unwrap()
                    .is_selected())
                .unwrap()
        );
        assert_eq!(
            activations(
                &primary_click(&mut runtime, &mut input, id),
                id,
                PressableKind::Radio
            ),
            1
        );
    }
}
#[test]
fn radio_semantic_activate_is_idempotent_and_disabled_and_host_projection_remain_silent() {
    let (mut runtime, id) = pressable(PressableKind::Radio);
    let tree = runtime.scene().semantics_tree().unwrap();
    assert!(
        tree.find(id)
            .unwrap()
            .semantics
            .actions
            .contains(&SemanticsActionKind::Activate)
    );
    for expected in [1, 0] {
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::Activate,
        });
        assert_eq!(
            activations(&runtime.update(SIZE), id, PressableKind::Radio),
            expected
        );
    }
    runtime.scene_mut().with_widget_mut(id, |w| {
        let radio = w.as_any_mut().downcast_mut::<RadioButton>().unwrap();
        radio.set_selected(false);
        radio.set_enabled(false);
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    assert!(
        !runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .semantics
            .actions
            .contains(&SemanticsActionKind::Activate)
    );
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    runtime.scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<RadioButton>()
            .unwrap()
            .set_enabled(true)
    });
    assert!(runtime.update(SIZE).actions.is_empty());
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert_eq!(
        activations(&runtime.update(SIZE), id, PressableKind::Radio),
        1
    );
}

fn number_ui() -> (DeclarativeUi, WidgetId) {
    let mut ui = DeclarativeUi::new(
        r#"<InputNumber id="number" bind="amount" value="12.25" step="1"/>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("amount".into(), UiValue::Number(12.25))]),
        Color32::from_rgb(0, 0, 0),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("number").unwrap();
    ui.runtime_mut().update(SIZE);
    (ui, id)
}
fn number_value(ui: &DeclarativeUi, id: WidgetId) -> f64 {
    ui.runtime()
        .scene()
        .with_widget(id, |w| {
            w.as_any().downcast_ref::<InputNumber>().unwrap().value()
        })
        .unwrap()
}
fn numeric_actions(frame: &UiFrame, id: WidgetId, kind: UiActionKind) -> Vec<f64> {
    frame
        .actions
        .iter()
        .filter_map(|a| match (a.source == id && a.kind == kind, &a.value) {
            (true, UiActionValue::Number(value)) => Some(*value),
            _ => None,
        })
        .collect()
}
fn start_number_drag(
    ui: &mut DeclarativeUi,
    id: WidgetId,
    input: &mut UiInputCollector,
) -> UiFrame {
    let origin = ui
        .runtime()
        .scene()
        .with_widget(id, |w| {
            Vec2::new(w.bounds().max.x - 10., w.bounds().min.y + 8.)
        })
        .unwrap();
    input.pointer_moved(origin);
    input.primary_pressed();
    input.pointer_moved(origin + Vec2::new(0., -16.));
    let preview = frame(ui.runtime_mut(), input);
    ui.capture_bindings(&preview);
    assert_eq!(
        numeric_actions(&preview, id, UiActionKind::ValueChanged),
        vec![14.25]
    );
    assert_eq!(ui.view_model()["amount"], UiValue::Number(14.25));
    preview
}
#[test]
fn number_escape_window_blur_and_pointer_cancel_restore_model_before_echo_and_retire_late_up() {
    for reason in 0..3 {
        let (mut ui, id) = number_ui();
        let mut input = UiInputCollector::default();
        start_number_drag(&mut ui, id, &mut input);
        match reason {
            0 => input.key_input(UiInputKey::Escape, true, false),
            1 => input.focus_lost(),
            _ => input.secondary_pressed(),
        }
        let cancelled = frame(ui.runtime_mut(), &mut input);
        let cancels: Vec<_> = cancelled
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::EditCancelled)
            .collect();
        assert!(!cancels.is_empty(), "reason={reason}");
        assert!(
            cancels
                .iter()
                .all(|a| a.value == UiActionValue::Number(12.25))
        );
        assert!(!cancelled.actions.iter().any(|a| a.source == id
            && matches!(
                a.kind,
                UiActionKind::EditConfirmed | UiActionKind::Submitted
            )));
        ui.capture_bindings(&cancelled);
        assert_eq!(number_value(&ui, id), 12.25);
        assert_eq!(ui.view_model()["amount"], UiValue::Number(12.25));
        ui.apply_bindings();
        assert_eq!(number_value(&ui, id), 12.25);
        if reason == 1 {
            input.focus_gained();
            frame(ui.runtime_mut(), &mut input);
        }
        if reason == 2 {
            input.secondary_released();
        }
        input.key_input(UiInputKey::Escape, false, false);
        input.primary_released();
        let late = frame(ui.runtime_mut(), &mut input);
        assert!(!late.actions.iter().any(|a| a.source == id
            && matches!(
                a.kind,
                UiActionKind::ValueChanged
                    | UiActionKind::Incremented
                    | UiActionKind::Decremented
                    | UiActionKind::EditConfirmed
                    | UiActionKind::Submitted
            )));
        assert_eq!(number_value(&ui, id), 12.25);
    }
}
#[test]
fn number_confirm_and_enter_keep_final_values_while_programmatic_setters_are_silent() {
    let (mut ui, id) = number_ui();
    let mut input = UiInputCollector::default();
    start_number_drag(&mut ui, id, &mut input);
    input.primary_released();
    let confirmed = frame(ui.runtime_mut(), &mut input);
    assert_eq!(
        numeric_actions(&confirmed, id, UiActionKind::EditConfirmed),
        vec![14.25]
    );
    assert!(
        !confirmed
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Submitted)
    );
    ui.capture_bindings(&confirmed);
    ui.apply_bindings();
    assert_eq!(number_value(&ui, id), 14.25);
    ui.runtime_mut().focus_widget(id);
    ui.runtime_mut().update(SIZE);
    input.command(UiInputCommand::SelectAll);
    input.insert_text("17.5");
    input.key_input(UiInputKey::Enter, true, false);
    let entered = frame(ui.runtime_mut(), &mut input);
    assert_eq!(
        numeric_actions(&entered, id, UiActionKind::Submitted),
        vec![17.5]
    );
    assert_eq!(
        numeric_actions(&entered, id, UiActionKind::EditConfirmed),
        vec![17.5]
    );
    ui.capture_bindings(&entered);
    assert_eq!(ui.view_model()["amount"], UiValue::Number(17.5));
    ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
        let number = w.as_any_mut().downcast_mut::<InputNumber>().unwrap();
        number.set_value(9.);
        number.cancel_edit();
        number.set_read_only(true);
        number.set_read_only(false);
        number.set_enabled(false);
        number.set_enabled(true);
    });
    assert!(ui.runtime_mut().update(SIZE).actions.is_empty());
    assert_eq!(number_value(&ui, id), 9.);
}
