use super::*;
use cell_project::{ProjectAccessMode, ProjectLocator};
use eui_winit::PlatformKind;
use std::time::{Duration, Instant};

fn drain_author_and_publication(app: &mut CellEditor) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.project_controller.has_pending_operation()
        || app.project_controller.has_pending_publication()
        || app.project_controller.has_pending_author_operation()
    {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "declaration author/publication receipt did not settle"
        );
        std::thread::yield_now();
    }
}
fn app(temp: &tempfile::TempDir) -> CellEditor {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(temp.path().join("user-state"));
    app
}
fn create(app: &mut CellEditor, path: &std::path::Path, name: &str) -> Result<Value, BridgeError> {
    app.automation_project_intent(
        "test-lifecycle-create".into(),
        ProjectIntent::Create {
            name: name.into(),
            locator: ProjectLocator::DesktopPath(path.into()),
            expected_session_generation: app.project_controller.application_session_generation(),
        },
    )
}
fn dispatch_ready(app: &mut CellEditor, intent: ProjectIntent) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match app.automation_project_intent("known-predispatch-busy-retry".into(), intent.clone()) {
            Ok(value) => return value,
            Err(error)
                if error.code == "busy" && !app.project_controller.local_pending_operation() =>
            {
                assert!(
                    Instant::now() < deadline,
                    "view preference writer did not drain"
                );
                app.service_host_work();
                std::thread::yield_now();
            }
            other => panic!("unexpected lifecycle dispatch: {other:?}"),
        }
    }
}
fn finish(app: &mut CellEditor, sequence: u64) -> Result<Value, BridgeError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last_outcome = None;
    loop {
        let outcome = if app.project_controller.local_pending_operation() {
            Some(
                app.project_controller
                    .complete_pending_for_test(Default::default()),
            )
        } else {
            // An accepted Open/Create can leave its original receipt waiting on
            // recent-reader retirement and authoring activation after the root
            // task finishes. Service that same continuation without dispatching
            // the lifecycle request again or starting an automatic publication.
            app.project_controller.poll_async_without_publication()
        };
        if let Some(outcome) = outcome {
            last_outcome = Some((outcome.status.clone(), outcome.error_code));
            app.apply_project_outcome(outcome);
        }
        let result = app.automation_project_poll(sequence);
        if !matches!(&result,Ok(v) if v["project_pending"]==true) {
            return result;
        }
        assert!(
            Instant::now() < deadline,
            "lifecycle completion did not arrive: sequence={sequence}, receipt={result:?}, pending={:?}, project={:?}, generation={}, local_pending={}, root_pending={}, author_pending={}, background_poll={}, authoring={:?}, last_outcome={last_outcome:?}, session={:?}",
            app.automation_lifecycle.pending,
            app.project_controller.current_project_id(),
            app.project_controller.application_session_generation(),
            app.project_controller.local_pending_operation(),
            app.project_controller.has_pending_operation(),
            app.project_controller.has_pending_author_operation(),
            app.project_controller.needs_background_poll(),
            app.project_controller.production_authoring_mode(),
            app.project_controller.automation_session().map(|session| (
                session.manifest().project_id,
                session.access_mode(),
                session.author_cursor(),
            )),
        );
        std::thread::yield_now();
    }
}
#[test]
fn lifecycle_real_create_name_open_pending_completion_and_minimal_receipt_are_exact() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = app(&temp);
    let path = temp.path().join("FileStem.cell");
    let initial = create(&mut app, &path, "显式作品名称").unwrap();
    assert_eq!(initial["project_pending"], true);
    let seq = initial["sequence"].as_u64().unwrap();
    assert!(app.automation_project_poll(seq + 1).is_err());
    let receipt = finish(&mut app, seq).unwrap();
    assert_eq!(receipt["sequence"], seq);
    assert_eq!(receipt["status"], "created");
    let session = app.project_controller.automation_session().unwrap();
    assert_eq!(session.manifest().name, "显式作品名称");
    assert_eq!(
        receipt["project"],
        serde_json::to_value(session.manifest().project_id).unwrap()
    );
    assert_eq!(
        receipt["session_generation"],
        app.project_controller.application_session_generation()
    );
    assert_eq!(app.automation_project_poll(seq).unwrap(), receipt);
    let head = std::fs::read(path.join(cell_project::publication::PROJECT_HEAD_PATH)).unwrap();
    let stale = ProjectIntent::Open {
        locator: ProjectLocator::DesktopPath(path.clone()),
        access: ProjectAccessMode::ReadOnly,
        expected_session_generation: 0,
    };
    assert_eq!(
        app.automation_project_intent("stale".into(), stale)
            .unwrap_err()
            .code,
        "instance_changed"
    );
    let intent = ProjectIntent::Open {
        locator: ProjectLocator::DesktopPath(path.clone()),
        access: ProjectAccessMode::ReadOnly,
        expected_session_generation: app.project_controller.application_session_generation(),
    };
    let initial = dispatch_ready(&mut app, intent);
    let rejected = finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap_err();
    assert_eq!(rejected.code, "lifecycle_failed");
    assert!(rejected.message.contains("access mode does not match"));
    assert_eq!(
        app.project_controller.current_project_id(),
        Some(session.manifest().project_id)
    );
    assert_eq!(
        std::fs::read(path.join(cell_project::publication::PROJECT_HEAD_PATH)).unwrap(),
        head
    );
    // The original writable authority is still held by this fixture.
    let intent = ProjectIntent::Open {
        locator: ProjectLocator::DesktopPath(path.clone()),
        access: ProjectAccessMode::Writable,
        expected_session_generation: app.project_controller.application_session_generation(),
    };
    let initial = dispatch_ready(&mut app, intent);
    let receipt = finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(receipt["status"], "opened");
    assert_eq!(
        std::fs::read(path.join(cell_project::publication::PROJECT_HEAD_PATH)).unwrap(),
        head
    );
}
#[test]
fn lifecycle_unsaved_nonactive_author_and_duplicate_create_never_switch_or_implicitly_save() {
    use super::super::blueprint_tests::{create_asset, fixture};
    let (temp, mut app, asset) = fixture();
    let other = create_asset(
        &mut app,
        crate::project_controller::ProjectAssetTemplate::Ui,
    );
    let session = app.project_controller.automation_session().unwrap();
    let old = session.manifest().project_id;
    let before = (
        session.current_catalog().unwrap(),
        session.history_state().unwrap(),
        session.author_cursor().unwrap(),
    );
    let path = temp.path().join("Refused.cell");
    let generation = app.project_controller.application_session_generation();
    let initial = dispatch_ready(
        &mut app,
        ProjectIntent::Create {
            name: "拒绝切换".into(),
            locator: ProjectLocator::DesktopPath(path.clone()),
            expected_session_generation: generation,
        },
    );
    let error = finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap_err();
    assert_eq!(error.code, "lifecycle_failed");
    assert_eq!(app.project_controller.current_project_id(), Some(old));
    assert!(!path.exists());
    assert_eq!(
        (
            session.current_catalog().unwrap(),
            session.history_state().unwrap(),
            session.author_cursor().unwrap()
        ),
        before
    );
    let _ = (asset, other);
}
#[test]
fn lifecycle_draft_and_pending_run_guards_do_not_even_dispatch() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = app(&temp);
    let path = temp.path().join("Denied.cell");
    app.application_run_ui.gate = crate::application_run_control::AuthorStartGate::DraftActive;
    assert_eq!(
        create(&mut app, &path, "Draft").unwrap_err().code,
        "draft_active"
    );
    assert!(!path.exists());
    app.application_run_ui.gate = crate::application_run_control::AuthorStartGate::Ready;
    use cell_id::IdGeneratorExt;
    app.application_run_ui.preparing = Some(crate::application_run_control::PreparingRun {
        sequence: 9,
        debug_on_start: false,
        project: cell_id::SystemIdGenerator.generate(),
        session_generation: app.project_controller.application_session_generation(),
        token: Default::default(),
        graph: None,
    });
    assert_eq!(
        create(&mut app, &path, "Run").unwrap_err().code,
        "run_active"
    );
    assert!(!path.exists());
    app.application_run_ui.preparing = None;
    let before = app.project_controller.application_session_generation();
    let initial = create(&mut app, &path, "First").unwrap();
    assert_eq!(
        create(&mut app, &temp.path().join("Parallel.cell"), "Second")
            .unwrap_err()
            .code,
        "busy"
    );
    finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap();
    assert!(app.project_controller.application_session_generation() > before);
    let generation = app.project_controller.application_session_generation();
    let duplicate = dispatch_ready(
        &mut app,
        ProjectIntent::Create {
            name: "Already exists".into(),
            locator: ProjectLocator::DesktopPath(path.clone()),
            expected_session_generation: generation,
        },
    );
    assert!(finish(&mut app, duplicate["sequence"].as_u64().unwrap()).is_err());
    assert_eq!(
        app.project_controller
            .automation_session()
            .unwrap()
            .manifest()
            .name,
        "First"
    );
}

