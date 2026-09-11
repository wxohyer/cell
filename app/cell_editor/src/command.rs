use std::collections::BTreeMap;

use eui_components::{ProjectBrowserEntryRef, ProjectExplorerAction};
use input::{InputConfig, InputFrame};

use crate::editor_registry::EditorKind;
use crate::project_controller::{
    ProjectAssetTemplate, ProjectController, ProjectControllerOutcome,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectSelection {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    NativePath(String),
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    WebProjectName(String),
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    WebProject(db::ProjectId),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CellEditorCommand {
    NewProject,
    OpenProject,
    SaveProject,
    NewBlueprint,
    NewUi,
    NewScene,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SceneHierarchy,
    UiHierarchy,
    BlueprintHierarchy,
    Documentation,
    About,
}

impl CellEditorCommand {
    pub const fn id(self) -> &'static str {
        match self {
            Self::NewProject => "file.new-project",
            Self::OpenProject => "file.open-project",
            Self::SaveProject => "file.save-project",
            Self::NewBlueprint => "file.new-blueprint",
            Self::NewUi => "file.new-ui",
            Self::NewScene => "file.new-scene",
            Self::Undo => "edit.undo",
            Self::Redo => "edit.redo",
            Self::Cut => "edit.cut",
            Self::Copy => "edit.copy",
            Self::Paste => "edit.paste",
            Self::SceneHierarchy => "view.scene-hierarchy",
            Self::UiHierarchy => "view.ui-hierarchy",
            Self::BlueprintHierarchy => "view.blueprint-hierarchy",
            Self::Documentation => "help.documentation",
            Self::About => "help.about",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::NewProject => "创建项目",
            Self::OpenProject => "打开项目",
            Self::SaveProject => "保存项目",
            Self::NewBlueprint => "创建蓝图",
            Self::NewUi => "创建 UI",
            Self::NewScene => "创建场景",
            Self::Undo => "撤销",
            Self::Redo => "恢复",
            Self::Cut => "剪切",
            Self::Copy => "复制",
            Self::Paste => "粘贴",
            Self::SceneHierarchy => "场景层级",
            Self::UiHierarchy => "UI 层级",
            Self::BlueprintHierarchy => "蓝图层级",
            Self::Documentation => "Cell 文档",
            Self::About => "关于 Cell Editor",
        }
    }

    pub const fn accelerator(self) -> Option<&'static str> {
        match self {
            Self::NewProject => Some("CmdOrCtrl+Shift+N"),
            Self::OpenProject => Some("CmdOrCtrl+O"),
            Self::SaveProject => Some("CmdOrCtrl+S"),
            Self::NewBlueprint => Some("CmdOrCtrl+Alt+B"),
            Self::NewUi => Some("CmdOrCtrl+Alt+U"),
            Self::NewScene => Some("CmdOrCtrl+Alt+S"),
            Self::Undo => Some("CmdOrCtrl+Z"),
            Self::Redo => Some("CmdOrCtrl+Shift+Z"),
            Self::Cut => Some("CmdOrCtrl+X"),
            Self::Copy => Some("CmdOrCtrl+C"),
            Self::Paste => Some("CmdOrCtrl+V"),
            Self::SceneHierarchy
            | Self::UiHierarchy
            | Self::BlueprintHierarchy
            | Self::Documentation
            | Self::About => None,
        }
    }

    pub const fn title_shortcut(self) -> Option<&'static str> {
        match self {
            Self::NewProject => Some("Ctrl+Shift+N"),
            Self::OpenProject => Some("Ctrl+O"),
            Self::SaveProject => Some("Ctrl+S"),
            Self::NewBlueprint => Some("Ctrl+Alt+B"),
            Self::NewUi => Some("Ctrl+Alt+U"),
            Self::NewScene => Some("Ctrl+Alt+S"),
            Self::Undo => Some("Ctrl+Z"),
            Self::Redo => Some("Ctrl+Y"),
            Self::Cut => Some("Ctrl+X"),
            Self::Copy => Some("Ctrl+C"),
            Self::Paste => Some("Ctrl+V"),
            Self::SceneHierarchy
            | Self::UiHierarchy
            | Self::BlueprintHierarchy
            | Self::Documentation
            | Self::About => None,
        }
    }
}

