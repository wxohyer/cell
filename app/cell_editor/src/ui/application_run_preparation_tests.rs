//! Background preparation uses the real CellEditor/ProjectSession and owning Host service.
//! Setup may lay out author views; after start none of these tests call update/render/tick.
use super::blueprint_tests::{fixture, settle};
use super::*;
use cell_project::{ProjectAuthorDocumentRequest, ProjectSessionHandle};
use cell_storage::OperationContext;
use eui_winit::EuiApplication;
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

fn main_blueprint() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let (temp, mut app, asset) = fixture();
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: asset.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    (temp, app, asset)
}
fn port(app: &CellEditor) -> ProjectSessionHandle {
    app.project_controller.application_run_source().unwrap().0
}
fn author(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
) -> cell_project::ProjectAuthorDocument {
    let snapshot = session.current_explorer_snapshot().unwrap();
    let deadline = web_time::Instant::now() + Duration::from_secs(10);
    loop {
        let result = pollster::block_on(session.read_author_document(
            ProjectAuthorDocumentRequest {
                project: snapshot.project_id,
                asset,
                expected_project_revision: cell_project::ProjectRevision::new(snapshot.generation),
                max_bytes: 32 * 1024 * 1024,
            },
            OperationContext::default(),
        ));
        match result {
            Ok(document) => return document,
            Err(error)
                if error.code() == cell_project::ProjectSessionErrorCode::Busy
                    && web_time::Instant::now() < deadline =>
            {
                // Only repeat this read at the same exact published revision.
                // No Host receipts, commands, frames or VM clocks are advanced.
                std::thread::yield_now();
            }
            Err(error) => panic!("author observation failed: {error:?}"),
        }
    }
}
fn notified(app: &mut CellEditor) -> mpsc::Receiver<()> {
    let (send, receive) = mpsc::channel();
    app.application_run_ui
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = send.send(());
        })));
    receive
}
fn finished(receive: &mpsc::Receiver<()>) {
    receive
        .recv_timeout(Duration::from_secs(30))
        .expect("real preparation worker must publish and wake its host");
}
fn no_install(app: &CellEditor) {
    assert!(app.application_run_ui.preparing.is_none());
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.view.is_none());
    assert!(app.application_run_ui.deferred_start_input.is_none());
    assert!(!app.application_run_ui.tasks.is_pending());
}
#[test]
fn host_work_alone_consumes_preparation_without_ui_frame_vm_step_or_author_write() {
    let (_temp, mut app, asset) = main_blueprint();
    let session = port(&app);
    let before = author(&session, asset);
    let history = session.history_state().unwrap();
    let ready = notified(&mut app);
    app.start_application_run().unwrap();
    finished(&ready);
    assert!(app.application_run_ui.preparing.is_some());
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.tasks.is_pending());
    let sequence = app.application_run_ui.preparing.as_ref().unwrap().sequence;
    let deadline = web_time::Instant::now() + Duration::from_secs(30);
    let mut advanced = false;
    let mut services = 0usize;
    // A resolver wake is not proof that the owning Host consumed every receipt.
    // Only service the actual Host; do not inject a UI frame or advance the VM.
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        advanced |= EuiApplication::service_host_work(&mut app);
        services += 1;
        if let Some((completed, Err(error))) = &app.application_run_ui.automation_start_outcome {
            assert_ne!(
                *completed, sequence,
                "Host preparation failed: sequence={sequence} services={services} error={error:?}"
            );
        }
        assert!(
            web_time::Instant::now() < deadline,
            "Host preparation receipt not consumed: sequence={sequence} services={services} preparing={:?} task_pending={} outcome={:?}",
            app.application_run_ui
                .preparing
                .as_ref()
                .map(|preparing| preparing.sequence),
            app.application_run_ui.tasks.is_pending(),
            app.application_run_ui.automation_start_outcome,
        );
        if app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(advanced, "ready runtime work must request Host advancement");
    assert!(app.application_run_ui.preparing.is_none());
    assert!(!app.application_run_ui.tasks.is_pending());
    let initial = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe();
    assert_eq!(initial.active_time, Duration::ZERO);
    assert!(
        initial.tasks > 0,
        "startup remains queued, not executed during preparation service"
    );
    assert!(initial.ready_items > 0);
    assert_eq!(initial.faulted_instances, 0);
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );
    for _ in 0..4 {
        assert!(
            !EuiApplication::service_host_work(&mut app),
            "unrelated wakes do not advance idle runtime work"
        );
        let observed = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe();
        assert_eq!(observed.active_time, initial.active_time);
        assert_eq!(observed.tasks, initial.tasks);
        assert_eq!(observed.ready_items, initial.ready_items);
        assert_eq!(observed.run, initial.run);
    }
    assert_eq!(author(&session, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    app.stop_application_run();
    assert_eq!(author(&session, asset), before);
}
#[test]
fn host_work_discards_completed_cancelled_receipt_and_preserves_waker_for_next_start() {
    let (_temp, mut app, asset) = main_blueprint();
    let session = port(&app);
    let before = author(&session, asset);
    let ready = notified(&mut app);
    app.start_application_run().unwrap();
    finished(&ready);
    let cancelled = app.application_run_ui.preparing.as_ref().unwrap().sequence;
    app.stop_application_run();
    assert!(EuiApplication::service_host_work(&mut app));
    no_install(&app);
    assert_eq!(
        app.application_run_ui
            .automation_start_outcome
            .as_ref()
            .unwrap()
            .0,
        cancelled
    );
    assert!(
        app.application_run_ui
            .automation_start_outcome
            .as_ref()
            .unwrap()
            .1
            .is_err()
    );
    assert_eq!(author(&session, asset), before);
    // No re-registration of the completion callback after cancel/stop.
    app.start_application_run().unwrap();
    finished(&ready);
    assert!(app.application_run_ui.preparing.as_ref().unwrap().sequence > cancelled);
    let sequence = app.application_run_ui.preparing.as_ref().unwrap().sequence;
    let deadline = web_time::Instant::now() + Duration::from_secs(30);
    let mut advanced = false;
    // A preserved waker may already contain the cancelled worker's notification.
    // Consume the new sequence's actual receipts, including personal settings,
    // without injecting a frame or advancing the independent VM clock.
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        advanced |= EuiApplication::service_host_work(&mut app);
        assert!(
            web_time::Instant::now() < deadline,
            "restarted preparation {sequence} did not finish: {} / {:?}",
            app.application_run_ui.status,
            app.application_run_ui.automation_start_outcome,
        );
        if app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
            let _ = ready.recv_timeout(Duration::from_millis(1));
        }
    }
    assert!(advanced);
    assert_eq!(
        app.application_run_ui.automation_start_outcome,
        Some((sequence, Ok(())))
    );
    assert!(app.application_run_ui.shared.borrow().is_some());
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .active_time,
        Duration::ZERO
    );
    assert_eq!(author(&session, asset), before);
    app.stop_application_run();
}
#[test]
fn host_work_rejects_late_sequence_without_installing_a_newer_preparation() {
    let (_temp, mut app, asset) = main_blueprint();
    let session = port(&app);
    let before = author(&session, asset);
    let ready = notified(&mut app);
    app.start_application_run().unwrap();
    finished(&ready);
    // Model an old completion arriving after its sequence was retired. The worker
    // owns its immutable old sequence; the current preparation must not adopt it.
    app.application_run_ui.preparing.as_mut().unwrap().sequence += 1;
    assert!(EuiApplication::service_host_work(&mut app));
    no_install(&app);
    assert!(
        app.application_run_ui
            .automation_start_outcome
            .as_ref()
            .unwrap()
            .1
            .is_err()
    );
    assert_eq!(author(&session, asset), before);
}
#[test]
fn host_work_rejects_completed_preparation_after_project_session_is_closed() {
    let (_temp, mut app, _asset) = main_blueprint();
    let ready = notified(&mut app);
    app.start_application_run().unwrap();
    finished(&ready);
    let generation = app.project_controller.application_session_generation();
    let outcome = app.project_controller.close_project();
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    assert_ne!(
        app.project_controller.application_session_generation(),
        generation
    );
    EuiApplication::service_host_work(&mut app);
    no_install(&app);
    assert!(app.project_controller.current_project_id().is_none());
    assert!(app.application_run_ui.bound_session_generation.is_none());
}

