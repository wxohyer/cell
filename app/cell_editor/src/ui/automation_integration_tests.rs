//! Real running Host and sole Session boundaries, without GPU submission.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::automation::{Automation, CompletedProjectOutcome, Request, ViewIntent};
use crate::blueprint_actions::BlueprintEditKind;
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{NodeTemplate, author_commands::BlueprintAuthorPlan};
use cell_id::IdGeneratorExt;
use cell_project::{ProjectCommand, ProjectCommandStatus};
use cell_semantics::SemanticActionRequest;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

fn external_node_command(app: &CellEditor) -> (ProjectCommand, cell_project::ProjectRevision) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        snapshot.asset,
        snapshot.graph,
        &snapshot.document,
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::new(80., 100.),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(plan.graph, snapshot.graph);
    assert_eq!(
        plan.target,
        blueprint_editor::graph_semantic_ref(snapshot.asset.into_raw(), snapshot.graph),
        "external author command must retain the observed owner/Definition/Graph identity"
    );
    let command = ProjectCommand::ApplySemanticAction {
        asset: snapshot.asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(snapshot.document_revision),
            dry_run: false,
        },
    };
    (command, snapshot.project_revision)
}

enum ExternalPrepared {
    Durable(cell_project::ProjectPreparedCommand),
    #[cfg(feature = "memory-authoring-test")]
    Author(Box<cell_project::ProjectPreparedSessionEdit>),
}

fn prepare_external_command(
    session: &cell_project::ProjectSessionHandle,
    command: ProjectCommand,
    label: String,
    published: cell_project::ProjectRevision,
) -> Result<ExternalPrepared, cell_project::ProjectSessionPortError> {
    #[cfg(feature = "memory-authoring-test")]
    if let Some(cursor) = session.author_cursor()? {
        return pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            label,
            published,
            cursor,
        ))
        .map(Box::new)
        .map(ExternalPrepared::Author);
    }
    pollster::block_on(session.prepare_command(command, label, published))
        .map(ExternalPrepared::Durable)
}

fn apply_external_node(app: &CellEditor) -> CompletedProjectOutcome {
    let (command, expected_revision) = external_node_command(app);
    let session = app.project_controller.automation_session().unwrap();
    let prepared = prepare_external_command(
        &session,
        command,
        "外部创建蓝图节点".into(),
        expected_revision,
    )
    .unwrap();
    match prepared {
        ExternalPrepared::Durable(plan) => {
            let result = pollster::block_on(session.apply_prepared(plan)).unwrap();
            assert_eq!(result.status, ProjectCommandStatus::Applied);
            CompletedProjectOutcome::Command(result)
        }
        #[cfg(feature = "memory-authoring-test")]
        ExternalPrepared::Author(plan) => {
            let result = pollster::block_on(session.apply_prepared_session_edit(*plan)).unwrap();
            assert_eq!(
                result.status,
                cell_project::ProjectSessionEditStatus::AcceptedInSession
            );
            assert_eq!(result.published_revision, expected_revision);
            assert_eq!(result.to.seq, result.from.seq + 1);
            CompletedProjectOutcome::SessionEdit(result)
        }
    }
}

#[derive(Debug)]
struct ExternalConsumption {
    model_changed: bool,
    error_free: bool,
}

fn consume_external_result(
    app: &mut CellEditor,
    project: db::ProjectId,
    generation: u64,
    source: cell_project::ProjectSessionHandle,
    result: CompletedProjectOutcome,
) -> ExternalConsumption {
    let outcome = match result {
        CompletedProjectOutcome::Command(result)
        | CompletedProjectOutcome::DocumentEdit {
            command: result, ..
        } => app
            .project_controller
            .consume_automation_result_from_source(project, generation, source, result),
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionEdit(result) => app
            .project_controller
            .consume_automation_session_result(project, generation, source, result),
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionSave(result) => app
            .project_controller
            .consume_automation_session_save(project, generation, source, result),
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionDiscard(result) => app
            .project_controller
            .consume_automation_session_discard(project, generation, source, result),
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionRecovery {
            report,
            expected_cursor,
        } => app.project_controller.consume_automation_session_recovery(
            project,
            generation,
            source,
            report,
            expected_cursor,
        ),
    };
    let consumed = ExternalConsumption {
        model_changed: outcome.model_changed,
        error_free: outcome.error_code.is_none(),
    };
    app.apply_project_outcome(outcome);
    consumed
}

