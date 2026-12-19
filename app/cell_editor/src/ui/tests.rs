//! Integration regressions for the production Host; no parallel author model.
#[test]
fn workbench_caches_shell_activity_bar_sidebars_and_project_panel() {
    use super::*;
    let app = CellEditor::new();
    let policies = app.declarative.output().surface_policies();
    assert_eq!(policies.len(), 5);
    for owner in [
        app.ids.workbench,
        app.ids.activity_bar,
        app.ids.primary_side_bar,
        app.ids.secondary_side_bar,
        app.ids.panel,
    ] {
        assert!(policies.contains(&(owner, eui::UiSurfacePolicy::Cached)));
    }
}

#[test]
fn mac_title_bar_layout_controls_are_interactive_not_window_drag_hits() {
    use super::*;
    use eui_winit::PlatformKind;

    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::MacOs));
    let size = Vec2::new(1600.0, 1000.0);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .update(size, eui::UiInput::default());

    for position in [
        Vec2::new(86.0, 17.0),
        Vec2::new(1551.0, 17.0),
        Vec2::new(1579.0, 17.0),
    ] {
        assert_eq!(
            app.window_chrome_hit_test(position, size),
            WindowChromeHitTest::InteractiveTitleBar,
        );
    }
    assert_eq!(
        app.window_chrome_hit_test(Vec2::new(54.0, 17.0), size),
        WindowChromeHitTest::Client,
    );
    assert_eq!(
        app.window_chrome_hit_test(Vec2::new(1200.0, 17.0), size),
        WindowChromeHitTest::DragRegion,
    );
}

#[test]
fn editor_title_bar_uses_compact_workbench_height() {
    use super::*;
    let mut app = CellEditor::new();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .update(Vec2::new(1440., 900.), eui::UiInput::default());
    let height = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |w| {
            w.as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .region_bounds(WorkbenchRegion::TitleBar)
                .height()
        })
        .unwrap();
    assert_eq!(height, 35.);
}

#[test]
fn inspector_pages_fill_secondary_sidebar_without_outer_gutter() {
    use super::*;
    use eui::Widget;

    let mut app = CellEditor::new();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .update(Vec2::new(1600.0, 1000.0), eui::UiInput::default());
    let id = app
        .declarative
        .output()
        .id("scene-properties-tabs")
        .unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let tabs = widget.as_any().downcast_ref::<eui::TabView>().unwrap();
            assert_eq!(tabs.style().outer_padding, Vec2::ZERO);
            assert_eq!(tabs.style().content_padding, Vec2::ZERO);
            assert_eq!(tabs.content_bounds(), tabs.bounds());
        })
        .unwrap();
}

#[test]
fn model_import_completion_keeps_an_accessible_message_after_bindings() {
    use super::*;
    let mut app = CellEditor::new();
    let id = app
        .declarative
        .output()
        .id("project-import-messages")
        .unwrap();
    app.scene_import_feedback_pending = true;
    app.apply_project_outcome(ProjectControllerOutcome {
        status: "导入 glTF · Revision 3".into(),
        scene_import_completed: true,
        ..Default::default()
    });
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let host = widget
                .as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap();
            let item = host.message.items().back().unwrap();
            assert_eq!(item.kind(), eui::MessageKind::Success);
            assert_eq!(item.content(), "3D 资源导入完成，已加入项目文件夹");
            assert_eq!(item.remaining(), None);
        })
        .unwrap();

    app.scene_import_feedback_pending = true;
    app.apply_project_outcome(ProjectControllerOutcome {
        status: "模型描述无效".into(),
        scene_import_completed: true,
        error_code: Some(crate::project_controller::ProjectControllerErrorCode::Import),
        ..Default::default()
    });
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let host = widget
                .as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap();
            let item = host.message.items().back().unwrap();
            assert_eq!(item.kind(), eui::MessageKind::Error);
            assert_eq!(item.content(), "模型描述无效");
            assert_eq!(item.remaining(), None);
        })
        .unwrap();
}

#[test]
fn any_retained_text_input_blocks_project_edit_shortcuts() {
    use eui::Widget;
    let mut app = CellEditor::new();
    let input = TextInput::new();
    let id = input.id();
    assert_ne!(id, app.ids.project_name_input);
    let mut scene = eui::UiScene::new(input);
    scene.request_focus(id);
    scene.update(Vec2::new(200., 50.), eui::UiInput::default());
    *app.declarative.runtime_mut().scene_mut() = scene;
    assert!(app.text_editor_focused());
    for command in [
        CellEditorCommand::Undo,
        CellEditorCommand::Redo,
        CellEditorCommand::Cut,
        CellEditorCommand::Copy,
        CellEditorCommand::Paste,
    ] {
        assert!(!app.command_enabled(command, &CellEditorCommandContext::default()));
    }
}
use super::*;
use crate::command::ProjectSelection;
use crate::project_picker::{FixedProjectPicker, ProjectSelectionResult};
use eui::{ApplicationLayerHost, ListView, Menu, Modal, TextInput, UiAction};
use eui_components::{ActivityGroup, ActivityTarget, SideBarHost, WorkbenchPanelPosition};
use eui_winit::PlatformKind;

