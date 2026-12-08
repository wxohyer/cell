//! Formal-port stub tests, independent of Controller/editor/author-body fixtures.
use super::*;
use cell_id::IdGeneratorExt;
use cell_project::{
    ProjectCommand, ProjectCommandResult, ProjectExplorerSnapshot, ProjectHistoryState,
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionEditStatus,
    ProjectSessionExternalPort, ProjectSessionFuture, ProjectSessionQueryPort,
};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

#[derive(Clone, Copy)]
enum ProofReply {
    Published(bool),
    Error(ProjectSessionErrorCode),
}

fn unsupported(operation: &'static str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::Unsupported,
        operation,
        "retirement stub does not read or write author bodies",
    )
}

struct RecoveryGate {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl RecoveryGate {
    fn ready() -> Self {
        Self {
            state: Mutex::new((false, true)),
            changed: Condvar::new(),
        }
    }
    fn hold(&self) {
        *self.state.lock().unwrap() = (false, false);
    }
    fn enter(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.changed.notify_all();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }
    fn wait_entered(&self) {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |state| !state.0)
            .unwrap();
        assert!(state.0, "recovery worker did not enter the original source");
    }
    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

struct ReleaseGate(Arc<RecoveryGate>);
impl Drop for ReleaseGate {
    fn drop(&mut self) {
        self.0.release();
    }
}

struct ProofPort {
    manifest: db::ProjectManifest,
    cursor: Mutex<ProjectEditCursor>,
    cursor_error: Mutex<Option<ProjectSessionErrorCode>>,
    reply: Mutex<ProofReply>,
    proofs: Mutex<Vec<(ProjectId, ProjectEditCursor)>>,
    flushes: AtomicUsize,
    flush_error: Mutex<Option<ProjectSessionPortError>>,
    gate: Arc<RecoveryGate>,
}

impl ProofPort {
    fn new(manifest: db::ProjectManifest, cursor: ProjectEditCursor) -> Self {
        Self {
            manifest,
            cursor: Mutex::new(cursor),
            cursor_error: Mutex::new(None),
            reply: Mutex::new(ProofReply::Published(false)),
            proofs: Mutex::new(Vec::new()),
            flushes: AtomicUsize::new(0),
            flush_error: Mutex::new(None),
            gate: Arc::new(RecoveryGate::ready()),
        }
    }
    fn proof_count(&self) -> usize {
        self.proofs.lock().unwrap().len()
    }
}

impl ProjectSessionQueryPort for ProofPort {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(ProjectHistoryState::default())
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        Err(unsupported("test catalog"))
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(ProjectExplorerSnapshot {
            project_id: self.manifest.project_id,
            generation: 0,
            entries: Vec::new(),
        })
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        Ok(Some(*self.cursor.lock().unwrap()))
    }
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        if let Some(code) = *self.cursor_error.lock().unwrap() {
            return Err(ProjectSessionPortError::new(
                code,
                "test observed cursor",
                "original source cursor is unavailable",
            ));
        }
        Ok(*self.cursor.lock().unwrap())
    }
    fn query_session_lifecycle(
        &self,
        project: ProjectId,
        revision: cell_project::ProjectRevision,
        expected: ProjectEditCursor,
    ) -> Result<cell_project::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        let actual = self.edit_cursor()?;
        if project != self.manifest.project_id
            || revision != cell_project::ProjectRevision::INITIAL
            || actual != expected
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "test lifecycle proof",
                "complete source changed",
            ));
        }
        let published = match *self.reply.lock().unwrap() {
            ProofReply::Published(published) => published,
            ProofReply::Error(code) => {
                return Err(ProjectSessionPortError::new(
                    code,
                    "test lifecycle proof",
                    "proof currently unavailable",
                ));
            }
        };
        Ok(cell_project::ProjectSessionLifecycleStatus {
            project,
            published_revision: revision,
            cursor: actual,
            saved_through: ProjectEditCursor {
                seq: if published { actual.seq } else { 0 },
                ..actual
            },
            recovery_synced: actual,
            unpublished: !published,
            fully_published: published,
            save_in_flight: false,
            publication_uncertain: false,
            recovery_required: false,
        })
    }
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.proofs.lock().unwrap().push((project, expected));
        if project != self.manifest().project_id || expected != *self.cursor.lock().unwrap() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "test publication proof",
                "complete source cursor or project does not match",
            ));
        }
        match *self.reply.lock().unwrap() {
            ProofReply::Published(value) => Ok(value),
            ProofReply::Error(code) => Err(ProjectSessionPortError::new(
                code,
                "test publication proof",
                "original source proof is unavailable",
            )),
        }
    }
}

