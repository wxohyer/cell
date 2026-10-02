//! Project settings use the ordinary revisioned command dispatcher and its receipts.
use super::*;
use std::sync::{Arc, Mutex};

pub(crate) type SettingsWriteReceipt =
    Arc<Mutex<Option<Result<cell_project::ProjectRevision, String>>>>;

pub(crate) enum SettingsWrite {
    Save {
        settings: db::ProjectSettings,
        manifest: db::BlobId,
    },
    Refresh {
        manifest: db::BlobId,
    },
    Upgrade,
}

impl ProjectController {
    /// Identity only. Disk/Head reads belong to the settings worker, not the UI thread.
    pub(crate) fn project_settings_source(&self) -> Result<(ProjectSessionHandle, u64), String> {
        self.session
            .clone()
            .map(|session| (session, self.session_binding_generation))
            .ok_or_else(|| "请先打开项目".into())
    }

    pub(crate) fn write_project_settings(
        &mut self,
        project: ProjectId,
        generation: u64,
        revision: cell_project::ProjectRevision,
        write: SettingsWrite,
    ) -> (ProjectControllerOutcome, SettingsWriteReceipt) {
        let receipt: SettingsWriteReceipt = Arc::new(Mutex::new(None));
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != generation
        {
            return (
                scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "项目设置所属会话已改变，请重新打开",
                ),
                receipt,
            );
        }
        if !self.can_modify_project() {
            return (
                scene_controller_error(
                    if self.has_pending_operation() {
                        ProjectSessionErrorCode::Busy
                    } else {
                        ProjectSessionErrorCode::ReadOnly
                    },
                    "项目当前不可写或操作尚未完成",
                ),
                receipt,
            );
        }
        let session = self.session.as_ref().unwrap().clone();
        let (command, label) = match write {
            SettingsWrite::Save { settings, manifest } => (
                ProjectCommand::UpdateProjectSettings {
                    settings,
                    expected_manifest: manifest,
                },
                "保存项目设置",
            ),
            SettingsWrite::Refresh { manifest } => (
                ProjectCommand::RefreshProjectSettings {
                    expected_manifest: manifest,
                },
                "载入项目文件设置",
            ),
            SettingsWrite::Upgrade => (ProjectCommand::UpgradeProjectSettings, "升级项目设置格式"),
        };
        let label = label.to_owned();
        let pending = format!("{label}…");
        let completion = receipt.clone();
        let outcome = self.dispatch_task(
            move || async move {
                match session
                    .execute_command_at_revision(command, label.clone(), revision)
                    .await
                {
                    Ok(result) => {
                        let accepted = result.status == ProjectCommandStatus::Applied
                            || (result.status == ProjectCommandStatus::Validated
                                && result.diagnostics.is_empty());
                        *completion.lock().unwrap() = Some(if accepted {
                            Ok(result.revision)
                        } else {
                            Err(result.diagnostics.first().map_or_else(
                                || "项目设置未被接受，请刷新核对".into(),
                                |d| d.message.clone(),
                            ))
                        });
                        let effects = if settings_only_diff(&result.diff) {
                            CommandCompletionEffects::preserve_ui_snapshot()
                        } else {
                            CommandCompletionEffects::default()
                        };
                        ProjectTaskEvent::CommandCompleted {
                            result,
                            label,
                            effects,
                        }
                    }
                    Err(error) => {
                        *completion.lock().unwrap() = Some(Err(error.to_string()));
                        ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                    }
                }
            },
            pending,
        );
        (outcome, receipt)
    }
}

pub(super) fn settings_only_diff(diff: &cell_project::ProjectDiff) -> bool {
    !diff.changes.is_empty()
        && diff.changes.iter().all(|change| {
            matches!(
                change,
                cell_project::ProjectChange::ProjectSettingsChanged { .. }
                    | cell_project::ProjectChange::EntrypointChanged { .. }
            )
        })
}
