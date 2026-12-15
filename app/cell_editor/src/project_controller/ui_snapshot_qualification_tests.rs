//! Deterministic last-mile UI delivery checks over the same real Project Session.
//! Faults are armed only after an actual document has already been read/decoded.
use super::*;
use crate::project_controller::tests::{
    create_asset_for_test, drain_scene_tasks, session_controller_fixture,
};
use cell_project::*;
use std::cell::Cell;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProofStage {
    Snapshot,
    AssetView,
    Cursor,
}
thread_local! { static CURRENT_PROOF: Cell<Option<ProofStage>> = const { Cell::new(None) }; }
pub(super) fn at_proof<T>(stage: ProofStage, read: impl FnOnce() -> T) -> T {
    struct Restore(Option<ProofStage>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT_PROOF.with(|value| value.set(self.0));
        }
    }
    let _restore = Restore(CURRENT_PROOF.with(|value| value.replace(Some(stage))));
    read()
}
fn in_proof(stage: ProofStage) -> bool {
    CURRENT_PROOF.with(|value| value.get() == Some(stage))
}

#[derive(Default)]
struct Fault {
    code: Option<ProjectSessionErrorCode>,
    remaining: usize,
}
struct LateCursorProbe {
    inner: ProjectSessionHandle,
    cursor_fault: Mutex<Fault>,
    snapshot_fault: Mutex<Fault>,
    authorization_fault: Mutex<Fault>,
    cursor_proofs: AtomicUsize,
    snapshot_proofs: AtomicUsize,
    authorization_proofs: AtomicUsize,
    original_save: ProjectSessionSaveResult,
    cursor_reads: AtomicUsize,
    snapshot_reads: AtomicUsize,
    document_reads: AtomicUsize,
    image_reads: AtomicUsize,
    mutations: AtomicUsize,
    saves: AtomicUsize,
}
fn inject(fault: &Mutex<Fault>) -> Result<(), ProjectSessionPortError> {
    let mut fault = fault.lock().unwrap();
    if fault.remaining > 0 {
        fault.remaining -= 1;
        return Err(failure(
            fault.code.expect("armed fault"),
            "deterministic last Loaded qualification fault",
        ));
    }
    Ok(())
}
impl LateCursorProbe {
    fn arm_cursor(&self, code: ProjectSessionErrorCode, count: usize) {
        *self.cursor_fault.lock().unwrap() = Fault {
            code: Some(code),
            remaining: count,
        };
    }
    fn arm_snapshot(&self, code: ProjectSessionErrorCode, count: usize) {
        *self.snapshot_fault.lock().unwrap() = Fault {
            code: Some(code),
            remaining: count,
        };
    }
    fn arm_authorization(&self, code: ProjectSessionErrorCode, count: usize) {
        *self.authorization_fault.lock().unwrap() = Fault {
            code: Some(code),
            remaining: count,
        };
    }
    fn assert_pure(&self) {
        assert_eq!(
            self.document_reads.load(Ordering::SeqCst),
            0,
            "no immutable author body read may be repeated"
        );
        assert_eq!(
            self.image_reads.load(Ordering::SeqCst),
            0,
            "no working image may be re-read"
        );
        assert_eq!(
            self.mutations.load(Ordering::SeqCst),
            0,
            "qualification cannot prepare/execute/replay commands"
        );
        assert_eq!(
            self.saves.load(Ordering::SeqCst),
            0,
            "qualification cannot create or repeat a Save"
        );
    }
}
impl ProjectSessionQueryPort for LateCursorProbe {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.snapshot_reads.fetch_add(1, Ordering::SeqCst);
        if in_proof(ProofStage::Snapshot) {
            self.snapshot_proofs.fetch_add(1, Ordering::SeqCst);
            inject(&self.snapshot_fault)?;
        }
        self.inner.current_explorer_snapshot()
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        if in_proof(ProofStage::AssetView) {
            self.authorization_proofs.fetch_add(1, Ordering::SeqCst);
            inject(&self.authorization_fault)?;
        }
        self.inner.authorize_asset_views(project, assets, revision)
    }
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        self.cursor_reads.fetch_add(1, Ordering::SeqCst);
        if in_proof(ProofStage::Cursor) {
            self.cursor_proofs.fetch_add(1, Ordering::SeqCst);
            inject(&self.cursor_fault)?;
        }
        self.inner.author_cursor()
    }
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        cursor: ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(project, cursor)
    }
    fn query_session_lifecycle(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
    ) -> Result<ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        self.inner
            .query_session_lifecycle(project, revision, cursor)
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.inner.has_unsaved_author_changes()
    }
    fn read_author_document(
        &self,
        _request: ProjectAuthorDocumentRequest,
        _context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        self.document_reads.fetch_add(1, Ordering::SeqCst);
        panic!("decoded UI candidate cannot be read again")
    }
    fn session_author_image(
        &self,
        _project: ProjectId,
        _asset: AssetId,
        _revision: ProjectRevision,
        _cursor: ProjectEditCursor,
        _max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.image_reads.fetch_add(1, Ordering::SeqCst);
        panic!("decoded UI candidate cannot acquire a replacement working image")
    }
}
impl ProjectSessionAdapterPort for LateCursorProbe {
    fn register_domain_adapter(
        &self,
        _adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        panic!("qualification cannot register a replacement adapter")
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
// Every command/save entry usable by this reader is explicitly observed. A
// default Unsupported return is not accepted as proof that no call occurred.
macro_rules! forbidden_mutations {
    ($(fn $name:ident $(<$generic:lifetime>)? (&$($borrow:lifetime)? self $(,$argument:ident:$typ:ty)*) -> $result:ty;)*) => {
        $(fn $name $(<$generic>)? (&$($borrow)? self $(,$argument:$typ)*) -> $result {
            let _=($(&$argument,)*);
            self.mutations.fetch_add(1,Ordering::SeqCst);
            if stringify!($name).contains("save") {self.saves.fetch_add(1,Ordering::SeqCst);}
            panic!("qualification called mutation entry {}",stringify!($name))
        })*
    };
}
impl ProjectSessionCommandPort for LateCursorProbe {
    forbidden_mutations! {
        fn execute_command<'a>(&'a self,command:ProjectCommand,label:String)->ProjectSessionFuture<'a,ProjectCommandResult>;
        fn execute_command_at_revision(&self,command:ProjectCommand,label:String,revision:ProjectRevision)->ProjectSessionFuture<'_,ProjectCommandResult>;
        fn prepare_command(&self,command:ProjectCommand,label:String,revision:ProjectRevision)->ProjectSessionFuture<'_,ProjectPreparedCommand>;
        fn apply_prepared(&self,plan:ProjectPreparedCommand)->ProjectSessionFuture<'_,ProjectCommandResult>;
        fn accept_session_edit(&self,id:ProjectCommandId,command:ProjectCommand,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionEditResult>;
        fn prepare_session_edit(&self,id:ProjectCommandId,command:ProjectCommand,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionEdit>;
        fn apply_prepared_session_edit(&self,plan:ProjectPreparedSessionEdit)->ProjectSessionFuture<'_,ProjectSessionEditResult>;
        fn accept_prepared_session_edit(&self,plan:ProjectPreparedCommand,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionEditResult>;
        fn prepare_session_save(&self,id:ProjectCommandId,asset:Option<AssetId>,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionSave>;
        fn prepare_session_save_scoped(&self,id:ProjectCommandId,scope:ProjectSessionSaveScope,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionSave>;
        fn apply_prepared_session_save(&self,plan:ProjectPreparedSessionSave)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
        fn save_all_session_edits(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
        fn save_all_session_edits_with_history(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor,history:ProjectSessionSaveHistory)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
        fn save_document_session_edits(&self,id:ProjectCommandId,asset:AssetId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
        fn save_settings_session_edits(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
    }
}
impl ProjectSessionExternalPort for LateCursorProbe {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        panic!("qualification cannot reload the source")
    }
}
fn fixture() -> (
    tempfile::TempDir,
    ProjectController,
    Arc<LateCursorProbe>,
    UiRequestKey,
    Arc<UiAuthorSnapshot>,
) {
    let (temporary, mut controller) = session_controller_fixture("UiLateLoadedQualification");
    // The fixture owns the original save ticket and delivers its exact receipt.
    controller.set_author_interaction_active(true);
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|event| event.error_code.is_none())
    );
    let created = controller.ui_create_widget("Label", None);
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|event| event.error_code.is_none())
    );
    let source = controller.session.as_ref().unwrap().clone();
    let key = controller.ui_request_key().unwrap();
    let cursor = source.edit_cursor().unwrap();
    let revision = controller
        .ui_author
        .snapshot
        .as_ref()
        .unwrap()
        .project_revision;
    let plan = pollster::block_on(source.prepare_session_save(
        cell_id::SystemIdGenerator.generate(),
        None,
        "original fixture UI publication".into(),
        revision,
        cursor,
    ))
    .unwrap();
    let original_save = pollster::block_on(source.apply_prepared_session_save(plan)).unwrap();
    let saved = controller.apply_ui_event(UiTaskEvent::SessionSaved {
        key,
        session: source,
        label: "original fixture UI publication".into(),
        result: Ok(original_save.clone()),
    });
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|event| event.error_code.is_none())
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.background_read_in_flight() || controller.has_pending_publication() {
        if let Some(event) = controller.poll_async_without_publication() {
            assert!(event.error_code.is_none(), "{event:?}");
        }
        assert!(
            Instant::now() < deadline,
            "original fixture readers did not drain"
        );
        std::thread::yield_now();
    }
    let candidate = controller.ui_author.snapshot.as_ref().unwrap().clone();
    assert!(candidate.edit_cursor.is_some());
    let key = controller.ui_request_key().unwrap();
    let probe = Arc::new(LateCursorProbe {
        inner: controller.session.as_ref().unwrap().clone(),
        cursor_fault: Mutex::new(Fault::default()),
        snapshot_fault: Mutex::new(Fault::default()),
        authorization_fault: Mutex::new(Fault::default()),
        cursor_proofs: AtomicUsize::new(0),
        snapshot_proofs: AtomicUsize::new(0),
        authorization_proofs: AtomicUsize::new(0),
        original_save,
        cursor_reads: AtomicUsize::new(0),
        snapshot_reads: AtomicUsize::new(0),
        document_reads: AtomicUsize::new(0),
        image_reads: AtomicUsize::new(0),
        mutations: AtomicUsize::new(0),
        saves: AtomicUsize::new(0),
    });
    controller.session = Some(probe.clone());
    assert_eq!(
        controller.activate_production_authoring().unwrap(),
        ProjectAuthoringMode::Session,
        "wrapper keeps the real authority capability and never downgrades it"
    );
    probe.cursor_reads.store(0, Ordering::SeqCst);
    probe.snapshot_reads.store(0, Ordering::SeqCst);
    controller.ui_author.snapshot = None;
    controller.ui_author.pending = Some(key);
    (temporary, controller, probe, key, candidate)
}
fn deliver(
    controller: &mut ProjectController,
    probe: &Arc<LateCursorProbe>,
    key: UiRequestKey,
    candidate: &Arc<UiAuthorSnapshot>,
) -> ProjectControllerOutcome {
    controller.apply_ui_event(UiTaskEvent::Loaded {
        key,
        session: probe.clone(),
        result: Ok(candidate.clone()),
    })
}
fn due(controller: &mut ProjectController) {
    if let Some(retained) = controller.ui_author.snapshot_qualification.as_mut() {
        retained.due = web_time::Instant::now();
    }
}
fn finish(controller: &mut ProjectController) -> Vec<ProjectControllerOutcome> {
    let mut outcomes = vec![];
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.ui_author.snapshot_qualification.is_some() {
        due(controller);
        if let Some(event) = controller.poll_async_without_publication() {
            outcomes.push(event);
        }
        assert!(
            Instant::now() < deadline,
            "original qualification did not finish"
        );
        std::thread::yield_now();
    }
    outcomes
}
#[test]
fn late_loaded_cursor_busy_keeps_original_candidate_pending_without_rereading() {
    let (_temporary, mut controller, probe, key, candidate) = fixture();
    let history = probe.inner.history_state().unwrap();
    let cursor = probe.inner.author_cursor().unwrap();
    probe.arm_cursor(ProjectSessionErrorCode::Busy, 1);
    let event = deliver(&mut controller, &probe, key, &candidate);
    assert_eq!(
        probe.cursor_proofs.load(Ordering::SeqCst),
        1,
        "only the last synchronous cursor proof was faulted"
    );
    assert!(
        event.error_code.is_none(),
        "late Busy must retain qualification instead of losing a decoded candidate: {event:?}"
    );
    assert_eq!(controller.ui_author.pending, Some(key));
    assert!(controller.ui_author.refresh_requested);
    assert!(controller.ui_author.snapshot.is_none());
    assert!(Arc::ptr_eq(
        &controller
            .ui_author
            .snapshot_qualification
            .as_ref()
            .unwrap()
            .snapshot,
        &candidate
    ));
    assert!(
        finish(&mut controller)
            .iter()
            .all(|event| event.error_code.is_none())
    );
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &candidate
    ));
    assert!(controller.ui_author.pending.is_none());
    assert!(!controller.ui_author.refresh_requested);
    assert!(controller.ui_error().is_none());
    assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 2);
    probe.assert_pure();
    assert_eq!(probe.inner.history_state().unwrap(), history);
    assert_eq!(probe.inner.author_cursor().unwrap(), cursor);
}
#[test]
fn late_snapshot_busy_preserves_selection_and_original_publication_handoff() {
    let (_temporary, mut controller, probe, key, candidate) = fixture();
    let document = candidate.document.as_ref().unwrap();
    let child = *document
        .nodes
        .keys()
        .find(|id| **id != document.root)
        .unwrap();
    controller.ui_author.select_created = Some(UiCreatedSelection {
        key,
        applied: Some((candidate.project_revision, BTreeSet::from([child]))),
    });
    controller.ui_author.publication_read = Some(UiPublicationRead {
        session: probe.clone(),
        binding_generation: controller.session_binding_generation,
        key,
        command: probe.original_save.command.command_id,
        saved_through: probe.original_save.saved_through,
    });
    probe.arm_snapshot(ProjectSessionErrorCode::Busy, 1);
    assert!(
        deliver(&mut controller, &probe, key, &candidate)
            .error_code
            .is_none()
    );
    assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 0);
    assert!(controller.ui_author.publication_read.is_some());
    assert!(
        finish(&mut controller)
            .iter()
            .all(|event| event.error_code.is_none())
    );
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &candidate
    ));
    assert_eq!(controller.ui_selected_node(), Some(child));
    assert!(controller.ui_author.select_created.is_none());
    assert!(controller.ui_author.publication_read.is_none());
    probe.assert_pure();
}
#[test]
fn exactly_eight_busy_probes_including_initial_exhaust_without_a_new_read_or_command() {
    let (_temporary, mut controller, probe, key, candidate) = fixture();
    probe.arm_cursor(ProjectSessionErrorCode::Busy, usize::MAX);
    assert!(
        deliver(&mut controller, &probe, key, &candidate)
            .error_code
            .is_none()
    );
    let outcomes = finish(&mut controller);
    assert!(outcomes.last().is_some_and(|event| event.error_code
        == Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))));
    assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 8);
    assert!(controller.ui_author.snapshot.is_none());
    assert!(controller.ui_author.pending.is_none());
    assert!(!controller.ui_author.refresh_requested);
    for _ in 0..4 {
        let _ = controller.poll_async_without_publication();
    }
    assert_eq!(
        probe.cursor_proofs.load(Ordering::SeqCst),
        8,
        "idle polls cannot reset the exhausted frontier"
    );
    probe.assert_pure();
}
#[test]
fn non_busy_permission_identity_and_unsupported_errors_remain_terminal() {
    for code in [
        ProjectSessionErrorCode::PermissionDenied,
        ProjectSessionErrorCode::InvalidTarget,
        ProjectSessionErrorCode::Unsupported,
    ] {
        let (_temporary, mut controller, probe, key, candidate) = fixture();
        probe.arm_cursor(ProjectSessionErrorCode::Busy, 1);
        assert!(
            deliver(&mut controller, &probe, key, &candidate)
                .error_code
                .is_none()
        );
        probe.arm_cursor(code, 1);
        let outcomes = finish(&mut controller);
        assert!(outcomes.last().is_some_and(
            |event| event.error_code == Some(ProjectControllerErrorCode::Session(code))
        ));
        assert!(controller.ui_author.snapshot.is_none());
        assert!(controller.ui_author.pending.is_none());
        assert!(!controller.ui_author.refresh_requested);
        assert!(controller.ui_error().is_some());
        probe.assert_pure();
    }
}
#[test]
fn binding_retirement_and_new_document_key_never_install_or_clear_another_request() {
    for different_key in [false, true] {
        let (_temporary, mut controller, probe, key, candidate) = fixture();
        probe.arm_cursor(ProjectSessionErrorCode::Busy, 1);
        assert!(
            deliver(&mut controller, &probe, key, &candidate)
                .error_code
                .is_none()
        );
        let newer = if different_key {
            controller
                .ui_author
                .generation
                .fetch_add(1, Ordering::AcqRel);
            let next = controller.ui_request_key().unwrap();
            controller.ui_author.pending = Some(next);
            Some(next)
        } else {
            controller.session_binding_generation += 1;
            None
        };
        let outcomes = finish(&mut controller);
        assert!(outcomes.iter().all(|event| event.error_code.is_none()));
        assert!(controller.ui_author.snapshot.is_none());
        assert_eq!(controller.ui_author.pending, newer);
        assert_eq!(controller.ui_author.refresh_requested, different_key);
        assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 1);
        probe.assert_pure();
    }
}
#[test]
fn a_changed_original_cursor_or_publication_rejects_the_candidate_without_replay() {
    for publish in [false, true] {
        let (_temporary, mut controller, probe, key, candidate) = fixture();
        probe.arm_cursor(ProjectSessionErrorCode::Busy, 1);
        assert!(
            deliver(&mut controller, &probe, key, &candidate)
                .error_code
                .is_none()
        );
        // An actual independent author action changes the same source. This is
        // the conflict, not an action performed by qualification or its Probe.
        let plan = pollster::block_on(probe.inner.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: key.project },
                name: "Concurrent UI qualification edit".into(),
            },
            "actual concurrent author transaction".into(),
            candidate.project_revision,
            candidate.edit_cursor.unwrap(),
        ))
        .unwrap();
        let accepted = pollster::block_on(probe.inner.apply_prepared_session_edit(plan)).unwrap();
        if publish {
            let plan = pollster::block_on(probe.inner.prepare_session_save(
                cell_id::SystemIdGenerator.generate(),
                None,
                "actual concurrent publication".into(),
                candidate.project_revision,
                accepted.to,
            ))
            .unwrap();
            pollster::block_on(probe.inner.apply_prepared_session_save(plan)).unwrap();
        }
        let history = probe.inner.history_state().unwrap();
        let cursor = probe.inner.author_cursor().unwrap();
        let outcomes = finish(&mut controller);
        assert!(outcomes.iter().all(|event| event.error_code.is_none()));
        assert!(outcomes.iter().any(|event| event.status.contains("已变化")));
        assert!(controller.ui_author.snapshot.is_none());
        assert!(controller.ui_author.pending.is_none());
        assert!(
            controller.ui_author.refresh_requested,
            "ordinary invalidation may request a fresh view, never install the stale candidate"
        );
        assert_eq!(probe.inner.history_state().unwrap(), history);
        assert_eq!(probe.inner.author_cursor().unwrap(), cursor);
        probe.assert_pure();
    }
}