impl ProjectSessionCommandPort for ProofPort {
    fn execute_command<'a>(
        &'a self,
        _command: ProjectCommand,
        _label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async { Err(unsupported("test author write")) })
    }
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.flushes.fetch_add(1, Ordering::SeqCst);
        let gate = self.gate.clone();
        let through = self.cursor.lock().unwrap().seq;
        let error = self.flush_error.lock().unwrap().clone();
        Box::pin(async move {
            gate.enter();
            if let Some(error) = error {
                return Err(error);
            }
            Ok(through)
        })
    }
}

impl ProjectSessionAdapterPort for ProofPort {
    fn register_domain_adapter(
        &self,
        _adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        Err(unsupported("test adapter registration"))
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(0)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(Vec::new())
    }
}

impl ProjectSessionExternalPort for ProofPort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Err(unsupported("test external write")) })
    }
}

struct Fixture {
    host: SessionRecoveryHost,
    port: Arc<ProofPort>,
    source: ProjectSessionHandle,
    project: ProjectId,
    cursor: ProjectEditCursor,
}

impl Fixture {
    fn new(seq: u64) -> Self {
        let project = cell_id::SystemIdGenerator.generate();
        let cursor = ProjectEditCursor {
            seq,
            session: cell_id::SystemIdGenerator.generate(),
        };
        let port = Arc::new(ProofPort::new(
            db::ProjectManifest::new(project, "Retirement proof source"),
            cursor,
        ));
        let source: ProjectSessionHandle = port.clone();
        let host = SessionRecoveryHost {
            bindings: Vec::new(),
            projects: vec![RecoveryProject {
                project,
                edit_session: cursor.session,
                session: source.clone(),
                scheduler: SessionAutosaveScheduler::from_clean_cursor(
                    AutosavePolicy::default(),
                    seq,
                ),
                tasks: ProjectTaskHost::new(),
                pending_through: None,
                started: Instant::now(),
                last_error: None,
                discarded: false,
                retired: false,
                retirement_retry: false,
            }],
            ..SessionRecoveryHost::default()
        };
        Self {
            host,
            port,
            source,
            project,
            cursor,
        }
    }
    fn recovered_unsaved(&mut self) {
        self.host.projects[0].scheduler = SessionAutosaveScheduler::from_restored(
            AutosavePolicy::default(),
            self.cursor.seq,
            0,
            self.cursor.seq,
            0,
        )
        .unwrap();
    }
}

fn accepted(from: ProjectEditCursor, to: ProjectEditCursor) -> ProjectSessionEditResult {
    ProjectSessionEditResult {
        command_id: cell_id::SystemIdGenerator.generate(),
        status: ProjectSessionEditStatus::AcceptedInSession,
        published_revision: cell_project::ProjectRevision::INITIAL,
        from,
        to,
        changes: Vec::new(),
        history: ProjectHistoryState::default(),
        diagnostics: Vec::new(),
    }
}

#[test]
fn core_true_retires_exact_source_without_using_scheduler_save_prefix() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    let before = Arc::strong_count(&f.port);
    f.host.retire(&f.source);
    assert!(f.host.projects.is_empty());
    assert_eq!(Arc::strong_count(&f.port) + 1, before);
    assert_eq!(*f.port.proofs.lock().unwrap(), vec![(f.project, f.cursor)]);
}

