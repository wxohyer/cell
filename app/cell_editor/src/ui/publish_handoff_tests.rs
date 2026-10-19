//! Real saved publication + original async receipt, with only native path choice
//! replaced once. No OS input or real file dialog is used by these CPU tests.
use super::*;
use eui_winit::EuiApplication;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const SIZE: Vec2 = Vec2::new(1200., 800.);

fn saved_fixture(name: &str) -> scene_tests::Fixture {
    let mut fixture = scene_tests::Fixture::new(name);
    let app = &mut fixture.app;
    let asset = app.project_controller.active_document().unwrap().0;
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: asset.to_string(),
        }]);
    blueprint_tests::settle(app, Some(outcome));
    let saved = app.project_controller.save_project();
    blueprint_tests::settle(app, Some(saved));
    app.project_controller
        .hold_background_publication_for_test(true);
    fixture
}

/// The original project worker is released only after update has returned its
/// content frame. Its callback confirms completion without polling the result.
fn completed_after_update(app: &mut CellEditor) -> UiFrame {
    let release = app.project_controller.pause_writer_for_test();
    let outcome = app
        .project_controller
        .export_saved_run_package(cell_blueprint_function::LibraryTarget::Native);
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    assert!(app.project_controller.has_pending_operation());
    app.apply_project_outcome(outcome);
    let (send, receive) = mpsc::channel();
    app.project_controller
        .set_project_task_completion_waker_for_test(Arc::new(move || {
            // The exact host replaced by pause_writer_for_test owns this publication;
            // no recent-project, session-save or resource host can emit this callback.
            let _ = send.send(());
        }));
    let frame = app.update(&eui::UiInputFrame::default(), SIZE);
    assert_eq!(app.package_picker.save_requests_for_test(), 0);
    release.send(()).unwrap();
    receive
        .recv_timeout(Duration::from_secs(30))
        .expect("real publication worker did not finish");
    assert!(
        app.project_controller.has_pending_operation(),
        "callback must not consume the result"
    );
    frame
}

fn no_input_frame(app: &mut CellEditor) {
    let frame = app.update(&eui::UiInputFrame::default(), SIZE);
    app.process_frame(frame, SIZE);
}

fn finish_original_picker_receipt(app: &mut CellEditor) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        no_input_frame(app);
        if !app.package_picker.is_pending() {
            let mut status = String::new();
            app.with_workbench_mut(|workbench| status = workbench.chrome().status_left.clone());
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "original file receipt remained pending"
        );
        std::thread::yield_now();
    }
}

#[test]
fn late_publication_opens_once_without_new_input_and_cancel_uses_original_receipt() {
    let mut fixture = saved_fixture("LatePublishCancel");
    fixture.app.package_picker.select_next_save_for_test(None);
    let frame = completed_after_update(&mut fixture.app);
    fixture.app.process_frame(frame, SIZE);
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 1);
    assert!(fixture.app.package_picker.is_pending());
    assert!(
        fixture
            .app
            .project_controller
            .take_runtime_export()
            .is_none()
    );
    let status = finish_original_picker_receipt(&mut fixture.app);
    assert!(status.contains("已取消保存已发布项目"), "{status}");
    no_input_frame(&mut fixture.app);
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 1);
}

#[test]
fn picker_busy_keeps_real_published_bytes_then_saves_and_verifies_once() {
    let mut fixture = saved_fixture("LatePublishBusy");
    let path = fixture._temporary.path().join("Published.cellapp");
    fixture
        .app
        .package_picker
        .select_next_save_for_test(Some(path.clone()));
    fixture.app.package_picker.hold_pending_for_test();
    let frame = completed_after_update(&mut fixture.app);
    fixture.app.process_frame(frame, SIZE);
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 0);
    assert!(!path.exists());
    fixture.app.package_picker.finish_held_pending_for_test();
    no_input_frame(&mut fixture.app);
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 1);
    let status = finish_original_picker_receipt(&mut fixture.app);
    assert!(status.contains("已发布项目已保存"), "{status}");
    let bytes = std::fs::read(&path).unwrap();
    let reader = cell_release::ReleaseReader::open(
        cell_release::SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &cell_storage::OperationContext::default(),
    )
    .unwrap();
    reader
        .verify_all(&cell_storage::OperationContext::default())
        .unwrap();
    assert_eq!(
        reader.index().manifest.target_profiles[0].id,
        "native.raster"
    );
    no_input_frame(&mut fixture.app);
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 1);
}

#[test]
fn queued_export_is_not_handed_to_a_replacement_project_session() {
    let mut fixture = saved_fixture("LatePublishOldSession");
    let old = fixture.app.project_controller.current_project_id();
    fixture.app.package_picker.select_next_save_for_test(None);
    fixture.app.package_picker.hold_pending_for_test();
    let frame = completed_after_update(&mut fixture.app);
    fixture.app.process_frame(frame, SIZE);
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 0);
    let replacement = fixture._temporary.path().join("Replacement.cell");
    let opened = fixture.app.project_controller.create_project(
        crate::command::ProjectSelection::NativePath(replacement.to_string_lossy().into_owned()),
    );
    blueprint_tests::settle(&mut fixture.app, Some(opened));
    assert_ne!(fixture.app.project_controller.current_project_id(), old);
    fixture.app.package_picker.finish_held_pending_for_test();
    no_input_frame(&mut fixture.app);
    assert!(!fixture.app.package_picker.is_pending());
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 0);
    assert!(
        fixture
            .app
            .project_controller
            .take_runtime_export()
            .is_none()
    );
}
