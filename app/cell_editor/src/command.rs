use std::collections::BTreeMap;

use eui_components::ProjectExplorerAction;

use crate::project_controller::{
    ProjectAssetTemplate, ProjectController, ProjectControllerOutcome,
};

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
            Self::Documentation => "Cell 文档",
            Self::About => "关于 Cell Editor",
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
        title: "帮助",
        commands: HELP_COMMANDS,
    },
];

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CellEditorCommandContext {
    pub selected_entries: Vec<String>,
    pub destination_key: Option<String>,
    pub new_project_path: Option<String>,
    pub open_project_path: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectPathPurpose {
    Create,
    Open,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CellEditorCommandExecution {
    Completed(ProjectControllerOutcome),
    NeedsProjectPath(ProjectPathPurpose),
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

    pub fn execute(
        &self,
        command: CellEditorCommand,
        context: CellEditorCommandContext,
        project: &mut ProjectController,
    ) -> CellEditorCommandExecution {
        let outcome = match command {
            CellEditorCommand::NewProject => {
                let Some(path) = context.new_project_path else {
                    return CellEditorCommandExecution::NeedsProjectPath(
                        ProjectPathPurpose::Create,
                    );
                };
                project.create_project(&path)
            }
            CellEditorCommand::OpenProject => {
                let Some(path) = context.open_project_path else {
                    return CellEditorCommandExecution::NeedsProjectPath(ProjectPathPurpose::Open);
                };
                project.open_project(&path)
            }
            CellEditorCommand::SaveProject => project.save_project(),
            CellEditorCommand::NewBlueprint => project.create_asset(
                context.destination_key.as_deref(),
                ProjectAssetTemplate::Blueprint,
            ),
            CellEditorCommand::NewUi => {
                project.create_asset(context.destination_key.as_deref(), ProjectAssetTemplate::Ui)
            }
            CellEditorCommand::NewScene => project.create_asset(
                context.destination_key.as_deref(),
                ProjectAssetTemplate::Scene,
            ),
            CellEditorCommand::Undo => project.handle(ProjectExplorerAction::Undo),
            CellEditorCommand::Redo => project.handle(ProjectExplorerAction::Redo),
            CellEditorCommand::Cut => project.copy_entries(context.selected_entries, true),
            CellEditorCommand::Copy => project.copy_entries(context.selected_entries, false),
            CellEditorCommand::Paste => project.paste_entries(context.destination_key.as_deref()),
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
            CellEditorCommandExecution::NeedsProjectPath(ProjectPathPurpose::Create)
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
                new_project_path: Some(path.clone()),
                ..CellEditorCommandContext::default()
            },
            &mut project,
        );
        let CellEditorCommandExecution::Completed(created) = created else {
            panic!("create command should complete with a supplied path");
        };
        assert!(created.model_changed, "{}", created.status);
        assert!(root.join("project.json").is_file());
        assert!(root.join(".cell/catalog.json").is_file());

        let already_open = registry.execute(
            CellEditorCommand::OpenProject,
            CellEditorCommandContext {
                open_project_path: Some(path.clone()),
                ..CellEditorCommandContext::default()
            },
            &mut project,
        );
        let CellEditorCommandExecution::Completed(already_open) = already_open else {
            panic!("open command should accept the current project path");
        };
        assert!(already_open.status.contains("已打开"));

        drop(project);
        let mut reopened = ProjectController::new();
        let opened = registry.execute(
            CellEditorCommand::OpenProject,
            CellEditorCommandContext {
                open_project_path: Some(path),
                ..CellEditorCommandContext::default()
            },
            &mut reopened,
        );
        let CellEditorCommandExecution::Completed(opened) = opened else {
            panic!("open command should complete with a supplied path");
        };
        assert!(opened.model_changed, "{}", opened.status);
    }
}
