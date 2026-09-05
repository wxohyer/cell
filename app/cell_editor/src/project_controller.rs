use eui_components::{
    ProjectBrowserEntryRef, ProjectBrowserState, ProjectExplorerAction,
    ProjectExplorerCapabilities, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

#[cfg(not(target_arch = "wasm32"))]
use cell_project::DesktopProjectStoreProvider;
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectCreateRequest,
    ProjectEntryKind, ProjectEntryRef, ProjectEntrySnapshot, ProjectEntryState, ProjectErrorCode,
    ProjectExplorerSnapshot, ProjectHistoryState, ProjectImportFile, ProjectLocator,
    ProjectSessionErrorCode, ProjectSessionExternalState, ProjectSessionHandle, ProjectSessionPort,
    ProjectSessionPortError, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreProviderHandle,
    ProjectStoreRecord, ProjectUserStateKey, ProjectUserStateWriter,
};
#[cfg(target_arch = "wasm32")]
use cell_project::{WebProjectStoreProvider, web_provider_handle};
use db::AssetKind;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc, time::Duration};

use crate::command::ProjectSelection;
use crate::editor_registry::{EditorKind, EditorRegistry};
use crate::project_task_host::{ProjectTaskDispatch, ProjectTaskHost};

const PROJECT_BROWSER_VIEW_STATE_KEY: &str = "project-browser-view-v2";
const PROJECT_BROWSER_VIEW_STATE_SCHEMA_VERSION: u32 = 1;
const PROJECT_BROWSER_SOURCE_ID: &str = "project";
const PROJECT_BROWSER_STATE_DEBOUNCE: Duration = Duration::from_millis(150);

#[derive(Clone, Default, Eq, PartialEq)]
enum BrowserProjection {
    #[default]
    Full,
    Directory(Option<ProjectEntryRef>),
}

pub struct ProjectController {
    model: ProjectExplorerModel,
    session: Option<ProjectSessionHandle>,
    provider: Option<ProjectStoreProviderHandle>,
    tasks: ProjectTaskHost<ProjectTaskEvent>,
    browser_state_writer: ProjectUserStateWriter,
    browser_state_warnings: VecDeque<ProjectControllerOutcome>,
    browser_state_poll_pending: bool,
    restored_browser_state: Option<ProjectBrowserState>,
    browser_projection: BrowserProjection,
    #[cfg(target_arch = "wasm32")]
    web: WebProjectRuntime,
    editor_registry: EditorRegistry,
    active_editor: EditorKind,
    clipboard: Option<ProjectClipboard>,
    clipboard_generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectAssetTemplate {
    Blueprint,
    Ui,
    Scene,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProjectClipboard {
    entries: Vec<ProjectBrowserEntryRef>,
    cut: bool,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct CommandCompletionEffects {
    finish_rename: bool,
    clear_clipboard_generation: Option<u64>,
}

impl CommandCompletionEffects {
    const fn finish_rename() -> Self {
        Self {
            finish_rename: true,
            clear_clipboard_generation: None,
        }
    }

    const fn clear_clipboard(generation: u64) -> Self {
        Self {
            finish_rename: false,
            clear_clipboard_generation: Some(generation),
        }
    }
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
    StaleSource,
    StaleEntry,
    StaleDestination,
    InvalidDestination,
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
        effects: CommandCompletionEffects,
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
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                browser_projection: BrowserProjection::Full,
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                clipboard: None,
                clipboard_generation: 0,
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
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                browser_projection: BrowserProjection::Full,
                web: WebProjectRuntime::new(),
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                clipboard: None,
                clipboard_generation: 0,
            };
            controller.start_web_registry();
            controller
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }

    pub fn update_browser_projection(&mut self, state: &ProjectBrowserState) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let next = if !state.asset_view_visible {
            BrowserProjection::Full
        } else {
            let location = match &state.current_location {
                Some(location) if location.source_id != PROJECT_BROWSER_SOURCE_ID => return false,
                Some(location)
                    if location.entry_key == session.manifest().project_id.to_string() =>
                {
                    None
                }
                Some(location) => {
                    let Some(path) = location.entry_key.strip_prefix("folder:") else {
                        return false;
                    };
                    let Ok(path) = db::AssetPath::new(path) else {
                        return false;
                    };
                    Some(ProjectEntryRef::Folder { path })
                }
                None => None,
            };
            BrowserProjection::Directory(location)
        };
        if next == self.browser_projection {
            return false;
        }
        self.browser_projection = next;
        self.refresh();
        true
    }

    pub fn has_open_project(&self) -> bool {
        self.session.is_some()
    }