pub const FILE_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::NewProject,
    CellEditorCommand::OpenProject,
    CellEditorCommand::SaveProject,
    CellEditorCommand::NewBlueprint,
    CellEditorCommand::NewUi,
    CellEditorCommand::NewScene,
];

pub const EDIT_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::Undo,
    CellEditorCommand::Redo,
    CellEditorCommand::Cut,
    CellEditorCommand::Copy,
    CellEditorCommand::Paste,
];

pub const VIEW_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::SceneHierarchy,
    CellEditorCommand::UiHierarchy,
    CellEditorCommand::BlueprintHierarchy,
];

pub const HELP_COMMANDS: &[CellEditorCommand] =
    &[CellEditorCommand::Documentation, CellEditorCommand::About];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CellEditorCommandGroup {
    pub title: &'static str,
    pub commands: &'static [CellEditorCommand],
}

pub const COMMAND_GROUPS: &[CellEditorCommandGroup] = &[
    CellEditorCommandGroup {
        title: "文件",
        commands: FILE_COMMANDS,
    },
    CellEditorCommandGroup {
        title: "编辑",
        commands: EDIT_COMMANDS,
    },
    CellEditorCommandGroup {
        title: "视图",
        commands: VIEW_COMMANDS,
    },
    CellEditorCommandGroup {
        title: "帮助",
        commands: HELP_COMMANDS,
    },
];

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CellEditorCommandContext {
    pub selected_entries: Vec<ProjectBrowserEntryRef>,
    pub destination: Option<ProjectBrowserEntryRef>,
    pub new_project: Option<ProjectSelection>,
    pub open_project: Option<ProjectSelection>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectSelectionPurpose {
    Create,
    Open,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CellEditorCommandExecution {
    Completed(ProjectControllerOutcome),
    NeedsProjectSelection(ProjectSelectionPurpose),
    OpenHierarchy(EditorKind),
}

pub struct CellEditorCommandRegistry {
    commands: BTreeMap<&'static str, CellEditorCommand>,
}

impl CellEditorCommandRegistry {
    pub fn new() -> Self {
        let mut commands = BTreeMap::new();
        for group in COMMAND_GROUPS {
            for command in group.commands {
                assert!(
                    commands.insert(command.id(), *command).is_none(),
                    "duplicate Cell Editor command id {}",
                    command.id()
                );
            }
        }
        Self { commands }
    }

    pub fn resolve(&self, id: &str) -> Option<CellEditorCommand> {
        self.commands.get(id).copied()
    }

    pub const fn groups(&self) -> &'static [CellEditorCommandGroup] {
        COMMAND_GROUPS
    }

    pub fn input_config(&self) -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                contexts: [(
                    name: "cell-editor-shortcuts",
                    priority: 1000,
                    enabled: true,
                    actions: [
                        (name: "blueprint.canvas.pan_pixel_scroll", kind: axis2_d, bindings: [(type: "pointer_scroll", unit: "pixel", sensitivity: 1.0)]),
                        (name: "blueprint.canvas.pan_trackpad", kind: axis2_d, bindings: [(type: "touchpad_swipe", sensitivity: 1.0)]),
                        (name: "blueprint.canvas.zoom_wheel", kind: axis1_d, bindings: [(type: "pointer_scroll", unit: "line", sensitivity: 1.0)]),
                        (name: "blueprint.canvas.zoom_pinch", kind: axis1_d, bindings: [(type: "touchpad_pinch", sensitivity: 1.0)]),
                        (name: "ui.canvas.zoom_pinch", kind: axis1_d, bindings: [(type: "touchpad_pinch", sensitivity: 1.0)]),
                        (name: "blueprint.run", bindings: [(type: "keyboard", key: "Space")]),
                        (name: "blueprint.reset_view", bindings: [(type: "keyboard", key: "Digit0")]),
                        (name: "shortcut.command", bindings: [
                            (type: "keyboard", key: "SuperLeft"),
                            (type: "keyboard", key: "SuperRight"),
                            (type: "keyboard", key: "ControlLeft"),
                            (type: "keyboard", key: "ControlRight"),
                        ]),
                        (name: "shortcut.shift", bindings: [
                            (type: "keyboard", key: "ShiftLeft"),
                            (type: "keyboard", key: "ShiftRight"),
                        ]),
                        (name: "shortcut.alt", bindings: [
                            (type: "keyboard", key: "AltLeft"),
                            (type: "keyboard", key: "AltRight"),
                        ]),
                        (name: "file.new-project", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                            (type: "chord", action: "shortcut.shift"),
                        ], bindings: [(type: "keyboard", key: "KeyN")]),
                        (name: "file.open-project", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyO")]),
                        (name: "file.save-project", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyS")]),
                        (name: "file.new-blueprint", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                            (type: "chord", action: "shortcut.alt"),
                        ], bindings: [(type: "keyboard", key: "KeyB")]),
                        (name: "file.new-ui", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                            (type: "chord", action: "shortcut.alt"),
                        ], bindings: [(type: "keyboard", key: "KeyU")]),
                        (name: "file.new-scene", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                            (type: "chord", action: "shortcut.alt"),
                        ], bindings: [(type: "keyboard", key: "KeyS")]),
                        (name: "edit.undo", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyZ")]),
                        (name: "edit.redo", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                            (type: "chord", action: "shortcut.shift"),
                        ], bindings: [(type: "keyboard", key: "KeyZ")]),
                        (name: "edit.redo-alternate", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyY")]),
                        (name: "edit.cut", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyX")]),
                        (name: "edit.copy", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyC")]),
                        (name: "edit.paste", consume: true, triggers: [
                            (type: "chord", action: "shortcut.command"),
                        ], bindings: [(type: "keyboard", key: "KeyV")]),
                    ],
                )],
            )"#,
        )
        .expect("Cell Editor shortcut configuration must remain valid")
    }

    pub fn triggered_command(&self, input: &InputFrame) -> Option<CellEditorCommand> {
        for command in [
            CellEditorCommand::NewProject,
            CellEditorCommand::OpenProject,
            CellEditorCommand::NewBlueprint,
            CellEditorCommand::NewUi,
            CellEditorCommand::NewScene,
            CellEditorCommand::SaveProject,
            CellEditorCommand::Redo,
            CellEditorCommand::Undo,
            CellEditorCommand::Cut,
            CellEditorCommand::Copy,
            CellEditorCommand::Paste,
        ] {
            if input.just_triggered(command.id()) {
                return Some(command);
            }
        }
        input
            .just_triggered("edit.redo-alternate")
            .then_some(CellEditorCommand::Redo)
    }

    pub fn is_enabled(
        &self,
        command: CellEditorCommand,
        context: &CellEditorCommandContext,
        project: &ProjectController,
    ) -> bool {
        match command {
            CellEditorCommand::NewProject => project.can_select_project(),
            CellEditorCommand::OpenProject => project.can_open_project(),
            CellEditorCommand::SceneHierarchy
            | CellEditorCommand::UiHierarchy
            | CellEditorCommand::BlueprintHierarchy
            | CellEditorCommand::Documentation
            | CellEditorCommand::About => true,
            CellEditorCommand::SaveProject
            | CellEditorCommand::NewBlueprint
            | CellEditorCommand::NewUi
            | CellEditorCommand::NewScene => project.can_modify_project(),
            CellEditorCommand::Undo => project.can_undo(),
            CellEditorCommand::Redo => project.can_redo(),
            CellEditorCommand::Cut => {
                project.can_modify_project() && !context.selected_entries.is_empty()
            }
            CellEditorCommand::Copy => !context.selected_entries.is_empty(),
            CellEditorCommand::Paste => project.can_paste(),
        }
    }

    pub fn execute(
        &self,
        command: CellEditorCommand,
        context: CellEditorCommandContext,
        project: &mut ProjectController,
    ) -> CellEditorCommandExecution {
        let outcome = match command {
            CellEditorCommand::NewProject => {
                let Some(selection) = context.new_project else {
                    return CellEditorCommandExecution::NeedsProjectSelection(
                        ProjectSelectionPurpose::Create,
                    );
                };
                project.create_project(selection)
            }
            CellEditorCommand::OpenProject => {
                let Some(selection) = context.open_project else {
                    return CellEditorCommandExecution::NeedsProjectSelection(
                        ProjectSelectionPurpose::Open,
                    );
                };
                project.open_project(selection)
            }
            CellEditorCommand::SaveProject => project.save_project(),
            CellEditorCommand::NewBlueprint => project.create_asset(
                context.destination.as_ref(),
                ProjectAssetTemplate::Blueprint,
            ),
            CellEditorCommand::NewUi => {
                project.create_asset(context.destination.as_ref(), ProjectAssetTemplate::Ui)
            }
            CellEditorCommand::NewScene => {
                project.create_asset(context.destination.as_ref(), ProjectAssetTemplate::Scene)
            }
            CellEditorCommand::Undo => project.handle("project", ProjectExplorerAction::Undo),
            CellEditorCommand::Redo => project.handle("project", ProjectExplorerAction::Redo),
            CellEditorCommand::Cut => project.copy_entries(context.selected_entries, true),
            CellEditorCommand::Copy => project.copy_entries(context.selected_entries, false),
            CellEditorCommand::Paste => project.paste_entries(context.destination.as_ref()),
            CellEditorCommand::SceneHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Scene);
            }
            CellEditorCommand::UiHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Ui);
            }
            CellEditorCommand::BlueprintHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Blueprint);
            }
            CellEditorCommand::Documentation => status("Cell 文档：docs/README.md"),
            CellEditorCommand::About => {
                status("Cell Editor · Blueprint / UI / Scene Unified Workbench")
            }
        };
        CellEditorCommandExecution::Completed(outcome)
    }
}

