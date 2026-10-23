//! Application transactions, frozen parameter Drafts, and real input for generated objects.
use super::*;
use cell_3d::parametric::{BezierShape, ParametricCurve, ParametricMesh};
use scene_editor_frontend::scene_create_menu::{SceneCreateKind, SceneCreateMenu};

fn create(app: &mut CellEditor, kind: SceneCreateKind) -> cell_3d::document::SceneComponentId {
    let (request, label) = scene_create::create_request(kind, None, Default::default());
    let result = app
        .project_controller
        .scene_submit_edit(request, label, true);
    settle(app, Some(result));
    app.refresh_scene_ui();
    queue_frame(app, &Default::default(), vec![]);
    let snapshot = app.project_controller.scene_snapshot().unwrap();
    let entity = app.project_controller.scene_selected_entity().unwrap();
    snapshot.scene.entities[&entity]
        .components
        .iter()
        .copied()
        .find(|id| {
            let kind = &snapshot.scene.components[id].kind;
            ParametricMesh::from_component(kind).is_some()
                || ParametricCurve::from_component(kind).is_some()
        })
        .unwrap()
}

#[test]
fn repeated_real_numeric_click_select_paste_enter_confirms_each_mesh_edit() {
    let mut f = Fixture::new("RepeatedMeshNumericPaste");
    let component = create(&mut f.app, SceneCreateKind::Cube);
    let field = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-length")
        .unwrap();
    let mut input = UiInputCollector::default();
    fn frame(app: &mut CellEditor, input: &mut UiInputCollector) -> eui::UiFrame {
        let mut normalized = input::InputManager::new().next_frame_with_delta(0.);
        *normalized.ui_mut() = input.next_frame_with_delta(None, 0.);
        app.process_input(&normalized, SIZE);
        let frame = app.update(normalized.ui(), SIZE);
        let copy = frame.clone();
        app.process_frame(frame, SIZE);
        copy
    }
    frame(&mut f.app, &mut input);
    for _ in 0..12 {
        let bounds = f
            .app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .and_then(|t| t.find(field).map(|n| n.bounds));
        if bounds.is_some_and(|b| {
            f.app
                .declarative
                .runtime()
                .scene()
                .hit_test_widget(b.min + Vec2::new(40., 15.))
                == Some(field)
        }) {
            break;
        }
        input.pointer_moved(Vec2::new(1100., 650.));
        input.scroll(Vec2::new(0., 160.));
        frame(&mut f.app, &mut input);
    }
    for (i, value) in [21., 1., 3.].into_iter().enumerate() {
        let history = f.app.project_controller.history_state_for_test().undo_len;
        let before = f
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .clone();
        let bounds = f
            .app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .unwrap()
            .find(field)
            .unwrap()
            .bounds;
        let point = bounds.min + Vec2::new(40., 15.);
        assert_eq!(
            f.app.declarative.runtime().scene().hit_test_widget(point),
            Some(field)
        );
        input.pointer_moved(point);
        input.primary_pressed();
        let down = frame(&mut f.app, &mut input);
        input.primary_released();
        let up = frame(&mut f.app, &mut input);
        input.command(input::UiInputCommand::SelectAll);
        let select = frame(&mut f.app, &mut input);
        input.clipboard_command(
            input::UiInputCommand::Paste,
            (i != 1).then(|| value.to_string()),
        );
        let mut paste = frame(&mut f.app, &mut input);
        if i == 1 {
            assert_eq!(paste.clipboard_requests.len(), 1);
            let request = paste.clipboard_requests.remove(0);
            // A platform receipt arrives in a later frame, after the SelectAll action.
            frame(&mut f.app, &mut input);
            f.app
                .complete_clipboard(request.completion(Ok(Some(value.to_string()))));
            paste = frame(&mut f.app, &mut input);
        }
        assert!(
            paste
                .clipboard_reports
                .iter()
                .any(|r| r.status == eui::ClipboardStatus::Applied),
            "{paste:?}"
        );
        for _ in 0..5 {
            frame(&mut f.app, &mut input);
        }
        assert_eq!(
            f.app.project_controller.scene_snapshot().unwrap().scene,
            before
        );
        assert_eq!(
            f.app.project_controller.history_state_for_test().undo_len,
            history
        );
        input.key_input(UiInputKey::Enter, true, false);
        let confirm = frame(&mut f.app, &mut input);
        eprintln!(
            "edit {i}: down={:?}, up={:?}, select={:?}, paste={:?}, confirm={:?}",
            down.actions, up.actions, select.actions, paste.actions, confirm.actions
        );
        settle(&mut f.app, None);
        input.key_input(UiInputKey::Enter, false, false);
        frame(&mut f.app, &mut input);
        assert!(
            matches!(&f.app.project_controller.scene_snapshot().unwrap().scene.components[&component].kind, SceneComponentKind::CubeMesh(mesh) if mesh.length == value),
            "edit {i} did not commit {value}"
        );
        assert_eq!(
            f.app.project_controller.history_state_for_test().undo_len,
            history + 1
        );
        for _ in 0..5 {
            frame(&mut f.app, &mut input);
        }
        assert_eq!(
            f.app.declarative.runtime().scene().with_widget(field, |w| w
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .unwrap()
                .value()),
            Some(value)
        );
        if i == 0 {
            let saved = f.app.project_controller.scene_save();
            settle(&mut f.app, Some(saved));
            frame(&mut f.app, &mut input);
        }
    }
}

