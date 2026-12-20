//! Explicit Inspector confirmation ordering against the real ProjectSession.
use super::*;

fn field_input(editor: &mut CellEditor, wanted: &str) -> WidgetId {
    let candidates = editor
        .inspector_host
        .ui
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id("ui-row-text")?)))
        .collect::<Vec<_>>();
    candidates
        .into_iter()
        .find_map(|(label, input)| {
            editor
                .declarative
                .runtime()
                .scene()
                .with_widget(label, |widget| {
                    (widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == wanted)
                        .then_some(input)
                })
                .flatten()
        })
        .expect("declared Inspector field")
}

fn candidate(editor: &CellEditor, input: WidgetId) -> (String, Option<String>) {
    editor
        .declarative
        .runtime()
        .scene()
        .with_widget(input, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.error().map(str::to_owned))
        })
        .unwrap()
}

fn submit(input: WidgetId, value: &str) -> eui::UiAction {
    eui::UiAction::new(input, eui::UiActionKind::Submitted)
        .with_value(eui::UiActionValue::Text(value.into()))
}

#[test]
fn same_frame_continuous_fields_report_busy_preserve_candidate_and_save_reopen() {
    let (temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    let outcome = editor.project_controller.ui_create_widget("Label", None);
    settle(&mut editor, Some(outcome));
    let node = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = editor.project_controller.ui_select_node(node);
    settle(&mut editor, Some(outcome));
    let name = field_input(&mut editor, "名称");
    let text = field_input(&mut editor, "文本");
    let before = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let original_text = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes[&node]
        .text
        .clone();
    let mut frame = eui::UiFrame::default();
    frame.actions.extend([
        submit(name, "Login Heading"),
        submit(text, "欢迎登录"),
        submit(name, "Login Heading"),
    ]);
    editor.process_frame(frame, SIZE);
    // process_frame also consumes ready author receipts. The same single
    // submission can therefore still be pending or already accepted here.
    if !editor.project_controller.has_pending_operation() {
        let snapshot = editor.project_controller.ui_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, before + 1);
        let accepted = &snapshot.document.as_ref().unwrap().nodes[&node];
        assert_eq!(accepted.name, "Login Heading");
        assert_eq!(accepted.text, original_text);
    }
    assert_eq!(candidate(&editor, name).0, "Login Heading");
    assert_eq!(candidate(&editor, text).0, "欢迎登录");
    assert!(candidate(&editor, text).1.unwrap().contains("尚未接受"));
    settle(&mut editor, None);
    let snapshot = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(
        snapshot.document_revision,
        before + 1,
        "Enter/blur duplicate is not a second request"
    );
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&node].name,
        "Login Heading"
    );
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&node].text,
        original_text
    );
    assert_eq!(candidate(&editor, text).0, "欢迎登录");
    assert!(
        candidate(&editor, text).1.is_some(),
        "failed confirmation stays visible after another field's Applied"
    );
    let mut frame = eui::UiFrame::default();
    frame.actions.push(submit(text, "欢迎登录"));
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before + 2
    );
    assert_eq!(candidate(&editor, text), ("欢迎登录".into(), None));
    let outcome = editor.project_controller.ui_save();
    settle(&mut editor, Some(outcome));
    drop(editor);
    let mut reopened = app(&temp);
    let outcome = reopened
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temp.path()
                .join("hierarchy.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    let actual = &reopened
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes[&node];
    assert_eq!(actual.name, "Login Heading");
    assert_eq!(actual.text, "欢迎登录");
}

#[test]
fn inspector_applied_is_consumed_after_selection_and_rows_are_removed() {
    let (_temp, mut editor, _asset) = fixture(ProjectAssetTemplate::Ui);
    let outcome = editor.project_controller.ui_create_widget("Label", None);
    settle(&mut editor, Some(outcome));
    let node = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = editor.project_controller.ui_select_node(node);
    settle(&mut editor, Some(outcome));
    let name = field_input(&mut editor, "名称");
    let session = editor.project_controller.automation_session().unwrap();
    let before = editor.project_controller.ui_snapshot().unwrap().clone();
    let before_history = session.history_state().unwrap();
    let before_cursor = session.author_cursor().unwrap();
    // The frame itself polls completed tasks. Hold the real writer so a warm
    // Session cannot finish before selection and the Inspector rows retire.
    let resume = editor.project_controller.pause_writer_for_test();
    let mut frame = eui::UiFrame::default();
    frame
        .actions
        .push(submit(name, "Applied after rows unmount"));
    editor.process_frame(frame, SIZE);
    assert!(editor.project_controller.has_pending_operation());
    let outcome = editor.project_controller.ui_clear_selection();
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    editor.apply_project_outcome(outcome);
    assert!(
        editor
            .declarative
            .runtime()
            .scene()
            .with_widget(name, |_| ())
            .is_none(),
        "retire the actual row before the writer may return Applied"
    );
    assert!(editor.project_controller.has_pending_operation());
    assert_eq!(session.author_cursor().unwrap(), before_cursor);
    assert_eq!(session.history_state().unwrap(), before_history);
    let pending = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(pending.document, before.document);
    assert_eq!(pending.document_revision, before.document_revision);
    resume.send(()).unwrap();
    settle(&mut editor, None);
    let accepted = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(accepted.document_revision, before.document_revision + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len + 1
    );
    if let Some(before) = before_cursor {
        let after = session.author_cursor().unwrap().unwrap();
        assert_eq!(after.session, before.session);
        assert_eq!(after.seq, before.seq + 1);
    }
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&node]
            .name,
        "Applied after rows unmount"
    );
    assert!(
        editor
            .declarative
            .runtime()
            .scene()
            .with_widget(name, |_| ())
            .is_none()
    );
}