impl Default for CellEditorCommandRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn status(message: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: message.into(),
        ..ProjectControllerOutcome::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::{InputEvent, InputManager};
    use winit::{event::ElementState, keyboard::KeyCode};

    #[test]
    fn registry_resolves_every_stable_command_id_once() {
        let registry = CellEditorCommandRegistry::new();
        let count = COMMAND_GROUPS
            .iter()
            .map(|group| group.commands.len())
            .sum::<usize>();

        assert_eq!(registry.commands.len(), count);
        for group in registry.groups() {
            for command in group.commands {
                assert_eq!(registry.resolve(command.id()), Some(*command));
                assert!(!command.title().is_empty());
            }
        }
        assert_eq!(registry.resolve("unknown.command"), None);
        let config = registry.input_config();
        let action_names = config.contexts[0]
            .action_configs()
            .map(|action| action.name.as_str())
            .collect::<Vec<_>>();
        assert!(action_names.contains(&"file.new-project"));
        assert!(action_names.contains(&"file.open-project"));
        assert!(action_names.contains(&"file.save-project"));
        assert!(action_names.contains(&"edit.undo"));
        assert!(action_names.contains(&"edit.redo"));
        assert!(action_names.contains(&"ui.canvas.zoom_pinch"));
        assert_eq!(
            CellEditorCommand::NewProject.accelerator(),
            Some("CmdOrCtrl+Shift+N")
        );
        assert_eq!(CellEditorCommand::Redo.title_shortcut(), Some("Ctrl+Y"));
    }

    #[test]
    fn view_commands_open_the_requested_hierarchy_without_a_project() {
        let registry = CellEditorCommandRegistry::new();
        let mut project = ProjectController::new();
        assert_eq!(
            registry
                .groups()
                .iter()
                .map(|group| group.title)
                .collect::<Vec<_>>(),
            vec!["文件", "编辑", "视图", "帮助"]
        );
        for (command, kind) in [
            (CellEditorCommand::SceneHierarchy, EditorKind::Scene),
            (CellEditorCommand::UiHierarchy, EditorKind::Ui),
            (CellEditorCommand::BlueprintHierarchy, EditorKind::Blueprint),
        ] {
            let context = CellEditorCommandContext::default();
            assert!(registry.is_enabled(command, &context, &project));
            assert_eq!(
                registry.execute(command, context, &mut project),
                CellEditorCommandExecution::OpenHierarchy(kind)
            );
        }
    }

    #[test]
    fn common_shortcuts_trigger_the_registered_commands() {
        let registry = CellEditorCommandRegistry::new();
        let mut input = InputManager::new();
        input.apply_config(registry.input_config()).unwrap();

        input.handle_input_event(InputEvent::keyboard(
            KeyCode::ControlLeft,
            ElementState::Pressed,
        ));
        input.handle_input_event(InputEvent::keyboard(
            KeyCode::ShiftLeft,
            ElementState::Pressed,
        ));
        input.handle_input_event(InputEvent::keyboard(KeyCode::KeyN, ElementState::Pressed));
        let frame = input.next_frame();
        assert_eq!(
            registry.triggered_command(&frame),
            Some(CellEditorCommand::NewProject)
        );

        input.handle_input_event(InputEvent::keyboard(KeyCode::KeyN, ElementState::Released));
        input.handle_input_event(InputEvent::keyboard(KeyCode::KeyZ, ElementState::Pressed));
        let frame = input.next_frame();
        assert_eq!(
            registry.triggered_command(&frame),
            Some(CellEditorCommand::Redo)
        );
    }

    #[test]
    fn commands_exist_without_any_menu_presentation() {
        let registry = CellEditorCommandRegistry::new();
        let mut project = ProjectController::new();

        let outcome = registry.execute(
            CellEditorCommand::Documentation,
            CellEditorCommandContext::default(),
            &mut project,
        );
        assert_eq!(
            outcome,
            CellEditorCommandExecution::Completed(status("Cell 文档：docs/README.md"))
        );

        let outcome = registry.execute(
            CellEditorCommand::NewProject,
            CellEditorCommandContext::default(),
            &mut project,
        );
        assert_eq!(
            outcome,
            CellEditorCommandExecution::NeedsProjectSelection(ProjectSelectionPurpose::Create)
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn parameterized_project_commands_create_and_open_real_workspaces() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("CommandProject.cell");
        let path = root.to_string_lossy().into_owned();
        let registry = CellEditorCommandRegistry::new();
        let mut project = ProjectController::new();

        let created = registry.execute(
            CellEditorCommand::NewProject,
            CellEditorCommandContext {
                new_project: Some(ProjectSelection::NativePath(path.clone())),
                ..CellEditorCommandContext::default()
            },
            &mut project,
        );
        let CellEditorCommandExecution::Completed(created) = created else {
            panic!("create command should complete with a supplied path");
        };
        let created = project.complete_pending_for_test(created);
        assert!(created.model_changed, "{}", created.status);
        assert!(root.join("project.json").is_file());
        assert!(root.join(".cell/catalog.json").is_file());

        let already_open = registry.execute(
            CellEditorCommand::OpenProject,
            CellEditorCommandContext {
                open_project: Some(ProjectSelection::NativePath(path.clone())),
                ..CellEditorCommandContext::default()
            },
            &mut project,
        );
        let CellEditorCommandExecution::Completed(already_open) = already_open else {
            panic!("open command should accept the current project path");
        };
        let already_open = project.complete_pending_for_test(already_open);
        assert!(already_open.status.contains("已打开"));

        drop(project);
        let mut reopened = ProjectController::new();
        let opened = registry.execute(
            CellEditorCommand::OpenProject,
            CellEditorCommandContext {
                open_project: Some(ProjectSelection::NativePath(path)),
                ..CellEditorCommandContext::default()
            },
            &mut reopened,
        );
        let CellEditorCommandExecution::Completed(opened) = opened else {
            panic!("open command should complete with a supplied path");
        };
        let opened = reopened.complete_pending_for_test(opened);
        assert!(opened.model_changed, "{}", opened.status);
    }
}
