//! Central model tabs use real imports and widget input without creating author scene edits.
use super::*;
use crate::project_controller::ModelPreviewData;
use crate::ui::camera_controller_tests::settle;

fn wait_model(app: &mut CellEditor, asset: db::AssetId) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        // Source loading, active-tab synchronization and arranged animation
        // controls are separate from the first Controller data receipt.
        app.refresh_scene_ui();
        image_present(app, &eui::UiInputFrame::default());
        assert!(
            app.project_controller.model_preview_error(asset).is_none(),
            "{:?}",
            app.project_controller.model_preview_error(asset)
        );
        if app.project_controller.model_preview_data(asset).is_some()
            && app.editor_documents.model_preview_ready(asset)
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.has_pending_publication()
            && !app.recovery_prompt_needs_frame()
        {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "model reader timeout");
        std::thread::yield_now();
    }
}

fn control(app: &CellEditor, key: &str, predicate: impl Fn(&dyn Widget) -> bool) -> eui::WidgetId {
    fn find(widget: &dyn Widget, predicate: &dyn Fn(&dyn Widget) -> bool) -> Option<eui::WidgetId> {
        if predicate(widget) {
            return Some(widget.id());
        }
        let mut result = None;
        widget.visit_all_children(&mut |child| {
            if result.is_none() {
                result = find(child, predicate);
            }
        });
        result
    }
    app.declarative
        .runtime()
        .scene()
        .with_widget(content_id(app, key), |widget| find(widget, &predicate))
        .flatten()
        .expect("model preview control")
}

fn time(app: &CellEditor, key: &str) -> f64 {
    let id = control(app, key, |widget| {
        widget
            .as_any()
            .downcast_ref::<eui::Label>()
            .is_some_and(|label| label.text().contains(" / ") && label.text().ends_with(" s"))
    });
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .text()
                .split(" / ")
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .unwrap()
}

fn timeline(app: &CellEditor, key: &str) -> eui::WidgetId {
    control(app, key, |widget| widget.as_any().is::<eui::Slider>())
}

fn dispatch(app: &mut CellEditor, action: UiAction) {
    let mut frame = app.update(&eui::UiInputFrame::default(), SIZE);
    frame.actions = vec![action];
    app.process_frame(frame, SIZE);
}

fn advance(app: &mut CellEditor, seconds: f32) {
    let mut input = input::UiInputCollector::default();
    image_present(app, &input.next_frame_with_delta(None, seconds));
}

fn seek(app: &mut CellEditor, key: &str, fraction: f64) {
    dispatch(
        app,
        UiAction::new(timeline(app, key), UiActionKind::ValueChanged)
            .with_value(UiActionValue::Number(fraction)),
    );
}

fn select_model(app: &mut CellEditor, asset: db::AssetId, pin: bool) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: if pin {
            ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            }
        } else {
            ProjectExplorerAction::Select {
                key: asset.to_string(),
            }
        },
    });
}

