//! Hidden retained output keeps its bounded transport live without updating its widgets.
use super::*;
use crate::output_service::{OutputOrigin, OutputSource};
use crate::project_controller::ProjectAssetTemplate;
use eui::Widget;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn ui_fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};
    // This test owns a UI project, not a Blueprint form. Wait for actual IO receipts
    // rather than rendering a busy Blueprint fixture through a short wall deadline.
    fn settle_ui(
        app: &mut CellEditor,
        initial: Option<ProjectControllerOutcome>,
        ready: &mpsc::Receiver<()>,
        deadline: Instant,
        stage: &str,
    ) {
        if let Some(outcome) = initial {
            assert!(outcome.error_code.is_none(), "{stage}: {outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let pending = |app: &CellEditor| {
            app.project_controller.has_pending_operation()
                || app.project_controller.has_pending_publication()
                || app.project_controller.has_pending_author_operation()
                || app.project_controller.background_read_in_flight_for_test()
        };
        loop {
            // Consume the original publication lane without starting autosave from
            // each polling iteration; an explicit save below establishes the baseline.
            for _ in 0..16 {
                let Some(outcome) = app.project_controller.poll_async_without_publication() else {
                    break;
                };
                let retrying_cursor_read = matches!(
                    outcome.error_code,
                    Some(
                        crate::project_controller::ProjectControllerErrorCode::Session(
                            cell_project::ProjectSessionErrorCode::Busy
                        )
                    )
                ) && !outcome.discard_submitted_edit
                    && outcome
                        .status
                        .starts_with("project session edit cursor failed")
                    && app.project_controller.has_pending_author_operation();
                assert!(
                    outcome.error_code.is_none() || retrying_cursor_read,
                    "{stage}: {outcome:?}; {}",
                    app.project_controller.source_busy_observation_for_test()
                );
                app.apply_project_outcome(outcome);
            }
            if !pending(app) {
                // Materialize newly accepted UI geometry once, then recheck any
                // receipt dispatched by that real application frame.
                frame(app);
                if !pending(app) {
                    return;
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "{stage}: real UI fixture did not settle: pending={} author={} publication={} read={} active={:?}",
                app.project_controller.has_pending_operation(),
                app.project_controller.has_pending_author_operation(),
                app.project_controller.has_pending_publication(),
                app.project_controller.background_read_in_flight_for_test(),
                app.project_controller.active_document()
            );
            match ready.recv_timeout(remaining.min(Duration::from_millis(100))) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    panic!("{stage}: project completion waker disconnected")
                }
            }
        }
    }
    let temporary = tempfile::tempdir().unwrap();
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let (send, ready) = mpsc::channel();
    app.project_controller
        .set_host_completion_waker(Arc::new(move || {
            let _ = send.send(());
        }));
    let deadline = Instant::now() + Duration::from_secs(60);
    let outcome =
        app.project_controller
            .create_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("hidden-output.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle_ui(&mut app, Some(outcome), &ready, deadline, "create project");
    let before: Vec<_> = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let outcome = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Ui);
    settle_ui(&mut app, Some(outcome), &ready, deadline, "create UI");
    let ui = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, _)| !before.contains(id))
        .unwrap()
        .0;
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: ui.to_string(),
        },
    });
    settle_ui(&mut app, None, &ready, deadline, "open UI");
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: ui.to_string(),
        }]);
    settle_ui(&mut app, Some(outcome), &ready, deadline, "set main");
    let outcome = app.project_controller.save_project();
    settle_ui(&mut app, Some(outcome), &ready, deadline, "save project");
    assert_eq!(app.project_controller.active_ui_asset(), Some(ui));
    assert!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .is_some()
    );
    (temporary, app, ui)
}

fn frame(app: &mut CellEditor) {
    let mut input = input::UiInputCollector::default();
    let input = input.next_frame_with_delta(None, 1. / 60.);
    let frame = app.update(&input, SIZE);
    app.process_frame(frame, SIZE);
}
fn row_count(app: &CellEditor) -> usize {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.run_output.log_source(), |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::LogView>()
                .unwrap()
                .rows()
                .len()
        })
        .unwrap()
}
fn label_texts(app: &CellEditor) -> Vec<String> {
    fn visit(widget: &dyn Widget, labels: &mut Vec<String>) {
        if let Some(label) = widget.as_any().downcast_ref::<eui::Label>() {
            labels.push(label.text().to_owned());
        }
        widget.visit_all_children(&mut |child| visit(child, labels));
    }
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.run_output.root_id(), |widget| {
            let mut labels = Vec::new();
            visit(widget, &mut labels);
            labels
        })
        .unwrap()
}