#[test]
fn synced_retired_unsaved_source_stays_retained_without_idle_poll_or_auto_save() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    f.host.projects[0].started = Instant::now() - Duration::from_secs(6);
    f.host.retire(&f.source);
    assert_eq!(f.host.projects.len(), 1);
    assert!(f.host.projects[0].retired);
    assert!(!f.host.has_work());
    assert!(f.host.take_save_due(f.project, false).is_none());
    for _ in 0..3 {
        assert!(f.host.tick(None).is_none());
    }
    assert_eq!(f.port.proof_count(), 1);
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 0);
    f.host.published(f.project, &f.source, f.cursor);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 2);
    assert_eq!(f.port.proof_count(), 2);
    assert_eq!(
        f.host.projects.len(),
        1,
        "scheduler saved is not a Core proof"
    );
    assert!(!f.host.has_work());
}

#[test]
fn unsupported_and_unknown_proofs_keep_original_source_until_explicit_retry() {
    let mut f = Fixture::new(0);
    for code in [
        ProjectSessionErrorCode::Unsupported,
        ProjectSessionErrorCode::RecoveryRequired,
        ProjectSessionErrorCode::Internal,
    ] {
        *f.port.reply.lock().unwrap() = ProofReply::Error(code);
        f.host.retire(&f.source);
        let calls = f.port.proof_count();
        assert!(f.host.tick(None).is_none());
        assert_eq!(f.port.proof_count(), calls);
        assert_eq!(f.host.projects.len(), 1);
        assert!(ProjectSessionHandle::ptr_eq(
            &f.host.projects[0].session,
            &f.source
        ));
        assert!(!f.host.has_work());
    }
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    f.host.retire(&f.source);
    assert!(f.host.projects.is_empty());
}

#[test]
fn same_project_and_edit_session_on_different_pointer_cannot_retire_original() {
    let mut f = Fixture::new(0);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    let other: ProjectSessionHandle = Arc::new(ProofPort::new(f.port.manifest.clone(), f.cursor));
    f.host.retire(&other);
    assert_eq!(f.host.projects.len(), 1);
    assert!(!f.host.projects[0].retired);
    assert_eq!(f.port.proof_count(), 0);
    f.host.retire(&f.source);
    assert!(f.host.projects.is_empty());
}

#[test]
fn observed_agent_cursor_is_used_instead_of_stale_scheduler_cursor() {
    let mut f = Fixture::new(1);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    f.port.cursor.lock().unwrap().seq = 2;
    f.host.retire(&f.source);
    assert!(f.host.projects.is_empty());
    assert_eq!(
        f.port.proofs.lock().unwrap()[0],
        (f.project, ProjectEditCursor { seq: 2, ..f.cursor })
    );
}

#[test]
fn changed_edit_session_is_retained_without_querying_proof_for_another_epoch() {
    let mut f = Fixture::new(1);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    f.port.cursor.lock().unwrap().session = cell_id::SystemIdGenerator.generate();
    f.host.retire(&f.source);
    assert_eq!(f.host.projects.len(), 1);
    assert_eq!(f.port.proof_count(), 0);
    assert!(!f.host.has_work());
}

#[test]
fn busy_proof_keeps_source_and_retries_on_normal_tick_without_a_save() {
    let mut f = Fixture::new(0);
    *f.port.reply.lock().unwrap() = ProofReply::Error(ProjectSessionErrorCode::Busy);
    f.host.retire(&f.source);
    assert_eq!(f.host.projects.len(), 1);
    assert!(f.host.has_work());
    assert_eq!(f.port.proof_count(), 1);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    assert!(f.host.tick(None).is_none());
    assert!(f.host.projects.is_empty());
    assert_eq!(f.port.proof_count(), 2);
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 0);
}

#[test]
fn busy_cursor_read_keeps_source_then_queries_current_cursor_on_normal_tick() {
    let mut f = Fixture::new(0);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    *f.port.cursor_error.lock().unwrap() = Some(ProjectSessionErrorCode::Busy);
    f.host.retire(&f.source);
    assert_eq!(f.host.projects.len(), 1);
    assert!(f.host.has_work());
    assert_eq!(f.port.proof_count(), 0);
    *f.port.cursor_error.lock().unwrap() = None;
    assert!(f.host.tick(None).is_none());
    assert!(f.host.projects.is_empty());
    assert_eq!(f.port.proof_count(), 1);
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 0);
}

