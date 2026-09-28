//! Preview clipboard commands follow the same canonical Host input stream.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::project_controller::ProjectAssetTemplate;
use cell_semantics::SemanticValue;
use eui::{ClipboardOperation, ClipboardStatus, SemanticsAction, SemanticsActionRequest};
use ui_editor::author_commands::UiPropertyEdit;
use ui_editor_frontend::author_view::UiAuthorMode;
const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn target(app: &CellEditor) -> WidgetId {
    fn find(node: &eui::SemanticsNode) -> Option<WidgetId> {
        if node.semantics.role == eui::SemanticsRole::TextInput
            && node.semantics.label.as_deref() == Some("clipboard-preview")
        {
            return Some(node.id);
        }
        node.children.iter().find_map(find)
    }
    find(&app.declarative.runtime().scene().semantics_tree().unwrap()).unwrap()
}
fn fixture_input(
    password: bool,
) -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    ui_editor::UiNodeId,
) {
    let (temporary, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let created = app.project_controller.ui_create_widget("TextInput", None);
    settle(&mut app, Some(created));
    let source = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "TextInput")
        .unwrap()
        .id;
    let configured = app.project_controller.ui_set_properties(vec![
        UiPropertyEdit {
            node: source,
            property: "attribute.placeholder".into(),
            value: SemanticValue::Text("clipboard-preview".into()),
        },
        UiPropertyEdit {
            node: source,
            property: "attribute.password".into(),
            value: SemanticValue::Text(password.to_string()),
        },
    ]);
    settle(&mut app, Some(configured));
    let views = app.editor_documents.active_ui_views().unwrap();
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    views.invalidate_changed_views(app.declarative.runtime_mut().scene_mut());
    settle(&mut app, None);
    let mut input = input::UiInputCollector::default();
    input.focus_gained();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    let id = target(&app);
    app.declarative
        .runtime_mut()
        .perform_semantics_action_after_input(
            SemanticsActionRequest {
                target: id,
                action: SemanticsAction::SetValue("x".into()),
            },
            0,
        );
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    let mut caret = input::UiInputCollector::default();
    caret.key_input(input::UiInputKey::ArrowRight, true, false);
    caret.key_input(input::UiInputKey::ArrowRight, false, false);
    let frame = app.update(&caret.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    assert!(app.clipboard_context().is_some());
    assert!(app.clipboard_context().unwrap().2.selected_text.is_none());
    (temporary, app, asset, source)
}
fn command(
    app: &mut CellEditor,
    command: input::UiInputCommand,
    text: Option<&str>,
) -> eui::UiFrame {
    let mut input = input::InputManager::new();
    input.clipboard_command(command, text.map(str::to_owned));
    let input = input.next_frame_with_delta(0.);
    app.process_input(&input, SIZE);
    app.update(input.ui(), SIZE)
}
fn value(app: &CellEditor, source: ui_editor::UiNodeId) -> Option<String> {
    app.editor_documents
        .active_ui_views()
        .unwrap()
        .observe_preview_automation()
        .unwrap()
        .nodes
        .into_iter()
        .find(|node| node.source == source)
        .unwrap()
        .semantics
        .value
}

#[test]
fn delivered_browser_payload_pastes_inline_into_real_preview_and_not_author() {
    let (_temporary, mut app, _, source) = fixture_input(false);
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    assert_eq!(value(&app, source).as_deref(), Some("x"));
    let frame = command(&mut app, input::UiInputCommand::Paste, Some("DOM粘贴"));
    assert!(
        frame.clipboard_requests.is_empty(),
        "delivered browser text must not request a second platform read"
    );
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|report| report.operation == Some(ClipboardOperation::Paste)
                && report.status == ClipboardStatus::Applied),
        "{:?}",
        frame.clipboard_reports
    );
    app.process_frame(frame, SIZE);
    assert_eq!(value(&app, source).as_deref(), Some("xDOM粘贴"));
    assert_eq!(session.history_state().unwrap(), history);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document, before.document);
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.dirty, before.dirty);
}

#[test]
fn native_async_completion_returns_to_inner_scene_once() {
    let (_temporary, mut app, _, source) = fixture_input(false);
    let before = app.clipboard_context().unwrap();
    let mut frame = command(&mut app, input::UiInputCommand::Paste, None);
    assert_eq!(frame.clipboard_requests.len(), 1);
    let request = frame.clipboard_requests.remove(0);
    assert_eq!(request.session, before.0);
    assert_eq!(request.target, Some(before.1));
    app.process_frame(frame, SIZE);
    app.complete_clipboard(request.completion(Ok(Some("原生粘贴".into()))));
    let frame = app.update(&Default::default(), SIZE);
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied),
        "{:?}",
        frame.clipboard_reports
    );
    app.process_frame(frame, SIZE);
    assert_eq!(value(&app, source).as_deref(), Some("x原生粘贴"));
    let frame = app.update(&Default::default(), SIZE);
    assert!(frame.clipboard_reports.is_empty());
    app.process_frame(frame, SIZE);
}

