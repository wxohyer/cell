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
        if !app.package_picker.is_pending()
            && !app.project_controller.runtime_export_work_pending()
            && !app.project_controller.has_pending_operation()
        {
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
    assert!(!fixture.app.package_picker.is_pending());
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

#[test]
fn idle_host_service_delivers_without_a_new_input_or_render_frame() {
    let mut fixture = saved_fixture("IdlePublishDelivery");
    let path = fixture._temporary.path().join("Idle.cellapp");
    fixture
        .app
        .package_picker
        .select_next_save_for_test(Some(path.clone()));
    let _frame = completed_after_update(&mut fixture.app);
    // The previously built frame is intentionally never processed. The original
    // Host service consumes the completed build, choice, write and install.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !path.exists() {
        fixture.app.service_host_work();
        if Instant::now() >= deadline {
            let mut status = String::new();
            fixture.app.with_workbench_mut(|workbench| {
                status = workbench.chrome().status_left.clone();
            });
            panic!(
                "idle publication did not deliver: status={status:?}; picker_pending={}; choices={}; export_pending={}; {}; {}",
                fixture.app.package_picker.is_pending(),
                fixture.app.package_picker.save_requests_for_test(),
                fixture.app.project_controller.runtime_export_work_pending(),
                fixture
                    .app
                    .project_controller
                    .runtime_export_observation_for_test(),
                fixture
                    .app
                    .project_controller
                    .source_busy_observation_for_test()
            );
        }
        std::thread::yield_now();
    }
    assert_eq!(fixture.app.package_picker.save_requests_for_test(), 1);
    assert!(!fixture.app.project_controller.runtime_export_work_pending());
    let bytes = std::fs::read(path).unwrap();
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
}

#[test]
fn native_runtime_delivery_does_not_clobber_an_existing_target() {
    let mut fixture = saved_fixture("PublishNoClobber");
    let path = fixture._temporary.path().join("Existing.cellapp");
    std::fs::write(&path, b"original target remains complete").unwrap();
    fixture
        .app
        .package_picker
        .select_next_save_for_test(Some(path.clone()));
    let frame = completed_after_update(&mut fixture.app);
    fixture.app.process_frame(frame, SIZE);
    let status = finish_original_picker_receipt(&mut fixture.app);
    assert_eq!(
        std::fs::read(path).unwrap(),
        b"original target remains complete"
    );
    assert!(!status.contains("已发布项目已保存"), "{status}");
    assert!(status.contains("文件未交付"), "{status}");
}

