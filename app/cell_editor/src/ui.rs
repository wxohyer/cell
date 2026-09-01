use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, Label, ThemeDefinition, UiActionKind,
    UiActionValue, UiFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{
    ActivityBar, ProjectExplorer, ProjectExplorerAction, Workbench, WorkbenchStylePatch,
    register_declarative_factories,
};
use eui_winit::{
    EuiApplication, FrameOutput, NativeMenuGroup, NativeMenuItem, PlatformCapabilities,
    WindowChromeHitTest,
};
use math::Vec2;

use crate::project_controller::{
    ProjectAssetTemplate, ProjectController, ProjectControllerOutcome,
};

pub const APPLICATION_NAME: &str = "Cell Editor";
const LAYOUT_XML: &str = include_str!("../ui/cell_editor.eui.xml");
const LAYOUT_CSS: &str = include_str!("../ui/cell_editor.eui.css");

#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy)]
struct CellEditorIds {
    workbench: WidgetId,
    activity_bar: WidgetId,
    primary_side_bar: WidgetId,
    secondary_side_bar: WidgetId,
    panel: WidgetId,
    project_explorer: WidgetId,
    title_menu: WidgetId,
    file_menu: WidgetId,
    edit_menu: WidgetId,
    help_menu: WidgetId,
}

pub struct CellEditor {
    declarative: DeclarativeUi,
    ids: CellEditorIds,
    platform: PlatformCapabilities,
    project_controller: ProjectController,
}

impl CellEditor {
    pub fn new() -> Self {
        Self::new_with_platform(PlatformCapabilities::current())
    }

