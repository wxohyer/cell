use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, FontAtlas, ThemeDefinition, UiActionKind,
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
use input::{InputConfig, InputFrame};
use math::Vec2;

use crate::command::{
    CellEditorCommandContext, CellEditorCommandExecution, CellEditorCommandRegistry,
    ProjectPathPurpose,
};
use crate::project_controller::{ProjectController, ProjectControllerOutcome};
use crate::project_picker::{PlatformProjectPathPicker, ProjectPathPicker, ProjectPathSelection};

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
}

pub struct CellEditor {
    declarative: DeclarativeUi,
    ids: CellEditorIds,
    platform: PlatformCapabilities,
    project_controller: ProjectController,
    commands: CellEditorCommandRegistry,
    project_picker: Box<dyn ProjectPathPicker>,
}

impl CellEditor {
    pub fn new() -> Self {
        Self::new_with_platform(PlatformCapabilities::current())
    }

    fn new_with_platform(platform: PlatformCapabilities) -> Self {
        Self::new_with_platform_and_picker(platform, Box::new(PlatformProjectPathPicker))
    }

    fn new_with_platform_and_picker(
        platform: PlatformCapabilities,
        project_picker: Box<dyn ProjectPathPicker>,
    ) -> Self {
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
            commands: CellEditorCommandRegistry::new(),
            project_picker,
        };
        app.with_workbench_mut(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = APPLICATION_NAME.into();
            chrome.status_left = "就绪".into();
            chrome.status_right = "Cell Editor".into();
            if platform.supports_native_menu() {
                workbench.set_title_bar_menu(None);
            }
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(platform.title_bar_leading_inset()),
                ..WorkbenchStylePatch::default()
            });
        });
        app.sync_command_states();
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

    fn explorer_actions(&mut self, action: &eui::UiAction) -> Vec<ProjectExplorerAction> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.project_explorer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectExplorer>()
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
        let active_status = self.project_controller.active_editor_status();
        self.declarative.view_model_mut().insert(
            "editor.active-status".into(),
            UiValue::Text(active_status.clone()),
        );
        self.declarative.view_model_mut().insert(
            "editor.properties-empty".into(),
            UiValue::Text(active_status),
        );
        self.sync_command_states();
    }

    fn command_context(&self) -> CellEditorCommandContext {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.project_explorer, |widget| {
                let explorer = widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .expect("project-explorer id must reference ProjectExplorer");
                CellEditorCommandContext {
                    selected_entries: explorer.selected_keys(),
                    destination_key: explorer.selected_creation_parent_key(),
                    ..CellEditorCommandContext::default()
                }
            })
            .unwrap_or_default()
    }

    fn execute_command_id(&mut self, id: &str) -> bool {
        let Some(command) = self.commands.resolve(id) else {
            return false;
        };
        let mut context = self.command_context();
        if !self
            .commands
            .is_enabled(command, &context, &self.project_controller)
        {
            return false;
        }
        let mut execution =
            self.commands
                .execute(command, context.clone(), &mut self.project_controller);
        if let CellEditorCommandExecution::NeedsProjectPath(purpose) = execution {
            match self.project_picker.pick(purpose) {
                ProjectPathSelection::Selected(path) => {
                    context = self.command_context();
                    match purpose {
                        ProjectPathPurpose::Create => context.new_project_path = Some(path),
                        ProjectPathPurpose::Open => context.open_project_path = Some(path),
                    }
                    execution =
                        self.commands
                            .execute(command, context, &mut self.project_controller);
                }
                ProjectPathSelection::Cancelled => {
                    execution = CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                        status: match purpose {
                            ProjectPathPurpose::Create => "已取消创建项目",
                            ProjectPathPurpose::Open => "已取消打开项目",
                        }
                        .into(),
                        ..ProjectControllerOutcome::default()
                    });
                }
                ProjectPathSelection::Unsupported(message) => {
                    execution = CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                        status: message,
                        ..ProjectControllerOutcome::default()
                    });
                }
            }
        }
        let CellEditorCommandExecution::Completed(outcome) = execution else {
            unreachable!("project path picker must resolve or cancel the command")
        };
        self.apply_project_outcome(outcome);
        true
    }

    fn sync_command_states(&mut self) {
        let context = self.command_context();
        let states = self
            .commands
            .groups()
            .iter()
            .flat_map(|group| group.commands.iter().copied())
            .map(|command| {
                (
                    command,
                    self.commands
                        .is_enabled(command, &context, &self.project_controller),
                )
            })
            .collect::<Vec<_>>();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.title_menu, |widget| {
                let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() else {
                    return;
                };
                for (command, enabled) in states {
                    menu.set_item_enabled(command.id(), enabled);
                    menu.set_item_extra(command.id(), command.title_shortcut().map(str::to_owned));
                }
            });
    }

    fn text_editor_focused(&self) -> bool {
        let scene = self.declarative.runtime().scene();
        let focused = scene.focused_widget();
        scene
            .with_widget(self.ids.project_explorer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .is_some_and(|explorer| focused == Some(explorer.rename_input_id()))
            })
            .unwrap_or(false)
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

    fn input_config() -> InputConfig {
        CellEditorCommandRegistry::new().input_config()
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        let Some(command) = self.commands.triggered_command(input) else {
            return;
        };
        if self.text_editor_focused()
            && matches!(
                command,
                crate::command::CellEditorCommand::Undo
                    | crate::command::CellEditorCommand::Redo
                    | crate::command::CellEditorCommand::Cut
                    | crate::command::CellEditorCommand::Copy
                    | crate::command::CellEditorCommand::Paste
            )
        {
            return;
        }
        self.execute_command_id(command.id());
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            self.commands
                .groups()
                .iter()
                .map(|group| {
                    let context = self.command_context();
                    NativeMenuGroup::new(
                        group.title,
                        group.commands.iter().map(|command| {
                            let mut item = NativeMenuItem::new(command.id(), command.title())
                                .with_enabled(self.commands.is_enabled(
                                    *command,
                                    &context,
                                    &self.project_controller,
                                ));
                            if let Some(accelerator) = command.accelerator() {
                                item = item.with_accelerator(accelerator);
                            }
                            item
                        }),
                    )
                })
                .collect()
        } else {
            Vec::new()
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute_command_id(command)
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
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
            if action.source == self.ids.title_menu
                && action.kind == UiActionKind::Activated
                && let UiActionValue::Text(command) = &action.value
            {
                changed |= self.execute_command_id(command);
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
            panel: id("panel-host")?,
            project_explorer: id("project-explorer")?,
            title_menu: id("title-menu")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_picker::{FixedProjectPathPicker, ProjectPathSelection};
    use eui::Menu;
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
                    widget
                        .as_any()
                        .downcast_ref::<SideBarHost>()
                        .is_some_and(|host| host.pages().is_empty())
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
        let mut app =
            CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::MacOs));
        app.runtime_mut().render(Vec2::new(1440.0, 900.0));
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
    fn windows_and_web_use_left_aligned_title_bar_menu_widget() {
        for platform in [PlatformKind::Windows, PlatformKind::Web] {
            let mut app =
                CellEditor::new_with_platform(PlatformCapabilities::for_platform(platform));
            assert!(app.native_menu_groups().is_empty());
            let mesh = app.runtime_mut().render(Vec2::new(1440.0, 900.0));
            assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
            let scene = app.declarative.runtime().scene();
            let menu_bounds = scene
                .with_widget(app.ids.title_menu, |widget| {
                    let menu = widget.as_any().downcast_ref::<Menu>().unwrap();
                    assert_eq!(menu.item_enabled("file.save-project"), Some(false));
                    assert_eq!(menu.item_enabled("edit.undo"), Some(false));
                    assert_eq!(menu.item_enabled("edit.redo"), Some(false));
                    assert_eq!(menu.item_extra("file.open-project"), Some("Ctrl+O"));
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
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));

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
    fn menu_create_picker_command_session_explorer_and_save_form_one_flow() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Picked.cell");
        let picker = FixedProjectPathPicker::new([ProjectPathSelection::Selected(
            root.to_string_lossy().into_owned(),
        )]);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );

        assert!(app.execute_command_id("file.new-project"));
        assert!(root.join("project.json").is_file());
        assert!(root.join(".cell/catalog.json").is_file());
        let explorer_count = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_explorer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectExplorer>()
                    .unwrap()
                    .visible_item_count()
            })
            .unwrap();
        assert!(explorer_count >= 1);

        assert!(app.execute_command_id("file.new-blueprint"));
        assert!(app.execute_command_id("file.new-ui"));
        assert!(app.execute_command_id("file.new-scene"));
        assert!(app.execute_command_id("file.save-project"));
        assert!(app.project_controller.model().can_undo);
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
        app.handle_explorer_action(ProjectExplorerAction::OpenPreview { key: ui_key });
        assert!(
            matches!(
                app.declarative
                    .view_model()
                    .get("editor.active-status"),
                Some(UiValue::Text(status)) if status.contains("UI Editor")
            ),
            "clicking a UI resource should route the center workspace to UI"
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
        app.handle_explorer_action(ProjectExplorerAction::OpenPreview {
            key: blueprint_key.clone(),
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
        app.handle_explorer_action(ProjectExplorerAction::DropEntries {
            keys: vec![blueprint_key.clone()],
            destination_key: ui_folder.clone(),
            copy: false,
        });
        assert_eq!(
            app.project_controller
                .model()
                .items
                .iter()
                .find(|item| item.key == blueprint_key)
                .and_then(|item| item.parent_key.as_deref()),
            Some(ui_folder.as_str())
        );

        drop(app);
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(cell_storage::StorageScheme::Project, root.join(".cell"))
            .build()
            .unwrap();
        let repository =
            pollster::block_on(db::ResourceRepository::open_with_system_ids(storage)).unwrap();
        assert_eq!(repository.catalog().checkpoints.len(), 1);

        let picker = FixedProjectPathPicker::new([ProjectPathSelection::Selected(
            root.to_string_lossy().into_owned(),
        )]);
        let mut reopened = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );
        assert!(reopened.execute_command_id("file.open-project"));
        assert!(
            reopened
                .project_controller
                .model()
                .items
                .iter()
                .any(|item| item.kind == eui_components::ProjectExplorerItemKind::Blueprint)
        );
    }
}