fn install_selected_project_asset(app: &mut CellEditor) {
    let actions = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_browser, |widget| {
            let browser = widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap();
            let mutable = eui_components::ProjectExplorerCapabilities {
                rename: true,
                duplicate: true,
                delete: true,
                ..eui_components::ProjectExplorerCapabilities::default()
            };
            browser
                .set_model(eui_components::ProjectExplorerModel {
                    state: eui_components::ProjectExplorerState::Ready,
                    title: "PROJECT".into(),
                    items: vec![
                        eui_components::ProjectExplorerItem {
                            key: "root".into(),
                            parent_key: None,
                            label: "Demo.cell".into(),
                            secondary: None,
                            tooltip: None,
                            kind: eui_components::ProjectExplorerItemKind::ProjectRoot,
                            state: eui_components::ProjectExplorerItemState::Clean,
                            capabilities: mutable,
                        },
                        eui_components::ProjectExplorerItem {
                            key: "asset".into(),
                            parent_key: Some("root".into()),
                            label: "Demo.cellscene".into(),
                            secondary: Some("Scene".into()),
                            tooltip: None,
                            kind: eui_components::ProjectExplorerItemKind::Scene,
                            state: eui_components::ProjectExplorerItemState::Clean,
                            capabilities: mutable,
                        },
                    ],
                    ..eui_components::ProjectExplorerModel::default()
                })
                .unwrap();
            let selection = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text("asset".into())),
                });
            browser.actions_from_ui(&selection)
        })
        .unwrap();
    for action in actions {
        app.handle_browser_action(action);
    }
}

#[test]
fn unified_layout_owns_one_browser_in_the_bottom_panel() {
    let app = CellEditor::new();
    let scene = app.declarative.runtime().scene();
    let icons = scene
        .icon_resources()
        .expect("Cell Editor registers its icon pack");
    let registry = icons.borrow().registry();
    for icon in [
        cell_icons::builtin::navigation::FOLDER,
        cell_icons::builtin::navigation::FOLDER_OPEN,
        cell_icons::builtin::resources::BLUEPRINT_SCENE,
        cell_icons::builtin::resources::UI_SCENE,
        cell_icons::builtin::resources::SCENE_3D,
    ] {
        assert!(registry.borrow().get(&icon).is_some(), "missing {icon}");
    }
    let mut root_children = Vec::new();
    scene
        .root()
        .visit_children(&mut |widget| root_children.push(widget.id()));
    assert_eq!(root_children, vec![app.ids.application_layers]);
    scene
        .with_widget(app.ids.application_layers, |widget| {
            let host = widget
                .as_any()
                .downcast_ref::<ApplicationLayerHost>()
                .expect("application-layers must reference ApplicationLayerHost");
            assert_eq!(host.content().id(), app.ids.workbench);
            assert_eq!(
                host.global_overlays()
                    .iter()
                    .map(|w| w.id())
                    .collect::<Vec<_>>(),
                vec![
                    app.declarative
                        .output()
                        .id("session-recovery-panel")
                        .unwrap(),
                    app.ids.function_library_panel,
                    app.declarative.output().id("shared-event-modal").unwrap(),
                    app.ids.project_modal,
                    app.declarative.output().id("effect-alias-modal").unwrap(),
                    app.ids.project_switch_modal,
                    app.declarative
                        .output()
                        .id("global-settings-modal")
                        .unwrap(),
                    app.ids.project_settings_modal,
                    app.ids.effect_binding_modal,
                    app.ids.ui_test_layer,
                    app.declarative.output().id("blueprint-messages").unwrap(),
                    app.declarative
                        .output()
                        .id("single-event-messages")
                        .unwrap(),
                    app.declarative
                        .output()
                        .id("project-import-messages")
                        .unwrap()
                ]
            );
        })
        .unwrap();
    let activity = scene
        .with_widget(app.ids.activity_bar, |widget| {
            widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .items()
                .iter()
                .map(|item| {
                    let icon = item
                        .icon
                        .icon_ref()
                        .expect("product activities use registered icons");
                    assert!(registry.borrow().get(icon).is_some(), "missing {icon}");
                    (item.key.clone(), item.group, item.target)
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(
        activity,
        vec![
            (
                "scene-hierarchy-view".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "model-hierarchy-view".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "ui-hierarchy-view".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar
            ),
            (
                "particle-hierarchy".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "blueprint-hierarchy-view".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar
            ),
            (
                "ui-resource-author".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "blueprint-variables".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "behavior-reuse".into(),
                ActivityGroup::Primary,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "project".into(),
                ActivityGroup::Primary,
                ActivityTarget::Panel,
            ),
            (
                "user".into(),
                ActivityGroup::Global,
                ActivityTarget::PrimarySideBar,
            ),
            (
                "settings".into(),
                ActivityGroup::Global,
                ActivityTarget::PrimarySideBar,
            ),
        ]
    );
    let primary = scene
        .with_widget(app.ids.primary_side_bar, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.clone())
                .collect::<Vec<_>>()
        })
        .unwrap();
    let secondary = scene
        .with_widget(app.ids.secondary_side_bar, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.clone())
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(
        primary,
        vec![
            "scene-hierarchy-view",
            "model-hierarchy-view",
            "ui-hierarchy-view",
            "blueprint-hierarchy-view",
            "ui-resource-author",
            "behavior-reuse",
        ]
    );
    assert_eq!(
        secondary,
        vec![
            "blueprint-variables".to_owned(),
            "properties".to_owned(),
            "debugger".to_owned()
        ]
    );
    scene
        .with_widget(app.ids.primary_side_bar, |w| {
            assert_eq!(
                w.as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .view_count("ui-hierarchy-view"),
                Some(2)
            );
        })
        .unwrap();
    assert!(
        scene
            .with_widget(app.ids.project_browser, |widget| {
                widget.as_any().downcast_ref::<ProjectBrowser>().is_some()
            })
            .unwrap()
    );
    assert!(
        scene
            .with_widget(app.ids.panel, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .is_some_and(|host| {
                        host.pages()
                            .iter()
                            .map(|page| page.key.as_str())
                            .eq(["project", "run-output"])
                            && host.page_is_movable("project")
                    })
            })
            .unwrap()
    );
    scene
        .with_widget(app.ids.workbench, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert_eq!(
                workbench.layout_state().panel_position,
                WorkbenchPanelPosition::Bottom
            );
            assert_eq!(workbench.layout_state().panel_size, 280.0);
        })
        .unwrap();
}