#[test]
fn parametric_menu_all_twelve_create_one_transaction_and_reopen_without_models() {
    let mut f = Fixture::new("ParametricMenuReopen");
    f.app.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: f
            .app
            .project_controller
            .active_scene_asset()
            .unwrap()
            .to_string(),
    });
    for kind in SceneCreateKind::MESH
        .into_iter()
        .chain(SceneCreateKind::CURVE)
    {
        let ids = f.app.editor_documents.active_scene_ids().unwrap();
        let before = revision(&f.app);
        let history = f.app.project_controller.history_state_for_test().undo_len;
        let entities = f
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .len();
        let request = UiAction::new(ids.viewport, UiActionKind::ContextRequested).with_value(
            UiActionValue::Property {
                key: "image-viewport.context".into(),
                value: eui::widgets::UiPropertyValue::Vector2([150., 150.]),
            },
        );
        assert!(f.app.scene_create_action(&request));
        assert_eq!(revision(&f.app), before);
        let (menu, item) = f
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.create_menu, |widget| {
                let menu = widget.as_any().downcast_ref::<SceneCreateMenu>().unwrap();
                (menu.menu_id(), menu.item_id(kind))
            })
            .unwrap();
        let selected = UiAction::new(menu, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(item)),
            },
        );
        assert!(f.app.scene_create_action(&selected));
        assert!(matches!(f.app.inspector_owner, InspectorOwner::Editor));
        settle(&mut f.app, None);
        assert_eq!(revision(&f.app), before + 1, "{kind:?}");
        assert_eq!(
            f.app.project_controller.history_state_for_test().undo_len,
            history + 1
        );
        assert_eq!(
            f.app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .entities
                .len(),
            entities + 1
        );
        assert!(
            !f.app.scene_create_action(&selected),
            "replay must not allocate a second object"
        );
    }
    let snapshot = f.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(
        snapshot.scene.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(snapshot.projection.draws.len(), 8);
    assert_eq!(snapshot.projection.lines.len(), 4);
    assert!(snapshot.resources.models.is_empty());
    let original = snapshot.scene.clone();
    let scene = snapshot.scene_asset;
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    let closed = f.app.project_controller.close_project();
    settle(&mut f.app, Some(closed));
    let opened = f
        .app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            f._temporary
                .path()
                .join("ParametricMenuReopen.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut f.app, Some(opened));
    let opened = f.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut f.app, Some(opened));
    let reopened = f.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(reopened.scene, original);
    assert_eq!(reopened.projection.draws.len(), 8);
    assert_eq!(reopened.projection.lines.len(), 4);
    assert!(
        reopened.resources.models.is_empty(),
        "generated buffers never become Catalog models"
    );
}