#[test]
fn editor_cancel_intent_discards_rejected_candidate_without_a_blur_submission() {
    use super::super::blueprint_tests::{create_asset, open, settle};

    let temp = tempfile::tempdir().unwrap();
    let mut editor = super::super::blueprint_tests::app(&temp);
    let project = editor
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temp.path()
                .join("cancel.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut editor, Some(project));
    let asset = create_asset(&mut editor, ProjectAssetTemplate::Ui);
    open(&mut editor, asset);
    let outcome = editor.project_controller.ui_create_widget("Label", None);
    settle(&mut editor, Some(outcome));
    let node = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = editor.project_controller.ui_select_node(node);
    settle(&mut editor, Some(outcome));
    let name = field_input(&mut editor, "名称");
    let text = field_input(&mut editor, "文本");
    let original = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes[&node]
        .text
        .clone();
    let mut frame = eui::UiFrame::default();
    frame
        .actions
        .extend([submit(name, "Accepted name"), submit(text, "Rejected text")]);
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(candidate(&editor, text).0, "Rejected text");
    let before = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(text);
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    assert_eq!(
        editor.declarative.runtime().scene().focused_widget(),
        Some(text)
    );
    editor
        .author_views
        .set_input_actions(crate::ui_author_view::UiAuthorInputActions {
            author_shortcuts_managed: true,
            cancel: true,
            ..Default::default()
        });
    assert_eq!(editor.author_views.selected_nodes(), vec![node]);
    let mut input_state = UiInputCollector::default();
    input_state.key_input(input::UiInputKey::Escape, true, false);
    let frame = editor.update(&input_state.next_frame_with_delta(None, 0.), SIZE);
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == text && action.kind == eui::UiActionKind::Submitted)
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(editor.author_views.selected_nodes(), vec![node]);
    assert_eq!(candidate(&editor, text), (original, None));
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before
    );
    assert!(!editor.project_controller.has_pending_operation());
}

#[test]
fn inspector_cancel_ignores_preview_canvas_focus() {
    let (_temp, mut editor, _asset) = fixture(ProjectAssetTemplate::Ui);
    editor
        .author_views
        .activate_titlebar_mode(ui_editor_frontend::author_view::UiAuthorMode::Preview);
    editor.refresh_scene_ui();
    let canvas = editor
        .author_views
        .canvas_widget_id(editor.declarative.runtime().scene())
        .unwrap();
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    assert_eq!(
        editor.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
    assert!(
        !editor
            .inspector_host
            .ui
            .cancel_focused_draft(&mut editor.declarative, &editor.author_views)
    );
    assert_eq!(
        editor.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
    assert!(editor.author_views.drain_actions().is_empty());
}

#[test]
fn cancelling_inspector_preserves_a_real_pending_project_request_and_receipt() {
    let (_temp, mut editor, _asset) = fixture(ProjectAssetTemplate::Ui);
    let root = editor
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let outcome = editor.project_controller.ui_select_node(root);
    settle(&mut editor, Some(outcome));
    let name = field_input(&mut editor, "名称");
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(name);
    let frame = editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .update(SIZE, Default::default());
    editor.process_frame(frame, SIZE);
    let session = editor.project_controller.automation_session().unwrap();
    let before = editor.project_controller.ui_snapshot().unwrap().clone();
    let before_history = session.history_state().unwrap();
    let before_cursor = session.author_cursor().unwrap();
    let resume = editor.project_controller.pause_writer_for_test();
    let mut frame = eui::UiFrame::default();
    frame
        .actions
        .push(submit(name, "Pending survives cancellation"));
    editor.process_frame(frame, SIZE);
    assert!(editor.project_controller.has_pending_operation());
    assert!(
        editor
            .inspector_host
            .ui
            .cancel_focused_draft(&mut editor.declarative, &editor.author_views)
    );
    // Advance only Input, keeping the original Project task unconsumed until
    // after the cancellation and its FocusOut have completed.
    let frame = editor.declarative.runtime_mut().scene_mut().update(
        SIZE,
        eui::UiInput {
            cancel: true,
            ..Default::default()
        },
    );
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == name && action.kind == eui::UiActionKind::Submitted)
    );
    editor.process_frame(frame, SIZE);
    assert!(editor.project_controller.has_pending_operation());
    assert!(std::sync::Arc::ptr_eq(
        &session,
        &editor.project_controller.automation_session().unwrap()
    ));
    assert_eq!(session.author_cursor().unwrap(), before_cursor);
    assert_eq!(session.history_state().unwrap(), before_history);
    let pending = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(pending.document, before.document);
    assert_eq!(pending.document_revision, before.document_revision);
    assert_eq!(pending.dirty, before.dirty);
    // Release the same real writer only after cancel and FocusOut have completed.
    resume.send(()).unwrap();
    settle(&mut editor, None);
    let accepted = editor.project_controller.ui_snapshot().unwrap();
    assert_eq!(accepted.document_revision, before.document_revision + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len + 1,
        "cancellation must retain and consume the original confirmed Command once"
    );
    assert_eq!(
        editor
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&root]
            .name,
        "Pending survives cancellation"
    );
}

