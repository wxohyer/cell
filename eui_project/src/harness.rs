//! Desktop Explorer integration harness. Formal application scheduling remains in its controller.
#[cfg(not(target_arch = "wasm32"))]
use crate::{entry_key, explorer_model};
use cell_project::ProjectDomainAdapter;
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    DesktopProjectSession, DesktopProjectSessionRegistry, DesktopProjectStartup, ProjectAccessMode,
    ProjectCommand, ProjectCommandStatus, ProjectEntryRef, ProjectExternalChangeState,
    ProjectImportFile, ProjectSessionAdapterPort, ProjectSessionErrorCode,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{DesktopFsStorage, OperationContext, Storage, StorageScheme, VirtualPath};
#[cfg(not(target_arch = "wasm32"))]
use db::AssetKind;
use eui::TreeViewState;
#[cfg(not(target_arch = "wasm32"))]
use eui_components::ProjectExplorerState;
use eui_components::{ProjectExplorerAction, ProjectExplorerModel};
#[cfg(not(target_arch = "wasm32"))]
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub struct ProjectExplorerHarness {
    pub model: ProjectExplorerModel,
    #[cfg(not(target_arch = "wasm32"))]
    pub session: Option<Arc<DesktopProjectSession>>,
    #[cfg(not(target_arch = "wasm32"))]
    view_state: Option<(DesktopFsStorage, VirtualPath)>,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectExplorerOutcome {
    pub status: String,
    pub model_changed: bool,
    pub finish_rename: bool,
}

impl ProjectExplorerHarness {
    pub fn new(_app_key: &str, _adapters: Vec<Arc<dyn ProjectDomainAdapter>>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::from_startup(
                _app_key,
                _adapters,
                DesktopProjectStartup::from_environment(),
            )
        }
        #[cfg(target_arch = "wasm32")]
        Self {
            model: Default::default(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn from_startup(
        app_key: &str,
        adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
        startup: Result<DesktopProjectStartup, cell_project::DesktopProjectStartupError>,
    ) -> Self {
        let opened = match startup {
            Err(error) => Some(Err(error.to_string())),
            Ok(startup) => startup.path.map(|path| {
                pollster::block_on(
                    DesktopProjectSessionRegistry::new().open(path, startup.access_mode),
                )
                .map_err(|e| e.to_string())
                .and_then(|session| {
                    match session.registered_domain_names() {
                        Ok(_) => {}
                        Err(error)
                            if startup.access_mode == ProjectAccessMode::ReadOnly
                                && error.code() == ProjectSessionErrorCode::Unsupported =>
                        {
                            return Ok(session);
                        }
                        Err(error) => return Err(error.to_string()),
                    }
                    for adapter in adapters {
                        session
                            .register_domain_adapter(adapter)
                            .map_err(|e| e.to_string())?;
                    }
                    Ok(session)
                })
            }),
        };
        match opened {
            Some(Ok(session)) => Self::from_session(session, Some(app_key)),
            Some(Err(message)) => Self {
                model: ProjectExplorerModel {
                    state: ProjectExplorerState::Error,
                    message,
                    ..Default::default()
                },
                session: None,
                view_state: None,
            },
            None => Self {
                model: Default::default(),
                session: None,
                view_state: None,
            },
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_session(session: Arc<DesktopProjectSession>, app_key: Option<&str>) -> Self {
        Self {
            model: model_from_session(&session),
            view_state: app_key
                .and_then(|key| view_state_target(session.manifest().project_id, key)),
            session: Some(session),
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
            if state.format_generation != db::CELL_FORMAT_GENERATION
                || state.schema_id != "cell.explorer_view_state"
                || state.schema_version != 1
            {
                return None;
            }
            Some(TreeViewState {
                selected_key: state.selected_key,
                expanded_keys: state.expanded_keys,
            })
        }
        #[cfg(target_arch = "wasm32")]
        None
    }

    pub fn save_tree_state(&self, _state: &TreeViewState) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((storage, path)) = &self.view_state {
            let bytes = serde_json::to_vec(&StoredExplorerViewState {
                format_generation: db::CELL_FORMAT_GENERATION.into(),
                schema_id: "cell.explorer_view_state".into(),
                schema_version: 1,
                selected_key: _state.selected_key.clone(),
                expanded_keys: _state.expanded_keys.clone(),
            })
            .map_err(|e| e.to_string())?;
            storage
                .write_atomic(path, &bytes, &OperationContext::default())
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn handle(&mut self, action: ProjectExplorerAction) -> ProjectExplorerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        return self.handle_desktop(action);
        #[cfg(target_arch = "wasm32")]
        ProjectExplorerOutcome {
            status: match action {
                ProjectExplorerAction::Select { key } => format!("已选择 {key}"),
                ProjectExplorerAction::OpenPreview { key } => format!("Preview {key}"),
                ProjectExplorerAction::OpenPinned { key } => format!("打开 {key}"),
                _ => "Web 项目写会话尚未打开".into(),
            },
            ..ProjectExplorerOutcome::default()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn handle_desktop(&mut self, action: ProjectExplorerAction) -> ProjectExplorerOutcome {
        if self.session.is_none() {
            return outcome("未打开项目");
        }
        let destination = match &action {
            ProjectExplorerAction::CreateFolder { parent_key }
            | ProjectExplorerAction::CreateAsset { parent_key } => Some(parent_key),
            ProjectExplorerAction::DropEntries {
                destination_key, ..
            }
            | ProjectExplorerAction::ImportFiles {
                destination_key, ..
            } => Some(destination_key),
            _ => None,
        };
        if destination.is_some_and(|key| self.entry(key).is_none()) {
            return outcome("目标目录已变化，请刷新后重试");
        }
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
            ProjectExplorerAction::DropOnTarget { .. } => outcome("当前视图未接入资源放置"),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        finish_rename: bool,
    ) -> ProjectExplorerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("未打开可写项目");
        };
        let result = match session.execute_command(command, label) {
            Ok(result) => result,
            Err(error) => return outcome(error.to_string()),
        };
        if result.status == ProjectCommandStatus::Applied {
            self.refresh();
            ProjectExplorerOutcome {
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
            ProjectExplorerOutcome {
                status: message,
                model_changed: true,
                ..ProjectExplorerOutcome::default()
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn execute_drop(
        &mut self,
        keys: Vec<String>,
        destination_key: &str,
        copy: bool,
    ) -> ProjectExplorerOutcome {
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
    pub fn refresh(&mut self) {
        if let Some(session) = &self.session {
            self.model = model_from_session(session);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_external(&mut self) -> ProjectExplorerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        match session.poll_external_changes() {
            Ok(ProjectExternalChangeState::Unchanged) => {
                self.refresh();
                ProjectExplorerOutcome {
                    status: "已从 ProjectSession 刷新项目树".into(),
                    model_changed: true,
                    ..ProjectExplorerOutcome::default()
                }
            }
            Ok(ProjectExternalChangeState::ReloadAvailable { paths }) => {
                match session.reload_external_changes() {
                    Ok(()) => {
                        self.refresh();
                        ProjectExplorerOutcome {
                            status: format!("已重新加载 {} 个外部变化", paths.len()),
                            model_changed: true,
                            ..ProjectExplorerOutcome::default()
                        }
                    }
                    Err(error) => outcome(error.to_string()),
                }
            }
            Ok(ProjectExternalChangeState::Conflict { paths }) => {
                self.model.state = ProjectExplorerState::Conflict;
                self.model.message = format!("{} 个外部变化与本地历史冲突", paths.len());
                ProjectExplorerOutcome {
                    status: self.model.message.clone(),
                    model_changed: true,
                    ..ProjectExplorerOutcome::default()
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

pub fn outcome(status: impl Into<String>) -> ProjectExplorerOutcome {
    ProjectExplorerOutcome {
        status: status.into(),
        ..ProjectExplorerOutcome::default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn model_from_session(session: &DesktopProjectSession) -> ProjectExplorerModel {
    explorer_model(
        &session.current_explorer_snapshot(),
        session.history_state(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredExplorerViewState {
    format_generation: String,
    schema_id: String,
    schema_version: u32,
    selected_key: Option<String>,
    expanded_keys: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
fn view_state_target(
    project: db::ProjectId,
    app_key: &str,
) -> Option<(DesktopFsStorage, VirtualPath)> {
    let root = cell_project::DesktopProjectStoreProvider::default_user_state_root()?;
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::User, root)
        .build()
        .ok()?;
    let path = VirtualPath::new(
        StorageScheme::User,
        format!(
            "cell-baseline-1/explorer/{}/{}/explorer.json",
            project.as_raw(),
            app_key
        ),
    )
    .ok()?;
    Some((storage, path))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Shared.cell");
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user"));
        drop(
            pollster::block_on(provider.create_project(ProjectCreateRequest {
                name: "Shared".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            }))
            .unwrap(),
        );
        (temp, root)
    }
    #[test]
    fn explorer_state_current_codec_reopens_and_bad_headers_do_not_rewrite() {
        let temp = tempfile::tempdir().unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::User, temp.path())
            .build()
            .unwrap();
        let path = VirtualPath::new(
            StorageScheme::User,
            "cell-baseline-1/explorer/test/explorer.json",
        )
        .unwrap();
        let mut harness = ProjectExplorerHarness::from_startup(
            "codec-test",
            vec![],
            DesktopProjectStartup::parse(None, None),
        );
        harness.view_state = Some((storage, path.clone()));
        let state = TreeViewState {
            selected_key: Some("project/test".into()),
            expanded_keys: vec!["folder/test".into()],
        };
        harness.save_tree_state(&state).unwrap();
        let restored = harness.restored_tree_state().unwrap();
        assert_eq!(restored.selected_key, state.selected_key);
        assert_eq!(restored.expanded_keys, state.expanded_keys);
        let (storage, path) = harness.view_state.as_ref().unwrap();
        let original: serde_json::Value =
            serde_json::from_slice(&storage.read(path, &OperationContext::default()).unwrap())
                .unwrap();
        for field in ["format_generation", "schema_id", "schema_version"] {
            let mut missing = original.clone();
            missing.as_object_mut().unwrap().remove(field);
            let bytes = serde_json::to_vec(&missing).unwrap();
            storage
                .write_atomic(path, &bytes, &OperationContext::default())
                .unwrap();
            assert!(harness.restored_tree_state().is_none());
            assert_eq!(
                storage.read(path, &OperationContext::default()).unwrap(),
                bytes
            );
        }
        for (field, value) in [
            ("format_generation", serde_json::json!("old")),
            ("schema_id", serde_json::json!("cell.input_config")),
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut bad = original.clone();
            bad[field] = value;
            let bytes = serde_json::to_vec(&bad).unwrap();
            storage
                .write_atomic(path, &bytes, &OperationContext::default())
                .unwrap();
            assert!(harness.restored_tree_state().is_none());
            assert_eq!(
                storage.read(path, &OperationContext::default()).unwrap(),
                bytes
            );
        }
        harness.save_tree_state(&state).unwrap();
        let (storage, path) = harness.view_state.take().unwrap();
        drop(storage);
        harness.view_state = Some((
            DesktopFsStorage::builder()
                .mount(StorageScheme::User, temp.path())
                .build()
                .unwrap(),
            path,
        ));
        assert_eq!(
            harness.restored_tree_state().unwrap().selected_key,
            state.selected_key
        );
    }

    #[test]
    fn startup_read_only_opens_alongside_writer_and_rejects_mutation() {
        let (_temp, root) = fixture();
        let _writer = pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        let startup = DesktopProjectStartup::parse(
            Some(root.as_os_str()),
            Some(std::ffi::OsStr::new("read-only")),
        );
        let mut reader = ProjectExplorerHarness::from_startup("startup-test", vec![], startup);
        let session = reader.session.as_ref().unwrap();
        assert_eq!(session.access_mode(), ProjectAccessMode::ReadOnly);
        let before = session.current_explorer_snapshot();
        let root_key = entry_key(&ProjectEntryRef::Project {
            id: session.manifest().project_id,
        });
        let result = reader.handle(ProjectExplorerAction::CreateFolder {
            parent_key: root_key,
        });
        assert!(!result.model_changed);
        assert_eq!(
            reader.session.as_ref().unwrap().current_explorer_snapshot(),
            before
        );
    }

    #[test]
    fn startup_invalid_access_reports_error_without_opening_project() {
        let (_temp, root) = fixture();
        let startup = DesktopProjectStartup::parse(
            Some(root.as_os_str()),
            Some(std::ffi::OsStr::new("readonly")),
        );
        let harness = ProjectExplorerHarness::from_startup("startup-test", vec![], startup);
        assert!(harness.session.is_none());
        assert_eq!(harness.model.state, ProjectExplorerState::Error);
        assert!(harness.model.message.contains("CELL_PROJECT_ACCESS"));
    }

    #[test]
    fn stale_destination_does_not_fall_back_to_project_root() {
        let (_temp, root) = fixture();
        let session = Arc::new(
            pollster::block_on(DesktopProjectSession::open(
                root,
                ProjectAccessMode::Writable,
            ))
            .unwrap(),
        );
        let before = session.current_explorer_snapshot();
        let mut harness = ProjectExplorerHarness::from_session(session.clone(), None);
        let result = harness.handle(ProjectExplorerAction::CreateFolder {
            parent_key: "folder:deleted".into(),
        });
        assert!(!result.model_changed);
        assert!(result.status.contains("目标目录已变化"));
        assert_eq!(session.current_explorer_snapshot(), before);
        let root = entry_key(&ProjectEntryRef::Project {
            id: session.manifest().project_id,
        });
        assert!(
            harness
                .handle(ProjectExplorerAction::CreateFolder { parent_key: root })
                .model_changed
        );
        assert!(harness.handle(ProjectExplorerAction::Undo).model_changed);
        assert_eq!(session.current_explorer_snapshot().entries, before.entries);
    }
    #[test]
    fn readonly_projection_disables_mutation_and_keeps_asset_browsing() {
        let (_temp, root) = fixture();
        let session = Arc::new(
            pollster::block_on(DesktopProjectSession::open(
                root,
                ProjectAccessMode::ReadOnly,
            ))
            .unwrap(),
        );
        let harness = ProjectExplorerHarness::from_session(session, None);
        assert!(!harness.model.items.is_empty());
        for item in harness.model.items {
            assert!(!item.capabilities.create);
            assert!(!item.capabilities.rename);
            assert!(!item.capabilities.delete);
            assert!(!item.capabilities.duplicate);
            assert!(item.capabilities.select);
        }
    }
}
