//! Real Input cancellation of a library field against the owning ProjectSession.
use super::blueprint_tests::{fixture, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use blueprint_editor::{NodeProperty, NodeTemplate};
use input::{UiInputCollector, UiInputKey};

const SIZE: Vec2 = Vec2::new(1440.0, 1000.0);

fn field_input(editor: &mut CellEditor, wanted: &str) -> WidgetId {
    let candidates = editor
        .inspector_host
        .blueprint
        .outputs_mut()
        .into_iter()
        .filter_map(|row| {
            Some((
                row.id("blueprint-row-label")?,
                row.id("blueprint-row-text")?,
            ))
        })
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
        .expect("declared library Inspector input")
}

fn text(editor: &CellEditor, id: WidgetId) -> String {
    editor
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
}

fn focus(editor: &mut CellEditor, id: WidgetId) -> eui::UiFrame {
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(id);
    editor.update(&Default::default(), SIZE)
}

fn type_value(editor: &mut CellEditor, id: WidgetId, value: &str) {
    let frame = focus(editor, id);
    editor.process_frame(frame, SIZE);
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TextInput>()
                .unwrap()
                .select_all();
        });
    let mut input = UiInputCollector::default();
    input.insert_text(value);
    let frame = editor.update(&input.next_frame_with_delta(None, 0.0), SIZE);
    editor.process_frame(frame, SIZE);
    assert_eq!(text(editor, id), value);
}

#[test]
fn escape_cancels_library_input_without_author_changes_or_delayed_blur_submission() {
    let (_temp, mut editor, _asset) = fixture();
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .unwrap()
        .clone();
    let context = editor.project_controller.blueprint_edit_context().unwrap();
    editor.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(300.0, 80.0),
        },
    });
    settle(&mut editor, None);
    let node = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::LibraryCall)
        .unwrap()
        .id;
    editor.select_blueprint_nodes_from_ui(vec![node], Some(node));
    settle(&mut editor, None);
    assert!(editor.tool_view_visible("properties"));
    let saved = editor.project_controller.save_project();
    settle(&mut editor, Some(saved));
    let input = field_input(&mut editor, "t");
    let other = field_input(&mut editor, "a");
    let before = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .clone();
    assert!(
        !before.dirty,
        "explicit save establishes a clean cancellation baseline"
    );
    let before_graph = before.document.to_graph_data().unwrap();
    let session = editor.project_controller.automation_session().unwrap();
    let before_history = editor.project_controller.document_history_for_test();
    let before_cursor = session.author_cursor().unwrap();
    assert_eq!(text(&editor, input), "0.5");

    type_value(&mut editor, input, "0.75");
    assert!(
        editor
            .inspector_host
            .blueprint
            .has_unconfirmed_draft(editor.declarative.runtime().scene())
    );
    assert!(!editor.project_controller.has_pending_operation());
    assert_eq!(session.author_cursor().unwrap(), before_cursor);
    assert_eq!(
        editor.project_controller.document_history_for_test(),
        before_history
    );

    let mut keyboard = UiInputCollector::default();
    keyboard.key_input(UiInputKey::Escape, true, false);
    let frame = editor.update(&keyboard.next_frame_with_delta(None, 0.0), SIZE);
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == input && action.kind == eui::UiActionKind::Submitted)
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(text(&editor, input), "0.5");
    assert!(
        !editor
            .inspector_host
            .blueprint
            .has_unconfirmed_draft(editor.declarative.runtime().scene())
    );

    // A real FocusOut after cancellation cannot revive the old typed value.
    let frame = focus(&mut editor, other);
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == input && action.kind == eui::UiActionKind::Submitted)
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    let after = editor.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.edit_cursor, before.edit_cursor);
    assert_eq!(after.dirty, before.dirty);
    assert_eq!(after.document.to_graph_data().unwrap(), before_graph);
    assert_eq!(session.author_cursor().unwrap(), before_cursor);
    assert_eq!(
        editor.project_controller.document_history_for_test(),
        before_history
    );
    assert!(!editor.project_controller.has_pending_operation());

    // Suppression belongs only to the cancelled edit. A fresh edit still
    // confirms exactly once on ordinary blur through the same author Command.
    type_value(&mut editor, input, "0.25");
    let frame = focus(&mut editor, other);
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    let after = editor.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.document_revision, before.document_revision + 1);
    assert_eq!(
        editor
            .project_controller
            .document_history_for_test()
            .undo_len,
        before_history.undo_len + 1
    );
    assert!(after.dirty);
    let NodeProperty::LibraryCall(property) = &after.document.node(node).unwrap().property else {
        unreachable!()
    };
    assert_eq!(property.input_overrides.len(), 1);
    assert_eq!(
        property.input_overrides.values().next(),
        Some(&blueprint_editor::AuthorValue::Number(0.25))
    );
}
