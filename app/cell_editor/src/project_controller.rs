use eui::TreeViewState;
use eui_components::{
    ProjectExplorerAction, ProjectExplorerCapabilities, ProjectExplorerItem,
    ProjectExplorerItemKind, ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

#[cfg(not(target_arch = "wasm32"))]
use cell_id::{CellId, IdGenerator, IdGeneratorExt, SystemIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    DesktopProjectSession, DesktopProjectSessionRegistry, ProjectExternalChangeState,
};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectEntryKind, ProjectEntryRef,
    ProjectEntryState, ProjectExplorerSnapshot, ProjectHistoryState, ProjectImportFile,
};
#[cfg(target_arch = "wasm32")]
use cell_storage::{AsyncStorage, WebStorage};
#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{DesktopFsStorage, Storage};
use cell_storage::{OperationContext, StorageScheme, VirtualPath};
use db::AssetKind;
#[cfg(not(target_arch = "wasm32"))]
use db::{ProjectManifest, ProjectWorkspace, ResourceRepository};
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::Arc,
};

#[cfg(target_arch = "wasm32")]
use cell_project::ProjectCommandResult;
#[cfg(target_arch = "wasm32")]
use cell_project::{WebProjectRecord, WebProjectSession, WebProjectSessionRegistry};

use crate::command::ProjectSelection;
use crate::editor_registry::{EditorKind, EditorRegistry};

