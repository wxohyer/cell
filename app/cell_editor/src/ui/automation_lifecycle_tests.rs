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
/// Only these scalar-subset lifecycle cases use the formal trusted profile.
/// No post-creation Asset/Node/declaration writer or project JSON patching.
fn scalar_pair_fixture() -> (tempfile::TempDir, CellEditor, db::AssetId, db::AssetId) {
    let temp = tempfile::tempdir().unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(temp.path().join("user-state"));
    let intent = ProjectIntent::CreateWithProfile {
        name: "Lifecycle scalar pair".into(),
        profile: crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE.into(),
        locator: Some(ProjectLocator::DesktopPath(
            temp.path().join("blueprint.cell"),
        )),
        expected_session_generation: app.project_controller.application_session_generation(),
    };
    let initial = dispatch_ready(&mut app, intent);
    let created = finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(created["status"], "created");
    let session = app.project_controller.automation_session().unwrap();
    let catalog = session.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    let asset_at = |path: &str| {
        let asset = catalog
            .assets
            .values()
            .find(|asset| asset.path.as_str() == path)
            .unwrap();
        assert_eq!(asset.kind, db::AssetKind::Blueprint);
        assert!(asset.current_revision.is_some());
        asset.id
    };
    let a = asset_at("Blueprints/A.bp");
    let b = asset_at("Blueprints/B.bp");
    assert_ne!(a, b);
    assert!(!session.has_unsaved_author_changes().unwrap());
    super::super::blueprint_tests::open(&mut app, a);
    (temp, app, a, b)
}
fn select_without_publication(app: &mut CellEditor, asset: db::AssetId) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    drain_author_and_publication(app);
    assert_eq!(app.project_controller.active_document().unwrap().0, asset);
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
    let rejected = finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(rejected["status"], "open_failed");
    assert_eq!(rejected["host_outcome"]["phase"], "provider_open");
    assert_eq!(rejected["host_outcome"]["provider_open_dispatched"], true);
    assert_eq!(rejected["host_outcome"]["core_create_dispatched"], false);
    assert!(
        rejected["host_outcome"]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("access mode does not match")
    );
    assert_eq!(rejected["sequence"], initial["sequence"]);
    assert!(rejected.get("core_outcome").is_none());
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
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    let (temp, mut app, asset, other) = scalar_pair_fixture();
    // Dirty B through the supported real Command, then leave A active. The
    // guard must read the entire author set, not only the selected document.
    select_without_publication(&mut app, other);
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes[0]
        .id;
    let position = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap()
        .position;
    let context = app.project_controller.blueprint_edit_context().unwrap();
    assert_eq!(context.asset, other);
    let clean_history = app
        .project_controller
        .automation_session()
        .unwrap()
        .history_state()
        .unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::MoveMany {
            positions: vec![(node, position + Vec2::new(17., 11.))],
        },
    });
    drain_author_and_publication(&mut app);
    select_without_publication(&mut app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let old = session.manifest().project_id;
    assert!(
        session.has_unsaved_author_changes().unwrap(),
        "nonactive B must actually be dirty before the lifecycle guard"
    );
    assert_eq!(app.project_controller.active_document().unwrap().0, asset);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        clean_history.undo_len + 1
    );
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
    let error = finish(&mut app, initial["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(error["status"], "host_rejected");
    assert_eq!(error["host_outcome"]["phase"], "author_state_guard");
    assert_eq!(error["host_outcome"]["core_create_dispatched"], false);
    assert_eq!(error["host_outcome"]["provider_open_dispatched"], false);
    assert_eq!(error["sequence"], initial["sequence"]);
    assert_eq!(error["command_id"], initial["lifecycle"]["command_id"]);
    assert_eq!(error["source_session_generation"], generation);
    assert!(error.get("core_outcome").is_none());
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
    // The same non-active dirty author also fences a read-only Open before
    // provider dispatch; it is not merely a writable lease/access-mode failure.
    let blocked_open = dispatch_ready(
        &mut app,
        ProjectIntent::Open {
            locator: ProjectLocator::DesktopPath(temp.path().join("blueprint.cell")),
            access: ProjectAccessMode::ReadOnly,
            expected_session_generation: generation,
        },
    );
    let blocked_open = finish(&mut app, blocked_open["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(blocked_open["status"], "host_rejected");
    assert_eq!(blocked_open["host_outcome"]["phase"], "author_state_guard");
    assert_eq!(
        blocked_open["host_outcome"]["provider_open_dispatched"],
        false
    );
    assert!(blocked_open["command_id"].is_null());
    assert_eq!(app.project_controller.current_project_id(), Some(old));
    assert!(session.has_unsaved_author_changes().unwrap());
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
    let duplicate_result = finish(&mut app, duplicate["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(duplicate_result["status"], "rejected");
    assert_eq!(duplicate_result["core_outcome"]["status"], "rejected");
    assert_eq!(duplicate_result["error"]["code"], "already_exists");
    assert_eq!(
        duplicate_result["command_id"],
        duplicate["lifecycle"]["command_id"]
    );
    assert_eq!(duplicate_result["sequence"], duplicate["sequence"]);
    assert_eq!(
        app.project_controller.application_session_generation(),
        generation
    );
    assert!(duplicate_result.get("host_outcome").is_none());
    assert_eq!(
        app.automation_project_poll(duplicate["sequence"].as_u64().unwrap())
            .unwrap(),
        duplicate_result
    );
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
        crate::application_run_control::AuthorStartGate::Pending
    );
    assert!(app.try_current_graph().unwrap_err().contains("确切回执"));
    assert!(!app.application_run_ui.running());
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
fn lifecycle_full64_rejects_before_new_core_cid_or_dispatch_and_keeps_original_receipts() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = app(&temp);
    let path = temp.path().join("Ring.cell");
    let initial = create(&mut app, &path, "Ring name").unwrap();
    let first = initial["sequence"].as_u64().unwrap();
    let first_receipt = finish(&mut app, first).unwrap();
    // One Create +63 actual Opens consumes the explicit lifetime64 receipt cap.
    for _ in 0..63 {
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
    assert_eq!(app.automation_project_poll(first).unwrap(), first_receipt);
    let counters = app
        .project_controller
        .automation_lifecycle_counters_for_test();
    assert_eq!(counters, (1, 64)); // Actual request constructor and task-dispatch call boundaries.
    let sequence = app.automation_lifecycle.next_sequence;
    let generation = app.project_controller.application_session_generation();
    let excess = temp.path().join("MustNotCreate.cell");
    let rejected = create(&mut app, &excess, "Must not create").unwrap_err();
    assert!(matches!(rejected.code.as_str(), "budget_exceeded" | "busy"));
    assert_eq!(
        app.project_controller
            .automation_lifecycle_counters_for_test(),
        counters
    );
    assert_eq!(app.automation_lifecycle.next_sequence, sequence);
    assert_eq!(
        app.project_controller.application_session_generation(),
        generation
    );
    assert!(!excess.exists());
    assert_eq!(app.automation_lifecycle.completed.len(), 64);
    assert_eq!(app.automation_project_poll(first).unwrap(), first_receipt);
    assert_eq!(
        app.project_controller
            .automation_session()
            .unwrap()
            .manifest()
            .name,
        "Ring name"
    );
}

/// Bounded scalar producer coverage only. This does not replace or certify the
/// declaration regression above, whose producer is outside the current profile.
#[test]
fn lifecycle_accepted_scalar_move_save_clears_draft_gate_for_background_open() {
    use input::UiInputCollector;
    const SIZE: Vec2 = Vec2::new(1440., 1000.);
    let (temp, mut app, asset, _other) = scalar_pair_fixture();
    let session = app.project_controller.automation_session().unwrap();
    let project = session.manifest().project_id;
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes[0]
        .id;
    let selected = app.project_controller.blueprint_select_node(Some(node));
    super::super::blueprint_tests::settle(&mut app, Some(selected));
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let position = snapshot.document.node(node).unwrap().position;
    let before_revision = snapshot.document_revision;
    let before_cursor = session.author_cursor().unwrap();
    let before_history = session.history_state().unwrap();
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let start = geometry.origin + (position + Vec2::new(30., 14.)) * geometry.scale;
    let writer = app.project_controller.pause_writer_for_test();
    let mut input = UiInputCollector::default();
    let frame_input = |app: &mut CellEditor, input: &mut UiInputCollector| {
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    };
    input.pointer_moved(start);
    input.primary_pressed();
    frame_input(&mut app, &mut input);
    input.pointer_moved(start + Vec2::new(60., 30.));
    frame_input(&mut app, &mut input);
    assert_eq!(session.author_cursor().unwrap(), before_cursor);
    assert_eq!(session.history_state().unwrap(), before_history);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position,
        position
    );
    assert_eq!(
        app.current_live_gate(),
        crate::application_run_control::AuthorStartGate::DraftActive
    );
    input.primary_released();
    frame_input(&mut app, &mut input);
    let (submitted_node, submitted) = app
        .blueprint_views
        .submitted_move_for_test()
        .expect("real released scalar move");
    assert_eq!(submitted_node, node);
    assert_ne!(submitted, position);
    assert_eq!(
        app.application_run_ui.gate,
        crate::application_run_control::AuthorStartGate::Pending
    );
    assert!(app.try_current_graph().unwrap_err().contains("确切回执"));
    assert!(!app.application_run_ui.running());
    assert!(app.project_controller.has_pending_operation());
    assert_eq!(session.history_state().unwrap(), before_history);
    writer.send(()).unwrap();
    drain_author_and_publication(&mut app);
    let accepted_history = session.history_state().unwrap();
    let accepted_cursor = session.edit_cursor().unwrap();
    assert_eq!(accepted_history.undo_len, before_history.undo_len + 1);
    assert_eq!(accepted_history.redo_len, 0);
    let initial_author_cursor = before_cursor.expect("formal profile has an author cursor");
    assert_eq!(accepted_cursor.session, initial_author_cursor.session);
    assert_eq!(accepted_cursor.seq, initial_author_cursor.seq + 1);
    assert!(session.has_unsaved_author_changes().unwrap());
    let saved = app.project_controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    app.apply_project_outcome(saved);
    drain_author_and_publication(&mut app);
    super::super::blueprint_tests::settle(&mut app, None);
    // Default manual Save is a nonempty Checkpoint, not Preserve. Its separate
    // reversible Save entry does not represent a second author edit/cursor step.
    let settled_saved_history = session.history_state().unwrap();
    let settled_saved_cursor = session.edit_cursor().unwrap();
    assert_eq!(
        settled_saved_history.undo_len,
        accepted_history.undo_len + 1
    );
    assert_eq!(settled_saved_history.redo_len, 0);
    assert!(settled_saved_history.can_undo);
    assert!(!settled_saved_history.can_redo);
    assert_eq!(
        settled_saved_cursor, accepted_cursor,
        "Save checkpoint must not mint a second author step"
    );
    assert!(!session.has_unsaved_author_changes().unwrap());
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
    let doc = blueprint_editor::decode_program(&saved.document.bytes).unwrap();
    let graph = doc
        .attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap();
    assert_eq!(
        graph.presentation.nodes[&node].position,
        [submitted.x, submitted.y]
    );
    assert!(app.blueprint_views.submitted_move_for_test().is_none());
    assert_eq!(
        app.current_live_gate(),
        crate::application_run_control::AuthorStartGate::Ready
    );
    assert_eq!(
        app.author_start_gate(),
        crate::application_run_control::AuthorStartGate::Ready
    );
    let generation = app.project_controller.application_session_generation();
    let opened = dispatch_ready(
        &mut app,
        ProjectIntent::Open {
            locator: ProjectLocator::DesktopPath(temp.path().join("blueprint.cell")),
            access: ProjectAccessMode::Writable,
            expected_session_generation: generation,
        },
    );
    let result = finish(&mut app, opened["sequence"].as_u64().unwrap()).unwrap();
    assert_eq!(result["status"], "opened");
    assert_eq!(app.project_controller.current_project_id(), Some(project));
    let current = app.project_controller.automation_session().unwrap();
    assert_eq!(current.history_state().unwrap(), settled_saved_history);
    assert_eq!(current.edit_cursor().unwrap(), settled_saved_cursor);
    assert!(!current.has_unsaved_author_changes().unwrap());
    assert_eq!(session.history_state().unwrap(), settled_saved_history);
    assert_eq!(session.edit_cursor().unwrap(), settled_saved_cursor);
    assert!(!session.has_unsaved_author_changes().unwrap());
}
