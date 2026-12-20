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
    ImportProject,
    ImportGlb,
    SaveProject,
    SaveProjectAs,
    ExportSavedNativeRun,
    ExportSavedWebRun,
    ProjectSettings,
    PreviewCurrentResource,
    TestCurrentUi,
    TryCurrentGraph,
    RunProject,
    DebugProject,
    PauseProject,
    ResumeProject,
    StopProject,
    CreateCheckpoint,
    SetMainEntrypoint,
    ClearMainEntrypoint,
    NewBlueprint,
    NewUi,
    NewScene,
    NewPrefab,
    NewRenderRecipe,
    NewParticleSystem,
    VerifyRenderRecipeWrite,
    VerifyMaterialWrite,
    RecoverMaterialResetHistory,
    RecoverRenderRecipeResetHistory,
    ImportImages,
    ImportHdrTexture,
    VerifyHdrImport,
    ReopenHdrReadOnly,
    RecoverHdrPublicationResetHistory,
    ImportAudio,
    ImportFunctionPackage,
    ImportGaussian,
    ImportResources,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    Duplicate,
    Rename,
    SelectAll,
    SceneHierarchy,
    ModelHierarchy,
    UiHierarchy,
    BlueprintHierarchy,
    ParticleHierarchy,
    BlueprintVariables,
    BlueprintFunctions,
    ManageFunctionLibraries,
    BlueprintMaximize,
    OutputConsole,
    StartPage,
    Documentation,
    About,
}

