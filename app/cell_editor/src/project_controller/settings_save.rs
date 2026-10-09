//! Transient GUI operation receipts. Core alone owns author state, history and publication.
use super::super::*;
use cell_id::IdGeneratorExt;
use cell_project::{
    ProjectEditCursor, ProjectSessionEditResult, ProjectSessionEditStatus,
    ProjectSessionSaveResult, ProjectSessionSaveScope,
};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub(crate) enum Progress {
    Pending,
    Saved(cell_project::ProjectRevision),
    Rejected(String),
    Unknown(String),
}
#[derive(Clone)]
enum Phase {
    Accepting,
    Ready(ProjectEditCursor),
    Publishing(ProjectEditCursor),
    UnknownPublication(ProjectEditCursor, String),
    UnknownAuthor(String),
    Done(Progress),
}
enum Completion {
    Author(Result<ProjectSessionEditResult, ProjectSessionPortError>),
    Publish(Result<ProjectSessionSaveResult, ProjectSessionPortError>),
}
pub(crate) struct SettingsSave {
    source: ProjectSessionHandle,
    project: ProjectId,
    generation: u64,
    revision: cell_project::ProjectRevision,
    before: ProjectEditCursor,
    command: ProjectCommand,
    author_nonce: cell_project::ProjectCommandId,
    save_nonce: cell_project::ProjectCommandId,
    phase: Mutex<Phase>,
    tasks: ProjectTaskHost<Completion>,
}
impl SettingsSave {
    fn new(
        source: ProjectSessionHandle,
        generation: u64,
        revision: cell_project::ProjectRevision,
        before: ProjectEditCursor,
        command: ProjectCommand,
    ) -> Arc<Self> {
        Arc::new(Self {
            project: source.manifest().project_id,
            source,
            generation,
            revision,
            before,
            command,
            author_nonce: cell_id::SystemIdGenerator.generate(),
            save_nonce: cell_id::SystemIdGenerator.generate(),
            phase: Mutex::new(Phase::Accepting),
            tasks: ProjectTaskHost::new(),
        })
    }
    pub(crate) fn needs_frame(&self) -> bool {
        self.tasks.is_pending() || matches!(*self.phase.lock().unwrap(), Phase::Ready(_))
    }
    pub(crate) fn is_unknown(&self) -> bool {
        matches!(
            *self.phase.lock().unwrap(),
            Phase::UnknownPublication(..) | Phase::UnknownAuthor(_)
        )
    }
    fn reject(&self, message: String) {
        *self.phase.lock().unwrap() = Phase::Done(Progress::Rejected(message));
    }
    fn start_author(self: &Arc<Self>) -> Result<(), String> {
        let op = self.clone();
        self.tasks
            .dispatch(move || async move {
                let prepared = crate::run_input::read_with_backoff(&Default::default(), || {
                    op.source.prepare_session_edit(
                        op.author_nonce,
                        op.command.clone(),
                        "确认项目设置".into(),
                        op.revision,
                        op.before,
                    )
                })
                .await;
                match prepared {
                    Ok(plan) => {
                        Completion::Author(op.source.apply_prepared_session_edit(plan).await)
                    }
                    Err(error) => {
                        op.reject(error.to_string());
                        Completion::Author(Err(error))
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn start_publish(
        self: &Arc<Self>,
        cursor: ProjectEditCursor,
        reconcile: bool,
    ) -> Result<(), String> {
        if self.tasks.is_pending() {
            return Err("项目设置操作正在进行".into());
        }
        *self.phase.lock().unwrap() = Phase::Publishing(cursor);
        let op = self.clone();
        self.tasks
            .dispatch(move || async move {
                let prepared = crate::run_input::read_with_backoff(&Default::default(), || {
                    op.source.prepare_session_save_scoped(
                        op.save_nonce,
                        ProjectSessionSaveScope::Settings,
                        "保存项目设置".into(),
                        op.revision,
                        cursor,
                    )
                })
                .await;
                let result = match prepared {
                    Ok(plan) if reconcile && !plan.is_reconciliation() => {
                        Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RecoveryRequired,
                            "reconcile settings",
                            "原请求未形成可核实的 publication flight；不重新发起保存",
                        ))
                    }
                    Ok(plan) => op.source.apply_prepared_session_save(plan).await,
                    Err(error) => {
                        if !reconcile {
                            op.reject(error.to_string());
                        }
                        Err(error)
                    }
                };
                Completion::Publish(result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}
impl ProjectController {
    pub(crate) fn start_settings_scope_save(
        &mut self,
        source: ProjectSessionHandle,
        generation: u64,
        revision: cell_project::ProjectRevision,
        cursor: ProjectEditCursor,
        command: ProjectCommand,
    ) -> Result<Arc<SettingsSave>, String> {
        self.ensure_bound_authoring().map_err(|e| e.to_string())?;
        let op = SettingsSave::new(source, generation, revision, cursor, command);
        op.start_author()?;
        Ok(op)
    }
    pub(crate) fn reconcile_settings_scope_save(
        &mut self,
        op: &Arc<SettingsSave>,
    ) -> Result<(), String> {
        let phase = op.phase.lock().unwrap().clone();
        match phase {
            Phase::UnknownPublication(cursor, _) => op.start_publish(cursor, true),
            _ => Err("作者接受结果尚无法核实；保留原请求，不重新提交作者命令".into()),
        }
    }
    pub(crate) fn poll_settings_scope_save(
        &mut self,
        op: &Arc<SettingsSave>,
    ) -> (Option<ProjectControllerOutcome>, Progress) {
        let mut outcome = None;
        if let Some(completion) = op.tasks.poll() {
            let current = self.current_project_id() == Some(op.project)
                && self.session_binding_generation == op.generation
                && self
                    .session
                    .as_ref()
                    .is_some_and(|s| ProjectSessionHandle::ptr_eq(s, &op.source));
            match completion {
                Ok(Completion::Author(Ok(accepted)))
                    if accepted.status == ProjectSessionEditStatus::AcceptedInSession =>
                {
                    let cursor = accepted.to;
                    outcome = Some(if current {
                        self.apply_session_history(
                            op.project,
                            op.source.clone(),
                            "确认项目设置".into(),
                            Ok(accepted),
                            None,
                            None,
                            CommandCompletionEffects::preserve_ui_snapshot(),
                        )
                    } else {
                        self.session_recovery
                            .accepted(op.project, op.source.clone(), &accepted);
                        crate::project_controller::outcome("原来源的项目设置已接受")
                    });
                    *op.phase.lock().unwrap() = Phase::Ready(cursor);
                }
                Ok(Completion::Author(Ok(rejected))) => op.reject(
                    rejected
                        .diagnostics
                        .first()
                        .map_or_else(|| "项目设置作者计划被拒绝".into(), |d| d.message.clone()),
                ),
                Ok(Completion::Author(Err(error))) => {
                    if !matches!(*op.phase.lock().unwrap(), Phase::Done(_)) {
                        *op.phase.lock().unwrap() = Phase::UnknownAuthor(error.to_string());
                    }
                }
                Ok(Completion::Publish(result)) => {
                    let cursor = match *op.phase.lock().unwrap() {
                        Phase::Publishing(c) => c,
                        _ => op.before,
                    };
                    match result {
                        Ok(saved)
                            if saved.command.status == ProjectCommandStatus::Applied
                                || (saved.command.status == ProjectCommandStatus::Validated
                                    && saved.command.diff.changes.is_empty()
                                    && saved.command.diagnostics.is_empty()) =>
                        {
                            let revision = saved.command.revision;
                            outcome = Some(if current {
                                self.apply_document_session_publication(
                                    op.project,
                                    op.source.clone(),
                                    "保存项目设置".into(),
                                    Ok(saved),
                                )
                            } else {
                                if saved.command.status == ProjectCommandStatus::Applied {
                                    self.session_recovery.published(
                                        op.project,
                                        &op.source,
                                        saved.saved_through,
                                    );
                                }
                                crate::project_controller::outcome(
                                    "原来源的项目设置发布已消费，当前视图不变",
                                )
                            });
                            *op.phase.lock().unwrap() = Phase::Done(Progress::Saved(revision));
                        }
                        Ok(failed) => {
                            let message = failed
                                .command
                                .diagnostics
                                .first()
                                .map_or_else(|| "项目设置发布未确认".into(), |d| d.message.clone());
                            if failed.command.diagnostics.iter().any(|d| {
                                matches!(
                                    d.code,
                                    cell_project::ProjectErrorCode::PermissionDenied
                                        | cell_project::ProjectErrorCode::RevisionConflict
                                        | cell_project::ProjectErrorCode::InvalidTarget
                                        | cell_project::ProjectErrorCode::BudgetExceeded
                                )
                            }) {
                                op.reject(message);
                            } else {
                                *op.phase.lock().unwrap() =
                                    Phase::UnknownPublication(cursor, message);
                            }
                        }
                        Err(error) => {
                            if !matches!(*op.phase.lock().unwrap(), Phase::Done(_)) {
                                *op.phase.lock().unwrap() =
                                    Phase::UnknownPublication(cursor, error.to_string());
                            }
                        }
                    }
                }
                Err(error) => *op.phase.lock().unwrap() = Phase::UnknownAuthor(error.to_string()),
            }
        }
        let phase = op.phase.lock().unwrap().clone();
        if let Phase::Ready(cursor) = phase {
            if let Err(error) = op.start_publish(cursor, false) {
                op.reject(error);
            }
        }
        let progress = match op.phase.lock().unwrap().clone() {
            Phase::Done(p) => p,
            Phase::UnknownAuthor(e) | Phase::UnknownPublication(_, e) => Progress::Unknown(e),
            _ => Progress::Pending,
        };
        (outcome, progress)
    }
}
#[cfg(all(test, unix))]
#[path = "settings_save_tests.rs"]
mod tests;
