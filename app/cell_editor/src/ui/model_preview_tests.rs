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

fn model_control(app: &CellEditor, label: &str) -> eui::WidgetId {
    fn find(node: &eui::SemanticsNode, label: &str) -> Option<eui::WidgetId> {
        if node.semantics.label.as_deref() == Some(label) {
            return Some(node.id);
        }
        node.children.iter().find_map(|child| find(child, label))
    }
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    find(&tree, label).unwrap_or_else(|| panic!("model control not mounted: {label}"))
}

fn activate(app: &mut CellEditor, label: &str) {
    let target = model_control(app, label);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target,
            action: eui::SemanticsAction::Activate,
        });
    advance(app, 0.);
    advance(app, 0.);
}

fn details(app: &mut CellEditor) -> asset_preview::model_controls::ModelControlDetails {
    app.editor_documents
        .active_model_mut()
        .unwrap()
        .control_details()
}

fn advance(app: &mut CellEditor, seconds: f32) {
    let mut input = input::UiInputCollector::default();
    image_present(app, &input.next_frame_with_delta(None, seconds));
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
    // The transport lives in the model sidebar. Its progress is read-only.
    let name = &animations[0].clip.clip.name;
    let play = format!("播放 {name}");
    let pause = format!("暂停 {name}");
    activate(app, "动画");
    activate(app, &format!("选择 {name}"));
    assert_eq!(details(app).active_clip, Some(0));
    assert_eq!(details(app).clip_time, 0.);
    activate(app, &play);
    assert!(app.editor_documents.model_animation_active());
    advance(app, 0.2);
    assert!((details(app).clip_time - 0.2).abs() < 0.011);
    activate(app, &pause);
    assert!(!app.editor_documents.model_animation_active());
    let stopped = details(app).clip_time;
    advance(app, 0.2);
    assert_eq!(details(app).clip_time, stopped);
    activate(app, "2×");
    assert_eq!(details(app).speed, 2.);
    activate(app, &play);
    advance(app, 0.2);
    assert!((details(app).clip_time - stopped - 0.4).abs() < 0.011);
    activate(app, "循环当前片段");
    assert!(!details(app).looping);
    for _ in 0..=(duration * 2.).ceil() as usize {
        advance(app, 0.25);
    }
    assert!(!details(app).playing);
    assert_eq!(details(app).clip_time, duration);
    activate(app, "循环当前片段");
    assert!(details(app).looping);
    activate(app, &play);
    for _ in 0..=(duration * 2.).ceil() as usize {
        advance(app, 0.25);
    }
    assert!(details(app).playing);
    assert!(details(app).clip_time < duration);
    activate(app, &pause);
    let count = headers(app).len();
    let original_content = content_id(app, &key);
    select_model(app, asset, true);
    assert!(app.project_controller.image_document_is_pinned(asset));
    assert_eq!(headers(app).len(), count);
    assert_eq!(content_id(app, &key), original_content);
    select_model(app, asset, true);
    assert_eq!(headers(app).len(), count);
    let paused_time = details(app).clip_time;
    let clip_before = details(app).active_clip;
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
        details(app).active_clip,
        clip_before,
        "returning to the model keeps its selected clip"
    );
    assert_eq!(
        details(app).clip_time,
        paused_time,
        "asynchronous source reload must not reset playback time"
    );
    assert!(
        !app.editor_documents.model_animation_active(),
        "returning to a tab does not auto-play"
    );
    advance(app, 0.25);
    assert_eq!(details(app).clip_time, paused_time);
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
    activate(app, "动画");
    assert!(details(app).clips.is_empty());
    assert_eq!(details(app).active_clip, None);
    model_control(app, "此模型没有动画片段");
    assert!(!app.editor_documents.model_animation_active());
    advance(app, 0.25);
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
    tab_action(app, key, UiActionKind::CloseRequested);
    assert!(app.project_controller.model_preview_data(asset).is_none());
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
}
