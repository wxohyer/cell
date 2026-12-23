use super::*;

fn menu_item_point(widget: &dyn eui::Widget, label: &str) -> Option<Vec2> {
    if let Some(menu) = widget.as_any().downcast_ref::<eui::ContextMenu>()
        && menu.is_visible()
        && let Some(index) = menu.items().iter().position(|i| i.label == label)
    {
        assert!(menu.items()[index].enabled, "disabled {label}");
        let rect = menu.item_bounds(index).unwrap();
        return Some((rect.min + rect.max) * 0.5);
    }
    let mut found = None;
    widget.visit_children(&mut |child| {
        if found.is_none() {
            found = menu_item_point(child, label);
        }
    });
    found
}

fn click_context_item(app: &mut CellEditor, point: Vec2, label: &str) -> UiInputCollector {
    let mut c = UiInputCollector::default();
    c.pointer_moved(point);
    c.secondary_pressed();
    input(app, &mut c);
    c.secondary_released();
    input(app, &mut c);
    let p = menu_item_point(app.declarative.runtime().scene().root(), label).expect("menu item");
    c.pointer_moved(p);
    input(app, &mut c);
    c.primary_pressed();
    input(app, &mut c);
    c.primary_released();
    input(app, &mut c);
    // 同一坐标的空闲帧，不补一个会意外唤醒场景的 Move/Leave。
    input(app, &mut c);
    c
}

fn type_rename(app: &mut CellEditor, mut c: UiInputCollector, text: &str) {
    let scene = app.declarative.runtime().scene();
    let focus = scene.focused_widget().expect("focus after context rename");
    assert!(
        scene
            .with_widget(focus, |w| w.as_any().is::<eui::TextInput>())
            .unwrap(),
        "focus is {focus:?}"
    );
    c.insert_text(text);
    input(app, &mut c);
    c.key_input(input::UiInputKey::Enter, true, false);
    input(app, &mut c);
    c.key_input(input::UiInputKey::Enter, false, false);
    input(app, &mut c);
    settle(app, None);
}

