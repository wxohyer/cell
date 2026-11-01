//! Final Run projection follows real input cancellation without relaxing batch execution.
use super::application_run::AuthorStartGate;
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use crate::titlebar_toolbar::{PrimaryAction, TitlebarToolbar};
use blueprint_editor::NodeTemplate;
use eui::UiAction;
use input::{UiInputCollector, UiInputCommand, UiInputKey};

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn text_fixture(ui_owner: bool) -> (tempfile::TempDir, CellEditor, WidgetId, WidgetId) {
    let (temporary, mut app, _) = fixture();
    let (rows, label_key, input_key, wanted, run_action) = if ui_owner {
        let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
        let outcome = app.project_controller.save_project();
        settle(&mut app, Some(outcome));
        open(&mut app, asset);
        let snapshot = app.project_controller.ui_snapshot().unwrap();
        let root = snapshot.document.as_ref().unwrap().root;
        let context = app
            .project_controller
            .ui_resource_author_context_result()
            .expect("UI author context must be authorized")
            .expect("UI author context must be ready");
        assert_eq!(context.asset, asset);
        assert_eq!(context.node, root);
        assert_eq!(context.edit_cursor, snapshot.edit_cursor);
        let outcome = app.project_controller.ui_select_node(root);
        settle(&mut app, Some(outcome));
        // The ordinary UI name field exercises the same gate and retained Run
        // menu without requiring an unrelated behavior-handler producer.
        (
            app.ui_inspector_rows.outputs_mut(),
            "ui-row-label",
            "ui-row-text",
            "名称",
            PrimaryAction::UiTest,
        )
    } else {
        let context = app.project_controller.blueprint_edit_context().unwrap();
        app.apply_blueprint_action(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Create {
                template: NodeTemplate::FormatText,
                position: Vec2::new(320., 100.),
            },
        });
        settle(&mut app, None);
        let node = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::FormatText)
            .unwrap()
            .id;
        let outcome = app.project_controller.blueprint_select_node(Some(node));
        settle(&mut app, Some(outcome));
        (
            app.blueprint_inspector_rows.outputs_mut(),
            "blueprint-row-label",
            "blueprint-row-text",
            "值",
            PrimaryAction::BlueprintRun,
        )
    };
    let scene = app.declarative.runtime().scene();
    let field = rows
        .into_iter()
        .find_map(|row| {
            let label = row.id(label_key)?;
            let is_value = scene
                .with_widget(label, |widget| {
                    widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == wanted
                })
                .unwrap_or(false);
            is_value.then(|| row.id(input_key).unwrap())
        })
        .expect("current owner Inspector text input");
    let toolbar = app.editor_titlebar.as_ref().unwrap().0;
    let run = scene
        .with_widget(toolbar, |widget| {
            widget
                .as_any()
                .downcast_ref::<TitlebarToolbar>()
                .unwrap()
                .action_id(run_action)
                .unwrap()
        })
        .unwrap();
    (temporary, app, field, run)
}

fn author(app: &CellEditor) -> (Vec<u8>, u64, u64, bool) {
    if let Some(snapshot) = app.project_controller.ui_snapshot() {
        return (
            ui_editor::UiProjectAdapter::new()
                .encode_layout(snapshot.document.as_ref().unwrap())
                .unwrap(),
            snapshot.edit_cursor.unwrap().seq,
            snapshot.document_revision,
            snapshot.dirty,
        );
    }
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    (
        serde_json::to_vec(snapshot.author_definition.as_deref().unwrap()).unwrap(),
        snapshot.edit_cursor.unwrap().seq,
        snapshot.document_revision,
        snapshot.dirty,
    )
}

