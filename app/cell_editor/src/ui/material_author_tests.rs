use super::*;
use eui::UiAction;
use std::sync::Arc;

#[test]
fn material_open_hides_unused_hierarchy_and_scene_can_restore_it() {
    let mut app = CellEditor::new();
    app.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::PrimarySideBar, true));
    app.show_hierarchy(EditorKind::Material);
    app.with_workbench_mut(|w| {
        assert!(!w.layout_state().primary_side_bar_visible);
        assert!(w.layout_state().panel_visible);
    });
    app.show_hierarchy(EditorKind::Scene);
    app.with_workbench_mut(|w| assert!(w.layout_state().primary_side_bar_visible));
}

#[test]
fn material_open_keeps_project_visible_after_user_moves_it_to_primary_sidebar() {
    let mut app = CellEditor::new();
    let (_, host_id, container) = app.tool_view_owner("project").unwrap();
    let page = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap()
                .take_page(&container)
                .unwrap()
        })
        .unwrap();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.primary_side_bar, |widget| {
            let host = widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap();
            assert!(host.insert_page(host.pages().len(), page));
            host.set_active_key("scene-hierarchy-view");
        });
    app.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::Panel, false));
    app.show_hierarchy(EditorKind::Material);
    assert_eq!(
        app.tool_view_owner("project").unwrap().0,
        WorkbenchRegion::PrimarySideBar
    );
    app.with_workbench_mut(|w| assert!(w.layout_state().primary_side_bar_visible));
    assert!(app.project_browser_surface_visible());
    app.show_hierarchy(EditorKind::Scene);
    app.with_workbench_mut(|w| assert!(w.layout_state().primary_side_bar_visible));
}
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
        app.inspector_host
            .material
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
        .inspector_host
        .material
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
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(session.history_state().unwrap(), before);
    let id = app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .unwrap();
    for (kind, value) in [
        (UiActionKind::EditStarted, UiActionValue::None),
        (UiActionKind::ValueChanged, UiActionValue::Number(0.31)),
        (UiActionKind::EditConfirmed, UiActionValue::Number(0.31)),
    ] {
        assert!(app.handle_material_author_action(&UiAction::new(id, kind).with_value(value)));
    }
    let metallic_id = app
        .inspector_host
        .material
        .control_id("ma-author-metallic")
        .unwrap();
    let apply = app
        .inspector_host
        .material
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    app.inspector_host
        .material
        .cancel_draft(&mut app.declarative);
    app.wait_for_project_task_for_test();
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1,
        "{}; pending={}",
        app.inspector_host.material.status_text(),
        app.project_controller.has_pending_operation(),
    );
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Material))
    );
    assert!(
        app.inspector_host
            .material
            .control_id("ma-author-roughness")
            .is_some()
    );
    assert_eq!(
        app.inspector_host.material.control_id("ma-author-metallic"),
        Some(metallic_id),
        "accepting roughness must preserve the neighboring editor"
    );
    app.set_theme(eui::Theme::default()).unwrap();
}
#[test]
fn material_workbench_frames_resume_author_preview_after_apply_save_and_history() {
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
                && !app.project_controller.has_pending_publication()
                && !app.project_controller.has_pending_author_operation()
                && !app.material_overlay.inspector_pending
                && app
                    .inspector_host
                    .material
                    .preview_candidate()
                    .is_some_and(|c| c.version.asset == asset)
                && app
                    .project_controller
                    .author_material_preview_input(asset)
                    .is_some()
                && app.editor_documents.material_preview_ready(asset)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Workbench did not install the author preview; inspector={}",
                app.inspector_host.material.status_text()
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    frames(&mut app, asset);
    let id = app
        .inspector_host
        .material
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
        .inspector_host
        .material
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    frames(&mut app, asset);
    let result = app.project_controller.save_project();
    app.apply_project_outcome(result);
    frames(&mut app, asset);
    let data = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    assert!(
        matches!(data.source.baseline_metadata().unwrap().model, cell_3d::asset::MaterialModel::Pbr { roughness, .. } if roughness == 0.45),
        "model={:?}, Inspector={}, candidate={:?}",
        data.source.baseline_metadata().unwrap().model,
        app.inspector_host.material.status_text(),
        app.inspector_host.material.preview_candidate()
    );
}