#[test]
fn parametric_inspector_hundred_updates_confirm_once_and_invalid_release_keeps_author() {
    let mut f = Fixture::new("ParametricInspectorDraft");
    let component = create(&mut f.app, SceneCreateKind::Cube);
    let length = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-length")
        .unwrap();
    let value =
        |v| UiAction::new(length, UiActionKind::ValueChanged).with_value(UiActionValue::Number(v));
    let original = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .components[&component]
        .kind
        .clone();
    let before = revision(&f.app);
    let history = f.app.project_controller.history_state_for_test().undo_len;
    let mut input = UiInputCollector::default();
    input.primary_pressed();
    queue_frame(
        &mut f.app,
        &Default::default(),
        vec![UiAction::new(length, UiActionKind::EditStarted)],
    );
    for i in 0..100 {
        queue_frame(
            &mut f.app,
            &input.next_frame_with_delta(None, 0.),
            vec![value(3. + f64::from(i) / 10.)],
        );
        assert_eq!(revision(&f.app), before);
        assert_eq!(
            f.app.project_controller.history_state_for_test().undo_len,
            history
        );
        assert_eq!(
            f.app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .components[&component]
                .kind,
            original
        );
    }
    input.primary_released();
    queue_frame(
        &mut f.app,
        &input.next_frame_with_delta(None, 0.),
        vec![UiAction::new(length, UiActionKind::EditConfirmed)],
    );
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before + 1);
    assert_eq!(
        f.app.project_controller.history_state_for_test().undo_len,
        history + 1
    );
    let accepted = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .components[&component]
        .kind
        .clone();
    assert!(matches!(accepted, SceneComponentKind::CubeMesh(ref v) if v.length == 12.9));

    input.primary_pressed();
    queue_frame(
        &mut f.app,
        &input.next_frame_with_delta(None, 0.),
        vec![UiAction::new(length, UiActionKind::EditStarted), value(14.)],
    );
    queue_frame(
        &mut f.app,
        &input.next_frame_with_delta(None, 0.),
        vec![value(0.)],
    );
    assert!(
        matches!(f.app.editor_documents.active_scene_parameter_preview(), Some(SceneComponentKind::CubeMesh(v)) if v.length == 14.)
    );
    input.primary_released();
    queue_frame(
        &mut f.app,
        &input.next_frame_with_delta(None, 0.),
        vec![UiAction::new(length, UiActionKind::EditConfirmed)],
    );
    settle(&mut f.app, None);
    assert_eq!(
        revision(&f.app),
        before + 1,
        "invalid final input cannot publish the preceding candidate"
    );
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&component]
            .kind,
        accepted
    );
    input.key_input(UiInputKey::Escape, true, false);
    queue_frame(
        &mut f.app,
        &input.next_frame_with_delta(None, 0.),
        vec![UiAction::new(length, UiActionKind::EditCancelled)],
    );
    assert!(f.app.scene_parameter_draft.is_none());
    assert!(
        f.app
            .editor_documents
            .active_scene_parameter_preview()
            .is_none()
    );
}

#[test]
fn parametric_curve_conversion_and_view_mode_are_distinct_transactions() {
    let mut f = Fixture::new("ParametricCurveMode");
    let component = create(&mut f.app, SceneCreateKind::BezierCircle);
    let before = revision(&f.app);
    let convert = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-make-editable")
        .unwrap();
    queue_frame(
        &mut f.app,
        &Default::default(),
        vec![UiAction::new(convert, UiActionKind::Activated)],
    );
    settle(&mut f.app, None);
    queue_frame(&mut f.app, &Default::default(), vec![]);
    let kind = &f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .components[&component]
        .kind;
    assert!(
        matches!(kind, SceneComponentKind::BezierCurve(v) if matches!(&v.shape, BezierShape::Free { points, closed:true } if points.len()==4))
    );
    assert_eq!(revision(&f.app), before + 1);
    f.app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let mode = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-edit-controls")
        .unwrap();
    queue_frame(
        &mut f.app,
        &Default::default(),
        vec![UiAction::new(mode, UiActionKind::Activated)],
    );
    assert_eq!(
        f.app.editor_documents.scene_curve_control_mode(),
        Some(component)
    );
    assert_eq!(revision(&f.app), before + 1);
    let mut input = UiInputCollector::default();
    input.key_input(UiInputKey::Escape, true, false);
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    assert_eq!(f.app.editor_documents.scene_curve_control_mode(), None);
    assert_eq!(revision(&f.app), before + 1);
    undo(&mut f.app);
    assert!(
        matches!(&f.app.project_controller.scene_snapshot().unwrap().scene.components[&component].kind,
        SceneComponentKind::BezierCurve(v) if matches!(v.shape,BezierShape::Circle{radius:1.}))
    );
}

