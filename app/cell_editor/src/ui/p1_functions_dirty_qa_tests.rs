//! Real App declaration Draft must not inherit qualification after a content patch.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use cell_semantics::SemanticValue;
fn apply(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn publication_diagnostics(
    app: &CellEditor,
    phase: &str,
    core: &cell_project::diagnostics::ProjectPerformanceCapture,
) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    eprintln!(
        "HOT_PUBLICATION phase={phase} PR={:?} author={:?} pending_author={} publication={} background_read={} status={}",
        snapshot.project_revision,
        snapshot.edit_cursor,
        app.project_controller.has_pending_author_operation(),
        app.project_controller.has_pending_publication(),
        app.project_controller.background_read_in_flight_for_test(),
        app.project_controller.blueprint_status()
    );
    let work = core.snapshot();
    let relevant: Vec<_> = work
        .records
        .iter()
        .filter(|record| {
            let name = format!("{:?}", record.stage);
            name.starts_with("DocumentMaterialize")
                || name.starts_with("HistorySeed")
                || name == "Accept"
                || name == "TypedAdmission"
                || name.starts_with("UiAuthor")
                || name.starts_with("UiReceipt")
                || name.starts_with("Recovery")
                || name.starts_with("Save")
                || name == "UiRecoveryFlush"
                || name == "UiAutosave"
        })
        .collect();
    eprintln!(
        "HOT_CORE phase={phase} dropped={} records={}",
        work.dropped,
        serde_json::to_string(&relevant).unwrap()
    );
}
fn drain_exact_prefix(
    app: &mut CellEditor,
    source: &cell_project::ProjectSessionHandle,
) -> cell_project::ProjectSessionLifecycleStatus {
    let cursor = source.edit_cursor().unwrap();
    let revision =
        cell_project::ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let project = source.manifest().project_id;
    let history = source.history_state().unwrap();
    let result = pollster::block_on(source.flush_session_recovery());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(status) = source.query_session_lifecycle(project, revision, cursor) {
            assert_eq!(status.cursor, cursor);
            assert_eq!(status.published_revision, revision);
            assert!(
                !status.publication_uncertain && !status.recovery_required,
                "{status:?}"
            );
            if status.recovery_synced.session == cursor.session
                && status.recovery_synced.seq >= cursor.seq
                && !status.save_in_flight
            {
                assert_eq!(source.history_state().unwrap(), history);
                eprintln!("EXACT_RECOVERY_BARRIER flush={result:?}; status={status:?}");
                return status;
            }
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "original recovery did not acknowledge the exact cold prefix: {result:?}"
        );
        std::thread::yield_now();
    }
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
        let logs = std::path::Path::new("/Volumes/App/codex/cell-large-document-p1/logs");
        std::fs::create_dir_all(logs).unwrap();
        std::fs::write(
            logs.join(format!("functions-child-{}.log", std::process::id())),
            &output.stderr,
        )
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
    // This capture measures the Session typed opener and its exact recovery prefix.
    let (_temporary, mut app, _) = session_fixture();
    app.project_controller
        .hold_background_publication_for_test(true);
    let before_ids: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    apply(
        &mut app,
        BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(120., 120.),
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let node = loop {
        if let Some(id) = app.project_controller.blueprint_snapshot().and_then(|s| {
            s.document
                .nodes
                .iter()
                .find(|n| !before_ids.contains(&n.id))
                .map(|n| n.id)
        }) {
            break id;
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "created Float projection did not arrive"
        );
        std::thread::yield_now();
    };
    // A structural Create is a registered full fallback. Its new body gets one
    // explicit first typed opener before the ordinary warm measurement phase.
    let warm_source = app.project_controller.automation_session().unwrap();
    let warm_before = warm_source.edit_cursor().unwrap();
    apply(
        &mut app,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(7.5),
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while warm_source
        .edit_cursor()
        .ok()
        .is_none_or(|cursor| cursor == warm_before)
        || app.project_controller.has_pending_operation()
        || !app
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| {
                snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.property == blueprint_editor::NodeProperty::Float(7.5))
            })
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "post-structural typed warmup did not settle"
        );
        std::thread::yield_now();
    }
    eprintln!(
        "FUNCTIONS_WARMUP edge={warm_before:?}->{:?}; structural-first-open outside strict window",
        warm_source.edit_cursor()
    );
    open_from_menu(&mut app, FUNCTIONS);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !app
        .project_controller
        .blueprint_declaration_semantics_current()
        || app.blueprint_functions.is_none()
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "explicit declaration read did not settle"
        );
        std::thread::yield_now();
    }
    assert!(
        app.blueprint_functions.is_some(),
        "formal menu open must create the qualified form"
    );
    assert!(
        app.project_controller
            .blueprint_declaration_semantics_current()
    );
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("UnconfirmedPureDraft".into()),
    );
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-pure",
        UiActionKind::ValueChanged,
        UiActionValue::Bool(true),
    );
    let context = app.blueprint_functions.as_ref().unwrap().context();
    assert!(
        app.blueprint_functions
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    let source = app.project_controller.automation_session().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !app
        .editor_documents
        .blueprint_metadata_source_ready(&app.project_controller)
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "cold full source metadata was not installed before warm capture"
        );
        std::thread::yield_now();
    }
    let prefix = drain_exact_prefix(&mut app, &source);
    let before = source.edit_cursor().unwrap();
    assert_eq!(before, prefix.cursor);
    let definition = blueprint_definition::start_definition_work_capture();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    publication_diagnostics(&app, "before_first", &core);
    apply(
        &mut app,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(31.25),
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while source
        .edit_cursor()
        .ok()
        .is_none_or(|cursor| cursor == before)
        || app.project_controller.has_pending_operation()
        || !app
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| {
                snapshot.document.node(node).is_some_and(|node| {
                    node.property == blueprint_editor::NodeProperty::Float(31.25)
                })
            })
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "literal accepted projection missing: before={before:?}, now={:?}, status={}",
            source.edit_cursor(),
            app.project_controller.blueprint_status()
        );
        std::thread::yield_now();
    }
    publication_diagnostics(&app, "first_literal", &core);
    eprintln!(
        "HOT_EDGE first_literal definition={:?} blueprint={:?}",
        definition.snapshot(),
        blueprint.snapshot()
    );
    // Two more real edits prove the ordinary path remains warm after the old
    // declaration Draft has become stale, rather than hitting a one-shot memo.
    for value in [48.5, 31.25] {
        let edge = source.edit_cursor().unwrap();
        apply(
            &mut app,
            BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.value".into(),
                value: SemanticValue::Number(value),
            },
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while source
            .edit_cursor()
            .ok()
            .is_none_or(|cursor| cursor == edge)
            || app.project_controller.has_pending_operation()
            || !app
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| {
                    snapshot.document.node(node).is_some_and(|node| {
                        node.property == blueprint_editor::NodeProperty::Float(value)
                    })
                })
        {
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            assert!(
                std::time::Instant::now() < deadline,
                "subsequent warm literal edge did not settle"
            );
            std::thread::yield_now();
        }
        assert_eq!(source.edit_cursor().unwrap().seq, edge.seq + 1);
        publication_diagnostics(&app, &format!("literal={value}"), &core);
        eprintln!(
            "HOT_EDGE literal={value} definition={:?} blueprint={:?}",
            definition.snapshot(),
            blueprint.snapshot()
        );
    }
    for (field, value) in [
        ("blueprint.title", SemanticValue::Text("Warm title".into())),
        ("blueprint.enabled", SemanticValue::Bool(false)),
        ("blueprint.enabled", SemanticValue::Bool(true)),
    ] {
        let edge = source.edit_cursor().unwrap();
        apply(
            &mut app,
            BlueprintEditKind::SetProperty {
                node,
                name: field.into(),
                value: value.clone(),
            },
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let matches = app
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| {
                    snapshot
                        .document
                        .node(node)
                        .is_some_and(|node| match &value {
                            SemanticValue::Text(text) => node.title == *text,
                            SemanticValue::Bool(enabled) => node.enabled == *enabled,
                            _ => false,
                        })
                });
            if source
                .edit_cursor()
                .ok()
                .is_some_and(|cursor| cursor.seq == edge.seq + 1)
                && !app.project_controller.has_pending_operation()
                && matches
            {
                break;
            }
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            assert!(
                std::time::Instant::now() < deadline,
                "warm {field} accepted projection missing"
            );
            std::thread::yield_now();
        }
        publication_diagnostics(&app, &format!("field={field}:{value:?}"), &core);
        eprintln!(
            "HOT_EDGE field={field} definition={:?} blueprint={:?}",
            definition.snapshot(),
            blueprint.snapshot()
        );
    }
    eprintln!(
        "HOT_EDGE all_fields definition={:?} blueprint={:?}",
        definition.snapshot(),
        blueprint.snapshot()
    );
    publication_diagnostics(&app, "before_stop", &core);
    definition.stop();
    blueprint.stop();
    ui.stop();
    core.stop();
    let definition_work = definition.snapshot();
    let blueprint_work = blueprint.snapshot();
    let ui_work = ui.snapshot().work;
    let core_work = core.snapshot();
    // Saving is a separate, explicitly nonzero maintenance window. Recovery was
    // never disabled; only independent autosave scheduling was held above.
    app.project_controller
        .hold_background_publication_for_test(false);
    let saved_cursor = source.edit_cursor().unwrap();
    let previous_pr = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .project_revision;
    let save_definition = blueprint_definition::start_definition_work_capture();
    let save_blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let save_core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    let save = app.project_controller.save_project();
    settle(&mut app, Some(save));
    save_definition.stop();
    save_blueprint.stop();
    save_core.stop();
    assert_eq!(source.edit_cursor().unwrap(), saved_cursor);
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .project_revision
            > previous_pr
    );
    eprintln!(
        "EXPLICIT_SAVE definition={:?} blueprint={:?} core={:?}",
        save_definition.snapshot(),
        save_blueprint.snapshot(),
        save_core.snapshot()
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !app
        .editor_documents
        .blueprint_metadata_source_ready(&app.project_controller)
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "saved source metadata did not rebind"
        );
        std::thread::yield_now();
    }
    let saved_prefix = drain_exact_prefix(&mut app, &source);
    assert_eq!(saved_prefix.saved_through, saved_cursor);
    let after_save_definition = blueprint_definition::start_definition_work_capture();
    let after_save_blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let after_save_ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let after_save_core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    apply(
        &mut app,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(63.25),
        },
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while source
        .edit_cursor()
        .ok()
        .is_none_or(|cursor| cursor == saved_cursor)
        || app.project_controller.has_pending_operation()
        || !app
            .project_controller
            .blueprint_snapshot()
            .is_some_and(|snapshot| {
                snapshot.document.node(node).is_some_and(|node| {
                    node.property == blueprint_editor::NodeProperty::Float(63.25)
                })
            })
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "post-save ordinary property did not install"
        );
        std::thread::yield_now();
    }
    after_save_definition.stop();
    after_save_blueprint.stop();
    after_save_ui.stop();
    after_save_core.stop();
    eprintln!(
        "AFTER_SAVE_HOT definition={:?} blueprint={:?} ui={:?}",
        after_save_definition.snapshot(),
        after_save_blueprint.snapshot(),
        after_save_ui.snapshot().work
    );
    assert_zero(
        &after_save_definition.snapshot(),
        &after_save_blueprint.snapshot(),
        &after_save_ui.snapshot().work,
        &after_save_core.snapshot(),
    );
    assert!(
        app.refresh_blueprint_functions(true).is_err(),
        "force refresh must preserve an old dirty form"
    );
    assert_eq!(
        app.blueprint_functions.as_ref().unwrap().context(),
        context,
        "dirty form must not renew its source context"
    );
    assert!(
        app.blueprint_functions
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    let cursor = source.edit_cursor().unwrap();
    let history = app.project_controller.history_state_for_test();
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
    assert_eq!(source.edit_cursor().unwrap(), cursor);
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
        history.undo_len
    );
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-cancel",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    assert_eq!(
        source.edit_cursor().unwrap(),
        cursor,
        "cancel must not write"
    );
    assert!(
        !app.blueprint_functions
            .as_ref()
            .unwrap()
            .has_draft(app.declarative.runtime().scene())
    );
    open_from_menu(&mut app, FUNCTIONS);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !app
        .project_controller
        .blueprint_declaration_semantics_current()
        || app
            .blueprint_functions
            .as_ref()
            .unwrap()
            .context()
            .document_revision
            != app
                .project_controller
                .blueprint_edit_context()
                .unwrap()
                .document_revision
    {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "explicit read must requalify the cancelled form"
        );
        std::thread::yield_now();
    }
    let fresh_cursor = source.edit_cursor().unwrap();
    let fresh_history = app.project_controller.history_state_for_test();
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-name",
        UiActionKind::ValueChanged,
        UiActionValue::Text("FreshQualifiedPure".into()),
    );
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-pure",
        UiActionKind::ValueChanged,
        UiActionValue::Bool(true),
    );
    declaration_action(
        &mut app,
        FUNCTIONS,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    settle(&mut app, None);
    assert_eq!(
        source.edit_cursor().unwrap().seq,
        fresh_cursor.seq + 1,
        "new qualified form must confirm exactly once"
    );
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
        fresh_history.undo_len + 1
    );
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .author_definition
            .as_ref()
            .unwrap()
            .interfaces
            .iter()
            .any(|interface| interface.name == "FreshQualifiedPure")
    );
    eprintln!(
        "FUNCTIONS_HOT definition={definition_work:?}; blueprint={blueprint_work:?}; ui={ui_work:?}"
    );
    assert_eq!(
        (
            definition_work.full_clone_calls,
            definition_work.full_validate_calls
        ),
        (0, 0)
    );
    assert_eq!(
        (
            blueprint_work.document_decodes,
            blueprint_work.document_encodes,
            blueprint_work.typed_decode_attempts,
            blueprint_work.typed_encode_attempts,
            blueprint_work.graph_projection_clones,
            blueprint_work.graph_projection_clone_nodes,
            blueprint_work.graph_projection_clone_edges
        ),
        (0, 0, 0, 0, 0, 0, 0)
    );
    assert_eq!(
        (
            ui_work.cold_opens,
            ui_work.full_decodes,
            ui_work.full_encodes,
            ui_work.full_encode_measurements,
            ui_work.materializations,
            ui_work.full_layout_clones
        ),
        (0, 0, 0, 0, 0, 0)
    );
    for stage in [
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterializeRequest,
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterialize,
        cell_project::diagnostics::ProjectPerformanceStage::TypedColdOpen,
    ] {
        assert!(
            !core_work
                .totals
                .iter()
                .any(|total| total.stage == stage && total.records > 0),
            "hot actual App performed {stage:?}"
        );
    }
    eprintln!("CELL_P1_FUNCTIONS_COMPLETED");
}
