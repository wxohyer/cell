use super::*;
use eui::UiAction;
#[test]
fn material_inspector_host_draft_cancel_and_confirm_use_the_existing_project_session() {
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("MaterialInspectorHost");
    let session = controller.application_run_source().unwrap().0;
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    assert!(
        app.material_inspector
            .control_id("ma-author-roughness")
            .is_some()
    );
    let tabs = app
        .declarative
        .output()
        .id("scene-properties-tabs")
        .unwrap();
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(tabs, |widget| widget
                .as_any()
                .downcast_ref::<eui::TabView>()
                .unwrap()
                .active_key()
                .map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("material")
    );
    let id = app
        .material_inspector
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    for n in 0..100 {
        assert!(
            app.handle_material_author_action(
                &UiAction::new(id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(n as f64 / 100.))
            )
        );
        app.sync_material_author();
        assert_eq!(session.history_state().unwrap(), before);
    }
    assert!(app.handle_material_author_action(
        &UiAction::new(id, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(0.27))
    ));
    let cancel = app
        .material_inspector
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(session.history_state().unwrap(), before);
    let id = app
        .material_inspector
        .control_id("ma-author-roughness")
        .unwrap();
    for (kind, value) in [
        (UiActionKind::EditStarted, UiActionValue::None),
        (UiActionKind::ValueChanged, UiActionValue::Number(0.31)),
        (UiActionKind::EditConfirmed, UiActionValue::Number(0.31)),
    ] {
        assert!(app.handle_material_author_action(&UiAction::new(id, kind).with_value(value)));
    }
    let apply = app
        .material_inspector
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    app.material_inspector.cancel_draft(&mut app.declarative);
    app.wait_for_project_task_for_test();
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Material))
    );
    assert!(
        app.material_inspector
            .control_id("ma-author-roughness")
            .is_some()
    );
    app.set_theme(eui::Theme::default()).unwrap();
}
#[test]
fn material_workbench_frames_resume_saved_preview_after_apply_save_and_history() {
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("MaterialWorkbenchFrames");
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    fn frames(app: &mut CellEditor, asset: db::AssetId) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
            if !app.project_controller.has_pending_operation()
                && app
                    .project_controller
                    .material_preview_data(asset)
                    .is_some()
                && app.editor_documents.material_preview_ready(asset)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Workbench did not install the saved preview; inspector={}",
                app.material_inspector.status_text()
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    frames(&mut app, asset);
    let id = app
        .material_inspector
        .control_id("ma-author-roughness")
        .unwrap();
    for (kind, value) in [
        (UiActionKind::EditStarted, UiActionValue::None),
        (UiActionKind::ValueChanged, UiActionValue::Number(0.45)),
        (UiActionKind::EditConfirmed, UiActionValue::Number(0.45)),
    ] {
        assert!(app.handle_material_author_action(&UiAction::new(id, kind).with_value(value)));
    }
    let apply = app
        .material_inspector
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    frames(&mut app, asset);
    let result = app.project_controller.save_project();
    app.apply_project_outcome(result);
    frames(&mut app, asset);
    let data = app.project_controller.material_preview_data(asset).unwrap();
    assert!(
        matches!(data.material.materials[&data.material.root].model, cell_3d::asset::MaterialModel::Pbr { roughness, .. } if roughness == 0.45)
    );
}