#[test]
fn exclusive_run_collects_hidden_console_without_view_mutation_and_reveals_latest_before_another_frame()
 {
    let (_temp, mut app, ui) = ui_fixture();
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    super::application_run_tests::start_application_run_until_terminal(&mut app);
    assert!(!app.tool_view_visible("run-output"));
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.run_output.root_id(), |_| ())
            .is_some()
    );
    app.show_run_output();
    frame(&mut app);
    assert!(app.tool_view_visible("run-output"));
    let before_rows = row_count(&app);
    let before_labels = label_texts(&app);
    let before_entries = app.run_output.entries().len();
    let (run_id, before_time) = {
        let shared = app.application_run_ui.shared.borrow();
        let observation = shared.as_ref().unwrap().run.observe();
        assert_eq!(observation.state, cell_runtime::RunState::Running);
        (observation.run, observation.active_time)
    };
    app.toggle_output_console();
    frame(&mut app);
    assert!(!app.tool_view_visible("run-output"));
    for index in 0..10 {
        app.run_output.publish_console(
            OutputSource {
                origin: OutputOrigin::Ui,
                asset: Some(ui),
                display_name: "Hidden UI.eui".into(),
            },
            Some(run_id),
            None,
            None,
            &format!("hidden transport {index}"),
        );
        frame(&mut app);
    }
    assert_eq!(app.run_output.entries().len(), before_entries + 10);
    assert_eq!(row_count(&app), before_rows);
    assert_eq!(label_texts(&app), before_labels);
    {
        let shared = app.application_run_ui.shared.borrow();
        let observation = shared.as_ref().unwrap().run.observe();
        assert_eq!(observation.state, cell_runtime::RunState::Running);
        assert!(observation.active_time > before_time);
    }
    // The explicit reveal projects accepted data immediately, before another input/frame.
    app.show_run_output();
    assert!(app.tool_view_visible("run-output"));
    assert_eq!(row_count(&app), app.run_output.entries().len());
    assert_ne!(label_texts(&app), before_labels);
    app.toggle_output_console();
    frame(&mut app);
    assert!(!app.tool_view_visible("run-output"));
    app.stop_application_run();
    frame(&mut app);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.tool_view_visible("run-output"));
    assert_eq!(row_count(&app), app.run_output.entries().len());
    let stopped_status = app.application_run_ui.status.clone();
    assert_eq!(app.run_output.status(), stopped_status);
    assert!(label_texts(&app).contains(&stopped_status));
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
}

#[test]
fn output_visibility_uses_current_active_attachment_across_tabs_and_workbench_modes() {
    let mut app = CellEditor::new();
    frame(&mut app);
    app.show_run_output();
    frame(&mut app);
    assert!(app.tool_view_visible("run-output"));
    let (region, host, _) = app.tool_view_owner("run-output").unwrap();
    let (_, project_host, project_container) = app.tool_view_owner("project").unwrap();
    assert_eq!(host, project_host);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap()
                .set_active_key(&project_container);
        });
    assert!(!app.tool_view_visible("run-output"));
    app.show_run_output();
    assert!(app.tool_view_visible("run-output"));
    app.with_workbench_mut(|workbench| workbench.set_region_visible(region, false));
    assert!(!app.tool_view_visible("run-output"));
    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(region, true);
        workbench.set_editor_maximized(true);
    });
    assert!(!app.tool_view_visible("run-output"));
    app.with_workbench_mut(|workbench| {
        workbench.set_editor_maximized(false);
        workbench.set_panel_maximized(true);
    });
    assert_eq!(
        app.tool_view_visible("run-output"),
        region == WorkbenchRegion::Panel
    );
    app.with_workbench_mut(|workbench| {
        workbench.set_panel_maximized(false);
        workbench.set_exclusive_body(Some(Box::new(eui::Label::new("Runtime body"))));
    });
    assert!(!app.tool_view_visible("run-output"));
    app.with_workbench_mut(|workbench| {
        workbench.set_exclusive_auxiliary_region(Some(region));
    });
    assert!(app.tool_view_visible("run-output"));
    app.with_workbench_mut(|workbench| {
        workbench.set_exclusive_auxiliary_region(None);
    });
    assert!(!app.tool_view_visible("run-output"));
}
