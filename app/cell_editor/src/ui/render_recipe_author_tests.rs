use super::*;
use eui::UiAction;
#[cfg(feature = "pathtrace")]
#[test]
fn recipe_trace_workbench_real_mode_buttons_install_frozen_cpu_data_without_author_edits() {
    let (_dir, mut controller, asset) =
        crate::project_controller::tests::render_recipe_author_tests::fixture(
            "RecipeTraceWorkbench",
        );
    let mut request = crate::project_controller::tests::render_recipe_author_tests::request(
        &controller,
        asset,
        0.,
    );
    request.definition.settings.stage = cell_3d::render_recipe::RecipeStage::None;
    request.definition.settings.lighting = cell_3d::render_recipe::RecipeLighting::None;
    let initial = controller.apply_render_recipe_author(request);
    crate::project_controller::tests::drain_scene_tasks(&mut controller, initial);
    crate::project_controller::tests::render_recipe_author_tests::read(&mut controller, asset);
    let session = controller.application_run_source().unwrap().0;
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开光追配方"));
    frames(&mut app, asset);
    assert!(
        app.recipe_inspector
            .capability_text()
            .contains("界面光追仅执行原始采样（降噪 Off）")
    );
    // Keep a second Recipe document mounted but hidden while tracing the first.
    // Document synchronization visits both records, including hidden retirement.
    let initial = app.project_controller.create_asset(
        None,
        crate::project_controller::ProjectAssetTemplate::RenderRecipe,
    );
    let outcomes =
        crate::project_controller::tests::drain_scene_tasks(&mut app.project_controller, initial);
    for outcome in outcomes {
        app.apply_project_outcome(outcome);
    }
    let other = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, kind)| *id != asset && *kind == EditorKind::RenderRecipe)
        .unwrap()
        .0;
    let project = app.project_controller.current_project_id().unwrap();
    for current in [other, asset] {
        let initial = app.project_controller.open_document(project, current);
        let outcomes = crate::project_controller::tests::drain_scene_tasks(
            &mut app.project_controller,
            initial,
        );
        for outcome in outcomes {
            app.apply_project_outcome(outcome);
        }
        frames(&mut app, current);
    }
    assert!(
        app.editor_documents
            .render_recipe_view_identity(other)
            .is_some()
    );
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    fn button(node: &eui::SemanticsNode, name: &str) -> Option<eui::WidgetId> {
        if node.enabled
            && node.semantics.role == eui::SemanticsRole::Button
            && node.semantics.label.as_deref() == Some(name)
        {
            return Some(node.id);
        }
        node.children.iter().find_map(|child| button(child, name))
    }
    let trace = button(
        &app.declarative.runtime().scene().semantics_tree().unwrap(),
        "光追",
    )
    .unwrap_or_else(|| {
        fn collect_buttons(node: &eui::SemanticsNode, output: &mut Vec<(WidgetId, bool, Option<String>)>) {
            if node.semantics.role == eui::SemanticsRole::Button {
                output.push((node.id, node.enabled, node.semantics.label.clone()));
            }
            for child in &node.children {
                collect_buttons(child, output);
            }
        }
        let mut buttons = Vec::new();
        collect_buttons(&app.declarative.runtime().scene().semantics_tree().unwrap(), &mut buttons);
        fn collect_raw_buttons(widget: &dyn eui::Widget, output: &mut Vec<String>) {
            if widget.as_any().is::<eui::Button>() {
                output.push(format!("id={:?} enabled={} visibility={:?} bounds={:?} label={:?}",
                    widget.id(), widget.is_enabled(), widget.visibility(), widget.bounds(), widget.semantics().label));
            }
            widget.visit_all_children(&mut |child| collect_raw_buttons(child, output));
        }
        let mut raw_buttons = Vec::new();
        collect_raw_buttons(app.declarative.runtime().scene().root(), &mut raw_buttons);
        let grid = app.declarative.runtime().scene().with_widget(app.editor_documents.tabs, |widget| {
            widget.as_any().downcast_ref::<eui_components::WorkbenchViewGrid>().unwrap().snapshot()
        });
        panic!("mounted trace mode button; active={:?}; asset={asset:?}; other={other:?}; views={:?}/{:?}; grid={grid:?}; candidate={:?}; inspector={}; preview={}; buttons={buttons:?}; raw_buttons={raw_buttons:?}; focused={:?}; owner={:?}; background={}; publication={}",
            app.project_controller.active_document(),
            app.editor_documents.render_recipe_view_identity(asset),
            app.editor_documents.render_recipe_view_identity(other),
            app.recipe_inspector.preview_candidate().map(|candidate| (candidate.version, candidate.lease, candidate.generation, candidate.kind)),
            app.recipe_inspector.status_text(), app.project_controller.recipe_preview_diagnostic(),
            app.declarative.runtime().scene().focused_widget(), app.inspector_owner,
            app.project_controller.background_read_in_flight_for_test(), app.project_controller.has_pending_publication());
    });
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: trace,
            action: eui::SemanticsAction::Activate,
        });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let size = Vec2::new(1440., 900.);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        app.process_frame(frame, size);
        if app
            .project_controller
            .trace_recipe_preview_data(asset)
            .is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Trace CPU input did not install: error={:?}, source={}, active={:?}",
            app.project_controller.trace_recipe_preview_error(asset),
            app.project_controller.recipe_preview_diagnostic(),
            app.project_controller.active_document()
        );
        std::thread::yield_now();
    }
    let data = app
        .project_controller
        .trace_recipe_preview_data(asset)
        .unwrap();
    assert_eq!(data.key().version.asset, asset);
    for _ in 0..8 {
        let size = Vec2::new(1440., 900.);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        app.process_frame(frame, size);
        let current = app
            .project_controller
            .trace_recipe_preview_data(asset)
            .expect("hidden Recipe must not clear the active Trace input");
        assert!(std::sync::Arc::ptr_eq(&data, &current));
    }
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    let exposure = app.recipe_inspector.control_id("rr-exposure").unwrap();
    assert!(app.handle_recipe_author_action(&UiAction::new(exposure, UiActionKind::EditStarted)));
    assert!(app.handle_recipe_author_action(
        &UiAction::new(exposure, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(1.))
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let size = Vec2::new(1440., 900.);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        app.process_frame(frame, size);
        if app
            .project_controller
            .trace_recipe_preview_data(asset)
            .is_some_and(|data| {
                data.key().kind
                    == asset_preview::render_recipe_inspector::RecipeCandidateKind::Draft
                    && data.output().exposure_ev == 1.
            })
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Trace Draft exposure did not install: source={}, error={:?}, trace={}",
            app.project_controller.recipe_preview_diagnostic(),
            app.project_controller.trace_recipe_preview_error(asset),
            app.project_controller.trace_recipe_preview_diagnostic()
        );
        std::thread::yield_now();
    }
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    let raster = button(
        &app.declarative.runtime().scene().semantics_tree().unwrap(),
        "光栅",
    )
    .expect("mounted raster mode button");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: raster,
            action: eui::SemanticsAction::Activate,
        });
    let size = Vec2::new(1440., 900.);
    let frame = app.update(&eui::UiInputFrame::default(), size);
    app.process_frame(frame, size);
    assert!(
        app.project_controller
            .trace_recipe_preview_data(asset)
            .is_none()
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
}
fn frames(app: &mut CellEditor, asset: db::AssetId) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let size = Vec2::new(1440., 900.);
        let frame = app.update(&eui::UiInputFrame::default(), size);
        app.process_frame(frame, size);
        let project = app.project_controller.current_project_id().unwrap();
        let key = format!("{project}/{asset}");
        let visible_document = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.editor_documents.tabs, |widget| {
                let grid = widget
                    .as_any()
                    .downcast_ref::<eui_components::WorkbenchViewGrid>()
                    .unwrap()
                    .snapshot();
                grid.groups.iter().any(|group| {
                    Some(&group.key) == grid.active_group.as_ref()
                        && group.active_view.as_deref() == Some(key.as_str())
                })
            })
            .unwrap_or(false);
        #[cfg(feature = "pathtrace")]
        let chrome_ready = {
            fn enabled_trace(node: &eui::SemanticsNode) -> bool {
                node.enabled
                    && node.semantics.role == eui::SemanticsRole::Button
                    && matches!(
                        node.semantics.label.as_deref(),
                        Some("光追" | "光追 · 当前")
                    )
                    || node.children.iter().any(enabled_trace)
            }
            app.declarative
                .runtime()
                .scene()
                .semantics_tree()
                .as_ref()
                .is_some_and(enabled_trace)
        };
        #[cfg(not(feature = "pathtrace"))]
        let chrome_ready = true;
        if visible_document
            && chrome_ready
            && app.project_controller.active_document() == Some((asset, EditorKind::RenderRecipe))
            && !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
            && app
                .project_controller
                .render_recipe_author_frame(asset)
                .is_some_and(|frame| frame.author.is_some() && !frame.pending)
            && app.recipe_inspector.control_id("rr-exposure").is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "recipe UI not ready: {}",
            app.recipe_inspector.status_text()
        );
        std::thread::yield_now();
    }
}
#[test]
fn recipe_author_workbench_draft_cancel_atomic_apply_save_and_reopen() {
    let (dir, controller, asset) =
        crate::project_controller::tests::render_recipe_author_tests::fixture("RecipeWorkbench");
    let session = controller.application_run_source().unwrap().0;
    let before = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开渲染配方"));
    frames(&mut app, asset);
    app.show_author_hierarchy(EditorKind::RenderRecipe);
    assert_eq!(
        CellEditor::hierarchy_key(EditorKind::RenderRecipe),
        "project"
    );
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.activity_bar, |widget| widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .active_key()
                .map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("project")
    );
    let base = app
        .project_controller
        .cached_render_recipe_author(asset)
        .unwrap()
        .document
        .bytes
        .clone();
    let id = app.recipe_inspector.control_id("rr-exposure").unwrap();
    assert!(app.handle_recipe_author_action(&UiAction::new(id, UiActionKind::EditStarted)));
    for value in 0..32 {
        app.handle_recipe_author_action(
            &UiAction::new(id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(value as f64 / 10.)),
        );
        app.sync_recipe_author();
        assert_eq!(session.history_state().unwrap(), before);
        assert!(base.ptr_eq(
            &app.project_controller
                .cached_render_recipe_author(asset)
                .unwrap_or_else(||panic!("cached author lost: active={:?}, owner={:?}, gen={}, frame_error={:?}, inspector={}",app.project_controller.active_document(),app.recipe_author_ui.owner,app.recipe_author_ui.generation,app.project_controller.render_recipe_author_frame(asset).and_then(|frame|frame.error),app.recipe_inspector.status_text()))
                .document
                .bytes
        ));
    }
    app.handle_recipe_author_action(
        &UiAction::new(id, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(1.25)),
    );
    let cancel = app.recipe_inspector.control_id("rr-cancel").unwrap();
    app.handle_recipe_author_action(&UiAction::new(cancel, UiActionKind::Activated));
    assert_eq!(session.history_state().unwrap(), before);
    for name in ["rr-source", "rr-environment"] {
        let id = app.recipe_inspector.control_id(name).unwrap();
        assert!(app.handle_recipe_author_action(
            &UiAction::new(id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(eui::UiSelectionKey::Text("asset-0".into()))
                }
            )
        ));
    }
    let id = app.recipe_inspector.control_id("rr-exposure").unwrap();
    for (kind, value) in [
        (UiActionKind::EditStarted, UiActionValue::None),
        (UiActionKind::ValueChanged, UiActionValue::Number(1.25)),
        (UiActionKind::EditConfirmed, UiActionValue::Number(1.25)),
    ] {
        app.handle_recipe_author_action(&UiAction::new(id, kind).with_value(value));
    }
    let expected = app
        .recipe_inspector
        .preview_candidate()
        .unwrap()
        .definition
        .clone();
    let apply = app.recipe_inspector.control_id("rr-apply").unwrap();
    assert!(app.handle_recipe_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    app.recipe_inspector.cancel_draft(&mut app.declarative);
    frames(&mut app, asset);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    assert_eq!(
        cell_3d::render_recipe::RenderRecipeAsset::decode(
            &app.project_controller
                .cached_render_recipe_author(asset)
                .unwrap()
                .document
                .bytes
        )
        .unwrap()
        .definition(),
        expected
    );
    let outcome = app.project_controller.save_project();
    app.apply_project_outcome(outcome);
    frames(&mut app, asset);
    assert!(
        !app.project_controller
            .cached_render_recipe_author(asset)
            .unwrap()
            .document
            .dirty
    );
    let context = cell_storage::OperationContext::default();
    let published_revision = app
        .project_controller
        .cached_render_recipe_author(asset)
        .unwrap()
        .project_revision;
    let saved = pollster::block_on(crate::run_input::read_with_backoff(&context, || {
        session.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: published_revision,
                max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
            },
            context.clone(),
        )
    }))
    .unwrap();
    assert_eq!(
        app.project_controller.cached_render_recipe_author(asset),
        Some(&saved)
    );
    assert!(saved.saved_revision.is_some());
    app.set_theme(eui::Theme::default()).unwrap();
    drop(app);
    drop(session);
    let mut app = CellEditor::new();
    let initial =
        app.project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                dir.path()
                    .join("RecipeWorkbench.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    app.apply_project_outcome(initial);
    app.wait_for_project_task_for_test();
    let project = app.project_controller.current_project_id().unwrap();
    let initial = app.project_controller.open_document(project, asset);
    app.apply_project_outcome(initial);
    app.inspector_owner = InspectorOwner::Editor;
    frames(&mut app, asset);
    let restored = app
        .project_controller
        .cached_render_recipe_author(asset)
        .unwrap();
    assert!(!restored.document.dirty);
    assert_eq!(restored.saved_revision, saved.saved_revision);
    assert_eq!(restored.document.bytes, saved.document.bytes);
    assert_eq!(
        cell_3d::render_recipe::RenderRecipeAsset::decode(
            &app.project_controller
                .cached_render_recipe_author(asset)
                .unwrap()
                .document
                .bytes
        )
        .unwrap()
        .definition(),
        expected
    );
}