#[test]
fn pending_token_blocks_proof_even_when_task_host_reports_idle() {
    let mut f = Fixture::new(0);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    f.host.projects[0].pending_through = Some(0);
    f.host.retire(&f.source);
    assert_eq!(f.host.projects.len(), 1);
    assert_eq!(f.port.proof_count(), 0);
}

#[test]
fn outstanding_worker_and_queued_receipt_are_consumed_before_core_proof_and_drop() {
    let mut f = Fixture::new(1);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    f.host.projects[0].scheduler =
        SessionAutosaveScheduler::from_clean_cursor(AutosavePolicy::default(), 0);
    assert!(f.host.projects[0].scheduler.accepted(1, 0));
    f.port.gate.hold();
    let release = ReleaseGate(f.port.gate.clone());
    let (sender, completion) = std::sync::mpsc::channel();
    f.host.projects[0]
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    assert!(f.host.tick_after_for_test(300).is_none());
    f.port.gate.wait_entered();
    assert!(f.host.source_operation_in_flight(&f.source));
    assert!(f.host.has_pending_io());
    let other = Fixture::new(1);
    assert!(!f.host.source_operation_in_flight(&other.source));
    f.host.retire(&f.source);
    assert_eq!(f.port.proof_count(), 0);
    assert_eq!(f.host.projects[0].pending_through, Some(1));
    assert!(f.host.has_work());
    drop(release);
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    // The worker is done, but its original receipt has not been consumed.
    assert!(f.host.projects[0].tasks.is_pending());
    assert!(f.host.source_operation_in_flight(&f.source));
    assert!(f.host.has_pending_io());
    f.host.retire(&f.source);
    assert_eq!(f.port.proof_count(), 0);
    assert!(f.host.tick(None).is_none());
    assert!(f.host.projects.is_empty());
    assert!(!f.host.source_operation_in_flight(&f.source));
    assert!(!f.host.has_pending_io());
    assert_eq!(f.port.proof_count(), 1);
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
}

#[test]
fn late_accepted_and_publication_events_retry_retired_source_without_rebinding_it() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    f.host.retire(&f.source);
    let later = ProjectEditCursor { seq: 3, ..f.cursor };
    *f.port.cursor.lock().unwrap() = later;
    f.host
        .accepted(f.project, f.source.clone(), &accepted(f.cursor, later));
    assert_eq!(f.port.proof_count(), 2);
    assert_eq!(f.host.projects.len(), 1);
    assert!(f.host.projects[0].retired);
    assert!(f.host.has_work(), "new suffix still needs recovery");
    assert!(f.host.take_save_due(f.project, false).is_none());
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    f.host.published(f.project, &f.source, later);
    assert!(f.host.projects.is_empty());
    assert_eq!(f.port.proof_count(), 3);
}

#[test]
fn project_id_tick_does_not_retire_an_unretired_source_or_replace_false_proof() {
    let mut f = Fixture::new(0);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    assert!(f.host.tick(None).is_none());
    assert_eq!(f.host.projects.len(), 1);
    assert_eq!(f.port.proof_count(), 0);
    f.host.retire(&f.source);
    assert!(f.host.projects.is_empty());
}