#[test]
fn replacing_the_bound_pointer_retires_only_its_original_request() {
    let (_temporary, mut controller, probe, key, candidate) = fixture();
    probe.arm_cursor(ProjectSessionErrorCode::Busy, 1);
    assert!(
        deliver(&mut controller, &probe, key, &candidate)
            .error_code
            .is_none()
    );
    controller.session = Some(probe.inner.clone());
    let outcomes = finish(&mut controller);
    assert!(outcomes.iter().all(|event| event.error_code.is_none()));
    assert!(controller.ui_author.snapshot.is_none());
    assert!(controller.ui_author.pending.is_none());
    assert!(
        !controller.ui_author.refresh_requested,
        "retired request is not a new read against a replacement source"
    );
    assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 1);
    probe.assert_pure();
}

#[test]
fn a_real_pending_host_task_delays_qualification_without_spending_a_probe() {
    let (_temporary, mut controller, probe, key, candidate) = fixture();
    let (send, receive) = std::sync::mpsc::channel::<()>();
    let delivery = candidate.clone();
    let source: ProjectSessionHandle = probe.clone();
    let task = controller.dispatch_task(
        move || async move {
            receive.recv().unwrap();
            ProjectTaskEvent::Ui(UiTaskEvent::Loaded {
                key,
                session: source,
                result: Ok(delivery),
            })
        },
        "original controlled Native reader completion".into(),
    );
    assert!(task.error_code.is_none());
    assert!(
        deliver(&mut controller, &probe, key, &candidate)
            .error_code
            .is_none()
    );
    for _ in 0..16 {
        due(&mut controller);
        if let Some(event) = controller.poll_async_without_publication() {
            assert!(event.error_code.is_none(), "{event:?}");
        }
    }
    assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 0);
    assert_eq!(
        controller
            .ui_author
            .snapshot_qualification
            .as_ref()
            .unwrap()
            .attempts,
        0
    );
    send.send(()).unwrap();
    assert!(
        finish(&mut controller)
            .iter()
            .all(|event| event.error_code.is_none())
    );
    assert!(Arc::ptr_eq(
        controller.ui_author.snapshot.as_ref().unwrap(),
        &candidate
    ));
    assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 1);
    probe.assert_pure();
}