fn project_point(app: &CellEditor, asset: db::AssetId) -> Vec2 {
    let rect = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.project_browser, |w| {
            let b = w.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            b.entry_bounds(&ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: asset.to_string(),
            })
        })
        .flatten()
        .expect("visible asset");
    (rect.min + rect.max) * 0.5
}
#[test]
fn project_menu_rename_focuses_inline_input_with_stationary_pointer() {
    let (_temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    let p = project_point(&editor, asset);
    let c = click_context_item(&mut editor, p, "重命名");
    type_rename(&mut editor, c, "ByMenu.eui");
    assert_eq!(
        editor
            .project_controller
            .model()
            .items
            .iter()
            .find(|it| it.key == asset.to_string())
            .unwrap()
            .label,
        "ByMenu.eui"
    );
    editor.request_project_browser_focus();
    input(&mut editor, &mut UiInputCollector::default());
    assert!(
        editor
            .project_controller
            .resource_history()
            .unwrap()
            .undo
            .is_some()
    );
    assert!(
        editor
            .history_command_title(crate::command::CellEditorCommand::Undo)
            .contains("重命名")
    );
    assert!(editor.execute_command_id(crate::command::CellEditorCommand::Undo.id()));
    settle(&mut editor, None);
    assert_ne!(
        editor
            .project_controller
            .model()
            .items
            .iter()
            .find(|it| it.key == asset.to_string())
            .unwrap()
            .label,
        "ByMenu.eui"
    );
    editor.request_project_browser_focus();
    input(&mut editor, &mut UiInputCollector::default());
    assert!(editor.execute_command_id(crate::command::CellEditorCommand::Redo.id()));
    settle(&mut editor, None);
    assert_eq!(
        editor
            .project_controller
            .model()
            .items
            .iter()
            .find(|it| it.key == asset.to_string())
            .unwrap()
            .label,
        "ByMenu.eui"
    );
}
#[test]
fn project_menu_delete_retires_the_active_document() {
    let (_temp, mut editor, asset) = fixture(ProjectAssetTemplate::Ui);
    let p = project_point(&editor, asset);
    click_context_item(&mut editor, p, "删除");
    settle(&mut editor, None);
    let notice = super::super::application_run_tests::project_notice(&editor, "editor-operation");
    assert!(
        notice.is_none(),
        "accepted deletion showed an error: {notice:?}"
    );
    assert!(editor.project_controller.active_document().is_none());
    assert!(
        !editor
            .project_controller
            .model()
            .items
            .iter()
            .any(|it| it.key == asset.to_string())
    );
    let trash = editor.trash_native_items();
    assert_eq!(trash.len(), 1);
    let actions = trash[0].children.as_ref().unwrap();
    let restore = &actions[0].command;
    let purge = &actions[2].command;
    assert!(editor.execute_command_id(purge));
    assert_eq!(editor.project_controller.resource_trash().len(), 1);
    assert!(editor.execute_command_id(restore));
    settle(&mut editor, None);
    assert!(editor.project_controller.resource_trash().is_empty());
    assert!(
        editor
            .project_controller
            .model()
            .items
            .iter()
            .any(|it| it.key == asset.to_string())
    );
    assert!(!editor.execute_command_id(restore));
}
#[cfg(unix)]
#[test]
fn effect_logic_tree_menu_renames_only_the_inline_node() {
    let (_temp, mut editor, _) = super::super::blueprint_tests::fixture();
    let effect = super::super::blueprint_tests::create_asset(
        &mut editor,
        ProjectAssetTemplate::ParticleSystem,
    );
    super::super::spatial_logic_tests::open(&mut editor, effect);
    super::super::spatial_logic_tests::click_logic(&mut editor);
    let context = editor.project_controller.blueprint_edit_context().unwrap();
    assert_eq!(context.asset, effect);
    editor.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(150., 80.),
        },
    });
    super::super::blueprint_tests::settle(&mut editor, None);
    let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
    let key = snapshot.document.nodes[0].id.to_string();
    let revision = snapshot.document_revision;
    let kind = HierarchyKind::Blueprint;
    expand_all(&mut editor, kind);
    let point = tree_point(&editor, kind, &key, 0.5);
    let c = click_context_item(&mut editor, point, "重命名");
    type_rename(&mut editor, c, "InsideEffect");
    let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.asset, effect);
    assert_eq!(snapshot.document_revision, revision + 1);
    assert_eq!(
        tree(&editor, kind, |tree| node(tree.roots(), &key)
            .unwrap()
            .label
            .clone()),
        "InsideEffect"
    );
}

#[test]
fn hierarchy_menu_rename_focuses_inline_input_with_stationary_pointer() {
    for (template, kind) in [
        (ProjectAssetTemplate::Ui, HierarchyKind::Ui),
        (ProjectAssetTemplate::Blueprint, HierarchyKind::Blueprint),
        (ProjectAssetTemplate::Scene, HierarchyKind::Scene),
    ] {
        let (_temp, mut editor, _) = fixture(template);
        let key = match kind {
            HierarchyKind::Ui => ui_node(&mut editor, "Label", None).to_string(),
            HierarchyKind::Scene => scene_entity(&mut editor).to_string(),
            HierarchyKind::Blueprint => editor
                .project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .nodes[0]
                .id
                .to_string(),
        };
        expand_all(&mut editor, kind);
        let p = tree_point(&editor, kind, &key, 0.5);
        let c = click_context_item(&mut editor, p, "重命名");
        type_rename(&mut editor, c, "ByMenu");
        assert_eq!(
            tree(&editor, kind, |tree| node(tree.roots(), &key)
                .unwrap()
                .label
                .clone()),
            "ByMenu"
        );
    }
}

#[cfg(unix)]
fn emitter_row(editor: &CellEditor) -> (Vec2, String) {
    let tree = editor.particle_workbench.hierarchy_tree_id_for_test();
    let scene = editor.declarative.runtime().scene();
    let (id, name) = scene
        .with_widget(tree, |w| {
            let tree = w.as_any().downcast_ref::<TreeView>().unwrap();
            let item = tree
                .roots()
                .iter()
                .flat_map(|row| &row.children)
                .find(|row| row.key.starts_with("emitter:"))
                .expect("emitter");
            (item.id, item.label.clone())
        })
        .unwrap();
    let semantics = scene.semantics_tree().unwrap();
    let rect = semantics.find(id).expect("visible emitter").bounds;
    ((rect.min + rect.max) * 0.5, name)
}