#[test]
fn web_project_dialog_is_a_global_eui_overlay_with_name_and_project_list() {
    let app = CellEditor::new();
    let scene = app.declarative.runtime().scene();
    assert!(
        scene
            .with_widget(app.ids.project_modal, |widget| {
                !widget
                    .as_any()
                    .downcast_ref::<Modal>()
                    .expect("project-modal must reference Modal")
                    .is_visible()
            })
            .unwrap()
    );
    assert!(
        scene
            .with_widget(app.ids.project_name_input, |widget| {
                widget.as_any().downcast_ref::<TextInput>().is_some()
            })
            .unwrap()
    );
    assert!(
        scene
            .with_widget(app.ids.project_list, |widget| {
                widget.as_any().downcast_ref::<ListView>().is_some()
            })
            .unwrap()
    );
}

#[test]
fn unified_layout_renders_a_visible_first_frame() {
    let mut app = CellEditor::new();
    let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
    assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
}

#[test]
fn web_entry_keeps_the_verified_splash_asset_and_stage_contract() {
    let html = include_str!("../../index.html");
    for required in [
        "web-splash-cosmic-ark-v7.png",
        "workbench-startup-status",
        "workbench-startup-status-text",
        "workbench-startup-status-detail",
        "data-stage-item=\"wasm\"",
        "data-stage-item=\"graphics\"",
        "data-stage-item=\"workspace\"",
        "prefers-reduced-motion",
    ] {
        assert!(html.contains(required), "Web Splash is missing {required}");
    }
}

#[test]
fn editor_switches_use_one_registry_without_rebuilding_browser() {
    let mut app = CellEditor::new();
    let browser_id = app.ids.project_browser;
    app.handle_editor_command("editor-blueprint");
    assert!(
        app.project_controller
            .active_editor_status()
            .contains("Blueprint")
    );
    app.handle_editor_command("editor-ui");
    assert!(
        app.project_controller
            .active_editor_status()
            .contains("UI Editor")
    );
    app.handle_editor_command("editor-scene");
    assert!(
        app.project_controller
            .active_editor_status()
            .contains("Scene Editor")
    );
    assert_eq!(app.ids.project_browser, browser_id);
}

#[test]
fn browser_maximize_preserves_identity_and_inspector_owner() {
    let mut app = CellEditor::new();
    let browser_id = app.ids.project_browser;
    assert_eq!(app.inspector_owner, InspectorOwner::Editor);

    app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
    let maximized = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .layout_state()
                .panel_maximized
        })
        .unwrap();
    assert!(maximized);
    assert_eq!(app.ids.project_browser, browser_id);
    assert_eq!(app.inspector_owner, InspectorOwner::Editor);

    app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: false });
    let maximized = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .layout_state()
                .panel_maximized
        })
        .unwrap();
    assert!(!maximized);
    assert_eq!(app.ids.project_browser, browser_id);
    assert_eq!(app.inspector_owner, InspectorOwner::Editor);
}

#[test]
fn first_run_starts_with_side_bars_and_bottom_panel_closed() {
    let app = CellEditor::new();
    let (primary, secondary, panel) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            let layout = widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .layout_state();
            (
                layout.primary_side_bar_visible,
                layout.secondary_side_bar_visible,
                layout.panel_visible,
            )
        })
        .unwrap();
    assert!(!primary, "left side bar should be closed on first run");
    assert!(!secondary, "right side bar should be closed on first run");
    assert!(!panel, "bottom panel should be closed on first run");
}

#[test]
fn browser_write_shortcuts_require_project_owner_and_visible_panel() {
    let mut app = CellEditor::new();
    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, true);
    });
    install_selected_project_asset(&mut app);
    app.request_project_browser_focus();
    app.update(&eui::UiInputFrame::default(), Vec2::new(1200.0, 800.0));
    assert!(app.project_browser_write_context_active());

    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, false);
    });
    assert!(!app.project_browser_write_context_active());

    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, true);
    });
    app.inspector_owner = InspectorOwner::Project(ProjectBrowserEntryRef {
        source_id: "library:system".into(),
        entry_key: "asset".into(),
    });
    assert!(!app.project_browser_write_context_active());

    app.inspector_owner = InspectorOwner::Editor;
    assert!(!app.project_browser_write_context_active());
}

#[test]
fn moved_tool_views_keep_browser_shortcuts_and_menu_activation() {
    let mut app = CellEditor::new();
    install_selected_project_asset(&mut app);
    let scene = app.declarative.runtime_mut().scene_mut();
    let project = scene
        .with_widget_mut(app.ids.panel, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .take_page("project")
                .unwrap()
        })
        .unwrap();
    scene.with_widget_mut(app.ids.secondary_side_bar, |widget| {
        let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
        assert!(host.insert_page(1, project));
        host.set_active_key("project");
    });
    app.with_workbench_mut(|w| {
        w.set_region_visible(WorkbenchRegion::Panel, false);
        w.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
    });
    app.request_project_browser_focus();
    app.update(&eui::UiInputFrame::default(), Vec2::new(1200., 800.));
    assert!(app.project_browser_write_context_active());
    app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            assert!(
                !widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .layout_state()
                    .panel_maximized
            );
        })
        .unwrap();
    let page = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.primary_side_bar, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .take_page("ui-hierarchy-view")
                .unwrap()
        })
        .unwrap();
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.ids.secondary_side_bar,
        |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .unwrap()
                    .insert_page(2, page)
            );
        },
    );
    app.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::PrimarySideBar, false));
    assert!(app.execute_command_id("view.ui-hierarchy"));
    assert_eq!(
        app.tool_view_owner("ui-hierarchy-view").unwrap().0,
        WorkbenchRegion::SecondarySideBar
    );
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.secondary_side_bar, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .active_key(),
                Some("ui-hierarchy-view")
            );
        })
        .unwrap();
}