#[test]
fn automation_completion_refreshes_same_session_author_projection_and_history() {
    let (_temporary, mut app, asset) = fixture();
    let snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    let project = snapshot.project;
    let generation = app.project_controller.automation_generation();
    let session = app.project_controller.automation_session().unwrap();
    let before_history = session.history_state().unwrap();
    let result = apply_external_node(&app);
    let revision = match &result {
        CompletedProjectOutcome::Command(result) => result.revision,
        CompletedProjectOutcome::DocumentEdit {
            published_revision, ..
        } => *published_revision,
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionEdit(result) => result.published_revision,
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionSave(result) => result.command.revision,
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionDiscard(result) => result.command.revision,
        #[cfg(feature = "memory-authoring-test")]
        CompletedProjectOutcome::SessionRecovery { .. } => cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        ),
    };
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        snapshot.document.nodes.len(),
        "unconsumed external result must not pretend its old projection is refreshed"
    );
    let outcome = consume_external_result(&mut app, project, generation, session.clone(), result);
    assert!(outcome.model_changed && outcome.error_free, "{outcome:?}");
    settle(&mut app, None);
    let refreshed = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(refreshed.asset, asset);
    assert_eq!(refreshed.project_revision, revision);
    assert_eq!(
        refreshed.document.nodes.len(),
        snapshot.document.nodes.len() + 1
    );
    assert!(refreshed.dirty);
    assert_eq!(refreshed.document_revision, snapshot.document_revision + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len + 1
    );
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(refreshed.project_revision, snapshot.project_revision);
    assert!(app.project_controller.can_undo());
}

#[test]
fn external_mutation_gate_blocks_gui_writes_and_project_switches() {
    let (_temporary, mut app, _) = fixture();
    let before = app.project_controller.current_catalog_for_test().unwrap();
    app.project_controller.set_external_command_pending(true);
    assert!(app.project_controller.has_pending_operation());
    assert!(app.project_controller.has_pending_author_operation());
    assert!(!app.project_controller.can_modify_project());
    assert!(!app.project_controller.can_open_project());
    let denied = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Ui);
    assert!(!denied.model_changed, "{denied:?}");
    assert!(denied.status.contains("项目操作正在进行"), "{denied:?}");
    assert_eq!(
        app.project_controller.current_catalog_for_test().unwrap(),
        before
    );
    app.project_controller.set_external_command_pending(false);
    assert!(!app.project_controller.has_pending_operation());
    assert!(app.project_controller.can_modify_project());
}

#[test]
fn confirmed_old_project_result_survives_closing_and_cannot_refresh_new_project() {
    let (temporary, mut app, _) = fixture();
    let old_project = app.project_controller.current_project_id().unwrap();
    let old_generation = app.project_controller.automation_generation();
    let old_session = app.project_controller.automation_session().unwrap();
    let result = apply_external_node(&app);
    let confirmed_history = old_session.history_state().unwrap();
    let closed = app.project_controller.close_project();
    assert!(closed.error_code.is_none());
    app.apply_project_outcome(closed);
    let created =
        app.project_controller
            .create_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("second.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut app, Some(created));
    let new_project = app.project_controller.current_project_id().unwrap();
    assert_ne!(new_project, old_project);
    let new_session = app.project_controller.automation_session().unwrap();
    let new_catalog = new_session.current_catalog().unwrap();
    let new_history = new_session.history_state().unwrap();
    let outcome = consume_external_result(
        &mut app,
        old_project,
        old_generation,
        old_session.clone(),
        result,
    );
    assert!(!outcome.model_changed && outcome.error_free);
    assert_eq!(
        app.project_controller.current_project_id(),
        Some(new_project)
    );
    assert_eq!(new_session.current_catalog().unwrap(), new_catalog);
    assert_eq!(new_session.history_state().unwrap(), new_history);
    assert_eq!(
        old_session.history_state().unwrap(),
        confirmed_history,
        "late UI consumption must not undo or forget confirmed original project history"
    );
}

#[test]
fn retired_generation_result_is_rejected_even_after_reopening_same_project() {
    let (temporary, mut app, asset) = fixture();
    let project = app.project_controller.current_project_id().unwrap();
    let old_generation = app.project_controller.automation_generation();
    let old_session = app.project_controller.automation_session().unwrap();
    let result = apply_external_node(&app);
    let closed = app.project_controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    app.apply_project_outcome(closed);
    // Closing retires the binding before the original recovery worker releases
    // its resource gate. Drain those original replies before opening the same
    // resource; do not replay the accepted edit or the still-unconsumed result.
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.project_controller.needs_background_poll() {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "retired source did not drain: {}",
            app.project_controller.source_busy_observation_for_test()
        );
        std::thread::yield_now();
    }
    let reopened =
        app.project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut app, Some(reopened));
    open(&mut app, asset);
    assert_eq!(app.project_controller.current_project_id(), Some(project));
    assert_ne!(
        app.project_controller.automation_generation(),
        old_generation
    );
    let snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    let history = old_session.history_state().unwrap();
    let outcome = consume_external_result(
        &mut app,
        project,
        old_generation,
        old_session.clone(),
        result,
    );
    assert!(!outcome.model_changed);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .project_revision,
        snapshot.project_revision
    );
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision,
        snapshot.document_revision
    );
    assert_eq!(old_session.history_state().unwrap(), history);
}

