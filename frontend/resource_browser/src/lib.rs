//! 资源浏览器的动作路由；ProjectSession 始终由 Host 唯一持有。
//! 本包不另建控件树、作者副本、事务日志或存储后端。
use cell_project::{ProjectCommand, ProjectEntryRef, ProjectEntrySnapshot, ProjectImportFile};
use db::AssetKind;
use eui_components::{ProjectBrowserEntryRef, ProjectExplorerAction};
use eui_project::entry_key;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrowserCompletion {
    #[default]
    None,
    FinishRename,
}

/// 浏览器与 Host 的窄协作端口；资源解析、授权及命令执行由宿主接入统一会话。
pub trait BrowserProjectPort {
    type Outcome;
    fn resolve_destination(
        &self,
        entry: Option<&ProjectBrowserEntryRef>,
    ) -> Result<ProjectEntryRef, Self::Outcome>;
    fn resolve_entry(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntryRef, Self::Outcome>;
    fn resolve_entry_snapshot(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntrySnapshot, Self::Outcome>;
    fn unique_child_name(&self, parent_key: &str, stem: &str, extension: &str) -> String;
    fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        completion: BrowserCompletion,
    ) -> Self::Outcome;
    fn execute_drop(
        &mut self,
        source_id: &str,
        keys: Vec<String>,
        destination_key: String,
        copy: bool,
    ) -> Self::Outcome;
    fn refresh_external(&mut self) -> Self::Outcome;
    fn select_asset(&mut self, entry: &ProjectBrowserEntryRef) -> Self::Outcome;
    fn open_asset(&mut self, entry: &ProjectBrowserEntryRef, pinned: bool) -> Self::Outcome;
    fn status(&self, message: String) -> Self::Outcome;
    fn stale_source(&self, source_id: &str) -> Self::Outcome;
    fn stale_destination(&self) -> Self::Outcome;
}
fn browser_entry(source_id: &str, entry_key: impl Into<String>) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: source_id.into(),
        entry_key: entry_key.into(),
    }
}

/// 仅收集浏览器可见或邻近可见的资源兴趣。
/// 支持的种类与优先级由资源所有者按有界缩略图队列决定。
pub fn visible_asset_interest(browser: &eui_components::ProjectBrowser) -> Vec<db::AssetId> {
    browser
        .visible_asset_entries()
        .into_iter()
        .filter(|entry| entry.source_id == "project")
        .filter_map(|entry| entry.entry_key.parse::<db::AssetId>().ok())
        .collect()
}

/// 纯领域意图路由。所有持久修改均转换为 ProjectCommand 交回外壳的统一会话路径，
/// 浏览器本身不直接写存储。
pub fn dispatch<P: BrowserProjectPort>(
    port: &mut P,
    source_id: &str,
    action: ProjectExplorerAction,
) -> P::Outcome {
    if source_id != "project" {
        return port.stale_source(source_id);
    }
    match action {
        ProjectExplorerAction::CreateFolder { parent_key } => {
            let parent = match port.resolve_destination(Some(&browser_entry(source_id, parent_key)))
            {
                Ok(value) => value,
                Err(error) => return error,
            };
            let name = port.unique_child_name(&entry_key(&parent), "New Folder", "");
            port.execute(
                ProjectCommand::CreateFolder { parent, name },
                "新建文件夹",
                BrowserCompletion::None,
            )
        }
        ProjectExplorerAction::CreateAsset { parent_key } => {
            let parent = match port.resolve_destination(Some(&browser_entry(source_id, parent_key)))
            {
                Ok(value) => value,
                Err(error) => return error,
            };
            let name = port.unique_child_name(&entry_key(&parent), "New Document", ".document");
            port.execute(
                ProjectCommand::CreateAsset {
                    parent,
                    name,
                    kind: AssetKind::Document,
                },
                "新建资源",
                BrowserCompletion::None,
            )
        }
        ProjectExplorerAction::CommitRename { key, name } => {
            let target = match port.resolve_entry(&browser_entry(source_id, key)) {
                Ok(value) => value,
                Err(error) => return error,
            };
            port.execute(
                ProjectCommand::RenameEntry { target, name },
                "重命名资源",
                BrowserCompletion::FinishRename,
            )
        }
        ProjectExplorerAction::Duplicate { key } => {
            let entry = browser_entry(source_id, key);
            let snapshot = match port.resolve_entry_snapshot(&entry) {
                Ok(value) => value,
                Err(error) => return error,
            };
            let ProjectEntryRef::Asset { id } = snapshot.key else {
                return port.status("只能复制资源".into());
            };
            let Some(parent) = snapshot.parent else {
                return port.stale_destination();
            };
            let destination = match port
                .resolve_destination(Some(&browser_entry(source_id, entry_key(&parent))))
            {
                Ok(value) => value,
                Err(error) => return error,
            };
            port.execute(
                ProjectCommand::DuplicateAssets {
                    assets: vec![id],
                    destination,
                },
                "复制资源",
                BrowserCompletion::None,
            )
        }
        ProjectExplorerAction::DeleteImpactRequested { key } => {
            port.status(format!("{key} 将移入可撤销回收区；再次点击删除确认"))
        }
        ProjectExplorerAction::DeleteConfirmed { key } => {
            let target = match port.resolve_entry(&browser_entry(source_id, key)) {
                Ok(value) => value,
                Err(error) => return error,
            };
            port.execute(
                ProjectCommand::DeleteEntries {
                    targets: vec![target],
                },
                "删除资源",
                BrowserCompletion::None,
            )
        }
        ProjectExplorerAction::DropEntries {
            keys,
            destination_key,
            copy,
        } => port.execute_drop(source_id, keys, destination_key, copy),
        ProjectExplorerAction::ImportFiles {
            destination_key,
            files,
        } => {
            let destination =
                match port.resolve_destination(Some(&browser_entry(source_id, destination_key))) {
                    Ok(value) => value,
                    Err(error) => return error,
                };
            port.execute(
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
                BrowserCompletion::None,
            )
        }
        ProjectExplorerAction::Undo => {
            port.execute(ProjectCommand::Undo, "撤销", BrowserCompletion::None)
        }
        ProjectExplorerAction::Redo => {
            port.execute(ProjectCommand::Redo, "重做", BrowserCompletion::None)
        }
        ProjectExplorerAction::Refresh => port.refresh_external(),
        ProjectExplorerAction::BeginRename { key } => port.status(format!("正在重命名 {key}")),
        ProjectExplorerAction::Select { key } => port.select_asset(&browser_entry(source_id, key)),
        ProjectExplorerAction::OpenPreview { key } => {
            port.open_asset(&browser_entry(source_id, key), false)
        }
        ProjectExplorerAction::OpenPinned { key } => {
            port.open_asset(&browser_entry(source_id, key), true)
        }
        ProjectExplorerAction::ContextRequested { key } => port.status(format!("资源菜单 {key}")),
        ProjectExplorerAction::Expanded { key } => port.status(format!("展开 {key}")),
        ProjectExplorerAction::Collapsed { key } => port.status(format!("折叠 {key}")),
        ProjectExplorerAction::CollapseAll => port.status("已折叠全部目录".into()),
        ProjectExplorerAction::DropOnTarget { .. } => port.status("当前视图未接入资源放置".into()),
    }
}

