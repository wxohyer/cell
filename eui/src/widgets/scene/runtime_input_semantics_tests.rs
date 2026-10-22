use super::*;
use crate::{
    Checkbox, InputNumber, Panel, SemanticsAction, SemanticsActionRequest, Slider, Switch,
    UiActionKind, UiActionValue,
};
#[test]
fn runtime_stock_semantic_bool_activate_and_numeric_value_use_canonical_actions() {
    let mut root = Panel::new();
    root.set_padding(0.);
    let checkbox = root.push(Checkbox::new("Bool"));
    let switch = root.push(Switch::new());
    let mut slider = Slider::new(0., 1.);
    slider.set_step(Some(0.5));
    let slider = root.push(slider);
    let number = root.push(InputNumber::new());
    let mut scene = UiScene::new(root);
    let size = Vec2::new(400., 400.);
    scene.update(size, UiInput::default());
    for id in [checkbox, switch] {
        let frame = scene.update_with_semantics_action(
            size,
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            SemanticsActionRequest {
                target: id,
                action: SemanticsAction::Activate,
            },
        );
        assert_eq!(frame.actions.len(), 1);
        assert_eq!(frame.actions[0].kind, UiActionKind::ValueChanged);
        assert_eq!(frame.actions[0].value, UiActionValue::Bool(true));
    }
    for (id, text, value) in [(slider, "0.7", 0.5), (number, "12.3456789", 12.3456789)] {
        let frame = scene.update_with_semantics_action(
            size,
            UiInput {
                window_focused: Some(true),
                ..Default::default()
            },
            SemanticsActionRequest {
                target: id,
                action: SemanticsAction::SetValue(text.into()),
            },
        );
        if id == number {
            assert_eq!(
                frame.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
                vec![
                    UiActionKind::EditStarted,
                    UiActionKind::ValueChanged,
                    UiActionKind::EditConfirmed
                ]
            );
        } else {
            assert_eq!(
                frame.actions.iter().map(|a| a.kind).collect::<Vec<_>>(),
                vec![
                    UiActionKind::EditStarted,
                    UiActionKind::ValueChanged,
                    UiActionKind::Completed,
                    UiActionKind::EditConfirmed
                ]
            );
        }
        let changed = frame
            .actions
            .iter()
            .find(|a| a.kind == UiActionKind::ValueChanged)
            .unwrap();
        assert_eq!(changed.value, UiActionValue::Number(value));
    }
    let frame = scene.update_with_semantics_action(
        size,
        UiInput::default(),
        SemanticsActionRequest {
            target: number,
            action: SemanticsAction::SetValue("NaN".into()),
        },
    );
    assert!(frame.actions.is_empty());
}