#[test]
fn password_accepts_inline_and_async_paste_without_export_or_author_write() {
    let (_temporary, mut app, _, source) = fixture_input(true);
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    assert!(value(&app, source).is_none());
    let context = app.clipboard_context().unwrap();
    assert!(context.2.can_paste && !context.2.can_cut && context.2.selected_text.is_none());
    let frame = command(&mut app, input::UiInputCommand::Paste, Some("仅运行密码"));
    assert!(frame.clipboard_requests.is_empty());
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied)
    );
    app.process_frame(frame, SIZE);
    let inline_revision = app.clipboard_context().unwrap().1.edit_revision;
    assert_ne!(inline_revision, context.1.edit_revision);
    let mut frame = command(&mut app, input::UiInputCommand::Paste, None);
    assert_eq!(frame.clipboard_requests.len(), 1);
    let request = frame.clipboard_requests.remove(0);
    app.process_frame(frame, SIZE);
    app.complete_clipboard(request.completion(Ok(Some("异步秘密".into()))));
    let frame = app.update(&Default::default(), SIZE);
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied)
    );
    app.process_frame(frame, SIZE);
    assert_ne!(
        app.clipboard_context().unwrap().1.edit_revision,
        inline_revision
    );
    for operation in [
        input::UiInputCommand::SelectAll,
        input::UiInputCommand::Copy,
        input::UiInputCommand::Cut,
    ] {
        let frame = command(&mut app, operation, None);
        assert!(frame.clipboard_requests.is_empty());
        app.process_frame(frame, SIZE);
    }
    assert!(app.clipboard_context().unwrap().2.selected_text.is_none());
    assert!(value(&app, source).is_none());
    assert!(!format!("{:?}", app.declarative.runtime().scene().semantics_tree()).contains("秘密"));
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(
        app.project_controller.ui_snapshot().unwrap().document,
        before.document
    );
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before.document_revision
    );
}

#[test]
fn async_preview_paste_cannot_target_a_different_document() {
    let (_temporary, mut app, _, _) = fixture_input(false);
    let mut frame = command(&mut app, input::UiInputCommand::Paste, None);
    let request = frame.clipboard_requests.remove(0);
    app.process_frame(frame, SIZE);
    let other = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, other);
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    app.complete_clipboard(request.completion(Ok(Some("retired".into()))));
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.project_controller.ui_snapshot().unwrap().document,
        before.document
    );
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before.document_revision
    );
}

#[test]
fn blurred_host_rejects_inline_and_old_async_preview_paste() {
    let (_temporary, mut app, _, source) = fixture_input(false);
    let mut frame = command(&mut app, input::UiInputCommand::Paste, None);
    let request = frame.clipboard_requests.remove(0);
    app.process_frame(frame, SIZE);
    let mut input = input::UiInputCollector::default();
    input.focus_lost();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    assert!(!app.declarative.runtime().scene().is_window_focused());
    assert!(app.clipboard_context().is_none());
    let frame = command(&mut app, input::UiInputCommand::Paste, Some("blurred"));
    assert!(frame.clipboard_requests.is_empty());
    assert!(
        !frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied)
    );
    app.process_frame(frame, SIZE);
    app.complete_clipboard(request.completion(Ok(Some("old async".into()))));
    let frame = app.update(&Default::default(), SIZE);
    assert!(
        !frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied)
    );
    app.process_frame(frame, SIZE);
    assert_eq!(value(&app, source).as_deref(), Some("x"));
}

#[test]
fn transient_zero_arrangement_preserves_clipboard_lease_but_hidden_canvas_rejects_input() {
    let (_temporary, mut app, _, source) = fixture_input(false);
    let views = app.editor_documents.active_ui_views().unwrap();
    let canvas = views
        .canvas_widget_id(app.declarative.runtime().scene())
        .unwrap();
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(canvas, |w| w.bounds())
        .unwrap();
    let before = app.clipboard_context().unwrap();
    let mut frame = command(&mut app, input::UiInputCommand::Paste, None);
    let request = frame.clipboard_requests.remove(0);
    app.process_frame(frame, SIZE);
    let observed = views.observe_preview_automation().unwrap();
    let node = observed
        .nodes
        .iter()
        .find(|node| node.source == source)
        .unwrap();
    let target = ui_editor_frontend::author_preview::automation::PreviewAutomationTarget {
        generation: observed.generation.clone(),
        source,
        target: node.target,
    };
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(canvas, |w| {
            w.arrange_in_slot(math::Rect::from_min_max(bounds.min, bounds.min))
        });
    assert!(views.clipboard_context().is_none());
    assert!(
        views
            .perform_preview_automation(&target, SemanticsAction::SetValue("hidden".into()), true)
            .is_err()
    );
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(canvas, |w| w.arrange_in_slot(bounds));
    let restored = app.clipboard_context().unwrap();
    assert_eq!(restored.0, before.0);
    assert_eq!(
        restored.1, before.1,
        "a temporary zero slot must not deactivate inner OS focus or retire the clipboard lease"
    );
    app.complete_clipboard(request.completion(Ok(Some("survived".into()))));
    let frame = app.update(&Default::default(), SIZE);
    assert!(
        frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied)
    );
    app.process_frame(frame, SIZE);
    assert_eq!(value(&app, source).as_deref(), Some("xsurvived"));
}

#[test]
fn nonzero_canvas_resize_retires_old_async_clipboard_target() {
    let (_temporary, mut app, _, source) = fixture_input(false);
    let mut frame = command(&mut app, input::UiInputCommand::Paste, None);
    let request = frame.clipboard_requests.remove(0);
    app.process_frame(frame, SIZE);
    let resized = SIZE - Vec2::new(120., 100.);
    let frame = app.update(&Default::default(), resized);
    app.process_frame(frame, resized);
    app.complete_clipboard(request.completion(Ok(Some("stale geometry".into()))));
    let frame = app.update(&Default::default(), resized);
    assert!(
        !frame
            .clipboard_reports
            .iter()
            .any(|report| report.status == ClipboardStatus::Applied)
    );
    app.process_frame(frame, resized);
    assert_eq!(value(&app, source).as_deref(), Some("x"));
}