#[test]
fn full_material_workbench_alpha_draft_uses_sealed_input_and_cancel_restores_author() {
    use asset_preview::material_data::MaterialPreviewSource;
    use asset_preview::material_overlay::MaterialPreviewSourceKind as Kind;
    let (_dir, controller, asset) =
        crate::project_controller::tests::material_author_tests::fixture("FullMaterialAlphaDraft");
    let session = controller.application_run_source().unwrap().0;
    let original = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    fn settle(app: &mut CellEditor, asset: db::AssetId, kind: Kind) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
            if app
                .editor_documents
                .material_preview_source_status(asset)
                .is_some_and(|s| s.eligible && s.kind == kind)
                && app.editor_documents.material_preview_ready(asset)
            {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{}; draft_error={:?}; source={:?}",
                app.inspector_host.material.status_text(),
                app.project_controller.material_draft_preview_error(asset),
                app.editor_documents.material_preview_source_status(asset)
            );
            std::thread::yield_now();
        }
    }
    settle(&mut app, asset, Kind::Author);
    assert!(
        app.inspector_host
            .material
            .control_id("ma-author-apply")
            .is_some()
    );
    let author = app
        .project_controller
        .author_material_preview_input(asset)
        .unwrap();
    assert!(matches!(author.source, MaterialPreviewSource::Author(_)));
    let alpha = app
        .inspector_host
        .material
        .control_id("ma-author-alpha")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(alpha, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(eui::UiSelectionKey::Text("mask".into()))
            }
        )
    ));
    let double = app
        .inspector_host
        .material
        .control_id("ma-author-double-sided")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(double, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true))
    ));
    settle(&mut app, asset, Kind::Draft);
    let ready = app
        .project_controller
        .material_draft_preview_input(asset)
        .unwrap();
    let candidate = app
        .inspector_host
        .material
        .definition_preview_candidate()
        .unwrap();
    assert_eq!(ready.candidate(), &candidate);
    assert!(candidate.definition.double_sided);
    assert!(matches!(
        candidate.definition.alpha,
        cell_3d::asset::AlphaMode::Mask { .. }
    ));
    assert!(Arc::ptr_eq(ready.begin_input().unwrap(), &author));
    let root = ready.frozen().anchor().clone();
    let dependencies = ready.frozen().dependencies().clone();
    assert_eq!(session.history_state().unwrap(), original);
    let roughness = app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .unwrap();
    assert!(
        app.handle_material_author_action(&UiAction::new(roughness, UiActionKind::EditStarted))
    );
    for n in 0..32 {
        assert!(
            app.handle_material_author_action(
                &UiAction::new(roughness, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(0.2 + n as f64 * 0.01))
            )
        );
        let next = app
            .project_controller
            .material_draft_preview_input(asset)
            .unwrap();
        assert!(Arc::ptr_eq(&root, next.frozen().anchor()));
        assert!(Arc::ptr_eq(&dependencies, next.frozen().dependencies()));
        assert_eq!(session.history_state().unwrap(), original);
    }
    let cancel = app
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    settle(&mut app, asset, Kind::Author);
    assert!(
        app.project_controller
            .material_draft_preview_input(asset)
            .is_none()
    );
    assert_eq!(session.history_state().unwrap(), original);
}

