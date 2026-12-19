//! P3 App regressions: current-format Command fixtures and personal-only changes.
//! Registered as ui::blueprint_breakpoints::tests by the production module.
use super::super::blueprint_tests::{create_asset, open, settle};
use super::super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::debug_breakpoints::{BreakpointRecord, BreakpointTarget};
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{GraphTarget, NodeId, NodeTemplate};
use blueprint_editor_frontend::blueprint_debug::{
    BlueprintDebugAction, BlueprintDebugContext, BlueprintDebugRequest,
};
use cell_id::IdGeneratorExt;
use cell_project::{ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectSessionHandle};
use cell_storage::OperationContext;
use eui_winit::PlatformKind;
use input::{InputEvent, InputManager};
use std::time::{Duration, Instant};
use winit::{event::ElementState, keyboard::KeyCode};

fn fixture() -> (tempfile::TempDir, CellEditor, NodeId) {
    let temporary = tempfile::Builder::new()
        .prefix("p3-app-breakpoint-")
        .tempdir()
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("canvas-breakpoints.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(300., 100.),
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
        .find(|node| node.template == NodeTemplate::PrintString)
        .unwrap()
        .id;
    let (from_node, from_pin, to_pin) = {
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let entry = snapshot
            .document
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::BeginPlay)
            .unwrap();
        (
            entry.id,
            entry.pin_id(0).unwrap(),
            snapshot.document.node(node).unwrap().pin_id(0).unwrap(),
        )
    };
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Connect {
            from_node,
            from_pin,
            to_node: node,
            to_pin,
        },
    });
    settle(&mut app, None);
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: asset.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.project_controller.breakpoint_configuration().is_err() {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "personal configuration did not load: {:?}",
            app.project_controller.breakpoint_persistence_status()
        );
        std::thread::yield_now();
    }
    app.poll_blueprint_breakpoints();
    assert!(!app.project_controller.blueprint_snapshot().unwrap().dirty);
    assert!(records(&app).is_empty());
    (temporary, app, node)
}

fn request(app: &CellEditor, node: NodeId, action: BlueprintDebugAction) -> BlueprintDebugRequest {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let GraphTarget::Definition { definition, graph } = snapshot.graph;
    BlueprintDebugRequest {
        context: BlueprintDebugContext {
            project: snapshot.project,
            asset: snapshot.asset,
            definition,
            graph,
            session_generation: app
                .project_controller
                .breakpoint_persistence_status()
                .session_generation,
            config_generation: app
                .project_controller
                .breakpoint_configuration()
                .unwrap()
                .generation(),
            source: None,
        },
        node,
        action,
    }
}

fn records(app: &CellEditor) -> Vec<BreakpointRecord> {
    let configuration = app.project_controller.breakpoint_configuration().unwrap();
    configuration
        .page(configuration.project(), configuration.generation(), 0, 16)
        .unwrap()
        .records
}

fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    let snapshot = session.current_explorer_snapshot().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: snapshot.project_id,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(snapshot.generation),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}

fn personal_only(app: &mut CellEditor, operation: impl FnOnce(&mut CellEditor)) {
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let session = app.project_controller.application_run_source().unwrap().0;
    let document = author(&session, before.asset);
    let history = app.project_controller.document_history_for_test();
    let cursor = session.author_cursor().unwrap();
    assert!(app.application_run_ui.shared.borrow().is_none());
    operation(app);
    app.poll_blueprint_breakpoints();
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.dirty, before.dirty);
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(after.edit_cursor, before.edit_cursor);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(app.project_controller.document_history_for_test(), history);
    assert_eq!(author(&session, before.asset), document);
    assert!(!app.project_controller.has_pending_author_operation());
    assert!(app.application_run_ui.preparing.is_none());
    assert!(app.application_run_ui.shared.borrow().is_none());
}

