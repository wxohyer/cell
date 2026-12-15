//! Real App declaration Draft must not inherit qualification after a content patch.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use cell_semantics::SemanticValue;

fn apply(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn draft_pure_function(app: &mut CellEditor, name: &str) {
    let before = author_state(app);
    declaration_action(
        app,
        FUNCTIONS,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text(name.into()),
    );
    declaration_action(
        app,
        FUNCTIONS,
        "member-pure",
        UiActionKind::ValueChanged,
        UiActionValue::Bool(true),
    );
    assert!(
        app.blueprint_functions
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author_state(app), before);
}

fn assert_stale_form(app: &mut CellEditor, context: DeclarationContext) {
    assert!(app.refresh_blueprint_functions(true).is_err());
    let form = app.blueprint_functions.as_ref().unwrap();
    assert_eq!(
        form.context(),
        context,
        "a dirty form must keep its original source"
    );
    assert!(form.has_draft(app.declarative.runtime().scene()));
}

fn assert_zero(
    definition: &blueprint_definition::DefinitionWorkSnapshot,
    blueprint: &blueprint_editor::BlueprintCodecWorkSnapshot,
    ui: &ui_editor::owning_working::UiAuthorWorkStats,
    core: &cell_project::diagnostics::ProjectPerformanceSnapshot,
) {
    assert_eq!(
        (definition.full_clone_calls, definition.full_validate_calls),
        (0, 0),
        "{definition:?}"
    );
    assert_eq!(
        (
            blueprint.document_decodes,
            blueprint.document_encodes,
            blueprint.typed_decode_attempts,
            blueprint.typed_encode_attempts,
            blueprint.graph_projection_clones,
            blueprint.graph_projection_clone_nodes,
            blueprint.graph_projection_clone_edges
        ),
        (0, 0, 0, 0, 0, 0, 0),
        "{blueprint:?}"
    );
    assert_eq!(
        (
            ui.cold_opens,
            ui.full_decodes,
            ui.full_encodes,
            ui.full_encode_measurements,
            ui.materializations,
            ui.full_layout_clones
        ),
        (0, 0, 0, 0, 0, 0),
        "{ui:?}"
    );
    for stage in [
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterializeRequest,
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterialize,
        cell_project::diagnostics::ProjectPerformanceStage::TypedColdOpen,
    ] {
        assert!(
            !core
                .totals
                .iter()
                .any(|total| total.stage == stage && total.records > 0),
            "hot actual App performed {stage:?}: {core:?}"
        );
    }
}

#[test]
fn p1_dirty_pure_function_draft_does_not_renew_after_real_literal_content_change() {
    if std::env::var_os("CELL_P1_FUNCTIONS_CAPTURE_CHILD").is_none() {
        let exact = std::thread::current().name().unwrap().to_owned();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &exact, "--nocapture", "--test-threads=1"])
            .env("CELL_P1_FUNCTIONS_CAPTURE_CHILD", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stderr).contains("CELL_P1_FUNCTIONS_COMPLETED"),
            "isolated actual App failed: {}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let (_temporary, mut app, _) = fixture();
    let source = app.project_controller.automation_session().unwrap();
    apply(
        &mut app,
        BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(120., 120.),
        },
    );
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::Float)
        .unwrap()
        .id;
    open_from_menu(&mut app, FUNCTIONS);
    draft_pure_function(&mut app, "UnconfirmedPureDraft");
    let context = app.blueprint_functions.as_ref().unwrap().context();
    let edit = |app: &mut CellEditor, name: &str, value: SemanticValue| {
        let before = author_state(app);
        let cursor = author_cursor(&source);
        apply(
            app,
            BlueprintEditKind::SetProperty {
                node,
                name: name.into(),
                value: value.clone(),
            },
        );
        let after = author_state(app);
        assert!(after.dirty);
        assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
        assert_eq!(after.document_revision, before.document_revision + 1);
        assert_eq!(
            after.document_history.unwrap().undo_len,
            before.document_history.unwrap().undo_len + 1
        );
        let edited = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap();
        match value {
            SemanticValue::Number(number) => assert_eq!(
                edited.property,
                blueprint_editor::NodeProperty::Float(number)
            ),
            SemanticValue::Text(text) => assert_eq!(edited.title, text),
            SemanticValue::Bool(enabled) => assert_eq!(edited.enabled, enabled),
            _ => unreachable!(),
        }
        assert_stale_form(app, context);
    };
    for (name, value) in [
        ("blueprint.value", SemanticValue::Number(31.25)),
        ("blueprint.value", SemanticValue::Number(48.5)),
        ("blueprint.value", SemanticValue::Number(31.25)),
        ("blueprint.title", SemanticValue::Text("Warm title".into())),
        ("blueprint.enabled", SemanticValue::Bool(false)),
        ("blueprint.enabled", SemanticValue::Bool(true)),
    ] {
        edit(&mut app, name, value);
    }

    let before = author_state(&app);
    let save = app.project_controller.save_project();
    settle(&mut app, Some(save));
    let saved = author_state(&app);
    assert!(!saved.dirty);
    assert_eq!(saved.document_history, before.document_history);
    assert_eq!(saved.document_revision, before.document_revision);
    let state = app.project_controller.document_state_for_test();
    assert_eq!(state.saved_through, state.author);
    assert_eq!(state.recovery_synced, state.author);
    assert_stale_form(&mut app, context);

    edit(&mut app, "blueprint.value", SemanticValue::Number(63.25));

    // The counters are process-wide. Isolate the UI-only window from both
    // concurrent tests and v3 document encoding/validation for real writes.
    let definition = blueprint_definition::start_definition_work_capture();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    assert_stale_form(&mut app, context);
    let cursor = author_cursor(&source);
    let before = author_state(&app);
    // Exercise the central guard as well as the actual stale Apply control.
    app.submit_blueprint_member(
        super::super::blueprint_functions::MemberPage::Functions,
        context,
        blueprint_editor_frontend::author_members::AuthorMemberRequest {
            target: blueprint_editor::behavior::definition_ref(
                context.asset.into_raw(),
                context.definition,
            ),
            operation: "behavior.function_create".parse().unwrap(),
            arguments: [
                (
                    "behavior.name".parse().unwrap(),
                    SemanticValue::Text("UnconfirmedPureDraft".into()),
                ),
                ("behavior.pure".parse().unwrap(), SemanticValue::Bool(true)),
            ]
            .into(),
        },
    );
    assert!(app.blueprint_member_submission.is_none());
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );

    assert!(app.blueprint_member_submission.is_none());
    assert_eq!(author_cursor(&source), cursor);
    assert_eq!(author_state(&app), before);
    assert_stale_form(&mut app, context);
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-cancel",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    definition.stop();
    blueprint.stop();
    ui.stop();
    core.stop();
    assert_zero(
        &definition.snapshot(),
        &blueprint.snapshot(),
        &ui.snapshot().work,
        &core.snapshot(),
    );
    assert_eq!(author_cursor(&source), cursor);
    assert_eq!(author_state(&app), before);
    assert!(
        !app.blueprint_functions
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    open_from_menu(&mut app, FUNCTIONS);
    assert!(
        app.project_controller
            .blueprint_declaration_semantics_current()
    );
    assert_eq!(
        app.blueprint_functions
            .as_ref()
            .unwrap()
            .context()
            .document_revision,
        app.project_controller
            .blueprint_edit_context()
            .unwrap()
            .document_revision
    );
    draft_pure_function(&mut app, "FreshQualifiedPure");
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    settle(&mut app, None);
    let accepted = author_state(&app);
    assert_eq!(author_cursor(&source).seq, cursor.seq + 1);
    assert_eq!(
        accepted.document_history.unwrap().undo_len,
        before.document_history.unwrap().undo_len + 1
    );
    let definition = accepted.definition.unwrap();
    assert!(
        !definition
            .interfaces
            .iter()
            .any(|item| item.name == "UnconfirmedPureDraft")
    );
    assert!(
        definition
            .interfaces
            .iter()
            .any(|item| item.name == "FreshQualifiedPure"
                && item.purity == blueprint_editor::FunctionPurity::Pure)
    );
    eprintln!("CELL_P1_FUNCTIONS_COMPLETED");
}
