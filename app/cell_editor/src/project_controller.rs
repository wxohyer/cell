use eui_components::{
    ProjectBrowserState, ProjectExplorerAction, ProjectExplorerCapabilities, ProjectExplorerItem,
    ProjectExplorerItemKind, ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

#[cfg(not(target_arch = "wasm32"))]
use cell_project::DesktopProjectStoreProvider;
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectCreateRequest,
    ProjectEntryKind, ProjectEntryRef, ProjectEntryState, ProjectErrorCode,
    ProjectExplorerSnapshot, ProjectHistoryState, ProjectImportFile, ProjectLocator,
    ProjectSessionErrorCode, ProjectSessionExternalState, ProjectSessionHandle, ProjectSessionPort,
    ProjectSessionPortError, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreProviderHandle,
    ProjectStoreRecord,
};
#[cfg(target_arch = "wasm32")]
use cell_project::{WebProjectStoreProvider, web_provider_handle};
use db::AssetKind;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::command::ProjectSelection;
use crate::editor_registry::{EditorKind, EditorRegistry};
use crate::project_task_host::{ProjectTaskDispatch, ProjectTaskHost};

const PROJECT_BROWSER_VIEW_STATE_KEY: &str = "project-browser-view-v2";
const PROJECT_BROWSER_VIEW_STATE_SCHEMA_VERSION: u32 = 1;