#[test]
fn host_work_never_installs_old_completion_into_a_new_project() {
    let (temp, mut app, _asset) = main_blueprint();
    let old_project = app.project_controller.current_project_id().unwrap();
    let old_generation = app.project_controller.application_session_generation();
    let ready = notified(&mut app);
    app.start_application_run().unwrap();
    finished(&ready);
    let outcome = app.project_controller.close_project();
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    let outcome =
        app.project_controller
            .create_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("other.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    // Consume both the project-opening receipt and the retired runtime completion
    // through the Host safe point, without drawing or advancing any simulation.
    let deadline = web_time::Instant::now() + Duration::from_secs(30);
    while app.project_controller.has_pending_operation() {
        EuiApplication::service_host_work(&mut app);
        assert!(app.application_run_ui.shared.borrow().is_none());
        assert!(
            web_time::Instant::now() < deadline,
            "new project operation did not finish"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    EuiApplication::service_host_work(&mut app);
    no_install(&app);
    assert_ne!(
        app.project_controller.current_project_id(),
        Some(old_project)
    );
    assert!(app.project_controller.current_project_id().is_some());
    assert_ne!(
        app.project_controller.application_session_generation(),
        old_generation
    );
    assert!(app.application_run_ui.bound_session_generation.is_none());
}
