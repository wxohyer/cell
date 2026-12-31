//! 控件退役按压后，旧的键盘重复、键盘抬起和指针释放均不能重新激活。
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;

const SIZE: Vec2 = Vec2::new(300., 240.);

fn fixture() -> (UiRuntime, [WidgetId; 3]) {
    let mut root = VBox::new();
    let ids = [
        root.push(Button::new("Button")),
        root.push(Checkbox::new("Checkbox")),
        root.push(Switch::new()),
    ];
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, ids)
}

fn activations(frame: &UiFrame) -> Vec<WidgetId> {
    frame
        .actions
        .iter()
        .filter(|action| {
            matches!(
                action.kind,
                UiActionKind::Activated | UiActionKind::ValueChanged
            )
        })
        .map(|action| action.source)
        .collect()
}

fn frame(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}

#[test]
fn held_space_does_not_rearm_after_focus_moves_or_returns() {
    for i in 0..3 {
        let (mut runtime, ids) = fixture();
        let mut input = UiInputCollector::default();
        runtime.focus_widget(ids[i]);
        runtime.update(SIZE);
        input.key_input(UiInputKey::Space, true, false);
        assert!(activations(&frame(&mut runtime, &mut input)).is_empty());
        for id in [ids[(i + 1) % 3], ids[i]] {
            runtime.focus_widget(id);
            runtime.update(SIZE);
            input.key_input(UiInputKey::Space, true, true);
            let repeat = frame(&mut runtime, &mut input);
            assert!(
                repeat
                    .actions
                    .iter()
                    .all(|a| a.kind != UiActionKind::Pressed)
            );
            assert!(activations(&repeat).is_empty());
        }
        input.key_input(UiInputKey::Space, false, false);
        assert!(activations(&frame(&mut runtime, &mut input)).is_empty());
        input.key_input(UiInputKey::Space, true, false);
        input.key_input(UiInputKey::Space, false, false);
        assert_eq!(activations(&frame(&mut runtime, &mut input)), [ids[i]]);
    }
}

#[test]
fn held_enter_does_not_activate_new_focus() {
    let (mut runtime, [button, _, switch]) = fixture();
    let mut input = UiInputCollector::default();
    runtime.focus_widget(switch);
    runtime.update(SIZE);
    input.key_input(UiInputKey::Enter, true, false);
    assert_eq!(activations(&frame(&mut runtime, &mut input)), [switch]);
    runtime.focus_widget(button);
    runtime.update(SIZE);
    input.key_input(UiInputKey::Enter, true, true);
    input.key_input(UiInputKey::Enter, false, false);
    assert!(activations(&frame(&mut runtime, &mut input)).is_empty());
}

#[test]
fn disabling_then_reenabling_retires_pointer_until_next_press() {
    let (mut runtime, ids) = fixture();
    for id in ids {
        let bounds = runtime.scene().with_widget(id, Widget::bounds).unwrap();
        runtime.pointer_moved((bounds.min + bounds.max) * 0.5);
        runtime.pointer_pressed();
        runtime.update(SIZE);
        for enabled in [false, true] {
            runtime.scene_mut().with_widget_mut(id, |widget| {
                let w = widget.as_any_mut();
                if let Some(button) = w.downcast_mut::<Button>() {
                    button.set_enabled(enabled);
                } else if let Some(checkbox) = w.downcast_mut::<Checkbox>() {
                    checkbox.set_enabled(enabled);
                } else {
                    w.downcast_mut::<Switch>().unwrap().set_enabled(enabled);
                }
            });
            assert!(activations(&runtime.update(SIZE)).is_empty());
        }
        runtime.pointer_released();
        assert!(activations(&runtime.update(SIZE)).is_empty());
        runtime.pointer_pressed();
        runtime.pointer_released();
        assert_eq!(activations(&runtime.update(SIZE)), [id]);
    }
}