fn publication_handoff(
    controller: &mut ProjectController,
    probe: &Arc<LateCursorProbe>,
    key: UiRequestKey,
) {
    controller.ui_author.publication_read = Some(UiPublicationRead {
        key,
        session: probe.clone(),
        binding_generation: controller.session_binding_generation,
        command: probe.original_save.command.command_id,
        saved_through: probe.original_save.saved_through,
    });
}

#[test]
fn actual_asset_view_busy_recovers_or_exhausts_the_same_eight_attempt_budget() {
    for permanent in [false, true] {
        let (_temporary, mut controller, probe, key, candidate) = fixture();
        let history = probe.inner.history_state().unwrap();
        let cursor = probe.inner.author_cursor().unwrap();
        probe.arm_authorization(
            ProjectSessionErrorCode::Busy,
            if permanent { usize::MAX } else { 1 },
        );
        assert!(
            deliver(&mut controller, &probe, key, &candidate)
                .error_code
                .is_none()
        );
        assert_eq!(probe.authorization_proofs.load(Ordering::SeqCst), 1);
        assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 0);
        let outcomes = finish(&mut controller);
        if permanent {
            assert_eq!(probe.authorization_proofs.load(Ordering::SeqCst), 8);
            assert!(outcomes.last().is_some_and(|event| event.error_code
                == Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                ))));
            assert!(controller.ui_author.snapshot.is_none());
            assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 0);
        } else {
            assert_eq!(probe.authorization_proofs.load(Ordering::SeqCst), 2);
            assert!(outcomes.iter().all(|event| event.error_code.is_none()));
            assert!(Arc::ptr_eq(
                controller.ui_author.snapshot.as_ref().unwrap(),
                &candidate
            ));
        }
        probe.assert_pure();
        assert_eq!(probe.inner.history_state().unwrap(), history);
        assert_eq!(probe.inner.author_cursor().unwrap(), cursor);
    }
}

