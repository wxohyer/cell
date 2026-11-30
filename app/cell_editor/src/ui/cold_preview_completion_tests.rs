//! Cold authorized pixel completion must not rebuild the active UI editor.
use super::*;

#[test]
fn cold_image_completion_with_ui_button_inspector_does_not_relayout_workbench() {
    exercise_cold_completion(false, false, false, false);
}

#[test]
fn cold_thumbnail_completion_with_ui_button_inspector_does_not_relayout_workbench() {
    exercise_cold_completion(true, false, false, false);
}

#[test]
fn cold_image_completion_preserves_focused_unconfirmed_ui_draft() {
    exercise_cold_completion(false, true, false, false);
}

#[test]
fn cancelled_actual_image_read_with_settled_ui_does_not_relayout_workbench() {
    exercise_cold_completion(false, false, true, false);
}

#[test]
fn cancelled_actual_thumbnail_read_with_settled_ui_does_not_relayout_workbench() {
    exercise_cold_completion(true, false, true, false);
}

#[test]
fn cancelled_actual_image_read_keeps_full_projection_when_retry_observes_external_revision() {
    exercise_cold_completion(false, false, true, true);
}

fn exercise_cold_completion(thumbnail: bool, draft: bool, cancel: bool, external_change: bool) {
    let mut fixture = Fixture::new();
    let ui = fixture.document(EditorKind::Ui).0;
    open_asset(&mut fixture.app, ui);
    let loaded = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while fixture
        .app
        .project_controller
        .ui_snapshot()
        .and_then(|snapshot| snapshot.document.as_ref())
        .is_none()
    {
        let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
        fixture.app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < loaded,
            "actual UI author read must finish before fixture authoring"
        );
        std::thread::yield_now();
    }
    let root = fixture
        .app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let outcome = fixture
        .app
        .project_controller
        .ui_create_widget("Button", Some(root));
    settle(&mut fixture.app, Some(outcome));
    let button = fixture
        .app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Button")
        .unwrap()
        .id;
    let outcome = fixture.app.project_controller.ui_select_node(button);
    settle(&mut fixture.app, Some(outcome));
    // Consume actual Host setup (TitleBar, input and author projection) before
    // starting a cold reader; direct Scene layout alone does not settle it.
    for _ in 0..8 {
        let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
        fixture.app.process_frame(frame, SIZE);
    }
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let image = if thumbnail {
        let outcome = fixture.app.project_controller.scene_import_glb(
            include_bytes!("../../fixtures/two-material-cube.glb").to_vec(),
            "Cold.glb".into(),
        );
        settle(&mut fixture.app, Some(outcome));
        let asset = fixture.app.project_controller.material_preview_models()[0].0;
        open_asset(&mut fixture.app, ui);
        let saved = fixture.app.project_controller.save_project();
        settle(&mut fixture.app, Some(saved));
        let drain = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while fixture.app.project_controller.needs_background_poll()
            || fixture.app.project_controller.has_pending_publication()
        {
            if let Some(outcome) = fixture
                .app
                .project_controller
                .poll_async_without_publication()
            {
                assert!(outcome.error_code.is_none(), "thumbnail setup: {outcome:?}");
                fixture.app.apply_project_outcome(outcome);
            }
            assert!(
                std::time::Instant::now() < drain,
                "thumbnail published setup must drain: {}",
                fixture
                    .app
                    .project_controller
                    .source_busy_observation_for_test()
            );
            std::thread::yield_now();
        }
        asset
    } else {
        let outcome = fixture.app.project_controller.handle(
            "project",
            ProjectExplorerAction::ImportFiles {
                destination_key: project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: "cold-completion.png".into(),
                    bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                }],
            },
        );
        settle(&mut fixture.app, Some(outcome));
        let image = fixture
            .app
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .values()
            .find(|a| a.path.as_str().ends_with("cold-completion.png"))
            .unwrap()
            .id;
        image
    };
    if !thumbnail {
        // Match the Thumbnail fixture's settled published source. A pending
        // author publication is a separate source change, not cold pixel progress.
        let saved = fixture.app.project_controller.save_project();
        settle(&mut fixture.app, Some(saved));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while fixture.app.project_controller.needs_background_poll()
            || fixture.app.project_controller.has_pending_publication()
        {
            if let Some(outcome) = fixture
                .app
                .project_controller
                .poll_async_without_publication()
            {
                assert!(
                    outcome.error_code.is_none(),
                    "published external fixture: {outcome:?}"
                );
                fixture.app.apply_project_outcome(outcome);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "external fixture publication must drain"
            );
            std::thread::yield_now();
        }
    }
    if !thumbnail {
        let (region, host, container) = fixture.app.tool_view_owner("project").unwrap();
        fixture
            .app
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                host.set_active_key(&container);
                host.set_view_expanded(&container, "project", true);
            });
        fixture
            .app
            .with_workbench_mut(|workbench| workbench.set_region_visible(region, true));
        fixture
            .app
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(fixture.app.ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap();
                browser.navigate_to(eui_components::ProjectBrowserLocation {
                    source_id: "project".into(),
                    entry_key: project.to_string(),
                });
                browser.set_source_tree_visible(true);
                browser.set_asset_view_visible(true);
                browser.set_view_mode(eui_components::ProjectBrowserViewMode::Tiles);
            });
    }
    for _ in 0..3 {
        fixture
            .app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
    }
    let views = fixture.app.editor_documents.active_ui_views().unwrap();
    assert!(views.fit_canvas());
    views.invalidate_changed_views(fixture.app.declarative.runtime_mut().scene_mut());
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .update(SIZE, Default::default());
    assert!(
        fixture
            .app
            .project_controller
            .image_preview(image)
            .is_none(),
        "fixture must start with a cold image"
    );
    let actual_read_completed = cancel.then(|| {
        fixture
            .app
            .project_controller
            .observe_actual_pixel_read_for_test(thumbnail)
    });
    if thumbnail {
        fixture
            .app
            .project_controller
            .set_visible_asset_thumbnails(&[image]);
    } else {
        assert!(fixture.app.project_browser_surface_visible());
        assert_browser_sees_image(&fixture.app, image);
        fixture.app.refresh_visible_images();
    }
    let mut thumbnail_started = !thumbnail;
    let mut cancellation_requested = false;
    let before_cancel_revisions = fixture
        .app
        .project_controller
        .image_read_revisions_for_test();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let completion = loop {
        if cancel && thumbnail_started && !cancellation_requested {
            actual_read_completed.as_ref().unwrap().recv_timeout(std::time::Duration::from_secs(10)).expect("real worker must enqueue its receipt before cancellation; do not fabricate or redispatch receipts");
            if external_change {
                fixture
                    .app
                    .project_controller
                    .advance_external_catalog_for_pixel_read_for_test();
            }
            fixture
                .app
                .project_controller
                .cancel_actual_pixel_read_for_test(thumbnail);
            cancellation_requested = true;
        }
        if let Some(outcome) = fixture
            .app
            .project_controller
            .poll_async_without_publication()
        {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            if (cancel && outcome.status == "取消的后台读取已退出")
                || (!cancel
                    && ((thumbnail
                        && outcome.preview_pixels
                            == Some(crate::project_controller::PreviewPixelsChange::Thumbnails))
                        || (!thumbnail
                            && fixture
                                .app
                                .project_controller
                                .image_preview(image)
                                .is_some())))
            {
                break outcome;
            }
            fixture.app.apply_project_outcome(outcome);
            fixture
                .app
                .declarative
                .runtime_mut()
                .scene_mut()
                .update(SIZE, Default::default());
        }
        if thumbnail && !thumbnail_started {
            fixture
                .app
                .project_controller
                .set_visible_asset_thumbnails(&[image]);
            thumbnail_started = fixture
                .app
                .project_controller
                .request_idle_asset_thumbnail();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cold completion did not arrive: started={thumbnail_started}; {}",
            fixture
                .app
                .project_controller
                .source_busy_observation_for_test()
        );
        std::thread::yield_now();
    };
    let ready = if thumbnail && !cancel {
        Some(
            fixture
                .app
                .project_controller
                .take_ready_asset_thumbnail()
                .expect("actual authorized thumbnail snapshot must reach the GPU handoff"),
        )
    } else {
        None
    };
    if let Some((key, snapshot)) = &ready {
        assert_eq!(key.asset, image);
        assert_eq!(snapshot.root.asset, image);
        assert_eq!(snapshot.project, project);
    }
    let before = views.inspector_snapshot().unwrap();
    let completed_image_revisions = fixture
        .app
        .project_controller
        .image_read_revisions_for_test();
    assert_eq!(
        before.selected, button,
        "cold fixture must keep the actual Button Inspector active"
    );
    let draft_field = if draft {
        let label = &before
            .fields
            .iter()
            .find(|field| field.key == "widget.name")
            .unwrap()
            .label;
        let fields = fixture
            .app
            .inspector_host
            .ui
            .outputs_mut()
            .into_iter()
            .filter_map(|output| Some((output.id("ui-row-label")?, output.id("ui-row-text")?)))
            .collect::<Vec<_>>();
        let field = fields
            .into_iter()
            .find_map(|(label_id, field)| {
                fixture
                    .app
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(label_id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::Label>()
                            .is_some_and(|value| value.text() == label)
                    })
                    .unwrap_or(false)
                    .then_some(field)
            })
            .expect(
                "actual declared widget.name row by its label, not another empty hidden buffer",
            );
        assert!(
            fixture
                .app
                .declarative
                .runtime_mut()
                .scene_mut()
                .request_keyboard_focus(field)
        );
        fixture
            .app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
        fixture
            .app
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(field, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text_silent("Unconfirmed local name")
            });
        assert!(
            fixture.app.inspector_host.ui.handle_action(
                &UiAction::new(field, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("Unconfirmed local name".into())),
                &views,
                &mut fixture.app.declarative
            )
        );
        fixture
            .app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
        assert!(
            fixture
                .app
                .inspector_host
                .ui
                .has_unconfirmed_draft(fixture.app.declarative.runtime().scene())
        );
        // Focus and the new local Draft can legitimately change Host tool
        // availability. Settle that input effect before measuring read progress.
        for _ in 0..4 {
            let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
            fixture.app.process_frame(frame, SIZE);
        }
        assert!(fixture.app.project_browser_surface_visible());
        assert_browser_sees_image(&fixture.app, image);
        assert_eq!(
            fixture
                .app
                .project_controller
                .image_read_revisions_for_test(),
            completed_image_revisions,
            "Draft settlement must not cross a Project/image source revision; that requires a separate completion"
        );
        Some(field)
    } else {
        None
    };
    let before = views.inspector_snapshot().unwrap();
    if cancel {
        eprintln!("CANCEL_AUDIT thumbnail={thumbnail} outcome={completion:?}");
        if external_change {
            assert_eq!(
                completion.preview_pixels, None,
                "an observed external source change must retain the full Host path"
            );
            let after = fixture
                .app
                .project_controller
                .image_read_revisions_for_test();
            assert_eq!(
                after.0, before_cancel_revisions.0,
                "retry does not itself refresh document_revision"
            );
            assert_ne!(
                after.1, before_cancel_revisions.1,
                "the actual retry must observe the external scope revision"
            );
        } else {
            assert_eq!(
                completion.preview_pixels,
                Some(if thumbnail {
                    crate::project_controller::PreviewPixelsChange::Thumbnails
                } else {
                    crate::project_controller::PreviewPixelsChange::Images
                })
            );
        }
    }
    fixture.app.apply_project_outcome(completion);
    let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
    if cancel {
        eprintln!(
            "CANCEL_AUDIT thumbnail={thumbnail} layout_passes={}",
            frame.timings.layout_passes
        );
    }
    if !external_change {
        assert_eq!(
            frame.timings.layout_passes, 0,
            "read-only image completion must not relayout the active UI Inspector/sidebar"
        );
    }
    fixture.app.process_frame(frame, SIZE);
    if let Some(field) = draft_field {
        assert_eq!(
            fixture.app.declarative.runtime().scene().focused_widget(),
            Some(field)
        );
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(field, |widget| {
                assert_eq!(
                    widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .text(),
                    "Unconfirmed local name"
                )
            })
            .unwrap();
        assert!(
            fixture
                .app
                .inspector_host
                .ui
                .has_unconfirmed_draft(fixture.app.declarative.runtime().scene())
        );
    }
    let after = views.inspector_snapshot().unwrap();
    assert_eq!(
        (
            after.root,
            after.revision,
            after.selected,
            after.selected_nodes,
            after.geometry
        ),
        (
            before.root,
            before.revision,
            before.selected,
            before.selected_nodes,
            before.geometry
        )
    );
    if !thumbnail && !cancel {
        assert!(
            fixture
                .app
                .browser_thumbnail_projection
                .as_ref()
                .unwrap()
                .iter()
                .any(|(asset, _)| *asset == image),
            "the actual newly authorized pixels must reach the Browser"
        );
    }
    drop(ready);
}

fn assert_browser_sees_image(app: &CellEditor, image: db::AssetId) {
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .visible_asset_entries()
                    .iter()
                    .any(|entry| {
                        entry.source_id == "project" && entry.entry_key == image.to_string()
                    })
            })
            .unwrap(),
        "the real Browser viewport must own the cold PNG interest, including after Draft settlement"
    );
}