#[test]
fn editor_area_focus_blocks_resource_rename_duplicate_and_delete_shortcuts() {
    let mut app = CellEditor::new();
    let size = Vec2::new(1200.0, 800.0);
    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, true);
    });
    install_selected_project_asset(&mut app);
    app.request_project_browser_focus();
    app.update(&eui::UiInputFrame::default(), size);

    let rename = app
        .project_browser_shortcut_action(ProjectBrowserShortcut::Rename)
        .expect("focused Project Browser selection should start rename");
    app.handle_browser_action(rename);
    app.update(&eui::UiInputFrame::default(), size);
    let rename_input = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.project_browser, |widget| {
            widget
                .as_any()
                .downcast_ref::<ProjectBrowser>()
                .unwrap()
                .rename_input_id()
        })
        .unwrap();
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(rename_input)
    );

    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_browser, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap()
                .cancel_rename();
        });
    let content = eui::Button::new("Editor content");
    app.ids.editor_focus_target = eui::Widget::id(&content);
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.editor_documents.tabs,
        |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui_components::WorkbenchViewGrid>()
                .unwrap()
                .add_view(
                    "main",
                    eui_components::WorkbenchView::new("focus-test", "Editor", Box::new(content)),
                );
        },
    );
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(app.ids.editor_focus_target);
    app.update(&eui::UiInputFrame::default(), size);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(app.ids.editor_focus_target)
    );
    assert!(matches!(app.inspector_owner, InspectorOwner::Project(_)));
    assert!(
        app.project_browser_shortcut_action(ProjectBrowserShortcut::Rename)
            .is_none()
    );
    assert!(
        app.project_browser_shortcut_action(ProjectBrowserShortcut::Duplicate)
            .is_none()
    );
    assert!(
        app.project_browser_shortcut_action(ProjectBrowserShortcut::Delete)
            .is_none()
    );
}

#[test]
fn first_project_activity_click_from_editor_focuses_instead_of_collapsing() {
    let mut app = CellEditor::new();
    let size = Vec2::new(1200.0, 800.0);
    install_selected_project_asset(&mut app);
    app.inspector_owner = InspectorOwner::Editor;
    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, false);
    });

    assert!(app.handle_project_activity_action(UiActionKind::Collapsed));
    app.update(&eui::UiInputFrame::default(), size);
    assert!(app.project_browser_write_context_active());
    assert!(matches!(
        &app.inspector_owner,
        InspectorOwner::Project(entry)
            if entry.source_id == "project" && entry.entry_key == "asset"
    ));

    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, false);
    });
    assert!(!app.handle_project_activity_action(UiActionKind::Collapsed));
    assert!(!app.project_browser_write_context_active());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn project_panel_collapse_returns_editor_height_and_survives_switch_and_restart() {
    let temporary = tempfile::tempdir().unwrap();
    let user_state = temporary.path().join("user-state");
    let first = temporary.path().join("First.cell");
    let second = temporary.path().join("Second.cell");
    let size = Vec2::new(1440.0, 900.0);
    let new_app = || {
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_isolated_user_state_provider_for_test(user_state.clone());
        app
    };
    let create = |app: &mut CellEditor, path: &std::path::Path| {
        let outcome = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                path.to_string_lossy().into_owned(),
            ));
        super::blueprint_tests::settle(app, Some(outcome));
    };
    let open = |app: &mut CellEditor, path: &std::path::Path| {
        let outcome = app.project_controller.open_project_path_with_access(
            path,
            "打开项目",
            cell_project::ProjectAccessMode::Writable,
        );
        super::blueprint_tests::settle(app, Some(outcome));
    };
    let layout = |app: &mut CellEditor| {
        let frame = app.update(&Default::default(), size);
        app.process_frame(frame, size);
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench.layout_state().panel_visible,
                    workbench.region_bounds(WorkbenchRegion::Editor).height(),
                )
            })
            .unwrap()
    };
    let toggle = |app: &mut CellEditor| {
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let controls = workbench.title_bar_interactive_regions();
                controls[controls.len() - 2]
            })
            .unwrap();
        let mut input = input::UiInputCollector::default();
        input.pointer_moved((bounds.min + bounds.max) * 0.5);
        input.primary_pressed();
        let press = app.update(&input.next_frame_with_delta(None, 0.0), size);
        app.process_frame(press, size);
        input.primary_released();
        let release = app.update(&input.next_frame_with_delta(None, 0.0), size);
        assert!(release.actions.iter().any(|action| {
            action.source == app.ids.workbench && action.kind == UiActionKind::ViewChanged
        }));
        app.process_frame(release, size);
    };

    let mut app = new_app();
    create(&mut app, &first);
    let (visible, collapsed_height) = layout(&mut app);
    assert!(!visible);
    toggle(&mut app);
    let (visible, open_height) = layout(&mut app);
    assert!(visible);
    assert!(collapsed_height > open_height);

    create(&mut app, &second);
    assert!(!layout(&mut app).0);
    open(&mut app, &first);
    assert_eq!(layout(&mut app), (true, open_height));

    toggle(&mut app);
    assert_eq!(layout(&mut app), (false, collapsed_height));
    app.persist_browser_state();
    drop(app);

    let mut app = new_app();
    open(&mut app, &first);
    assert_eq!(layout(&mut app), (false, collapsed_height));
    toggle(&mut app);
    assert!(layout(&mut app).0);
    drop(app);

    let mut app = new_app();
    open(&mut app, &first);
    assert!(layout(&mut app).0);
}

