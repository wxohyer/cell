use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::Vec2;
const SIZE: Vec2 = Vec2::new(360.0, 80.0);
fn setup() -> (UiRuntime, WidgetId) {
    let c = Checkbox::new("Clickable label 点击标签");
    let id = c.id();
    let mut parent = VBox::new();
    parent.push(c);
    parent.push(Button::new("Other"));
    let mut r = UiRuntime::new(UiScene::new(parent));
    r.update(SIZE);
    (r, id)
}
fn edit(r: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut Checkbox)) {
    r.scene_mut().with_widget_mut(id, |w| {
        f(w.as_any_mut().downcast_mut::<Checkbox>().unwrap())
    });
}
fn checked(r: &UiRuntime, id: WidgetId) -> bool {
    r.scene()
        .with_widget(id, |w| {
            w.as_any().downcast_ref::<Checkbox>().unwrap().is_checked()
        })
        .unwrap()
}
fn point(r: &UiRuntime, id: WidgetId) -> Vec2 {
    r.scene()
        .with_widget(id, |w| {
            Vec2::new(
                w.bounds().max.x - 5.,
                (w.bounds().min.y + w.bounds().max.y) * 0.5,
            )
        })
        .unwrap()
}
fn click(r: &mut UiRuntime, p: Vec2) -> UiFrame {
    r.pointer_moved(p);
    r.pointer_pressed();
    r.pointer_released();
    r.update(SIZE)
}
fn changed(f: &UiFrame, id: WidgetId) -> Vec<bool> {
    f.actions
        .iter()
        .filter_map(|a| {
            if a.source == id && a.kind == UiActionKind::ValueChanged {
                if let UiActionValue::Bool(b) = a.value {
                    Some(b)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect()
}
fn key(
    r: &mut UiRuntime,
    input: &mut UiInputCollector,
    k: UiInputKey,
    down: bool,
    repeat: bool,
) -> UiFrame {
    input.key_input(k, down, repeat);
    r.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
#[test]
fn full_label_hit_area_toggles_exactly_once_and_drag_out_cancels() {
    let (mut r, id) = setup();
    let p = point(&r, id);
    assert_eq!(changed(&click(&mut r, p), id), vec![true]);
    assert!(checked(&r, id));
    assert!(r.update(SIZE).actions.is_empty());
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    r.pointer_moved(Vec2::new(359., 79.));
    r.pointer_released();
    assert!(changed(&r.update(SIZE), id).is_empty());
    assert!(checked(&r, id));
}
#[test]
fn space_waits_for_release_and_repeat_does_not_toggle_enter_is_inert() {
    let (mut r, id) = setup();
    r.focus_widget(id);
    r.update(SIZE);
    let mut input = UiInputCollector::default();
    assert!(changed(&key(&mut r, &mut input, UiInputKey::Space, true, false), id).is_empty());
    for _ in 0..3 {
        assert!(changed(&key(&mut r, &mut input, UiInputKey::Space, true, true), id).is_empty());
    }
    assert_eq!(
        changed(
            &key(&mut r, &mut input, UiInputKey::Space, false, false),
            id
        ),
        vec![true]
    );
    assert!(changed(&key(&mut r, &mut input, UiInputKey::Enter, true, false), id).is_empty());
    assert!(
        changed(
            &key(&mut r, &mut input, UiInputKey::Enter, false, false),
            id
        )
        .is_empty()
    );
}
#[test]
fn escape_focus_loss_and_disable_cancel_pending_space_and_pointer() {
    for cancel in 0..3 {
        let (mut r, id) = setup();
        r.focus_widget(id);
        r.update(SIZE);
        let mut input = UiInputCollector::default();
        key(&mut r, &mut input, UiInputKey::Space, true, false);
        match cancel {
            0 => {
                key(&mut r, &mut input, UiInputKey::Escape, true, false);
            }
            1 => {
                r.focus_next();
                r.update(SIZE);
            }
            _ => {
                edit(&mut r, id, |c| c.set_enabled(false));
                r.update(SIZE);
                edit(&mut r, id, |c| c.set_enabled(true));
            }
        }
        assert!(
            changed(
                &key(&mut r, &mut input, UiInputKey::Space, false, false),
                id
            )
            .is_empty()
        );
        assert!(!checked(&r, id));
    }
    let (mut r, id) = setup();
    let p = point(&r, id);
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    edit(&mut r, id, |c| c.set_enabled(false));
    r.update(SIZE);
    edit(&mut r, id, |c| c.set_enabled(true));
    r.pointer_released();
    assert!(changed(&r.update(SIZE), id).is_empty());
}
#[test]
fn accessibility_activation_uses_one_bool_action_and_disabled_rejects_it() {
    let (mut r, id) = setup();
    r.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert_eq!(changed(&r.update(SIZE), id), vec![true]);
    edit(&mut r, id, |c| c.set_enabled(false));
    r.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert!(changed(&r.update(SIZE), id).is_empty());
    let p = point(&r, id);
    assert!(changed(&click(&mut r, p), id).is_empty());
}

#[test]
fn independent_mixed_state_semantics_host_updates_and_activation() {
    for value in [false, true] {
        let (mut r, id) = setup();
        edit(&mut r, id, |c| {
            c.set_checked(value);
            c.set_indeterminate(true);
        });
        assert!(r.update(SIZE).actions.is_empty());
        let tree = r.scene().semantics_tree().unwrap();
        assert_eq!(
            tree.find(id).unwrap().semantics.checked,
            Some(CheckedState::Mixed)
        );
        assert_eq!(checked(&r, id), value);
        r.perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::Activate,
        });
        assert_eq!(changed(&r.update(SIZE), id), vec![!value]);
        r.scene().with_widget(id, |w| {
            assert!(
                !w.as_any()
                    .downcast_ref::<Checkbox>()
                    .unwrap()
                    .is_indeterminate()
            )
        });
    }
}
#[test]
fn hover_and_selection_motion_request_only_paint_and_eventually_sleep() {
    let (mut r, id) = setup();
    let p = point(&r, id);
    click(&mut r, p);
    for _ in 0..50 {
        let mut input = UiInputCollector::default();
        r.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.05));
    }
    r.scene().with_widget(id, |w| assert!(!w.needs_frame()));
}

#[test]
fn escape_cancels_an_armed_pointer_release() {
    let (mut r, id) = setup();
    let p = point(&r, id);
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut r, &mut input, UiInputKey::Escape, true, false);
    r.pointer_released();
    assert!(changed(&r.update(SIZE), id).is_empty());
    assert!(!checked(&r, id));
}

#[test]
fn moving_focus_away_cancels_an_armed_pointer_release() {
    let (mut r, id) = setup();
    let p = point(&r, id);
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    r.focus_next();
    r.update(SIZE);
    r.pointer_released();
    assert!(changed(&r.update(SIZE), id).is_empty());
    assert!(!checked(&r, id));
}

#[test]
fn physical_tab_moves_focus_before_subsequent_space_activation() {
    let (mut r, id) = setup();
    let p = point(&r, id);
    click(&mut r, p);
    let mut input = UiInputCollector::default();
    key(&mut r, &mut input, UiInputKey::Tab, true, false);
    key(&mut r, &mut input, UiInputKey::Tab, false, false);
    key(&mut r, &mut input, UiInputKey::Space, true, false);
    let f = key(&mut r, &mut input, UiInputKey::Space, false, false);
    assert!(changed(&f, id).is_empty());
    assert!(checked(&r, id));
}
