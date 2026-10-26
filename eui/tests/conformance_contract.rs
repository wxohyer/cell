//! Typography 取消的有序模型回收回归。
use eui::*;
use math::Vec2;
use std::collections::BTreeMap;
const SIZE: Vec2 = Vec2::new(400., 240.);

#[test]
fn typography_user_cancel_restores_the_bound_model_and_does_not_reappear_on_echo() {
    use input::{UiInputCollector, UiInputKey};
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<Typography id="text" editable="true" bind="text"/>"#,
        "",
        &WidgetFactoryRegistry::new(),
        BTreeMap::from([("text".into(), UiValue::Text("A".into()))]),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap();
    let id = ui.output().id("text").unwrap();
    ui.runtime_mut().update(SIZE);
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Typography>()
            .unwrap()
            .set_editing(true);
    });
    ui.runtime_mut().focus_widget(id);
    ui.runtime_mut().update(SIZE);
    let mut input = UiInputCollector::default();
    input.commit_text("X");
    let preview = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&preview);
    assert_eq!(ui.view_model()["text"], UiValue::Text("AX".into()));
    input.key_input(UiInputKey::Escape, true, false);
    let cancelled = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    assert_eq!(
        cancelled
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Cancelled)
            .count(),
        1
    );
    assert!(!cancelled.actions.iter().any(|a| matches!(
        a.kind,
        UiActionKind::ValueChanged | UiActionKind::Submitted | UiActionKind::EditConfirmed
    )));
    ui.capture_bindings(&cancelled);
    assert_eq!(ui.view_model()["text"], UiValue::Text("A".into()));
    ui.apply_bindings();
    ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            let typography = widget.as_any().downcast_ref::<Typography>().unwrap();
            assert_eq!(typography.text_content(), "A");
            assert!(!typography.is_editing());
        })
        .unwrap();
    // A fresh edit still confirms once after the cancelled lease has retired.
    input.key_input(UiInputKey::Escape, false, false);
    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Typography>()
            .unwrap()
            .set_editing(true);
    });
    input.commit_text("Y");
    let fresh = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&fresh);
    input.key_input(UiInputKey::Enter, true, false);
    let confirmed = ui
        .runtime_mut()
        .update_with_input(SIZE, &input.next_frame_with_delta(None, 0.));
    ui.capture_bindings(&confirmed);
    assert_eq!(
        confirmed
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Submitted)
            .count(),
        1
    );
    assert_eq!(ui.view_model()["text"], UiValue::Text("AY".into()));
}