    pub fn can_modify_project(&self) -> bool {
        self.has_open_project()
            && !self.has_pending_operation()
            && self.session.as_ref().is_some_and(|session| {
                session
                    .access_mode()
                    .is_ok_and(|mode| mode == ProjectAccessMode::Writable)
            })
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

    pub fn needs_background_poll(&self) -> bool {
        self.tasks.is_pending()
            || !self.browser_state_writer.is_idle()
            || !self.browser_state_warnings.is_empty()
            || self.browser_state_poll_pending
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
            && self.session.as_ref().is_some_and(|session| {
                session
                    .access_mode()
                    .is_ok_and(|mode| mode == ProjectAccessMode::Writable)
            })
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
            "editor-prefab" => EditorKind::Prefab,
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
        self.open_project_path_with_access(path, label, ProjectAccessMode::Writable)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_project_path_with_access(
        &mut self,
        path: &std::path::Path,
        label: &str,
        access_mode: ProjectAccessMode,
    ) -> ProjectControllerOutcome {
        if !self
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
        {
            return controller_error(
                ProjectControllerErrorCode::Internal,
                "浏览器状态仍在保存，暂未切换项目，请稍后重试",
            );
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        let locator = ProjectLocator::DesktopPath(path.to_owned());
        let label = label.to_owned();
        let pending_status = format!("{label}…");
        self.dispatch_task(
            move || async move {
                match provider.open_project(locator, access_mode).await {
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
            CommandCompletionEffects::default(),
        )
    }

    pub fn create_asset(
        &mut self,
        parent: Option<&ProjectBrowserEntryRef>,
        template: ProjectAssetTemplate,
    ) -> ProjectControllerOutcome {
        let parent = match self.resolve_destination(parent) {
            Ok(parent) => parent,
            Err(error) => return error,
        };
        let parent_key = entry_key(&parent);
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
            ProjectAssetTemplate::Scene => ("New Scene", ".scene", AssetKind::Scene, "创建场景"),
        };
        let name = self.unique_child_name(&parent_key, stem, extension);
        self.execute(
            ProjectCommand::CreateAsset { parent, name, kind },
            label,
            CommandCompletionEffects::default(),
        )
    }

    pub fn copy_entries(
        &mut self,
        entries: Vec<ProjectBrowserEntryRef>,
        cut: bool,
    ) -> ProjectControllerOutcome {
        if entries.is_empty() {
            return outcome(if cut {
                "没有可剪切的项目资源"
            } else {
                "没有可复制的项目资源"
            });
        }
        let selected = match self.resolve_entry_snapshots(&entries) {
            Ok(selected) => selected,
            Err(error) => return error,
        };
        if selected
            .iter()
            .any(|item| item.kind == ProjectEntryKind::ProjectRoot)
        {
            return outcome("项目根目录不能放入项目剪贴板");
        }
        if !cut
            && selected
                .iter()
                .any(|item| item.kind == ProjectEntryKind::Folder)
        {
            return outcome("当前只支持复制资源；文件夹可使用剪切后粘贴移动");
        }
        let count = entries.len();
        let generation = self.next_clipboard_generation();
        self.clipboard = Some(ProjectClipboard {
            entries,
            cut,
            generation,
        });
        outcome(format!(
            "已{} {count} 个项目资源",
            if cut { "剪切" } else { "复制" }
        ))
    }

    pub fn paste_entries(
        &mut self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> ProjectControllerOutcome {
        let Some(clipboard) = self.clipboard.clone() else {
            return outcome("项目剪贴板为空");
        };
        let targets = match self.resolve_entries(&clipboard.entries) {
            Ok(targets) => targets,
            Err(mut error) => {
                if error.error_code == Some(ProjectControllerErrorCode::StaleEntry) {
                    error.status = "项目剪贴板中的资源已经变化".into();
                }
                return error;
            }
        };
        let destination = match self.resolve_destination(destination) {
            Ok(destination) => destination,
            Err(error) => return error,
        };
        if clipboard.cut {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "粘贴移动",
                CommandCompletionEffects::clear_clipboard(clipboard.generation),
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
                CommandCompletionEffects::default(),
            )
        }
    }

    pub fn restored_browser_state(&self) -> Option<ProjectBrowserState> {
        self.restored_browser_state.clone()
    }

    pub fn save_browser_state(
        &mut self,
        state: &ProjectBrowserState,
    ) -> Option<ProjectControllerOutcome> {
        let (Some(provider), Some(session)) = (self.provider.clone(), self.session.as_ref()) else {
            return None;
        };
        let bytes = match encode_browser_state(state) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Some(controller_error(
                    ProjectControllerErrorCode::Internal,
                    format!("项目浏览器状态无法编码：{error}"),
                ));
            }
        };
        let key = ProjectUserStateKey::new(
            session.manifest().project_id,
            PROJECT_BROWSER_VIEW_STATE_KEY,
        );
        match self.browser_state_writer.queue(provider, key, bytes) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(browser_state_write_warning(None, error)),
        }
    }

    fn open_asset(
        &mut self,
        entry: &ProjectBrowserEntryRef,
        pinned: bool,
    ) -> ProjectControllerOutcome {
        let target = match self.resolve_entry(entry) {
            Ok(target) => target,
            Err(error) => return error,
        };
        let ProjectEntryRef::Asset { id } = target else {
            return outcome(format!("{} 不是可打开资源", entry.entry_key));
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

    pub fn handle(
        &mut self,
        source_id: &str,
        action: ProjectExplorerAction,
    ) -> ProjectControllerOutcome {
        if source_id != PROJECT_BROWSER_SOURCE_ID {
            return stale_source(source_id);
        }
        self.handle_project(source_id, action)
    }

    fn handle_project(
        &mut self,
        source_id: &str,
        action: ProjectExplorerAction,
    ) -> ProjectControllerOutcome {
        match action {
            ProjectExplorerAction::CreateFolder { parent_key } => {
                let parent_ref = browser_entry(source_id, parent_key);
                let parent = match self.resolve_destination(Some(&parent_ref)) {
                    Ok(parent) => parent,
                    Err(error) => return error,
                };
                let parent_key = entry_key(&parent);
                let name = self.unique_child_name(&parent_key, "New Folder", "");
                self.execute(
                    ProjectCommand::CreateFolder { parent, name },
                    "新建文件夹",
                    CommandCompletionEffects::default(),
                )
            }
            ProjectExplorerAction::CreateAsset { parent_key } => {
                let parent_ref = browser_entry(source_id, parent_key);
                let parent = match self.resolve_destination(Some(&parent_ref)) {
                    Ok(parent) => parent,
                    Err(error) => return error,
                };
                let parent_key = entry_key(&parent);
                let name = self.unique_child_name(&parent_key, "New Document", ".document");
                self.execute(
                    ProjectCommand::CreateAsset {
                        parent,
                        name,
                        kind: AssetKind::Document,
                    },
                    "新建资源",
                    CommandCompletionEffects::default(),
                )
            }
            ProjectExplorerAction::CommitRename { key, name } => {
                let entry = browser_entry(source_id, key);
                let target = match self.resolve_entry(&entry) {
                    Ok(target) => target,
                    Err(error) => return error,
                };
                self.execute(
                    ProjectCommand::RenameEntry { target, name },
                    "重命名资源",
                    CommandCompletionEffects::finish_rename(),
                )
            }
            ProjectExplorerAction::Duplicate { key } => {
                let entry = browser_entry(source_id, key);
                let snapshot_entry = match self
                    .resolve_entry_snapshot(&entry, ProjectControllerErrorCode::StaleEntry)
                {
                    Ok(entry) => entry,
                    Err(error) => return error,
                };
                let ProjectEntryRef::Asset { id } = snapshot_entry.key else {
                    return outcome("只能复制资源");
                };
                let Some(parent) = snapshot_entry.parent else {
                    return controller_error(
                        ProjectControllerErrorCode::StaleDestination,
                        "复制目标的父目录已经变化，请刷新后重试",
                    );
                };
                let parent = browser_entry(source_id, entry_key(&parent));
                let destination = match self.resolve_destination(Some(&parent)) {
                    Ok(destination) => destination,
                    Err(error) => return error,
                };
                self.execute(
                    ProjectCommand::DuplicateAssets {
                        assets: vec![id],
                        destination,
                    },
                    "复制资源",
                    CommandCompletionEffects::default(),
                )
            }
            ProjectExplorerAction::DeleteImpactRequested { key } => {
                outcome(format!("{key} 将移入可撤销回收区；再次点击删除确认"))
            }
            ProjectExplorerAction::DeleteConfirmed { key } => {
                let entry = browser_entry(source_id, key);
                let target = match self.resolve_entry(&entry) {
                    Ok(target) => target,
                    Err(error) => return error,
                };
                self.execute(
                    ProjectCommand::DeleteEntries {
                        targets: vec![target],
                    },
                    "删除资源",
                    CommandCompletionEffects::default(),
                )
            }
            ProjectExplorerAction::DropEntries {
                keys,
                destination_key,
                copy,
            } => self.execute_drop(source_id, keys, destination_key, copy),
            ProjectExplorerAction::ImportFiles {
                destination_key,
                files,
            } => {
                let destination = browser_entry(source_id, destination_key);
                let destination = match self.resolve_destination(Some(&destination)) {
                    Ok(destination) => destination,
                    Err(error) => return error,
                };
                self.execute(
                    ProjectCommand::ImportFiles {
                        destination,
                        files: files
                            .into_iter()
                            .map(|file| ProjectImportFile {
                                name: file.name,
                                bytes: file.bytes,
                            })
                            .collect(),
                    },
                    "导入资源",
                    CommandCompletionEffects::default(),
                )
            }
            ProjectExplorerAction::Undo => self.execute(
                ProjectCommand::Undo,
                "撤销",
                CommandCompletionEffects::default(),
            ),
            ProjectExplorerAction::Redo => self.execute(
                ProjectCommand::Redo,
                "重做",
                CommandCompletionEffects::default(),
            ),
            ProjectExplorerAction::Refresh => self.refresh_external(),
            ProjectExplorerAction::BeginRename { key } => outcome(format!("正在重命名 {key}")),
            ProjectExplorerAction::Select { key } => outcome(format!("已选择 {key}")),
            ProjectExplorerAction::OpenPreview { key } => {
                self.open_asset(&browser_entry(source_id, key), false)
            }
            ProjectExplorerAction::OpenPinned { key } => {
                self.open_asset(&browser_entry(source_id, key), true)
            }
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
        effects: CommandCompletionEffects,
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
                        effects,
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            format!("{pending_label}…"),
        )
    }

    fn execute_drop(
        &mut self,
        source_id: &str,
        keys: Vec<String>,
        destination_key: String,
        copy: bool,
    ) -> ProjectControllerOutcome {
        let entries = keys
            .iter()
            .cloned()
            .map(|key| browser_entry(source_id, key))
            .collect::<Vec<_>>();
        let targets = match self.resolve_entries(&entries) {
            Ok(targets) => targets,
            Err(mut error) => {
                if error.error_code == Some(ProjectControllerErrorCode::StaleEntry) {
                    error.status = "拖放目标已变化，请刷新后重试".into();
                }
                return error;
            }
        };
        let destination = browser_entry(source_id, destination_key);
        let destination = match self.resolve_destination(Some(&destination)) {
            Ok(destination) => destination,
            Err(error) => return error,
        };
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
                CommandCompletionEffects::default(),
            )
        } else {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "拖放移动",
                CommandCompletionEffects::default(),
            )
        }
    }