#[test]
fn lifecycle_accepted_declaration_does_not_keep_background_open_draft_guard() {
    use super::super::blueprint_tests::{fixture, settle};
    use eui::{
        SemanticsAction, SemanticsActionRequest, UiAction, UiActionKind, UiActionValue,
        UiSelectionKey,
    };
    const SIZE: Vec2 = Vec2::new(1440., 1000.);
    let (temp, mut app, asset) = fixture();
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.activity_bar, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::ActivityBar>()
                .unwrap()
                .item_bounds_for_key("behavior-reuse")
                .unwrap()
        })
        .unwrap();
    let mut input = input::UiInputCollector::default();
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    input.primary_pressed();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    input.primary_released();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    assert!(!app.behavior_reuse.outputs_mut().is_empty());
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.behavior_reuse.needs_frame() || app.project_controller.has_pending_operation() {
        settle(&mut app, None);
        assert!(Instant::now() < deadline, "declaration form did not settle");
    }
    let field =
        |app: &mut CellEditor, name: &str| app.behavior_reuse.outputs_mut()[0].id(name).unwrap();
    let category = field(&mut app, "member-category");
    // Use the normal typed Select action to choose a variable declaration.
    assert!(app.handle_behavior_reuse_action(
        &UiAction::new(category, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text("6".into())),
                index: 6,
            },
        ),
    ));
    let session = app.project_controller.automation_session().unwrap();
    let project = session.manifest().project_id;
    let before_history = session.history_state().unwrap();
    let before_revision = app
        .project_controller
        .blueprint_edit_context()
        .unwrap()
        .document_revision;
    let name = field(&mut app, "member-name");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: name,
            action: SemanticsAction::SetValue("qa_saved_variable".into()),
        });
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.current_live_gate(),
        crate::application_run_control::AuthorStartGate::DraftActive
    );
    // The writer must still be pending while the test observes the cached gate;
    // an ordinary worker may otherwise finish inside the confirmation frame.
    let release = app.project_controller.pause_writer_for_test();
    let confirm = field(&mut app, "member-apply");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: confirm,
            action: SemanticsAction::Activate,
        });
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.application_run_ui.gate,
        crate::application_run_control::AuthorStartGate::DraftActive
    );
    assert!(
        app.project_controller.has_pending_operation(),
        "declaration must use the real Project Command"
    );
    assert_eq!(session.history_state().unwrap(), before_history);
    release.send(()).unwrap();
    // Consume the accepted declaration and save through the normal controller,
    // without injecting another user input or overwriting the cached gate.
    drain_author_and_publication(&mut app);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before_history.undo_len + 1
    );
    let outcome = app.project_controller.save_project();
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    app.apply_project_outcome(outcome);
    drain_author_and_publication(&mut app);
    let revision = app.project_controller.application_run_source().unwrap().1;
    let saved = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: revision,
            max_bytes: 32 * 1024 * 1024,
        },
        Default::default(),
    ))
    .unwrap();
    assert!(!saved.document.dirty);
    assert!(saved.document.revision > before_revision);
    let document = blueprint_editor::decode_program(&saved.document.bytes).unwrap();
    assert!(
        document
            .attachment
            .inline_definition()
            .unwrap()
            .variables
            .iter()
            .any(|variable| variable.name == "qa_saved_variable")
    );
    // A normal frame refreshes the exact author projection and rebuilds the
    // accepted form. Its old start-of-frame gate must not poison background Open.
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.project_controller
            .blueprint_edit_context()
            .unwrap()
            .document_revision,
        saved.document.revision
    );
    assert_ne!(
        field(&mut app, "member-name"),
        name,
        "accepted revision must rebuild and retire the old form"
    );
    assert!(
        !app.behavior_reuse
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(
        app.current_live_gate(),
        crate::application_run_control::AuthorStartGate::Ready
    );
    eprintln!(
        "accepted declaration revision={}, cached gate={:?}, live gate={:?}",
        saved.document.revision,
        app.application_run_ui.gate,
        app.current_live_gate()
    );
    let request = ProjectIntent::Open {
        locator: ProjectLocator::DesktopPath(temp.path().join("blueprint.cell")),
        access: ProjectAccessMode::Writable,
        expected_session_generation: app.project_controller.application_session_generation(),
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let opened = loop {
        let result = app
            .automation_project_intent("open-after-accepted-declaration".into(), request.clone());
        if matches!(&result, Err(error) if error.code == "busy")
            && !app.project_controller.local_pending_operation()
        {
            assert!(
                Instant::now() < deadline,
                "view preference writer did not drain"
            );
            app.service_host_work();
            std::thread::yield_now();
        } else {
            break result;
        }
    };
    assert!(
        opened.is_ok(),
        "accepted and saved declaration cannot remain a Draft: {opened:?}"
    );
    let receipt = finish(&mut app, opened.unwrap()["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(receipt["status"], "opened");
    assert_eq!(app.project_controller.current_project_id(), Some(project));
    let (reopened, revision, _) = app.project_controller.application_run_source().unwrap();
    let retained = pollster::block_on(reopened.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: revision,
            max_bytes: 32 * 1024 * 1024,
        },
        Default::default(),
    ))
    .unwrap();
    assert_eq!(retained.document.bytes, saved.document.bytes);
    assert!(!retained.document.dirty);
}

#[test]
fn lifecycle_terminal_host_ring_retires_old_receipts_but_more_than_64_real_opens_continue() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = app(&temp);
    let path = temp.path().join("Ring.cell");
    let initial = create(&mut app, &path, "Ring name").unwrap();
    let first = initial["sequence"].as_u64().unwrap();
    finish(&mut app, first).unwrap();
    for _ in 0..66 {
        let intent = ProjectIntent::Open {
            locator: ProjectLocator::DesktopPath(path.clone()),
            access: ProjectAccessMode::Writable,
            expected_session_generation: app.project_controller.application_session_generation(),
        };
        let pending = dispatch_ready(&mut app, intent);
        let result = finish(&mut app, pending["sequence"].as_u64().unwrap()).unwrap();
        assert_eq!(result["status"], "opened");
    }
    assert_eq!(app.automation_lifecycle.completed.len(), 64);
    assert_eq!(
        app.automation_project_poll(first).unwrap_err().code,
        "unknown"
    );
    assert_eq!(
        app.project_controller
            .automation_session()
            .unwrap()
            .manifest()
            .name,
        "Ring name"
    );
}