#[test]
fn parametric_terminal_rejection_retires_only_submitted_preview_and_still_consumes_writer() {
    let mut f = Fixture::new("ParametricRejectedPreview");
    let component = create(&mut f.app, SceneCreateKind::Cube);
    let original = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .components[&component]
        .kind
        .clone();
    let length = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-length")
        .unwrap();
    let gate = f.app.project_controller.pause_writer_for_test();
    let before = revision(&f.app);
    queue_frame(
        &mut f.app,
        &Default::default(),
        vec![
            UiAction::new(length, UiActionKind::EditStarted),
            UiAction::new(length, UiActionKind::ValueChanged).with_value(UiActionValue::Number(8.)),
            UiAction::new(length, UiActionKind::EditConfirmed),
        ],
    );
    assert!(f.app.project_controller.has_pending_author_operation());
    assert!(
        f.app.scene_parameter_draft.is_none(),
        "confirmation transferred the candidate to the command"
    );
    assert!(
        f.app
            .editor_documents
            .active_scene_parameter_preview()
            .is_some()
    );
    f.app.apply_project_outcome(ProjectControllerOutcome {
        status: "injected unrelated user-state failure".into(),
        error_code: Some(crate::project_controller::ProjectControllerErrorCode::Internal),
        ..Default::default()
    });
    assert!(
        f.app
            .editor_documents
            .active_scene_parameter_preview()
            .is_some()
    );
    f.app.apply_project_outcome(ProjectControllerOutcome {
        status: "injected terminal author presentation rejection".into(),
        discard_submitted_edit: true,
        ..Default::default()
    });
    assert!(
        f.app
            .editor_documents
            .active_scene_parameter_preview()
            .is_none()
    );
    assert_eq!(revision(&f.app), before);
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&component]
            .kind,
        original
    );
    gate.send(()).unwrap();
    settle(&mut f.app, None);
    assert_eq!(
        revision(&f.app),
        before + 1,
        "presentation retirement cannot cancel or swallow a late Applied result"
    );
    assert!(
        matches!(&f.app.project_controller.scene_snapshot().unwrap().scene.components[&component].kind,SceneComponentKind::CubeMesh(v) if v.length==8.)
    );
}

#[test]
fn parametric_dimension_gizmo_updates_draft_and_confirms_one_command() {
    use eui_components::ImageViewportGestureAction as G;
    use scene_editor_frontend::parametric_gizmo::{Dimension, ParameterHandle};
    let mut f = Fixture::new("ParametricDimensionGizmo");
    let component = create(&mut f.app, SceneCreateKind::Cube);
    let handle = ParameterHandle::Dimension(Dimension::Length);
    let point = f
        .app
        .editor_documents
        .prepare_parameter_handle_for_test(&f.app.declarative, handle);
    let before = revision(&f.app);
    let original = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .components[&component]
        .kind
        .clone();
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    for n in 1..=20 {
        gizmo_frame(
            &mut f.app,
            G::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(n as f32, 4.),
            },
        );
        assert_eq!(revision(&f.app), before);
        assert_eq!(
            f.app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .components[&component]
                .kind,
            original
        );
    }
    assert!(f.app.editor_documents.scene_visual_component().is_some());
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(28., 4.),
        },
    );
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before + 1);
    assert_ne!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&component]
            .kind,
        original
    );
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(40., 4.),
        },
    );
    assert_eq!(revision(&f.app), before + 1);
    undo(&mut f.app);
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components[&component]
            .kind,
        original
    );
}