#[test]
fn macos_uses_native_file_edit_and_help_menus() {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::MacOs));
    app.runtime_mut().render(Vec2::new(1440.0, 900.0));
    let groups = app.native_menu_groups();

    assert_eq!(
        groups
            .iter()
            .map(|group| group.title.as_str())
            .collect::<Vec<_>>(),
        vec!["文件", "编辑", "运行", "视图", "帮助"]
    );
    assert_eq!(groups[0].items.len(), 32);
    assert_eq!(
        groups[0]
            .items
            .iter()
            .filter(|item| item.title == "Open Recent")
            .count(),
        1,
    );
    assert_eq!(
        groups[0].items[5..10]
            .iter()
            .map(|item| item.command.as_str())
            .collect::<Vec<_>>(),
        vec![
            "file.save-project",
            "file.save-project-as",
            "file.export-saved-native-run",
            "file.export-saved-web-run",
            "file.project-settings",
        ],
        "saved Native/Web exports belong after Save and before Project Settings",
    );
    for (command, title) in [
        ("file.export-saved-native-run", "发布已保存项目（Native）…"),
        ("file.export-saved-web-run", "发布已保存项目（Web 目标）…"),
    ] {
        let matching = groups[0]
            .items
            .iter()
            .filter(|item| item.command == command)
            .collect::<Vec<_>>();
        assert_eq!(
            matching.len(),
            1,
            "export command must be unique: {command}"
        );
        let export = matching[0];
        assert_eq!(export.title, title);
        assert!(!export.enabled, "export needs an opened project: {command}");
        assert_eq!(export.accelerator.as_deref(), None);
    }
    assert!(
        groups[0]
            .items
            .iter()
            .any(|item| item.command == "file.create-checkpoint" && item.title == "创建检查点")
    );
    assert!(
        groups[0]
            .items
            .iter()
            .any(|item| item.command == "file.import-glb")
    );
    assert!(
        groups[0]
            .items
            .iter()
            .any(|item| item.command == "file.import-audio")
    );
    assert!(groups[0].items.iter().any(|item| {
        item.command == "file.import-function-package" && item.title == "导入函数包…"
    }));
    assert!(groups[2].items.iter().any(|item| {
        item.command == "run.function-library-authorization" && item.title == "函数包执行授权…"
    }));
    assert!(
        !groups[0]
            .items
            .iter()
            .any(|item| item.command == "file.import-project")
    );
    assert_eq!(groups[1].items.len(), 9);
    assert_eq!(groups[2].items.len(), 8);
    assert_eq!(
        groups[3]
            .items
            .iter()
            .map(|item| item.command.as_str())
            .collect::<Vec<_>>(),
        vec![
            "view.scene-hierarchy",
            "view.model-hierarchy",
            "view.ui-hierarchy",
            "view.blueprint-hierarchy",
            "view.particle-hierarchy",
            "view.blueprint-variables",
            "view.blueprint-functions",
            "view.blueprint-maximize",
            "view.output-console",
        ]
    );
    assert_eq!(groups[4].items.len(), 3);
    assert!(
        groups[0]
            .items
            .iter()
            .any(|item| item.command == "file.project-settings")
    );
    for command in [
        "run.project",
        "run.debug-project",
        "run.preview-resource",
        "run.test-ui",
        "run.pause",
        "run.resume",
        "run.stop",
    ] {
        assert!(
            groups[2].items.iter().any(|item| item.command == command),
            "missing runtime target {command}"
        );
    }
    assert!(
        !groups[2]
            .items
            .iter()
            .any(|item| item.command == "run.try-graph")
    );
    let save = groups[0]
        .items
        .iter()
        .find(|item| item.command == "file.save-project")
        .unwrap();
    assert!(!save.enabled);
    assert_eq!(save.accelerator.as_deref(), Some("CmdOrCtrl+S"));
    let undo = groups[1]
        .items
        .iter()
        .find(|item| item.command == "edit.undo")
        .unwrap();
    assert!(!undo.enabled);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.title_menu, |_| ())
            .is_none(),
        "native macOS menus should replace the in-window title menu"
    );
    let title_slots = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (
                workbench.title_bar().leading().is_some(),
                workbench.title_bar().center().is_some(),
                workbench.title_bar().trailing().is_some(),
            )
        })
        .unwrap();
    assert_eq!(title_slots, (false, false, false));
}