#[test]
fn activate_exact_source_keeps_scheduler_and_pending_receipt_but_not_foreign_pointer() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    f.host.projects[0].started = Instant::now() - Duration::from_secs(6);
    f.host.retire(&f.source);
    assert!(f.host.projects[0].retired);
    let other: ProjectSessionHandle = Arc::new(ProofPort::new(f.port.manifest.clone(), f.cursor));
    f.host.activate(&other);
    assert!(f.host.projects[0].retired);
    assert!(f.host.take_save_due(f.project, false).is_none());
    f.host.projects[0].pending_through = Some(2);
    f.host.retire(&f.source);
    assert!(f.host.projects[0].retirement_retry);
    let calls = f.port.proof_count();
    f.host.activate(&f.source);
    assert!(!f.host.projects[0].retired);
    assert!(!f.host.projects[0].retirement_retry);
    assert_eq!(f.host.projects[0].pending_through, Some(2));
    assert_eq!(f.host.projects[0].scheduler.latest_edit_seq(), 2);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 2);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.port.proof_count(), calls);
    assert!(f.host.has_work());
    // The token is deliberately retained above. Once it is consumed, the
    // unchanged active scheduler can issue its normal due save again.
    f.host.projects[0].pending_through = None;
    let (source, through) = f.host.take_save_due(f.project, false).unwrap();
    assert!(ProjectSessionHandle::ptr_eq(&source, &f.source));
    assert_eq!(through, f.cursor);
}

#[test]
fn publication_from_same_project_epoch_foreign_pointer_cannot_ack_retired_original() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    f.host.retire(&f.source);
    *f.port.reply.lock().unwrap() = ProofReply::Published(true);
    let other: ProjectSessionHandle = Arc::new(ProofPort::new(f.port.manifest.clone(), f.cursor));
    f.host.published(f.project, &other, f.cursor);
    assert_eq!(f.host.projects.len(), 1);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.port.proof_count(), 1);
    f.host.published(f.project, &f.source, f.cursor);
    assert!(f.host.projects.is_empty());
    assert_eq!(f.port.proof_count(), 2);
}

#[test]
fn accepted_foreign_pointer_cannot_merge_or_filter_quiet_retired_original() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    f.host.retire(&f.source);
    assert!(!f.host.has_work());
    let later = ProjectEditCursor { seq: 3, ..f.cursor };
    let other: ProjectSessionHandle = Arc::new(ProofPort::new(f.port.manifest.clone(), later));
    f.host
        .accepted(f.project, other.clone(), &accepted(f.cursor, later));
    assert_eq!(f.host.projects.len(), 2);
    assert!(f.host.projects[0].retired);
    assert!(ProjectSessionHandle::ptr_eq(
        &f.host.projects[0].session,
        &f.source
    ));
    assert_eq!(f.host.projects[0].scheduler.latest_edit_seq(), 2);
    assert!(ProjectSessionHandle::ptr_eq(
        &f.host.projects[1].session,
        &other
    ));
    assert_eq!(f.host.projects[1].scheduler.latest_edit_seq(), 3);
    assert_eq!(f.port.proof_count(), 1);
}

#[test]
fn restore_reused_epoch_on_new_provider_keeps_original_and_exact_restore_keeps_token() {
    let mut f = Fixture::new(2);
    f.recovered_unsaved();
    f.host.retire(&f.source);
    let other: ProjectSessionHandle = Arc::new(ProofPort::new(f.port.manifest.clone(), f.cursor));
    let report = cell_project::session_recovery::RecoveryRestoreReport {
        restored_through_seq: 2,
        saved_through_seq: 0,
        recovery_synced_seq: 2,
        frame_count: 2,
        ignored_tail_bytes: 0,
    };
    f.host.restored(f.project, other.clone(), &report).unwrap();
    assert_eq!(f.host.projects.len(), 2);
    assert!(f.host.projects[0].retired);
    assert!(ProjectSessionHandle::ptr_eq(
        &f.host.projects[0].session,
        &f.source
    ));
    assert!(ProjectSessionHandle::ptr_eq(
        &f.host.projects[1].session,
        &other
    ));
    f.host.projects[0].pending_through = Some(2);
    f.host
        .restored(f.project, f.source.clone(), &report)
        .unwrap();
    assert_eq!(f.host.projects.len(), 2);
    assert!(f.host.projects[0].retired);
    assert_eq!(f.host.projects[0].pending_through, Some(2));
    assert_eq!(f.port.proof_count(), 1);
}