    fn refresh(&mut self) {
        if let Some(session) = &self.session {
            let mut snapshot =
                snapshot_from_session_projection(session.as_ref(), &self.browser_projection);
            if matches!(
                self.browser_projection,
                BrowserProjection::Directory(Some(_))
            ) && snapshot
                .as_ref()
                .is_err_and(|error| error.code() == ProjectSessionErrorCode::NotFound)
            {
                // Repair the view after its directory was deleted. Mutation
                // destinations continue to use the strict resolver.
                self.browser_projection = BrowserProjection::Directory(None);
                snapshot =
                    snapshot_from_session_projection(session.as_ref(), &self.browser_projection);
            }
            match snapshot
                .map_err(|error| error.to_string())
                .and_then(|snapshot| model_from_project_snapshot(session.as_ref(), &snapshot))
            {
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

    fn resolve_entries(
        &self,
        entries: &[ProjectBrowserEntryRef],
    ) -> Result<Vec<ProjectEntryRef>, ProjectControllerOutcome> {
        Ok(self
            .resolve_entry_snapshots(entries)?
            .into_iter()
            .map(|entry| entry.key)
            .collect())
    }

    fn resolve_entry(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntryRef, ProjectControllerOutcome> {
        Ok(self
            .resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry)?
            .key)
    }

    fn resolve_entry_snapshot(
        &self,
        entry: &ProjectBrowserEntryRef,
        missing_code: ProjectControllerErrorCode,
    ) -> Result<ProjectEntrySnapshot, ProjectControllerOutcome> {
        self.resolve_entry_snapshots_with_code(std::slice::from_ref(entry), missing_code)
            .map(|mut entries| entries.remove(0))
    }

    fn resolve_entry_snapshots(
        &self,
        entries: &[ProjectBrowserEntryRef],
    ) -> Result<Vec<ProjectEntrySnapshot>, ProjectControllerOutcome> {
        self.resolve_entry_snapshots_with_code(entries, ProjectControllerErrorCode::StaleEntry)
    }

    fn resolve_entry_snapshots_with_code(
        &self,
        entries: &[ProjectBrowserEntryRef],
        missing_code: ProjectControllerErrorCode,
    ) -> Result<Vec<ProjectEntrySnapshot>, ProjectControllerOutcome> {
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.source_id != PROJECT_BROWSER_SOURCE_ID)
        {
            return Err(stale_source(&entry.source_id));
        }
        let Some(session) = self.session.as_ref() else {
            return Err(controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::NotFound),
                "未打开项目",
            ));
        };
        let snapshot = session.current_explorer_snapshot().map_err(|error| {
            controller_error(
                ProjectControllerErrorCode::Session(error.code()),
                error.to_string(),
            )
        })?;
        let mut resolved = Vec::with_capacity(entries.len());
        for reference in entries {
            let Some(entry) = snapshot
                .entries
                .iter()
                .find(|entry| entry_key(&entry.key) == reference.entry_key)
            else {
                return Err(controller_error(
                    missing_code,
                    format!("项目条目 {} 已经变化，请刷新后重试", reference.entry_key),
                ));
            };
            resolved.push(entry.clone());
        }
        Ok(resolved)
    }