#[test]
fn model_preview_tabs_play_real_imported_animation_without_author_writes() {
    let mut fixture = Fixture::new();
    let app = &mut fixture.app;
    let imported = app.project_controller.scene_import_glb(
        crate::model_preview_fixtures::animated_fixture(),
        "animated-preview.glb".into(),
    );
    settle(app, Some(imported));
    // Keep setup publication outside the animation's zero-author-write interval.
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
    let (asset, _, _) = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Model)
        .unwrap();
    let project = app.project_controller.current_project_id().unwrap();
    let key = format!("{project}/{asset}");
    let authority = app.project_controller.image_authority_for_test();

    select_model(app, asset, false);
    wait_model(app, asset);
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Model))
    );
    assert!(!app.project_controller.image_document_is_pinned(asset));
    assert!(
        headers(app)
            .iter()
            .any(|(k, title, _)| k == &key && title.ends_with(" · 预览"))
    );
    let source = app.project_controller.model_preview_data(asset).unwrap();
    let ModelPreviewData::Mesh { animations, .. } = source.as_ref() else {
        panic!("expected mesh")
    };
    assert!(
        !animations.is_empty(),
        "formal GLB import must associate its animation"
    );
    let duration = animations[0].clip.clip.duration;
    assert!(duration > 1.0);
    let visibility = control(app, &key, |w| w.as_any().is::<eui::Visibility>());
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(visibility, |w| w.visibility()),
        Some(eui::WidgetVisibility::Visible)
    );
    assert_eq!(time(app, &key), 0.0);

    // The same pointer-down/up path used by the application starts and pauses playback.
    image_click_tool(app, &key, "播放");
    assert!(app.editor_documents.model_animation_active());
    advance(app, 0.2);
    assert!((time(app, &key) - 0.2).abs() < 0.011);
    let progress = app
        .declarative
        .runtime()
        .scene()
        .with_widget(timeline(app, &key), |w| {
            w.as_any().downcast_ref::<eui::Slider>().unwrap().value()
        })
        .unwrap();
    assert!((f64::from(progress) - 0.2 / duration).abs() < 0.001);
    image_click_tool(app, &key, "暂停");
    assert!(!app.editor_documents.model_animation_active());
    advance(app, 0.2);
    assert!((time(app, &key) - 0.2).abs() < 0.011);

    seek(app, &key, 0.5);
    assert!((time(app, &key) - duration * 0.5).abs() < 0.011);
    assert!(!app.editor_documents.model_animation_active());
    let speed = control(app, &key, |w| {
        w.as_any()
            .downcast_ref::<eui::Select>()
            .is_some_and(|select| select.options().iter().any(|o| o.value() == "0.25"))
    });
    dispatch(
        app,
        UiAction::new(speed, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            index: 3,
            key: Some(UiSelectionKey::Text("2".into())),
        }),
    );
    seek(app, &key, 0.0);
    image_click_tool(app, &key, "播放");
    advance(app, 0.2);
    assert!(
        (time(app, &key) - 0.4).abs() < 0.011,
        "2x speed advances twice as far"
    );

    let looping = control(app, &key, |w| {
        w.as_any()
            .downcast_ref::<eui::Checkbox>()
            .is_some_and(|checkbox| checkbox.label() == "循环")
    });
    dispatch(
        app,
        UiAction::new(looping, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(false)),
    );
    seek(app, &key, 0.99);
    image_click_tool(app, &key, "播放");
    advance(app, 0.25);
    assert!((time(app, &key) - duration).abs() < 0.011);
    assert!(
        !app.editor_documents.model_animation_active(),
        "play once stops at its end"
    );
    dispatch(
        app,
        UiAction::new(looping, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true)),
    );
    seek(app, &key, 0.99);
    image_click_tool(app, &key, "播放");
    advance(app, 0.25);
    assert!((time(app, &key) - (0.5 - duration * 0.01)).abs() < 0.011);
    assert!(
        app.editor_documents.model_animation_active(),
        "loop continues across the end"
    );

    let count = headers(app).len();
    let original_content = content_id(app, &key);
    select_model(app, asset, true);
    assert!(app.project_controller.image_document_is_pinned(asset));
    assert_eq!(headers(app).len(), count);
    assert_eq!(content_id(app, &key), original_content);
    select_model(app, asset, true);
    assert_eq!(
        headers(app).len(),
        count,
        "repeat open reuses the pinned page"
    );

    // Leaving a pinned model releases its heavy source. The asynchronous reload must
    // preserve lightweight playback state even while data is temporarily absent.
    seek(app, &key, 0.35);
    let paused_time = time(app, &key);
    assert!(paused_time > 0.0);
    let clip_picker = control(app, &key, |w| {
        w.as_any()
            .downcast_ref::<eui::Select>()
            .is_some_and(|select| {
                select
                    .options()
                    .iter()
                    .any(|option| option.label() == animations[0].clip.clip.name)
            })
    });
    let selected_clip = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(clip_picker, |w| {
                let picker = w.as_any().downcast_ref::<eui::Select>().unwrap();
                let value = picker.value().unwrap();
                let label = picker
                    .options()
                    .iter()
                    .find(|option| option.value() == value)
                    .unwrap()
                    .label();
                (value.to_owned(), label.to_owned())
            })
            .unwrap()
    };
    let clip_before = selected_clip(app);
    let (material, _, _) = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Material)
        .expect("imported PBR material");
    select_model(app, material, true);
    assert_eq!(
        app.project_controller.active_document(),
        Some((material, EditorKind::Material))
    );
    assert!(app.project_controller.model_preview_data(asset).is_none());
    assert!(!app.editor_documents.model_animation_active());
    advance(app, 0.25);
    select_model(app, asset, false);
    wait_model(app, asset);
    assert_eq!(content_id(app, &key), original_content);
    assert_eq!(
        selected_clip(app),
        clip_before,
        "returning to the model keeps its selected clip"
    );
    assert_eq!(
        time(app, &key),
        paused_time,
        "asynchronous source reload must not reset playback time"
    );
    assert!(
        !app.editor_documents.model_animation_active(),
        "returning to a tab does not auto-play"
    );
    advance(app, 0.25);
    assert_eq!(time(app, &key), paused_time);
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
    tab_action(app, key, UiActionKind::CloseRequested);
    assert!(app.project_controller.model_preview_data(asset).is_none());
    assert!(!app.editor_documents.model_animation_active());
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
}

#[test]
fn model_preview_gaussian_import_opens_ready_with_animation_controls_collapsed() {
    let mut fixture = Fixture::new();
    let app = &mut fixture.app;
    let project = app.project_controller.current_project_id().unwrap();
    let mut bytes = Vec::new();
    for value in [0_f32, 0., 0., 0.1, 0.2, 0.3] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([220, 100, 40, 255, 255, 128, 128, 128]);
    let imported = app.project_controller.import_gaussian_file(
        project,
        cell_project::ProjectEntryRef::Project { id: project },
        "preview.splat".into(),
        bytes,
    );
    settle(app, Some(imported));
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
    let asset = app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.display_name == "preview.splat")
        .unwrap()
        .id;
    let authority = app.project_controller.image_authority_for_test();
    select_model(app, asset, false);
    wait_model(app, asset);
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Model))
    );
    let source = app.project_controller.model_preview_data(asset).unwrap();
    let ModelPreviewData::Gaussian(cloud) = source.as_ref() else {
        panic!("expected Gaussian")
    };
    assert_eq!(cloud.splats().len(), 1);
    let key = format!("{project}/{asset}");
    let visibility = control(app, &key, |w| w.as_any().is::<eui::Visibility>());
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(visibility, |w| w.visibility()),
        Some(eui::WidgetVisibility::Collapsed)
    );
    assert!(!app.editor_documents.model_animation_active());
    advance(app, 0.25);
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
    tab_action(app, key, UiActionKind::CloseRequested);
    assert!(app.project_controller.model_preview_data(asset).is_none());
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
}
