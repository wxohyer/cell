//! Project settings use the ordinary revisioned command dispatcher and its receipts.
use super::*;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) enum SettingsWriteReceipt {
    Durable(Arc<Mutex<Option<Result<cell_project::ProjectRevision, String>>>>),
    #[cfg(feature = "memory-authoring-test")]
    Scoped(Arc<super::project_save::settings_save::SettingsSave>),
}
impl SettingsWriteReceipt {
    pub(crate) fn needs_frame(&self) -> bool {
        match self {
            Self::Durable(receipt) => receipt.lock().unwrap().is_none(),
            #[cfg(feature = "memory-authoring-test")]
            Self::Scoped(op) => op.needs_frame(),
        }
    }
    pub(crate) fn is_unknown(&self) -> bool {
        match self {
            #[cfg(feature = "memory-authoring-test")]
            Self::Scoped(op) => op.is_unknown(),
            _ => false,
        }
    }
}
#[cfg(feature = "memory-authoring-test")]
pub(crate) use super::project_save::settings_save::Progress as SettingsProgress;
#[cfg(not(feature = "memory-authoring-test"))]
pub(crate) enum SettingsProgress {
    Pending,
    Saved(cell_project::ProjectRevision),
    Rejected(String),
    Unknown(String),
}

pub(crate) enum SettingsWrite {
    Save {
        settings: db::ProjectSettings,
        manifest: db::BlobId,
    },
    Refresh {
        manifest: db::BlobId,
    },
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
        source: ProjectSessionHandle,
        edit: Option<cell_project::ProjectEditCursor>,
    ) -> (ProjectControllerOutcome, SettingsWriteReceipt) {
        let completion = Arc::new(Mutex::new(None));
        let receipt = SettingsWriteReceipt::Durable(completion.clone());
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != generation
            || self
                .session
                .as_ref()
                .is_none_or(|s| !ProjectSessionHandle::ptr_eq(s, &source))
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
        #[cfg(feature = "memory-authoring-test")]
        if source.document_session().is_none() && matches!(&write, SettingsWrite::Save { .. }) {
            let Some(cursor) = edit else {
                return (
                    scene_controller_error(
                        ProjectSessionErrorCode::RevisionConflict,
                        "设置快照缺少原始作者游标",
                    ),
                    receipt,
                );
            };
            let SettingsWrite::Save { settings, manifest } = write else {
                unreachable!()
            };
            let command = ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest: manifest,
            };
            return match self
                .start_settings_scope_save(source, generation, revision, cursor, command)
            {
                Ok(op) => (
                    outcome("正在确认并发布项目设置…"),
                    SettingsWriteReceipt::Scoped(op),
                ),
                Err(error) => (
                    scene_controller_error(ProjectSessionErrorCode::InvalidRequest, error),
                    receipt,
                ),
            };
        }
        let session = source;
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
        };
        let label = label.to_owned();
        let pending = format!("{label}…");

        let outcome = self.dispatch_task(
            move || async move {
                let cursor = crate::run_input::read_with_backoff(&Default::default(), || async {
                    session.author_cursor()
                })
                .await;
                if cursor.as_ref().is_err() || cursor.as_ref().is_ok_and(|cursor| *cursor != edit) {
                    let error = cursor.err().unwrap_or_else(|| {
                        cell_project::ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "project settings lease",
                            "原设置快照的完整作者游标已改变，请重新查询",
                        )
                    });
                    *completion.lock().unwrap() = Some(Err(error.to_string()));
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error));
                }
                match session
                    .execute_command_at_revision(command, label.clone(), revision)
                    .await
                {
                    Ok(result) => {
                        let accepted = result.status == ProjectCommandStatus::Applied
                            || (result.status == ProjectCommandStatus::Validated
                                && result.diff.changes.is_empty()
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

impl ProjectController {
    pub(crate) fn poll_project_settings_receipt(
        &mut self,
        receipt: &SettingsWriteReceipt,
    ) -> (Option<ProjectControllerOutcome>, SettingsProgress) {
        match receipt {
            SettingsWriteReceipt::Durable(r) => (
                None,
                match r.lock().unwrap().take() {
                    Some(Ok(rev)) => SettingsProgress::Saved(rev),
                    Some(Err(e)) => SettingsProgress::Rejected(e),
                    None => SettingsProgress::Pending,
                },
            ),
            #[cfg(feature = "memory-authoring-test")]
            SettingsWriteReceipt::Scoped(op) => self.poll_settings_scope_save(op),
        }
    }
    pub(crate) fn reconcile_project_settings_receipt(
        &mut self,
        receipt: &SettingsWriteReceipt,
    ) -> Result<(), String> {
        match receipt {
            #[cfg(feature = "memory-authoring-test")]
            SettingsWriteReceipt::Scoped(op) => self.reconcile_settings_scope_save(op),
            _ => Err("此请求没有待核实的 scoped publication".into()),
        }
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