    fn resolve_destination(
        &self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> Result<ProjectEntryRef, ProjectControllerOutcome> {
        let Some(destination) = destination else {
            let Some(session) = self.session.as_ref() else {
                return Err(controller_error(
                    ProjectControllerErrorCode::Session(ProjectSessionErrorCode::NotFound),
                    "未打开项目",
                ));
            };
            return Ok(ProjectEntryRef::Project {
                id: session.manifest().project_id,
            });
        };
        let entry =
            self.resolve_entry_snapshot(destination, ProjectControllerErrorCode::StaleDestination)?;
        match entry.kind {
            ProjectEntryKind::ProjectRoot | ProjectEntryKind::Folder => Ok(entry.key),
            _ => Err(controller_error(
                ProjectControllerErrorCode::InvalidDestination,
                format!("{} 不是有效的项目目标目录", destination.entry_key),
            )),
        }
    }

    fn next_clipboard_generation(&mut self) -> u64 {
        self.clipboard_generation = self.clipboard_generation.wrapping_add(1).max(1);
        self.clipboard_generation
    }

    fn clear_clipboard(&mut self) {
        self.next_clipboard_generation();
        self.clipboard = None;
    }

    fn clear_clipboard_if_generation(&mut self, generation: u64) {
        if self
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| clipboard.generation == generation)
        {
            self.clear_clipboard();
        }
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

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_user_state_root_for_test(&mut self, root: std::path::PathBuf) {
        self.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            root,
        )));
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
                if self.session.is_some() {
                    self.browser_state_writer.request_flush();
                }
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
                self.browser_projection = BrowserProjection::Full;
                self.clear_clipboard();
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
                effects,
            } => {
                if result.status == ProjectCommandStatus::Applied {
                    if let Some(generation) = effects.clear_clipboard_generation {
                        self.clear_clipboard_if_generation(generation);
                    }
                    self.refresh();
                    ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", result.revision.value()),
                        model_changed: true,
                        finish_rename: effects.finish_rename,
                        ..ProjectControllerOutcome::default()
                    }
                } else {
                    let diagnostic = result.diagnostics.first();
                    let message = diagnostic
                        .map_or_else(|| format!("{label}失败"), |value| value.message.clone());
                    let conflict = result.status == ProjectCommandStatus::Conflict;
                    if conflict {
                        self.model.state = ProjectExplorerState::Conflict;
                        self.model.message = message.clone();
                    }
                    ProjectControllerOutcome {
                        status: message,
                        model_changed: conflict,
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
        let conflict = matches!(
            error_code,
            ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
                    | ProjectSessionErrorCode::ExternalConflict
            )
        );
        let faulted = matches!(
            error_code,
            ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::FaultedSession | ProjectSessionErrorCode::RecoveryRequired
            )
        );
        let model_changed = self.session.is_none() || conflict || faulted;
        if model_changed {
            self.model.state = if conflict {
                ProjectExplorerState::Conflict
            } else {
                ProjectExplorerState::Error
            };
            self.model.message.clone_from(&message);
        }
        ProjectControllerOutcome {
            status: message,
            model_changed,
            error_code: Some(error_code),
            ..ProjectControllerOutcome::default()
        }
    }

    pub fn poll_async(&mut self) -> Option<ProjectControllerOutcome> {
        self.collect_browser_state_completions();
        if let Some(event) = self.tasks.poll() {
            return Some(match event {
                Ok(event) => self.apply_task_event(event),
                Err(error) => {
                    self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string()))
                }
            });
        }
        self.browser_state_warnings.pop_front()
    }

    fn collect_browser_state_completions(&mut self) {
        while let Some(completion) = self.browser_state_writer.poll_completed() {
            if let Err(error) = completion.result {
                self.browser_state_warnings
                    .push_back(browser_state_write_warning(
                        Some(completion.generation),
                        error,
                    ));
            }
        }
        if self.browser_state_writer.is_idle() {
            self.browser_state_poll_pending = false;
        }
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
        let flush = self.browser_state_writer.flush(Duration::from_secs(2));
        self.dispatch_task(
            move || async move {
                if !flush.await {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(
                        "浏览器状态仍在保存，暂未切换项目，请稍后重试".into(),
                    ));
                }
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

fn controller_error(
    code: ProjectControllerErrorCode,
    status: impl Into<String>,
) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        error_code: Some(code),
        ..ProjectControllerOutcome::default()
    }
}