#[test]
fn host_service_consumes_local_commands_without_endpoint_or_gpu_frame() {
    let (_temporary, mut app, _) = fixture();
    assert!(app.automation.is_none());
    let before = app.project_controller.document_catalog().unwrap().len();
    let outcome = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Ui);
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut changed = false;
    while app.project_controller.has_pending_operation() {
        changed |= app.service_host_work();
        assert!(
            Instant::now() < deadline,
            "Host service did not consume local completion"
        );
        std::thread::yield_now();
    }
    assert!(changed);
    assert_eq!(
        app.project_controller.document_catalog().unwrap().len(),
        before + 1
    );
    // Intentionally no CellEditor::update, process_frame, GPU prepare or render.
}

fn transport_request(app: &mut CellEditor, request: Request) -> (serde_json::Value, bool) {
    let instance = app.automation.as_ref().unwrap().instance().clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        sender
            .send(crate::automation::request(&instance, request))
            .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut changed = false;
    loop {
        changed |= app.service_host_work();
        if let Ok(result) = receiver.try_recv() {
            return (result.unwrap(), changed);
        }
        assert!(
            Instant::now() < deadline,
            "automation socket request timed out"
        );
        std::thread::yield_now();
    }
}

#[test]
fn completed_socket_view_intent_requests_host_refresh_without_author_mutation() {
    let (_temporary, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let before_catalog = session.current_catalog().unwrap();
    let before_history = session.history_state().unwrap();
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    let (started, mut changed) = transport_request(
        &mut app,
        Request::View {
            intent: ViewIntent::SetZoom {
                asset,
                factor: 1.75,
            },
        },
    );
    let operation = started["operation"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (receipt, frame_needed) = transport_request(
            &mut app,
            Request::Operation {
                operation: operation.into(),
            },
        );
        changed |= frame_needed;
        if receipt["receipt"]["state"] != "pending" {
            assert_eq!(receipt["receipt"]["state"], "completed", "{receipt}");
            break;
        }
        assert!(Instant::now() < deadline);
    }
    assert!(
        changed,
        "successful view mutation must ask the idle/occluded Host to refresh"
    );
    assert!(
        (app.editor_documents
            .active_ui_views()
            .unwrap()
            .zoom_factor()
            - 1.75)
            .abs()
            < 0.001
    );
    assert_eq!(session.current_catalog().unwrap(), before_catalog);
    assert_eq!(session.history_state().unwrap(), before_history);
    assert!(!app.project_controller.has_pending_operation());
}

fn finish_operation(app: &mut CellEditor, id: &str) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (receipt, _) = transport_request(
            app,
            Request::Operation {
                operation: id.into(),
            },
        );
        if receipt["receipt"]["state"] != "pending" {
            assert_eq!(
                receipt["receipt"]["state"],
                "completed",
                "{receipt}; {}",
                app.project_controller.source_busy_observation_for_test()
            );
            return receipt["receipt"]["result"].clone();
        }
        assert!(Instant::now() < deadline, "operation remained pending");
    }
}