#[test]
fn explicit_save_only_polling_flushes_recovery_without_consuming_publication_ticket() {
    let mut f = Fixture::new(1);
    f.host.projects[0].scheduler =
        SessionAutosaveScheduler::from_clean_cursor(AutosavePolicy::default(), 0);
    assert!(f.host.projects[0].scheduler.accepted(1, 0));
    let (sender, completion) = std::sync::mpsc::channel();
    f.host.projects[0]
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    // Recovery polling may run after both timers expire. It must still leave
    // the explicit publication decision to its Host.
    let elapsed = AutosavePolicy::default()
        .idle_ms
        .max(AutosavePolicy::default().recovery_flush_ms)
        + 1;
    assert!(f.host.tick_after_for_test(elapsed).is_none());
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(f.host.has_pending_io());
    assert!(f.host.tick_after_for_test(elapsed + 1).is_none());
    assert!(!f.host.has_pending_io());
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
    let state = &mut f.host.projects[0];
    assert_eq!(state.scheduler.recovery_synced_seq(), 1);
    assert_eq!(state.scheduler.saved_through_seq(), 0);
    assert_eq!(state.scheduler.take_save_due(elapsed + 1, false), Some(1));
    assert!(
        f.host.has_work(),
        "unsaved work is distinct from in-flight I/O"
    );
    assert_eq!(f.port.proof_count(), 0);
}

#[test]
fn confirmed_discard_drains_old_recovery_receipt_and_busy_late_accept_cannot_recreate_epoch() {
    let mut f = Fixture::new(1);
    f.host.projects[0].scheduler = SessionAutosaveScheduler::new(AutosavePolicy::default());
    f.host.accepted(
        f.project,
        f.source.clone(),
        &accepted(ProjectEditCursor { seq: 0, ..f.cursor }, f.cursor),
    );
    f.port.gate.hold();
    let release = ReleaseGate(f.port.gate.clone());
    let (sender, completion) = std::sync::mpsc::channel();
    f.host.projects[0]
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    assert!(f.host.tick_after_for_test(300).is_none());
    f.port.gate.wait_entered();
    let after = ProjectEditCursor {
        session: cell_id::SystemIdGenerator.generate(),
        seq: 0,
    };
    *f.port.cursor.lock().unwrap() = after;
    let discarded = cell_project::ProjectSessionDiscardResult {
        command: ProjectCommandResult {
            command_id: cell_id::SystemIdGenerator.generate(),
            status: cell_project::ProjectCommandStatus::Applied,
            revision: cell_project::ProjectRevision::new(2),
            diff: cell_project::ProjectDiff {
                from_revision: cell_project::ProjectRevision::INITIAL,
                to_revision: cell_project::ProjectRevision::new(2),
                changes: Vec::new(),
                history: Default::default(),
            },
            history: Default::default(),
            diagnostics: Vec::new(),
        },
        from: f.cursor,
        to: after,
    };
    *f.port.cursor_error.lock().unwrap() = Some(ProjectSessionErrorCode::Busy);
    f.host.discarded(f.project, &f.source, &discarded).unwrap();
    assert!(
        f.host.has_pending_io(),
        "confirmed discard does not drop the old running flush"
    );
    assert_eq!(f.host.projects.len(), 1);
    assert!(f.host.projects[0].discarded);
    *f.port.cursor_error.lock().unwrap() = Some(ProjectSessionErrorCode::Busy);
    f.host.accepted(
        f.project,
        f.source.clone(),
        &accepted(ProjectEditCursor { seq: 0, ..f.cursor }, f.cursor),
    );
    assert_eq!(
        f.host.projects.len(),
        1,
        "late old receipt cannot build another clock while current cursor is Busy"
    );
    drop(release);
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    *f.port.cursor_error.lock().unwrap() = None;
    assert!(f.host.tick(None).is_none());
    assert!(
        f.host.projects.is_empty(),
        "old epoch leaves only after its exact recovery result is consumed"
    );
    assert!(!f.host.has_pending_io());
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
}