impl CellEditorCommand {
    pub const fn id(self) -> &'static str {
        match self {
            Self::NewProject => "file.new-project",
            Self::OpenProject => "file.open-project",
            Self::ImportProject => "file.import-project",
            Self::ImportGlb => "file.import-glb",
            Self::SaveProject => "file.save-project",
            Self::SaveProjectAs => "file.save-project-as",
            Self::ExportSavedNativeRun => "file.export-saved-native-run",
            Self::ExportSavedWebRun => "file.export-saved-web-run",
            Self::ProjectSettings => "file.project-settings",
            Self::PreviewCurrentResource => "run.preview-resource",
            Self::TestCurrentUi => "run.test-ui",
            Self::TryCurrentGraph => "run.try-graph",
            Self::RunProject => "run.project",
            Self::DebugProject => "run.debug-project",
            Self::PauseProject => "run.pause",
            Self::ResumeProject => "run.resume",
            Self::StopProject => "run.stop",
            Self::CreateCheckpoint => "file.create-checkpoint",
            Self::SetMainEntrypoint => "file.set-main-entrypoint",
            Self::ClearMainEntrypoint => "file.clear-main-entrypoint",
            Self::NewBlueprint => "file.new-blueprint",
            Self::NewUi => "file.new-ui",
            Self::NewScene => "file.new-scene",
            Self::NewPrefab => "file.new-prefab",
            Self::NewRenderRecipe => "file.new-render-recipe",
            Self::NewParticleSystem => "file.new-particle-system",
            Self::VerifyRenderRecipeWrite => "file.verify-render-recipe-write",
            Self::VerifyMaterialWrite => "file.verify-material-write",
            Self::RecoverMaterialResetHistory => "file.recover-material-reset-history",
            Self::RecoverRenderRecipeResetHistory => "file.recover-render-recipe-reset-history",
            Self::ImportImages => "file.import-images",
            Self::ImportHdrTexture => "file.import-hdr-texture",
            Self::VerifyHdrImport => "file.verify-hdr-import",
            Self::ReopenHdrReadOnly => "file.reopen-hdr-readonly",
            Self::RecoverHdrPublicationResetHistory => "file.recover-hdr-publication-reset-history",
            Self::ImportAudio => "file.import-audio",
            Self::ImportFunctionPackage => "file.import-function-package",
            Self::ImportGaussian => "file.import-gaussian",
            Self::ImportResources => "file.import-resources",
            Self::Undo => "edit.undo",
            Self::Redo => "edit.redo",
            Self::Cut => "edit.cut",
            Self::Copy => "edit.copy",
            Self::Paste => "edit.paste",
            Self::Delete => "edit.delete",
            Self::Duplicate => "edit.duplicate",
            Self::Rename => "edit.rename",
            Self::SelectAll => "edit.select-all",
            Self::SceneHierarchy => "view.scene-hierarchy",
            Self::ModelHierarchy => "view.model-hierarchy",
            Self::UiHierarchy => "view.ui-hierarchy",
            Self::BlueprintHierarchy => "view.blueprint-hierarchy",
            Self::ParticleHierarchy => "view.particle-hierarchy",
            Self::BlueprintVariables => "view.blueprint-variables",
            Self::BlueprintFunctions => "view.blueprint-functions",
            Self::ManageFunctionLibraries => "run.function-library-authorization",
            Self::BlueprintMaximize => "view.blueprint-maximize",
            Self::OutputConsole => "view.output-console",
            Self::StartPage => "help.start-page",
            Self::Documentation => "help.documentation",
            Self::About => "help.about",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::NewProject => "创建项目",
            Self::OpenProject => "打开项目",
            Self::ImportProject => "导入项目…",
            Self::ImportGlb => "导入 glTF / GLB…",
            Self::SaveProject => "保存项目",
            Self::SaveProjectAs => "另存为…",
            Self::ExportSavedNativeRun => "发布已保存项目（Native）…",
            Self::ExportSavedWebRun => "发布已保存项目（Web 目标）…",
            Self::ProjectSettings => "项目设置…",
            Self::PreviewCurrentResource => "预览当前资源",
            Self::TestCurrentUi => "测试当前界面",
            Self::TryCurrentGraph => "试跑当前图",
            Self::RunProject => "运行项目",
            Self::DebugProject => "调试项目",
            Self::PauseProject => "暂停运行",
            Self::ResumeProject => "继续运行",
            Self::StopProject => "终止运行",
            Self::CreateCheckpoint => "创建检查点",
            Self::SetMainEntrypoint => "将选中资源设为主入口",
            Self::ClearMainEntrypoint => "清空项目主入口",
            Self::NewBlueprint => "创建蓝图",
            Self::NewUi => "创建 UI",
            Self::NewScene => "创建场景",
            Self::NewPrefab => "创建预设件",
            Self::NewRenderRecipe => "创建渲染配方",
            Self::NewParticleSystem => "创建特效",
            Self::VerifyRenderRecipeWrite => "核实配方写入结果",
            Self::VerifyMaterialWrite => "核实材质写入结果",
            Self::RecoverMaterialResetHistory => "恢复材质发布（重置撤销历史）",
            Self::RecoverRenderRecipeResetHistory => "恢复配方发布（重置撤销历史）",
            Self::ImportImages => "导入图片",
            Self::ImportHdrTexture => "导入 HDR 纹理…",
            Self::VerifyHdrImport => "核实 HDR 导入结果",
            Self::ReopenHdrReadOnly => "只读重开 HDR 导入项目…",
            Self::RecoverHdrPublicationResetHistory => "恢复 HDR 发布（重置撤销历史）",
            Self::ImportAudio => "导入声音…",
            Self::ImportFunctionPackage => "导入函数包…",
            Self::ImportGaussian => "导入高斯模型",
            Self::ImportResources => "导入资源…",
            Self::Undo => "撤销",
            Self::Redo => "恢复",
            Self::Cut => "剪切",
            Self::Copy => "复制",
            Self::Paste => "粘贴",
            Self::Delete => "删除",
            Self::Duplicate => "生成副本",
            Self::Rename => "重命名",
            Self::SelectAll => "全选",
            Self::SceneHierarchy => "场景层级",
            Self::ModelHierarchy => "模型层级",
            Self::UiHierarchy => "UI 层级",
            Self::BlueprintHierarchy => "蓝图层级",
            Self::ParticleHierarchy => "特效层级",
            Self::BlueprintVariables => "当前蓝图变量",
            Self::BlueprintFunctions => "当前蓝图函数",
            Self::ManageFunctionLibraries => "函数包执行授权…",
            Self::BlueprintMaximize => "蓝图全屏 / 恢复",
            Self::OutputConsole => "输出控制台",
            Self::StartPage => "开始页面",
            Self::Documentation => "Cell 文档",
            Self::About => "关于 Cell Editor",
        }
    }

    pub const fn accelerator(self) -> Option<&'static str> {
        match self {
            Self::BlueprintMaximize => Some("CmdOrCtrl+Space"),
            Self::NewProject => Some("CmdOrCtrl+Shift+N"),
            Self::OpenProject => Some("CmdOrCtrl+O"),
            Self::SaveProject => Some("CmdOrCtrl+S"),
            Self::SaveProjectAs => Some("CmdOrCtrl+Shift+S"),
            Self::RunProject => Some("CmdOrCtrl+R"),
            Self::NewBlueprint => Some("CmdOrCtrl+Alt+B"),
            Self::NewUi => Some("CmdOrCtrl+Alt+U"),
            Self::NewScene => Some("CmdOrCtrl+Alt+S"),
            Self::Undo => Some("CmdOrCtrl+Z"),
            Self::Redo => Some("CmdOrCtrl+Shift+Z"),
            Self::Cut => Some("CmdOrCtrl+X"),
            Self::Copy => Some("CmdOrCtrl+C"),
            Self::Paste => Some("CmdOrCtrl+V"),
            Self::Duplicate => Some("CmdOrCtrl+D"),
            Self::SelectAll => Some("CmdOrCtrl+A"),
            Self::ProjectSettings
            | Self::PreviewCurrentResource
            | Self::TestCurrentUi
            | Self::TryCurrentGraph
            | Self::DebugProject
            | Self::PauseProject
            | Self::ResumeProject
            | Self::StopProject
            | Self::Delete
            | Self::CreateCheckpoint
            | Self::SetMainEntrypoint
            | Self::ClearMainEntrypoint
            | Self::ImportProject
            | Self::ImportGlb
            | Self::Rename
            | Self::ImportImages
            | Self::ImportHdrTexture
            | Self::VerifyHdrImport
            | Self::ReopenHdrReadOnly
            | Self::RecoverHdrPublicationResetHistory
            | Self::ImportAudio
            | Self::ImportFunctionPackage
            | Self::ExportSavedNativeRun
            | Self::ExportSavedWebRun
            | Self::ImportGaussian
            | Self::ImportResources
            | Self::NewPrefab
            | Self::NewRenderRecipe
            | Self::NewParticleSystem
            | Self::VerifyRenderRecipeWrite
            | Self::VerifyMaterialWrite
            | Self::RecoverMaterialResetHistory
            | Self::RecoverRenderRecipeResetHistory
            | Self::SceneHierarchy
            | Self::ModelHierarchy
            | Self::UiHierarchy
            | Self::BlueprintHierarchy
            | Self::ParticleHierarchy
            | Self::BlueprintVariables
            | Self::BlueprintFunctions
            | Self::ManageFunctionLibraries
            | Self::OutputConsole
            | Self::StartPage
            | Self::Documentation
            | Self::About => None,
        }
    }

    pub const fn title_shortcut(self) -> Option<&'static str> {
        macro_rules! primary {
            ($keys:literal) => {
                Some(if cfg!(target_os = "macos") {
                    concat!("Cmd+", $keys)
                } else {
                    concat!("Ctrl+", $keys)
                })
            };
        }
        match self {
            Self::BlueprintMaximize => primary!("Space"),
            Self::NewProject => primary!("Shift+N"),
            Self::OpenProject => primary!("O"),
            Self::SaveProject => primary!("S"),
            Self::SaveProjectAs => primary!("Shift+S"),
            Self::RunProject => primary!("R"),
            Self::NewBlueprint => primary!("Alt+B"),
            Self::NewUi => primary!("Alt+U"),
            Self::NewScene => primary!("Alt+S"),
            Self::Undo => primary!("Z"),
            Self::Redo if cfg!(target_os = "macos") => primary!("Shift+Z"),
            Self::Redo => Some("Ctrl+Y"),
            Self::Cut => primary!("X"),
            Self::Copy => primary!("C"),
            Self::Paste => primary!("V"),
            Self::Delete => Some("Delete / Backspace"),
            Self::Duplicate => primary!("D"),
            Self::Rename => Some("F2"),
            Self::SelectAll => primary!("A"),
            Self::ProjectSettings
            | Self::PreviewCurrentResource
            | Self::TestCurrentUi
            | Self::TryCurrentGraph
            | Self::DebugProject
            | Self::PauseProject
            | Self::ResumeProject
            | Self::StopProject
            | Self::ImportImages
            | Self::ImportHdrTexture
            | Self::VerifyHdrImport
            | Self::ReopenHdrReadOnly
            | Self::RecoverHdrPublicationResetHistory
            | Self::ImportAudio
            | Self::ImportFunctionPackage
            | Self::ExportSavedNativeRun
            | Self::ExportSavedWebRun
            | Self::NewPrefab
            | Self::NewRenderRecipe
            | Self::NewParticleSystem
            | Self::VerifyRenderRecipeWrite
            | Self::VerifyMaterialWrite
            | Self::RecoverMaterialResetHistory
            | Self::RecoverRenderRecipeResetHistory
            | Self::CreateCheckpoint
            | Self::SetMainEntrypoint
            | Self::ClearMainEntrypoint
            | Self::ImportProject
            | Self::ImportGlb
            | Self::ImportGaussian
            | Self::ImportResources
            | Self::SceneHierarchy
            | Self::ModelHierarchy
            | Self::UiHierarchy
            | Self::BlueprintHierarchy
            | Self::ParticleHierarchy
            | Self::BlueprintVariables
            | Self::BlueprintFunctions
            | Self::ManageFunctionLibraries
            | Self::OutputConsole
            | Self::StartPage
            | Self::Documentation
            | Self::About => None,
        }
    }
}

