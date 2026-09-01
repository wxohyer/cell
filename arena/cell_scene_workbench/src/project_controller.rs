use eui::TreeViewState;
use eui_components::{ProjectExplorerAction, ProjectExplorerModel};
#[cfg(not(target_arch = "wasm32"))]
use eui_components::{
    ProjectExplorerCapabilities, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerState,
};

#[cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    DesktopProjectSession, DesktopProjectSessionRegistry, ProjectAccessMode, ProjectCommand,
    ProjectCommandStatus, ProjectEntryKind, ProjectEntryRef, ProjectEntryState,
    ProjectExplorerSnapshot, ProjectExternalChangeState, ProjectHistoryState, ProjectImportFile,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRequestId, SemanticValue};
#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{DesktopFsStorage, OperationContext, Storage, StorageScheme, VirtualPath};
#[cfg(not(target_arch = "wasm32"))]
use db::AssetKind;
#[cfg(not(target_arch = "wasm32"))]
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

pub struct ProjectController {
    model: ProjectExplorerModel,
    #[cfg(not(target_arch = "wasm32"))]
    session: Option<Arc<DesktopProjectSession>>,
    #[cfg(not(target_arch = "wasm32"))]
    view_state: Option<(DesktopFsStorage, VirtualPath)>,
    #[cfg(not(target_arch = "wasm32"))]
    semantic_ids: SystemIdGenerator,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectControllerOutcome {
    pub status: String,
    pub model_changed: bool,
    pub finish_rename: bool,
}

impl ProjectController {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Ok(path) = std::env::var("CELL_PROJECT_PATH") {
                let registry = DesktopProjectSessionRegistry::new();
                return match pollster::block_on(registry.open(path, ProjectAccessMode::Writable)) {
                    Ok(session) => {
                        if let Err(error) = session.register_domain_adapter(Arc::new(
                            scene_editor::SceneProjectAdapter::new(),
                        )) {
                            return Self {
                                model: ProjectExplorerModel {
                                    state: ProjectExplorerState::Error,
                                    message: error.to_string(),
                                    ..ProjectExplorerModel::default()
                                },
                                session: None,
                                view_state: None,
                                semantic_ids: SystemIdGenerator,
                            };
                        }
                        let model = model_from_session(&session);
                        Self {
                            model,
                            view_state: view_state_target(session.manifest().project_id),
                            session: Some(session),
                            semantic_ids: SystemIdGenerator,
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
                        semantic_ids: SystemIdGenerator,
                    },
                };
            }
            Self {
                model: ProjectExplorerModel::default(),
                session: None,
                view_state: None,
                semantic_ids: SystemIdGenerator,
            }
        }
        #[cfg(target_arch = "wasm32")]
        Self {
            model: ProjectExplorerModel::default(),
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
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
        None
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
    }

    pub fn scene_status(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some((session, asset)) = self.scene_asset() else {
                return "项目中没有 Scene 资源".into();
            };
            let Some(copy) = session.working_copy(asset) else {
                return "Scene 工作副本尚未创建".into();
            };
            scene_editor::SceneProjectAdapter::new()
                .decode(&copy.bytes)
                .map(|scene| {
                    let prefabs = scene
                        .entities
                        .values()
                        .filter(|entity| entity.prefab_source.is_some())
                        .count();
                    format!(
                        "Revision {} · {} 实体 · {} 组件 · {} Prefab 实例 · {}",
                        copy.revision,
                        scene.entities.len(),
                        scene.components.len(),
                        prefabs,
                        if copy.dirty { "未保存" } else { "已保存" }
                    )
                })
                .unwrap_or_else(|error| error.to_string())
        }
        #[cfg(target_arch = "wasm32")]
        "Web Scene 写会话尚未打开".into()
    }