#[test]
fn full_material_workbench_optics_alpha_and_double_sided_confirm_once_and_reopen() {
    use cell_3d::asset::{AlphaMode, AssetData, AssetDocument};
    use cell_project::{ProjectAccessMode, ProjectAuthorDocumentRequest};
    let (dir, controller, asset) = crate::project_controller::tests::material_author_tests::fixture(
        "FullMaterialWorkbenchOptics",
    );
    let session = controller.application_run_source().unwrap().0;
    let original = session.history_state().unwrap();
    let mut app = CellEditor::new();
    app.project_controller = controller;
    app.inspector_owner = InspectorOwner::Editor;
    app.apply_project_outcome(crate::scene_ui::status("打开材质"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app
        .inspector_host
        .material
        .control_id("ma-author-roughness")
        .is_none()
        || app
            .project_controller
            .material_definition_frame(asset)
            .is_none_or(|f| f.base.pending || !f.base.writable || f.baseline.is_none())
    {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            app.inspector_host.material.status_text()
        );
        std::thread::yield_now();
    }
    let reflection = app
        .inspector_host
        .material
        .control_id("ma-group-reflection-toggle")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(reflection, UiActionKind::Expanded).with_value(UiActionValue::Expansion {
            key: "reflection".into(),
            active_keys: vec!["reflection".into()]
        })
    ));
    fn number(app: &mut CellEditor, key: &str, value: f64) {
        let id = app.inspector_host.material.control_id(key).unwrap();
        for (kind, value) in [
            (UiActionKind::EditStarted, UiActionValue::None),
            (UiActionKind::ValueChanged, UiActionValue::Number(value)),
            (UiActionKind::EditConfirmed, UiActionValue::Number(value)),
        ] {
            assert!(app.handle_material_author_action(&UiAction::new(id, kind).with_value(value)));
        }
    }
    number(&mut app, "ma-author-ior", 2.5);
    number(&mut app, "ma-author-specular-weight", 0.3);
    let alpha = app
        .inspector_host
        .material
        .control_id("ma-author-alpha")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(alpha, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(eui::UiSelectionKey::Text("mask".into()))
            }
        )
    ));
    number(&mut app, "ma-author-cutoff", 0.25);
    let double = app
        .inspector_host
        .material
        .control_id("ma-author-double-sided")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(double, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true))
    ));
    assert_eq!(
        session.history_state().unwrap(),
        original,
        "all fields are only Draft"
    );
    let cancel = app
        .inspector_host
        .material
        .control_id("ma-author-cancel")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(cancel, UiActionKind::Activated)));
    assert_eq!(session.history_state().unwrap(), original);
    number(&mut app, "ma-author-ior", 2.5);
    number(&mut app, "ma-author-specular-weight", 0.3);
    let alpha = app
        .inspector_host
        .material
        .control_id("ma-author-alpha")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(alpha, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(eui::UiSelectionKey::Text("mask".into()))
            }
        )
    ));
    number(&mut app, "ma-author-cutoff", 0.25);
    let double = app
        .inspector_host
        .material
        .control_id("ma-author-double-sided")
        .unwrap();
    assert!(app.handle_material_author_action(
        &UiAction::new(double, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true))
    ));
    let apply = app
        .inspector_host
        .material
        .control_id("ma-author-apply")
        .unwrap();
    assert!(app.handle_material_author_action(&UiAction::new(apply, UiActionKind::Activated)));
    app.wait_for_project_task_for_test();
    assert_eq!(
        session.history_state().unwrap().undo_len,
        original.undo_len + 1,
        "{}; candidate={:?}; baseline={:?}",
        app.inspector_host.material.status_text(),
        app.inspector_host.material.preview_candidate(),
        app.project_controller.material_definition_baseline(asset),
    );
    let project = session.manifest().project_id;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let author = loop {
        let _ = app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        if let Some(author) = app
            .project_controller
            .cached_material_author(asset)
            .filter(|a| a.document.dirty && a.document.revision == 1)
        {
            break author.clone();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "confirmed Author projection did not settle"
        );
        std::thread::yield_now();
    };
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!();
    };
    let cell_3d::asset::MaterialModel::Pbr { extensions, .. } = &material.model else {
        panic!();
    };
    assert_eq!(extensions.ior, 2.5);
    assert_eq!(extensions.specular_weight, 0.3);
    assert_eq!(material.alpha, AlphaMode::Mask { cutoff: 0.25 });
    assert!(material.double_sided);
    let saved = app.project_controller.save_project();
    app.apply_project_outcome(saved);
    app.wait_for_project_task_for_test();
    drop(app);
    drop(session);
    let provider = cell_project::DesktopProjectStoreProvider::new();
    let reopened = pollster::block_on(
        crate::project_controller::document_project::open_v3_session(
            &provider,
            cell_project::ProjectLocator::DesktopPath(
                dir.path().join("FullMaterialWorkbenchOptics.cell"),
            ),
            ProjectAccessMode::ReadOnly,
        ),
    )
    .unwrap();
    reopened
        .register_domain_adapter(std::sync::Arc::new(
            scene_editor::ThreeDResourceAdapter::new(),
        ))
        .unwrap();
    let revision = cell_project::ProjectRevision::new(
        reopened.current_explorer_snapshot().unwrap().generation,
    );
    let reopened_author = pollster::block_on(reopened.read_author_document(
        ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: revision,
            max_bytes: 1024 * 1024,
        },
        cell_storage::OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(
        author.document.bytes.as_slice(),
        reopened_author.document.bytes.as_slice()
    );
}

