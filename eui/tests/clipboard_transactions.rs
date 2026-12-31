use eui::*;
use input::{UiInputCollector, UiInputCommand};
use math::Vec2;
const SIZE: Vec2 = Vec2::new(500.0, 180.0);

fn setup() -> (UiRuntime, WidgetId, WidgetId) {
    let mut root = VBox::new();
    let mut editor = TextInput::new();
    editor.set_text("hello世界");
    let first = root.push(editor);
    let second = root.push(TextInput::new());
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.focus_widget(first);
    runtime.update(SIZE);
    command(&mut runtime, UiInputCommand::SelectAll);
    (runtime, first, second)
}
fn command(runtime: &mut UiRuntime, command: UiInputCommand) -> UiFrame {
    let mut input = UiInputCollector::default();
    input.command(command);
    runtime.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.0))
}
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
fn complete(
    runtime: &mut UiRuntime,
    request: &ClipboardRequest,
    result: Result<Option<String>, ClipboardFailure>,
) -> UiFrame {
    runtime
        .scene_mut()
        .complete_clipboard(request.completion(result));
    runtime.update(SIZE)
}

#[test]
fn synchronous_offer_rechecks_ancestors_and_active_page_before_update() {
    for mutation in ["hidden", "collapsed", "disabled", "inactive", "removed"] {
        let mut editor = TextInput::new();
        editor.set_text("hello世界");
        let id = editor.id();
        let mut tabs = TabView::new();
        let tabs_id = tabs.id();
        tabs.push_with_widget("editor", editor);
        let other = tabs.push_with_widget("other", TextInput::new());
        let mut root = Visibility::new(WidgetVisibility::Visible);
        let root_id = root.id();
        root.set_child(Box::new(tabs));
        let mut runtime = UiRuntime::new(UiScene::new(root));
        runtime.focus_widget(id);
        runtime.update(SIZE);
        command(&mut runtime, UiInputCommand::SelectAll);
        let request = command(&mut runtime, UiInputCommand::Cut)
            .clipboard_requests
            .remove(0);
        assert_eq!(runtime.scene().clipboard_offer().unwrap().0.widget, id);
        let scene = runtime.scene_mut();
        match mutation {
            "removed" => scene.with_widget_mut_as::<Visibility, _>(root_id, |root| {
                root.set_child(Box::new(TextInput::new()));
            }),
            "hidden" | "collapsed" => scene.with_widget_mut_as::<Visibility, _>(root_id, |root| {
                root.set_visibility(if mutation == "hidden" {
                    WidgetVisibility::Hidden
                } else {
                    WidgetVisibility::Collapsed
                });
            }),
            _ => scene.with_widget_mut_preserving_structure_as::<TabView, _>(tabs_id, |tabs| {
                if mutation == "disabled" {
                    tabs.set_enabled(false);
                } else {
                    tabs.set_active(other);
                }
            }),
        }
        .unwrap();
        assert!(scene.clipboard_offer().is_none(), "{mutation}");
        let frame = complete(&mut runtime, &request, Ok(None));
        assert_eq!(
            frame.clipboard_reports[0].status,
            ClipboardStatus::Rejected(ClipboardRejection::StaleTarget)
        );
        if mutation != "removed" {
            assert_eq!(text(&runtime, id), "hello世界");
        }
    }
}

#[test]
fn synchronous_offer_survives_unrelated_edits_and_observes_readonly() {
    let (mut runtime, first, second) = setup();
    let scene = runtime.scene_mut();
    let before = scene.clipboard_offer().unwrap();
    scene.with_widget_mut_as::<TextInput, _>(second, |w| w.set_text("other"));
    assert_eq!(scene.clipboard_offer().unwrap(), before);
    scene.with_widget_mut_as::<TextInput, _>(first, |w| w.set_read_only(true));
    let (_, snapshot) = scene.clipboard_offer().unwrap();
    assert_eq!(snapshot.selected_text.as_deref(), Some("hello世界"));
    assert!(!snapshot.can_cut && !snapshot.can_paste);
}

#[test]
fn cut_waits_for_success_and_duplicate_completion_cannot_delete_again() {
    let (mut runtime, first, _) = setup();
    let frame = command(&mut runtime, UiInputCommand::Cut);
    let request = &frame.clipboard_requests[0];
    assert_eq!(request.text.as_deref(), Some("hello世界"));
    assert_eq!(text(&runtime, first), "hello世界");
    assert!(frame.actions.is_empty());
    let frame = complete(&mut runtime, request, Ok(None));
    assert_eq!(text(&runtime, first), "");
    assert_eq!(frame.clipboard_reports[0].status, ClipboardStatus::Applied);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::ValueChanged)
            .count(),
        1
    );
    runtime.insert_text("new");
    runtime.update(SIZE);
    let duplicate = complete(&mut runtime, request, Ok(None));
    assert_eq!(text(&runtime, first), "new");
    assert_eq!(
        duplicate.clipboard_reports[0].status,
        ClipboardStatus::Rejected(ClipboardRejection::UnknownRequest)
    );
}