    fn new_with_platform(platform: PlatformCapabilities) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("failed to register Cell Editor factories");
        let theme = ThemeDefinition::dark()
            .resolve()
            .expect("Cell Editor theme must remain valid");
        let mut declarative = DeclarativeUi::new_with_theme(
            LAYOUT_XML,
            LAYOUT_CSS,
            &factories,
            BTreeMap::from([
                (
                    "editor.workspace-caption".into(),
                    UiValue::Text("Cell Editor · Unified Workbench".into()),
                ),
                (
                    "editor.properties-empty".into(),
                    UiValue::Text("请选择一个对象".into()),
                ),
                (
                    "editor.active-status".into(),
                    UiValue::Text(
                        "Scene Editor · Hierarchy、Component、Prefab 与 Transform".into(),
                    ),
                ),
            ]),
            theme,
            FontAtlas::default(),
        )
        .expect("failed to build Cell Editor layout");
        let ids = CellEditorIds::from_output(declarative.output())
            .expect("Cell Editor layout is missing required ids");
        let project_controller = ProjectController::new();
        declarative.view_model_mut().insert(
            "editor.active-status".into(),
            UiValue::Text(project_controller.active_editor_status()),
        );
        declarative.apply_bindings();
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.project_explorer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
                    .expect("project-explorer id must reference ProjectExplorer")
                    .set_model(project_controller.model().clone())
                    .expect("project session projection must form a valid explorer model");
                if let Some(state) = project_controller.restored_tree_state() {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .restore_tree_state(&state);
                }
            });
        let mut app = Self {
            declarative,
            ids,
            platform,
            project_controller,
        };
        app.with_workbench_mut(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = APPLICATION_NAME.into();
            chrome.status_left = "就绪".into();
            chrome.status_right = "Cell Editor".into();
            if platform.supports_native_menu() {
                workbench.set_command_center(Some(Box::new(Label::new(""))));
            }
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(platform.title_bar_leading_inset()),
                ..WorkbenchStylePatch::default()
            });
        });
        app
    }

    fn with_workbench_mut(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.workbench, |widget| {
                let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() else {
                    return false;
                };
                apply(workbench);
                true
            })
            .unwrap_or(false)
    }

    fn reset_global_activity(&mut self) -> bool {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.activity_bar, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ActivityBar>()
                    .is_some_and(|activity| activity.set_active_key(Some("project")))
            })
            .unwrap_or(false)
    }

    fn title_bar_drag_region(&self, position: Vec2) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .is_some_and(|workbench| workbench.is_title_bar_drag_region(position))
            })
            .unwrap_or(false)
    }

    fn explorer_actions(&self, action: &eui::UiAction) -> Vec<ProjectExplorerAction> {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_explorer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .expect("project-explorer id must reference ProjectExplorer")
                    .actions_from_ui(action)
            })
            .unwrap_or_default()
    }

    fn handle_explorer_action(&mut self, action: ProjectExplorerAction) {
        let outcome = self.project_controller.handle(action);
        self.apply_project_outcome(outcome);
    }

    fn apply_project_outcome(&mut self, outcome: ProjectControllerOutcome) {
        if outcome.model_changed || outcome.finish_rename {
            let model = self.project_controller.model().clone();
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    let explorer = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer");
                    if outcome.model_changed {
                        explorer
                            .set_model(model)
                            .expect("project diff must form a valid explorer model");
                    }
                    if outcome.finish_rename {
                        explorer.finish_rename();
                    }
                },
            );
        }
        self.with_workbench_mut(|workbench| {
            workbench.chrome_mut().status_left = outcome.status;
        });
    }

    fn explorer_command_context(&self) -> (Vec<String>, Option<String>) {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_explorer, |widget| {
                let explorer = widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .expect("project-explorer id must reference ProjectExplorer");
                (
                    explorer.selected_keys(),
                    explorer.selected_creation_parent_key(),
                )
            })
            .unwrap_or_default()
    }

    fn execute_menu_command(&mut self, command: &str) -> bool {
        let (selected, destination) = self.explorer_command_context();
        let outcome = match command {
            "file.new-project" => ProjectControllerOutcome {
                status: "创建项目需要选择目标目录；项目路径选择器尚未接入".into(),
                ..ProjectControllerOutcome::default()
            },
            "file.open-project" => ProjectControllerOutcome {
                status: "打开项目需要选择 .cell 目录；项目路径选择器尚未接入".into(),
                ..ProjectControllerOutcome::default()
            },
            "file.save-project" => self.project_controller.save_project(),
            "file.new-blueprint" => self
                .project_controller
                .create_asset(destination.as_deref(), ProjectAssetTemplate::Blueprint),
            "file.new-ui" => self
                .project_controller
                .create_asset(destination.as_deref(), ProjectAssetTemplate::Ui),
            "file.new-scene" => self
                .project_controller
                .create_asset(destination.as_deref(), ProjectAssetTemplate::Scene),
            "edit.undo" => self.project_controller.handle(ProjectExplorerAction::Undo),
            "edit.redo" => self.project_controller.handle(ProjectExplorerAction::Redo),
            "edit.cut" => self.project_controller.copy_entries(selected, true),
            "edit.copy" => self.project_controller.copy_entries(selected, false),
            "edit.paste" => self
                .project_controller
                .paste_entries(destination.as_deref()),
            "help.documentation" => ProjectControllerOutcome {
                status: "Cell 文档：docs/README.md".into(),
                ..ProjectControllerOutcome::default()
            },
            "help.about" => ProjectControllerOutcome {
                status: "Cell Editor · Blueprint / UI / Scene Unified Workbench".into(),
                ..ProjectControllerOutcome::default()
            },
            _ => return false,
        };
        self.apply_project_outcome(outcome);
        true
    }

    fn handle_editor_command(&mut self, command: &str) {
        let outcome = self.project_controller.activate_editor(command);
        let status = self.project_controller.active_editor_status();
        self.declarative
            .view_model_mut()
            .insert("editor.active-status".into(), UiValue::Text(status.clone()));
        self.declarative
            .view_model_mut()
            .insert("editor.properties-empty".into(), UiValue::Text(status));
        self.apply_project_outcome(outcome);
    }

    fn persist_explorer_state(&self) {
        if let Some(state) =
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_explorer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .tree_state()
                })
        {
            self.project_controller.save_tree_state(&state);
        }
    }
}

