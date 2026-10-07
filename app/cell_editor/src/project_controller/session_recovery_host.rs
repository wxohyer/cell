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
    retired: bool,
    retirement_retry: bool,
}

impl RecoveryProject {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn accepted(&mut self, result: &ProjectSessionEditResult) {
        self.retirement_retry = true;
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
        self.retirement_retry = true;
        if !self.scheduler.published(through.seq, self.now_ms()) {
            self.last_error = Some("保存回执与恢复调度序号不一致".into());
        }
    }

    fn tick(&mut self, now_ms: u64) -> Option<String> {
        let mut warning = None;
        if let Some(receipt) = self.tasks.poll() {
            self.retirement_retry = true;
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
        if self.tasks.is_pending() || self.pending_through.is_some() {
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
            || self.pending_through.is_some()
            || (self.retired && self.retirement_retry)
            || self.scheduler.latest_edit_seq() > self.scheduler.recovery_synced_seq()
            || (!self.retired
                && self.scheduler.latest_edit_seq() > self.scheduler.saved_through_seq())
    }

    fn try_retire(&mut self) -> bool {
        if !self.retired
            || !self.retirement_retry
            || self.tasks.is_pending()
            || self.pending_through.is_some()
        {
            return false;
        }
        // Busy retries on normal ticks; false/unsupported/unknown results wait
        // for another lifecycle/receipt event without keeping idle polling live.
        self.retirement_retry = false;
        if self.session.manifest().project_id != self.project {
            return false;
        }
        let expected = match self.session.edit_cursor() {
            Ok(cursor) if cursor.session == self.edit_session => cursor,
            Ok(_) => return false,
            Err(error) => {
                self.retirement_retry = error.code() == ProjectSessionErrorCode::Busy;
                return false;
            }
        };
        // External agents can advance and publish this source without an App
        // receipt. Use its observed Core cursor, never a scheduler substitute.
        match self
            .session
            .session_is_fully_published(self.project, expected)
        {
            Ok(fully_published) => fully_published,
            Err(error) => {
                self.retirement_retry = error.code() == ProjectSessionErrorCode::Busy;
                false
            }
        }
    }
}

#[derive(Default)]
pub(super) struct SessionRecoveryHost {
    projects: Vec<RecoveryProject>,
}

impl SessionRecoveryHost {
    /// A trusted binding may reattach the same original provider. Late accepted
    /// receipts never activate it; keep its scheduler and outstanding tasks intact.
    pub(super) fn activate(&mut self, source: &ProjectSessionHandle) {
        let project = source.manifest().project_id;
        for state in &mut self.projects {
            if state.project == project && ProjectSessionHandle::ptr_eq(&state.session, source) {
                state.retired = false;
                state.retirement_retry = false;
            }
        }
    }

    /// Detach only the exact original provider. Core validates its complete
    /// project/edit-session/cursor identity before its final reference is removed.
    pub(super) fn retire(&mut self, source: &ProjectSessionHandle) {
        let project = source.manifest().project_id;
        for state in &mut self.projects {
            if state.project == project && ProjectSessionHandle::ptr_eq(&state.session, source) {
                state.retired = true;
                state.retirement_retry = true;
            }
        }
        self.retry_retirements();
    }

    fn retry_retirements(&mut self) {
        self.projects.retain_mut(|state| !state.try_retire());
    }

    pub(super) fn take_save_due(
        &mut self,
        project: ProjectId,
        interaction_active: bool,
    ) -> Option<(ProjectSessionHandle, ProjectEditCursor)> {
        let state = self
            .projects
            .iter_mut()
            .find(|state| state.project == project && !state.retired)?;
        let through = state
            .scheduler
            .take_save_due(state.now_ms(), interaction_active)?;
        Some((
            state.session.clone(),
            ProjectEditCursor {
                session: state.edit_session,
                seq: through,
            },
        ))
    }
    pub(super) fn save_failed(&mut self, project: ProjectId, cursor: ProjectEditCursor) {
        if let Some(state) = self
            .projects
            .iter_mut()
            .find(|state| state.project == project && state.edit_session == cursor.session)
        {
            state.scheduler.save_failed(cursor.seq, state.now_ms());
        }
    }
    pub(super) fn restored(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        report: &cell_project::session_recovery::RecoveryRestoreReport,
    ) -> Result<(), String> {
        let cursor = session.edit_cursor().map_err(|error| error.to_string())?;
        if cursor.seq != report.restored_through_seq {
            return Err("恢复后作者序列已变化，需核实状态".into());
        }
        let scheduler = SessionAutosaveScheduler::from_restored(
            AutosavePolicy::default(),
            cursor.seq,
            report.saved_through_seq,
            report.recovery_synced_seq,
            0,
        )
        .ok_or_else(|| "恢复前缀不一致".to_owned())?;
        if let Some(state) = self.projects.iter_mut().find(|state| {
            state.project == project
                && state.edit_session == cursor.session
                && ProjectSessionHandle::ptr_eq(&state.session, &session)
        }) {
            // A restore does not consume an outstanding recovery receipt or
            // replace a different original provider for the same project.
            state.scheduler = scheduler;
            state.retirement_retry = true;
        } else {
            self.projects.push(RecoveryProject {
                project,
                edit_session: cursor.session,
                session,
                scheduler,
                tasks: ProjectTaskHost::new(),
                pending_through: None,
                started: Instant::now(),
                last_error: None,
                retired: false,
                retirement_retry: false,
            });
        }
        self.retry_retirements();
        Ok(())
    }
    pub(super) fn accepted(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        result: &ProjectSessionEditResult,
    ) {
        if let Some(project_state) = self.projects.iter_mut().find(|state| {
            state.project == project
                && state.edit_session == result.to.session
                && ProjectSessionHandle::ptr_eq(&state.session, &session)
        }) {
            project_state.accepted(result);
            self.retry_retirements();
            return;
        }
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
            retired: false,
            retirement_retry: false,
        };
        state.accepted(result);
        self.projects.push(state);
        self.retry_retirements();
    }

    pub(super) fn published(
        &mut self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        through: ProjectEditCursor,
    ) {
        if session.manifest().project_id != project {
            return;
        }
        if let Some(state) = self.projects.iter_mut().find(|state| {
            state.project == project
                && state.edit_session == through.session
                && ProjectSessionHandle::ptr_eq(&state.session, session)
        }) {
            state.published(through);
        }
        self.retry_retirements();
    }

    pub(super) fn tick(&mut self, _current_project: Option<ProjectId>) -> Option<String> {
        let mut warning = None;
        for state in &mut self.projects {
            if let Some(error) = state.tick(state.now_ms()) {
                warning = Some(error);
            }
        }
        // Project IDs are not binding identities. Only retire(exact_source)
        // may request removal, and a consumed receipt merely triggers proof.
        self.retry_retirements();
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
        self.retry_retirements();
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "session_recovery_host_tests.rs"]
mod tests;