/// Runs the real Workbench opening route against a caller-selected, read-only
/// project. This measures CPU/input readiness; native GPU pixels are checked separately.
#[test]
#[ignore = "requires CELL_MATERIAL_QA_PROJECT pointing to a controlled imported project"]
fn material_click_first_preview_readiness_on_imported_project() {
    let path = std::env::var("CELL_MATERIAL_QA_PROJECT").expect("controlled QA project path");
    let mut app = CellEditor::new();
    app.project_controller.set_user_state_root_for_test(
        std::path::Path::new(&path)
            .parent()
            .unwrap()
            .join("timing-user-state"),
    );
    let opened = app.project_controller.open_project_path_with_access(
        std::path::Path::new(&path),
        "材质首帧验收",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    assert!(opened.error_code.is_none(), "{opened:?}");
    app.apply_project_outcome(opened);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
        if app.project_controller.has_open_project()
            && !app.project_controller.has_pending_operation()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "QA project did not open"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let materials: Vec<_> = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .filter(|(_, _, kind)| *kind == EditorKind::Material)
        .collect();
    assert!(!materials.is_empty());
    let mut slow = Vec::new();
    let mut preview_first = 0;
    for (asset, name, _) in &materials {
        let started = std::time::Instant::now();
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        });
        eprintln!(
            "MATERIAL_DISPATCH {} {}ms",
            name,
            started.elapsed().as_millis()
        );
        loop {
            app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
            if name == "M01_Cast_Aluminium" || name == "M01_Cast_Aluminium__AO_Housing" {
                eprintln!(
                    "MATERIAL_FRAME {} {}ms author={} source={} inspector_pending={} ready_frame={:?} frame={}",
                    name,
                    started.elapsed().as_millis(),
                    app.project_controller
                        .cached_material_author(*asset)
                        .is_some(),
                    app.project_controller
                        .author_material_preview_input(*asset)
                        .is_some(),
                    app.material_overlay.inspector_pending,
                    app.material_overlay.preview_ready_frame,
                    app.material_overlay.frame_index
                );
            }
            if app.editor_documents.material_preview_ready(*asset)
                && app
                    .editor_documents
                    .material_preview_source_status(*asset)
                    .is_some_and(|s| s.eligible)
            {
                break;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(10),
                "material {name} stuck: {}",
                app.inspector_host.material.status_text()
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if app.material_overlay.preview_ready_frame.is_some() {
            assert!(
                app.material_overlay.inspector_pending,
                "ready source must precede the deferred advanced Inspector"
            );
            assert!(
                app.inspector_host.material.preview_candidate().is_none(),
                "old Inspector must retire while the current material is previewed"
            );
            preview_first += 1;
        }
        eprintln!(
            "MATERIAL_READY {} {}ms",
            name,
            started.elapsed().as_millis()
        );
        if started.elapsed() >= std::time::Duration::from_secs(1) {
            slow.push((name.clone(), started.elapsed().as_millis()));
        }
        // The following frames must also finish the advanced Inspector without
        // requiring a mouse movement to wake it or retaining the prior asset.
        while !app
            .inspector_host
            .material
            .preview_candidate()
            .is_some_and(|c| c.version.asset == *asset)
        {
            assert!(
                app.needs_continuous_redraw(),
                "deferred Inspector lost its wake-up"
            );
            app.update(&eui::UiInputFrame::default(), Vec2::new(1440., 900.));
            assert!(
                started.elapsed() < std::time::Duration::from_secs(10),
                "Inspector did not finish for {name}: pending={} ready_frame={:?} frame={} status={}",
                app.material_overlay.inspector_pending,
                app.material_overlay.preview_ready_frame,
                app.material_overlay.frame_index,
                app.inspector_host.material.status_text()
            );
        }
        eprintln!(
            "MATERIAL_INSPECTOR_READY {} {}ms",
            name,
            started.elapsed().as_millis()
        );
    }
    assert!(
        preview_first > 0,
        "no cold preview exercised the preview-first frames"
    );
    assert!(
        slow.is_empty(),
        "materials missed first-preview bound: {slow:?}"
    );
}