#[test]
fn non_run_commands_and_inapplicable_targets_do_not_read_the_run_gate() {
    let app = CellEditor::new();
    let gate = std::cell::OnceCell::new();
    for command in app
        .commands
        .groups()
        .iter()
        .flat_map(|group| group.commands.iter())
    {
        let result = app.explicit_run_command_enabled_with_gate(*command, &gate);
        assert_eq!(
            result,
            match command {
                CellEditorCommand::TestCurrentUi
                | CellEditorCommand::PreviewCurrentResource
                | CellEditorCommand::TryCurrentGraph => Some(false),
                _ => None,
            }
        );
        assert!(
            gate.get().is_none(),
            "{command:?} queried unrelated Draft widgets"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn menu_run_gate_is_local_to_one_projection_and_execution_rechecks_visibility() {
    let (_dir, mut app, _) = super::blueprint_tests::fixture();
    app.update(&Default::default(), Vec2::new(1440., 1000.));
    let gate = std::cell::OnceCell::new();
    let command = CellEditorCommand::TryCurrentGraph;
    assert_eq!(
        app.explicit_run_command_enabled_with_gate(command, &gate),
        Some(true)
    );
    assert_eq!(gate.get(), Some(&true));
    app.with_workbench_mut(|workbench| workbench.set_panel_maximized(true));
    // A retained menu descriptor is not execution authority after view state changes.
    assert_eq!(app.explicit_run_command_enabled(command), Some(false));
    assert!(app.try_current_graph().unwrap_err().contains("编辑区"));
    assert!(!app.application_run_ui.running());
    assert_eq!(
        gate.get(),
        Some(&true),
        "only the old projection retains its snapshot"
    );
}

#[test]
fn unchanged_empty_scene_drop_target_does_not_dirty_an_idle_window() {
    let mut app = CellEditor::new();
    let size = Vec2::new(1440., 900.);
    for _ in 0..3 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
    }
    assert!(app.scene_drop_configuration.is_none());
    for _ in 0..3 {
        app.refresh_scene_drop_target();
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(size, eui::UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(
            !frame.mesh_changed,
            "an unchanged empty drop projection dirtied the window"
        );
    }
}

#[test]
fn windows_and_web_use_left_aligned_title_bar_menu_widget() {
    for platform in [PlatformKind::Windows, PlatformKind::Web] {
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(platform));
        assert!(app.native_menu_groups().is_empty());
        let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
        let scene = app.declarative.runtime().scene();
        let menu_bounds = scene
            .with_widget(app.ids.title_menu, |widget| {
                let menu = widget.as_any().downcast_ref::<Menu>().unwrap();
                assert_eq!(menu.style().background.a(), 0);
                assert_eq!(menu.style().popup_background.a(), 255);
                assert_eq!(menu.item_enabled("file.save-project"), Some(false));
                assert_eq!(menu.item_enabled("edit.undo"), Some(false));
                assert_eq!(menu.item_enabled("edit.redo"), Some(false));
                let expected_open = if cfg!(target_os = "macos") {
                    "Cmd+O"
                } else {
                    "Ctrl+O"
                };
                assert_eq!(menu.item_extra("file.open-project"), Some(expected_open));
                assert_eq!(
                    menu.item_enabled("file.import-project").is_some(),
                    platform == PlatformKind::Web
                );
                assert_eq!(menu.item_enabled("file.import-glb"), Some(false));
                assert_eq!(
                    menu.item_enabled("file.import-function-package"),
                    Some(false),
                    "external package import must be present in the shared window menu",
                );
                assert_eq!(
                    menu.item_enabled("run.function-library-authorization"),
                    Some(false),
                    "execution authorization must be present before a project is opened",
                );
                widget.bounds()
            })
            .unwrap();
        let title_bounds = scene
            .with_widget(app.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .region_bounds(eui_components::WorkbenchRegion::TitleBar)
            })
            .unwrap();
        assert!(menu_bounds.min.x < (title_bounds.min.x + title_bounds.max.x) * 0.5);
        assert!(menu_bounds.width() < title_bounds.width() * 0.25);
    }
    assert!(!LAYOUT_XML.contains("<Dropdown"));
}

#[test]
fn title_bar_and_native_menus_use_the_same_command_ids() {
    let registry = CellEditorCommandRegistry::new();
    for group in registry.groups() {
        for command in group.commands {
            assert!(
                LAYOUT_XML.contains(&format!("key=\"{}\"", command.id())),
                "title menu is missing native command {}",
                command.id()
            );
        }
    }
}

#[test]
fn menu_commands_share_one_dispatch_path() {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));

    assert!(app.execute_command_id("help.documentation"));
    let status = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .chrome()
                .status_left
                .clone()
        })
        .unwrap();
    assert_eq!(status, "Cell 文档：docs/README.md");
    assert!(!app.execute_command_id("file.save-project"));
    assert!(!app.execute_command_id("edit.undo"));
    assert!(!app.execute_command_id("unknown.command"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn completed_rename_updates_inspector_without_another_input_action() {
    fn contains_label(node: &eui::SemanticsNode, text: &str) -> bool {
        node.semantics
            .label
            .as_deref()
            .is_some_and(|label| label.contains(text))
            || node
                .children
                .iter()
                .any(|child| contains_label(child, text))
    }
    let temporary = tempfile::tempdir().unwrap();
    let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
        ProjectSelection::NativePath(
            temporary
                .path()
                .join("Rename.cell")
                .to_string_lossy()
                .into_owned(),
        ),
    )]);
    let mut app = CellEditor::new_with_platform_and_picker(
        PlatformCapabilities::for_platform(PlatformKind::Windows),
        Box::new(picker),
    );
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user"));
    assert!(app.execute_command_id("file.new-project"));
    assert!(app.execute_command_id("file.new-ui"));
    let key = app
        .project_controller
        .model()
        .items
        .iter()
        .find(|item| item.kind == eui_components::ProjectExplorerItemKind::UiDocument)
        .unwrap()
        .key
        .clone();
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select { key: key.clone() },
    });
    app.declarative.apply_bindings(); // Original selection input has been displayed.
    app.handle_explorer_action(
        "project",
        ProjectExplorerAction::CommitRename {
            key,
            name: "Acceptance.eui".into(),
        },
    );
    let size = Vec2::new(1200.0, 800.0);
    let frame = app.update(&eui::UiInputFrame::default(), size);
    assert!(frame.actions.is_empty());
    app.process_frame(frame, size);
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    assert!(contains_label(&tree, "Acceptance.eui"));
    assert!(matches!(
        app.inspector_owner,
        InspectorOwner::Project(_) | InspectorOwner::Editor
    ));
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |w| {
            let mut found = false;
            w.visit_all_children(&mut |group| {
                if let Some(tabs) = group.as_any().downcast_ref::<eui::TabView>() {
                    found |= tabs
                        .pages()
                        .iter()
                        .any(|page| page.title() == "Acceptance.eui");
                }
            });
            assert!(found);
        })
        .unwrap();
    assert!(!contains_label(&tree, "New UI.eui · Custom"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn menu_create_picker_command_session_explorer_and_save_form_one_flow() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Picked.cell");
    let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
        ProjectSelection::NativePath(root.to_string_lossy().into_owned()),
    )]);
    let mut app = CellEditor::new_with_platform_and_picker(
        PlatformCapabilities::for_platform(PlatformKind::Windows),
        Box::new(picker),
    );
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));

    assert!(app.execute_command_id("file.new-project"));
    assert!(root.join("project.json").is_file());
    assert!(root.join(".cell/HEAD.json").is_file());

    assert!(app.execute_command_id("file.new-blueprint"));
    assert!(app.execute_command_id("file.new-ui"));
    assert!(app.execute_command_id("file.new-scene"));
    app.with_workbench_mut(|wb| {
        wb.set_region_visible(eui_components::WorkbenchRegion::Panel, true);
    });
    let frame = app.update(&eui::UiInputFrame::default(), Vec2::new(1440.0, 900.0));
    app.process_frame(frame, Vec2::new(1440.0, 900.0));
    super::blueprint_tests::settle(&mut app, None);
    let browser_count = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.project_browser, |widget| {
            widget
                .as_any()
                .downcast_ref::<ProjectBrowser>()
                .unwrap()
                .visible_item_count()
        })
        .unwrap();
    assert!(browser_count >= 1);
    let checkpoints_before_save = app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .checkpoints
        .len();
    assert!(app.execute_command_id("file.save-project"));
    super::blueprint_tests::settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .current_catalog_for_test()
            .unwrap()
            .checkpoints
            .len(),
        checkpoints_before_save,
        "SaveAll publishes author documents without creating a named checkpoint",
    );
    assert!(app.execute_command_id("file.create-checkpoint"));
    super::blueprint_tests::settle(&mut app, None);
    assert!(root.join(".cell/HEAD.json").is_file());
    assert!(app.project_controller.model().can_undo);
    app.sync_command_states();
    let (undo_enabled, redo_enabled) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.title_menu, |widget| {
            let menu = widget.as_any().downcast_ref::<Menu>().unwrap();
            (
                menu.item_enabled("edit.undo"),
                menu.item_enabled("edit.redo"),
            )
        })
        .unwrap();
    assert_eq!(undo_enabled, Some(true));
    assert_eq!(redo_enabled, Some(false));
    assert!(
        app.project_controller
            .model()
            .items
            .iter()
            .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
    );
    assert!(
        app.project_controller
            .model()
            .items
            .iter()
            .any(|item| item.kind == eui_components::ProjectExplorerItemKind::UiDocument)
    );
    assert!(
        app.project_controller
            .model()
            .items
            .iter()
            .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Scene)
    );
    let ui_key = app
        .project_controller
        .model()
        .items
        .iter()
        .find(|item| item.kind == eui_components::ProjectExplorerItemKind::UiDocument)
        .unwrap()
        .key
        .clone();
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned { key: ui_key },
    });
    assert!(
        matches!(
            app.declarative
                .view_model()
                .get("editor.active-status"),
            Some(UiValue::Text(status)) if status.contains("UI Editor")
        ),
        "activating a UI resource should route the center workspace to UI"
    );
    let blueprint_key = app
        .project_controller
        .model()
        .items
        .iter()
        .find(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
        .unwrap()
        .key
        .clone();
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: blueprint_key.clone(),
        },
    });
    assert!(matches!(
        app.declarative
            .view_model()
            .get("editor.active-status"),
        Some(UiValue::Text(status)) if status.contains("Blueprint")
    ));
    let ui_folder = app
        .project_controller
        .model()
        .items
        .iter()
        .find(|item| {
            item.kind == eui_components::ProjectExplorerItemKind::Folder && item.label == "UI"
        })
        .unwrap()
        .key
        .clone();
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::DropEntries {
            keys: vec![blueprint_key.clone()],
            destination_key: ui_folder.clone(),
            copy: false,
        },
    });
    assert!(
        !app.project_controller
            .model()
            .items
            .iter()
            .any(|item| item.key == blueprint_key)
    );
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_browser, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap()
                    .navigate_to(eui_components::ProjectBrowserLocation {
                        source_id: "project".into(),
                        entry_key: ui_folder.clone(),
                    })
            );
        });
    app.persist_browser_state();
    assert_eq!(
        app.project_controller
            .model()
            .items
            .iter()
            .find(|item| item.key == blueprint_key)
            .and_then(|item| item.parent_key.as_deref()),
        Some(ui_folder.as_str())
    );

    // Checkpoint creation and resource moves are accepted session commands.
    // Publish this final author state before proving its persistence by reopen.
    assert!(app.execute_command_id("file.save-project"));
    super::blueprint_tests::settle(&mut app, None);
    assert!(!app.project_controller.has_pending_publication());
    drop(app);

    let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(
        ProjectSelection::NativePath(root.to_string_lossy().into_owned()),
    )]);
    let mut reopened = CellEditor::new_with_platform_and_picker(
        PlatformCapabilities::for_platform(PlatformKind::Windows),
        Box::new(picker),
    );
    reopened
        .project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    assert!(reopened.execute_command_id("file.open-project"));
    super::blueprint_tests::settle(&mut reopened, None);
    assert_eq!(
        reopened
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .checkpoints
            .len(),
        checkpoints_before_save + 1
    );
    assert!(
        reopened
            .project_controller
            .model()
            .items
            .iter()
            .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
    );
    assert_eq!(
        reopened
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.key == blueprint_key)
            .and_then(|item| item.parent_key.as_deref()),
        Some(ui_folder.as_str()),
        "the saved resource move must survive reopen with its identity"
    );
}