#[cfg(unix)]
fn check_emitter_menu(editor: &mut CellEditor) {
    assert!(editor.show_particle_hierarchy());
    settle(editor, None);
    let (point, name) = emitter_row(editor);
    let mut c = click_context_item(editor, point, "重命名");
    c.insert_text("Discarded");
    input(editor, &mut c);
    c.key_input(input::UiInputKey::Escape, true, false);
    input(editor, &mut c);
    c.key_input(input::UiInputKey::Escape, false, false);
    input(editor, &mut c);
    settle(editor, None);
    assert!(!editor.particle_workbench.has_open_draft());
    let (point, after) = emitter_row(editor);
    assert_eq!(after, name);
    let c = click_context_item(editor, point, "重命名");
    type_rename(editor, c, "SelectedEmitter");
    assert_eq!(emitter_row(editor).1, "SelectedEmitter");
    assert!(editor.particle_workbench.has_open_draft());
}

#[cfg(unix)]
#[test]
fn particle_hierarchy_menu_esc_cancels_enter_only_opens_a_draft() {
    let (_temp, mut editor, _) = super::super::blueprint_tests::fixture();
    let effect = super::super::blueprint_tests::create_asset(
        &mut editor,
        ProjectAssetTemplate::ParticleSystem,
    );
    super::super::spatial_logic_tests::open(&mut editor, effect);
    check_emitter_menu(&mut editor);
}