pub struct ProjectController {
    model: ProjectExplorerModel,
    #[cfg(not(target_arch = "wasm32"))]
    session: Option<Arc<DesktopProjectSession>>,
    #[cfg(not(target_arch = "wasm32"))]
    view_state: Option<(DesktopFsStorage, VirtualPath)>,
    #[cfg(not(target_arch = "wasm32"))]
    registry: DesktopProjectSessionRegistry,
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

#[cfg(not(target_arch = "wasm32"))]
struct ProjectCreationIds {
    project: Option<CellId>,
    system: SystemIdGenerator,
}

#[cfg(not(target_arch = "wasm32"))]
impl ProjectCreationIds {
    fn new(project: CellId) -> Self {
        Self {
            project: Some(project),
            system: SystemIdGenerator,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl IdGenerator for ProjectCreationIds {
    fn next_raw(&mut self) -> CellId {
        self.project
            .take()
            .unwrap_or_else(|| self.system.next_raw())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectControllerOutcome {
    pub status: String,
    pub model_changed: bool,
    pub finish_rename: bool,
    pub project_list_changed: bool,
}

#[cfg(target_arch = "wasm32")]
struct WebProjectRuntime {
    registry: Option<Rc<WebProjectSessionRegistry>>,
    session: Option<Rc<WebProjectSession>>,
    projects: Vec<WebProjectRecord>,
    events: Rc<RefCell<VecDeque<WebProjectEvent>>>,
    pending: Rc<Cell<bool>>,
    restored_tree_state: Option<TreeViewState>,
}

#[cfg(target_arch = "wasm32")]
enum WebProjectEvent {
    RegistryReady {
        registry: Rc<WebProjectSessionRegistry>,
        projects: Vec<WebProjectRecord>,
    },
    ProjectOpened {
        session: Rc<WebProjectSession>,
        projects: Vec<WebProjectRecord>,
        label: String,
        tree_state: Option<TreeViewState>,
    },
    CommandCompleted {
        result: ProjectCommandResult,
        label: String,
        finish_rename: bool,
    },
    Failed(String),
}

impl ProjectController {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let registry = DesktopProjectSessionRegistry::new();
            if let Ok(path) = std::env::var("CELL_PROJECT_PATH") {
                return match pollster::block_on(registry.open(path, ProjectAccessMode::Writable)) {
                    Ok(session) => {
                        let adapters = [
                            session.register_domain_adapter(Arc::new(
                                editor::BlueprintProjectAdapter::new(),
                            )),
                            session.register_domain_adapter(Arc::new(
                                ui_editor::UiProjectAdapter::new(),
                            )),
                            session.register_domain_adapter(Arc::new(
                                scene_editor::SceneProjectAdapter::new(),
                            )),
                        ];
                        if let Some(error) = adapters.into_iter().find_map(Result::err) {
                            return Self {
                                model: ProjectExplorerModel {
                                    state: ProjectExplorerState::Error,
                                    message: error.to_string(),
                                    ..ProjectExplorerModel::default()
                                },
                                session: None,
                                view_state: None,
                                registry,
                                editor_registry: EditorRegistry::new(),
                                active_editor: EditorKind::Scene,
                                clipboard: None,
                            };
                        }
                        let model = model_from_session(&session);
                        Self {
                            model,
                            view_state: view_state_target(session.manifest().project_id),
                            session: Some(session),
                            registry,
                            editor_registry: EditorRegistry::new(),
                            active_editor: EditorKind::Scene,
                            clipboard: None,
                        }
                    }
                    Err(error) => Self {
                        model: ProjectExplorerModel {
                            state: ProjectExplorerState::Error,
                            message: error.to_string(),
                            ..ProjectExplorerModel::default()
                        },
                        session: None,
                        view_state: None,
                        registry,
                        editor_registry: EditorRegistry::new(),
                        active_editor: EditorKind::Scene,
                        clipboard: None,
                    },
                };
            }
            Self {
                model: ProjectExplorerModel::default(),
                session: None,
                view_state: None,
                registry,
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                clipboard: None,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut controller = Self {
                model: ProjectExplorerModel::default(),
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
        #[cfg(not(target_arch = "wasm32"))]
        return self.session.is_some();
        #[cfg(target_arch = "wasm32")]
        self.web.session.is_some()
    }

    pub fn can_select_project(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return true;
        #[cfg(target_arch = "wasm32")]
        return self.web.registry.is_none() || !self.web.pending.get();
    }

    pub fn can_open_project(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return true;
        #[cfg(target_arch = "wasm32")]
        return self.can_select_project() && !self.web.projects.is_empty();
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn project_service_ready(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return true;
        #[cfg(target_arch = "wasm32")]
        return self.web.registry.is_some();
    }

    pub fn has_pending_operation(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return false;
        #[cfg(target_arch = "wasm32")]
        return self.web.pending.get();
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web_projects(&self) -> &[WebProjectRecord] {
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
                .unwrap_or("Untitled");
            let mut ids = SystemIdGenerator;
            let project = ids.generate();
            let workspace =
                match ProjectWorkspace::create(&root, ProjectManifest::new(project, name)) {
                    Ok(workspace) => workspace,
                    Err(error) => return outcome(format!("创建项目失败：{error}")),
                };
            let storage = match DesktopFsStorage::builder()
                .mount(
                    StorageScheme::Project,
                    workspace.layout().resource_storage_root(),
                )
                .build()
            {
                Ok(storage) => storage,
                Err(error) => return outcome(format!("创建项目存储失败：{error}")),
            };
            if let Err(error) = pollster::block_on(ResourceRepository::create(
                storage,
                ProjectCreationIds::new(project.into_raw()),
                name,
            )) {
                return outcome(format!("创建项目资源目录失败：{error}"));
            }
            self.open_project_path(&root, "创建项目")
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
        if let (Some(session), Ok(requested)) = (&self.session, path.canonicalize())
            && session.root() == requested
        {
            let name = session.manifest().name.clone();
            self.refresh();
            return ProjectControllerOutcome {
                status: format!("{label} · {name}（已打开）"),
                model_changed: true,
                ..ProjectControllerOutcome::default()
            };
        }
        let session =
            match pollster::block_on(self.registry.open(path, ProjectAccessMode::Writable)) {
                Ok(session) => session,
                Err(error) => return outcome(format!("{label}失败：{error}")),
            };
        for result in [
            session.register_domain_adapter(Arc::new(editor::BlueprintProjectAdapter::new())),
            session.register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new())),
            session.register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new())),
        ] {
            if let Err(error) = result {
                return outcome(format!("{label}失败：{error}"));
            }
        }
        self.model = model_from_session(&session);
        self.view_state = view_state_target(session.manifest().project_id);
        self.session = Some(session.clone());
        self.clipboard = None;
        ProjectControllerOutcome {
            status: format!("{label} · {}", session.manifest().name),
            model_changed: true,
            ..ProjectControllerOutcome::default()
        }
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

    pub fn restored_tree_state(&self) -> Option<TreeViewState> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (storage, path) = self.view_state.as_ref()?;
            let bytes = storage.read(path, &OperationContext::default()).ok()?;
            let state = serde_json::from_slice::<StoredExplorerViewState>(&bytes).ok()?;
            Some(TreeViewState {
                selected_key: state.selected_key,
                expanded_keys: state.expanded_keys,
            })
        }
        #[cfg(target_arch = "wasm32")]
        self.web.restored_tree_state.clone()
    }

    pub fn save_tree_state(&self, _state: &TreeViewState) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((storage, path)) = &self.view_state
            && let Ok(bytes) = serde_json::to_vec(&StoredExplorerViewState {
                selected_key: _state.selected_key.clone(),
                expanded_keys: _state.expanded_keys.clone(),
            })
        {
            let _ = storage.write_atomic(path, &bytes, &OperationContext::default());
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(session) = &self.web.session {
            let project = session.manifest().project_id;
            let state = _state.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let _ = save_web_tree_state(project, &state).await;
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
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(session) = self.session.clone() else {
                return outcome("未打开可写项目");
            };
            let result = match session.execute_command(command, label) {
                Ok(result) => result,
                Err(error) => return outcome(error.to_string()),
            };
            if result.status == ProjectCommandStatus::Applied {
                self.refresh();
                ProjectControllerOutcome {
                    status: format!("{label} · Revision {}", result.revision.value()),
                    model_changed: true,
                    finish_rename,
                    project_list_changed: false,
                }
            } else {
                let message = result
                    .diagnostics
                    .first()
                    .map_or_else(|| format!("{label}失败"), |value| value.message.clone());
                self.model.state = ProjectExplorerState::Conflict;
                self.model.message = message.clone();
                ProjectControllerOutcome {
                    status: message,
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(session) = self.web.session.clone() else {
                return outcome("未打开可写项目");
            };
            if self.web.pending.replace(true) {
                return outcome("项目操作正在进行，请稍候");
            }
            let events = Rc::clone(&self.web.events);
            let label = label.to_owned();
            let pending_label = label.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let event = match session.execute_command(command, label.clone()).await {
                    Ok(result) => WebProjectEvent::CommandCompleted {
                        result,
                        label,
                        finish_rename,
                    },
                    Err(error) => WebProjectEvent::Failed(error.to_string()),
                };
                events.borrow_mut().push_back(event);
            });
            outcome(format!("{pending_label}…"))
        }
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
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(session) = &self.session {
            self.model = model_from_session(session);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(session) = &self.web.session {
            match model_from_web_session(session) {
                Ok(model) => self.model = model,
                Err(error) => {
                    self.model.state = ProjectExplorerState::Error;
                    self.model.message = error;
                }
            }
        }
    }

    fn refresh_external(&mut self) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(session) = self.session.clone() else {
                return outcome("未打开项目");
            };
            match session.poll_external_changes() {
                Ok(ProjectExternalChangeState::Unchanged) => {
                    self.refresh();
                    ProjectControllerOutcome {
                        status: "已从 ProjectSession 刷新项目树".into(),
                        model_changed: true,
                        ..ProjectControllerOutcome::default()
                    }
                }
                Ok(ProjectExternalChangeState::ReloadAvailable { paths }) => {
                    match session.reload_external_changes() {
                        Ok(()) => {
                            self.refresh();
                            ProjectControllerOutcome {
                                status: format!("已重新加载 {} 个外部变化", paths.len()),
                                model_changed: true,
                                ..ProjectControllerOutcome::default()
                            }
                        }
                        Err(error) => outcome(error.to_string()),
                    }
                }
                Ok(ProjectExternalChangeState::Conflict { paths }) => {
                    self.model.state = ProjectExplorerState::Conflict;
                    self.model.message = format!("{} 个外部变化与本地历史冲突", paths.len());
                    ProjectControllerOutcome {
                        status: self.model.message.clone(),
                        model_changed: true,
                        ..ProjectControllerOutcome::default()
                    }
                }
                Err(error) => outcome(error.to_string()),
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.refresh();
            ProjectControllerOutcome {
                status: "已从 Web ProjectSession 刷新项目树".into(),
                model_changed: true,
                ..ProjectControllerOutcome::default()
            }
        }
    }

    fn entry(&self, key: &str) -> Option<ProjectEntryRef> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.session.as_ref().and_then(|session| {
                session
                    .current_explorer_snapshot()
                    .entries
                    .into_iter()
                    .find(|entry| entry_key(&entry.key) == key)
                    .map(|entry| entry.key)
            })
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.web
                .session
                .as_ref()
                .and_then(|session| session.entry(key).ok().flatten())
        }
    }

    fn entry_or_root(&self, key: &str) -> ProjectEntryRef {
        self.entry(key).unwrap_or_else(|| self.project_root())
    }

    fn project_root(&self) -> ProjectEntryRef {
        #[cfg(not(target_arch = "wasm32"))]
        let id = self
            .session
            .as_ref()
            .expect("project root requires a session")
            .manifest()
            .project_id;
        #[cfg(target_arch = "wasm32")]
        let id = self
            .web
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
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.session
                .as_ref()
                .map(|session| session.current_catalog())
                .ok_or_else(|| "未打开项目".to_owned())
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.web
                .session
                .as_ref()
                .ok_or_else(|| "未打开项目".to_owned())?
                .current_catalog()
                .map_err(|error| error.to_string())
        }
    }

