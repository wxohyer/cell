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