#[test]
fn fresh_view_denial_and_exhaustion_retire_only_the_matching_saved_projection() {
    for code in [
        ProjectSessionErrorCode::PermissionDenied,
        ProjectSessionErrorCode::Unsupported,
        ProjectSessionErrorCode::Busy,
    ] {
        let (_temporary, mut controller, probe, key, candidate) = fixture();
        let original_save = probe.original_save.clone();
        let history = probe.inner.history_state().unwrap();
        let cursor = probe.inner.author_cursor().unwrap();
        publication_handoff(&mut controller, &probe, key);
        probe.arm_authorization(ProjectSessionErrorCode::Busy, 1);
        assert!(
            deliver(&mut controller, &probe, key, &candidate)
                .error_code
                .is_none()
        );
        assert!(controller.ui_author.publication_read.is_some());
        probe.arm_authorization(
            code,
            if code == ProjectSessionErrorCode::Busy {
                usize::MAX
            } else {
                1
            },
        );
        let outcomes = finish(&mut controller);
        assert!(outcomes.last().is_some_and(
            |event| event.error_code == Some(ProjectControllerErrorCode::Session(code))
        ));
        assert!(controller.ui_author.snapshot.is_none());
        assert!(controller.ui_author.publication_read.is_none());
        assert!(!controller.ui_author.refresh_requested);
        assert_eq!(probe.cursor_proofs.load(Ordering::SeqCst), 0);
        assert_eq!(
            probe.original_save.command.command_id,
            original_save.command.command_id
        );
        assert_eq!(
            probe.original_save.saved_through,
            original_save.saved_through
        );
        probe.assert_pure();
        assert_eq!(probe.inner.history_state().unwrap(), history);
        assert_eq!(probe.inner.author_cursor().unwrap(), cursor);
        // A later separately delivered valid projection has no old Save handoff
        // to consume. It still needs the actual current asset permission.
        probe.arm_authorization(ProjectSessionErrorCode::PermissionDenied, 1);
        let unrelated = deliver(&mut controller, &probe, key, &candidate);
        assert_eq!(
            unrelated.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::PermissionDenied
            ))
        );
        assert!(controller.ui_author.publication_read.is_none());
        probe.assert_pure();
    }
}

#[test]
fn terminal_authorization_does_not_retire_a_different_handoff_owner() {
    let (_temporary, mut controller, probe, key, candidate) = fixture();
    let different = UiRequestKey {
        generation: key.generation + 1,
        ..key
    };
    publication_handoff(&mut controller, &probe, different);
    probe.arm_authorization(ProjectSessionErrorCode::PermissionDenied, 1);
    let event = deliver(&mut controller, &probe, key, &candidate);
    assert_eq!(
        event.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::PermissionDenied
        ))
    );
    assert!(
        controller
            .ui_author
            .publication_read
            .as_ref()
            .is_some_and(|read| read.key == different
                && read.command == probe.original_save.command.command_id
                && read.saved_through == probe.original_save.saved_through)
    );
    probe.assert_pure();
}