fn browser_state_write_warning(
    generation: Option<u64>,
    error: ProjectStoreError,
) -> ProjectControllerOutcome {
    let generation = generation
        .map(|generation| format!("（generation {generation}）"))
        .unwrap_or_default();
    controller_error(
        ProjectControllerErrorCode::Store(error.code()),
        format!("项目浏览器状态保存失败{generation}：{error}"),
    )
}

fn stale_source(source_id: &str) -> ProjectControllerOutcome {
    controller_error(
        ProjectControllerErrorCode::StaleSource,
        format!("项目来源 {source_id} 已变化或尚未挂载"),
    )
}

fn browser_entry(source_id: &str, entry_key: impl Into<String>) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: source_id.to_owned(),
        entry_key: entry_key.into(),
    }
}

fn register_session_adapters(session: &dyn ProjectSessionPort) -> Result<(), String> {
    if session.access_mode().map_err(|error| error.to_string())? == ProjectAccessMode::ReadOnly {
        return Ok(());
    }
    if session
        .registered_domain_adapter_count()
        .map_err(|error| error.to_string())?
        == 4
    {
        return Ok(());
    }
    for result in [
        session.register_domain_adapter(Arc::new(editor::BlueprintProjectAdapter::new())),
        session.register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new())),
        session.register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new())),
        session.register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new())),
    ] {
        result.map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
fn model_from_session(session: &dyn ProjectSessionPort) -> Result<ProjectExplorerModel, String> {
    model_from_session_projection(session, &BrowserProjection::Full)
}

#[cfg(test)]
fn model_from_session_projection(
    session: &dyn ProjectSessionPort,
    projection: &BrowserProjection,
) -> Result<ProjectExplorerModel, String> {
    let snapshot =
        snapshot_from_session_projection(session, projection).map_err(|error| error.to_string())?;
    model_from_project_snapshot(session, &snapshot)
}

fn snapshot_from_session_projection(
    session: &dyn ProjectSessionPort,
    projection: &BrowserProjection,
) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
    match projection {
        BrowserProjection::Full => session.current_explorer_snapshot(),
        BrowserProjection::Directory(location) => {
            session.current_browser_snapshot(location.as_ref())
        }
    }
}

