//! Material browser integration uses real Project reads; viewing never modifies author history.
use super::*;
use crate::ui::camera_controller_tests::settle;

fn controls(app: &CellEditor) -> (eui::WidgetId, eui::WidgetId) {
    fn visit(
        widget: &dyn Widget,
        select: &mut Option<eui::WidgetId>,
        ground: &mut Option<eui::WidgetId>,
    ) {
        if let Some(control) = widget.as_any().downcast_ref::<eui::Select>()
            && control
                .options()
                .iter()
                .any(|option| option.value() == "sphere")
        {
            *select = Some(control.id());
        }
        if let Some(control) = widget.as_any().downcast_ref::<eui::Checkbox>()
            && control.label() == "地面"
        {
            *ground = Some(control.id());
        }
        widget.visit_all_children(&mut |child| visit(child, select, ground));
    }
    let (mut select, mut ground) = (None, None);
    visit(
        app.declarative.runtime().scene().root(),
        &mut select,
        &mut ground,
    );
    (
        select.expect("material model picker"),
        ground.expect("studio floor checkbox"),
    )
}

fn wait_preview(app: &mut CellEditor, asset: db::AssetId) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        // Present the active tab's demand and install the authorized data in its
        // view. Controller data alone is not a ready, arranged input surface.
        app.refresh_scene_ui();
        image_present(app, &eui::UiInputFrame::default());
        assert!(
            app.project_controller
                .author_material_preview_error(asset)
                .is_none(),
            "material preview read failed; the fixture must not swallow Busy: {:?}",
            app.project_controller.author_material_preview_error(asset)
        );
        if app
            .project_controller
            .author_material_preview_input(asset)
            .is_some()
            && app.editor_documents.material_preview_ready(asset)
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.has_pending_publication()
            && !app.recovery_prompt_needs_frame()
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "material reader timeout"
        );
        std::thread::yield_now();
    }
}

#[test]
fn material_preview_central_tab_shape_and_custom_model_are_view_only() {
    let mut fixture = Fixture::new();
    let app = &mut fixture.app;
    let outcome = app.project_controller.scene_import_glb(
        include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
        "preview-model.glb".into(),
    );
    settle(app, Some(outcome));
    // This test previews saved resources. Publish fixture setup explicitly before
    // taking the no-author-writes baseline, never during preview interaction.
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
    let (asset, _, _) = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Material)
        .unwrap();
    let model = app.project_controller.material_preview_models()[0].0;
    let before = app.project_controller.image_authority_for_test();
    let old = app.project_controller.active_document();
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    assert_eq!(
        app.project_controller.active_document(),
        old,
        "single click retains the current editor"
    );
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    });
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Material))
    );
    wait_preview(app, asset);
    let initial_preview = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    assert_eq!(initial_preview.source.material_asset(), asset);
    assert!(initial_preview.model.is_none());
    assert_eq!(app.project_controller.image_authority_for_test(), before);
    assert!(
        headers(app)
            .iter()
            .any(|(_, _, icon)| icon == cell_icons::builtin::resources::MATERIAL.as_str())
    );
    let mut input = input::UiInputCollector::default();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    let (select, ground) = controls(app);
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(select, |w| w.bounds())
        .unwrap();
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .hit_test_widget((bounds.min + bounds.max) * 0.5),
        Some(select),
        "the material picker must have a real arranged pointer target"
    );
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    input.primary_pressed();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    input.primary_released();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(select, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .popup_bounds()
                .is_some())
            .unwrap(),
        "the real pointer click must open the material picker before keyboard selection"
    );
    for key in [input::UiInputKey::ArrowDown, input::UiInputKey::Enter] {
        input.key_input(key.clone(), true, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.key_input(key, false, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(select, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .value()
                .map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("cylinder")
    );
    assert_eq!(app.project_controller.image_authority_for_test(), before);
    assert!(
        app.editor_documents.material_preview_ready(asset),
        "primitive switches keep the ready source without an asynchronous reread"
    );
    // The same control action path also resolves a saved custom Model, never a loose file path.
    let action = UiAction::new(select, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 2,
            key: Some(UiSelectionKey::Text(format!("model:{model}"))),
        },
    );
    assert_eq!(
        app.editor_documents.preview_action(
            &mut app.declarative,
            &mut app.project_controller,
            &action
        ),
        Ok(true)
    );
    wait_preview(app, asset);
    assert_eq!(
        app.project_controller
            .author_material_preview_input(asset)
            .unwrap()
            .model
            .as_ref()
            .unwrap()
            .root
            .asset,
        model
    );
    let action =
        UiAction::new(ground, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false));
    assert_eq!(
        app.editor_documents.preview_action(
            &mut app.declarative,
            &mut app.project_controller,
            &action
        ),
        Ok(true)
    );
    assert_eq!(app.project_controller.image_authority_for_test(), before);
    let key = format!(
        "{}/{asset}",
        app.project_controller.current_project_id().unwrap()
    );
    let count = headers(app).len();
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    });
    assert_eq!(
        headers(app).len(),
        count,
        "opening twice reuses the material tab"
    );
    tab_action(app, key, UiActionKind::CloseRequested);
    assert!(
        app.project_controller
            .author_material_preview_input(asset)
            .is_none()
    );
    assert_eq!(app.project_controller.image_authority_for_test(), before);
}