/// A display fault cannot own or cancel an already confirmed Project command.
/// The default memory-first edit is AcceptedInSession; durable publication is
/// separately proved by consumption of real SaveAll work and immutable saved bytes.
#[cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[test]
fn font_fault_keeps_confirmed_session_edit_and_consumes_late_save_without_content_frames() {
    use cell_id::IdGeneratorExt;
    use cell_project::{
        ProjectAuthorDocumentRequest, ProjectChange, ProjectCommand, ProjectRevision,
        ProjectSavedAuthorDocumentRequest,
    };
    use cell_storage::OperationContext;
    use eui_winit::EuiApplication;
    use std::time::{Duration, Instant};

    // This is deliberately not the Scene settle/update helper: once the display
    // fails, only the production non-presenting Host service may consume work.
    fn service_until(app: &mut CellEditor, ready: impl Fn(&CellEditor) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            EuiApplication::service_host_work(app);
            if ready(app) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "font-fault service did not finish: pending={}, author={}, publication={}, scene={}",
                app.project_controller.has_pending_operation(),
                app.project_controller.has_pending_author_operation(),
                app.project_controller.has_pending_publication(),
                app.project_controller.scene_status(),
            );
            std::thread::yield_now();
        }
    }
    fn local_idle(app: &CellEditor) -> bool {
        !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.has_pending_publication()
    }
    fn actual_font_fault(app: &mut CellEditor) {
        // Use the same shared runtime atlas and real checked capacity failure.
        // No fake Project receipt, production debug API, or GPU is involved.
        let shared = app.declarative.runtime().font_atlas();
        let error = {
            let mut atlas = shared.borrow_mut();
            atlas.set_scale_factor(1.0);
            let size = atlas.limits().max_dimension as f32 + 1.0;
            let failed = atlas.layout_text("A", size, Vec2::ZERO, None);
            assert_eq!(failed.error(), Some(eui::FontLoadError::AtlasCapacity));
            atlas
                .take_error()
                .expect("real failed layout must latch its error")
        };
        assert_eq!(error, eui::FontLoadError::AtlasCapacity);
        // These are the production Host's local display-retirement and app hook.
        // Host OS input/AX/menu delivery itself belongs to the separate Host/GUI tests.
        app.declarative.runtime_mut().retire_display_input();
        EuiApplication::ui_preparation_failed(app, error);
        assert!(app.application_run_ui.status.contains("字体准备失败"));
    }

    let mut f = Fixture::new("FontFaultLateSessionSave");
    let component = create(&mut f.app, SceneCreateKind::Cube);
    let baseline = f.app.project_controller.save_project();
    settle(&mut f.app, Some(baseline));
    // Keep the existing autosave scheduler out of the explicit save assertion;
    // this established test hook does not block recovery I/O or formal SaveAll.
    f.app
        .project_controller
        .hold_background_publication_for_test(true);
    let scene = f.app.project_controller.active_scene_asset().unwrap();
    let session = f.app.project_controller.automation_session().unwrap();
    let project = session.manifest().project_id;
    let cursor_before = session.edit_cursor().unwrap();
    let history_before = session.history_state().unwrap();
    let revision_before = revision(&f.app);
    let published_before = session.current_explorer_snapshot().unwrap().generation;
    assert!(
        session
            .session_is_fully_published(project, cursor_before)
            .unwrap()
    );
    let length = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-length")
        .unwrap();

    // Confirm once through the existing action -> Draft -> Project Command path.
    // The real first-writer barrier delays execution, not an invented success.
    let release = f.app.project_controller.pause_writer_for_test();
    queue_frame(
        &mut f.app,
        &Default::default(),
        vec![
            UiAction::new(length, UiActionKind::EditStarted),
            UiAction::new(length, UiActionKind::ValueChanged).with_value(UiActionValue::Number(8.)),
            UiAction::new(length, UiActionKind::EditConfirmed),
        ],
    );
    assert!(f.app.project_controller.has_pending_author_operation());
    assert!(f.app.scene_parameter_draft.is_none());
    assert_eq!(session.edit_cursor().unwrap(), cursor_before);
    let submitted_preview = f.app.editor_documents.active_scene_parameter_preview();
    assert!(submitted_preview.is_some());
    // A late BeginEdit is refused while the real author writer is pending. Its
    // blocked flag is no ownership proof for the already submitted preview.
    assert!(
        f.app
            .scene_parameter_action(&UiAction::new(length, UiActionKind::EditStarted))
    );
    assert!(f.app.scene_parameter_blocked);
    assert!(f.app.scene_parameter_draft.is_none());
    assert_eq!(
        f.app.editor_documents.active_scene_parameter_preview(),
        submitted_preview
    );
    actual_font_fault(&mut f.app);
    assert_eq!(
        f.app.editor_documents.active_scene_parameter_preview(),
        submitted_preview
    );
    assert!(!EuiApplication::can_close_host_window(&mut f.app));
    assert!(f.app.project_controller.has_pending_author_operation());
    assert_eq!(session.history_state().unwrap(), history_before);
    release.send(()).unwrap();
    service_until(&mut f.app, |app| {
        local_idle(app)
            && app
                .project_controller
                .scene_snapshot()
                .is_some_and(|snapshot| snapshot.author_revision == revision_before + 1)
            && session.author_cursor().is_ok()
    });
    let accepted = session.edit_cursor().unwrap();
    assert_eq!(accepted.session, cursor_before.session);
    assert_eq!(accepted.seq, cursor_before.seq + 1);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history_before.undo_len + 1
    );
    let accepted_history = session.history_state().unwrap();
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published_before
    );
    assert!(
        !session
            .session_is_fully_published(project, accepted)
            .unwrap()
    );
    let expected = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    assert!(
        matches!(&expected.components[&component].kind, SceneComponentKind::CubeMesh(mesh) if mesh.length == 8.)
    );
    let author = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project,
            asset: scene,
            expected_project_revision: ProjectRevision::new(published_before),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();

    // SessionSave has its own queue; pause_writer_for_test does NOT pause it.
    // Enqueue once through the native menu's unique ProjectController delegate and
    // deliver the completed receipt only
    // after the display fault. The cfg(test) native menu shim itself would drain
    // poll_async before returning, so its actual click is a separate GUI gate.
    // This proves late consumption, not wall-clock order
    // of the underlying storage commit relative to the second font-fault call.
    let saving = f.app.project_controller.save_project();
    assert!(saving.error_code.is_none(), "{saving:?}");
    f.app.apply_project_outcome(saving);
    assert!(f.app.project_controller.has_pending_publication());
    actual_font_fault(&mut f.app);
    service_until(&mut f.app, |app| {
        local_idle(app)
            && session
                .session_is_fully_published(project, accepted)
                .is_ok_and(|saved| saved)
    });
    let published = session.current_explorer_snapshot().unwrap().generation;
    assert!(published > published_before);
    assert_eq!(session.edit_cursor().unwrap(), accepted);
    // Explicit SaveAll uses the canonical Checkpoint history policy: it adds
    // one reversible UndoSave, independently of the one accepted domain edit.
    let saved_history = session.history_state().unwrap();
    assert_eq!(saved_history.undo_len, accepted_history.undo_len + 1);
    assert_eq!(saved_history.redo_len, accepted_history.redo_len);
    let saved_author = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project,
            asset: scene,
            expected_project_revision: ProjectRevision::new(published),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert!(!saved_author.document.dirty);
    assert_eq!(saved_author.document.bytes, author.document.bytes);
    // Review the actual top history entry without applying it. A second author
    // edit would expose a Semantic change, whereas UndoSave only restores the
    // previous saved revision and the same accepted body as dirty.
    let undo_save = pollster::block_on(session.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::Undo,
        "只读审阅字体故障后的保存历史".into(),
        ProjectRevision::new(published),
        accepted,
    ))
    .unwrap();
    assert_eq!(
        undo_save.preview().changes,
        vec![
            ProjectChange::AssetRevisionChanged {
                asset: scene,
                before: saved_author.saved_revision,
                after: author.saved_revision,
            },
            ProjectChange::WorkingCopyChanged {
                asset: scene,
                dirty: true,
            },
        ]
    );
    drop(undo_save);
    let saved = pollster::block_on(
        session.read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project,
                asset: scene,
                revision: saved_author
                    .saved_revision
                    .expect("real save must publish an immutable asset revision"),
                expected_project_revision: ProjectRevision::new(published),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        ),
    )
    .unwrap();
    assert_eq!(saved.bytes.as_slice(), author.document.bytes.as_slice());

    // Repeated service is observation, not a retry of either command.
    for _ in 0..8 {
        EuiApplication::service_host_work(&mut f.app);
    }
    assert_eq!(session.edit_cursor().unwrap(), accepted);
    assert_eq!(session.history_state().unwrap(), saved_history);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published
    );
    assert!(EuiApplication::can_close_host_window(&mut f.app));
    drop(session);
    let closed = f.app.project_controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    f.app.apply_project_outcome(closed);
    service_until(&mut f.app, |app| {
        local_idle(app) && app.project_controller.current_project_id().is_none()
    });
    let opened = f
        .app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            f._temporary
                .path()
                .join("FontFaultLateSessionSave.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    assert!(opened.error_code.is_none(), "{opened:?}");
    f.app.apply_project_outcome(opened);
    service_until(&mut f.app, |app| {
        local_idle(app) && app.project_controller.current_project_id() == Some(project)
    });
    let opened = f.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    assert!(opened.error_code.is_none(), "{opened:?}");
    f.app.apply_project_outcome(opened);
    service_until(&mut f.app, |app| {
        local_idle(app)
            && app
                .project_controller
                .scene_snapshot()
                .is_some_and(|snapshot| snapshot.scene_asset == scene && snapshot.scene == expected)
    });
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        expected
    );
    assert!(EuiApplication::can_close_host_window(&mut f.app));
}