impl Default for CellEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl EuiApplication for CellEditor {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            cell_editor_menu_groups()
        } else {
            Vec::new()
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute_menu_command(command)
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        if input.undo_requested() {
            self.handle_explorer_action(ProjectExplorerAction::Undo);
        } else if input.redo_requested() {
            self.handle_explorer_action(ProjectExplorerAction::Redo);
        }
        let shortcut_action = if input.rename_requested() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .begin_selected_rename_action()
                },
            )
        } else if input.duplicate_requested() {
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.project_explorer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .selected_duplicate_action()
                })
        } else if input.delete_count() > 0 {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    let explorer = widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer");
                    (explorer.rename_target().is_none())
                        .then(|| explorer.request_selected_delete_action())
                        .flatten()
                },
            )
        } else {
            None
        }
        .flatten();
        if let Some(action) = shortcut_action {
            self.handle_explorer_action(action);
        }
        if input.cancel_requested() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.project_explorer,
                |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<ProjectExplorer>()
                        .expect("project-explorer id must reference ProjectExplorer")
                        .cancel_rename();
                },
            );
        }
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.declarative.capture_bindings(&frame);
        for action in &frame.actions {
            if action.kind == UiActionKind::SelectionChanged
                && matches!(action.source, source if source == self.ids.file_menu || source == self.ids.edit_menu || source == self.ids.help_menu)
                && let UiActionValue::Text(command) = &action.value
            {
                changed |= self.execute_menu_command(command);
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
                && command.starts_with("editor-")
            {
                self.handle_editor_command(&command);
                changed = true;
            }
            for explorer_action in self.explorer_actions(action) {
                let persist_state = matches!(
                    explorer_action,
                    ProjectExplorerAction::Select { .. }
                        | ProjectExplorerAction::Expanded { .. }
                        | ProjectExplorerAction::Collapsed { .. }
                        | ProjectExplorerAction::CollapseAll
                );
                self.handle_explorer_action(explorer_action);
                if persist_state {
                    self.persist_explorer_state();
                }
                changed = true;
            }
            if action.source == self.ids.activity_bar
                && action.kind == UiActionKind::SelectionChanged
                && matches!(
                    &action.value,
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(value)),
                        ..
                    } if value == "user" || value == "settings"
                )
            {
                changed |= self.reset_global_activity();
            }
        }
        let mesh_changed = changed || frame.mesh_changed;
        let mesh = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, mesh_changed)
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        if self.platform.supports_title_bar_overlay() && self.title_bar_drag_region(position) {
            WindowChromeHitTest::DragRegion
        } else {
            WindowChromeHitTest::Client
        }
    }
}

impl CellEditorIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellEditor".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            workbench: id("workbench")?,
            activity_bar: id("activity-bar")?,
            primary_side_bar: id("primary-side-bar")?,
            secondary_side_bar: id("secondary-side-bar")?,
            panel: id("empty-panel")?,
            project_explorer: id("project-explorer")?,
            title_menu: id("title-menu")?,
            file_menu: id("file-menu")?,
            edit_menu: id("edit-menu")?,
            help_menu: id("help-menu")?,
        })
    }
}