#[test]
fn recipe_preview_workbench_installs_author_draft_and_cancel_frozen_inputs() {
    let (_dir, mut controller, asset) =
        crate::project_controller::tests::render_recipe_author_tests::fixture("RecipePreviewHost");
    let request = crate::project_controller::tests::render_recipe_author_tests::request(
        &controller,
        asset,
        0.,
    );
    let initial = controller.apply_render_recipe_author(request);
    crate::project_controller::tests::drain_scene_tasks(&mut controller, initial);
    crate::project_controller::tests::render_recipe_author_tests::read(&mut controller, asset);
    let session = controller.application_run_source().unwrap().0;
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开配方预览"));
    fn preview(app: &mut CellEditor, asset: db::AssetId, phase: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
            if app.project_controller.recipe_preview_data(asset).is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Recipe {phase} frozen input did not install: {}; inspector={}, candidate={:?}",
                app.project_controller.recipe_preview_diagnostic(),
                app.recipe_inspector.status_text(),
                app.recipe_inspector.preview_candidate().map(|v| (
                    v.version,
                    v.lease,
                    v.kind,
                    v.generation
                ))
            );
            std::thread::yield_now();
        }
    }
    preview(&mut app, asset, "author");
    let before = session.history_state().unwrap();
    let author = app.project_controller.recipe_preview_data(asset).unwrap();
    assert_eq!(
        author.key().kind,
        asset_preview::render_recipe_inspector::RecipeCandidateKind::Author
    );
    let id = app.recipe_inspector.control_id("rr-exposure").unwrap();
    app.handle_recipe_author_action(&UiAction::new(id, UiActionKind::EditStarted));
    app.handle_recipe_author_action(
        &UiAction::new(id, UiActionKind::ValueChanged).with_value(UiActionValue::Number(1.)),
    );
    preview(&mut app, asset, "draft");
    let draft = app.project_controller.recipe_preview_data(asset).unwrap();
    assert!(std::sync::Arc::ptr_eq(author.model(), draft.model()));
    assert!(std::sync::Arc::ptr_eq(
        author.prepared_environment(),
        draft.prepared_environment()
    ));
    let stats = app.project_controller.recipe_preview_statistics().unwrap();
    assert_eq!(stats.descriptor_bytes, 0);
    assert_eq!(stats.payload_bytes_read, 0);
    assert!(stats.reused_prepared_environment);
    assert_eq!(stats.prefilter_runs, 0);
    assert_eq!(
        draft.key().kind,
        asset_preview::render_recipe_inspector::RecipeCandidateKind::Draft
    );
    assert_eq!(draft.definition().settings.output.exposure_ev, 1.);
    assert_eq!(session.history_state().unwrap(), before);
    app.handle_recipe_author_action(
        &UiAction::new(id, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(1.)),
    );
    let cancel = app.recipe_inspector.control_id("rr-cancel").unwrap();
    app.handle_recipe_author_action(&UiAction::new(cancel, UiActionKind::Activated));
    preview(&mut app, asset, "cancel");
    assert_eq!(
        app.project_controller
            .recipe_preview_data(asset)
            .unwrap()
            .key()
            .kind,
        asset_preview::render_recipe_inspector::RecipeCandidateKind::Author
    );
    assert_eq!(session.history_state().unwrap(), before);
}