#[test]
fn unchanged_application_update_keeps_idle_ui_mesh_clean() {
    let mut app = CellEditor::new();
    let size = Vec2::new(1440., 900.);
    for _ in 0..5 {
        let frame = app.update(&Default::default(), size);
        app.process_frame(frame, size);
    }
    for _ in 0..8 {
        let frame = app.update(&Default::default(), size);
        assert!(
            !frame.mesh_changed,
            "unchanged host update must preserve the UI mesh"
        );
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(frame.timings.layout_passes, 0);
        app.process_frame(frame, size);
    }
}

#[test]
fn unchanged_document_updates_keep_idle_ui_mesh_clean_with_hidden_scene() {
    let (_temporary, mut app, blueprint) = super::blueprint_tests::fixture();
    let scene = super::blueprint_tests::create_asset(
        &mut app,
        crate::project_controller::ProjectAssetTemplate::Scene,
    );
    for asset in [blueprint, scene, blueprint] {
        super::blueprint_tests::open(&mut app, asset);
        assert_eq!(app.project_controller.active_document().unwrap().0, asset);
        for _ in 0..5 {
            let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
            app.process_frame(frame, Vec2::new(1440., 1000.));
        }
        for _ in 0..8 {
            let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
            assert!(
                !frame.mesh_changed,
                "unchanged document {asset} dirtied the UI mesh"
            );
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(frame.timings.base_mesh_reused);
            app.process_frame(frame, Vec2::new(1440., 1000.));
        }
    }
}