    pub fn poll_async(&mut self) -> Option<ProjectControllerOutcome> {
        #[cfg(not(target_arch = "wasm32"))]
        return None;
        #[cfg(target_arch = "wasm32")]
        {
            let event = self.web.events.borrow_mut().pop_front()?;
            self.web.pending.set(false);
            Some(match event {
                WebProjectEvent::RegistryReady { registry, projects } => {
                    self.web.registry = Some(registry);
                    self.web.projects = projects;
                    ProjectControllerOutcome {
                        status: "Web 项目服务已就绪".into(),
                        project_list_changed: true,
                        ..ProjectControllerOutcome::default()
                    }
                }
                WebProjectEvent::ProjectOpened {
                    session,
                    projects,
                    label,
                    tree_state,
                } => {
                    self.web.session = Some(session);
                    self.web.projects = projects;
                    self.web.restored_tree_state = tree_state;
                    self.clipboard = None;
                    self.refresh();
                    ProjectControllerOutcome {
                        status: label,
                        model_changed: true,
                        project_list_changed: true,
                        ..ProjectControllerOutcome::default()
                    }
                }
                WebProjectEvent::CommandCompleted {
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
                        let message = result
                            .diagnostics
                            .first()
                            .map_or_else(|| format!("{label}失败"), |value| value.message.clone());
                        self.model.state = ProjectExplorerState::Conflict;
                        self.model.message = message.clone();
                        ProjectControllerOutcome {
                            status: message,
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                }
                WebProjectEvent::Failed(message) => {
                    self.model.state = if self.web.session.is_some() {
                        ProjectExplorerState::Conflict
                    } else {
                        ProjectExplorerState::Error
                    };
                    self.model.message = message.clone();
                    ProjectControllerOutcome {
                        status: message,
                        model_changed: true,
                        ..ProjectControllerOutcome::default()
                    }
                }
            })
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start_web_registry(&mut self) {
        self.web.pending.set(true);
        let events = Rc::clone(&self.web.events);
        wasm_bindgen_futures::spawn_local(async move {
            let event = match WebProjectSessionRegistry::open().await {
                Ok(registry) => {
                    let registry = Rc::new(registry);
                    match registry.projects().await {
                        Ok(projects) => WebProjectEvent::RegistryReady { registry, projects },
                        Err(error) => WebProjectEvent::Failed(error.to_string()),
                    }
                }
                Err(error) => WebProjectEvent::Failed(error.to_string()),
            };
            events.borrow_mut().push_back(event);
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_create(&mut self, name: String) -> ProjectControllerOutcome {
        let Some(registry) = self.web.registry.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        if self.web.pending.replace(true) {
            return outcome("项目操作正在进行，请稍候");
        }
        let pending_status = format!("正在创建 Web 项目“{}”…", name.trim());
        let events = Rc::clone(&self.web.events);
        wasm_bindgen_futures::spawn_local(async move {
            let event = match registry.create_project(&name).await {
                Ok(session) => match register_web_adapters(&session) {
                    Ok(()) => match registry.projects().await {
                        Ok(projects) => WebProjectEvent::ProjectOpened {
                            label: format!("创建项目 · {}", session.manifest().name),
                            tree_state: None,
                            session,
                            projects,
                        },
                        Err(error) => WebProjectEvent::Failed(error.to_string()),
                    },
                    Err(error) => WebProjectEvent::Failed(error),
                },
                Err(error) => WebProjectEvent::Failed(error.to_string()),
            };
            events.borrow_mut().push_back(event);
        });
        outcome(pending_status)
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_open(&mut self, project: db::ProjectId) -> ProjectControllerOutcome {
        let Some(registry) = self.web.registry.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        if self.web.pending.replace(true) {
            return outcome("项目操作正在进行，请稍候");
        }
        let events = Rc::clone(&self.web.events);
        wasm_bindgen_futures::spawn_local(async move {
            let event = match registry
                .open_project(project, ProjectAccessMode::Writable)
                .await
            {
                Ok(session) => match register_web_adapters(&session) {
                    Ok(()) => match registry.projects().await {
                        Ok(projects) => {
                            let tree_state = load_web_tree_state(project).await.ok().flatten();
                            WebProjectEvent::ProjectOpened {
                                label: format!("打开项目 · {}", session.manifest().name),
                                session,
                                projects,
                                tree_state,
                            }
                        }
                        Err(error) => WebProjectEvent::Failed(error.to_string()),
                    },
                    Err(error) => WebProjectEvent::Failed(error),
                },
                Err(error) => WebProjectEvent::Failed(error.to_string()),
            };
            events.borrow_mut().push_back(event);
        });
        outcome("正在打开 Web 项目…")
    }
}

#[cfg(target_arch = "wasm32")]
impl WebProjectRuntime {
    fn new() -> Self {
        Self {
            registry: None,
            session: None,
            projects: Vec::new(),
            events: Rc::new(RefCell::new(VecDeque::new())),
            pending: Rc::new(Cell::new(false)),
            restored_tree_state: None,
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

#[cfg(target_arch = "wasm32")]
fn register_web_adapters(session: &WebProjectSession) -> Result<(), String> {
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

#[cfg(not(target_arch = "wasm32"))]
fn model_from_session(session: &DesktopProjectSession) -> ProjectExplorerModel {
    explorer_model(
        &session.current_explorer_snapshot(),
        session.history_state(),
    )
}

#[cfg(target_arch = "wasm32")]
fn model_from_web_session(session: &WebProjectSession) -> Result<ProjectExplorerModel, String> {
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
struct StoredExplorerViewState {
    selected_key: Option<String>,
    expanded_keys: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
fn view_state_target(project: db::ProjectId) -> Option<(DesktopFsStorage, VirtualPath)> {
    let root = user_data_root()?;
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::User, root)
        .build()
        .ok()?;
    let path = VirtualPath::new(
        StorageScheme::User,
        format!(
            "projects/{}/{}/explorer.json",
            project.as_raw(),
            env!("CARGO_PKG_NAME")
        ),
    )
    .ok()?;
    Some((storage, path))
}

#[cfg(target_arch = "wasm32")]
async fn load_web_tree_state(project: db::ProjectId) -> Result<Option<TreeViewState>, String> {
    let storage = WebStorage::open("cell-editor-user-state-v1")
        .await
        .map_err(|error| error.to_string())?;
    let path = web_view_state_path(project)?;
    let bytes = match storage
        .read_async(&path, &OperationContext::default())
        .await
    {
        Ok(bytes) => bytes,
        Err(cell_storage::StorageError::NotFound(_)) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let state = serde_json::from_slice::<StoredExplorerViewState>(&bytes)
        .map_err(|error| error.to_string())?;
    Ok(Some(TreeViewState {
        selected_key: state.selected_key,
        expanded_keys: state.expanded_keys,
    }))
}

#[cfg(target_arch = "wasm32")]
async fn save_web_tree_state(project: db::ProjectId, state: &TreeViewState) -> Result<(), String> {
    let storage = WebStorage::open("cell-editor-user-state-v1")
        .await
        .map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(&StoredExplorerViewState {
        selected_key: state.selected_key.clone(),
        expanded_keys: state.expanded_keys.clone(),
    })
    .map_err(|error| error.to_string())?;
    storage
        .write_atomic_async(
            &web_view_state_path(project)?,
            &bytes,
            &OperationContext::default(),
        )
        .await
        .map_err(|error| error.to_string())
}

#[cfg(target_arch = "wasm32")]
fn web_view_state_path(project: db::ProjectId) -> Result<VirtualPath, String> {
    VirtualPath::new(
        StorageScheme::User,
        format!("projects/{project}/cell_editor/explorer.json"),
    )
    .map_err(|error| error.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn user_data_root() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("CELL_USER_DATA_PATH") {
        return Some(path.into());
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .map(|path| path.join("Library/Application Support/Cell"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(std::path::PathBuf::from)
            .map(|path| path.join("Cell"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(std::path::PathBuf::from)
                    .map(|path| path.join(".local/share"))
            })
            .map(|path| path.join("Cell"))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{DesktopFsStorage, StorageScheme};
    use db::{ProjectManifest, ProjectWorkspace, ResourceRepository};

    use super::*;

    #[test]
    fn unified_controller_registers_three_domains_on_one_session() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Unified.cell");
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Unified")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        pollster::block_on(ResourceRepository::create(
            storage,
            SequenceIdGenerator::default(),
            "Unified",
        ))
        .unwrap();
        let session = Arc::new(
            pollster::block_on(DesktopProjectSession::open(
                &root,
                ProjectAccessMode::Writable,
            ))
            .unwrap(),
        );
        session
            .register_domain_adapter(Arc::new(editor::BlueprintProjectAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
            .unwrap();
        assert_eq!(session.registered_domain_adapter_count(), 3);

        let mut controller = ProjectController {
            model: model_from_session(&session),
            session: Some(session),
            view_state: None,
            registry: DesktopProjectSessionRegistry::new(),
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
            assert!(
                controller
                    .create_asset(Some(&root_key), template)
                    .model_changed
            );
        }
        let catalog = controller.session.as_ref().unwrap().current_catalog();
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
        assert!(controller.paste_entries(Some(&root_key)).model_changed);
        let save = controller.save_project();
        assert!(save.status.contains("保存项目"), "{}", save.status);
    }
}