#[test]
fn recipe_preview_workbench_clean_floating_model_and_hdr_preserve_author_refs() {
    use cell_3d::render_recipe::{RecipeEnvironment, RecipeSource, RenderRecipeAsset};
    let (_dir, mut controller, asset) =
        crate::project_controller::tests::render_recipe_author_tests::fixture("RecipeFloatingHost");
    let mut request = crate::project_controller::tests::render_recipe_author_tests::request(
        &controller,
        asset,
        0.,
    );
    let RecipeSource::Model { model } = &mut request.definition.source else {
        panic!("fixture needs real Model")
    };
    model.revision = None;
    let model_asset = model.asset;
    let RecipeEnvironment::Texture { texture, .. } = &mut request.definition.environment else {
        panic!("fixture needs real HDR")
    };
    texture.revision = None;
    let environment_asset = texture.asset;
    let expected = request.definition.clone();
    let initial = controller.apply_render_recipe_author(request);
    let results = crate::project_controller::tests::drain_scene_tasks(&mut controller, initial);
    assert!(
        results.iter().all(|result| result.error_code.is_none()),
        "{results:?}"
    );
    crate::project_controller::tests::render_recipe_author_tests::read(&mut controller, asset);
    let session = controller.application_run_source().unwrap().0;
    let catalog = session.current_catalog().unwrap();
    let model_revision = catalog.assets[&model_asset].current_revision.unwrap();
    let environment_revision = catalog.assets[&environment_asset].current_revision.unwrap();
    let author_bytes = controller
        .cached_render_recipe_author(asset)
        .unwrap()
        .document
        .bytes
        .clone();
    assert_eq!(
        RenderRecipeAsset::decode(&author_bytes)
            .unwrap()
            .definition(),
        expected
    );
    let history = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开浮动来源配方"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let data = loop {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        if let Some(data) = app.project_controller.recipe_preview_data(asset) {
            break data;
        }
        assert!(
            app.project_controller.recipe_preview_error(asset).is_none(),
            "clean floating Model/HDR typedData must install: {:?}",
            app.project_controller.recipe_preview_error(asset)
        );
        assert!(
            std::time::Instant::now() < deadline,
            "clean floating preview did not install"
        );
        std::thread::yield_now();
    };
    let observations = app.project_controller.recipe_busy_observations();
    let _ = std::fs::write(
        "/Volumes/App/codex/Cell-raytrace-qa/rt5/render-recipe-app/floating-busy-observations.txt",
        observations.join("\n"),
    );
    assert!(
        observations
            .iter()
            .all(|observation| observation.contains("active=Some")
                && observation.contains("RenderRecipe")
                && observation.contains("author_material=false")),
        "inactive Material author lane must not own Recipe session: {observations:?}"
    );
    assert_eq!(data.definition(), &expected);
    assert_eq!(
        data.model().root,
        cell_3d::projection::ResourceVersion {
            asset: model_asset,
            revision: model_revision
        }
    );
    assert_eq!(
        data.environment_snapshot().unwrap().root,
        cell_3d::projection::ResourceVersion {
            asset: environment_asset,
            revision: environment_revision
        }
    );
    assert!(
        matches!(data.key().environment,asset_preview::render_recipe_data::RecipePreviewEnvironmentKey::Texture{version,..} if version.asset==environment_asset&&version.revision==environment_revision)
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(
        app.project_controller
            .cached_render_recipe_author(asset)
            .unwrap()
            .document
            .bytes
            .as_ref(),
        author_bytes.as_ref()
    );
    assert_eq!(
        RenderRecipeAsset::decode(
            &app.project_controller
                .cached_render_recipe_author(asset)
                .unwrap()
                .document
                .bytes
        )
        .unwrap()
        .definition(),
        expected
    );
}