#[test]
fn output_copy_button_emits_one_acknowledged_host_request_without_author_changes() {
    fn copy_button(node: &eui::SemanticsNode) -> Option<eui::WidgetId> {
        if node.semantics.label.as_deref() == Some("复制原文") {
            assert!(
                node.enabled,
                "a selected output enables its real Copy button"
            );
            return Some(node.id);
        }
        node.children.iter().find_map(copy_button)
    }

    let (_temporary, mut app, _) = super::blueprint_tests::fixture();
    let size = Vec2::new(1440., 1000.);
    let session = app.project_controller.automation_session().unwrap();
    let cursor = session.author_cursor().unwrap();
    let history = session.history_state().unwrap();
    let catalog = serde_json::to_value(session.current_catalog().unwrap()).unwrap();
    let published = session.current_explorer_snapshot().unwrap().generation;
    let original = "line one\n  line two🙂\n最后一行";
    app.run_output.publish_console(
        crate::output_service::OutputSource::default(),
        None,
        None,
        None,
        original,
    );
    app.show_run_output();
    let frame = app.update(&Default::default(), size);
    app.process_frame(frame, size);
    let log = app.run_output.log_source();
    let expected = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(log, |widget| {
            let log = widget
                .as_any_mut()
                .downcast_mut::<eui_components::LogView>()
                .unwrap();
            log.select_all();
            log.selected_original_text(1024 * 1024).unwrap()
        })
        .unwrap();
    assert!(expected.contains(original));
    let frame = app.update(&Default::default(), size);
    app.process_frame(frame, size);
    let copy = copy_button(&app.declarative.runtime().scene().semantics_tree().unwrap())
        .expect("the actual Output panel must expose its Copy button");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: copy,
            action: eui::SemanticsAction::Activate,
        });
    let activated = app.update(&Default::default(), size);
    assert!(
        activated
            .actions
            .iter()
            .any(|action| { action.source == copy && action.kind == eui::UiActionKind::Activated })
    );
    app.process_frame(activated, size);
    let copied = app.update(&Default::default(), size);
    assert_eq!(
        copied.clipboard_requests.len(),
        1,
        "the Host executes requests, so a legacy clipboard_text alone loses Copy"
    );
    assert!(copied.clipboard_text.is_none());
    let request = copied.clipboard_requests[0].clone();
    assert_eq!(request.operation, eui::ClipboardOperation::Copy);
    assert_eq!(request.text.as_deref(), Some(expected.as_str()));
    assert_eq!(
        request.session,
        app.declarative.runtime().scene().clipboard_session()
    );
    app.process_frame(copied, size);
    app.complete_clipboard(request.completion(Ok(None)));
    let acknowledged = app.update(&Default::default(), size);
    assert!(acknowledged.clipboard_requests.is_empty());
    assert!(acknowledged.clipboard_reports.iter().any(|report| {
        report.id == request.id && report.status == eui::ClipboardStatus::Copied
    }));
    app.process_frame(acknowledged, size);
    let idle = app.update(&Default::default(), size);
    assert!(idle.clipboard_requests.is_empty());
    app.process_frame(idle, size);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published
    );
    assert_eq!(
        serde_json::to_value(session.current_catalog().unwrap()).unwrap(),
        catalog
    );
}
