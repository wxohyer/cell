//! Shared GUI/headless recovery scheduling beside, never inside, the author command gate.
//! The authoritative frames and acknowledgment remain in the one ProjectSession.
use cell_project::{
    ProjectEditCursor, ProjectEditSessionId, ProjectSessionEditResult,
    session_autosave::{AutosavePolicy, SessionAutosaveScheduler as CoreAutosaveScheduler},
};
use cell_project::{
    ProjectSessionErrorCode, ProjectSessionHandle, ProjectSessionPortError,
    task_host::{ProjectTaskDispatch, ProjectTaskHost},
};
use db::ProjectId;
use web_time::Instant;

struct RecoveryEvent {
    observation: Option<crate::authoring_diagnostics::BoundCapture>,
    through: u64,
    result: Result<u64, ProjectSessionPortError>,
}

// A trusted receipt may follow many edits made outside this Host. Catch up in
// bounded batches without replacing the scheduler or its in-flight tickets.
const MAX_ACCEPTED_STEPS_PER_TICK: usize = 256;

// Observation inputs only: Core still owns the clock policy, frames and proof.
// Keep its constructor contract for existing Host fixtures without extending
// the original-source lifecycle record or replacing an active Core clock.
type SessionAutosaveScheduler = RecoveryScheduler;

struct RecoveryScheduler {
    clock: CoreAutosaveScheduler,
    observed_edit_seq: u64,
    observed_published_seq: Option<u64>,
}

impl RecoveryScheduler {
    fn from_clock(clock: CoreAutosaveScheduler) -> Self {
        Self {
            observed_edit_seq: clock.latest_edit_seq(),
            clock,
            observed_published_seq: None,
        }
    }

    fn new(policy: AutosavePolicy) -> Self {
        Self::from_clock(CoreAutosaveScheduler::new(policy))
    }

    #[cfg(test)]
    fn from_clean_cursor(policy: AutosavePolicy, seq: u64) -> Self {
        Self::from_clock(CoreAutosaveScheduler::from_clean_cursor(policy, seq))
    }

    fn from_restored(
        policy: AutosavePolicy,
        latest: u64,
        saved: u64,
        synced: u64,
        now_ms: u64,
    ) -> Option<Self> {
        CoreAutosaveScheduler::from_restored(policy, latest, saved, synced, now_ms)
            .map(Self::from_clock)
    }

    fn has_observation_work(&self) -> bool {
        self.observed_edit_seq > self.clock.latest_edit_seq()
            || self.observed_published_seq.is_some()
    }

    fn advance_observed(&mut self, now_ms: u64) -> bool {
        for _ in 0..MAX_ACCEPTED_STEPS_PER_TICK {
            let latest = self.clock.latest_edit_seq();
            if latest >= self.observed_edit_seq {
                break;
            }
            // Unseen accepted steps are pending, never a clean baseline.
            if !self.clock.accepted(latest + 1, now_ms) {
                return false;
            }
        }
        if let Some(through) = self.observed_published_seq
            && through <= self.clock.latest_edit_seq()
        {
            if through <= self.clock.saved_through_seq() || self.clock.published(through, now_ms) {
                self.observed_published_seq = None;
            } else {
                return false;
            }
        }
        true
    }
}

impl std::ops::Deref for RecoveryScheduler {
    type Target = CoreAutosaveScheduler;
    fn deref(&self) -> &Self::Target {
        &self.clock
    }
}
impl std::ops::DerefMut for RecoveryScheduler {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.clock
    }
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
    discarded: bool,
}

/// A trusted binding owns its original source even before this Host observes
/// an accepted/restore receipt. This is a reference root, not an author clock:
/// a cold cursor alone cannot establish saved or recovery-synced prefixes.
struct RecoveryBinding {
    project: ProjectId,
    epoch: Option<ProjectEditSessionId>,
    session: ProjectSessionHandle,
    retired: bool,
    retirement_retry: bool,
}

impl RecoveryBinding {
    fn try_retire(&mut self) -> bool {
        if !self.retired || !self.retirement_retry {
            return false;
        }
        self.retirement_retry = false;
        let result =
            crate::session_api::check_session_fully_published(self.session.as_ref(), self.project);
        match result {
            Ok(fully_published) => fully_published,
            Err(error) => {
                self.retirement_retry = error.code() == ProjectSessionErrorCode::Busy;
                false
            }
        }
    }
}