pub struct ProjectController {
    model: ProjectExplorerModel,
    session: Option<ProjectSessionHandle>,
    provider: Option<ProjectStoreProviderHandle>,
    tasks: ProjectTaskHost<ProjectTaskEvent>,
    restored_browser_state: Option<ProjectBrowserState>,
    #[cfg(target_arch = "wasm32")]
    web: WebProjectRuntime,
    editor_registry: EditorRegistry,
    active_editor: EditorKind,
    clipboard: Option<ProjectClipboard>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectAssetTemplate {
    Blueprint,
    Ui,
    Scene,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProjectClipboard {
    keys: Vec<String>,
    cut: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectControllerOutcome {
    pub status: String,
    pub model_changed: bool,
    pub finish_rename: bool,
    pub project_list_changed: bool,
    pub restore_browser_state: bool,
    pub error_code: Option<ProjectControllerErrorCode>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectControllerErrorCode {
    Command(ProjectErrorCode),
    Session(ProjectSessionErrorCode),
    Store(ProjectStoreErrorCode),
    Internal,
}

#[cfg(target_arch = "wasm32")]
struct WebProjectRuntime {
    projects: Vec<ProjectStoreRecord>,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum ProjectTaskEvent {
    ProviderReady {
        provider: ProjectStoreProviderHandle,
        projects: Vec<ProjectStoreRecord>,
    },
    ProjectOpened {
        session: ProjectSessionHandle,
        projects: Vec<ProjectStoreRecord>,
        label: String,
        browser_state: Option<ProjectBrowserState>,
    },
    CommandCompleted {
        result: cell_project::ProjectCommandResult,
        label: String,
        finish_rename: bool,
    },
    ExternalReloaded {
        changed_paths: usize,
    },
    Failed(ProjectTaskFailure),
}

enum ProjectTaskFailure {
    Session(ProjectSessionPortError),
    Store(ProjectStoreError),
    Internal(String),
}

impl ProjectController {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
            let mut controller = Self {
                model: ProjectExplorerModel::default(),
                session: None,
                provider: Some(provider),
                tasks: ProjectTaskHost::new(),
                restored_browser_state: None,
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                clipboard: None,
            };
            if let Ok(path) = std::env::var("CELL_PROJECT_PATH") {
                let _ = controller.open_project(ProjectSelection::NativePath(path));
            }
            controller
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut controller = Self {
                model: ProjectExplorerModel::default(),
                session: None,
                provider: None,
                tasks: ProjectTaskHost::new(),
                restored_browser_state: None,
                web: WebProjectRuntime::new(),
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                clipboard: None,
            };
            controller.start_web_registry();
            controller
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }

    pub fn has_open_project(&self) -> bool {
        self.session.is_some()
    }

    pub fn can_select_project(&self) -> bool {
        !self.tasks.is_pending()
    }

    pub fn can_open_project(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.can_select_project();
        #[cfg(target_arch = "wasm32")]
        return self.can_select_project() && !self.web.projects.is_empty();
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn project_service_ready(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return true;
        #[cfg(target_arch = "wasm32")]
        return self.provider.is_some();
    }

    pub fn has_pending_operation(&self) -> bool {
        self.tasks.is_pending()
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web_projects(&self) -> &[ProjectStoreRecord] {
        &self.web.projects
    }

    pub fn can_undo(&self) -> bool {
        self.model.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.model.can_redo
    }

    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
    }

    pub fn active_editor_status(&self) -> String {
        let descriptor = self.editor_registry.descriptor(self.active_editor);
        format!("{} · {}", descriptor.title, descriptor.summary)
    }

    pub fn activate_editor(&mut self, command: &str) -> ProjectControllerOutcome {
        self.active_editor = match command {
            "editor-blueprint" => EditorKind::Blueprint,
            "editor-ui" => EditorKind::Ui,
            "editor-scene" => EditorKind::Scene,
            _ => return outcome(format!("未知编辑器命令 {command}")),
        };
        outcome(self.active_editor_status())
    }

    pub fn create_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ProjectSelection::NativePath(path) = selection else {
                return outcome("Desktop 项目创建需要原生 .cell 路径");
            };
            let root = std::path::PathBuf::from(path);
            let name = root
                .file_stem()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("Untitled")
                .to_owned();
            let Some(provider) = self.provider.clone() else {
                return outcome("项目存储服务未就绪");
            };
            self.dispatch_task(
                move || async move {
                    match provider
                        .create_project(ProjectCreateRequest {
                            name,
                            locator: Some(ProjectLocator::DesktopPath(root)),
                        })
                        .await
                    {
                        Ok(session) => ProjectTaskEvent::ProjectOpened {
                            label: format!("创建项目 · {}", session.manifest().name),
                            session,
                            projects: Vec::new(),
                            browser_state: None,
                        },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                },
                "正在创建项目…".into(),
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ProjectSelection::WebProjectName(name) = selection else {
                return outcome("Web 项目创建需要逻辑项目名称");
            };
            self.begin_web_create(name)
        }
    }

    pub fn open_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ProjectSelection::NativePath(path) = selection else {
                return outcome("Desktop 项目打开需要原生 .cell 路径");
            };
            self.open_project_path(std::path::Path::new(&path), "打开项目")
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ProjectSelection::WebProject(project) = selection else {
                return outcome("Web 项目打开需要逻辑 ProjectId");
            };
            self.begin_web_open(project)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_project_path(
        &mut self,
        path: &std::path::Path,
        label: &str,
    ) -> ProjectControllerOutcome {
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        let locator = ProjectLocator::DesktopPath(path.to_owned());
        let label = label.to_owned();
        let pending_status = format!("{label}…");
        self.dispatch_task(
            move || async move {
                match provider
                    .open_project(locator, ProjectAccessMode::Writable)
                    .await
                {
                    Ok(session) => {
                        let project = session.manifest().project_id;
                        let browser_state = provider
                            .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
                            .await
                            .ok()
                            .flatten()
                            .and_then(|bytes| decode_browser_state(&bytes));
                        ProjectTaskEvent::ProjectOpened {
                            label: format!("{label} · {}", session.manifest().name),
                            session,
                            projects: Vec::new(),
                            browser_state,
                        }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                }
            },
            pending_status,
        )
    }

    pub fn save_project(&mut self) -> ProjectControllerOutcome {
        self.execute(
            ProjectCommand::CreateCheckpoint {
                message: "Cell Editor manual save".into(),
            },
            "保存项目",
            false,
        )
    }

    pub fn create_asset(
        &mut self,
        parent_key: Option<&str>,
        template: ProjectAssetTemplate,
    ) -> ProjectControllerOutcome {
        {
            if !self.has_open_project() {
                return outcome("未打开可写项目");
            }
            let root_key = self
                .model
                .items
                .iter()
                .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
                .map(|item| item.key.clone());
            let parent_key = parent_key
                .map(str::to_owned)
                .or(root_key)
                .unwrap_or_default();
            let parent = self.entry_or_root(&parent_key);
            let (stem, extension, kind, label) = match template {
                ProjectAssetTemplate::Blueprint => (
                    "New Blueprint",
                    ".blueprint",
                    AssetKind::Blueprint,
                    "创建蓝图",
                ),
                ProjectAssetTemplate::Ui => {
                    ("New UI", ".eui", AssetKind::Custom("ui".into()), "创建 UI")
                }
                ProjectAssetTemplate::Scene => {
                    ("New Scene", ".scene", AssetKind::Scene, "创建场景")
                }
            };
            let name = self.unique_child_name(&parent_key, stem, extension);
            self.execute(
                ProjectCommand::CreateAsset { parent, name, kind },
                label,
                false,
            )
        }
    }

    pub fn copy_entries(&mut self, keys: Vec<String>, cut: bool) -> ProjectControllerOutcome {
        if keys.is_empty() {
            return outcome(if cut {
                "没有可剪切的项目资源"
            } else {
                "没有可复制的项目资源"
            });
        }
        let selected = keys
            .iter()
            .filter_map(|key| self.model.items.iter().find(|item| item.key == *key))
            .collect::<Vec<_>>();
        if selected.len() != keys.len()
            || selected
                .iter()
                .any(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
        {
            return outcome("项目资源选择已经变化，请重新选择");
        }
        if !cut
            && selected
                .iter()
                .any(|item| item.kind == ProjectExplorerItemKind::Folder)
        {
            return outcome("当前只支持复制资源；文件夹可使用剪切后粘贴移动");
        }
        let count = keys.len();
        self.clipboard = Some(ProjectClipboard { keys, cut });
        outcome(format!(
            "已{} {count} 个项目资源",
            if cut { "剪切" } else { "复制" }
        ))
    }

    pub fn paste_entries(&mut self, destination_key: Option<&str>) -> ProjectControllerOutcome {
        let Some(clipboard) = self.clipboard.clone() else {
            return outcome("项目剪贴板为空");
        };
        {
            if !self.has_open_project() {
                return outcome("未打开可写项目");
            }
            let root_key = self
                .model
                .items
                .iter()
                .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
                .map(|item| item.key.clone());
            let destination_key = destination_key
                .map(str::to_owned)
                .or(root_key)
                .unwrap_or_default();
            let targets = clipboard
                .keys
                .iter()
                .filter_map(|key| self.entry(key))
                .collect::<Vec<_>>();
            if targets.len() != clipboard.keys.len() {
                return outcome("项目剪贴板中的资源已经变化");
            }
            let destination = self.entry_or_root(&destination_key);
            let result = if clipboard.cut {
                self.execute(
                    ProjectCommand::MoveEntries {
                        targets,
                        destination,
                    },
                    "粘贴移动",
                    false,
                )
            } else {
                let assets = targets
                    .iter()
                    .filter_map(|target| match target {
                        ProjectEntryRef::Asset { id } => Some(*id),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if assets.len() != targets.len() {
                    return outcome("当前只支持复制资源");
                }
                self.execute(
                    ProjectCommand::DuplicateAssets {
                        assets,
                        destination,
                    },
                    "粘贴复制",
                    false,
                )
            };
            if clipboard.cut && result.model_changed {
                self.clipboard = None;
            }
            result
        }
    }

    pub fn restored_browser_state(&self) -> Option<ProjectBrowserState> {
        self.restored_browser_state.clone()
    }

    pub fn save_browser_state(&self, state: &ProjectBrowserState) {
        if let (Some(provider), Some(session), Ok(bytes)) = (
            self.provider.clone(),
            self.session.as_ref(),
            encode_browser_state(state),
        ) {
            let project = session.manifest().project_id;
            let _ = self.tasks.dispatch_detached(move || async move {
                let _ = provider
                    .write_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY, bytes)
                    .await;
            });
        }
    }

    fn open_asset(&mut self, key: &str, pinned: bool) -> ProjectControllerOutcome {
        let Some(ProjectEntryRef::Asset { id }) = self.entry(key) else {
            return outcome(format!("{key} 不是可打开资源"));
        };
        let catalog = match self.current_catalog() {
            Ok(catalog) => catalog,
            Err(error) => return outcome(error),
        };
        let Some(asset) = catalog.assets.get(&id) else {
            return outcome("资源已不存在");
        };
        let descriptor = self.editor_registry.route(&asset.kind);
        self.active_editor = descriptor.kind;
        outcome(format!(
            "{} {} · {}",
            if pinned { "打开" } else { "Preview" },
            asset.display_name,
            descriptor.title
        ))
    }

    pub fn handle(&mut self, action: ProjectExplorerAction) -> ProjectControllerOutcome {
        self.handle_project(action)
    }

    fn handle_project(&mut self, action: ProjectExplorerAction) -> ProjectControllerOutcome {
        match action {
            ProjectExplorerAction::CreateFolder { parent_key } => {
                let name = self.unique_child_name(&parent_key, "New Folder", "");
                self.execute(
                    ProjectCommand::CreateFolder {
                        parent: self.entry_or_root(&parent_key),
                        name,
                    },
                    "新建文件夹",
                    false,
                )
            }
            ProjectExplorerAction::CreateAsset { parent_key } => {
                let name = self.unique_child_name(&parent_key, "New Document", ".document");
                self.execute(
                    ProjectCommand::CreateAsset {
                        parent: self.entry_or_root(&parent_key),
                        name,
                        kind: AssetKind::Document,
                    },
                    "新建资源",
                    false,
                )
            }
            ProjectExplorerAction::CommitRename { key, name } => self.entry(&key).map_or_else(
                || outcome("重命名目标已不存在"),
                |target| {
                    self.execute(
                        ProjectCommand::RenameEntry { target, name },
                        "重命名资源",
                        true,
                    )
                },
            ),
            ProjectExplorerAction::Duplicate { key } => {
                let Some(ProjectEntryRef::Asset { id }) = self.entry(&key) else {
                    return outcome("只能复制资源");
                };
                let destination = self
                    .model
                    .items
                    .iter()
                    .find(|item| item.key == key)
                    .and_then(|item| item.parent_key.as_deref())
                    .and_then(|parent| self.entry(parent))
                    .unwrap_or_else(|| self.project_root());
                self.execute(
                    ProjectCommand::DuplicateAssets {
                        assets: vec![id],
                        destination,
                    },
                    "复制资源",
                    false,
                )
            }
            ProjectExplorerAction::DeleteImpactRequested { key } => {
                outcome(format!("{key} 将移入可撤销回收区；再次点击删除确认"))
            }
            ProjectExplorerAction::DeleteConfirmed { key } => self.entry(&key).map_or_else(
                || outcome("删除目标已不存在"),
                |target| {
                    self.execute(
                        ProjectCommand::DeleteEntries {
                            targets: vec![target],
                        },
                        "删除资源",
                        false,
                    )
                },
            ),
            ProjectExplorerAction::DropEntries {
                keys,
                destination_key,
                copy,
            } => self.execute_drop(keys, &destination_key, copy),
            ProjectExplorerAction::ImportFiles {
                destination_key,
                files,
            } => self.execute(
                ProjectCommand::ImportFiles {
                    destination: self.entry_or_root(&destination_key),
                    files: files
                        .into_iter()
                        .map(|file| ProjectImportFile {
                            name: file.name,
                            bytes: file.bytes,
                        })
                        .collect(),
                },
                "导入资源",
                false,
            ),
            ProjectExplorerAction::Undo => self.execute(ProjectCommand::Undo, "撤销", false),
            ProjectExplorerAction::Redo => self.execute(ProjectCommand::Redo, "重做", false),
            ProjectExplorerAction::Refresh => self.refresh_external(),
            ProjectExplorerAction::BeginRename { key } => outcome(format!("正在重命名 {key}")),
            ProjectExplorerAction::Select { key } => outcome(format!("已选择 {key}")),
            ProjectExplorerAction::OpenPreview { key } => self.open_asset(&key, false),
            ProjectExplorerAction::OpenPinned { key } => self.open_asset(&key, true),
            ProjectExplorerAction::ContextRequested { key } => outcome(format!("资源菜单 {key}")),
            ProjectExplorerAction::Expanded { key } => outcome(format!("展开 {key}")),
            ProjectExplorerAction::Collapsed { key } => outcome(format!("折叠 {key}")),
            ProjectExplorerAction::CollapseAll => outcome("已折叠全部目录"),
        }
    }

    fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        finish_rename: bool,
    ) -> ProjectControllerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("未打开可写项目");
        };
        let label = label.to_owned();
        let pending_label = label.clone();
        self.dispatch_task(
            move || async move {
                match session.execute_command(command, label.clone()).await {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        finish_rename,
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            format!("{pending_label}…"),
        )
    }

    fn execute_drop(
        &mut self,
        keys: Vec<String>,
        destination_key: &str,
        copy: bool,
    ) -> ProjectControllerOutcome {
        let targets = keys
            .iter()
            .filter_map(|key| self.entry(key))
            .collect::<Vec<_>>();
        if targets.len() != keys.len() {
            return outcome("拖放目标已变化，请刷新后重试");
        }
        let destination = self.entry_or_root(destination_key);
        if copy {
            let assets = targets
                .iter()
                .filter_map(|target| match target {
                    ProjectEntryRef::Asset { id } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if assets.len() != targets.len() {
                return outcome("第一阶段只支持复制资源，文件夹请使用移动");
            }
            self.execute(
                ProjectCommand::DuplicateAssets {
                    assets,
                    destination,
                },
                "拖放复制",
                false,
            )
        } else {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "拖放移动",
                false,
            )
        }
    }

    fn refresh(&mut self) {
        if let Some(session) = &self.session {
            match model_from_session(session.as_ref()) {
                Ok(model) => self.model = model,
                Err(error) => {
                    self.model.state = ProjectExplorerState::Error;
                    self.model.message = error;
                }
            }
        }
    }

    fn refresh_external(&mut self) -> ProjectControllerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        match session.poll_external_changes() {
            Ok(ProjectSessionExternalState::Unchanged) => {
                self.refresh();
                ProjectControllerOutcome {
                    status: "已从 ProjectSession 刷新项目树".into(),
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            Ok(ProjectSessionExternalState::ReloadAvailable { paths }) => {
                let changed_paths = paths.len();
                self.dispatch_task(
                    move || async move {
                        match session.reload_external_changes().await {
                            Ok(()) => ProjectTaskEvent::ExternalReloaded { changed_paths },
                            Err(error) => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                            }
                        }
                    },
                    "正在重新加载外部变化…".into(),
                )
            }
            Ok(ProjectSessionExternalState::Conflict { paths }) => {
                self.model.state = ProjectExplorerState::Conflict;
                self.model.message = format!("{} 个外部变化与本地历史冲突", paths.len());
                ProjectControllerOutcome {
                    status: self.model.message.clone(),
                    model_changed: true,
                    error_code: Some(ProjectControllerErrorCode::Session(
                        ProjectSessionErrorCode::ExternalConflict,
                    )),
                    ..ProjectControllerOutcome::default()
                }
            }
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Session(error)),
        }
    }

    fn entry(&self, key: &str) -> Option<ProjectEntryRef> {
        self.session.as_ref().and_then(|session| {
            session
                .current_explorer_snapshot()
                .ok()?
                .entries
                .into_iter()
                .find(|entry| entry_key(&entry.key) == key)
                .map(|entry| entry.key)
        })
    }

    fn entry_or_root(&self, key: &str) -> ProjectEntryRef {
        self.entry(key).unwrap_or_else(|| self.project_root())
    }

    fn project_root(&self) -> ProjectEntryRef {
        let id = self
            .session
            .as_ref()
            .expect("project root requires a session")
            .manifest()
            .project_id;
        ProjectEntryRef::Project { id }
    }

    fn unique_child_name(&self, parent: &str, stem: &str, extension: &str) -> String {
        let labels = self
            .model
            .items
            .iter()
            .filter(|item| item.parent_key.as_deref() == Some(parent))
            .map(|item| item.label.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        (1..=10_000)
            .map(|index| {
                if index == 1 {
                    format!("{stem}{extension}")
                } else {
                    format!("{stem} {index}{extension}")
                }
            })
            .find(|candidate| !labels.contains(candidate.as_str()))
            .unwrap_or_else(|| format!("{stem} 10001{extension}"))
    }

    fn current_catalog(&self) -> Result<db::ResourceCatalog, String> {
        self.session
            .as_ref()
            .ok_or_else(|| "未打开项目".to_owned())?
            .current_catalog()
            .map_err(|error| error.to_string())
    }

    #[cfg(test)]
    pub(crate) fn current_catalog_for_test(&self) -> Result<db::ResourceCatalog, String> {
        self.current_catalog()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn dispatch_task<Factory, F>(
        &mut self,
        factory: Factory,
        pending_status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        match self.tasks.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(pending_status),
            Ok(ProjectTaskDispatch::Busy) => outcome("项目操作正在进行，请稍候"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn dispatch_task<Factory, F>(
        &mut self,
        factory: Factory,
        pending_status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        match self.tasks.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(pending_status),
            Ok(ProjectTaskDispatch::Busy) => outcome("项目操作正在进行，请稍候"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }

    fn apply_task_event(&mut self, event: ProjectTaskEvent) -> ProjectControllerOutcome {
        match event {
            ProjectTaskEvent::ProviderReady { provider, projects } => {
                self.provider = Some(provider);
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = projects;
                ProjectControllerOutcome {
                    status: "项目服务已就绪".into(),
                    project_list_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::ProjectOpened {
                session,
                projects,
                label,
                browser_state,
            } => {
                let already_open = self.session.as_ref().is_some_and(|current| {
                    current.manifest().project_id == session.manifest().project_id
                });
                if let Err(message) = register_session_adapters(session.as_ref()) {
                    return self.apply_task_failure(ProjectTaskFailure::Internal(message));
                }
                self.session = Some(session);
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = projects;
                }
                self.restored_browser_state = browser_state;
                self.clipboard = None;
                self.refresh();
                ProjectControllerOutcome {
                    status: if already_open {
                        format!("{label}（已打开）")
                    } else {
                        label
                    },
                    model_changed: true,
                    project_list_changed: cfg!(target_arch = "wasm32"),
                    restore_browser_state: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::CommandCompleted {
                result,
                label,
                finish_rename,
            } => {
                if result.status == ProjectCommandStatus::Applied {
                    self.refresh();
                    ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", result.revision.value()),
                        model_changed: true,
                        finish_rename,
                        ..ProjectControllerOutcome::default()
                    }
                } else {
                    let diagnostic = result.diagnostics.first();
                    let message = diagnostic
                        .map_or_else(|| format!("{label}失败"), |value| value.message.clone());
                    self.model.state = ProjectExplorerState::Conflict;
                    self.model.message = message.clone();
                    ProjectControllerOutcome {
                        status: message,
                        model_changed: true,
                        error_code: diagnostic
                            .map(|value| ProjectControllerErrorCode::Command(value.code)),
                        ..ProjectControllerOutcome::default()
                    }
                }
            }
            ProjectTaskEvent::ExternalReloaded { changed_paths } => {
                self.refresh();
                ProjectControllerOutcome {
                    status: format!("已重新加载 {changed_paths} 个外部变化"),
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::Failed(failure) => self.apply_task_failure(failure),
        }
    }

    fn apply_task_failure(&mut self, failure: ProjectTaskFailure) -> ProjectControllerOutcome {
        let (message, error_code) = match failure {
            ProjectTaskFailure::Session(error) => (
                error.to_string(),
                ProjectControllerErrorCode::Session(error.code()),
            ),
            ProjectTaskFailure::Store(error) => (
                error.to_string(),
                ProjectControllerErrorCode::Store(error.code()),
            ),
            ProjectTaskFailure::Internal(message) => {
                (message, ProjectControllerErrorCode::Internal)
            }
        };
        self.model.state = if self.session.is_some() {
            ProjectExplorerState::Conflict
        } else {
            ProjectExplorerState::Error
        };
        self.model.message.clone_from(&message);
        ProjectControllerOutcome {
            status: message,
            model_changed: true,
            error_code: Some(error_code),
            ..ProjectControllerOutcome::default()
        }
    }

    pub fn poll_async(&mut self) -> Option<ProjectControllerOutcome> {
        self.tasks.poll().map(|event| match event {
            Ok(event) => self.apply_task_event(event),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        })
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn complete_pending_for_test(
        &mut self,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if !self.has_pending_operation() {
            return initial;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(outcome) = self.poll_async() {
                return outcome;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "project task did not complete"
            );
            std::thread::yield_now();
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start_web_registry(&mut self) {
        let _ = self.tasks.dispatch(move || async move {
            let event = match WebProjectStoreProvider::open().await {
                Ok(provider) => {
                    let provider = web_provider_handle(provider);
                    match provider.list_projects().await {
                        Ok(projects) => ProjectTaskEvent::ProviderReady { provider, projects },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                }
                Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
            };
            event
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_create(&mut self, name: String) -> ProjectControllerOutcome {
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        let pending_status = format!("正在创建 Web 项目“{}”…", name.trim());
        self.dispatch_task(
            move || async move {
                let event = match provider
                    .create_project(ProjectCreateRequest {
                        name,
                        locator: None,
                    })
                    .await
                {
                    Ok(session) => match provider.list_projects().await {
                        Ok(projects) => {
                            let label = format!("创建项目 · {}", session.manifest().name);
                            ProjectTaskEvent::ProjectOpened {
                                label,
                                browser_state: None,
                                session,
                                projects,
                            }
                        }
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                };
                event
            },
            pending_status,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_open(&mut self, project: db::ProjectId) -> ProjectControllerOutcome {
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        self.dispatch_task(
            move || async move {
                let event = match provider
                    .open_project(
                        ProjectLocator::BrowserProject(project),
                        ProjectAccessMode::Writable,
                    )
                    .await
                {
                    Ok(session) => match provider.list_projects().await {
                        Ok(projects) => {
                            let browser_state = provider
                                .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
                                .await
                                .ok()
                                .flatten()
                                .and_then(|bytes| decode_browser_state(&bytes));
                            let label = format!("打开项目 · {}", session.manifest().name);
                            ProjectTaskEvent::ProjectOpened {
                                label,
                                session,
                                projects,
                                browser_state,
                            }
                        }
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                };
                event
            },
            "正在打开 Web 项目…".into(),
        )
    }
}

#[cfg(target_arch = "wasm32")]
impl WebProjectRuntime {
    fn new() -> Self {
        Self {
            projects: Vec::new(),
        }
    }
}

impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
}

fn outcome(status: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        ..ProjectControllerOutcome::default()
    }
}

fn register_session_adapters(session: &dyn ProjectSessionPort) -> Result<(), String> {
    if session
        .registered_domain_adapter_count()
        .map_err(|error| error.to_string())?
        == 3
    {
        return Ok(());
    }
    for result in [
        session.register_domain_adapter(Arc::new(editor::BlueprintProjectAdapter::new())),
        session.register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new())),
        session.register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new())),
    ] {
        result.map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn model_from_session(session: &dyn ProjectSessionPort) -> Result<ProjectExplorerModel, String> {
    Ok(explorer_model(
        &session
            .current_explorer_snapshot()
            .map_err(|error| error.to_string())?,
        session.history_state().map_err(|error| error.to_string())?,
    ))
}

fn explorer_model(
    snapshot: &ProjectExplorerSnapshot,
    history: ProjectHistoryState,
) -> ProjectExplorerModel {
    ProjectExplorerModel {
        generation: snapshot.generation,
        state: ProjectExplorerState::Ready,
        title: "EXPLORER".into(),
        message: String::new(),
        can_undo: history.can_undo,
        can_redo: history.can_redo,
        items: snapshot
            .entries
            .iter()
            .map(|entry| {
                let root = matches!(entry.kind, ProjectEntryKind::ProjectRoot);
                let folder = matches!(entry.kind, ProjectEntryKind::Folder);
                let asset = matches!(entry.kind, ProjectEntryKind::Asset { .. });
                ProjectExplorerItem {
                    key: entry_key(&entry.key),
                    parent_key: entry.parent.as_ref().map(entry_key),
                    label: entry.display_name.clone(),
                    secondary: secondary_label(&entry.kind).map(str::to_owned),
                    tooltip: entry
                        .relative_path
                        .as_ref()
                        .map(|path| path.as_str().to_owned()),
                    kind: item_kind(&entry.kind),
                    state: item_state(entry.state),
                    capabilities: ProjectExplorerCapabilities {
                        select: true,
                        open: asset,
                        context_menu: true,
                        create: root || folder,
                        rename: folder || asset,
                        duplicate: asset,
                        delete: folder || asset,
                    },
                }
            })
            .collect(),
    }
}

fn entry_key(entry: &ProjectEntryRef) -> String {
    match entry {
        ProjectEntryRef::Project { id } => id.to_string(),
        ProjectEntryRef::Folder { path } => format!("folder:{}", path.as_str()),
        ProjectEntryRef::Asset { id } => id.to_string(),
    }
}

fn item_kind(kind: &ProjectEntryKind) -> ProjectExplorerItemKind {
    match kind {
        ProjectEntryKind::ProjectRoot => ProjectExplorerItemKind::ProjectRoot,
        ProjectEntryKind::Folder => ProjectExplorerItemKind::Folder,
        ProjectEntryKind::Loading => ProjectExplorerItemKind::Loading,
        ProjectEntryKind::Error => ProjectExplorerItemKind::Error,
        ProjectEntryKind::Asset { asset_kind } => match asset_kind {
            AssetKind::Document => ProjectExplorerItemKind::Document,
            AssetKind::Blueprint => ProjectExplorerItemKind::Blueprint,
            AssetKind::Scene => ProjectExplorerItemKind::Scene,
            AssetKind::Prefab => ProjectExplorerItemKind::Prefab,
            AssetKind::Model => ProjectExplorerItemKind::Model,
            AssetKind::Material => ProjectExplorerItemKind::Material,
            AssetKind::Texture => ProjectExplorerItemKind::Texture,
            AssetKind::Animation => ProjectExplorerItemKind::Animation,
            AssetKind::Audio => ProjectExplorerItemKind::Audio,
            AssetKind::Font => ProjectExplorerItemKind::Font,
            AssetKind::Image => ProjectExplorerItemKind::Image,
            AssetKind::Presentation => ProjectExplorerItemKind::Document,
            AssetKind::Binary => ProjectExplorerItemKind::Binary,
            AssetKind::Custom(value) if value == "ui" => ProjectExplorerItemKind::UiDocument,
            AssetKind::Custom(value) if value == "code" => ProjectExplorerItemKind::Code,
            AssetKind::Custom(value) => ProjectExplorerItemKind::Custom(value.clone()),
        },
    }
}

fn secondary_label(kind: &ProjectEntryKind) -> Option<&'static str> {
    match kind {
        ProjectEntryKind::Asset { asset_kind } => Some(match asset_kind {
            AssetKind::Document => "Document",
            AssetKind::Blueprint => "Blueprint",
            AssetKind::Scene => "Scene",
            AssetKind::Prefab => "Prefab",
            AssetKind::Model => "Model",
            AssetKind::Material => "Material",
            AssetKind::Texture => "Texture",
            AssetKind::Animation => "Animation",
            AssetKind::Audio => "Audio",
            AssetKind::Font => "Font",
            AssetKind::Image => "Image",
            AssetKind::Presentation => "Presentation",
            AssetKind::Binary => "Binary",
            AssetKind::Custom(_) => "Custom",
        }),
        _ => None,
    }
}

fn item_state(state: ProjectEntryState) -> ProjectExplorerItemState {
    match state {
        ProjectEntryState::Clean => ProjectExplorerItemState::Clean,
        ProjectEntryState::Dirty => ProjectExplorerItemState::Dirty,
        ProjectEntryState::ReadOnly => ProjectExplorerItemState::ReadOnly,
        ProjectEntryState::Missing => ProjectExplorerItemState::Missing,
        ProjectEntryState::Conflict => ProjectExplorerItemState::Conflict,
        ProjectEntryState::Generated => ProjectExplorerItemState::Generated,
        ProjectEntryState::Loading => ProjectExplorerItemState::Loading,
        ProjectEntryState::Error => ProjectExplorerItemState::Error,
    }
}

#[derive(Serialize, Deserialize)]
struct StoredProjectBrowserViewState {
    schema_version: u32,
    state: ProjectBrowserState,
}

fn encode_browser_state(state: &ProjectBrowserState) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&StoredProjectBrowserViewState {
        schema_version: PROJECT_BROWSER_VIEW_STATE_SCHEMA_VERSION,
        state: state.clone(),
    })
}

fn decode_browser_state(bytes: &[u8]) -> Option<ProjectBrowserState> {
    let stored = serde_json::from_slice::<StoredProjectBrowserViewState>(bytes).ok()?;
    (stored.schema_version == PROJECT_BROWSER_VIEW_STATE_SCHEMA_VERSION).then_some(stored.state)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn complete_task(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if !controller.has_pending_operation() {
            return initial;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(outcome) = controller.poll_async() {
                return outcome;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "project task did not complete"
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn unified_controller_registers_three_domains_on_one_session() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Unified.cell");
        let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
        let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Unified".into(),
            locator: Some(ProjectLocator::DesktopPath(root)),
        }))
        .unwrap();
        session
            .register_domain_adapter(Arc::new(editor::BlueprintProjectAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
            .unwrap();
        assert_eq!(session.registered_domain_adapter_count().unwrap(), 3);

        let mut controller = ProjectController {
            model: model_from_session(session.as_ref()).unwrap(),
            session: Some(session),
            provider: Some(provider),
            tasks: ProjectTaskHost::new(),
            restored_browser_state: None,
            editor_registry: EditorRegistry::new(),
            active_editor: EditorKind::Scene,
            clipboard: None,
        };
        controller.activate_editor("editor-blueprint");
        assert_eq!(controller.active_editor, EditorKind::Blueprint);
        controller.activate_editor("editor-ui");
        assert_eq!(controller.active_editor, EditorKind::Ui);

        let root_key = controller
            .model
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
            .unwrap()
            .key
            .clone();
        for template in [
            ProjectAssetTemplate::Blueprint,
            ProjectAssetTemplate::Ui,
            ProjectAssetTemplate::Scene,
        ] {
            let initial = controller.create_asset(Some(&root_key), template);
            assert!(complete_task(&mut controller, initial).model_changed);
        }
        let catalog = controller
            .session
            .as_ref()
            .unwrap()
            .current_catalog()
            .unwrap();
        assert!(
            catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Blueprint)
        );
        assert!(
            catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Custom("ui".into()))
        );
        assert!(
            catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Scene)
        );

        let blueprint_key = controller
            .model
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::Blueprint)
            .unwrap()
            .key
            .clone();
        assert!(
            controller
                .copy_entries(vec![blueprint_key], false)
                .status
                .contains("复制")
        );
        let initial = controller.paste_entries(Some(&root_key));
        assert!(complete_task(&mut controller, initial).model_changed);
        let initial = controller.save_project();
        let save = complete_task(&mut controller, initial);
        assert!(save.status.contains("保存项目"), "{}", save.status);
    }

    #[test]
    fn provider_failures_reach_ui_with_stable_codes() {
        let temporary = tempfile::tempdir().unwrap();
        let mut controller = ProjectController::new();
        let initial = controller.create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("invalid-extension.zip")
                .to_string_lossy()
                .into_owned(),
        ));
        let result = complete_task(&mut controller, initial);
        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Store(
                ProjectStoreErrorCode::InvalidRequest
            ))
        );
    }

    #[test]
    fn panicking_task_reaches_ui_and_releases_busy_gate() {
        let mut controller = ProjectController::new();
        let initial = controller.dispatch_task(
            || async {
                panic!("injected controller task panic");
                #[allow(unreachable_code)]
                ProjectTaskEvent::ExternalReloaded { changed_paths: 0 }
            },
            "正在执行测试任务…".into(),
        );
        let result = complete_task(&mut controller, initial);

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Internal)
        );
        assert!(result.status.contains("injected controller task panic"));
        assert!(!controller.has_pending_operation());
    }

    #[test]
    fn task_spawn_failure_reaches_ui_and_releases_busy_gate() {
        let spawner: crate::project_task_host::NativeProjectTaskSpawner =
            Arc::new(|_, _| Err(std::io::Error::other("injected controller spawn failure")));
        let mut controller = ProjectController::new();
        controller.tasks = ProjectTaskHost::with_spawner(spawner);

        let result = controller.dispatch_task(
            || async { ProjectTaskEvent::ExternalReloaded { changed_paths: 0 } },
            "正在执行测试任务…".into(),
        );

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Internal)
        );
        assert!(result.status.contains("injected controller spawn failure"));
        assert!(!controller.has_pending_operation());
    }
}
