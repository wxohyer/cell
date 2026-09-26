//! Feature-gated recovery scheduling beside, never inside, the author command gate.
//! The authoritative frames and acknowledgment remain in the one ProjectSession.
use super::*;
use cell_project::{
    ProjectEditCursor, ProjectEditSessionId, ProjectSessionEditResult,
    session_autosave::{AutosavePolicy, SessionAutosaveScheduler},
};

struct RecoveryEvent {
    through: u64,
    result: Result<u64, ProjectSessionPortError>,
}

struct RecoveryProject {
    project: ProjectId,
    edit_session: ProjectEditSessionId,
    session: ProjectSessionHandle,
    scheduler: SessionAutosaveScheduler,
    tasks: ProjectTaskHost<RecoveryEvent>,
    pending_through: Option<u64>,
    started: Instant,
    last_error: Option<String>,
}

impl RecoveryProject {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn accepted(&mut self, result: &ProjectSessionEditResult) {
        let now = self.now_ms();
        if result.from.session != self.edit_session || result.to.session != self.edit_session {
            self.last_error = Some("恢复调度收到其它编辑会话的回执".into());
            return;
        }
        if !self.scheduler.accepted(result.to.seq, now) {
            // A trusted caller may have edited through the same Session Port.
            // The next flush reads the full pending suffix from ProjectSession.
            self.scheduler = SessionAutosaveScheduler::from_clean_cursor(
                AutosavePolicy::default(),
                result.from.seq,
            );
            if !self.scheduler.accepted(result.to.seq, now) {
                self.last_error = Some("恢复调度的编辑序列不连续".into());
            }
        }
    }

    fn published(&mut self, through: ProjectEditCursor) {
        if through.session != self.edit_session {
            return;
        }
        if !self.scheduler.published(through.seq, self.now_ms()) {
            self.last_error = Some("保存回执与恢复调度序号不一致".into());
        }
    }

    fn tick(&mut self, now_ms: u64) -> Option<String> {
        let mut warning = None;
        if let Some(receipt) = self.tasks.poll() {
            let pending = self.pending_through.take();
            match receipt {
                Ok(RecoveryEvent { through, .. })
                    if through <= self.scheduler.saved_through_seq() => {}
                Ok(RecoveryEvent {
                    through,
                    result: Ok(synced),
                }) if synced >= through => {
                    self.scheduler.recovery_synced(through, now_ms);
                    self.last_error = None;
                }
                Ok(RecoveryEvent { through, result }) => {
                    self.scheduler.recovery_failed(through, now_ms);
                    warning = Some(result.err().map_or_else(
                        || "恢复日志确认序号小于冻结点".to_owned(),
                        |error| error.to_string(),
                    ));
                }
                Err(error) => {
                    if let Some(through) = pending
                        && through > self.scheduler.saved_through_seq()
                    {
                        self.scheduler.recovery_failed(through, now_ms);
                        warning = Some(error.to_string());
                    }
                }
            }
        }
        if let Some(warning) = warning {
            self.last_error = Some(warning.clone());
            return Some(warning);
        }
        if self.tasks.is_pending() {
            return None;
        }
        let Some(through) = self.scheduler.take_recovery_due(now_ms) else {
            return None;
        };
        let session = self.session.clone();
        match self.tasks.dispatch(move || async move {
            RecoveryEvent {
                through,
                result: session.flush_session_recovery().await,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                self.pending_through = Some(through);
            }
            Ok(ProjectTaskDispatch::Busy) => {
                self.scheduler.recovery_failed(through, now_ms);
            }
            Err(error) => {
                self.scheduler.recovery_failed(through, now_ms);
                let message = error.to_string();
                self.last_error = Some(message.clone());
                return Some(message);
            }
        }
        None
    }

    fn has_work(&self) -> bool {
        self.tasks.is_pending()
            || self.scheduler.latest_edit_seq() > self.scheduler.recovery_synced_seq()
    }
}

#[derive(Default)]
pub(super) struct SessionRecoveryHost {
    projects: Vec<RecoveryProject>,
}

impl SessionRecoveryHost {
    pub(super) fn accepted(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        result: &ProjectSessionEditResult,
    ) {
        if let Some(project_state) = self
            .projects
            .iter_mut()
            .find(|state| state.project == project && state.edit_session == result.to.session)
        {
            project_state.accepted(result);
            return;
        }
        self.projects.retain(|state| state.has_work());
        let mut state = RecoveryProject {
            project,
            edit_session: result.to.session,
            session,
            scheduler: SessionAutosaveScheduler::from_clean_cursor(
                AutosavePolicy::default(),
                result.from.seq,
            ),
            tasks: ProjectTaskHost::new(),
            pending_through: None,
            started: Instant::now(),
            last_error: None,
        };
        state.accepted(result);
        self.projects.push(state);
    }

    pub(super) fn published(&mut self, project: ProjectId, through: ProjectEditCursor) {
        if let Some(state) = self
            .projects
            .iter_mut()
            .find(|state| state.project == project && state.edit_session == through.session)
        {
            state.published(through);
        }
    }

    pub(super) fn tick(&mut self, current_project: Option<ProjectId>) -> Option<String> {
        let mut warning = None;
        for state in &mut self.projects {
            if let Some(error) = state.tick(state.now_ms()) {
                warning = Some(error);
            }
        }
        self.projects
            .retain(|state| Some(state.project) == current_project || state.has_work());
        warning
    }

    #[cfg(test)]
    pub(super) fn tick_after_for_test(&mut self, elapsed_ms: u64) -> Option<String> {
        let mut warning = None;
        for state in &mut self.projects {
            if let Some(error) = state.tick(elapsed_ms) {
                warning = Some(error);
            }
        }
        warning
    }

    pub(super) fn has_work(&self) -> bool {
        self.projects.iter().any(RecoveryProject::has_work)
    }

    #[cfg(test)]
    pub(super) fn synced_seq(
        &self,
        project: ProjectId,
        edit_session: ProjectEditSessionId,
    ) -> Option<u64> {
        self.projects
            .iter()
            .find(|state| state.project == project && state.edit_session == edit_session)
            .map(|state| state.scheduler.recovery_synced_seq())
    }
}