fn cell_editor_menu_groups() -> Vec<NativeMenuGroup> {
    vec![
        NativeMenuGroup::new(
            "文件",
            [
                NativeMenuItem::new("file.new-project", "创建项目"),
                NativeMenuItem::new("file.open-project", "打开项目"),
                NativeMenuItem::new("file.save-project", "保存项目"),
                NativeMenuItem::new("file.new-blueprint", "创建蓝图"),
                NativeMenuItem::new("file.new-ui", "创建 UI"),
                NativeMenuItem::new("file.new-scene", "创建场景"),
            ],
        ),
        NativeMenuGroup::new(
            "编辑",
            [
                NativeMenuItem::new("edit.undo", "撤销"),
                NativeMenuItem::new("edit.redo", "恢复"),
                NativeMenuItem::new("edit.cut", "剪切"),
                NativeMenuItem::new("edit.copy", "复制"),
                NativeMenuItem::new("edit.paste", "粘贴"),
            ],
        ),
        NativeMenuGroup::new(
            "帮助",
            [
                NativeMenuItem::new("help.documentation", "Cell 文档"),
                NativeMenuItem::new("help.about", "关于 Cell Editor"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Dropdown, HBox};
    use eui_components::{ActivityGroup, SideBarHost};
    use eui_winit::PlatformKind;

    #[test]
    fn unified_layout_owns_one_explorer_and_independent_page_structure() {
        let app = CellEditor::new();
        let scene = app.declarative.runtime().scene();
        let activity = scene
            .with_widget(app.ids.activity_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ActivityBar>()
                    .unwrap()
                    .items()
                    .iter()
                    .map(|item| (item.key.clone(), item.group))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(
            activity,
            vec![
                ("project".into(), ActivityGroup::Primary),
                ("user".into(), ActivityGroup::Global),
                ("settings".into(), ActivityGroup::Global),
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
        assert_eq!(primary, vec!["project".to_owned()]);
        assert_eq!(secondary, vec!["properties".to_owned()]);
        assert!(
            scene
                .with_widget(app.ids.project_explorer, |widget| {
                    widget.as_any().downcast_ref::<ProjectExplorer>().is_some()
                })
                .unwrap()
        );
        assert!(
            scene
                .with_widget(app.ids.panel, |widget| {
                    widget.as_any().downcast_ref::<SideBarHost>().is_none()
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
    fn editor_switches_use_one_registry_without_rebuilding_explorer() {
        let mut app = CellEditor::new();
        let explorer_id = app.ids.project_explorer;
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
        assert_eq!(app.ids.project_explorer, explorer_id);
    }

    #[test]
    fn macos_uses_native_file_edit_and_help_menus() {
        let app =
            CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::MacOs));
        let groups = app.native_menu_groups();

        assert_eq!(
            groups
                .iter()
                .map(|group| group.title.as_str())
                .collect::<Vec<_>>(),
            vec!["文件", "编辑", "帮助"]
        );
        assert_eq!(groups[0].items.len(), 6);
        assert_eq!(groups[1].items.len(), 5);
        assert_eq!(groups[2].items.len(), 2);
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(app.ids.title_menu, |_| ())
                .is_none(),
            "native macOS menus should replace the in-window title menu"
        );
    }

    #[test]
    fn windows_and_web_use_title_bar_dropdown_menus() {
        for platform in [PlatformKind::Windows, PlatformKind::Web] {
            let mut app =
                CellEditor::new_with_platform(PlatformCapabilities::for_platform(platform));
            assert!(app.native_menu_groups().is_empty());
            let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
            assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
            let scene = app.declarative.runtime().scene();
            assert!(
                scene
                    .with_widget(app.ids.title_menu, |widget| {
                        widget.as_any().downcast_ref::<HBox>().is_some()
                    })
                    .unwrap_or(false)
            );
            for id in [app.ids.file_menu, app.ids.edit_menu, app.ids.help_menu] {
                assert!(
                    scene
                        .with_widget(id, |widget| {
                            widget.as_any().downcast_ref::<Dropdown>().is_some()
                        })
                        .unwrap_or(false)
                );
            }
        }
    }

    #[test]
    fn title_bar_and_native_menus_use_the_same_command_ids() {
        for group in cell_editor_menu_groups() {
            for item in group.items {
                assert!(
                    LAYOUT_XML.contains(&format!("key=\"{}\"", item.command)),
                    "title menu is missing native command {}",
                    item.command
                );
            }
        }
    }

    #[test]
    fn menu_commands_share_one_dispatch_path() {
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));

        assert!(app.execute_menu_command("help.documentation"));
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
        assert!(app.execute_menu_command("file.save-project"));
        assert!(app.execute_menu_command("edit.undo"));
        assert!(!app.execute_menu_command("unknown.command"));
    }
}