impl RecoveryProject {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn accepted_cursor(&mut self, to: ProjectEditCursor) {
        self.retirement_retry = true;
        let now = self.now_ms();
        if to.session != self.edit_session {
            self.last_error = Some("恢复调度收到其它编辑会话的回执".into());
            return;
        }
        // Covered/duplicate receipts still trigger original-source retirement
        // proof, but cannot rewind a newer saved or recovery-synced prefix.
        self.scheduler.observed_edit_seq = self.scheduler.observed_edit_seq.max(to.seq);
        self.advance_observed(now);
    }

    fn advance_observed(&mut self, now_ms: u64) {
        if !self.scheduler.advance_observed(now_ms) {
            self.last_error = Some("恢复调度的编辑或保存序列不连续".into());
        }
    }

    fn published(&mut self, through: ProjectEditCursor) {
        if through.session != self.edit_session {
            return;
        }
        self.retirement_retry = true;
        // Only an actual publication receipt can supply this prefix. If an
        // external caller's accepted range is still catching up, retain the
        // receipt until its prefix fits instead of discarding it or resetting.
        self.scheduler.observed_edit_seq = self.scheduler.observed_edit_seq.max(through.seq);
        self.scheduler.observed_published_seq = Some(
            self.scheduler
                .observed_published_seq
                .unwrap_or(self.scheduler.saved_through_seq())
                .max(through.seq),
        );
        self.advance_observed(self.now_ms());
    }