#[test]
fn project_menu_delete_preserves_main_entry_and_reports_rejection() {
    let (_temp, mut editor, asset) = fixture(ProjectAssetTemplate::Blueprint);
    let outcome =
        editor
            .project_controller
            .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: asset.to_string(),
            }]);
    settle(&mut editor, Some(outcome));
    let before = editor.project_controller.document_state_for_test();
    let point = project_point(&editor, asset);
    click_context_item(&mut editor, point, "删除");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while editor.project_controller.has_pending_operation() {
        input(&mut editor, &mut UiInputCollector::default());
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(editor.project_controller.document_state_for_test(), before);
    assert_eq!(
        editor.project_controller.active_document().unwrap().0,
        asset
    );
    let notice = super::super::application_run_tests::project_notice(&editor, "editor-operation")
        .expect("protected deletion must not be silent");
    assert!(notice.2.contains("入口"), "{notice:?}");
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
#[test]
fn project_menu_imports_fx_through_unified_picker() {
    use cell_project::ProjectDomainAdapter;

    let (temp, mut editor, ui) = fixture(ProjectAssetTemplate::Ui);
    let path = temp.path().join("Menu Sparks.fx");
    let bytes = scene_editor::EffectAdapter::new()
        .create_document(ui)
        .unwrap();
    std::fs::write(&path, bytes).unwrap();
    editor
        .package_picker
        .select_import_files_for_test(vec![path]);
    import_from_project_menu(&mut editor, ui);
    let catalog = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let imported = catalog
        .assets
        .values()
        .filter(|asset| {
            asset.path.as_str() == "Menu Sparks.fx"
                && asset.kind == scene_editor::effect_asset_kind()
        })
        .count();
    assert_eq!(
        imported,
        1,
        "descriptor must import once beside the clicked leaf: {:?}; {:?}",
        catalog
            .assets
            .values()
            .map(|asset| &asset.path)
            .collect::<Vec<_>>(),
        super::super::application_run_tests::project_notice(&editor, "editor-operation"),
    );
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
fn import_from_project_menu(editor: &mut CellEditor, asset: db::AssetId) {
    let point = project_point(editor, asset);
    let mut pointer = click_context_item(editor, point, "导入资源…");
    assert!(
        editor.package_picker.test_import_selection_consumed(),
        "context action did not reach the picker: {:?}",
        super::super::application_run_tests::project_notice(editor, "editor-operation"),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while editor.package_picker.is_pending() {
        input(editor, &mut pointer);
        assert!(
            std::time::Instant::now() < deadline,
            "resource picker did not deliver"
        );
        std::thread::yield_now();
    }
    settle(editor, None);
}
#[cfg(all(unix, not(target_arch = "wasm32")))]
#[test]
fn project_menu_imports_glb_through_unified_picker() {
    let (temp, mut editor, ui) = fixture(ProjectAssetTemplate::Ui);
    let before = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let path = temp.path().join("Menu Cube.glb");
    std::fs::write(
        &path,
        include_bytes!("../../fixtures/two-material-cube.glb"),
    )
    .unwrap();
    editor
        .package_picker
        .select_import_files_for_test(vec![path]);
    import_from_project_menu(&mut editor, ui);
    let catalog = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let imported = catalog
        .assets
        .values()
        .filter(|asset| !before.assets.contains_key(&asset.id))
        .collect::<Vec<_>>();
    let source = imported
        .iter()
        .find(|asset| {
            asset.kind == db::AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
                && asset.display_name == "Menu Cube.glb source"
        })
        .unwrap_or_else(|| {
            panic!(
                "source record not committed: {:?}; {:?}",
                imported
                    .iter()
                    .map(|asset| (&asset.display_name, &asset.path))
                    .collect::<Vec<_>>(),
                super::super::application_run_tests::project_notice(&editor, "editor-operation"),
            )
        });
    let (folder, leaf) = source
        .path
        .as_str()
        .rsplit_once('/')
        .expect("one completed import group");
    assert_eq!(leaf, "source.cellimport");
    let sibling = |kind| {
        imported.iter().any(|asset| {
            asset.kind == kind
                && asset
                    .path
                    .as_str()
                    .rsplit_once('/')
                    .is_some_and(|(parent, _)| parent == folder)
        })
    };
    assert!(sibling(db::AssetKind::Model));
    assert!(sibling(db::AssetKind::Prefab));
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
#[test]
fn project_menu_requires_explicit_raw_fx_bindings_before_import() {
    use eui::{Select, UiAction};
    let (temp, mut editor, ui) = fixture(ProjectAssetTemplate::Ui);
    // Loose PNGs are Image resources, which are not Effect Texture descriptors.
    // Go through the real GLB import to create the correct resource kind.
    let texture = editor.project_controller.scene_import_glb(
        crate::ui::scene_tests::particle_acceptance_tests::checker_glb(),
        "alias-source.glb".into(),
    );
    settle(&mut editor, Some(texture));
    let before = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    assert!(
        before
            .assets
            .values()
            .any(|a| a.kind == db::AssetKind::Texture)
    );

    let path = temp.path().join("Aliased Effect.fx");
    std::fs::write(
        &path,
        include_bytes!("../../../../three_d/src/effects/fixtures/engine.fx"),
    )
    .unwrap();
    editor
        .package_picker
        .select_import_files_for_test(vec![path.clone()]);
    import_from_project_menu(&mut editor, ui);
    assert!(editor.effect_alias_import.is_some());
    let next = editor.ids.effect_alias_next;
    let choice = editor.ids.effect_alias_choice;
    assert!(
        editor.handle_effect_alias_import_action(&UiAction::new(next, UiActionKind::Activated))
    );
    assert!(!editor.project_controller.has_pending_operation());
    assert_eq!(
        editor
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .len(),
        before.assets.len()
    );
    let cancel = editor.ids.effect_alias_cancel;
    assert!(
        editor.handle_effect_alias_import_action(&UiAction::new(cancel, UiActionKind::Activated))
    );
    assert!(editor.effect_alias_import.is_none());
    assert_eq!(
        editor
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .len(),
        before.assets.len()
    );

    editor
        .package_picker
        .select_import_files_for_test(vec![path]);
    import_from_project_menu(&mut editor, ui);
    for _ in 0..3 {
        editor
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(choice, |w| {
                let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
                assert_eq!(select.selected(), None);
                assert_eq!(select.options().len(), 1);
                select.set_selected(Some(0));
            })
            .unwrap();
        assert!(
            editor.handle_effect_alias_import_action(&UiAction::new(next, UiActionKind::Activated))
        );
    }
    assert!(editor.effect_alias_import.is_none());
    settle(&mut editor, None);
    let after = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    assert_eq!(after.assets.len(), before.assets.len() + 1);
    assert!(
        after
            .assets
            .values()
            .any(|a| a.path.as_str() == "Aliased Effect.fx")
    );
}