#[test]
fn busy_restore_observation_keeps_formal_proof_then_retries_only_authority_read() {
    let mut f = Fixture::new(0);
    let restored = ProjectEditCursor { seq: 1, ..f.cursor };
    *f.port.cursor.lock().unwrap() = restored;
    let report = cell_project::session_recovery::RecoveryRestoreReport {
        restored_through_seq: 1,
        saved_through_seq: 0,
        recovery_synced_seq: 1,
        frame_count: 1,
        ignored_tail_bytes: 0,
    };
    *f.port.cursor_error.lock().unwrap() = Some(ProjectSessionErrorCode::Busy);
    f.host
        .restored_exact(f.project, f.source.clone(), &report, restored)
        .unwrap();
    assert_eq!(f.host.pending_restores.len(), 1);
    assert!(f.host.has_pending_io());
    assert!(f.host.tick(None).is_none());
    assert_eq!(
        f.host.pending_restores.len(),
        1,
        "Busy does not duplicate the retained formal proof"
    );
    *f.port.cursor_error.lock().unwrap() = Some(ProjectSessionErrorCode::PermissionDenied);
    assert!(f.host.tick(None).is_some());
    assert_eq!(
        f.host.pending_restores.len(),
        1,
        "failed readonly recheck preserves the exact original source/report"
    );
    *f.port.cursor_error.lock().unwrap() = None;
    assert!(f.host.tick(None).is_none());
    assert!(f.host.pending_restores.is_empty());
    assert_eq!(f.host.projects.len(), 1);
    assert_eq!(f.host.projects[0].edit_session, restored.session);
    assert_eq!(f.host.projects[0].scheduler.latest_edit_seq(), 1);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 1);
    assert_eq!(
        f.port.flushes.load(Ordering::SeqCst),
        0,
        "read classification neither restores again nor publishes"
    );
}