    fn tick(&mut self, now_ms: u64) -> Option<String> {
        let mut warning = None;
        if let Some(receipt) = self.tasks.poll() {
            if let Ok(event) = &receipt {
                let mut observation = event.observation.as_ref().map(|capture| {
                    capture.point(
                        cell_project::diagnostics::ProjectPerformanceStage::UiReceiptConsume,
                        None,
                    )
                });
                if let (Some(observation), Ok(synced)) = (&mut observation, &event.result) {
                    observation.set_recovery_cursor(ProjectEditCursor {
                        session: self.edit_session,
                        seq: *synced,
                    });
                }
            }
            self.retirement_retry = true;
            let pending = self.pending_through.take();
            match receipt {
                Ok(RecoveryEvent { through, .. })
                    if through <= self.scheduler.saved_through_seq() => {}
                Ok(RecoveryEvent {
                    through,
                    result: Ok(synced),
                    ..
                }) if synced >= through => {
                    self.scheduler.recovery_synced(through, now_ms);
                    self.last_error = None;
                }
                Ok(RecoveryEvent {
                    through, result, ..
                }) => {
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
        if self.discarded {
            return None;
        }
        self.advance_observed(now_ms);
        if self.tasks.is_pending() || self.pending_through.is_some() {
            return None;
        }
        let through = self.scheduler.take_recovery_due(now_ms)?;
        let session = self.session.clone();
        let epoch = self.edit_session;
        let observation = crate::authoring_diagnostics::bind_capture();
        match self.tasks.dispatch(move || async move {
            let mut flush_observation = observation.as_ref().map(|capture| {
                capture.span(
                    cell_project::diagnostics::ProjectPerformanceStage::UiRecoveryFlush,
                    None,
                )
            });
            let result = session.flush_session_recovery().await;
            if let (Some(observation), Ok(synced)) = (&mut flush_observation, &result) {
                // Use the actual returned prefix, which may exceed the scheduled ticket.
                observation.set_recovery_cursor(ProjectEditCursor {
                    session: epoch,
                    seq: *synced,
                });
            }
            RecoveryEvent {
                through,
                result,
                observation,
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
            || self.scheduler.has_observation_work()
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
        if self.discarded {
            return true;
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

#[cfg(test)]
pub(crate) struct RecoveryDrainObservation {
    pub(crate) project: ProjectId,
    pub(crate) edit_session: ProjectEditSessionId,
    pub(crate) task_host_pending: bool,
    pub(crate) pending_through: Option<u64>,
    pub(crate) observation_catchup_pending: bool,
    pub(crate) retired: bool,
    pub(crate) retirement_retry: bool,
    pub(crate) latest_edit_seq: u64,
    pub(crate) recovery_synced_seq: u64,
    pub(crate) saved_through_seq: u64,
    pub(crate) observed_edit_seq: u64,
    pub(crate) observed_published_seq: Option<u64>,
}

#[cfg(test)]
impl std::fmt::Debug for RecoveryDrainObservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveryDrainObservation")
            .field("project", &self.project)
            .field("edit_session", &self.edit_session)
            .field("task_host_pending", &self.task_host_pending)
            .field("pending_through", &self.pending_through)
            .field(
                "observation_catchup_pending",
                &self.observation_catchup_pending,
            )
            .field("retired", &self.retired)
            .field("retirement_retry", &self.retirement_retry)
            .field("latest_edit_seq", &self.latest_edit_seq)
            .field("recovery_synced_seq", &self.recovery_synced_seq)
            .field("saved_through_seq", &self.saved_through_seq)
            .field("observed_edit_seq", &self.observed_edit_seq)
            .field("observed_published_seq", &self.observed_published_seq)
            .finish()
    }
}

struct PendingRestoreObservation {
    project: ProjectId,
    source: ProjectSessionHandle,
    report: cell_project::session_recovery::RecoveryRestoreReport,
    expected_cursor: ProjectEditCursor,
}

#[derive(Default)]
pub(crate) struct SessionRecoveryHost {
    projects: Vec<RecoveryProject>,
    bindings: Vec<RecoveryBinding>,
    pending_restores: Vec<PendingRestoreObservation>,
    #[cfg(test)]
    background_publication_held: bool,
}

impl SessionRecoveryHost {
    /// Isolate tests of unsaved author state from independent autosave timing.
    /// Recovery work and explicit saves still use their original paths.
    #[cfg(test)]
    pub(crate) fn hold_background_publication_for_test(&mut self, hold: bool) {
        self.background_publication_held = hold;
    }

    #[cfg(test)]
    pub(crate) fn background_publication_held_for_test(&self) -> bool {
        self.background_publication_held
    }

    /// Host-owned recovery tasks can contend with a newly wrapped provider.
    /// This only delays admission; it does not equate their Session identities.
    pub(crate) fn has_pending_io(&self) -> bool {
        !self.pending_restores.is_empty()
            || self
                .projects
                .iter()
                .any(|state| state.tasks.is_pending() || state.pending_through.is_some())
    }

    /// Exact-source recovery work may briefly own the resource mutex while
    /// freezing or acknowledging its batch. Dirty state/timers are not work.
    pub(crate) fn source_operation_in_flight(&self, source: &ProjectSessionHandle) -> bool {
        self.pending_restores
            .iter()
            .any(|pending| ProjectSessionHandle::ptr_eq(&pending.source, source))
            || self.projects.iter().any(|state| {
                ProjectSessionHandle::ptr_eq(&state.session, source) && state.tasks.is_pending()
            })
    }

    /// A trusted binding may reattach the same original provider. Late accepted
    /// receipts never activate it; keep its scheduler and outstanding tasks intact.
    pub(crate) fn activate(&mut self, source: &ProjectSessionHandle) {
        let project = source.manifest().project_id;
        if let Some(binding) = self.bindings.iter_mut().find(|binding| {
            binding.project == project && ProjectSessionHandle::ptr_eq(&binding.session, source)
        }) {
            binding.retired = false;
            binding.retirement_retry = false;
            binding.epoch = source
                .edit_cursor()
                .ok()
                .map(|cursor| cursor.session)
                .or(binding.epoch);
        } else if !self.projects.iter().any(|state| {
            state.project == project
                && !state.discarded
                && ProjectSessionHandle::ptr_eq(&state.session, source)
        }) {
            self.bindings.push(RecoveryBinding {
                project,
                epoch: source.edit_cursor().ok().map(|cursor| cursor.session),
                session: source.clone(),
                retired: false,
                retirement_retry: false,
            });
        }
        for state in &mut self.projects {
            if state.project == project
                && !state.discarded
                && ProjectSessionHandle::ptr_eq(&state.session, source)
            {
                state.retired = false;
                state.retirement_retry = false;
            }
        }
    }

    /// Only a successful capability probe proving no Session authority may
    /// remove an unclassified binding. Never discard an existing receipt owner.
    pub(crate) fn forget_published_binding(&mut self, source: &ProjectSessionHandle) {
        self.bindings
            .retain(|binding| !ProjectSessionHandle::ptr_eq(&binding.session, source));
    }

    /// Detach only the exact original provider. Core validates its complete
    /// project/edit-session/cursor identity before its final reference is removed.
    pub(crate) fn retire(&mut self, source: &ProjectSessionHandle) {
        let project = source.manifest().project_id;
        for binding in &mut self.bindings {
            if binding.project == project && ProjectSessionHandle::ptr_eq(&binding.session, source)
            {
                binding.retired = true;
                binding.retirement_retry = true;
            }
        }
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
        self.bindings.retain_mut(|binding| !binding.try_retire());
    }

    pub(crate) fn take_save_due(
        &mut self,
        project: ProjectId,
        interaction_active: bool,
    ) -> Option<(ProjectSessionHandle, ProjectEditCursor)> {
        #[cfg(test)]
        if self.background_publication_held {
            return None;
        }
        let state = self
            .projects
            .iter_mut()
            .find(|state| state.project == project && !state.retired)?;
        state.advance_observed(state.now_ms());
        if state.scheduler.has_observation_work() {
            return None;
        }
        let now_ms = state.now_ms();
        let through = state.scheduler.take_save_due(now_ms, interaction_active)?;
        Some((
            state.session.clone(),
            ProjectEditCursor {
                session: state.edit_session,
                seq: through,
            },
        ))
    }
    pub(crate) fn save_failed(&mut self, project: ProjectId, cursor: ProjectEditCursor) {
        if let Some(state) = self
            .projects
            .iter_mut()
            .find(|state| state.project == project && state.edit_session == cursor.session)
        {
            let now_ms = state.now_ms();
            state.scheduler.save_failed(cursor.seq, now_ms);
        }
    }
    pub(crate) fn restored(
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
        let retired = self.bindings.iter().any(|binding| {
            binding.retired
                && binding.project == project
                && ProjectSessionHandle::ptr_eq(&binding.session, &session)
        });
        let original_source = session.clone();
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
                retired,
                retirement_retry: retired,
                discarded: false,
            });
        }
        // Transfer the reference only after the receipt-backed owner exists.
        self.bindings.retain(|binding| {
            binding.project != project
                || !ProjectSessionHandle::ptr_eq(&binding.session, &original_source)
        });
        self.retry_retirements();
        Ok(())
    }
    /// A real Applied discard retires only the previous author epoch. Its in-flight
    /// recovery result remains owned and polled before scheduler bookkeeping leaves.
    pub(crate) fn discarded(
        &mut self,
        project: ProjectId,
        source: &ProjectSessionHandle,
        result: &cell_project::ProjectSessionDiscardResult,
    ) -> Result<(), String> {
        if result.command.status != cell_project::ProjectCommandStatus::Applied {
            return Ok(());
        }
        if source.manifest().project_id != project
            || result.from.session == result.to.session
            || result.to.seq != 0
        {
            return Err("正式放弃结果与原 Session 的新作者身份不一致".into());
        }
        let observed = match source.edit_cursor() {
            Ok(cursor) => Some(cursor.session),
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => None,
            Err(error) => return Err(error.to_string()),
        };
        for state in &mut self.projects {
            if state.project == project
                && state.edit_session == result.from.session
                && ProjectSessionHandle::ptr_eq(&state.session, source)
            {
                state.discarded = true;
                state.retired = true;
                state.retirement_retry = true;
            }
        }
        self.pending_restores.retain(|pending| {
            !ProjectSessionHandle::ptr_eq(&pending.source, source)
                || pending.expected_cursor.session != result.from.session
        });
        self.retry_retirements();
        self.activate(source);
        // The typed Applied receipt proves the retired epoch even while a
        // separate read temporarily owns Core. Cache identity only, never a
        // saved/recovery prefix, and do not overwrite a newer known epoch.
        for binding in &mut self.bindings {
            if ProjectSessionHandle::ptr_eq(&binding.session, source) {
                if let Some(epoch) = observed {
                    binding.epoch = Some(epoch);
                } else if binding.epoch.is_none() || binding.epoch == Some(result.from.session) {
                    binding.epoch = Some(result.to.session);
                }
            }
        }
        Ok(())
    }

    /// Restore acknowledgment may arrive after a legitimate accepted suffix. Core's
    /// exact lifecycle query supplies current prefixes; the old report never rewinds
    /// another epoch or an already running recovery receipt.
    pub(crate) fn restored_exact(
        &mut self,
        project: ProjectId,
        source: ProjectSessionHandle,
        report: &cell_project::session_recovery::RecoveryRestoreReport,
        expected_cursor: ProjectEditCursor,
    ) -> Result<(), String> {
        if source.manifest().project_id != project
            || report.restored_through_seq != expected_cursor.seq
        {
            return Err("恢复回执与完整原来源身份不一致".into());
        }
        let observation = (|| {
            let cursor = source.edit_cursor()?;
            if cursor.session != expected_cursor.session || cursor.seq < expected_cursor.seq {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::InvalidTarget,
                    "observe restored receipt",
                    "restore belongs to another author epoch",
                ));
            }
            let revision =
                cell_project::ProjectRevision::new(source.current_explorer_snapshot()?.generation);
            source
                .query_session_lifecycle(project, revision, cursor)
                .map(|status| (cursor, status))
        })();
        let (cursor, status) = match observation {
            Ok(observed) => observed,
            Err(error)
                if matches!(
                    error.code(),
                    ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::RevisionConflict
                ) =>
            {
                if !self.pending_restores.iter().any(|pending| {
                    ProjectSessionHandle::ptr_eq(&pending.source, &source)
                        && pending.expected_cursor == expected_cursor
                }) {
                    self.pending_restores.push(PendingRestoreObservation {
                        project,
                        source,
                        report: *report,
                        expected_cursor,
                    });
                }
                return Ok(());
            }
            Err(error) => return Err(error.to_string()),
        };
        if status.saved_through.session != cursor.session
            || status.recovery_synced.session != cursor.session
            || status.saved_through.seq < report.saved_through_seq
            || status.recovery_synced.seq < report.recovery_synced_seq
        {
            return Err("Core 恢复或保存前缀与恢复回执不一致".into());
        }
        if let Some(state) = self.projects.iter_mut().find(|state| {
            state.edit_session == cursor.session
                && ProjectSessionHandle::ptr_eq(&state.session, &source)
        }) && (state.tasks.is_pending() || state.pending_through.is_some())
        {
            state.scheduler.observed_edit_seq = state.scheduler.observed_edit_seq.max(cursor.seq);
            state.scheduler.observed_published_seq = Some(
                state
                    .scheduler
                    .observed_published_seq
                    .unwrap_or(0)
                    .max(status.saved_through.seq),
            );
            state.advance_observed(state.now_ms());
            return Ok(());
        }
        let actual = cell_project::session_recovery::RecoveryRestoreReport {
            restored_through_seq: cursor.seq,
            saved_through_seq: status.saved_through.seq,
            recovery_synced_seq: status.recovery_synced.seq,
            ..*report
        };
        self.restored(project, source, &actual)
    }

    pub(crate) fn accepted(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        result: &ProjectSessionEditResult,
    ) {
        self.accepted_edge(project, session, result.status, result.from, result.to);
    }

    pub(crate) fn accepted_receipt(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        result: &cell_project::ProjectSessionEditReceipt,
    ) {
        self.accepted_edge(project, session, result.status, result.from, result.to);
    }

    fn accepted_edge(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        status: cell_project::ProjectSessionEditStatus,
        from: ProjectEditCursor,
        to: ProjectEditCursor,
    ) {
        if session.manifest().project_id != project
            || status != cell_project::ProjectSessionEditStatus::AcceptedInSession
            || from.session != to.session
            || from.seq > to.seq
        {
            return;
        }
        if self.bindings.iter().any(|binding| {
            ProjectSessionHandle::ptr_eq(&binding.session, &session)
                && binding.epoch.is_some_and(|epoch| epoch != to.session)
        }) || self.projects.iter().any(|state| {
            !state.discarded
                && !state.retired
                && ProjectSessionHandle::ptr_eq(&state.session, &session)
                && state.edit_session != to.session
        }) {
            // Trusted activation/confirmed lifecycle selected this epoch; a Busy
            // current cursor must not let an old late receipt recreate its clock.
            return;
        }
        if session
            .edit_cursor()
            .is_ok_and(|cursor| cursor.session != to.session)
        {
            // Core has already installed another formal epoch. A late accepted
            // receipt is consumed, never reconstructed as current recovery work.
            return;
        }
        if let Some(project_state) = self.projects.iter_mut().find(|state| {
            state.project == project
                && state.edit_session == to.session
                && ProjectSessionHandle::ptr_eq(&state.session, &session)
        }) {
            project_state.accepted_cursor(to);
            self.bindings.retain(|binding| {
                binding.project != project
                    || !ProjectSessionHandle::ptr_eq(&binding.session, &session)
            });
            self.retry_retirements();
            return;
        }
        let retired = self.bindings.iter().any(|binding| {
            binding.retired
                && binding.project == project
                && ProjectSessionHandle::ptr_eq(&binding.session, &session)
        });
        let original_source = session.clone();
        let mut state = RecoveryProject {
            project,
            edit_session: to.session,
            session,
            // An accepted receipt proves its cursor, not that earlier edits
            // were saved/synced. Only restore/publication/flush may confirm them.
            scheduler: SessionAutosaveScheduler::new(AutosavePolicy::default()),
            tasks: ProjectTaskHost::new(),
            pending_through: None,
            started: Instant::now(),
            last_error: None,
            retired,
            retirement_retry: retired,
            discarded: false,
        };
        state.accepted_cursor(to);
        self.projects.push(state);
        self.bindings.retain(|binding| {
            binding.project != project
                || !ProjectSessionHandle::ptr_eq(&binding.session, &original_source)
        });
        self.retry_retirements();
    }

    pub(crate) fn published(
        &mut self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        through: ProjectEditCursor,
    ) {
        if session.manifest().project_id != project {
            return;
        }
        for binding in &mut self.bindings {
            if binding.project == project && ProjectSessionHandle::ptr_eq(&binding.session, session)
            {
                binding.retirement_retry = true;
            }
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

    fn retry_restore_observations(&mut self) -> Option<String> {
        let pending = std::mem::take(&mut self.pending_restores);
        let mut warning = None;
        for pending in pending {
            if let Err(error) = self.restored_exact(
                pending.project,
                pending.source.clone(),
                &pending.report,
                pending.expected_cursor,
            ) {
                // This is a retained formal receipt, not a retryable restore.
                // Failed readonly classification never discards its source/proof.
                self.pending_restores.push(pending);
                warning = Some(error);
            }
        }
        warning
    }

    /// The Host must consume the original publication receipt before reopening
    /// this maintenance lane. Do not poll/drop an older queued recovery result
    /// while Save is pending: only its actual same-source SavedThrough receipt
    /// can supersede a covered recovery ticket. Uncovered errors stay errors.
    pub(crate) fn tick_with_publication(
        &mut self,
        current_project: Option<ProjectId>,
        publication_pending: bool,
    ) -> Option<String> {
        if publication_pending {
            return None;
        }
        self.tick(current_project)
    }

    pub(crate) fn tick(&mut self, _current_project: Option<ProjectId>) -> Option<String> {
        let mut warning = None;
        for state in &mut self.projects {
            if let Some(error) = state.tick(state.now_ms()) {
                warning = Some(error);
            }
        }
        warning = self.retry_restore_observations().or(warning);
        // Project IDs are not binding identities. Only retire(exact_source)
        // may request removal, and a consumed receipt merely triggers proof.
        self.retry_retirements();
        warning
    }

    #[cfg(test)]
    pub(crate) fn tick_after_for_test(&mut self, elapsed_ms: u64) -> Option<String> {
        let mut warning = None;
        for state in &mut self.projects {
            if let Some(error) = state.tick(elapsed_ms) {
                warning = Some(error);
            }
        }
        warning = self.retry_restore_observations().or(warning);
        self.retry_retirements();
        warning
    }

    pub(crate) fn has_work(&self) -> bool {
        !self.pending_restores.is_empty()
            || self.projects.iter().any(RecoveryProject::has_work)
            || self
                .bindings
                .iter()
                .any(|binding| binding.retired && binding.retirement_retry)
    }

    #[cfg(test)]
    pub(crate) fn owns_source_for_test(&self, source: &ProjectSessionHandle) -> bool {
        self.projects
            .iter()
            .any(|state| ProjectSessionHandle::ptr_eq(&state.session, source))
            || self
                .bindings
                .iter()
                .any(|binding| ProjectSessionHandle::ptr_eq(&binding.session, source))
    }

    /// Observe all original-source records without cloning their authority handles.
    /// No record means no recovery owner, never a saved or synced baseline.
    #[cfg(test)]
    pub(crate) fn drain_observations_for_test(&self) -> Vec<RecoveryDrainObservation> {
        self.projects
            .iter()
            .map(|state| RecoveryDrainObservation {
                project: state.project,
                edit_session: state.edit_session,
                task_host_pending: state.tasks.is_pending(),
                pending_through: state.pending_through,
                observation_catchup_pending: state.scheduler.has_observation_work(),
                retired: state.retired,
                retirement_retry: state.retirement_retry,
                latest_edit_seq: state.scheduler.latest_edit_seq(),
                recovery_synced_seq: state.scheduler.recovery_synced_seq(),
                saved_through_seq: state.scheduler.saved_through_seq(),
                observed_edit_seq: state.scheduler.observed_edit_seq,
                observed_published_seq: state.scheduler.observed_published_seq,
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn synced_seq(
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod accepted_ordering_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCommandStatus, ProjectCreateRequest,
        ProjectLocator, ProjectStoreProvider,
    };
    use std::{sync::Arc, time::Duration};

    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, SessionRecoveryHost) {
        let root =
            std::path::Path::new("/Volumes/App/codex/Cell-editor-cli/c4/c4b/shared-recovery-tests");
        std::fs::create_dir_all(root).unwrap();
        let temporary = tempfile::Builder::new()
            .prefix("accepted-ordering-")
            .tempdir_in(root)
            .unwrap();
        let source = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Accepted ordering".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temporary.path().join("ordering.cell"),
                    )),
                }),
        )
        .unwrap();
        (temporary, source, SessionRecoveryHost::default())
    }

    fn accept(source: &ProjectSessionHandle) -> ProjectSessionEditResult {
        let cursor = source.edit_cursor().unwrap();
        let published = cell_project::ProjectRevision::new(
            source.current_explorer_snapshot().unwrap().generation,
        );
        let receipt = pollster::block_on(source.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::CreateCheckpoint {
                message: "Real ordering checkpoint".into(),
            },
            "Real ordering checkpoint".into(),
            published,
            cursor,
        ))
        .unwrap();
        assert_eq!(
            receipt.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(receipt.from, cursor);
        assert_eq!(receipt.to.seq, cursor.seq + 1);
        assert_eq!(receipt.to.session, cursor.session);
        assert_eq!(receipt.published_revision, published);
        assert_eq!(source.edit_cursor().unwrap(), receipt.to);
        assert_eq!(source.history_state().unwrap(), receipt.history);
        assert_eq!(
            source.current_explorer_snapshot().unwrap().generation,
            published.value()
        );
        receipt
    }

    fn flush(host: &mut SessionRecoveryHost, source: &ProjectSessionHandle) {
        let project = source.manifest().project_id;
        let cursor = source.edit_cursor().unwrap();
        let published = source.current_explorer_snapshot().unwrap().generation;
        let history = source.history_state().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut now_ms = 1000;
        while host
            .synced_seq(project, cursor.session)
            .is_none_or(|seq| seq < cursor.seq)
        {
            assert!(host.tick_after_for_test(now_ms).is_none());
            now_ms += AutosavePolicy::default().recovery_flush_ms;
            assert!(
                Instant::now() < deadline,
                "the real original recovery log did not sync"
            );
            std::thread::yield_now();
        }
        let candidates = pollster::block_on(source.recovery_candidates()).unwrap();
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate.session == cursor.session
                    && candidate.last_seq == cursor.seq
                    && candidate.base_matches_current_head),
            "{candidates:?}"
        );
        assert_eq!(source.edit_cursor().unwrap(), cursor);
        assert_eq!(source.history_state().unwrap(), history);
        assert_eq!(
            source.current_explorer_snapshot().unwrap().generation,
            published
        );
    }

    #[test]
    fn covered_receipt_preserves_synced_prefix_and_legitimate_unsynced_tail() {
        let (_temporary, source, mut host) = fixture();
        let project = source.manifest().project_id;
        let first = accept(&source);
        host.accepted(project, source.clone(), &first);
        let second = accept(&source);
        host.accepted(project, source.clone(), &second);
        flush(&mut host, &source);
        let tail = accept(&source);
        host.accepted(project, source.clone(), &tail);
        host.accepted(project, source.clone(), &first);
        let state = &host.projects[0];
        assert_eq!(state.scheduler.latest_edit_seq(), tail.to.seq);
        assert_eq!(state.scheduler.recovery_synced_seq(), second.to.seq);
        assert_eq!(state.scheduler.saved_through_seq(), 0);
        assert!(host.has_work());
        assert!(!source.session_is_fully_published(project, tail.to).unwrap());
        flush(&mut host, &source);
        assert_eq!(host.synced_seq(project, tail.to.session), Some(tail.to.seq));
        assert_eq!(host.projects[0].scheduler.saved_through_seq(), 0);
    }

    #[test]
    fn publication_hold_keeps_real_recovery_flush_and_save_ticket_intact() {
        let (_temporary, source, mut host) = fixture();
        let project = source.manifest().project_id;
        let receipt = accept(&source);
        host.accepted(project, source.clone(), &receipt);
        let published = source.current_explorer_snapshot().unwrap().generation;
        let cursor = source.edit_cursor().unwrap();
        let history = source.history_state().unwrap();
        host.hold_background_publication_for_test(true);
        // Advance only this test's scheduler so publication is definitely due.
        // The hold must leave the real recovery task and its receipt untouched.
        host.projects[0].started = Instant::now() - Duration::from_secs(60);
        assert!(host.take_save_due(project, false).is_none());
        flush(&mut host, &source);
        assert_eq!(source.edit_cursor().unwrap(), cursor);
        assert_eq!(source.history_state().unwrap(), history);
        assert_eq!(
            source.current_explorer_snapshot().unwrap().generation,
            published
        );
        assert_eq!(host.projects[0].scheduler.saved_through_seq(), 0);
        host.hold_background_publication_for_test(false);
        let (actual_source, through) = host.take_save_due(project, false).unwrap();
        assert!(ProjectSessionHandle::ptr_eq(&actual_source, &source));
        assert_eq!(through, receipt.to);
        assert!(host.take_save_due(project, false).is_none());
    }

    #[test]
    fn forward_gap_keeps_original_recovery_flight_and_save_ticket() {
        let (_temporary, source, mut host) = fixture();
        let project = source.manifest().project_id;
        let first = accept(&source);
        host.accepted(project, source.clone(), &first);
        let (sender, completion) = std::sync::mpsc::channel();
        host.projects[0]
            .tasks
            .set_completion_waker(Some(Arc::new(move || {
                let _ = sender.send(());
            })));
        assert!(host.tick_after_for_test(300).is_none());
        // Wait for the original immutable flush acknowledgment to leave Core's
        // mutex, but keep its queued Host receipt unconsumed during later edits.
        completion.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(host.projects[0].tasks.is_pending());
        assert_eq!(host.projects[0].pending_through, Some(first.to.seq));
        let now = host.projects[0].now_ms();
        assert_eq!(
            host.projects[0].scheduler.take_save_due(now + 5000, false),
            Some(first.to.seq)
        );
        let _second = accept(&source);
        let third = accept(&source);
        host.accepted(project, source.clone(), &third);
        let state = &mut host.projects[0];
        assert_eq!(state.pending_through, Some(first.to.seq));
        assert_eq!(state.scheduler.latest_edit_seq(), third.to.seq);
        assert_eq!(state.scheduler.recovery_synced_seq(), 0);
        assert_eq!(state.scheduler.saved_through_seq(), 0);
        assert_eq!(state.scheduler.take_recovery_due(now + 6000), None);
        assert_eq!(state.scheduler.take_save_due(now + 6000, false), None);
        assert!(
            state.scheduler.save_failed(first.to.seq, now + 6000),
            "the original frozen save ticket must still be recognized"
        );
        flush(&mut host, &source);
        assert_eq!(host.projects[0].scheduler.latest_edit_seq(), third.to.seq);
        assert_eq!(host.projects[0].scheduler.saved_through_seq(), 0);
    }

    #[test]
    fn first_observed_external_gap_does_not_claim_prior_edits_are_clean() {
        let (_temporary, source, mut host) = fixture();
        let project = source.manifest().project_id;
        let _first = accept(&source);
        let _second = accept(&source);
        let third = accept(&source);
        host.accepted(project, source.clone(), &third);
        let state = &host.projects[0];
        assert_eq!(state.scheduler.latest_edit_seq(), third.to.seq);
        assert_eq!(state.scheduler.saved_through_seq(), 0);
        assert_eq!(state.scheduler.recovery_synced_seq(), 0);
        assert!(host.has_work());
        flush(&mut host, &source);
        assert_eq!(host.projects[0].scheduler.saved_through_seq(), 0);
        assert!(
            !source
                .session_is_fully_published(project, third.to)
                .unwrap()
        );
    }

    #[test]
    fn large_external_gap_is_bounded_and_retains_actual_publication_until_caught_up() {
        let (_temporary, source, mut host) = fixture();
        let project = source.manifest().project_id;
        let mut last = accept(&source);
        for _ in 0..(MAX_ACCEPTED_STEPS_PER_TICK * 3) {
            last = accept(&source);
        }
        host.accepted(project, source.clone(), &last);
        assert_eq!(
            host.projects[0].scheduler.latest_edit_seq(),
            MAX_ACCEPTED_STEPS_PER_TICK as u64
        );
        assert_eq!(host.projects[0].scheduler.observed_edit_seq, last.to.seq);
        assert_eq!(host.projects[0].scheduler.saved_through_seq(), 0);
        assert_eq!(host.projects[0].scheduler.recovery_synced_seq(), 0);
        assert!(host.take_save_due(project, false).is_none());
        assert_eq!(
            host.projects[0].scheduler.latest_edit_seq(),
            (MAX_ACCEPTED_STEPS_PER_TICK * 2) as u64
        );
        let published = cell_project::ProjectRevision::new(
            source.current_explorer_snapshot().unwrap().generation,
        );
        let saved = pollster::block_on(source.save_all_session_edits(
            cell_id::SystemIdGenerator.generate(),
            "Publish real external prefix".into(),
            published,
            last.to,
        ))
        .unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, last.to);
        host.published(project, &source, saved.saved_through);
        assert_eq!(
            host.projects[0].scheduler.observed_published_seq,
            Some(last.to.seq)
        );
        assert_eq!(host.projects[0].scheduler.saved_through_seq(), 0);
        assert!(host.has_work());
        assert!(host.tick_after_for_test(1000).is_none());
        let state = &host.projects[0];
        assert_eq!(state.scheduler.latest_edit_seq(), last.to.seq);
        assert_eq!(state.scheduler.saved_through_seq(), last.to.seq);
        assert_eq!(state.scheduler.recovery_synced_seq(), last.to.seq);
        assert_eq!(state.scheduler.observed_published_seq, None);
        assert!(!host.has_work());
        assert!(source.session_is_fully_published(project, last.to).unwrap());
        eprintln!(
            "bounded external ordering: real_seq={} batch={} actual_saved_through={} fully_published=true",
            last.to.seq, MAX_ACCEPTED_STEPS_PER_TICK, saved.saved_through.seq
        );
    }
}
