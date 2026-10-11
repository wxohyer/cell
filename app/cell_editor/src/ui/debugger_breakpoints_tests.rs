//! Fresh-project offline controls; no VM, compatibility fixture or author writes.
use super::super::blueprint_tests::settle;
use super::*;
use crate::command::ProjectSelection;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use eui_winit::PlatformKind;
use std::time::{Duration, Instant};

fn fixture() -> (tempfile::TempDir, CellEditor, BreakpointRecord) {
    let root = "/Volumes/App/codex/cell-blueprint-debugging-20261011";
    std::fs::create_dir_all(root).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("p3-offline-controls-")
        .tempdir_in(root)
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(directory.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            directory
                .path()
                .join("offline.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.project_controller.breakpoint_configuration().is_err() {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "personal configuration did not load"
        );
        std::thread::yield_now();
    }
    let mut ids = SequenceIdGenerator::new(100);
    let record = BreakpointRecord {
        target: BreakpointTarget {
            project: app.project_controller.current_project_id().unwrap(),
            asset: ids.generate(),
            definition: ids.generate(),
            graph: ids.generate(),
            node: ids.generate(),
        },
        enabled: true,
    };
    (directory, app, record)
}

fn records(app: &CellEditor) -> Vec<BreakpointRecord> {
    let configuration = app.project_controller.breakpoint_configuration().unwrap();
    configuration
        .page(
            configuration.project(),
            configuration.generation(),
            0,
            MAX_PAGE_RECORDS,
        )
        .unwrap()
        .records
}

#[test]
fn offline_selected_controls_keep_disabled_records_and_require_explicit_clear() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    app.open_runtime_debugger().unwrap();
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.breakpoint_list_model().available);
    assert!(
        app.execute_debugger_intent(DebuggerIntent::RemoveSelectedBreakpoint)
            .is_err()
    );
    assert_eq!(records(&app), vec![record]);

    app.execute_debugger_intent(DebuggerIntent::SelectBreakpoint(0))
        .unwrap();
    app.execute_debugger_intent(DebuggerIntent::ToggleSelectedBreakpoint)
        .unwrap();
    assert_eq!(
        records(&app),
        vec![BreakpointRecord {
            enabled: false,
            ..record
        }]
    );
    assert_eq!(app.debugger_ui.selected_breakpoint, Some(record.target));
    app.execute_debugger_intent(DebuggerIntent::Refresh)
        .unwrap();
    app.sync_runtime_debugger();
    assert_eq!(app.debugger_ui.selected_breakpoint, Some(record.target));
    app.execute_debugger_intent(DebuggerIntent::ToggleSelectedBreakpoint)
        .unwrap();
    assert_eq!(records(&app), vec![record]);
    app.execute_debugger_intent(DebuggerIntent::RemoveSelectedBreakpoint)
        .unwrap();
    assert!(records(&app).is_empty());

    let generation = app
        .project_controller
        .breakpoint_configuration()
        .unwrap()
        .generation();
    app.project_controller
        .set_breakpoint(generation, record)
        .unwrap();
    app.sync_runtime_debugger();
    assert_eq!(app.debugger_ui.selected_breakpoint, None);
    app.execute_debugger_intent(DebuggerIntent::ClearBreakpoints)
        .unwrap();
    assert!(records(&app).is_empty());
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn first_offline_debugger_tab_selection_mounts_personal_breakpoints_without_run() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    assert!(app.debugger_ui.view.is_none());
    assert!(!app.poll_runtime_debugger());
    app.show_runtime_debugger_panel();
    assert!(app.poll_runtime_debugger());
    assert!(app.debugger_ui.view.is_some());
    assert!(app.breakpoint_list_model().available);
    assert_eq!(
        app.debugger_ui.breakpoint_page.as_ref().unwrap().records,
        vec![record]
    );
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.preparing.is_none());
}