fn apply(app: &mut CellEditor, node: NodeId, action: BlueprintDebugAction) {
    let request = request(app, node, action);
    app.apply_blueprint_breakpoint_request(request).unwrap();
    app.poll_blueprint_breakpoints();
}

#[test]
fn offline_canvas_requests_change_personal_records_without_author_changes() {
    let (temporary, mut app, node) = fixture();
    personal_only(&mut app, |app| {
        let context = request(app, node, BlueprintDebugAction::Toggle).context;
        let target = BreakpointTarget {
            project: context.project,
            asset: context.asset,
            definition: context.definition,
            graph: context.graph,
            node,
        };
        apply(app, node, BlueprintDebugAction::Toggle);
        assert_eq!(
            records(app),
            vec![BreakpointRecord {
                target,
                enabled: true
            }]
        );
        apply(app, node, BlueprintDebugAction::SetEnabled(false));
        assert_eq!(
            records(app),
            vec![BreakpointRecord {
                target,
                enabled: false
            }]
        );
        let generation = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .generation();
        apply(app, node, BlueprintDebugAction::SetEnabled(false));
        assert_eq!(
            app.project_controller
                .breakpoint_configuration()
                .unwrap()
                .generation(),
            generation
        );
        apply(app, node, BlueprintDebugAction::SetEnabled(true));
        assert_eq!(
            records(app),
            vec![BreakpointRecord {
                target,
                enabled: true
            }]
        );
        apply(app, node, BlueprintDebugAction::Remove);
        assert!(records(app).is_empty());
        apply(app, node, BlueprintDebugAction::Toggle);
        assert_eq!(
            records(app),
            vec![BreakpointRecord {
                target,
                enabled: true
            }]
        );
        apply(app, node, BlueprintDebugAction::Toggle);
        assert!(records(app).is_empty());
    });
    // Explicit native-QA opt-in applies only to this test. Normal runs retain
    // TempDir cleanup; no old project is opened or copied into this fixture.
    if std::env::var("CELL_BLUEPRINT_DEBUG_QA_KEEP").as_deref() == Ok("1") {
        apply(&mut app, node, BlueprintDebugAction::Toggle);
        let outcome = app.project_controller.save_project();
        settle(&mut app, Some(outcome));
        let generation = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .generation();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            let status = app.project_controller.breakpoint_persistence_status();
            assert!(status.error.is_none(), "{status:?}");
            if status.saved_generation == Some(generation) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "personal write did not finish: {status:?}"
            );
            std::thread::yield_now();
        }
        let outcome = app.project_controller.close_project();
        settle(&mut app, Some(outcome));
        drop(app);
        let root = temporary.keep();
        eprintln!(
            "CELL_BLUEPRINT_DEBUG_QA_PROJECT={}\nCELL_USER_DATA_PATH={}\nCELL_BLUEPRINT_DEBUG_QA_NODE={node}",
            root.join("canvas-breakpoints.cell").display(),
            root.join("user-state").display(),
        );
    }
}

#[test]
fn canvas_requests_reject_wrong_project_asset_definition_graph_and_session() {
    let (_temporary, mut app, node) = fixture();
    personal_only(&mut app, |app| {
        apply(app, node, BlueprintDebugAction::Toggle);
        let configuration = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .clone();
        for field in ["project", "asset", "definition", "graph", "session"] {
            let mut request = request(app, node, BlueprintDebugAction::Remove);
            match field {
                "project" => request.context.project = cell_id::SystemIdGenerator.generate(),
                "asset" => request.context.asset = cell_id::SystemIdGenerator.generate(),
                "definition" => request.context.definition = cell_id::SystemIdGenerator.generate(),
                "graph" => request.context.graph = cell_id::SystemIdGenerator.generate(),
                "session" => request.context.session_generation += 1,
                _ => unreachable!(),
            }
            assert!(
                app.apply_blueprint_breakpoint_request(request).is_err(),
                "accepted stale {field}"
            );
            assert_eq!(
                app.project_controller.breakpoint_configuration().unwrap(),
                &configuration
            );
        }
    });
}

