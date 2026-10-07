use super::*;
use asset_preview::material_overlay::MaterialPreviewSourceKind as Kind;
use cell_3d::asset::MaterialModel;
use eui::UiAction;

fn frames(app: &mut CellEditor, asset: db::AssetId, expected: Kind) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        let status = app.editor_documents.material_preview_source_status(asset);
        if !app.project_controller.has_pending_operation()
            && status
                .as_ref()
                .is_some_and(|status| status.eligible && status.kind == expected)
            && app.editor_documents.material_preview_ready(asset)
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "overlay did not settle: {status:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
fn edit(app: &mut CellEditor, value: f64) {
    let id = app
        .material_inspector
        .control_id("ma-author-roughness")
        .unwrap();
    for (kind, value) in [
        (UiActionKind::EditStarted, UiActionValue::None),
        (UiActionKind::ValueChanged, UiActionValue::Number(value)),
        (UiActionKind::EditConfirmed, UiActionValue::Number(value)),
    ] {
        assert!(app.handle_material_author_action(&UiAction::new(id, kind).with_value(value)));
    }
}
fn candidate_roughness(app: &CellEditor) -> f64 {
    let candidate = app.material_inspector.preview_candidate().unwrap();
    let MaterialModel::Pbr { roughness, .. } = candidate.parameters else {
        panic!()
    };
    roughness
}
#[test]
fn material_overlay_workbench_draft_cancel_confirm_save_and_view_retirement() {
    let (dir, controller, asset) = crate::project_controller::tests::material_author_tests::fixture(
        "MaterialOverlayWorkbench",
    );
    let session = controller.application_run_source().unwrap().0;
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let original = candidate_roughness(&app);
    let builds = app.material_overlay.qualification_builds;
    assert!(builds > 0);
    let saved = app.project_controller.material_preview_data(asset).unwrap();
    let base = saved.material.materials[&saved.material.root].clone();
    let id = app
        .material_inspector
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    for n in 1..=100 {
        let value = n as f64 / 100.;
        assert!(app.handle_material_author_action(
            &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(value))
        ));
        assert_eq!(
            app.editor_documents
                .material_preview_source_status(asset)
                .unwrap()
                .kind,
            Kind::Draft
        );
        assert_eq!(
            app.material_overlay.qualification_builds, builds,
            "scalar updates reuse decoded qualification"
        );
        assert_eq!(session.history_state().unwrap(), before);
        assert_eq!(
            saved.material.materials[&saved.material.root], base,
            "saved resource is immutable"
        );
    }
    let cancel = app
        .material_inspector
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
    assert_eq!(candidate_roughness(&app), original);
    edit(&mut app, 0.43);
    let apply = app
        .material_inspector
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    frames(&mut app, asset, Kind::Author);
    assert_eq!(candidate_roughness(&app), 0.43);
    assert!(
        app.project_controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    let result = app.project_controller.save_project();
    app.apply_project_outcome(result);
    frames(&mut app, asset, Kind::Author);
    assert_eq!(candidate_roughness(&app), 0.43);
    assert!(
        !app.project_controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
    edit(&mut app, 0.7);
    app.inspector_owner = InspectorOwner::ProjectBrowser;
    app.sync_material_author();
    assert_eq!(candidate_roughness(&app), 0.43);
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
    app.project_controller.close_document(asset);
    app.apply_project_outcome(crate::scene_ui::status("关闭材质"));
    assert!(
        app.editor_documents
            .material_preview_source_status(asset)
            .is_none_or(|status| status.kind == Kind::Unavailable)
    );
    drop(session);
    let outcome = app.project_controller.close_project();
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.project_controller.needs_background_poll() {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let outcome = app.project_controller.open_project_path_with_access(
        &dir.path().join("MaterialOverlayWorkbench.cell"),
        "重开材质",
        cell_project::ProjectAccessMode::Writable,
    );
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    app.wait_for_project_task_for_test();
    let project = app.project_controller.current_project_id().unwrap();
    let outcome = app.project_controller.open_document(project, asset);
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(outcome);
    frames(&mut app, asset, Kind::Author);
    assert_eq!(candidate_roughness(&app), 0.43);
    assert!(
        !app.project_controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .dirty
    );
}
#[test]
fn material_overlay_gpu_range_failure_keeps_author_and_cancel_restores_qualified_source() {
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("MaterialOverlayRange");
    let session = controller.application_run_source().unwrap().0;
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let author = app
        .project_controller
        .cached_material_author(asset)
        .unwrap()
        .clone();
    let id = app
        .material_inspector
        .control_id("ma-author-emissive-r")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    assert!(app.handle_material_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(1.0e100))
    ));
    let status = app
        .editor_documents
        .material_preview_source_status(asset)
        .unwrap();
    assert_eq!(status.kind, Kind::Unavailable);
    assert!(!status.eligible);
    assert!(
        status
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("f32"))
    );
    assert_eq!(
        app.project_controller.cached_material_author(asset),
        Some(&author)
    );
    assert_eq!(session.history_state().unwrap(), before);
    let cancel = app
        .material_inspector
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(
        app.editor_documents
            .material_preview_source_status(asset)
            .unwrap()
            .kind,
        Kind::Author
    );
}
fn visible_source_text(app: &CellEditor, asset: db::AssetId) -> String {
    let root = app.editor_documents.material_view_identity(asset).unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| {
            let mut text = None;
            widget.visit_all_children(&mut |child| {
                if let Some(label) = child.as_any().downcast_ref::<eui::Label>()
                    && label.text().contains("预览：")
                {
                    text = Some(label.text().to_owned());
                }
            });
            text.expect("Material source label must exist in actual widget tree")
        })
        .unwrap()
}
#[test]
fn material_overlay_draft_source_label_updates_immediately_and_stays_correct_in_idle_frames() {
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture(
            "MaterialOverlaySourceLabel",
        );
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    frames(&mut app, asset, Kind::Author);
    let initial = candidate_roughness(&app);
    let id = app
        .material_inspector
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(visible_source_text(&app, asset).contains("预览：作者参数"));
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    assert!(app.handle_material_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(0.12))
    ));
    let text = visible_source_text(&app, asset);
    assert!(text.contains("粗糙度 0.12"), "{text}");
    assert!(text.contains("预览：临时参数草稿"), "{text}");
    for _ in 0..5 {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        let text = visible_source_text(&app, asset);
        assert!(
            text.contains("粗糙度 0.12") && text.contains("预览：临时参数草稿"),
            "{text}"
        );
    }
    let cancel = app
        .material_inspector
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    let text = visible_source_text(&app, asset);
    assert!(
        text.contains(&format!("粗糙度 {initial:.2}")) && text.contains("预览：作者参数"),
        "{text}"
    );
}