fn fixture_read<T>(
    mut read: impl FnMut() -> Result<T, cell_project::ProjectSessionPortError>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match read() {
            Ok(value) => return value,
            Err(error)
                if error.code() == cell_project::ProjectSessionErrorCode::Busy
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => panic!("fixture metadata read failed: {error}"),
        }
    }
}

/// Obtain a context from the original socket query. Only this read may retry
/// Busy; checked writes retain the returned context without rewriting baselines.
fn query_socket_source(app: &mut CellEditor, asset: db::AssetId) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    for _ in 0..16 {
        let (started, _) = transport_request(
            app,
            Request::Query {
                query: cell_project::ProjectDomainQuery::new(asset),
            },
        );
        let operation = started["operation"].as_str().unwrap();
        loop {
            let (receipt, _) = transport_request(
                app,
                Request::Operation {
                    operation: operation.into(),
                },
            );
            assert!(
                Instant::now() < deadline,
                "socket source query exceeded budget"
            );
            match receipt["receipt"]["state"].as_str() {
                Some("completed") => return receipt["receipt"]["result"].clone(),
                Some("pending") => {}
                Some("failed") if receipt["receipt"]["error"]["code"] == "busy" => {
                    transport_request(
                        app,
                        Request::OperationAck {
                            operation: operation.into(),
                        },
                    );
                    break;
                }
                _ => panic!("socket source query failed: {receipt}"),
            }
        }
    }
    panic!("socket source query Busy attempt budget exhausted");
}