fn buffer(app: &CellEditor, field: WidgetId) -> String {
    app.declarative
        .runtime()
        .scene()
        .with_widget(field, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap()
}

fn assert_projection(app: &CellEditor, run: WidgetId, ready: bool, ui_owner: bool) {
    // Inspect the retained widget as rendered by the completed frame. Do not
    // call sync_editor_titlebar or inject a settling input before these checks.
    let scene = app.declarative.runtime().scene();
    assert_eq!(
        scene.with_widget(run, |widget| widget.is_enabled()),
        Some(ready)
    );
    assert_eq!(
        app.explicit_run_command_enabled(if ui_owner {
            CellEditorCommand::TestCurrentUi
        } else {
            CellEditorCommand::TryCurrentGraph
        }),
        Some(ready)
    );
    if ui_owner {
        assert_eq!(
            scene
                .with_widget(app.ids.title_menu, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Menu>()
                        .unwrap()
                        .item_enabled(CellEditorCommand::TestCurrentUi.id())
                })
                .flatten(),
            Some(ready),
            "the retained Run menu must settle in the same completed frame"
        );
    }
}

fn assert_no_run(app: &CellEditor) {
    assert!(app.application_run_ui.preparing.is_none());
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(!app.application_run_ui.tasks.is_pending());
    assert_eq!(app.application_run_ui.next_sequence, 0);
}

#[test]
fn string_escape_settles_run_projection_without_another_input_or_author_command() {
    for ui_owner in [false, true] {
        let (_temporary, mut app, field, run) = text_fixture(ui_owner);
        app.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(field);
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert_projection(&app, run, true, ui_owner);
        let before = author(&app);
        let history = app.project_controller.history_state_for_test();
        let original = buffer(&app, field);
        let mut input = UiInputCollector::default();
        input.command(UiInputCommand::SelectAll);
        input.insert_text("unconfirmed string");
        let mut frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        // Even a raw activation supplied alongside a newly created Draft must
        // be refused, although this batch began with a frozen Ready gate.
        frame
            .actions
            .push(UiAction::new(run, UiActionKind::Activated));
        app.process_frame(frame, SIZE);
        assert_eq!(buffer(&app, field), "unconfirmed string");
        assert_eq!(app.current_live_gate(), AuthorStartGate::DraftActive);
        assert_projection(&app, run, false, ui_owner);
        assert_no_run(&app);
        assert_eq!(author(&app), before);
        assert_eq!(app.project_controller.history_state_for_test(), history);

        input.key_input(UiInputKey::Escape, true, false);
        input.key_input(UiInputKey::Escape, false, false);
        let mut frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        assert_eq!(buffer(&app, field), original);
        assert_eq!(app.current_live_gate(), AuthorStartGate::Ready);
        assert_eq!(app.application_run_ui.gate, AuthorStartGate::DraftActive);
        // Cancel does not authorize a Run from the same conservative batch.
        frame
            .actions
            .push(UiAction::new(run, UiActionKind::Activated));
        app.process_frame(frame, SIZE);
        assert_no_run(&app);
        assert_eq!(app.application_run_ui.gate, AuthorStartGate::Ready);
        assert_projection(&app, run, true, ui_owner);
        assert_eq!(author(&app), before);
        assert_eq!(app.project_controller.history_state_for_test(), history);
        assert!(!app.project_controller.has_pending_author_operation());
    }
}

#[test]
fn run_projection_settlement_keeps_the_real_pending_writer_blocked() {
    let (_temporary, mut app, _field, run) = text_fixture(false);
    let before = author(&app);
    let history = app.project_controller.history_state_for_test();
    let release = app.project_controller.pause_writer_for_test();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let node = app.project_controller.blueprint_selected_node().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: cell_semantics::SemanticValue::Text("pending title".into()),
        },
    });
    assert!(app.project_controller.has_pending_author_operation());
    let mut frame = app.update(&Default::default(), SIZE);
    frame
        .actions
        .push(UiAction::new(run, UiActionKind::Activated));
    app.process_frame(frame, SIZE);
    assert_eq!(app.application_run_ui.gate, AuthorStartGate::Pending);
    assert_projection(&app, run, false, false);
    assert_no_run(&app);
    assert_eq!(author(&app), before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
    release.send(()).unwrap();
    settle(&mut app, None);
    assert_eq!(author(&app).1, before.1 + 1);
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
        history.undo_len + 1
    );
    assert_projection(&app, run, true, false);
}