fn recovery_dirty_ticket_fixture() -> Fixture {
    let mut f = Fixture::new(1);
    f.host.projects[0].scheduler =
        SessionAutosaveScheduler::from_clean_cursor(AutosavePolicy::default(), 0);
    assert!(f.host.projects[0].scheduler.accepted(1, 0));
    f
}
fn recovery_completion_signal(f: &Fixture) -> std::sync::mpsc::Receiver<()> {
    let (sender, receiver) = std::sync::mpsc::channel();
    f.host.projects[0]
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    receiver
}
#[test]
fn publication_pending_preserves_queued_recovery_until_exact_saved_prefix_then_recovers_tail() {
    // Formal-port ordering fixture, not a second publisher/backend or an
    // assertion that this stub performs actual Core Save/barrier IO.
    let mut f = recovery_dirty_ticket_fixture();
    let frozen = f.cursor;
    *f.port.flush_error.lock().unwrap() = Some(ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "flush original recovery",
        "arbitrary queued result; never parsed as a pause",
    ));
    f.port.gate.hold();
    let release = ReleaseGate(f.port.gate.clone());
    let completion = recovery_completion_signal(&f);
    assert!(f.host.tick_after_for_test(300).is_none());
    f.port.gate.wait_entered();
    assert_eq!(f.host.projects[0].pending_through, Some(frozen.seq));
    assert!(
        f.host
            .tick_with_publication(Some(f.project), true)
            .is_none()
    );
    // Tail acceptance is independent of the publication consumer gate.
    let tail = ProjectEditCursor { seq: 2, ..f.cursor };
    *f.port.cursor.lock().unwrap() = tail;
    f.host
        .accepted(f.project, f.source.clone(), &accepted(frozen, tail));
    drop(release);
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(f.host.projects[0].tasks.is_pending()); // Completed, not consumed.
    assert!(
        f.host
            .tick_with_publication(Some(f.project), true)
            .is_none()
    );
    assert!(f.host.projects[0].tasks.is_pending());
    assert_eq!(f.host.projects[0].pending_through, Some(1));
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 0);
    // This trusted boundary simulates consumption of the exact original
    // source's formal Save receipt. A label or merely larger integer is not used.
    f.host.published(f.project, &f.source, frozen);
    // The old task already captured its error. A newly due tail task must use
    // the next actual port reply even if OS scheduling spans the250ms timer.
    *f.port.flush_error.lock().unwrap() = None;
    assert!(
        f.host
            .tick_with_publication(Some(f.project), false)
            .is_none()
    );
    let state = &f.host.projects[0];
    assert_ne!(state.pending_through, Some(1));
    let tail_already_pending = state.pending_through == Some(2);
    assert_eq!(state.tasks.is_pending(), tail_already_pending);
    assert_eq!(state.scheduler.saved_through_seq(), 1);
    assert_eq!(state.scheduler.recovery_synced_seq(), 1);
    assert_eq!(state.scheduler.latest_edit_seq(), 2);
    assert!(state.last_error.is_none());
    assert!(
        f.host.has_work(),
        "unpublished/unrecovered tail is not cleared by Save1"
    );
    let due = f.host.projects[0].now_ms() + AutosavePolicy::default().recovery_flush_ms + 1;
    if !tail_already_pending {
        assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
        assert!(f.host.tick_after_for_test(due).is_none());
    }
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(f.host.tick_after_for_test(due + 1).is_none());
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 2);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 2);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 1);
    assert!(
        f.host.has_work(),
        "recovered tail2 is still dirty relative to SavedThrough1"
    );
}
#[test]
fn publication_pending_does_not_start_new_recovery_or_advance_any_frontier() {
    let mut f = recovery_dirty_ticket_fixture();
    f.host.projects[0].started = Instant::now() - Duration::from_secs(1);
    let completion = recovery_completion_signal(&f);
    assert!(
        f.host
            .tick_with_publication(Some(f.project), true)
            .is_none()
    );
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 0);
    assert!(!f.host.projects[0].tasks.is_pending());
    assert_eq!(f.host.projects[0].pending_through, None);
    assert_eq!(f.host.projects[0].scheduler.latest_edit_seq(), 1);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 0);
    assert!(f.host.has_work());
    assert!(
        f.host
            .tick_with_publication(Some(f.project), false)
            .is_none()
    );
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        f.host
            .tick_with_publication(Some(f.project), false)
            .is_none()
    );
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 1);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
}
#[test]
fn publication_pending_keeps_uncovered_fault_and_wrong_source_or_epoch_cannot_cover_it() {
    let mut f = recovery_dirty_ticket_fixture();
    *f.port.flush_error.lock().unwrap() = Some(ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "flush original recovery",
        "genuine uncovered original fault",
    ));
    let completion = recovery_completion_signal(&f);
    assert!(f.host.tick_after_for_test(300).is_none());
    completion.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        f.host
            .tick_with_publication(Some(f.project), true)
            .is_none()
    );
    assert!(f.host.projects[0].tasks.is_pending());
    let same_project_other_source: ProjectSessionHandle = Arc::new(ProofPort::new(
        db::ProjectManifest::new(f.project, "another exact source"),
        f.cursor,
    ));
    let larger = ProjectEditCursor {
        seq: 999,
        ..f.cursor
    };
    f.host
        .published(f.project, &same_project_other_source, larger);
    let wrong_epoch = ProjectEditCursor {
        session: cell_id::SystemIdGenerator.generate(),
        seq: 999,
    };
    f.host.published(f.project, &f.source, wrong_epoch);
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 0);
    let fault = f
        .host
        .tick_with_publication(Some(f.project), false)
        .expect("uncovered failure must surface");
    assert!(fault.contains("genuine uncovered original fault")); // Assertion only; never classification.
    assert_eq!(
        f.host.projects[0].last_error.as_deref(),
        Some(fault.as_str())
    );
    assert_eq!(f.host.projects[0].scheduler.saved_through_seq(), 0);
    assert_eq!(f.host.projects[0].scheduler.recovery_synced_seq(), 0);
    assert_eq!(f.host.projects[0].scheduler.latest_edit_seq(), 1);
    assert!(
        f.host.has_work(),
        "uncovered work/fault is retained, never acknowledged by a Save label"
    );
    assert_eq!(f.port.flushes.load(Ordering::SeqCst), 1);
}