/// Only Prepare is read-only. Failed/Pending Apply and History are never replayed.
/// At most 16 attempts; the outer 10s budget is checked between bounded socket/read calls.
fn prepare_socket_command(
    app: &mut CellEditor,
    command: ProjectCommand,
    label: String,
    expected_revision: cell_project::ProjectRevision,
    expected_cursor: Option<cell_project::ProjectEditCursor>,
    expected_history: &cell_project::ProjectHistoryState,
    expected_context: &crate::automation::protocol::AuthorContext,
) -> serde_json::Value {
    let source = app.project_controller.automation_session().unwrap();
    let generation = app.project_controller.automation_generation();
    assert_eq!(expected_context.project, source.manifest().project_id);
    assert_eq!(expected_context.session_generation, generation);
    assert_eq!(expected_context.published_revision, expected_revision);
    assert_eq!(expected_context.author_cursor, expected_cursor);
    let deadline = Instant::now() + Duration::from_secs(10);
    for attempt in 0..16 {
        assert!(
            Instant::now() < deadline,
            "read_only_prepare Busy budget exhausted"
        );
        assert_eq!(app.project_controller.automation_generation(), generation);
        assert!(cell_project::ProjectSessionHandle::ptr_eq(
            &source,
            &app.project_controller.automation_session().unwrap()
        ));
        assert_eq!(fixture_read(|| source.author_cursor()), expected_cursor);
        assert!(
            Instant::now() < deadline,
            "read_only_prepare cursor read exceeded budget"
        );
        assert_eq!(&fixture_read(|| source.history_state()), expected_history);
        assert!(
            Instant::now() < deadline,
            "read_only_prepare history read exceeded budget"
        );
        let (started, _) = transport_request(
            app,
            Request::Checked {
                expected_context: expected_context.clone(),
                request: Box::new(Request::Prepare {
                    command: command.clone(),
                    label: label.clone(),
                    expected_revision,
                }),
            },
        );
        eprintln!("socket read_only_prepare attempt={attempt}: {started}");
        let operation = started["operation"].as_str().unwrap();
        loop {
            assert!(
                Instant::now() < deadline,
                "read_only_prepare remained pending"
            );
            let (receipt, _) = transport_request(
                app,
                Request::Operation {
                    operation: operation.into(),
                },
            );
            match receipt["receipt"]["state"].as_str() {
                Some("completed") => {
                    assert!(
                        Instant::now() < deadline,
                        "read_only_prepare completion exceeded budget"
                    );
                    assert_eq!(
                        receipt["receipt"]["result"]["context"],
                        serde_json::to_value(expected_context).unwrap(),
                        "prepare must retain the original query context"
                    );
                    return receipt["receipt"]["result"].clone();
                }
                Some("pending") => {}
                Some("failed") if receipt["receipt"]["error"]["code"] == "busy" => {
                    eprintln!("socket read-only read_only_prepare terminal Busy: {receipt}");
                    assert!(
                        Instant::now() < deadline,
                        "read_only_prepare Busy exceeded budget"
                    );
                    transport_request(
                        app,
                        Request::OperationAck {
                            operation: operation.into(),
                        },
                    );
                    break;
                }
                _ => panic!("socket read_only_prepare failed: {receipt}"),
            }
            assert!(
                Instant::now() < deadline,
                "read_only_prepare remained pending"
            );
        }
        assert!(
            Instant::now() < deadline,
            "read_only_prepare Busy budget exhausted"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("read_only_prepare Busy attempt budget exhausted");
}

#[test]
fn socket_prepare_apply_refreshes_running_host() {
    // Set write activation only in this test's process; never mutate global
    // environment while unrelated tests or a real editor may be running.
    if std::env::var("CELL_AUTOMATION_INTEGRATION_CHILD").as_deref() != Ok("1") {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "ui::automation_integration_tests::socket_prepare_apply_refreshes_running_host",
                "--exact",
                "--test-threads=1",
                "--nocapture",
            ])
            .env("CELL_AUTOMATION_INTEGRATION_CHILD", "1")
            .env("CELL_EDITOR_AUTOMATION_WRITE", "1")
            .status()
            .unwrap();
        assert!(status.success(), "isolated real socket integration failed");
        return;
    }
    let (_temporary, mut app, asset) = fixture();
    let session = app.project_controller.automation_session().unwrap();
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let before_history = fixture_read(|| session.history_state());
    app.set_host_waker(Arc::new(|| {}));
    let (command, expected_revision) = external_node_command(&app);
    let before_cursor = fixture_read(|| session.author_cursor());
    let queried = query_socket_source(&mut app, asset);
    assert_eq!(
        queried["document_revision"],
        serde_json::json!(before.document_revision)
    );
    let expected_context: crate::automation::protocol::AuthorContext =
        serde_json::from_value(queried["context"].clone()).unwrap();
    let reviewed = prepare_socket_command(
        &mut app,
        command,
        "AI 创建节点整合回归".into(),
        expected_revision,
        before_cursor,
        &before_history,
        &expected_context,
    );
    let prepared = reviewed["prepared"].as_str().unwrap().to_owned();
    assert_eq!(
        session.history_state().unwrap(),
        before_history,
        "prepare must not modify project history"
    );
    let (started, _) = transport_request(
        &mut app,
        Request::Checked {
            expected_context: expected_context.clone(),
            request: Box::new(Request::Apply { prepared }),
        },
    );
    eprintln!("socket apply: {started}");
    let result = finish_operation(&mut app, started["operation"].as_str().unwrap());
    #[cfg(not(feature = "memory-authoring-test"))]
    let command_result: cell_project::ProjectCommandResult =
        serde_json::from_value(result.clone()).unwrap();
    #[cfg(not(feature = "memory-authoring-test"))]
    assert_eq!(command_result.status, ProjectCommandStatus::Applied);
    #[cfg(feature = "memory-authoring-test")]
    let command_result: cell_project::ProjectSessionEditResult =
        serde_json::from_value(result.clone()).unwrap();
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(
        command_result.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.service_host_work();
        if !app.project_controller.has_pending_operation()
            && app
                .project_controller
                .blueprint_snapshot()
                .is_some_and(|snapshot| snapshot.document_revision == before.document_revision + 1)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "confirmed automation result was not projected by Host service"
        );
        std::thread::yield_now();
    }
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.asset, asset);
    assert_eq!(after.project, session.manifest().project_id);
    assert_eq!(after.document.nodes.len(), before.document.nodes.len() + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len + 1
    );
    assert_eq!(after.document_revision, before.document_revision + 1);
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_eq!(after.project_revision, before.project_revision);
        assert_eq!(command_result.published_revision, before.project_revision);
        assert_eq!(command_result.to.seq, command_result.from.seq + 1);
        assert_eq!(session.edit_cursor().unwrap(), command_result.to);
        let expected_nodes = after.document.nodes.len();
        for (redo, nodes) in [(false, expected_nodes - 1), (true, expected_nodes)] {
            let queried = query_socket_source(&mut app, asset);
            let expected_context: crate::automation::protocol::AuthorContext =
                serde_json::from_value(queried["context"].clone()).unwrap();
            assert_eq!(expected_context.published_revision, before.project_revision);
            let (start, _) = transport_request(
                &mut app,
                Request::Checked {
                    expected_context,
                    request: Box::new(Request::History {
                        redo,
                        expected_revision: before.project_revision,
                    }),
                },
            );
            eprintln!("socket history redo={redo}: {start}");
            let receipt = finish_operation(&mut app, start["operation"].as_str().unwrap());
            assert_eq!(receipt["status"], "accepted_in_session", "{receipt}");
            settle(&mut app, None);
            let snapshot = app.project_controller.blueprint_snapshot().unwrap();
            assert_eq!(snapshot.document.nodes.len(), nodes);
            assert_eq!(snapshot.project_revision, before.project_revision);
        }
        let cursor = fixture_read(|| session.edit_cursor());
        let document_revision = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision;
        let history = fixture_read(|| session.history_state());
        let queried = query_socket_source(&mut app, asset);
        assert_eq!(
            queried["document_revision"],
            serde_json::json!(document_revision)
        );
        let expected_context: crate::automation::protocol::AuthorContext =
            serde_json::from_value(queried["context"].clone()).unwrap();
        let reviewed = prepare_socket_command(
            &mut app,
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "Reviewed socket save".into(),
            },
            "审阅 Socket 保存".into(),
            before.project_revision,
            Some(cursor),
            &history,
            &expected_context,
        );
        assert_eq!(
            reviewed["review"]["expected_edit"],
            serde_json::json!(cursor)
        );
        assert_eq!(reviewed["review"]["asset"], serde_json::json!(asset));
        assert_eq!(reviewed["review"]["is_reconciliation"], false);
        assert!(
            !reviewed["review"]["authorization_requirements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        let (start, _) = transport_request(
            &mut app,
            Request::Checked {
                expected_context,
                request: Box::new(Request::Apply {
                    prepared: reviewed["prepared"].as_str().unwrap().into(),
                }),
            },
        );
        eprintln!("socket save_apply once: {start}");
        let saved = finish_operation(&mut app, start["operation"].as_str().unwrap());
        let saved: cell_project::ProjectSessionSaveResult = serde_json::from_value(saved).unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, cursor);
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert!(!snapshot.dirty);
        assert_eq!(snapshot.project_revision, saved.command.revision);
        assert_eq!(snapshot.document_revision, document_revision);
        assert_eq!(snapshot.document.nodes.len(), expected_nodes);
        let assets = pollster::block_on(session.query_assets(
            cell_project::ProjectAssetQuery::new(session.manifest().project_id),
        ))
        .unwrap();
        let authored = assets
            .assets
            .iter()
            .find(|entry| entry.asset == asset)
            .unwrap();
        assert!(
            authored.relative_path.as_str().ends_with(".bp"),
            "source suffix must remain .bp: {}",
            authored.relative_path.as_str()
        );
        eprintln!(
            "socket live source: project={}, generation={}, cursor_session={}, path={}",
            session.manifest().project_id,
            app.project_controller.automation_generation(),
            cursor.session,
            _temporary
                .path()
                .join("blueprint.cell")
                .join("Content")
                .join(authored.relative_path.as_str())
                .display()
        );
        eprintln!(
            "socket counters: pub={} -> {}, doc={} -> {}, seq={} -> {}, undo={} -> {}, saved_through={}, source_ptr_retained=true",
            before.project_revision.value(),
            saved.command.revision.value(),
            before.document_revision,
            snapshot.document_revision,
            command_result.from.seq,
            cursor.seq,
            before_history.undo_len,
            session.history_state().unwrap().undo_len,
            saved.saved_through.seq
        );
    }
    assert!(app.project_controller.can_undo());
    assert!(app.project_controller.can_modify_project());
    let closed = app.project_controller.close_project();
    assert!(closed.error_code.is_none());
    app.apply_project_outcome(closed);
    let (state, _) = transport_request(&mut app, Request::State);
    assert_eq!(
        state["write_enabled"], false,
        "explicit opt-in does not make a closed/absent Session writable"
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        let reopened =
            app.project_controller
                .open_project(crate::command::ProjectSelection::NativePath(
                    _temporary
                        .path()
                        .join("blueprint.cell")
                        .to_string_lossy()
                        .into_owned(),
                ));
        settle(&mut app, Some(reopened));
        open(&mut app, asset);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert!(!snapshot.dirty);
        assert_eq!(
            snapshot.document.nodes.len(),
            before.document.nodes.len() + 1
        );
        eprintln!(
            "socket save/reopen: asset={}, nodes={}, pub={}, doc={}",
            asset,
            snapshot.document.nodes.len(),
            snapshot.project_revision.value(),
            snapshot.document_revision
        );
    }
}

