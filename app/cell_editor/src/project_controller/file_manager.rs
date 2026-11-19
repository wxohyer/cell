//! Read-only resource navigation. UI never supplies a physical path.
use super::*;

#[cfg(not(target_arch = "wasm32"))]
mod native;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum LocalRevealTarget {
    Entry(std::path::PathBuf),
    ContainingProject(std::path::PathBuf),
}

#[cfg(not(target_arch = "wasm32"))]
impl LocalRevealTarget {
    pub(super) fn reveal_with(
        self,
        name: &str,
        reveal: impl FnOnce(&std::path::Path) -> Result<String, String>,
    ) -> Result<String, String> {
        match self {
            Self::Entry(path) => reveal(&path).map(|status| format!("{status} · {name}")),
            Self::ContainingProject(path) => {
                let package = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy();
                reveal(&path).map(|status| format!("{name} 存储在工程内。{status} · {package}"))
            }
        }
    }
}

impl ProjectController {
    pub(crate) fn file_manager_label(&self) -> Option<&'static str> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.session
                .as_ref()
                .filter(|session| session.supports_local_paths())?;
            native::label()
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    pub(crate) fn reveal_in_file_manager(
        &mut self,
        target: ProjectBrowserEntryRef,
        source_root: String,
        source_generation: u64,
        host_generation: u64,
    ) -> ProjectControllerOutcome {
        if host_generation != self.application_session_generation()
            || source_generation != self.model.generation
            || target.source_id != PROJECT_BROWSER_SOURCE_ID
            || self
                .session
                .as_ref()
                .is_none_or(|session| session.manifest().project_id.to_string() != source_root)
        {
            return controller_error(
                ProjectControllerErrorCode::StaleEntry,
                "资源定位来源已变化，请重新打开右键菜单",
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(session) = self
                .session
                .clone()
                .filter(|session| session.supports_local_paths())
            else {
                return controller_error(
                    ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Unsupported),
                    "此项目没有本机资源路径",
                );
            };
            self.dispatch_task(
                move || async move {
                    let result = resolve_local_entry(session.as_ref(), &target, source_generation)
                        .await
                        .and_then(|(location, name)| location.reveal_with(&name, native::reveal));
                    ProjectTaskEvent::FileManagerRevealed {
                        host_generation,
                        result,
                    }
                },
                "正在定位本机资源…".into(),
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::Unsupported),
                "浏览器项目没有本机文件管理器定位能力",
            )
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn resolve_local_entry(
    session: &dyn cell_project::ProjectSessionPort,
    target: &ProjectBrowserEntryRef,
    generation: u64,
) -> Result<(LocalRevealTarget, String), String> {
    if target.source_id != PROJECT_BROWSER_SOURCE_ID {
        return Err("资源不属于当前项目来源".into());
    }
    let project = session.manifest().project_id;
    let baseline = cell_project::ProjectRevision::new(generation);
    let context = cell_storage::OperationContext::default();
    let root =
        cell_project::retry_immutable_session_read(&context, "reveal local resource", || {
            session.query_local_project_root(project, baseline)
        })
        .await
        .map_err(|e| e.to_string())?;
    let snapshot =
        cell_project::retry_immutable_session_read(&context, "reveal local resource", || {
            std::future::ready(session.current_explorer_snapshot())
        })
        .await
        .map_err(|e| e.to_string())?;
    if snapshot.generation != generation {
        return Err("资源版本已变化，请重新打开右键菜单".into());
    }
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry_key(&entry.key) == target.entry_key)
        .ok_or("资源已删除或重命名，请刷新后重试")?;
    if let ProjectEntryRef::Asset { id } = entry.key {
        cell_project::retry_immutable_session_read(&context, "reveal local resource", || {
            std::future::ready(session.authorize_asset_views(project, &[id], baseline))
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok((
        native::checked_path(&root, entry)?,
        entry.display_name.clone(),
    ))
}