pub const FILE_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::NewProject,
    CellEditorCommand::OpenProject,
    CellEditorCommand::ImportProject,
    CellEditorCommand::ImportGlb,
    CellEditorCommand::SaveProject,
    CellEditorCommand::SaveProjectAs,
    CellEditorCommand::ExportSavedNativeRun,
    CellEditorCommand::ExportSavedWebRun,
    CellEditorCommand::ProjectSettings,
    CellEditorCommand::CreateCheckpoint,
    CellEditorCommand::SetMainEntrypoint,
    CellEditorCommand::ClearMainEntrypoint,
    CellEditorCommand::NewBlueprint,
    CellEditorCommand::NewUi,
    CellEditorCommand::NewScene,
    CellEditorCommand::NewPrefab,
    CellEditorCommand::NewRenderRecipe,
    CellEditorCommand::NewParticleSystem,
    CellEditorCommand::VerifyRenderRecipeWrite,
    CellEditorCommand::VerifyMaterialWrite,
    CellEditorCommand::RecoverMaterialResetHistory,
    CellEditorCommand::RecoverRenderRecipeResetHistory,
    CellEditorCommand::ImportImages,
    CellEditorCommand::ImportHdrTexture,
    CellEditorCommand::VerifyHdrImport,
    CellEditorCommand::ReopenHdrReadOnly,
    CellEditorCommand::RecoverHdrPublicationResetHistory,
    CellEditorCommand::ImportAudio,
    CellEditorCommand::ImportFunctionPackage,
    CellEditorCommand::ImportGaussian,
    CellEditorCommand::ImportResources,
];

pub const EDIT_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::Undo,
    CellEditorCommand::Redo,
    CellEditorCommand::Cut,
    CellEditorCommand::Copy,
    CellEditorCommand::Paste,
    CellEditorCommand::Duplicate,
    CellEditorCommand::Rename,
    CellEditorCommand::Delete,
    CellEditorCommand::SelectAll,
];

pub const RUN_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::RunProject,
    CellEditorCommand::DebugProject,
    CellEditorCommand::ManageFunctionLibraries,
    CellEditorCommand::PreviewCurrentResource,
    CellEditorCommand::TestCurrentUi,
    CellEditorCommand::PauseProject,
    CellEditorCommand::ResumeProject,
    CellEditorCommand::StopProject,
];
pub const VIEW_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::SceneHierarchy,
    CellEditorCommand::ModelHierarchy,
    CellEditorCommand::UiHierarchy,
    CellEditorCommand::BlueprintHierarchy,
    CellEditorCommand::ParticleHierarchy,
    CellEditorCommand::BlueprintVariables,
    CellEditorCommand::BlueprintFunctions,
    CellEditorCommand::BlueprintMaximize,
    CellEditorCommand::OutputConsole,
];