#[test]
fn host_close_gate_waits_for_formal_and_external_mutating_work() {
    let (_temporary, mut app, _) = fixture();
    assert!(app.can_close_host_window());
    let release = app.project_controller.pause_writer_for_test();
    let requested = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Ui);
    assert!(requested.error_code.is_none());
    app.apply_project_outcome(requested);
    assert!(app.project_controller.has_pending_operation());
    assert!(
        !app.can_close_host_window(),
        "a worker that has accepted a writer request must keep the Host alive"
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.can_close_host_window() {
        assert!(
            Instant::now() < deadline,
            "completed local write did not release Host close gate"
        );
        std::thread::yield_now();
    }
    assert!(!app.project_controller.has_pending_operation());
    app.project_controller.set_external_command_pending(true);
    assert!(
        !app.can_close_host_window(),
        "external mutation must share the same close gate"
    );
    app.project_controller.set_external_command_pending(false);
    assert!(app.can_close_host_window());
}

#[test]
fn external_author_plan_preserves_current_definition_graph_and_rejects_foreign_graph() {
    let (_temporary, mut app, asset) = fixture();
    let other = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, other);
    let foreign = app.project_controller.blueprint_snapshot().unwrap().graph;
    open(&mut app, asset);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert!(
        matches!(
            snapshot.graph,
            blueprint_editor::GraphTarget::Definition { .. }
        ),
        "formal fixture must exercise modern graph identity"
    );
    let old = BlueprintAuthorPlan::from_kind_for_graph(
        snapshot.asset,
        foreign,
        &snapshot.document,
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::new(80., 100.),
        },
    )
    .unwrap()
    .unwrap();
    assert_ne!(old.graph, snapshot.graph);
    let session = app.project_controller.automation_session().unwrap();
    let before_catalog = session.current_catalog().unwrap();
    let before_history = session.history_state().unwrap();
    let stale = ProjectCommand::ApplySemanticAction {
        asset: snapshot.asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: old.target,
            operation: old.operation.parse().unwrap(),
            arguments: old.arguments,
            expected_revision: Some(snapshot.document_revision),
            dry_run: false,
        },
    };
    let error = prepare_external_command(
        &session,
        stale,
        "拒绝其他定义的图".into(),
        snapshot.project_revision,
    )
    .err()
    .expect("foreign graph identity must be rejected");
    assert_eq!(
        error.code(),
        cell_project::ProjectSessionErrorCode::InvalidRequest
    );
    assert_eq!(session.current_catalog().unwrap(), before_catalog);
    assert_eq!(session.history_state().unwrap(), before_history);
    let (command, revision) = external_node_command(&app);
    assert_eq!(revision, snapshot.project_revision);
    let prepared =
        prepare_external_command(&session, command, "完整图身份预备".into(), revision).unwrap();
    drop(prepared);
    assert_eq!(session.current_catalog().unwrap(), before_catalog);
    assert_eq!(
        session.history_state().unwrap(),
        before_history,
        "neither rejected foreign identity nor valid prepare may author a change"
    );
}