    pub fn execute_scene_demo(&mut self, _command: &str) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.execute_scene_demo_desktop(_command)
        }
        #[cfg(target_arch = "wasm32")]
        outcome("Web Scene 写会话尚未打开")
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_scene_demo_desktop(&mut self, command: &str) -> ProjectControllerOutcome {
        let Some((session, asset)) = self.scene_asset() else {
            return outcome("项目中没有 Scene 资源");
        };
        let adapter = scene_editor::SceneProjectAdapter::new();
        let copy = session.working_copy(asset);
        let revision = copy.as_ref().map_or(0, |copy| copy.revision);
        let scene = match copy
            .as_ref()
            .map(|copy| adapter.decode(&copy.bytes))
            .transpose()
        {
            Ok(scene) => scene,
            Err(error) => return outcome(error.to_string()),
        };
        let (project_command, merge_key) = match command {
            "scene-create-entity" => (
                self.scene_semantic_command(
                    asset,
                    revision,
                    scene_editor::scene_root_ref(asset),
                    "scene.entity_create",
                    BTreeMap::from([(
                        semantic_name("scene.name"),
                        SemanticValue::Text("GameObject".into()),
                    )]),
                ),
                None,
            ),
            "scene-transform" => {
                let Some(entity) = scene.as_ref().and_then(|scene| scene.roots.last()).copied()
                else {
                    return outcome("请先创建 Scene 实体");
                };
                let x = scene
                    .as_ref()
                    .and_then(|scene| scene.transform(entity))
                    .map_or(1.0, |transform| transform.translation[0] + 1.0);
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.transform_set",
                        scene_transform_arguments(x),
                    ),
                    Some(format!("scene.transform:{entity}")),
                )
            }
            "scene-instantiate-prefab" => {
                let Some(prefab) = session
                    .current_catalog()
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Prefab)
                    .map(|asset| asset.id)
                else {
                    return outcome("项目中没有 Prefab 资源");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::scene_root_ref(asset),
                        "scene.prefab_instantiate",
                        BTreeMap::from([
                            (
                                semantic_name("scene.prefab"),
                                SemanticValue::Text(prefab.to_string()),
                            ),
                            (
                                semantic_name("scene.name"),
                                SemanticValue::Text("Prefab Instance".into()),
                            ),
                        ]),
                    ),
                    None,
                )
            }
            "scene-add-renderer" => {
                let Some(entity) = scene.as_ref().and_then(|scene| scene.roots.last()).copied()
                else {
                    return outcome("请先创建 Scene 实体");
                };
                let catalog = session.current_catalog();
                let model = catalog
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Model)
                    .map(|asset| asset.id);
                let material = catalog
                    .assets
                    .values()
                    .find(|asset| asset.kind == AssetKind::Material)
                    .map(|asset| asset.id);
                let (Some(model), Some(material)) = (model, material) else {
                    return outcome("项目中需要 Model 与 Material 资源");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.component_add",
                        BTreeMap::from([
                            (
                                semantic_name("scene.component_kind"),
                                SemanticValue::Text("skinned_mesh_renderer".into()),
                            ),
                            (
                                semantic_name("scene.model"),
                                SemanticValue::Text(model.to_string()),
                            ),
                            (
                                semantic_name("scene.materials"),
                                SemanticValue::List(vec![SemanticValue::Text(
                                    material.to_string(),
                                )]),
                            ),
                        ]),
                    ),
                    None,
                )
            }
            "scene-delete-entity" => {
                let Some(entity) = scene.as_ref().and_then(|scene| scene.roots.last()).copied()
                else {
                    return outcome("没有可删除的 Scene 实体");
                };
                (
                    self.scene_semantic_command(
                        asset,
                        revision,
                        scene_editor::entity_ref(asset, entity),
                        "scene.entity_delete",
                        BTreeMap::new(),
                    ),
                    None,
                )
            }
            "scene-save" => (
                ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "Save Scene".into(),
                },
                None,
            ),
            _ => return outcome(format!("未知 Scene 命令 {command}")),
        };
        self.execute_scene_project(project_command, command, merge_key)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scene_semantic_command(
        &mut self,
        asset: db::AssetId,
        revision: u64,
        target: cell_semantics::SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.semantic_ids.generate::<SemanticRequestId>(),
                target,
                operation: semantic_name(operation),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_scene_project(
        &mut self,
        command: ProjectCommand,
        label: &str,
        merge_key: Option<String>,
    ) -> ProjectControllerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("未打开可写项目");
        };
        let result = match session.execute_command_with_merge(command, label, merge_key) {
            Ok(result) => result,
            Err(error) => return outcome(error.to_string()),
        };
        if result.status == ProjectCommandStatus::Applied {
            self.refresh();
            ProjectControllerOutcome {
                status: format!("{label} · Revision {}", result.revision.value()),
                model_changed: true,
                ..ProjectControllerOutcome::default()
            }
        } else {
            outcome(
                result
                    .diagnostics
                    .first()
                    .map_or_else(|| format!("{label}失败"), |value| value.message.clone()),
            )
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn scene_asset(&self) -> Option<(Arc<DesktopProjectSession>, db::AssetId)> {
        let session = self.session.clone()?;
        let asset = session
            .current_catalog()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Scene)?
            .id;
        Some((session, asset))
    }

    pub fn handle(&mut self, action: ProjectExplorerAction) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        return self.handle_desktop(action);
        #[cfg(target_arch = "wasm32")]
        ProjectControllerOutcome {
            status: match action {
                ProjectExplorerAction::Select { key } => format!("已选择 {key}"),
                ProjectExplorerAction::OpenPreview { key } => format!("Preview {key}"),
                ProjectExplorerAction::OpenPinned { key } => format!("打开 {key}"),
                _ => "Web 项目写会话尚未打开".into(),
            },
            ..ProjectControllerOutcome::default()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_desktop(&mut self, action: ProjectExplorerAction) -> ProjectControllerOutcome {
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
            ProjectExplorerAction::OpenPreview { key } => outcome(format!("Preview {key}")),
            ProjectExplorerAction::OpenPinned { key } => outcome(format!("打开 {key}")),
            ProjectExplorerAction::ContextRequested { key } => outcome(format!("资源菜单 {key}")),
            ProjectExplorerAction::Expanded { key } => outcome(format!("展开 {key}")),
            ProjectExplorerAction::Collapsed { key } => outcome(format!("折叠 {key}")),
            ProjectExplorerAction::CollapseAll => outcome("已折叠全部目录"),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        finish_rename: bool,
    ) -> ProjectControllerOutcome {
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

    #[cfg(not(target_arch = "wasm32"))]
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

    #[cfg(not(target_arch = "wasm32"))]
    fn refresh(&mut self) {
        if let Some(session) = &self.session {
            self.model = model_from_session(session);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_external(&mut self) -> ProjectControllerOutcome {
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

    #[cfg(not(target_arch = "wasm32"))]
    fn entry(&self, key: &str) -> Option<ProjectEntryRef> {
        self.session.as_ref().and_then(|session| {
            session
                .current_explorer_snapshot()
                .entries
                .into_iter()
                .find(|entry| entry_key(&entry.key) == key)
                .map(|entry| entry.key)
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn entry_or_root(&self, key: &str) -> ProjectEntryRef {
        self.entry(key).unwrap_or_else(|| self.project_root())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn project_root(&self) -> ProjectEntryRef {
        ProjectEntryRef::Project {
            id: self
                .session
                .as_ref()
                .expect("project root requires a session")
                .manifest()
                .project_id,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Scene semantic name is valid")
}

#[cfg(not(target_arch = "wasm32"))]
fn scene_transform_arguments(x: f64) -> BTreeMap<SemanticName, SemanticValue> {
    BTreeMap::from([
        (
            semantic_name("scene.translation_x"),
            SemanticValue::Number(x),
        ),
        (
            semantic_name("scene.translation_y"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.translation_z"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_x"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_y"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_z"),
            SemanticValue::Number(0.0),
        ),
        (
            semantic_name("scene.rotation_w"),
            SemanticValue::Number(1.0),
        ),
        (semantic_name("scene.scale_x"), SemanticValue::Number(1.0)),
        (semantic_name("scene.scale_y"), SemanticValue::Number(1.0)),
        (semantic_name("scene.scale_z"), SemanticValue::Number(1.0)),
    ])
}

#[cfg(not(target_arch = "wasm32"))]
fn model_from_session(session: &DesktopProjectSession) -> ProjectExplorerModel {
    explorer_model(
        &session.current_explorer_snapshot(),
        session.history_state(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
fn entry_key(entry: &ProjectEntryRef) -> String {
    match entry {
        ProjectEntryRef::Project { id } => id.to_string(),
        ProjectEntryRef::Folder { path } => format!("folder:{}", path.as_str()),
        ProjectEntryRef::Asset { id } => id.to_string(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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

#[cfg(not(target_arch = "wasm32"))]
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