pub const HELP_COMMANDS: &[CellEditorCommand] = &[
    CellEditorCommand::StartPage,
    CellEditorCommand::Documentation,
    CellEditorCommand::About,
];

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
        title: "运行",
        commands: RUN_COMMANDS,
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
    pub save_project_as: Option<ProjectSelection>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectSelectionPurpose {
    Create,
    Open,
    SaveAs,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CellEditorCommandExecution {
    Completed(ProjectControllerOutcome),
    NeedsProjectSelection(ProjectSelectionPurpose),
    NeedsImageSelection,
    NeedsHdrTextureSelection,
    NeedsAudioSelection,
    NeedsFunctionPackageSelection,
    OpenFunctionLibraries,
    NeedsGaussianSelection,
    NeedsResourceSelection,
    NeedsProjectImport,
    NeedsProjectSettings,
    NeedsGlbSelection,
    OpenHierarchy(EditorKind),
    OpenParticleHierarchy,
    OpenVariables,
    OpenFunctions,
    ToggleOutputConsole,
    ToggleBlueprintMaximize,
    OpenStartPage,
    ApplicationRuntime(CellEditorCommand),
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
        // Resource-context graph trials have current toolbar/run-target callers.
        // Register the contextual command outside the project Run menu.
        commands.insert(
            CellEditorCommand::TryCurrentGraph.id(),
            CellEditorCommand::TryCurrentGraph,
        );
        Self { commands }
    }

    pub fn resolve(&self, id: &str) -> Option<CellEditorCommand> {
        // Older menu bindings keep working, but now enter the format-dispatching chooser.
        let id = if id == "file.import-effect" {
            "file.import-resources"
        } else {
            id
        };
        self.commands.get(id).copied()
    }

    pub const fn groups(&self) -> &'static [CellEditorCommandGroup] {
        COMMAND_GROUPS
    }

    pub fn input_config_source() -> &'static str {
        include_str!("../input/cell_editor.input.ron")
    }

    pub fn input_config(&self) -> InputConfig {
        InputConfig::from_ron_str(Self::input_config_source())
            .expect("Cell Editor shortcut configuration must remain valid")
    }

    pub fn triggered_command(&self, input: &InputFrame) -> Option<CellEditorCommand> {
        for command in [
            CellEditorCommand::BlueprintMaximize,
            CellEditorCommand::RunProject,
            CellEditorCommand::NewProject,
            CellEditorCommand::OpenProject,
            CellEditorCommand::NewBlueprint,
            CellEditorCommand::NewUi,
            CellEditorCommand::NewScene,
            CellEditorCommand::SaveProjectAs,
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
        #[cfg(not(target_arch = "wasm32"))]
        if project.saved_open_preview().is_some() {
            return false;
        }
        match command {
            CellEditorCommand::BlueprintMaximize => project.blueprint_snapshot().is_some(),
            CellEditorCommand::ManageFunctionLibraries => project.has_open_project(),
            CellEditorCommand::ExportSavedNativeRun | CellEditorCommand::ExportSavedWebRun => {
                project.has_open_project()
                    && !project.has_pending_operation()
                    && !project.has_pending_publication()
            }
            CellEditorCommand::ProjectSettings => {
                project.has_open_project() && !project.has_pending_operation()
            }
            CellEditorCommand::PreviewCurrentResource
            | CellEditorCommand::TryCurrentGraph
            | CellEditorCommand::TestCurrentUi => project.active_document().is_some(),
            CellEditorCommand::RunProject
            | CellEditorCommand::DebugProject
            | CellEditorCommand::PauseProject
            | CellEditorCommand::ResumeProject
            | CellEditorCommand::StopProject => project.current_project_id().is_some(),
            CellEditorCommand::NewProject => project.can_select_project(),
            CellEditorCommand::OpenProject => project.can_open_project(),

            CellEditorCommand::ImportProject => {
                project.project_service_ready() && project.can_select_project()
            }
            CellEditorCommand::VerifyMaterialWrite => {
                !project.has_pending_operation() && project.has_unknown_material_write()
            }
            CellEditorCommand::RecoverMaterialResetHistory => {
                !project.has_pending_operation() && project.can_recover_material_write()
            }
            CellEditorCommand::RecoverRenderRecipeResetHistory => {
                !project.has_pending_operation() && project.can_recover_render_recipe_write()
            }
            CellEditorCommand::VerifyRenderRecipeWrite => {
                !project.has_pending_operation() && project.has_unknown_render_recipe_write()
            }
            CellEditorCommand::ReopenHdrReadOnly => {
                cfg!(not(target_arch = "wasm32"))
                    && !project.has_pending_operation()
                    && project.has_hdr_import_recovery()
            }
            CellEditorCommand::RecoverHdrPublicationResetHistory => {
                !project.has_pending_operation() && project.has_hdr_import_recovery()
            }
            CellEditorCommand::VerifyHdrImport => {
                !project.has_pending_operation() && project.has_hdr_import_recovery()
            }
            CellEditorCommand::ImportHdrTexture => {
                project.can_modify_project() && !project.has_hdr_import_recovery()
            }
            CellEditorCommand::ImportGlb => {
                project.can_modify_project() && !project.has_pending_operation()
            }
            CellEditorCommand::SceneHierarchy
            | CellEditorCommand::ModelHierarchy
            | CellEditorCommand::UiHierarchy
            | CellEditorCommand::BlueprintHierarchy
            | CellEditorCommand::ParticleHierarchy
            | CellEditorCommand::BlueprintVariables
            | CellEditorCommand::BlueprintFunctions
            | CellEditorCommand::OutputConsole
            | CellEditorCommand::StartPage
            | CellEditorCommand::Documentation
            | CellEditorCommand::About => true,
            CellEditorCommand::NewBlueprint => {
                project.can_create_asset(ProjectAssetTemplate::Blueprint)
            }
            CellEditorCommand::NewUi => project.can_create_asset(ProjectAssetTemplate::Ui),
            CellEditorCommand::NewScene => project.can_create_asset(ProjectAssetTemplate::Scene),
            CellEditorCommand::NewPrefab => project.can_create_asset(ProjectAssetTemplate::Prefab),
            CellEditorCommand::NewRenderRecipe => {
                project.can_create_asset(ProjectAssetTemplate::RenderRecipe)
            }
            CellEditorCommand::NewParticleSystem => {
                project.can_create_asset(ProjectAssetTemplate::ParticleSystem)
            }
            CellEditorCommand::SaveProjectAs => {
                project.has_open_project()
                    && !project.has_pending_operation()
                    && !project.has_pending_publication()
            }
            CellEditorCommand::SaveProject
            | CellEditorCommand::CreateCheckpoint
            | CellEditorCommand::ImportImages
            | CellEditorCommand::ImportAudio
            | CellEditorCommand::ImportFunctionPackage
            | CellEditorCommand::ImportGaussian
            | CellEditorCommand::ImportResources => project.can_modify_project(),
            CellEditorCommand::SetMainEntrypoint => {
                project.can_set_main_entrypoint(&context.selected_entries)
            }
            CellEditorCommand::ClearMainEntrypoint => project.can_modify_project(),
            CellEditorCommand::Undo => project.can_undo(),
            CellEditorCommand::Redo => project.can_redo(),
            CellEditorCommand::Cut => {
                project.can_modify_project() && !context.selected_entries.is_empty()
            }
            CellEditorCommand::Copy => !context.selected_entries.is_empty(),
            CellEditorCommand::Paste => project.can_paste(),
            // Author and Browser edit targets are resolved by the application's focus router.
            CellEditorCommand::Delete
            | CellEditorCommand::Duplicate
            | CellEditorCommand::Rename
            | CellEditorCommand::SelectAll => false,
        }
    }

    pub fn execute(
        &self,
        command: CellEditorCommand,
        context: CellEditorCommandContext,
        project: &mut ProjectController,
    ) -> CellEditorCommandExecution {
        #[cfg(not(target_arch = "wasm32"))]
        if project.saved_open_preview().is_some() {
            return CellEditorCommandExecution::Completed(ProjectControllerOutcome {
                status: "正在恢复项目，当前仅可查看已保存版本".into(),
                ..Default::default()
            });
        }
        let outcome = match command {
            CellEditorCommand::ProjectSettings => {
                return CellEditorCommandExecution::NeedsProjectSettings;
            }
            CellEditorCommand::PreviewCurrentResource
            | CellEditorCommand::TryCurrentGraph
            | CellEditorCommand::TestCurrentUi => {
                return CellEditorCommandExecution::ApplicationRuntime(command);
            }
            CellEditorCommand::RunProject
            | CellEditorCommand::DebugProject
            | CellEditorCommand::PauseProject
            | CellEditorCommand::ResumeProject
            | CellEditorCommand::StopProject => {
                return CellEditorCommandExecution::ApplicationRuntime(command);
            }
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
            CellEditorCommand::SaveProjectAs => {
                let Some(selection) = context.save_project_as else {
                    return CellEditorCommandExecution::NeedsProjectSelection(
                        ProjectSelectionPurpose::SaveAs,
                    );
                };
                project.save_project_as(selection)
            }
            CellEditorCommand::ExportSavedNativeRun => {
                project.export_saved_run_package(cell_blueprint_function::LibraryTarget::Native)
            }
            CellEditorCommand::ExportSavedWebRun => {
                project.export_saved_run_package(cell_blueprint_function::LibraryTarget::Web)
            }
            CellEditorCommand::CreateCheckpoint => project.create_checkpoint(),
            CellEditorCommand::SetMainEntrypoint => {
                project.set_selected_main_entrypoint(&context.selected_entries)
            }
            CellEditorCommand::ClearMainEntrypoint => project.clear_main_entrypoint(),
            CellEditorCommand::ImportProject => {
                return CellEditorCommandExecution::NeedsProjectImport;
            }
            CellEditorCommand::ImportGlb => return CellEditorCommandExecution::NeedsGlbSelection,
            CellEditorCommand::VerifyHdrImport => project.verify_hdr_import_result(),
            CellEditorCommand::RecoverHdrPublicationResetHistory => {
                project.recover_hdr_publication_and_reset_history()
            }
            CellEditorCommand::ReopenHdrReadOnly => {
                let Some(selection) = context.open_project else {
                    return CellEditorCommandExecution::NeedsProjectSelection(
                        ProjectSelectionPurpose::Open,
                    );
                };
                project.reopen_hdr_import_read_only(selection)
            }
            CellEditorCommand::ImportHdrTexture => {
                return CellEditorCommandExecution::NeedsHdrTextureSelection;
            }
            CellEditorCommand::ImportImages => {
                return CellEditorCommandExecution::NeedsImageSelection;
            }
            CellEditorCommand::ImportAudio => {
                return CellEditorCommandExecution::NeedsAudioSelection;
            }
            CellEditorCommand::ImportFunctionPackage => {
                return CellEditorCommandExecution::NeedsFunctionPackageSelection;
            }
            CellEditorCommand::ManageFunctionLibraries => {
                return CellEditorCommandExecution::OpenFunctionLibraries;
            }
            CellEditorCommand::ImportGaussian => {
                return CellEditorCommandExecution::NeedsGaussianSelection;
            }
            CellEditorCommand::ImportResources => {
                return CellEditorCommandExecution::NeedsResourceSelection;
            }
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
            CellEditorCommand::VerifyRenderRecipeWrite => project.verify_render_recipe_write(),
            CellEditorCommand::VerifyMaterialWrite => project.verify_material_write(),
            CellEditorCommand::RecoverMaterialResetHistory => {
                project.recover_material_write_and_reset_history()
            }
            CellEditorCommand::RecoverRenderRecipeResetHistory => {
                project.recover_render_recipe_write_and_reset_history()
            }
            CellEditorCommand::NewRenderRecipe => project.create_asset(
                context.destination.as_ref(),
                ProjectAssetTemplate::RenderRecipe,
            ),
            CellEditorCommand::NewParticleSystem => project.create_asset(
                context.destination.as_ref(),
                ProjectAssetTemplate::ParticleSystem,
            ),
            CellEditorCommand::NewPrefab => {
                project.create_asset(context.destination.as_ref(), ProjectAssetTemplate::Prefab)
            }
            CellEditorCommand::Undo => project.handle("project", ProjectExplorerAction::Undo),
            CellEditorCommand::Redo => project.handle("project", ProjectExplorerAction::Redo),
            CellEditorCommand::Cut => project.copy_entries(context.selected_entries, true),
            CellEditorCommand::Copy => project.copy_entries(context.selected_entries, false),
            CellEditorCommand::Paste => project.paste_entries(context.destination.as_ref()),
            CellEditorCommand::Delete
            | CellEditorCommand::Duplicate
            | CellEditorCommand::Rename
            | CellEditorCommand::SelectAll => status("请选择画布或层级中的编辑目标"),
            CellEditorCommand::SceneHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Scene);
            }
            CellEditorCommand::ModelHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Model);
            }
            CellEditorCommand::UiHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Ui);
            }
            CellEditorCommand::BlueprintHierarchy => {
                return CellEditorCommandExecution::OpenHierarchy(EditorKind::Blueprint);
            }
            CellEditorCommand::BlueprintMaximize => {
                return CellEditorCommandExecution::ToggleBlueprintMaximize;
            }
            CellEditorCommand::BlueprintFunctions => {
                return CellEditorCommandExecution::OpenFunctions;
            }
            CellEditorCommand::ParticleHierarchy => {
                return CellEditorCommandExecution::OpenParticleHierarchy;
            }
            CellEditorCommand::BlueprintVariables => {
                return CellEditorCommandExecution::OpenVariables;
            }
            CellEditorCommand::OutputConsole => {
                return CellEditorCommandExecution::ToggleOutputConsole;
            }
            CellEditorCommand::StartPage => {
                return CellEditorCommandExecution::OpenStartPage;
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
    fn disconnect_binding_tracks_option_and_control_while_held() {
        let mut input = InputManager::new();
        input
            .apply_config(CellEditorCommandRegistry::new().input_config())
            .unwrap();
        for modifier in [input::ModifierKey::Alt, input::ModifierKey::Control] {
            input.handle_input_event(InputEvent::Modifier {
                modifier,
                state: ElementState::Pressed,
            });
            assert!(input.next_frame().active("blueprint.disconnect"));
            assert!(input.next_frame().active("blueprint.disconnect"));
            input.handle_input_event(InputEvent::Modifier {
                modifier,
                state: ElementState::Released,
            });
            assert!(!input.next_frame().active("blueprint.disconnect"));
        }
    }

    fn pointer_disconnect(frame: &InputFrame) -> bool {
        use blueprint_editor_frontend::input_intent::{
            PointerIntent, PointerPhase, disconnect_requested,
        };
        let event = frame
            .ui()
            .events()
            .iter()
            .find(|event| {
                matches!(
                    event.kind,
                    input::UiInputEventKind::PointerButton { pressed: true, .. }
                )
            })
            .unwrap();
        let pointer = PointerIntent {
            phase: PointerPhase::Begin,
            button: eui::PointerButton::Primary,
            position: math::Vec2::ZERO,
            pressed: true,
            modifiers: event.modifiers,
        };
        disconnect_requested(
            frame.active("blueprint.disconnect"),
            frame.modifier_mask("blueprint.disconnect"),
            &pointer,
            true,
        )
    }
    fn modifier_window(input: &mut InputManager, state: winit::keyboard::ModifiersState) {
        input.handle_window_event(&winit::event::WindowEvent::ModifiersChanged(state.into()));
    }
    fn pointer_down_window(input: &mut InputManager) {
        input.handle_window_event(&winit::event::WindowEvent::MouseInput {
            device_id: winit::event::DeviceId::dummy(),
            state: ElementState::Pressed,
            button: winit::event::MouseButton::Left,
        });
    }
    fn pointer_up_window(input: &mut InputManager) {
        input.handle_window_event(&winit::event::WindowEvent::MouseInput {
            device_id: winit::event::DeviceId::dummy(),
            state: ElementState::Released,
            button: winit::event::MouseButton::Left,
        });
    }
    #[test]
    fn canvas_command_scroll_routes_each_sample_by_its_modifier_state() {
        use math::Vec2;
        use winit::dpi::PhysicalPosition;
        use winit::event::{DeviceId, MouseScrollDelta, TouchPhase, WindowEvent};
        use winit::keyboard::ModifiersState;

        let mut input = InputManager::new();
        input
            .apply_config(CellEditorCommandRegistry::new().input_config())
            .unwrap();
        let scroll = |delta| WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta,
            phase: TouchPhase::Moved,
        };

        input.handle_window_event(&scroll(MouseScrollDelta::PixelDelta(
            PhysicalPosition::new(1., 2.),
        )));
        modifier_window(&mut input, ModifiersState::SUPER);
        input.handle_window_event(&scroll(MouseScrollDelta::PixelDelta(
            PhysicalPosition::new(3., 0.25),
        )));
        input.handle_input_event(InputEvent::TouchpadSwipe(Vec2::new(6., -0.5)));
        input.handle_window_event(&scroll(MouseScrollDelta::LineDelta(0., 1.)));
        modifier_window(&mut input, ModifiersState::empty());
        input.handle_window_event(&scroll(MouseScrollDelta::PixelDelta(
            PhysicalPosition::new(4., 5.),
        )));
        input.handle_input_event(InputEvent::TouchpadSwipe(Vec2::new(7., 8.)));

        let frame = input.next_frame();
        assert_eq!(
            frame.axis2d("blueprint.canvas.pan_pixel_scroll"),
            Vec2::new(5., 7.)
        );
        assert_eq!(
            frame.axis2d("blueprint.canvas.zoom_pixel_scroll"),
            Vec2::new(3., 0.25)
        );
        assert_eq!(
            frame.axis2d("blueprint.canvas.pan_trackpad"),
            Vec2::new(7., 8.)
        );
        assert_eq!(
            frame.axis2d("blueprint.canvas.zoom_trackpad"),
            Vec2::new(6., -0.5)
        );
        for (action, expected) in [
            ("ui.canvas.pan_pixel_scroll", Vec2::new(5., 7.)),
            ("ui.canvas.zoom_pixel_scroll", Vec2::new(3., 0.25)),
            ("ui.canvas.pan_trackpad", Vec2::new(7., 8.)),
            ("ui.canvas.pan_wheel", Vec2::new(0., 38.)),
            ("ui.canvas.zoom_trackpad", Vec2::new(6., -0.5)),
        ] {
            assert_eq!(frame.axis2d(action), expected);
        }
        assert_eq!(frame.axis1d("blueprint.canvas.zoom_wheel"), 1.);
        let next = input.next_frame();
        assert_eq!(
            next.axis2d("blueprint.canvas.zoom_pixel_scroll"),
            Vec2::ZERO
        );
        assert_eq!(next.axis2d("blueprint.canvas.zoom_trackpad"), Vec2::ZERO);
    }

    #[test]
    fn disconnect_binding_resolves_the_actual_pointer_event_order_in_one_frame() {
        use winit::keyboard::ModifiersState;
        for order in 0..3 {
            let mut input = InputManager::new();
            input
                .apply_config(CellEditorCommandRegistry::new().input_config())
                .unwrap();
            match order {
                0 => {
                    modifier_window(&mut input, ModifiersState::ALT);
                    pointer_down_window(&mut input);
                    pointer_up_window(&mut input);
                    modifier_window(&mut input, ModifiersState::empty());
                }
                1 => {
                    modifier_window(&mut input, ModifiersState::ALT);
                    modifier_window(&mut input, ModifiersState::empty());
                    pointer_down_window(&mut input);
                    pointer_up_window(&mut input);
                }
                _ => {
                    pointer_down_window(&mut input);
                    pointer_up_window(&mut input);
                    modifier_window(&mut input, ModifiersState::ALT);
                }
            }
            let frame = input.next_frame();
            assert_eq!(
                frame.active("blueprint.disconnect"),
                order == 2,
                "final state for order {order}"
            );
            assert!(frame.ui().events().iter().any(|event| matches!(
                event.kind,
                input::UiInputEventKind::PointerButton { pressed: false, .. }
            )));
            assert_eq!(pointer_disconnect(&frame), order == 0);
        }
    }
    #[test]
    fn disconnect_binding_does_not_fallback_to_stale_active_when_configuration_is_unavailable() {
        use input::{ActionConfig, ActionKind, BindingConfig, ContextConfig, InputContext};
        use winit::keyboard::ModifiersState;
        for mode in 0..3 {
            let mut input = InputManager::new();
            input
                .apply_config(CellEditorCommandRegistry::new().input_config())
                .unwrap();
            modifier_window(&mut input, ModifiersState::ALT);
            pointer_down_window(&mut input);
            if mode == 0 {
                let names = input
                    .contexts()
                    .map(|context| context.name().to_owned())
                    .collect::<Vec<_>>();
                for name in names {
                    input.set_context_enabled(&name, false);
                }
            } else {
                let action = ActionConfig::new(
                    if mode == 1 {
                        "blueprint.disconnect"
                    } else {
                        "higher.consume"
                    },
                    ActionKind::Digital,
                )
                .with_binding(BindingConfig::Modifier {
                    modifier: "alt".into(),
                });
                let action = if mode == 2 {
                    action.consuming()
                } else {
                    action
                };
                input
                    .add_context(
                        InputContext::from_config(
                            &ContextConfig::new("additional")
                                .with_priority(2000)
                                .with_action(action),
                        )
                        .unwrap(),
                    )
                    .unwrap();
            }
            let frame = input.next_frame();
            assert!(
                frame.modifier_mask("blueprint.disconnect").is_none(),
                "mode {mode}"
            );
            if mode != 0 {
                assert!(
                    frame.active("blueprint.disconnect"),
                    "exercise active=true mask=None rejection"
                );
            }
            assert!(!pointer_disconnect(&frame));
        }
    }

    #[test]
    fn registry_resolves_every_stable_command_id_once() {
        let registry = CellEditorCommandRegistry::new();
        let count = COMMAND_GROUPS
            .iter()
            .map(|group| group.commands.len())
            .sum::<usize>();

        // The current resource-context graph trial is separate from the project Run menu.
        assert_eq!(registry.commands.len(), count + 1);
        assert_eq!(
            registry.resolve("run.try-graph"),
            Some(CellEditorCommand::TryCurrentGraph)
        );
        assert!(!RUN_COMMANDS.contains(&CellEditorCommand::TryCurrentGraph));
        assert!(RUN_COMMANDS.contains(&CellEditorCommand::TestCurrentUi));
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
        assert!(action_names.contains(&"editor.confirm"));
        assert!(action_names.contains(&"editor.cancel"));
        assert!(action_names.contains(&"editor.delete"));
        assert!(action_names.contains(&"editor.rename"));
        assert!(action_names.contains(&"editor.duplicate"));
        assert_eq!(
            CellEditorCommand::NewProject.accelerator(),
            Some("CmdOrCtrl+Shift+N")
        );
        if cfg!(target_os = "macos") {
            assert_eq!(
                CellEditorCommand::OpenProject.title_shortcut(),
                Some("Cmd+O")
            );
            assert_eq!(
                CellEditorCommand::Redo.title_shortcut(),
                Some("Cmd+Shift+Z")
            );
        } else {
            assert_eq!(
                CellEditorCommand::OpenProject.title_shortcut(),
                Some("Ctrl+O")
            );
            assert_eq!(CellEditorCommand::Redo.title_shortcut(), Some("Ctrl+Y"));
        }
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
            vec!["文件", "编辑", "运行", "视图", "帮助"]
        );
        for (command, kind) in [
            (CellEditorCommand::SceneHierarchy, EditorKind::Scene),
            (CellEditorCommand::ModelHierarchy, EditorKind::Model),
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
    fn run_project_is_first_and_exposes_platform_shortcuts() {
        let registry = CellEditorCommandRegistry::new();
        assert_eq!(RUN_COMMANDS.first(), Some(&CellEditorCommand::RunProject));
        let group = registry
            .groups()
            .iter()
            .find(|group| group.commands.contains(&CellEditorCommand::RunProject))
            .unwrap();
        assert_eq!(group.commands.first(), Some(&CellEditorCommand::RunProject));
        assert_eq!(
            CellEditorCommand::RunProject.accelerator(),
            Some("CmdOrCtrl+R")
        );
        assert_eq!(
            CellEditorCommand::RunProject.title_shortcut(),
            Some(if cfg!(target_os = "macos") {
                "Cmd+R"
            } else {
                "Ctrl+R"
            })
        );
        for other in [
            CellEditorCommand::TestCurrentUi,
            CellEditorCommand::TryCurrentGraph,
            CellEditorCommand::PauseProject,
            CellEditorCommand::ResumeProject,
            CellEditorCommand::StopProject,
        ] {
            assert_eq!(other.accelerator(), None);
            assert_eq!(other.title_shortcut(), None);
        }
    }

    #[test]
    fn run_project_shortcut_routes_real_input_and_ignores_unmodified_r() {
        let registry = CellEditorCommandRegistry::new();
        for modifier in [KeyCode::SuperLeft, KeyCode::ControlLeft] {
            let mut input = InputManager::new();
            input.apply_config(registry.input_config()).unwrap();
            input.handle_input_event(InputEvent::keyboard(KeyCode::KeyR, ElementState::Pressed));
            assert_eq!(
                registry.triggered_command(&input.next_frame()),
                None,
                "bare R must remain available to the active editor"
            );
            input.handle_input_event(InputEvent::keyboard(KeyCode::KeyR, ElementState::Released));
            input.next_frame();
            input.handle_input_event(InputEvent::keyboard(modifier, ElementState::Pressed));
            input.handle_input_event(InputEvent::keyboard(KeyCode::KeyR, ElementState::Pressed));
            let frame = input.next_frame();
            assert!(frame.triggered("run.project"));
            assert_eq!(
                registry.triggered_command(&frame),
                Some(CellEditorCommand::RunProject)
            );
            input.handle_input_event(InputEvent::keyboard(KeyCode::KeyR, ElementState::Released));
            input.handle_input_event(InputEvent::keyboard(modifier, ElementState::Released));
            assert_eq!(registry.triggered_command(&input.next_frame()), None);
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

    #[test]
    fn gaussian_import_has_a_semantic_selection_request_and_write_gate() {
        let registry = CellEditorCommandRegistry::new();
        let mut project = ProjectController::new();
        let command = registry.resolve("file.import-gaussian").unwrap();
        assert_eq!(command, CellEditorCommand::ImportGaussian);
        assert!(!registry.is_enabled(command, &CellEditorCommandContext::default(), &project));
        assert_eq!(
            registry.execute(command, CellEditorCommandContext::default(), &mut project),
            CellEditorCommandExecution::NeedsGaussianSelection
        );
    }

    #[test]
    fn resource_import_has_a_semantic_selection_request_and_write_gate() {
        let registry = CellEditorCommandRegistry::new();
        let mut project = ProjectController::new();
        let command = registry.resolve("file.import-resources").unwrap();
        assert_eq!(registry.resolve("file.import-effect"), Some(command));
        assert_eq!(command, CellEditorCommand::ImportResources);
        assert_eq!(command.title(), "导入资源…");
        assert!(!registry.is_enabled(command, &CellEditorCommandContext::default(), &project));
        assert_eq!(
            registry.execute(command, CellEditorCommandContext::default(), &mut project),
            CellEditorCommandExecution::NeedsResourceSelection
        );
    }

    #[test]
    fn glb_import_requires_a_project_and_routes_to_the_shared_picker() {
        let registry = CellEditorCommandRegistry::new();
        let mut project = ProjectController::new();
        let command = registry.resolve("file.import-glb").unwrap();
        assert_eq!(command, CellEditorCommand::ImportGlb);
        assert!(!registry.is_enabled(command, &Default::default(), &project));
        assert_eq!(
            registry.execute(command, Default::default(), &mut project),
            CellEditorCommandExecution::NeedsGlbSelection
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
        assert!(root.join(".cell/HEAD.json").is_file());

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