#[test]
fn canvas_request_rejects_missing_author_node_without_creating_a_record() {
    let (_temporary, mut app, _node) = fixture();
    personal_only(&mut app, |app| {
        let missing: NodeId = cell_id::SystemIdGenerator.generate();
        assert!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(missing)
                .is_none()
        );
        let configuration = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .clone();
        for action in [
            BlueprintDebugAction::Toggle,
            BlueprintDebugAction::SetEnabled(true),
            BlueprintDebugAction::Remove,
        ] {
            let request = request(app, missing, action);
            assert!(app.apply_blueprint_breakpoint_request(request).is_err());
            assert_eq!(
                app.project_controller.breakpoint_configuration().unwrap(),
                &configuration
            );
        }
    });
}

#[test]
fn stale_canvas_configuration_generation_cannot_undo_a_newer_breakpoint_action() {
    let (_temporary, mut app, node) = fixture();
    personal_only(&mut app, |app| {
        let stale = request(app, node, BlueprintDebugAction::SetEnabled(false));
        apply(app, node, BlueprintDebugAction::Toggle);
        let configuration = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .clone();
        assert!(app.apply_blueprint_breakpoint_request(stale).is_err());
        assert_eq!(
            app.project_controller.breakpoint_configuration().unwrap(),
            &configuration
        );
        assert!(records(app)[0].enabled);
        apply(app, node, BlueprintDebugAction::SetEnabled(false));
        assert!(!records(app)[0].enabled);
    });
}

#[test]
fn actual_f9_binding_toggles_the_focused_canvas_once_per_key_press() {
    let (_temporary, mut app, node) = fixture();
    // Publishing the main entry can remount the graph. F9 targets the
    // current selection on the visible canvas.
    let selected = app.project_controller.blueprint_select_node(Some(node));
    settle(&mut app, Some(selected));
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    settle(&mut app, None);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
    app.poll_blueprint_breakpoints();
    let mut manager = InputManager::new();
    manager
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    personal_only(&mut app, |app| {
        manager.handle_input_event(InputEvent::keyboard(KeyCode::F9, ElementState::Pressed));
        let input = manager.next_frame();
        assert!(input.just_triggered("blueprint.breakpoint.toggle"));
        app.process_blueprint_navigation(&input);
        app.poll_blueprint_breakpoints();
        let configured = records(app);
        assert_eq!(configured.len(), 1);
        assert_eq!(configured[0].target.node, node);
        assert!(configured[0].enabled);
        let generation = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .generation();
        app.process_blueprint_navigation(&manager.next_frame());
        app.poll_blueprint_breakpoints();
        assert_eq!(records(app), configured);
        assert_eq!(
            app.project_controller
                .breakpoint_configuration()
                .unwrap()
                .generation(),
            generation
        );
        manager.handle_input_event(InputEvent::keyboard(KeyCode::F9, ElementState::Released));
        app.process_blueprint_navigation(&manager.next_frame());
        manager.handle_input_event(InputEvent::keyboard(KeyCode::F9, ElementState::Pressed));
        app.process_blueprint_navigation(&manager.next_frame());
        app.poll_blueprint_breakpoints();
        assert!(records(app).is_empty());
    });
}

#[test]
fn breakpoint_covered_author_canvas_cannot_receive_pause_navigation_or_f9() {
    let (_temporary, mut app, _) = fixture();
    assert!(app.debug_author_canvas_visible());
    assert!(app.blueprint_views.canvas_geometry().is_some());
    app.with_workbench_mut(|workbench| {
        workbench.set_exclusive_body(Some(Box::new(eui::Label::new("Runtime surface"))));
    });
    // The retained author's old geometry can still be present. It is not an
    // active paint/input surface while the runtime owns the exclusive body.
    assert!(app.blueprint_views.canvas_geometry().is_some());
    assert!(!app.debug_author_canvas_visible());
}