/// 浏览器授权查询的投影范围，会话由外壳提供。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BrowserProjection {
    #[default]
    Full,
    Directory(Option<ProjectEntryRef>),
}
impl BrowserProjection {
    pub fn from_state(
        state: &eui_components::ProjectBrowserState,
        project: db::ProjectId,
    ) -> Option<Self> {
        if !state.asset_view_visible {
            return Some(Self::Full);
        }
        let location = match &state.current_location {
            Some(location) if location.source_id != "project" => return None,
            Some(location) if location.entry_key == project.to_string() => None,
            Some(location) => {
                let path = location.entry_key.strip_prefix("folder:")?;
                let path = db::AssetPath::new(path).ok()?;
                Some(ProjectEntryRef::Folder { path })
            }
            None => None,
        };
        Some(Self::Directory(location))
    }
}

pub const BROWSER_STATE_SCHEMA_VERSION: u32 = 1;
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectBrowserViewState {
    #[serde(rename = "state")]
    pub browser: eui_components::ProjectBrowserState,
    #[serde(default)]
    pub panel_collapsed: bool,
}

/// 带格式身份和版本的浏览器视图状态封装，仅保存导航与展示偏好，不包含作者正文。
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredProjectBrowserViewState {
    schema_id: String,
    schema_version: u32,
    #[serde(flatten)]
    view: ProjectBrowserViewState,
}
pub fn encode_browser_state(state: &ProjectBrowserViewState) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(&StoredProjectBrowserViewState {
        schema_id: "cell.project_browser_state".into(),
        schema_version: BROWSER_STATE_SCHEMA_VERSION,
        view: state.clone(),
    })
}
pub fn decode_browser_state(bytes: &[u8]) -> Option<ProjectBrowserViewState> {
    let stored = serde_json::from_slice::<StoredProjectBrowserViewState>(bytes).ok()?;
    (stored.schema_id == "cell.project_browser_state"
        && stored.schema_version == BROWSER_STATE_SCHEMA_VERSION)
        .then_some(stored.view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use db::{AssetId, ProjectId};
    use eui_components::ProjectBrowserLocation;

    #[test]
    fn browser_state_rejects_missing_headers_and_foreign_families() {
        let state = ProjectBrowserViewState::default();
        let bytes = encode_browser_state(&state).unwrap();
        let current: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for field in ["schema_id", "schema_version"] {
            let mut v = current.clone();
            v.as_object_mut().unwrap().remove(field);
            assert!(decode_browser_state(&serde_json::to_vec(&v).unwrap()).is_none());
        }
        for (field, value) in [
            ("schema_id", serde_json::json!("cell.scene-tool-state")),
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut v = current.clone();
            v[field] = value;
            assert!(decode_browser_state(&serde_json::to_vec(&v).unwrap()).is_none());
        }
        assert_eq!(decode_browser_state(&bytes), Some(state));
    }

    #[test]
    fn browser_panel_collapse_round_trips_and_defaults_to_open() {
        let view = ProjectBrowserViewState {
            panel_collapsed: true,
            ..Default::default()
        };
        let encoded = encode_browser_state(&view).unwrap();
        assert_eq!(decode_browser_state(&encoded), Some(view));
        let mut legacy: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            legacy.as_object_mut().unwrap().remove("panel_collapsed"),
            Some(serde_json::json!(true))
        );
        assert_eq!(
            decode_browser_state(&serde_json::to_vec(&legacy).unwrap()),
            Some(ProjectBrowserViewState::default())
        );
    }
    #[test]
    fn projection_and_versioned_view_state_follow_current_browser_location() {
        let project = ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let mut state = eui_components::ProjectBrowserState {
            asset_view_visible: false,
            ..Default::default()
        };
        assert_eq!(
            BrowserProjection::from_state(&state, project),
            Some(BrowserProjection::Full)
        );
        state.asset_view_visible = true;
        state.current_location = Some(ProjectBrowserLocation {
            source_id: "project".into(),
            entry_key: "folder:Assets/Models".into(),
        });
        assert_eq!(
            BrowserProjection::from_state(&state, project),
            Some(BrowserProjection::Directory(Some(
                ProjectEntryRef::Folder {
                    path: db::AssetPath::new("Assets/Models").unwrap(),
                }
            )))
        );
        let view = ProjectBrowserViewState {
            browser: state.clone(),
            ..Default::default()
        };
        let encoded = encode_browser_state(&view).unwrap();
        assert_eq!(decode_browser_state(&encoded), Some(view));
        let mut stale: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        stale["schema_version"] = serde_json::json!(BROWSER_STATE_SCHEMA_VERSION + 1);
        assert!(decode_browser_state(&serde_json::to_vec(&stale).unwrap()).is_none());
        state.current_location.as_mut().unwrap().source_id = "other".into();
        assert_eq!(BrowserProjection::from_state(&state, project), None);
    }

    /// 测试用宿主替身，记录分派命令和打开结果，不创建真实 ProjectSession。
    struct Host {
        project: ProjectId,
        commands: Vec<(ProjectCommand, BrowserCompletion)>,
        opened: Option<(AssetId, bool)>,
    }
    impl BrowserProjectPort for Host {
        type Outcome = String;
        fn resolve_destination(
            &self,
            _: Option<&ProjectBrowserEntryRef>,
        ) -> Result<ProjectEntryRef, String> {
            Ok(ProjectEntryRef::Project { id: self.project })
        }
        fn resolve_entry(&self, entry: &ProjectBrowserEntryRef) -> Result<ProjectEntryRef, String> {
            entry
                .entry_key
                .parse::<AssetId>()
                .map(|id| ProjectEntryRef::Asset { id })
                .map_err(|_| "stale".into())
        }
        fn resolve_entry_snapshot(
            &self,
            _: &ProjectBrowserEntryRef,
        ) -> Result<ProjectEntrySnapshot, String> {
            Err("unused".into())
        }
        fn unique_child_name(&self, _: &str, stem: &str, extension: &str) -> String {
            format!("{stem}{extension}")
        }
        fn execute(
            &mut self,
            command: ProjectCommand,
            _: &str,
            completion: BrowserCompletion,
        ) -> String {
            self.commands.push((command, completion));
            "submitted".into()
        }
        fn execute_drop(&mut self, _: &str, _: Vec<String>, _: String, _: bool) -> String {
            "drop".into()
        }
        fn refresh_external(&mut self) -> String {
            "refresh".into()
        }
        fn select_asset(&mut self, _: &ProjectBrowserEntryRef) -> String {
            "select".into()
        }
        fn open_asset(&mut self, entry: &ProjectBrowserEntryRef, pinned: bool) -> String {
            let id = entry.entry_key.parse().unwrap();
            self.opened = Some((id, pinned));
            "open".into()
        }
        fn status(&self, message: String) -> String {
            message
        }
        fn stale_source(&self, _: &str) -> String {
            "stale source".into()
        }
        fn stale_destination(&self) -> String {
            "stale destination".into()
        }
    }
    #[test]
    fn browser_intents_use_one_host_project_command_port() {
        let project = ProjectId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let asset = AssetId::from_bytes(2_u128.to_be_bytes()).unwrap();
        let mut host = Host {
            project,
            commands: Vec::new(),
            opened: None,
        };
        assert_eq!(
            dispatch(&mut host, "other", ProjectExplorerAction::Undo),
            "stale source"
        );
        assert!(host.commands.is_empty());
        assert_eq!(
            dispatch(
                &mut host,
                "project",
                ProjectExplorerAction::CreateAsset {
                    parent_key: project.to_string()
                }
            ),
            "submitted"
        );
        assert!(matches!(
            &host.commands[0].0,
            ProjectCommand::CreateAsset {
                kind: AssetKind::Document,
                ..
            }
        ));
        assert_eq!(
            dispatch(
                &mut host,
                "project",
                ProjectExplorerAction::OpenPinned {
                    key: asset.to_string()
                }
            ),
            "open"
        );
        assert_eq!(host.opened, Some((asset, true)));
    }
}