#[cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[test]
fn font_fault_retires_unconfirmed_scene_parameter_with_real_focus_unchanged() {
    use super::super::font_failure_tests::session_read;
    use eui_winit::EuiApplication;
    let mut f = Fixture::new("FontFaultUnconfirmedParameter");
    let component = create(&mut f.app, SceneCreateKind::Cube);
    f.app
        .project_controller
        .hold_background_publication_for_test(true);
    let session = f.app.project_controller.automation_session().unwrap();
    let before = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let cursor = session_read(&mut f.app, "Scene edit cursor", || session.edit_cursor());
    let history = session_read(&mut f.app, "Scene history", || session.history_state());
    let head = session_read(&mut f.app, "Scene published Head", || {
        session.current_explorer_snapshot()
    })
    .generation;
    let length = f
        .app
        .scene_ui
        .component_control_id(component, "scene-geometry-length")
        .unwrap();
    fn spinner_point(app: &CellEditor, id: eui::WidgetId) -> Option<(Vec2, math::Rect)> {
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let number = widget.as_any().downcast_ref::<eui::InputNumber>()?;
                let bounds = widget.bounds();
                let spinner_width = number.style().spinner_width.min(bounds.width());
                if !number.is_enabled()
                    || number.is_read_only()
                    || number.error().is_some()
                    || spinner_width <= 0.
                    || bounds.height() <= 0.
                {
                    return None;
                }
                // The normal field has no error line. Pick the actual right-hand
                // increment button, safely inside its upper half and arranged bounds.
                Some((
                    Vec2::new(
                        bounds.max.x - spinner_width * 0.5,
                        bounds.min.y + bounds.height() * 0.25,
                    ),
                    bounds,
                ))
            })
            .flatten()
    }
    fn frame(app: &mut CellEditor, input: &mut UiInputCollector) -> Vec<UiAction> {
        let mut normalized = input::InputManager::new().next_frame_with_delta(0.);
        *normalized.ui_mut() = input.next_frame_with_delta(None, 0.);
        app.process_input(&normalized, SIZE);
        let frame = app.update(normalized.ui(), SIZE);
        let actions = frame.actions.clone();
        app.process_frame(frame, SIZE);
        actions
    }
    let mut input = UiInputCollector::default();
    input.focus_gained();
    frame(&mut f.app, &mut input);
    // Use the real retained row and scroll policy, as the Numeric interaction
    // regression above does; no manufactured author UiAction enters this case.
    for _ in 0..12 {
        let point = spinner_point(&f.app, length).map(|(point, _)| point);
        if point.is_some_and(|point| {
            f.app.declarative.runtime().scene().hit_test_widget(point) == Some(length)
        }) {
            break;
        }
        input.pointer_moved(Vec2::new(1100., 650.));
        input.scroll(Vec2::new(0., 160.));
        frame(&mut f.app, &mut input);
    }
    let (point, bounds) = spinner_point(&f.app, length)
        .expect("length must expose an enabled, writable spinner in its arranged bounds");
    assert_eq!(
        f.app.declarative.runtime().scene().hit_test_widget(point),
        Some(length),
        "length spinner must be visible: point={point:?}, bounds={bounds:?}"
    );
    input.pointer_moved(point);
    input.primary_pressed();
    let mut actions = frame(&mut f.app, &mut input);
    // The right-hand spinner begins on Down; a held upward move changes
    // the value. Text-field horizontal movement only selects text. Release
    // would Confirm, so keep capture held across font-failure retirement.
    input.pointer_moved(point + Vec2::new(0., -64.));
    actions.extend(frame(&mut f.app, &mut input));
    assert!(
        actions
            .iter()
            .any(|action| action.source == length && action.kind == UiActionKind::EditStarted)
    );
    assert!(
        actions
            .iter()
            .any(|action| action.source == length && action.kind == UiActionKind::ValueChanged)
    );
    assert!(
        !actions
            .iter()
            .any(|action| action.source == length && action.kind == UiActionKind::EditConfirmed)
    );
    assert!(f.app.scene_parameter_draft.is_some());
    assert!(f.app.scene_ui.parameter_editing());
    assert!(
        f.app
            .editor_documents
            .active_scene_parameter_preview()
            .is_some()
    );
    assert_eq!(
        f.app.author_start_gate(),
        crate::application_run_control::AuthorStartGate::DraftActive
    );
    assert_eq!(
        session_read(&mut f.app, "Scene edit cursor", || session.edit_cursor()),
        cursor
    );
    assert_eq!(
        session_read(&mut f.app, "Scene history", || session.history_state()),
        history
    );
    let focused = f.app.declarative.runtime().scene().is_window_focused();
    assert!(focused);
    let atlas = f.app.declarative.runtime().font_atlas();
    let error = {
        let mut atlas = atlas.borrow_mut();
        atlas.set_scale_factor(1.);
        let size = atlas.limits().max_dimension as f32 + 1.;
        let layout = atlas.layout_text("A", size, Vec2::ZERO, None);
        assert_eq!(layout.error(), Some(eui::FontLoadError::AtlasCapacity));
        atlas.take_error().unwrap()
    };
    f.app.declarative.runtime_mut().retire_display_input();
    EuiApplication::ui_preparation_failed(&mut f.app, error);
    assert!(f.app.scene_parameter_draft.is_none());
    assert!(!f.app.scene_parameter_blocked);
    assert!(!f.app.scene_ui.parameter_editing());
    assert!(
        f.app
            .editor_documents
            .active_scene_parameter_preview()
            .is_none()
    );
    assert!(
        !f.app
            .scene_ui
            .has_unconfirmed_author_draft(f.app.declarative.runtime().scene())
    );
    assert_eq!(
        f.app.declarative.runtime().scene().is_window_focused(),
        focused
    );
    assert_eq!(
        f.app.author_start_gate(),
        crate::application_run_control::AuthorStartGate::Ready
    );
    assert_eq!(
        f.app.application_run_ui.gate,
        crate::application_run_control::AuthorStartGate::Ready
    );
    for _ in 0..8 {
        EuiApplication::service_host_work(&mut f.app);
    }
    assert!(!f.app.project_controller.has_pending_author_operation());
    assert_eq!(
        session_read(&mut f.app, "Scene edit cursor", || session.edit_cursor()),
        cursor
    );
    assert_eq!(
        session_read(&mut f.app, "Scene history", || session.history_state()),
        history
    );
    assert_eq!(
        session_read(&mut f.app, "Scene published Head", || session
            .current_explorer_snapshot())
        .generation,
        head
    );
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        before
    );
}