#[test]
fn failed_cut_keeps_text_and_selection_and_reports_the_platform_failure() {
    for error in [
        ClipboardFailure::Unavailable,
        ClipboardFailure::PermissionDenied,
        ClipboardFailure::Platform("write failed".into()),
    ] {
        let (mut runtime, first, _) = setup();
        let request = command(&mut runtime, UiInputCommand::Cut)
            .clipboard_requests
            .remove(0);
        let frame = complete(&mut runtime, &request, Err(error.clone()));
        assert_eq!(text(&runtime, first), "hello世界");
        assert_eq!(
            runtime
                .scene()
                .with_widget(first, |w| w.clipboard_snapshot().unwrap().selected_text),
            Some(Some("hello世界".into()))
        );
        assert!(frame.actions.is_empty());
        assert_eq!(
            frame.clipboard_reports[0].status,
            ClipboardStatus::Failed(error)
        );
    }
}

#[test]
fn late_paste_rejects_focus_away_and_back_and_pending_input_edits() {
    for focus_change in [false, true] {
        let (mut runtime, first, second) = setup();
        let request = command(&mut runtime, UiInputCommand::Paste)
            .clipboard_requests
            .remove(0);
        if focus_change {
            runtime.focus_widget(second);
            runtime.focus_widget(first);
        } else {
            runtime.insert_text("new");
        }
        let frame = complete(&mut runtime, &request, Ok(Some("late".into())));
        assert_eq!(
            text(&runtime, first),
            if focus_change { "hello世界" } else { "new" }
        );
        assert_eq!(text(&runtime, second), "");
        assert_eq!(
            frame.clipboard_reports[0].status,
            ClipboardStatus::Rejected(ClipboardRejection::StaleTarget)
        );
    }
}

#[test]
fn lease_rejects_selection_changes_readonly_disabled_and_window_rebinding() {
    for mutation in 0..4 {
        let (mut runtime, first, _) = setup();
        let request = command(&mut runtime, UiInputCommand::Cut)
            .clipboard_requests
            .remove(0);
        if mutation == 3 {
            runtime.scene_mut().reset_clipboard_session();
        } else {
            runtime.scene_mut().with_widget_mut(first, |w| {
                let editor = w.as_any_mut().downcast_mut::<TextInput>().unwrap();
                match mutation {
                    0 => {
                        editor.set_cursor(0);
                        editor.select_all();
                    }
                    1 => editor.set_read_only(true),
                    _ => editor.set_enabled(false),
                }
            });
        }
        let frame = complete(&mut runtime, &request, Ok(None));
        assert_eq!(text(&runtime, first), "hello世界");
        assert!(matches!(
            frame.clipboard_reports[0].status,
            ClipboardStatus::Rejected(_)
        ));
    }
}

#[test]
fn copy_captures_text_and_readonly_editor_never_emits_a_destructive_request() {
    let (mut runtime, first, _) = setup();
    runtime.scene_mut().with_widget_mut(first, |w| {
        w.as_any_mut()
            .downcast_mut::<TextInput>()
            .unwrap()
            .set_read_only(true)
    });
    let request = command(&mut runtime, UiInputCommand::Cut)
        .clipboard_requests
        .remove(0);
    assert_eq!(request.operation, ClipboardOperation::Copy);
    assert!(
        command(&mut runtime, UiInputCommand::Paste)
            .clipboard_requests
            .is_empty()
    );
    let frame = complete(&mut runtime, &request, Ok(None));
    assert_eq!(frame.clipboard_reports[0].status, ClipboardStatus::Copied);
    assert_eq!(text(&runtime, first), "hello世界");
}

#[test]
fn paste_success_empty_payload_and_invalid_result_have_distinct_outcomes() {
    let (mut runtime, first, _) = setup();
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    let frame = complete(&mut runtime, &request, Ok(Some("你好\nworld".into())));
    assert_eq!(text(&runtime, first), "你好world");
    assert_eq!(frame.clipboard_reports[0].status, ClipboardStatus::Applied);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    assert_eq!(
        complete(&mut runtime, &request, Ok(None)).clipboard_reports[0].status,
        ClipboardStatus::Failed(ClipboardFailure::InvalidResponse)
    );
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    assert_eq!(
        complete(&mut runtime, &request, Ok(Some(String::new()))).clipboard_reports[0].status,
        ClipboardStatus::Applied
    );
}

#[test]
fn empty_clipboard_read_does_not_replace_or_clear_a_selection() {
    let (mut runtime, first, _) = setup();
    let request = command(&mut runtime, UiInputCommand::Paste).clipboard_requests.remove(0);
    let frame = complete(&mut runtime, &request, Ok(Some(String::new())));
    assert_eq!(text(&runtime, first), "hello世界");
    assert!(frame.actions.is_empty());
    assert_eq!(
        runtime.scene().with_widget(first, |w| w.clipboard_snapshot().unwrap().selected_text),
        Some(Some("hello世界".into())),
    );
}