#[test]
fn stale_configuration_rejects_retained_clear_before_reprojection() {
    let (_directory, mut app, record) = fixture();
    app.project_controller.set_breakpoint(0, record).unwrap();
    app.open_runtime_debugger().unwrap();
    app.execute_debugger_intent(DebuggerIntent::SelectBreakpoint(0))
        .unwrap();
    let disabled = BreakpointRecord {
        enabled: false,
        ..record
    };
    app.project_controller.set_breakpoint(1, disabled).unwrap();
    assert!(
        app.execute_debugger_intent(DebuggerIntent::ClearBreakpoints)
            .is_err()
    );
    assert!(
        app.execute_debugger_intent(DebuggerIntent::ToggleSelectedBreakpoint)
            .is_err()
    );
    assert_eq!(records(&app), vec![disabled]);
    app.sync_runtime_debugger();
    assert_eq!(app.debugger_ui.selected_breakpoint, Some(record.target));
    app.execute_debugger_intent(DebuggerIntent::RemoveSelectedBreakpoint)
        .unwrap();
    assert!(records(&app).is_empty());
}

#[test]
fn retained_list_rejects_another_project_and_reopened_session_even_at_same_generation() {
    let mut ids = SequenceIdGenerator::new(1);
    let project = ids.generate();
    let other_project = ids.generate();
    let configuration = BreakpointConfiguration::new(project);
    let lease = BreakpointListLease {
        project,
        session: 7,
        generation: 0,
    };
    assert!(lease.validate(Some(project), 7, &configuration).is_ok());
    assert!(lease.validate(Some(project), 8, &configuration).is_err());
    assert!(
        lease
            .validate(Some(other_project), 7, &configuration)
            .is_err()
    );
    assert!(lease.validate(None, 7, &configuration).is_err());
    assert!(
        lease
            .validate(
                Some(project),
                7,
                &BreakpointConfiguration::new(other_project)
            )
            .is_err()
    );
}

#[test]
fn offline_pagination_reports_total_and_never_truncates_the_configuration() {
    let (_directory, mut app, record) = fixture();
    let mut ids = SequenceIdGenerator::new(1_000);
    for generation in 0..(MAX_PAGE_RECORDS + 1) {
        let mut record = record;
        record.target.node = ids.generate();
        app.project_controller
            .set_breakpoint(generation as u64, record)
            .unwrap();
    }
    app.open_runtime_debugger().unwrap();
    let page = app.debugger_ui.breakpoint_page.as_ref().unwrap();
    assert_eq!(page.total, MAX_PAGE_RECORDS + 1);
    assert_eq!(page.records.len(), MAX_PAGE_RECORDS);
    assert!(app.breakpoint_list_model().next);
    assert!(!app.breakpoint_list_model().previous);
    app.execute_debugger_intent(DebuggerIntent::NextBreakpoints)
        .unwrap();
    let page = app.debugger_ui.breakpoint_page.as_ref().unwrap();
    assert_eq!(page.offset, MAX_PAGE_RECORDS);
    assert_eq!(page.records.len(), 1);
    assert!(app.breakpoint_list_model().previous);
    assert!(!app.breakpoint_list_model().next);
    app.execute_debugger_intent(DebuggerIntent::PreviousBreakpoints)
        .unwrap();
    assert_eq!(app.debugger_ui.breakpoint_page.as_ref().unwrap().offset, 0);
    assert_eq!(
        app.project_controller
            .breakpoint_configuration()
            .unwrap()
            .len(),
        MAX_PAGE_RECORDS + 1
    );
}

#[test]
fn paused_personal_target_uses_code_identity_and_rejects_foreign_or_generated_locations() {
    let mut ids = SequenceIdGenerator::new(1);
    let project: db::ProjectId = ids.generate();
    let library: db::AssetId = ids.generate();
    let endpoint: db::AssetId = ids.generate();
    let definition = ids.generate();
    let source = ::blueprint::DefinitionSourceKey {
        resource: ::blueprint::FrozenResourceRef {
            project: project.into_raw(),
            resource: library.into_raw(),
            kind: ::blueprint::ResourceKind::Blueprint,
            version: ::blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [7; 32],
            },
        },
        definition,
    };
    let mut location = ::blueprint::SourceLocation {
        owner: ::blueprint::SourceOwner {
            project: project.into_raw(),
            resource: library.into_raw(),
            definition,
        },
        graph: ids.generate(),
        node: Some(ids.generate()),
        pin: None,
        port: None,
    };
    let target = personal_breakpoint_target(source, &location).unwrap();
    assert_eq!(target.asset, library);
    assert_ne!(target.asset, endpoint);
    location.owner.resource = endpoint.into_raw();
    assert!(personal_breakpoint_target(source, &location).is_err());
    location.owner.resource = library.into_raw();
    location.node = None;
    assert!(personal_breakpoint_target(source, &location).is_err());
}