fn model_from_project_snapshot(
    session: &dyn ProjectSessionPort,
    snapshot: &ProjectExplorerSnapshot,
) -> Result<ProjectExplorerModel, String> {
    let mut model = explorer_model(
        snapshot,
        session.history_state().map_err(|error| error.to_string())?,
    );
    if session.access_mode().map_err(|error| error.to_string())? == ProjectAccessMode::ReadOnly {
        model.state = ProjectExplorerState::ReadOnly;
        model.can_undo = false;
        model.can_redo = false;
        for item in &mut model.items {
            item.capabilities.create = false;
            item.capabilities.rename = false;
            item.capabilities.duplicate = false;
            item.capabilities.delete = false;
        }
    }
    Ok(model)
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
                let writable = entry.state != ProjectEntryState::ReadOnly;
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
                        create: writable && (root || folder),
                        rename: writable && (folder || asset),
                        duplicate: writable && asset,
                        delete: writable && (folder || asset),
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
    use cell_project::{ProjectStoreCapabilities, ProjectStoreFuture, ProjectStoreProvider};

    struct FailingUserStateProvider;

    impl ProjectStoreProvider for FailingUserStateProvider {
        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                persistent_user_state: true,
                ..ProjectStoreCapabilities::default()
            }
        }

        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn create_project(
            &self,
            _request: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "create test project",
                })
            })
        }

        fn open_project(
            &self,
            _locator: ProjectLocator,
            _access_mode: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "open test project",
                })
            })
        }

        fn read_user_state(
            &self,
            _project: db::ProjectId,
            _key: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            Box::pin(async { Ok(None) })
        }

        fn write_user_state(
            &self,
            _project: db::ProjectId,
            _key: &str,
            _bytes: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            Box::pin(async {
                Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "write browser state",
                    "injected user-state failure",
                ))
            })
        }
    }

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

    fn controller_fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join(format!("{name}.cell"));
        let mut controller = ProjectController::new();
        let initial = controller.create_project(ProjectSelection::NativePath(
            root.to_string_lossy().into_owned(),
        ));
        let opened = complete_task(&mut controller, initial);
        assert!(opened.model_changed, "{}", opened.status);
        (temporary, controller)
    }

    fn browser_state_controller(
        name: &str,
        debounce: Duration,
    ) -> (
        tempfile::TempDir,
        db::ProjectId,
        ProjectStoreProviderHandle,
        ProjectController,
    ) {
        let temporary = tempfile::tempdir().unwrap();
        let user_state_root = temporary.path().join("user-state");
        std::fs::create_dir_all(&user_state_root).unwrap();
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(user_state_root),
        );
        let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: name.into(),
            locator: Some(ProjectLocator::DesktopPath(
                temporary.path().join(format!("{name}.cell")),
            )),
        }))
        .unwrap();
        register_session_adapters(session.as_ref()).unwrap();
        let project = session.manifest().project_id;
        let controller = ProjectController {
            model: model_from_session(session.as_ref()).unwrap(),
            session: Some(session),
            provider: Some(provider.clone()),
            tasks: ProjectTaskHost::new(),
            browser_state_writer: ProjectUserStateWriter::new(debounce),
            browser_state_warnings: VecDeque::new(),
            browser_state_poll_pending: false,
            restored_browser_state: None,
            browser_projection: BrowserProjection::Full,
            editor_registry: EditorRegistry::new(),
            active_editor: EditorKind::Scene,
            clipboard: None,
            clipboard_generation: 0,
        };
        (temporary, project, provider, controller)
    }

    fn browser_state(marker: f32) -> ProjectBrowserState {
        ProjectBrowserState {
            source_scroll_offset: [marker, marker + 1.0],
            asset_scroll_offset: [marker + 2.0, marker + 3.0],
            ..ProjectBrowserState::default()
        }
    }

    #[test]
    fn browser_state_latest_generation_is_flushed_on_drop() {
        let (_temporary, project, provider, mut controller) =
            browser_state_controller("FlushState", Duration::from_secs(60));
        assert!(controller.save_browser_state(&browser_state(1.0)).is_none());
        assert!(controller.save_browser_state(&browser_state(9.0)).is_none());
        drop(controller);
        let bytes =
            pollster::block_on(provider.read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY))
                .unwrap()
                .unwrap();
        assert_eq!(
            decode_browser_state(&bytes).unwrap().source_scroll_offset,
            [9.0, 10.0]
        );
    }

    #[test]
    fn directory_projection_tracks_navigation_and_full_tree_mode() {
        let (_temporary, mut controller) = controller_fixture("DirectoryQuery");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let folder = item_key(&controller, |item| item.label == "UI");
        let root_ref = browser_entry("project", root);
        let folder_ref = browser_entry("project", folder.clone());
        let root_asset = create_asset_for_test(
            &mut controller,
            Some(&root_ref),
            ProjectAssetTemplate::Blueprint,
        );
        let folder_asset =
            create_asset_for_test(&mut controller, Some(&folder_ref), ProjectAssetTemplate::Ui);
        let mut state = ProjectBrowserState {
            current_location: Some(eui_components::ProjectBrowserLocation {
                source_id: "project".into(),
                entry_key: folder,
            }),
            ..ProjectBrowserState::default()
        };
        assert!(controller.update_browser_projection(&state));
        assert!(
            controller
                .model
                .items
                .iter()
                .any(|item| item.key == folder_asset)
        );
        assert!(
            !controller
                .model
                .items
                .iter()
                .any(|item| item.key == root_asset)
        );
        assert!(!controller.update_browser_projection(&state));
        state.asset_view_visible = false;
        assert!(controller.update_browser_projection(&state));
        assert!(
            controller
                .model
                .items
                .iter()
                .any(|item| item.key == root_asset)
        );
    }

    #[test]
    fn only_conflict_command_status_changes_project_health() {
        let (_temporary, mut controller) = controller_fixture("CommandHealth");
        let root = ProjectEntryRef::Project {
            id: controller.session.as_ref().unwrap().manifest().project_id,
        };
        let result = pollster::block_on(controller.session.as_ref().unwrap().execute_command(
            ProjectCommand::CreateFolder {
                parent: root,
                name: "../invalid".into(),
            },
            "invalid".into(),
        ))
        .unwrap();
        for status in [
            ProjectCommandStatus::Rejected,
            ProjectCommandStatus::Unsupported,
            ProjectCommandStatus::Validated,
            ProjectCommandStatus::Conflict,
        ] {
            let mut result = result.clone();
            result.status = status;
            controller.model.state = ProjectExplorerState::Ready;
            let outcome = controller.apply_task_event(ProjectTaskEvent::CommandCompleted {
                result,
                label: "test".into(),
                effects: CommandCompletionEffects::default(),
            });
            let conflict = status == ProjectCommandStatus::Conflict;
            assert_eq!(outcome.model_changed, conflict);
            assert_eq!(
                controller.model.state,
                if conflict {
                    ProjectExplorerState::Conflict
                } else {
                    ProjectExplorerState::Ready
                }
            );
        }
    }

    #[test]
    fn browser_state_failure_is_visible_without_project_conflict() {
        let (_temporary, _, _, mut controller) =
            browser_state_controller("FailedState", Duration::ZERO);
        controller.provider = Some(Arc::new(FailingUserStateProvider));
        assert!(controller.save_browser_state(&browser_state(1.0)).is_none());
        assert!(
            controller
                .browser_state_writer
                .flush_blocking(Duration::from_secs(2))
        );
        let warning = controller.poll_async().unwrap();
        assert!(warning.status.contains("状态保存失败"));
        assert!(!warning.model_changed);
        assert_eq!(controller.model.state, ProjectExplorerState::Ready);
        assert!(!controller.needs_background_poll());
    }

    #[test]
    fn read_only_session_opens_without_writable_adapter_registration() {
        let (temporary, owner) = controller_fixture("ReadOnly");
        let mut reader = ProjectController::new();
        let initial = reader.open_project_path_with_access(
            &temporary.path().join("ReadOnly.cell"),
            "只读打开",
            ProjectAccessMode::ReadOnly,
        );
        let completed = complete_task(&mut reader, initial);
        assert!(completed.error_code.is_none(), "{}", completed.status);
        assert_eq!(reader.model.state, ProjectExplorerState::ReadOnly);
        assert!(!reader.model.can_undo && !reader.model.can_redo);
        for item in &reader.model.items {
            let caps = &item.capabilities;
            assert!(!caps.create && !caps.rename && !caps.duplicate && !caps.delete);
        }
        let result = pollster::block_on(
            reader
                .session
                .as_ref()
                .unwrap()
                .execute_command(ProjectCommand::Undo, "denied".into()),
        )
        .unwrap_err();
        assert_eq!(result.code(), ProjectSessionErrorCode::ReadOnly);
        drop(owner);
    }

    fn item_key(
        controller: &ProjectController,
        predicate: impl Fn(&ProjectExplorerItem) -> bool,
    ) -> String {
        controller
            .model
            .items
            .iter()
            .find(|item| predicate(item))
            .expect("project fixture item must exist")
            .key
            .clone()
    }

    fn create_asset_for_test(
        controller: &mut ProjectController,
        parent: Option<&ProjectBrowserEntryRef>,
        template: ProjectAssetTemplate,
    ) -> String {
        let before = controller
            .model
            .items
            .iter()
            .map(|item| item.key.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let initial = controller.create_asset(parent, template);
        let completed = complete_task(controller, initial);
        assert!(completed.model_changed, "{}", completed.status);
        controller
            .model
            .items
            .iter()
            .find(|item| !before.contains(&item.key))
            .expect("created asset must appear in the refreshed model")
            .key
            .clone()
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
        session
            .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
            .unwrap();
        assert_eq!(session.registered_domain_adapter_count().unwrap(), 4);

        let mut controller = ProjectController {
            model: model_from_session(session.as_ref()).unwrap(),
            session: Some(session),
            provider: Some(provider),
            tasks: ProjectTaskHost::new(),
            browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
            browser_state_warnings: VecDeque::new(),
            browser_state_poll_pending: false,
            restored_browser_state: None,
            browser_projection: BrowserProjection::Full,
            editor_registry: EditorRegistry::new(),
            active_editor: EditorKind::Scene,
            clipboard: None,
            clipboard_generation: 0,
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
            let parent = browser_entry(PROJECT_BROWSER_SOURCE_ID, root_key.clone());
            let initial = controller.create_asset(Some(&parent), template);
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
                .copy_entries(
                    vec![browser_entry(PROJECT_BROWSER_SOURCE_ID, blueprint_key)],
                    false,
                )
                .status
                .contains("复制")
        );
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root_key);
        let initial = controller.paste_entries(Some(&root));
        assert!(complete_task(&mut controller, initial).model_changed);
        let initial = controller.save_project();
        let save = complete_task(&mut controller, initial);
        assert!(save.status.contains("保存项目"), "{}", save.status);
    }

    #[test]
    fn cut_paste_clears_clipboard_after_async_success() {
        let (_temporary, mut controller) = controller_fixture("CutPasteSuccess");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());

        controller.copy_entries(vec![asset.clone()], true);
        let initial = controller.paste_entries(Some(&destination));
        assert!(controller.can_paste());
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        assert!(!controller.can_paste());
        assert_eq!(
            controller
                .model
                .items
                .iter()
                .find(|item| item.key == asset.entry_key)
                .and_then(|item| item.parent_key.as_deref()),
            Some(ui.as_str())
        );
    }

    #[test]
    fn cut_paste_preserves_clipboard_after_failure() {
        let (_temporary, mut controller) = controller_fixture("CutPasteFailure");
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let ui = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

        controller.copy_entries(vec![ui.clone()], true);
        let initial = controller.paste_entries(Some(&ui));
        let completed = complete_task(&mut controller, initial);

        assert_eq!(
            completed.error_code,
            Some(ProjectControllerErrorCode::Command(
                ProjectErrorCode::InvalidRequest
            ))
        );
        assert!(controller.can_paste());
        assert_eq!(controller.model.state, ProjectExplorerState::Ready);
        assert!(!completed.model_changed);
        assert!(
            controller
                .clipboard
                .as_ref()
                .is_some_and(|clipboard| { clipboard.cut && clipboard.entries == vec![ui] })
        );
    }

    #[test]
    fn copy_paste_preserves_clipboard_after_success() {
        let (_temporary, mut controller) = controller_fixture("CopyPasteSuccess");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

        controller.copy_entries(vec![asset.clone()], false);
        let generation = controller.clipboard.as_ref().unwrap().generation;
        let initial = controller.paste_entries(Some(&destination));
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        assert!(controller.can_paste());
        assert!(controller.clipboard.as_ref().is_some_and(|clipboard| {
            !clipboard.cut && clipboard.generation == generation && clipboard.entries == vec![asset]
        }));
    }

    #[test]
    fn stale_cut_paste_completion_does_not_clear_new_clipboard() {
        let (_temporary, mut controller) = controller_fixture("StaleCutPasteCompletion");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let cut_asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let copied_later =
            create_asset_for_test(&mut controller, Some(&root), ProjectAssetTemplate::Scene);
        let cut_asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, cut_asset);
        let copied_later = browser_entry(PROJECT_BROWSER_SOURCE_ID, copied_later);
        let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

        controller.copy_entries(vec![cut_asset], true);
        let stale_generation = controller.clipboard.as_ref().unwrap().generation;
        let initial = controller.paste_entries(Some(&destination));
        controller.copy_entries(vec![copied_later.clone()], false);
        let current_generation = controller.clipboard.as_ref().unwrap().generation;
        assert_ne!(current_generation, stale_generation);
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        assert!(controller.clipboard.as_ref().is_some_and(|clipboard| {
            !clipboard.cut
                && clipboard.generation == current_generation
                && clipboard.entries == vec![copied_later]
        }));
    }

    #[test]
    fn invalid_destination_does_not_fallback_to_project_root() {
        let (_temporary, mut controller) = controller_fixture("StaleDestination");
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let ui = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());
        let asset =
            create_asset_for_test(&mut controller, Some(&ui), ProjectAssetTemplate::Blueprint);
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        controller.copy_entries(vec![asset.clone()], true);
        let stale = browser_entry(PROJECT_BROWSER_SOURCE_ID, "folder:Missing");

        let result = controller.paste_entries(Some(&stale));

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::StaleDestination)
        );
        assert!(!controller.has_pending_operation());
        assert!(controller.can_paste());
        assert_eq!(
            controller
                .model
                .items
                .iter()
                .find(|item| item.key == asset.entry_key)
                .and_then(|item| item.parent_key.as_deref()),
            Some(ui.entry_key.as_str())
        );
    }

    #[test]
    fn asset_destination_is_rejected_before_dispatch() {
        let (_temporary, mut controller) = controller_fixture("AssetDestination");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        controller.copy_entries(vec![asset.clone()], false);

        let result = controller.paste_entries(Some(&asset));

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::InvalidDestination)
        );
        assert!(!controller.has_pending_operation());
    }

    #[test]
    fn none_destination_uses_project_root() {
        let (_temporary, mut controller) = controller_fixture("ImplicitRoot");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });

        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint);

        assert_eq!(
            controller
                .model
                .items
                .iter()
                .find(|item| item.key == asset)
                .and_then(|item| item.parent_key.as_deref()),
            Some(root.as_str())
        );
    }

    #[test]
    fn foreign_source_does_not_resolve_as_project_entry() {
        let (_temporary, mut controller) = controller_fixture("ForeignSource");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });

        let result = controller.handle(
            "library:system",
            ProjectExplorerAction::CreateFolder { parent_key: root },
        );

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::StaleSource)
        );
        assert!(!controller.has_pending_operation());
    }

    #[test]
    fn duplicate_with_stale_model_parent_does_not_fallback_to_root() {
        let (_temporary, mut controller) = controller_fixture("DuplicateParent");
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let ui_ref = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());
        let asset = create_asset_for_test(
            &mut controller,
            Some(&ui_ref),
            ProjectAssetTemplate::Blueprint,
        );
        controller
            .model
            .items
            .iter_mut()
            .find(|item| item.key == asset)
            .unwrap()
            .parent_key = Some("folder:Missing".into());

        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::Duplicate { key: asset },
        );
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        let duplicated = controller
            .model
            .items
            .iter()
            .filter(|item| item.kind == ProjectExplorerItemKind::Blueprint)
            .collect::<Vec<_>>();
        assert_eq!(duplicated.len(), 2);
        assert!(
            duplicated
                .iter()
                .all(|item| item.parent_key.as_deref() == Some(ui.as_str()))
        );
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