#[test]
fn independent_windows_cannot_consume_each_others_completion() {
    let (mut first, _, _) = setup();
    let (mut second, second_editor, _) = setup();
    let request = command(&mut first, UiInputCommand::Cut)
        .clipboard_requests
        .remove(0);
    let frame = complete(&mut second, &request, Ok(None));
    assert_eq!(text(&second, second_editor), "hello世界");
    assert_eq!(
        frame.clipboard_reports[0].status,
        ClipboardStatus::Rejected(ClipboardRejection::UnknownRequest)
    );
    assert_eq!(
        complete(&mut first, &request, Ok(None)).clipboard_reports[0].status,
        ClipboardStatus::Applied
    );
}

#[test]
fn window_deactivation_and_ime_composition_invalidate_pending_paste() {
    for blur in [false, true] {
        let (mut runtime, first, _) = setup();
        let request = command(&mut runtime, UiInputCommand::Paste)
            .clipboard_requests
            .remove(0);
        let mut collector = UiInputCollector::default();
        if blur {
            collector.focus_lost();
            collector.focus_gained();
        } else {
            collector.preedit_text("拼音", Some((0, 6)));
        }
        runtime
            .scene_mut()
            .complete_clipboard(request.completion(Ok(Some("late".into()))));
        let frame = runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.0));
        assert_eq!(text(&runtime, first), "hello世界");
        assert_eq!(
            frame.clipboard_reports[0].status,
            ClipboardStatus::Rejected(ClipboardRejection::StaleTarget)
        );
    }
}

#[test]
fn autocomplete_paste_notifies_its_wrapper_once_without_replaying_input() {
    let editor = AutoComplete::new();
    let outer = editor.id();
    let inner = editor.input_id();
    let mut runtime = UiRuntime::new(UiScene::new(editor));
    runtime.focus_widget(inner);
    runtime.update(SIZE);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    let frame = complete(&mut runtime, &request, Ok(Some("pasted".into())));
    for source in [inner, outer] {
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == source && a.kind == UiActionKind::ValueChanged)
                .count(),
            1
        );
    }
    assert!(runtime.update(SIZE).actions.is_empty());
    assert_eq!(
        runtime.scene().with_widget(outer, |w| w
            .as_any()
            .downcast_ref::<AutoComplete>()
            .unwrap()
            .text()
            .to_owned()),
        Some("pasted".into())
    );
}

#[test]
fn oldest_unresolved_requests_are_bounded_and_cannot_mutate_on_late_success() {
    let (mut runtime, first, _) = setup();
    let request = command(&mut runtime, UiInputCommand::Cut)
        .clipboard_requests
        .remove(0);
    for _ in 0..64 {
        runtime.scene_mut().request_clipboard_copy("bounded".into());
    }
    let frame = complete(&mut runtime, &request, Ok(None));
    assert_eq!(text(&runtime, first), "hello世界");
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|report| report.id == request.id
                && report.status == ClipboardStatus::Rejected(ClipboardRejection::Superseded))
    );
}

#[test]
fn numeric_and_typography_editors_accept_confirmed_paste_through_the_same_host_contract() {
    let mut number = InputNumber::new();
    number.set_value(12.0);
    let id = number.id();
    let mut runtime = UiRuntime::new(UiScene::new(number));
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    complete(&mut runtime, &request, Ok(Some("3".into())));
    runtime.submit_text();
    runtime.update(SIZE);
    assert_eq!(
        runtime.scene().with_widget(id, |w| w
            .as_any()
            .downcast_ref::<InputNumber>()
            .unwrap()
            .value()),
        Some(123.0)
    );

    let mut label = Typography::text("before");
    label.set_editable(Some(TypographyEditable::default()));
    label.set_editing(true);
    let id = label.id();
    let mut runtime = UiRuntime::new(UiScene::new(label));
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let request = command(&mut runtime, UiInputCommand::Paste)
        .clipboard_requests
        .remove(0);
    let frame = complete(&mut runtime, &request, Ok(Some(" after".into())));
    assert!(frame.actions.iter().any(|action| action.source == id
        && action.kind == UiActionKind::ValueChanged
        && action.value == UiActionValue::Text("before after".into())));
}

#[test]
fn removing_the_editor_rejects_the_pending_cut() {
    let (mut runtime, first, second) = setup();
    let request = command(&mut runtime, UiInputCommand::Cut)
        .clipboard_requests
        .remove(0);
    let root = runtime.scene().root().id();
    runtime.scene_mut().with_widget_mut(root, |w| {
        w.as_any_mut()
            .downcast_mut::<VBox>()
            .unwrap()
            .remove_child(first)
    });
    let frame = complete(&mut runtime, &request, Ok(None));
    assert!(runtime.scene().with_widget(first, |_| ()).is_none());
    assert_eq!(text(&runtime, second), "");
    assert!(matches!(
        frame.clipboard_reports[0].status,
        ClipboardStatus::Rejected(_)
    ));
}
