//! App update owns the one-shot handoff after a synchronous Raster fit.
use super::blueprint_tests::{fixture, open, settle};
use super::*;
use crate::project_controller::project_settings::{SettingsProgress, SettingsWrite};
use cell_project::{ProjectRevision, ProjectSettingsQuery};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn pump(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}

fn enabled_model() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let (directory, mut app, _) = fixture();
    #[cfg(feature = "memory-authoring-test")]
    app.project_controller
        .hold_background_publication_for_test(true);
    let imported = app.project_controller.scene_import_glb(
        crate::model_preview_fixtures::animated_fixture(),
        "HostFitHandoff.glb".into(),
    );
    settle(&mut app, Some(imported));
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let asset = app.project_controller.material_preview_models()[0].0;
    let (source, binding) = app.project_controller.project_settings_source().unwrap();
    let revision = ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let view = pollster::block_on(source.query_project_settings(ProjectSettingsQuery {
        project: source.manifest().project_id,
        expected_revision: revision,
    }))
    .unwrap();
    let mut settings = view.settings;
    settings.raytracing_enabled = true;
    let cursor = source.author_cursor().unwrap();
    let (initial, receipt) = app.project_controller.write_project_settings(
        source.manifest().project_id,
        binding,
        revision,
        SettingsWrite::Save {
            settings,
            manifest: view.manifest_hash,
        },
        source,
        cursor,
    );
    assert!(initial.error_code.is_none(), "{initial:?}");
    app.apply_project_outcome(initial);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        pump(&mut app);
        let (outcome, progress) = app
            .project_controller
            .poll_project_settings_receipt(&receipt);
        if let Some(outcome) = outcome {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        match progress {
            SettingsProgress::Saved(_) => break,
            SettingsProgress::Rejected(error) | SettingsProgress::Unknown(error) => {
                panic!("{error}")
            }
            SettingsProgress::Pending => {}
        }
        assert!(Instant::now() < deadline, "settings fixture did not settle");
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&mut app, None);
    open(&mut app, asset);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        pump(&mut app);
        if app.editor_documents.model_preview_ready(asset)
            && matches!(app.project_controller.model_trace_enabled(), Ok(Some(true)))
        {
            // Fixture setup only: project qualification installs the real Model view.
            // The assertion phase below never manually synchronizes a document.
            app.refresh_scene_ui();
            pump(&mut app);
            break;
        }
        assert!(Instant::now() < deadline, "Model fixture did not qualify");
        std::thread::sleep(Duration::from_millis(1));
    }
    (directory, app, asset)
}

#[test]
fn model_trace_host_update_consumes_zero_byte_fit_once_without_user_input() {
    let (_directory, mut app, asset) = enabled_model();
    assert!(
        app.project_controller
            .model_trace_preview_data(asset)
            .is_none()
    );
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_count = wakes.clone();
    let document = app
        .editor_documents
        .model_trace_document_for_test(asset)
        .unwrap();
    document.set_host_waker(Arc::new(move || {
        wake_count.fetch_add(1, Ordering::SeqCst);
    }));
    // Supply precisely the postcondition/event of a synchronous Raster fit.
    // No GPU frame or CPU preparation bytes exist in this CPU App regression.
    document.notify_raster_fit_completed();
    document.notify_raster_fit_completed();
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(document.trace_host_sync_pending());

    // Exercise the production App update path. Calling doc.sync here would
    // repair the missing handoff and make the original defect pass.
    let deadline = Instant::now() + Duration::from_secs(30);
    let first = loop {
        pump(&mut app);
        assert!(
            app.project_controller
                .model_trace_preview_error(asset)
                .is_none(),
            "{:?}",
            app.project_controller.model_trace_preview_error(asset)
        );
        if let Some(data) = app.project_controller.model_trace_preview_data(asset) {
            break data;
        }
        assert!(
            Instant::now() < deadline,
            "App update never requested its first Trace input"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(
        !app.editor_documents
            .model_trace_document_for_test(asset)
            .unwrap()
            .trace_host_sync_pending()
    );
    for _ in 0..16 {
        app.service_host_work();
        pump(&mut app);
        let current = app
            .project_controller
            .model_trace_preview_data(asset)
            .unwrap();
        assert!(
            Arc::ptr_eq(&first, &current),
            "idle Host work rebuilt the same input"
        );
        assert!(
            !app.editor_documents
                .model_trace_document_for_test(asset)
                .unwrap()
                .trace_host_sync_pending()
        );
    }
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "fit handoff must not keep waking an idle Host"
    );
}