#[test]
fn changed_author_cursor_after_staging_refuses_final_installation() {
    let mut fixture = saved_fixture("PublishCursorAfterStage");
    let path = fixture._temporary.path().join("Rejected.cellapp");
    fixture
        .app
        .package_picker
        .select_next_save_for_test(Some(path.clone()));
    let frame = completed_after_update(&mut fixture.app);
    let (send, receive) = mpsc::channel();
    fixture
        .app
        .project_controller
        .set_project_task_completion_waker_for_test(Arc::new(move || {
            let _ = send.send(());
        }));
    fixture.app.process_frame(frame, SIZE);
    receive
        .recv_timeout(Duration::from_secs(30))
        .expect("original stage worker did not settle");
    assert!(!path.exists(), "staging must never install the destination");
    let source = fixture.app.project_controller.automation_session().unwrap();
    let cursor = source.edit_cursor().unwrap();
    let published =
        cell_project::ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let accepted = pollster::block_on(source.accept_session_edit(
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator),
        cell_project::ProjectCommand::CreateCheckpoint {
            message: "A real later accepted edit".into(),
        },
        "A real later accepted edit".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let status = finish_original_picker_receipt(&mut fixture.app);
    assert!(!path.exists(), "a staged old cursor must not be delivered");
    assert!(status.contains("原来源失效"), "{status}");
    assert_eq!(source.edit_cursor().unwrap(), accepted.to);
}

#[cfg(unix)]
#[test]
fn host_close_drains_queued_read_replies_and_resumes_admission_after_refusal() {
    use crate::automation::{
        Automation, Request,
        protocol::{Envelope, PROTOCOL_VERSION, REQUEST_SCHEMA_ID},
        transport::InProcessTransport,
    };
    let mut fixture = saved_fixture("PublishCloseReadQueue");
    let (transport, client) = InProcessTransport::new(Arc::new(|| {}));
    fixture.app.automation = Some(Automation::with_transport(transport, Arc::new(|| {})).unwrap());
    let instance = fixture
        .app
        .automation
        .as_ref()
        .unwrap()
        .instance()
        .instance
        .clone();
    let envelope = || Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        request_id: uuid::Uuid::new_v4().to_string(),
        instance: instance.clone(),
        grant: None,
        request: Request::Attach,
    };
    let mut responses = (0..32)
        .map(|_| Some(client.enqueue(envelope()).unwrap()))
        .collect::<Vec<_>>();
    assert!(!fixture.app.automation.as_ref().unwrap().is_mutating());
    assert!(
        !fixture.app.can_close_host_window(),
        "queued read replies must block close"
    );
    responses.push(Some(
        client
            .enqueue(envelope())
            .expect("refused close must resume admission"),
    ));
    let deadline = Instant::now() + Duration::from_secs(10);
    while responses.iter().any(Option::is_some) {
        fixture.app.service_host_work();
        for response in &mut responses {
            if let Some(pending) = response
                && let Ok(result) = pending.try_recv()
            {
                assert!(result.is_ok(), "{result:?}");
                *response = None;
            }
        }
        assert!(
            Instant::now() < deadline,
            "original read replies did not drain"
        );
        std::thread::yield_now();
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !fixture.app.can_close_host_window() {
        fixture.app.service_host_work();
        assert!(Instant::now() < deadline, "drained Host could not close");
        std::thread::yield_now();
    }
    assert_eq!(
        client.enqueue(envelope()).err().unwrap().code,
        "busy",
        "successful close keeps the original ingress barrier until exit"
    );
}

#[cfg(unix)]
#[test]
fn host_close_retains_an_accepted_nonmutating_publication_until_real_delivery_drains() {
    use crate::automation::{
        Automation, Request,
        protocol::{AuthorContext, Envelope, PROTOCOL_VERSION, REQUEST_SCHEMA_ID},
        transport::{InProcessClient, InProcessTransport},
    };
    fn request(
        app: &mut CellEditor,
        client: &InProcessClient,
        instance: &str,
        grant: Option<String>,
        request: Request,
    ) -> serde_json::Value {
        let response = client
            .enqueue(Envelope {
                schema_id: REQUEST_SCHEMA_ID.into(),
                version: PROTOCOL_VERSION,
                request_id: uuid::Uuid::new_v4().to_string(),
                instance: instance.into(),
                grant,
                request,
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            app.service_host_work();
            if let Ok(result) = response.try_recv() {
                return result.unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "original in-process response did not arrive"
            );
            std::thread::yield_now();
        }
    }
    let mut fixture = saved_fixture("PublishCloseAccepted");
    let asset = fixture.app.project_controller.active_document().unwrap().0;
    let path = fixture._temporary.path().join("Admitted.cellapp");
    let (transport, client) = InProcessTransport::new(Arc::new(|| {}));
    let mut automation = Automation::with_transport(transport, Arc::new(|| {})).unwrap();
    automation.hold_publication_delivery_for_test(true);
    let instance = automation.instance().instance.clone();
    fixture.app.automation = Some(automation);
    let attached = request(&mut fixture.app, &client, &instance, None, Request::Attach);
    let grant = attached["grant"].as_str().unwrap().to_owned();
    let query = request(
        &mut fixture.app,
        &client,
        &instance,
        Some(grant.clone()),
        Request::Query {
            query: cell_project::ProjectDomainQuery::new(asset),
        },
    );
    let query_id = query["operation"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let queried = loop {
        let result = request(
            &mut fixture.app,
            &client,
            &instance,
            Some(grant.clone()),
            Request::Operation {
                operation: query_id.into(),
            },
        );
        if result["receipt"]["state"] != "pending" {
            assert_eq!(result["receipt"]["state"], "completed", "{result}");
            break result["receipt"]["result"].clone();
        }
        assert!(Instant::now() < deadline);
    };
    let context: AuthorContext = serde_json::from_value(queried["context"].clone()).unwrap();
    let started = request(
        &mut fixture.app,
        &client,
        &instance,
        Some(grant.clone()),
        Request::Checked {
            expected_context: context.clone(),
            request: Box::new(Request::PublishSaved {
                profile: crate::publication_service::PublicationProfile::NativeRaster,
                expected_revision: context.published_revision,
                output: crate::publication_delivery::NativeOutput {
                    path: path.to_str().unwrap().into(),
                    overwrite: false,
                },
            }),
        },
    );
    assert!(!fixture.app.automation.as_ref().unwrap().is_mutating());
    assert!(
        !fixture.app.can_close_host_window(),
        "accepted readonly publication is still owned"
    );
    assert!(!path.exists());
    // This Attach succeeds only if the refused close restored the old ingress.
    let attached = request(&mut fixture.app, &client, &instance, None, Request::Attach);
    assert_eq!(attached["instance"]["instance"], instance);
    fixture
        .app
        .automation
        .as_mut()
        .unwrap()
        .hold_publication_delivery_for_test(false);
    let operation = started["operation"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let result = request(
            &mut fixture.app,
            &client,
            &instance,
            Some(grant.clone()),
            Request::Operation {
                operation: operation.into(),
            },
        );
        if result["receipt"]["state"] != "pending" {
            assert_eq!(result["receipt"]["state"], "completed", "{result}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "original publication did not settle"
        );
    }
    assert!(
        path.exists(),
        "the original accepted publication must still deliver once"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !fixture.app.can_close_host_window() {
        fixture.app.service_host_work();
        assert!(
            Instant::now() < deadline,
            "completed publication still blocked close"
        );
        std::thread::yield_now();
    }
}

#[test]
fn writing_service_turns_leave_core_source_reads_to_the_original_worker() {
    let mut fixture = saved_fixture("PublishWritingReadGate");
    let path = fixture._temporary.path().join("ReadGate.cellapp");
    fixture
        .app
        .package_picker
        .select_next_save_for_test(Some(path.clone()));
    fixture.app.package_picker.hold_pending_for_test();
    let frame = completed_after_update(&mut fixture.app);
    fixture.app.process_frame(frame, SIZE);
    assert!(fixture.app.project_controller.runtime_export_work_pending());
    assert!(!fixture.app.project_controller.has_pending_operation());
    // Reuse the existing first-worker barrier. Build is real and complete; only
    // its subsequent file task is delayed, with no fabricated source or result.
    let release = fixture.app.project_controller.pause_writer_for_test();
    fixture.app.package_picker.finish_held_pending_for_test();
    fixture.app.service_host_work();
    assert!(fixture.app.project_controller.has_pending_operation());
    assert!(!path.exists());
    let checks = fixture
        .app
        .project_controller
        .runtime_export_verifications_for_test()
        .unwrap();
    for _ in 0..100 {
        fixture.app.service_host_work();
    }
    assert_eq!(
        fixture
            .app
            .project_controller
            .runtime_export_verifications_for_test(),
        Some(checks),
        "Writing must not re-read Core on each service turn while its worker owns verification"
    );
    release.send(()).unwrap();
    let status = finish_original_picker_receipt(&mut fixture.app);
    assert!(status.contains("已发布项目已保存"), "{status}");
    assert!(path.exists());
}
