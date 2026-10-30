//! Real author sources with frozen read delivery and bounded query failures.
//! Register under blueprint_author once Loaded carries its session and cursor.
#![cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]

use super::*;
use cell_project::*;
use std::cell::Cell;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

type ReadKey = (ProjectId, AssetId, u64, Option<GraphTarget>);

/// Stage context changes only query fault delivery in this test Port. Raw cursor
/// reads from recovery/activation are deliberately outside the closing proof.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProofStage {
    WorkerCursor,
    ReaderImage,
    ClosingAssetView,
    ClosingCursor,
    ClosingImage,
}
thread_local! { static CURRENT_PROOF: Cell<Option<ProofStage>> = const { Cell::new(None) }; }
pub(super) fn at_proof<T>(
    stage: ProofStage,
    key: ReadKey,
    read: impl FnOnce() -> Result<T, ProjectSessionPortError>,
) -> Result<T, ProjectSessionPortError> {
    struct Restore(Option<ProofStage>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT_PROOF.with(|value| value.set(self.0));
        }
    }
    let _restore = Restore(CURRENT_PROOF.with(|value| value.replace(Some(stage))));
    let result = read();
    if let Err(error) = &result {
        eprintln!(
            "R7_BLUEPRINT_READ stage={stage:?} key={key:?} code={:?} operation={}",
            error.code(),
            error.operation(),
        );
    }
    result
}
fn in_proof(stage: ProofStage) -> bool {
    CURRENT_PROOF.with(|value| value.get() == Some(stage))
}

struct ProofFault {
    stage: ProofStage,
    code: ProjectSessionErrorCode,
    remaining: usize,
}

/// Holds the original recovery worker, not a fake pending/dirty flag.
#[derive(Default)]
struct RecoveryReadGate {
    entered: AtomicBool,
    released: Mutex<bool>,
    changed: std::sync::Condvar,
}
impl RecoveryReadGate {
    fn wait(&self) {
        self.entered.store(true, Ordering::SeqCst);
        let mut released = self.released.lock().unwrap();
        while !*released {
            released = self.changed.wait(released).unwrap();
        }
    }
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.changed.notify_all();
    }
}
struct ReleaseRecovery(Arc<RecoveryReadGate>);
impl Drop for ReleaseRecovery {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// This wrapper changes query delivery only. The underlying session still owns
/// documents, permissions, identities, commands, history, and publication.
struct ReadPort {
    inner: ProjectSessionHandle,
    image_error: Mutex<Option<ProjectSessionErrorCode>>,
    deny_author_cursor: AtomicBool,
    image_reads: AtomicUsize,
    full_reads: AtomicUsize,
    paged_reads: AtomicUsize,
    proof_faults: Mutex<Vec<ProofFault>>,
    worker_cursor_proofs: AtomicUsize,
    closing_asset_proofs: AtomicUsize,
    closing_cursor_proofs: AtomicUsize,
    closing_image_proofs: AtomicUsize,
    non_closing_image_reads: AtomicUsize,
    qualification_armed: AtomicBool,
    mutations_after_arm: AtomicUsize,
    recovery_gate: Mutex<Option<Arc<RecoveryReadGate>>>,
}

impl ReadPort {
    fn new(inner: ProjectSessionHandle) -> Self {
        Self {
            inner,
            image_error: Mutex::new(None),
            deny_author_cursor: AtomicBool::new(false),
            image_reads: AtomicUsize::new(0),
            full_reads: AtomicUsize::new(0),
            paged_reads: AtomicUsize::new(0),
            proof_faults: Mutex::new(Vec::new()),
            worker_cursor_proofs: AtomicUsize::new(0),
            closing_asset_proofs: AtomicUsize::new(0),
            closing_cursor_proofs: AtomicUsize::new(0),
            closing_image_proofs: AtomicUsize::new(0),
            non_closing_image_reads: AtomicUsize::new(0),
            qualification_armed: AtomicBool::new(false),
            mutations_after_arm: AtomicUsize::new(0),
            recovery_gate: Mutex::new(None),
        }
    }

    fn arm_closing_cursor_busy(&self, count: usize) {
        self.arm_qualification();
        self.arm_proof(
            ProofStage::ClosingCursor,
            ProjectSessionErrorCode::Busy,
            count,
        );
    }

    fn arm_qualification(&self) {
        self.proof_faults.lock().unwrap().clear();
        self.closing_asset_proofs.store(0, Ordering::SeqCst);
        self.closing_cursor_proofs.store(0, Ordering::SeqCst);
        self.closing_image_proofs.store(0, Ordering::SeqCst);
        self.non_closing_image_reads.store(0, Ordering::SeqCst);
        self.image_reads.store(0, Ordering::SeqCst);
        self.full_reads.store(0, Ordering::SeqCst);
        self.paged_reads.store(0, Ordering::SeqCst);
        self.mutations_after_arm.store(0, Ordering::SeqCst);
        self.qualification_armed.store(true, Ordering::SeqCst);
    }

    fn arm_proof(&self, stage: ProofStage, code: ProjectSessionErrorCode, count: usize) {
        let mut faults = self.proof_faults.lock().unwrap();
        faults.retain(|fault| fault.stage != stage);
        faults.push(ProofFault {
            stage,
            code,
            remaining: count,
        });
    }

    fn inject_proof(&self, stage: ProofStage) -> Result<(), ProjectSessionPortError> {
        if let Some(fault) = self
            .proof_faults
            .lock()
            .unwrap()
            .iter_mut()
            .find(|fault| fault.stage == stage && fault.remaining > 0)
        {
            fault.remaining -= 1;
            return Err(ProjectSessionPortError::new(
                fault.code,
                "Blueprint closing proof",
                "deterministic decoded candidate qualification fault",
            ));
        }
        Ok(())
    }

    fn record_mutation(&self, operation: &str) {
        if self.qualification_armed.load(Ordering::SeqCst) {
            self.mutations_after_arm.fetch_add(1, Ordering::SeqCst);
            panic!("decoded Blueprint qualification called mutation {operation}");
        }
    }

    fn assert_qualification_pure(&self) {
        assert_eq!(
            self.full_reads.load(Ordering::SeqCst),
            0,
            "decoded candidate cannot repeat the saved author body read"
        );
        assert_eq!(
            self.non_closing_image_reads.load(Ordering::SeqCst),
            0,
            "decoded candidate cannot repeat reader image acquisition"
        );
        assert_eq!(
            self.paged_reads.load(Ordering::SeqCst),
            0,
            "decoded candidate cannot reacquire a domain projection"
        );
        assert_eq!(
            self.mutations_after_arm.load(Ordering::SeqCst),
            0,
            "qualification cannot prepare/apply/replay a Command or Save"
        );
    }

    fn fail_images(&self, error: Option<ProjectSessionErrorCode>) {
        *self.image_error.lock().unwrap() = error;
        self.image_reads.store(0, Ordering::SeqCst);
        self.full_reads.store(0, Ordering::SeqCst);
    }
}

impl ProjectSessionQueryPort for ReadPort {
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }

    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }

    fn current_browser_snapshot(
        &self,
        location: Option<&cell_project::ProjectEntryRef>,
    ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_browser_snapshot(location)
    }

    fn history_state(&self) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }

    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }

    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        if in_proof(ProofStage::ClosingAssetView) {
            self.closing_asset_proofs.fetch_add(1, Ordering::SeqCst);
            self.inject_proof(ProofStage::ClosingAssetView)?;
        }
        self.inner.authorize_asset_views(project, assets, revision)
    }

    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        if in_proof(ProofStage::WorkerCursor) {
            self.worker_cursor_proofs.fetch_add(1, Ordering::SeqCst);
            self.inject_proof(ProofStage::WorkerCursor)?;
        }
        if in_proof(ProofStage::ClosingCursor) {
            self.closing_cursor_proofs.fetch_add(1, Ordering::SeqCst);
            self.inject_proof(ProofStage::ClosingCursor)?;
        }
        if self.deny_author_cursor.load(Ordering::SeqCst) {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::PermissionDenied,
                "read lease cursor denied",
            ));
        }
        self.inner.author_cursor()
    }

    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }

    fn session_is_fully_published(
        &self,
        project: ProjectId,
        expected: ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(project, expected)
    }

    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<cell_project::ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.image_reads.fetch_add(1, Ordering::SeqCst);
        if self.qualification_armed.load(Ordering::SeqCst) && !in_proof(ProofStage::ClosingImage) {
            self.non_closing_image_reads.fetch_add(1, Ordering::SeqCst);
        }
        if in_proof(ProofStage::ClosingImage) {
            self.closing_image_proofs.fetch_add(1, Ordering::SeqCst);
            self.inject_proof(ProofStage::ClosingImage)?;
        } else {
            self.inject_proof(ProofStage::ReaderImage)?;
        }
        if let Some(code) = *self.image_error.lock().unwrap() {
            return Err(blueprint_failure(code, "injected read lease query failure"));
        }
        self.inner
            .session_author_image(project, asset, revision, cursor, max_bytes)
    }

    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        self.full_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read_author_document(request, context)
    }

    fn query_entrypoint(
        &self,
        query: cell_project::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectEntrypointView> {
        self.inner.query_entrypoint(query)
    }

    fn session_edit_result_byte_page(
        &self,
        reference: &ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<ProjectSessionResultBytePage, ProjectSessionPortError> {
        self.paged_reads.fetch_add(1, Ordering::SeqCst);
        self.inner
            .session_edit_result_byte_page(reference, offset, limit, max_bytes)
    }
    fn session_edit_change_page(
        &self,
        reference: &ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<ProjectSessionChangePage, ProjectSessionPortError> {
        self.paged_reads.fetch_add(1, Ordering::SeqCst);
        self.inner
            .session_edit_change_page(reference, offset, limit, max_bytes)
    }
    fn query_domain(
        &self,
        request: cell_project::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainView> {
        // Count every public domain query, including paged Blueprint queries,
        // separately from metadata images and complete author-body reads.
        self.paged_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.query_domain(request)
    }
}

impl ProjectSessionAdapterPort for ReadPort {
    fn configure_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.configure_domain_adapter(adapter)
    }

    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(adapter)
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }

    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }

    fn register_entrypoint_policy(
        &self,
        policy: cell_project::ProjectEntrypointPolicy,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_entrypoint_policy(policy)
    }
}

// Count every author/prepare/apply/save entry explicitly. Default Unsupported
// methods cannot be used as evidence that a reader never called a write entry.
macro_rules! observed_mutations {
    ($(fn $name:ident $(<$generic:lifetime>)? (&$($borrow:lifetime)? self $(,$argument:ident:$typ:ty)*) -> $result:ty;)*) => {
        $(fn $name $(<$generic>)? (&$($borrow)? self $(,$argument:$typ)*) -> $result {
            self.record_mutation(stringify!($name));
            self.inner.$name($($argument),*)
        })*
    };
}
impl ProjectSessionCommandPort for ReadPort {
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        let gate = self.recovery_gate.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.wait();
            }
            self.inner.flush_session_recovery().await
        })
    }
    observed_mutations! {
        fn execute_command<'a>(&'a self,command:ProjectCommand,label:String)->ProjectSessionFuture<'a,ProjectCommandResult>;
        fn execute_command_at_revision(&self,command:ProjectCommand,label:String,revision:ProjectRevision)->ProjectSessionFuture<'_,ProjectCommandResult>;
        fn prepare_command(&self,command:ProjectCommand,label:String,revision:ProjectRevision)->ProjectSessionFuture<'_,ProjectPreparedCommand>;
        fn apply_prepared(&self,plan:ProjectPreparedCommand)->ProjectSessionFuture<'_,ProjectCommandResult>;
        fn accept_session_edit(&self,id:ProjectCommandId,command:ProjectCommand,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionEditResult>;
        fn accept_session_edit_receipt(&self,id:ProjectCommandId,command:ProjectCommand,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionEditReceipt>;
        fn apply_prepared_session_edit_receipt(&self,plan:ProjectPreparedSessionEdit)->ProjectSessionFuture<'_,ProjectSessionEditReceipt>;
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

impl ProjectSessionExternalPort for ReadPort {
    fn poll_external_changes(
        &self,
    ) -> Result<cell_project::ProjectSessionExternalState, ProjectSessionPortError> {
        self.inner.poll_external_changes()
    }

    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

/// An explicit metadata-publication baseline still includes real recovery. Wait for
/// its original-source receipts before swapping transports or accepting the next edit.
fn settle_recovery_work(controller: &mut ProjectController) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none(),
                "{outcome:?}; recovery={:?}",
                controller.session_recovery.drain_observations_for_test()
            );
        }
        let observations = controller.session_recovery.drain_observations_for_test();
        let settled = observations.iter().all(|state| {
            !state.task_host_pending
                && state.pending_through.is_none()
                && !state.observation_catchup_pending
                && state.latest_edit_seq <= state.recovery_synced_seq.max(state.saved_through_seq)
        });
        if settled
            && !controller.has_pending_operation()
            && !controller.blueprint_refresh_needed()
            && !controller.background_read_in_flight()
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "metadata publication fixture recovery did not settle: {observations:?}; current_cursor={:?}; background={}",
            controller
                .session
                .as_ref()
                .map(|source| source.author_cursor()),
            controller.background_read_in_flight()
        );
        std::thread::yield_now();
    }
}

struct Fixture {
    _temporary: tempfile::TempDir,
    controller: ProjectController,
    port: Arc<ReadPort>,
    session: ProjectSessionHandle,
    asset: AssetId,
    node: NodeId,
}

fn settle(controller: &mut ProjectController) {
    settle_with_completions(controller, None);
}

fn settle_with_completions(
    controller: &mut ProjectController,
    completions: Option<(&AtomicUsize, usize)>,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none()
                    || (outcome.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        ))
                        && controller.authoring_activation_retry_scheduled()),
                "{outcome:?}; recovery={:?}",
                controller.session_recovery.drain_observations_for_test()
            );
        }
        // Drain the original bounded, readonly activation continuation. A Busy
        // capability probe does not replay creation or accept any author edit.
        if !controller.authoring_activation_retry_scheduled()
            && !controller.authoring_activation_retry_pending()
            && !controller.has_pending_operation()
            && !controller.blueprint_refresh_needed()
            && (controller.active_document().is_none() || controller.blueprint_snapshot().is_some())
            && completions.is_none_or(|(count, expected)| count.load(Ordering::SeqCst) >= expected)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            controller.blueprint_status()
        );
        std::thread::yield_now();
    }
}

impl Fixture {
    fn new() -> Self {
        Self::with_explicit_publication(false)
    }

    fn with_explicit_publication(explicit_publication: bool) -> Self {
        let temporary = tempfile::Builder::new()
            .prefix("blueprint-read-lease-")
            .tempdir_in("/Volumes/App/codex/cell-blueprint-refactor/tmp")
            .unwrap();
        let mut controller = ProjectController::new();
        // Only the metadata-publication test owns an explicit publication schedule.
        // Its intentionally dirty author remains recoverable; no autosave competes.
        controller.set_author_interaction_active(explicit_publication);
        controller.set_user_state_root_for_test(temporary.path().join("state"));
        let outcome = controller.create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("ReadLease.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        settle(&mut controller);
        // Observe the original authority before any Accepted edit. Wrapping an
        // already dirty Session would split its recovery work across two Arcs.
        let original = controller.session.as_ref().unwrap().clone();
        let initial = original.edit_cursor().unwrap();
        assert_eq!(initial.seq, 0);
        assert!(
            original
                .session_is_fully_published(original.manifest().project_id, initial)
                .unwrap()
        );
        assert!(
            controller
                .session_recovery
                .drain_observations_for_test()
                .is_empty()
        );
        controller.session_recovery.retire(&original);
        assert!(!controller.session_recovery.owns_source_for_test(&original));
        let port = Arc::new(ReadPort::new(original));
        let session: ProjectSessionHandle = port.clone();
        controller.session = Some(session.clone());
        controller.activate_production_authoring().unwrap();
        controller.enable_blueprint_session_edits_for_test();
        let outcome = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        settle(&mut controller);
        let asset = controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
            .unwrap()
            .0;
        let outcome = controller.open_document(controller.current_project_id().unwrap(), asset);
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        settle(&mut controller);
        let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
        let mut fixture = Self {
            _temporary: temporary,
            controller,
            port,
            session,
            asset,
            node,
        };
        // A real confirmed edit establishes a materialized Core author body. No
        // fake snapshot or direct mutation of author bytes/metadata is involved.
        fixture.edit_via_controller("Baseline lease");
        if explicit_publication {
            settle_recovery_work(&mut fixture.controller);
        }
        assert!(fixture.snapshot().edit_cursor.is_some());
        fixture
    }

    fn snapshot(&self) -> Arc<BlueprintAuthorSnapshot> {
        self.controller
            .blueprint_author
            .snapshot
            .as_ref()
            .unwrap()
            .clone()
    }

    fn cursor(&self) -> ProjectEditCursor {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.session.author_cursor() {
                Ok(cursor) => return cursor.expect("fixture exposes a real author cursor"),
                Err(error)
                    if error.code() == ProjectSessionErrorCode::Busy
                        && Instant::now() < deadline =>
                {
                    // Recovery may briefly hold this same authority's mutex.
                    // Retry only this read; never replay an edit or change source.
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(error) => panic!("fixture author cursor read failed: {error}"),
            }
        }
    }

    fn frozen_read(&self) -> (ReadKey, ProjectEditCursor, Arc<BlueprintAuthorSnapshot>) {
        let key = self.controller.blueprint_key().unwrap();
        let cursor = self.cursor();
        let snapshot = pollster::block_on(read_blueprint_session_snapshot(
            self.session.as_ref(),
            key,
            Some(cursor),
            false,
        ))
        .unwrap();
        assert_eq!(snapshot.edit_cursor, Some(cursor));
        assert_eq!(snapshot.project_revision.value(), key.2);
        (key, cursor, snapshot)
    }

    fn edit_via_controller(&mut self, title: &str) {
        let context = self.controller.blueprint_edit_context().unwrap();
        let outcome = self.controller.apply_blueprint_edit(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::SetProperty {
                node: self.node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text(title.into()),
            },
        });
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        settle(&mut self.controller);
        assert_eq!(
            self.snapshot().document.node(self.node).unwrap().title,
            title
        );
    }

    fn edit_through_port(&mut self, title: &str) -> cell_project::ProjectSessionEditResult {
        let before = self.snapshot();
        let cursor = self.cursor();
        let command = ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_ref(
                    self.asset,
                    "blueprint.node",
                    before.graph.node_path(self.node),
                ),
                operation: "blueprint.property_set".parse().unwrap(),
                arguments: [
                    (
                        "blueprint.property_name".parse().unwrap(),
                        SemanticValue::Text("blueprint.title".into()),
                    ),
                    (
                        "blueprint.property_value".parse().unwrap(),
                        SemanticValue::Text(title.into()),
                    ),
                ]
                .into(),
                expected_revision: Some(before.document_revision),
                dry_run: false,
            },
        };
        let accepted = pollster::block_on(self.session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            "Headless source edit".into(),
            before.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            accepted.diagnostics
        );
        assert_eq!(accepted.from, cursor);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(accepted.published_revision, before.project_revision);
        self.controller
            .record_session_accepted(before.project, self.session.clone(), &accepted);
        accepted
    }

    fn fail_read_until_budget_stops(&mut self, code: ProjectSessionErrorCode) -> Arc<AtomicUsize> {
        let baseline = self.snapshot();
        let selected = self.controller.blueprint_select_node(Some(self.node));
        assert!(selected.error_code.is_none());
        self.port.fail_images(Some(code));
        let completed_reads = Arc::new(AtomicUsize::new(0));
        let counter = completed_reads.clone();
        self.controller.tasks = ProjectTaskHost::new();
        self.controller
            .tasks
            .set_completion_waker(Some(Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            })));
        // One explicit reread demand. Never reset attempted/retry state in the
        // pump: subsequent completed reads must come from the production retry lane.
        self.controller.blueprint_author.attempted = None;
        assert!(self.controller.start_blueprint_refresh().is_some());
        let maximum = if code == ProjectSessionErrorCode::Busy {
            4
        } else {
            1
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(outcome) = self.controller.poll_async()
                && code == ProjectSessionErrorCode::Busy
            {
                assert!(
                    !outcome.discard_submitted_edit,
                    "Busy must retain submitted Draft: {outcome:?}"
                );
            }
            assert!(
                completed_reads.load(Ordering::SeqCst) <= maximum,
                "read retry budget exceeded"
            );
            if code == ProjectSessionErrorCode::Busy {
                assert!(
                    Arc::ptr_eq(&self.snapshot(), &baseline),
                    "Busy discarded the last valid body"
                );
                assert_eq!(self.controller.blueprint_selected_node(), Some(self.node));
            }
            if !self.controller.has_pending_operation()
                && !self.controller.blueprint_refresh_needed()
                && completed_reads.load(Ordering::SeqCst) == maximum
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "read completions did not settle: {}",
                self.controller.blueprint_status()
            );
            std::thread::yield_now();
        }
        assert!(!self.controller.has_pending_operation());
        assert!(!self.controller.blueprint_refresh_needed());
        assert_eq!(completed_reads.load(Ordering::SeqCst), maximum);
        assert_eq!(
            self.port.full_reads.load(Ordering::SeqCst),
            0,
            "Busy/PermissionDenied cannot select the Unsupported body fallback"
        );
        for _ in 0..8 {
            let _ = self.controller.poll_async();
            assert!(
                self.controller.start_blueprint_refresh().is_none(),
                "same lease restarted blindly"
            );
            assert!(!self.controller.has_pending_operation());
            assert!(!self.controller.blueprint_refresh_needed());
            assert_eq!(completed_reads.load(Ordering::SeqCst), maximum);
            std::thread::yield_now();
        }
        completed_reads
    }
}

#[test]
fn frozen_loaded_cannot_replace_a_real_same_published_author_edit() {
    let mut f = Fixture::new();
    let (key, cursor, frozen) = f.frozen_read();
    let history_before = f.session.history_state().unwrap();
    f.edit_via_controller("New author source");
    let current = f.snapshot();
    assert_eq!(current.project_revision.value(), key.2);
    assert_eq!(current.document_revision, frozen.document_revision + 1);
    assert_ne!(current.edit_cursor, Some(cursor));
    let history = f.session.history_state().unwrap();
    assert_eq!(history.undo_len, history_before.undo_len + 1);
    let current_cursor = f.cursor();
    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::Loaded {
            session: Some(f.session.clone()),
            cursor: Some(cursor),
            key,
            result: Ok(frozen),
        });
    assert!(!outcome.discard_submitted_edit);
    assert!(
        Arc::ptr_eq(&f.snapshot(), &current),
        "stale Loaded replaced the new author source"
    );
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), current_cursor);
    assert_eq!(
        f.snapshot().document.node(f.node).unwrap().title,
        "New author source"
    );
}

#[test]
fn frozen_loaded_cannot_cross_a_session_pointer_with_the_same_project_and_cursor() {
    let mut f = Fixture::new();
    let (key, cursor, frozen) = f.frozen_read();
    let current = f.snapshot();
    let replacement = Arc::new(ReadPort::new(f.session.clone()));
    let replacement_handle: ProjectSessionHandle = replacement.clone();
    assert_eq!(replacement_handle.manifest().project_id, key.0);
    assert_eq!(replacement_handle.author_cursor().unwrap(), Some(cursor));
    assert!(!ProjectSessionHandle::ptr_eq(
        &replacement_handle,
        &f.session
    ));
    f.controller.session = Some(replacement_handle);
    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::Loaded {
            session: Some(f.session.clone()),
            cursor: Some(cursor),
            key,
            result: Ok(frozen),
        });
    assert!(!outcome.discard_submitted_edit);
    assert!(
        Arc::ptr_eq(&f.snapshot(), &current),
        "foreign binding installed a read"
    );
    assert_eq!(
        replacement.image_reads.load(Ordering::SeqCst),
        0,
        "binding rejection must precede author-image lookup"
    );
}

#[test]
fn busy_has_three_automatic_retries_and_cursor_change_reopens_the_source() {
    let mut f = Fixture::new();
    let baseline = f.snapshot();
    let completed_reads = f.fail_read_until_budget_stops(ProjectSessionErrorCode::Busy);
    // Exercise the previously missing delegate deterministically, without
    // waiting for the recovery timer or spending another read retry.
    let cursor = f.cursor();
    let history = f.session.history_state().unwrap();
    let synced = pollster::block_on(f.session.flush_session_recovery()).unwrap();
    assert_eq!(synced, cursor.seq);
    assert_eq!(f.cursor(), cursor);
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(
        f.controller.blueprint_key().unwrap().2,
        baseline.project_revision.value()
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
    assert_eq!(completed_reads.load(Ordering::SeqCst), 4);
    f.port.fail_images(None);
    let accepted = f.edit_through_port("Cursor reopened source");
    assert_eq!(
        f.controller.blueprint_key().unwrap().2,
        baseline.project_revision.value()
    );
    assert!(
        f.controller.start_blueprint_refresh().is_some(),
        "new cursor remained latched"
    );
    settle_with_completions(&mut f.controller, Some((completed_reads.as_ref(), 5)));
    assert_eq!(completed_reads.load(Ordering::SeqCst), 5);
    assert_eq!(f.snapshot().edit_cursor, Some(accepted.to));
    assert_eq!(
        f.snapshot().document_revision,
        baseline.document_revision + 1
    );
    assert_eq!(
        f.snapshot().document.node(f.node).unwrap().title,
        "Cursor reopened source"
    );
}

#[test]
fn loaded_without_a_binding_cannot_install_into_a_current_document() {
    let mut f = Fixture::new();
    let (key, cursor, frozen) = f.frozen_read();
    let current = f.snapshot();
    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::Loaded {
            session: None,
            cursor: Some(cursor),
            key,
            result: Ok(frozen),
        });
    assert!(!outcome.discard_submitted_edit);
    assert!(
        Arc::ptr_eq(&f.snapshot(), &current),
        "unbound Loaded installed into a live view"
    );
    assert_eq!(f.cursor(), cursor);
}

#[test]
fn busy_budget_resets_for_a_real_published_key_change() {
    let mut f = Fixture::new();
    let baseline = f.snapshot();
    let completed_reads = f.fail_read_until_budget_stops(ProjectSessionErrorCode::Busy);
    let node = f.node;
    let dump = |phase: &str, controller: &ProjectController, port: &ReadPort| {
        let state = &controller.blueprint_author;
        eprintln!(
            "{phase}: key={:?}; attempted={:?}; error={:?}; read_lease={:?}; retries={}; retry_requested={}; pending_edit={}; task_pending={}; background_read={}; refresh_needed={}; binding_generation={}",
            controller.blueprint_key(),
            state.attempted,
            state.error,
            state.read_lease,
            state.read_retries,
            state.read_retry_requested,
            state.pending_edit,
            controller.tasks.is_pending(),
            controller.background_read_in_flight(),
            controller.blueprint_refresh_needed(),
            controller.session_binding_generation,
        );
        let identity = |s: &BlueprintAuthorSnapshot| {
            (
                s.project,
                s.asset,
                s.project_revision,
                s.graph,
                s.document_revision,
                s.dirty,
                s.edit_cursor,
            )
        };
        eprintln!(
            "{phase}: raw_snapshot={:?}; active_snapshot={:?}; title={:?}; image_queries={}; full_queries={}; completed_reads={}",
            state.snapshot.as_deref().map(identity),
            controller.blueprint_snapshot().map(identity),
            state
                .snapshot
                .as_ref()
                .and_then(|s| s.document.node(node))
                .map(|n| &n.title),
            port.image_reads.load(Ordering::SeqCst),
            port.full_reads.load(Ordering::SeqCst),
            completed_reads.load(Ordering::SeqCst),
        );
    };
    dump("budget-stopped", &f.controller, f.port.as_ref());
    f.port.fail_images(None);
    let cursor = f.cursor();
    let saved = pollster::block_on(f.session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Publish read source".into(),
        baseline.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert_ne!(saved.command.revision, baseline.project_revision);
    eprintln!(
        "saved: published_from={:?}; published_to={:?}; saved_through={:?}; frozen_cursor={:?}",
        saved.command.diff.from_revision, saved.command.revision, saved.saved_through, cursor,
    );
    dump("saved-before-receipt", &f.controller, f.port.as_ref());
    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::SessionSaved {
            key: (
                baseline.project,
                f.asset,
                baseline.project_revision.value(),
                Some(baseline.graph),
            ),
            session: f.session.clone(),
            label: "Publish read source".into(),
            result: Ok(saved),
        });
    eprintln!("receipt: {outcome:?}");
    dump("after-receipt", &f.controller, f.port.as_ref());
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    assert_ne!(
        f.controller.blueprint_key().unwrap().2,
        baseline.project_revision.value()
    );
    assert!(f.controller.blueprint_author.attempted.is_none());
    assert!(f.controller.blueprint_author.read_lease.is_none());
    assert_eq!(f.controller.blueprint_author.read_retries, 0);
    assert!(!f.controller.blueprint_author.read_retry_requested);
    assert!(f.controller.blueprint_refresh_needed());
    assert_eq!(f.snapshot().project_revision, baseline.project_revision);
    let started = f.controller.start_blueprint_refresh();
    eprintln!("refresh_return: {started:?}");
    dump("after-start", &f.controller, f.port.as_ref());
    assert!(started.is_some(), "new Published key remained latched");
    settle_with_completions(&mut f.controller, Some((completed_reads.as_ref(), 5)));
    assert_eq!(completed_reads.load(Ordering::SeqCst), 5);
    assert!(!f.snapshot().dirty);
    assert_eq!(f.snapshot().edit_cursor, Some(cursor));
    assert!(f.controller.blueprint_author.error.is_none());
    assert_eq!(f.snapshot().document_revision, baseline.document_revision);
    assert_eq!(
        f.snapshot().document.node(f.node).unwrap().title,
        "Baseline lease"
    );
}

#[test]
fn healthy_publication_metadata_image_rebases_without_body_or_paged_reads() {
    let mut f = Fixture::with_explicit_publication(true);
    let apply = |f: &mut Fixture, kind: BlueprintEditKind| {
        let context = f.controller.blueprint_edit_context().unwrap();
        let outcome = f
            .controller
            .apply_blueprint_edit(BlueprintEditAction { context, kind });
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        settle(&mut f.controller);
        settle_recovery_work(&mut f.controller);
    };
    let mut created = Vec::new();
    for template in [
        blueprint_editor::NodeTemplate::Float,
        blueprint_editor::NodeTemplate::Add,
    ] {
        let before = f.snapshot();
        apply(
            &mut f,
            BlueprintEditKind::Create {
                template,
                position: math::Vec2::new(200. * created.len() as f32, 100.),
            },
        );
        created.push(
            f.snapshot()
                .document
                .nodes
                .iter()
                .find(|node| before.document.node(node.id).is_none())
                .unwrap()
                .id,
        );
    }
    let graph = f.snapshot();
    let from_pin = graph.document.node(created[0]).unwrap().pin_id(0).unwrap();
    let to_pin = graph.document.node(created[1]).unwrap().pin_id(0).unwrap();
    apply(
        &mut f,
        BlueprintEditKind::Connect {
            from_node: created[0],
            from_pin,
            to_node: created[1],
            to_pin,
        },
    );
    let selected = f.controller.blueprint_select_node(Some(created[0]));
    assert!(selected.error_code.is_none(), "{selected:?}");

    let baseline = f.snapshot();
    let key = f.controller.blueprint_key().unwrap();
    let cursor = f.cursor();
    let binding_generation = f.controller.session_binding_generation;
    let binding = f
        .controller
        .scene
        .authoring_binding
        .as_ref()
        .unwrap()
        .clone();
    let (source, source_published, source_generation) =
        f.controller.behavior_author_source().unwrap();
    assert!(baseline.dirty);
    assert_eq!(baseline.edit_cursor, Some(cursor));
    assert_eq!(source_published, baseline.project_revision);
    assert!(ProjectSessionHandle::ptr_eq(&source, &f.session));
    assert!(ProjectSessionHandle::ptr_eq(&binding, &f.session));
    assert_eq!(f.controller.blueprint_author.attempted, Some(key));
    assert_eq!(
        f.controller.blueprint_author.read_lease,
        Some((binding_generation, Some(cursor)))
    );
    assert!(f.controller.blueprint_author.error.is_none());
    assert!(!f.controller.blueprint_author.read_retry_requested);
    assert!(!f.controller.blueprint_author.pending_edit);
    assert!(!f.controller.has_pending_operation());
    assert!(
        !f.controller.background_read_in_flight(),
        "recovery={:?}",
        f.controller.session_recovery.drain_observations_for_test()
    );
    assert!(!f.controller.blueprint_refresh_needed());
    assert!(f.port.image_error.lock().unwrap().is_none());
    assert!(baseline.author_definition.is_some());
    assert!(
        baseline
            .document
            .connections
            .iter()
            .any(|wire| { wire.from_node == created[0] && wire.to_node == created[1] })
    );
    let logical_nodes: Vec<_> = baseline
        .document
        .nodes
        .iter()
        .map(blueprint_editor::NodeData::from)
        .collect();
    let image_reads = f.port.image_reads.load(Ordering::SeqCst);
    let full_reads = f.port.full_reads.load(Ordering::SeqCst);
    let paged_reads = f.port.paged_reads.load(Ordering::SeqCst);
    let completed_reads = Arc::new(AtomicUsize::new(0));
    let counter = completed_reads.clone();
    f.controller
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })));

    // Consume a real FormalSave result with the original healthy source lease.
    // These counters observe public port calls, not the save's internal storage IO.
    let saved = pollster::block_on(f.session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Publish healthy read source".into(),
        baseline.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert_eq!(saved.command.diff.from_revision, baseline.project_revision);
    let published = saved.command.revision;
    assert!(published.value() > baseline.project_revision.value());
    assert_eq!(saved.saved_through, cursor);
    assert_eq!(f.cursor(), cursor);
    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::SessionSaved {
            key,
            session: source.clone(),
            label: "Publish healthy read source".into(),
            result: Ok(saved),
        });
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    assert!(!outcome.discard_submitted_edit, "{outcome:?}");

    // The active projection must already be usable, before any refresh or drain.
    let current = f.controller.blueprint_snapshot().unwrap();
    assert_eq!(current.project, baseline.project);
    assert_eq!(current.asset, baseline.asset);
    assert_eq!(current.graph, baseline.graph);
    assert_eq!(current.project_revision, published);
    assert!(!current.dirty);
    assert_eq!(current.document_revision, baseline.document_revision);
    assert_eq!(current.edit_cursor, Some(cursor));
    assert!(Arc::ptr_eq(&current.document, &baseline.document));
    assert!(Arc::ptr_eq(
        current.author_definition.as_ref().unwrap(),
        baseline.author_definition.as_ref().unwrap()
    ));
    assert_eq!(
        current.author_definition.as_deref(),
        baseline.author_definition.as_deref()
    );
    assert_eq!(
        current
            .document
            .nodes
            .iter()
            .map(blueprint_editor::NodeData::from)
            .collect::<Vec<_>>(),
        logical_nodes
    );
    assert_eq!(current.document.connections, baseline.document.connections);
    assert_eq!(
        current.document.node(created[0]).unwrap().pin_id(0),
        Some(from_pin)
    );
    assert_eq!(
        current.document.node(created[1]).unwrap().pin_id(0),
        Some(to_pin)
    );
    let context = f.controller.blueprint_edit_context().unwrap();
    assert_eq!(context.project, baseline.project);
    assert_eq!(context.asset, baseline.asset);
    assert_eq!(context.graph, baseline.graph);
    assert_eq!(context.project_revision, published);
    assert_eq!(context.document_revision, baseline.document_revision);
    assert_eq!(f.controller.blueprint_selected_node(), Some(created[0]));
    assert_eq!(f.controller.session_binding_generation, binding_generation);
    assert!(ProjectSessionHandle::ptr_eq(
        f.controller.session.as_ref().unwrap(),
        &source
    ));
    assert!(ProjectSessionHandle::ptr_eq(
        f.controller.scene.authoring_binding.as_ref().unwrap(),
        &binding
    ));
    let (current_source, current_published, current_generation) =
        f.controller.behavior_author_source().unwrap();
    assert!(ProjectSessionHandle::ptr_eq(&current_source, &source));
    assert_eq!(current_published, published);
    assert_eq!(current_generation, source_generation);
    assert_eq!(f.cursor(), cursor);
    assert_eq!(
        f.controller.blueprint_key(),
        Some((
            baseline.project,
            baseline.asset,
            published.value(),
            Some(baseline.graph)
        ))
    );
    assert_eq!(
        f.controller.blueprint_author.attempted,
        f.controller.blueprint_key()
    );
    assert_eq!(
        f.controller.blueprint_author.read_lease,
        Some((binding_generation, Some(cursor)))
    );
    assert!(f.port.image_reads.load(Ordering::SeqCst) > image_reads);

    // Publication changes the independent resource-creation capability key.
    // Drain its asynchronous receipt before requiring the whole App to be idle;
    // the healthy Blueprint lease must not dispatch or replace any author body.
    let publication_history = f.session.history_state().unwrap();
    let publication_image_reads = f.port.image_reads.load(Ordering::SeqCst);
    let capability_deadline = Instant::now() + Duration::from_secs(10);
    f.controller.refresh_asset_creation_capabilities();
    loop {
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(!f.controller.has_pending_operation());
        assert_eq!(completed_reads.load(Ordering::SeqCst), 0);
        assert!(!f.controller.blueprint_refresh_needed());
        assert!(f.controller.blueprint_author.error.is_none());
        assert_eq!(
            f.port.image_reads.load(Ordering::SeqCst),
            publication_image_reads
        );
        assert_eq!(f.port.full_reads.load(Ordering::SeqCst), full_reads);
        assert_eq!(f.port.paged_reads.load(Ordering::SeqCst), paged_reads);
        let current = f.controller.blueprint_snapshot().unwrap();
        assert!(Arc::ptr_eq(&current.document, &baseline.document));
        assert!(Arc::ptr_eq(
            current.author_definition.as_ref().unwrap(),
            baseline.author_definition.as_ref().unwrap()
        ));
        assert_eq!(current.edit_cursor, Some(cursor));
        assert_eq!(f.session.edit_cursor().unwrap(), cursor);
        assert_eq!(f.session.history_state().unwrap(), publication_history);

        // Only the observed capability lane may be pending. Active-source
        // retirement_retry is not IO; retain the original recovery drain proof.
        let recovery = f.controller.session_recovery.drain_observations_for_test();
        assert!(
            recovery.iter().all(|state| {
                !state.task_host_pending
                    && state.pending_through.is_none()
                    && !state.observation_catchup_pending
                    && state.latest_edit_seq
                        <= state.recovery_synced_seq.max(state.saved_through_seq)
            }),
            "unexpected recovery work while draining capabilities: {recovery:?}"
        );
        assert!(!f.controller.blueprint_capabilities.needs_poll());
        assert!(!f.controller.model_previews.read_in_flight());
        assert!(!f.controller.author_material_previews.read_in_flight());
        assert!(!f.controller.material_draft_previews.read_in_flight());
        assert!(!f.controller.material_previews.read_in_flight());
        assert!(!f.controller.images.read_in_flight());
        assert!(!f.controller.asset_thumbnails.read_in_flight());
        assert!(!f.controller.recipe_previews.read_in_flight());
        #[cfg(feature = "pathtrace")]
        assert!(!f.controller.model_traces.read_in_flight());
        if !f.controller.asset_creation.needs_poll() {
            break;
        }
        assert!(
            Instant::now() < capability_deadline,
            "publication capability receipt did not settle; worker={}; recovery={recovery:?}",
            f.controller.asset_creation.worker_pending()
        );
        std::thread::yield_now();
    }

    for iteration in 0..8 {
        assert!(f.controller.start_blueprint_refresh().is_none());
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(!f.controller.has_pending_operation());
        // Observe existing state only: do not query the source or dispatch work
        // while identifying which independent read lane owns the pending gate.
        #[cfg(feature = "pathtrace")]
        let model_trace_pending = f.controller.model_traces.read_in_flight();
        #[cfg(not(feature = "pathtrace"))]
        let model_trace_pending = false;
        let current_body = f.controller.blueprint_author.snapshot.as_ref();
        let lane_diagnostic = format!(
            "iteration={iteration}; background={}; recovery_operation={}; recovery={:?}; \
             blueprint_capabilities={}; asset_creation_worker={}; asset_creation_needs_poll={}; \
             asset_creation_key_basis=(project={:?}, published={:?}, cursor={cursor:?}, binding={}); \
             asset_creation_private_key=not_observed; model_trace={model_trace_pending}; \
             model={}; author_material={}; draft_material={}; material={}; image={}; thumbnail={}; recipe={}; \
             blueprint_key={:?}; attempted={:?}; read_lease={:?}; retry_requested={}; author_error={:?}; \
             main_completions={}; image_reads={}; full_reads={}/{}; paged_reads={}/{}; document_arc_same={}",
            f.controller.background_read_in_flight(),
            f.controller.session.as_ref().is_some_and(|source| f
                .controller
                .session_recovery
                .source_operation_in_flight(source)),
            f.controller.session_recovery.drain_observations_for_test(),
            f.controller.blueprint_capabilities.needs_poll(),
            f.controller.asset_creation.worker_pending(),
            f.controller.asset_creation.needs_poll(),
            baseline.project,
            f.controller.document_revision,
            f.controller.session_binding_generation,
            f.controller.model_previews.read_in_flight(),
            f.controller.author_material_previews.read_in_flight(),
            f.controller.material_draft_previews.read_in_flight(),
            f.controller.material_previews.read_in_flight(),
            f.controller.images.read_in_flight(),
            f.controller.asset_thumbnails.read_in_flight(),
            f.controller.recipe_previews.read_in_flight(),
            f.controller.blueprint_key(),
            f.controller.blueprint_author.attempted,
            f.controller.blueprint_author.read_lease,
            f.controller.blueprint_author.read_retry_requested,
            f.controller.blueprint_author.error,
            completed_reads.load(Ordering::SeqCst),
            f.port.image_reads.load(Ordering::SeqCst),
            f.port.full_reads.load(Ordering::SeqCst),
            full_reads,
            f.port.paged_reads.load(Ordering::SeqCst),
            paged_reads,
            current_body.is_some_and(|current| Arc::ptr_eq(&current.document, &baseline.document)),
        );
        eprintln!("healthy publication read lanes: {lane_diagnostic}");
        assert!(
            !f.controller.background_read_in_flight(),
            "{lane_diagnostic}"
        );
        assert!(!f.controller.blueprint_refresh_needed());
        assert!(f.controller.blueprint_author.error.is_none());
        assert_eq!(completed_reads.load(Ordering::SeqCst), 0);
        assert_eq!(f.port.full_reads.load(Ordering::SeqCst), full_reads);
        assert_eq!(f.port.paged_reads.load(Ordering::SeqCst), paged_reads);
        assert!(Arc::ptr_eq(
            &f.controller.blueprint_snapshot().unwrap().document,
            &baseline.document
        ));
    }
}

#[test]
fn permission_denied_does_not_retry_the_same_source_or_fall_back_to_bytes() {
    let mut f = Fixture::new();
    f.fail_read_until_budget_stops(ProjectSessionErrorCode::PermissionDenied);
    assert!(f.controller.blueprint_author.error.is_some());
}

#[test]
fn expected_cursor_checks_author_cursor_synchronously_before_reading_a_body() {
    let mut f = Fixture::new();
    let (key, cursor, _) = f.frozen_read();
    f.edit_via_controller("New cursor");
    f.port.fail_images(None);
    let error = pollster::block_on(read_blueprint_session_snapshot(
        f.session.as_ref(),
        key,
        Some(cursor),
        false,
    ))
    .err()
    .expect("stale expected cursor must fail");
    assert_eq!(error.code(), ProjectSessionErrorCode::RevisionConflict);
    assert_eq!(f.port.image_reads.load(Ordering::SeqCst), 0);
    assert_eq!(f.port.full_reads.load(Ordering::SeqCst), 0);
    let current_cursor = f.cursor();
    f.port.deny_author_cursor.store(true, Ordering::SeqCst);
    let error = pollster::block_on(read_blueprint_session_snapshot(
        f.session.as_ref(),
        key,
        Some(current_cursor),
        false,
    ))
    .err()
    .expect("author_cursor denial must not be erased by edit_cursor");
    assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
    assert_eq!(f.port.image_reads.load(Ordering::SeqCst), 0);
    assert_eq!(f.port.full_reads.load(Ordering::SeqCst), 0);
}

#[test]
fn core_author_undo_then_tab_return_does_not_reuse_a_same_published_stale_body() {
    let mut f = Fixture::new();
    f.edit_via_controller("Before Core undo");
    let cached = f.snapshot();
    let cursor = f.cursor();
    let history = f.session.history_state().unwrap();
    f.controller.suspend_author_surface();
    assert!(f.controller.blueprint_edit_context().is_none());
    assert!(Arc::ptr_eq(&f.snapshot(), &cached));

    // The inactive tab receives no controller edit delivery. Core still owns
    // the real Undo, author revision, cursor, and history through the same port.
    let accepted = pollster::block_on(f.session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::Undo,
        "Core author Undo while tab is inactive".into(),
        cached.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        accepted.diagnostics
    );
    assert_eq!(accepted.published_revision, cached.project_revision);
    assert_eq!(accepted.from, cursor);
    assert_eq!(accepted.to.seq, cursor.seq + 1);
    assert_eq!(accepted.history.undo_len + 1, history.undo_len);
    assert_eq!(accepted.history.redo_len, history.redo_len + 1);

    let image = f
        .session
        .session_author_image(
            cached.project,
            f.asset,
            cached.project_revision,
            accepted.to,
            32 * 1024 * 1024,
        )
        .unwrap();
    assert_eq!(image.document.revision + 1, cached.document_revision);
    let current = f.session.current_explorer_snapshot().unwrap();
    assert_eq!(current.generation, cached.project_revision.value());
    assert!(
        !f.controller
            .try_rebase_retained_blueprint(f.asset, &current),
        "same Published revision cannot prove the inactive author body unchanged"
    );
    assert!(f.controller.blueprint_author.attempted.is_none());

    let opened = f.controller.open_document(cached.project, f.asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle(&mut f.controller);
    let delivered = f.snapshot();
    assert!(!Arc::ptr_eq(&delivered, &cached));
    assert_eq!(delivered.project_revision, cached.project_revision);
    assert_eq!(delivered.document_revision, image.document.revision);
    assert_eq!(delivered.edit_cursor, Some(accepted.to));
    assert_eq!(
        delivered.document.node(f.node).unwrap().title,
        "Baseline lease"
    );
    assert_eq!(f.session.history_state().unwrap(), accepted.history);
    assert_eq!(f.cursor(), accepted.to);
}

#[test]
fn unsupported_auxiliary_image_cannot_authorize_a_stale_loaded_source() {
    let mut f = Fixture::new();
    let (key, cursor, frozen) = f.frozen_read();
    f.edit_via_controller("Source remains authoritative");
    let current = f.snapshot();
    f.port
        .fail_images(Some(ProjectSessionErrorCode::Unsupported));
    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::Loaded {
            session: Some(f.session.clone()),
            cursor: Some(cursor),
            key,
            result: Ok(frozen),
        });
    assert!(!outcome.discard_submitted_edit);
    assert!(Arc::ptr_eq(&f.snapshot(), &current));
    assert_eq!(
        f.port.full_reads.load(Ordering::SeqCst),
        0,
        "an unavailable auxiliary image cannot become author permission"
    );
}

#[test]
fn late_loaded_cursor_busy_retains_decoded_candidate_without_restarting_the_reader() {
    let mut f = Fixture::with_explicit_publication(true);
    settle_recovery_work(&mut f.controller);
    let (key, cursor, candidate) = f.frozen_read();
    let before = f.snapshot();
    let history = f.session.history_state().unwrap();
    assert!(
        !Arc::ptr_eq(&before, &candidate),
        "fixture must deliver a distinct real decoded Arc"
    );
    let selected = f.controller.blueprint_select_node(Some(f.node));
    assert!(selected.error_code.is_none(), "{selected:?}");
    f.port.arm_closing_cursor_busy(1);

    let outcome = f
        .controller
        .apply_blueprint_event(BlueprintTaskEvent::Loaded {
            key,
            session: Some(f.session.clone()),
            cursor: Some(cursor),
            result: Ok(candidate.clone()),
        });
    assert_eq!(
        f.port.closing_cursor_proofs.load(Ordering::SeqCst),
        1,
        "only the last synchronous closing cursor read must receive the fault"
    );
    f.port.assert_qualification_pure();
    assert!(
        Arc::ptr_eq(&f.snapshot(), &before),
        "Busy must retain the installed baseline"
    );
    assert_eq!(f.controller.blueprint_selected_node(), Some(f.node));
    // Original implementation reports Busy and drops the decoded Arc here.
    // The retained continuation must expose author-read debt without a new read.
    assert!(
        outcome.error_code.is_none(),
        "late Busy lost a successfully decoded Blueprint candidate: {outcome:?}"
    );
    assert!(f.controller.has_pending_author_operation());
    assert!(f.controller.blueprint_refresh_needed());

    let deadline = Instant::now() + Duration::from_secs(10);
    while !Arc::ptr_eq(&f.snapshot(), &candidate) {
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        f.port.assert_qualification_pure();
        assert!(
            Instant::now() < deadline,
            "decoded qualification did not finish"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!f.controller.blueprint_refresh_needed());
    assert!(!f.controller.has_pending_author_operation());
    assert_eq!(f.controller.blueprint_selected_node(), Some(f.node));
    assert_eq!(f.port.closing_cursor_proofs.load(Ordering::SeqCst), 2);
    assert_eq!(
        f.port.image_reads.load(Ordering::SeqCst),
        1,
        "only the original final metadata image proof runs after cursor recovery"
    );
    f.port.assert_qualification_pure();
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), cursor);
}

fn qualification_fixture() -> (
    Fixture,
    ReadKey,
    ProjectEditCursor,
    Arc<BlueprintAuthorSnapshot>,
) {
    let mut f = Fixture::with_explicit_publication(true);
    settle_recovery_work(&mut f.controller);
    let (key, cursor, candidate) = f.frozen_read();
    (f, key, cursor, candidate)
}

fn deliver_decoded(
    f: &mut Fixture,
    key: ReadKey,
    cursor: ProjectEditCursor,
    candidate: &Arc<BlueprintAuthorSnapshot>,
) -> ProjectControllerOutcome {
    f.controller
        .apply_blueprint_event(BlueprintTaskEvent::Loaded {
            key,
            session: Some(f.session.clone()),
            cursor: Some(cursor),
            result: Ok(candidate.clone()),
        })
}

fn qualification_due(controller: &mut ProjectController) {
    if let Some(retained) = controller.blueprint_author.snapshot_qualification.as_mut() {
        retained.due = web_time::Instant::now();
    }
}

fn finish_qualification(f: &mut Fixture) -> Vec<ProjectControllerOutcome> {
    let mut outcomes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while f
        .controller
        .blueprint_author
        .snapshot_qualification
        .is_some()
    {
        qualification_due(&mut f.controller);
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            outcomes.push(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "original Blueprint qualification did not finish"
        );
        std::thread::yield_now();
    }
    outcomes
}

#[test]
fn closing_image_busy_keeps_the_same_decoded_arc_and_selection() {
    let (mut f, key, cursor, candidate) = qualification_fixture();
    let baseline = f.snapshot();
    let history = f.session.history_state().unwrap();
    assert!(
        f.controller
            .blueprint_select_node(Some(f.node))
            .error_code
            .is_none()
    );
    f.port.arm_qualification();
    f.port
        .arm_proof(ProofStage::ClosingImage, ProjectSessionErrorCode::Busy, 1);
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
    assert!(Arc::ptr_eq(
        &f.controller
            .blueprint_author
            .snapshot_qualification
            .as_ref()
            .unwrap()
            .snapshot,
        &candidate,
    ));
    assert!(
        finish_qualification(&mut f)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &candidate));
    assert_eq!(f.port.closing_image_proofs.load(Ordering::SeqCst), 2);
    assert_eq!(f.controller.blueprint_selected_node(), Some(f.node));
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), cursor);
    f.port.assert_qualification_pure();
}

#[test]
fn exactly_four_closing_attempts_share_asset_cursor_and_image_busy_frontier() {
    let (mut f, key, cursor, candidate) = qualification_fixture();
    let baseline = f.snapshot();
    let history = f.session.history_state().unwrap();
    f.port.arm_qualification();
    f.port.arm_proof(
        ProofStage::ClosingAssetView,
        ProjectSessionErrorCode::Busy,
        1,
    );
    f.port
        .arm_proof(ProofStage::ClosingCursor, ProjectSessionErrorCode::Busy, 1);
    f.port.arm_proof(
        ProofStage::ClosingImage,
        ProjectSessionErrorCode::Busy,
        usize::MAX,
    );
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    let outcomes = finish_qualification(&mut f);
    assert_eq!(
        outcomes.last().unwrap().error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    assert_eq!(f.port.closing_asset_proofs.load(Ordering::SeqCst), 4);
    assert_eq!(f.port.closing_cursor_proofs.load(Ordering::SeqCst), 3);
    assert_eq!(f.port.closing_image_proofs.load(Ordering::SeqCst), 2);
    assert_eq!(f.controller.blueprint_author.read_retries, 3);
    assert!(!f.controller.blueprint_author.read_retry_requested);
    assert!(!f.controller.blueprint_refresh_needed());
    for _ in 0..8 {
        let _ = f.controller.poll_async_without_publication();
    }
    assert_eq!(
        f.port.closing_asset_proofs.load(Ordering::SeqCst),
        4,
        "poll cannot open a second qualification budget"
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), cursor);
    f.port.assert_qualification_pure();
}

#[test]
fn fresh_asset_authorization_denial_and_unsupported_are_terminal_after_deferral() {
    for code in [
        ProjectSessionErrorCode::PermissionDenied,
        ProjectSessionErrorCode::Unsupported,
    ] {
        let (mut f, key, cursor, candidate) = qualification_fixture();
        let baseline = f.snapshot();
        let history = f.session.history_state().unwrap();
        f.port.arm_closing_cursor_busy(1);
        assert!(
            deliver_decoded(&mut f, key, cursor, &candidate)
                .error_code
                .is_none()
        );
        f.port.arm_proof(ProofStage::ClosingAssetView, code, 1);
        let outcomes = finish_qualification(&mut f);
        assert_eq!(
            outcomes.last().unwrap().error_code,
            Some(ProjectControllerErrorCode::Session(code))
        );
        assert_eq!(f.port.closing_asset_proofs.load(Ordering::SeqCst), 2);
        assert_eq!(
            f.port.closing_cursor_proofs.load(Ordering::SeqCst),
            1,
            "failed fresh authorization cannot fall through to a cursor proof"
        );
        assert_eq!(f.port.closing_image_proofs.load(Ordering::SeqCst), 0);
        assert!(!f.controller.blueprint_author.read_retry_requested);
        assert!(!f.controller.blueprint_refresh_needed());
        assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
        assert_eq!(f.session.history_state().unwrap(), history);
        assert_eq!(f.cursor(), cursor);
        f.port.assert_qualification_pure();
    }
}

#[test]
fn non_busy_closing_metadata_failure_is_terminal_without_body_fallback() {
    let (mut f, key, cursor, candidate) = qualification_fixture();
    let baseline = f.snapshot();
    f.port.arm_closing_cursor_busy(1);
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    f.port.arm_proof(
        ProofStage::ClosingImage,
        ProjectSessionErrorCode::PermissionDenied,
        1,
    );
    let outcomes = finish_qualification(&mut f);
    assert_eq!(
        outcomes.last().unwrap().error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::PermissionDenied
        ))
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
    assert!(!f.controller.blueprint_refresh_needed());
    f.port.assert_qualification_pure();
}

#[test]
fn unread_failures_and_decoded_qualification_share_the_original_four_attempts() {
    let (mut f, _key, cursor, _candidate) = qualification_fixture();
    let history = f.session.history_state().unwrap();
    let before_workers = f.port.worker_cursor_proofs.load(Ordering::SeqCst);
    // Each immutable image stage already has nine bounded attempts. Fail two
    // complete readers without losing their original captured author cursor.
    f.port
        .arm_proof(ProofStage::ReaderImage, ProjectSessionErrorCode::Busy, 18);
    f.port.arm_proof(
        ProofStage::ClosingCursor,
        ProjectSessionErrorCode::Busy,
        usize::MAX,
    );
    f.controller.blueprint_author.attempted = None;
    assert!(f.controller.start_blueprint_refresh().is_some());
    let deadline = Instant::now() + Duration::from_secs(10);
    while f
        .controller
        .blueprint_author
        .snapshot_qualification
        .is_none()
    {
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            assert!(
                outcome.error_code.is_none()
                    || outcome.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        )),
                "{outcome:?}"
            );
        }
        assert!(
            Instant::now() < deadline,
            "third original reader did not decode"
        );
        std::thread::yield_now();
    }
    assert_eq!(
        f.port.worker_cursor_proofs.load(Ordering::SeqCst) - before_workers,
        3
    );
    assert_eq!(f.controller.blueprint_author.read_retries, 2);
    assert_eq!(
        f.controller
            .blueprint_author
            .snapshot_qualification
            .as_ref()
            .unwrap()
            .attempts,
        3
    );
    // From this point the third reader's actual decoded Arc must suffice.
    f.port.arm_qualification();
    f.port.arm_proof(
        ProofStage::ClosingCursor,
        ProjectSessionErrorCode::Busy,
        usize::MAX,
    );
    let outcomes = finish_qualification(&mut f);
    assert_eq!(
        outcomes.last().unwrap().error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    assert_eq!(
        f.port.closing_cursor_proofs.load(Ordering::SeqCst),
        1,
        "two unread failures plus one closing failure leave only the fourth attempt"
    );
    assert_eq!(f.controller.blueprint_author.read_retries, 3);
    assert!(!f.controller.blueprint_refresh_needed());
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), cursor);
    f.port.assert_qualification_pure();
}

#[test]
fn unknown_worker_cursor_busy_cannot_renew_the_original_four_read_frontier() {
    let (mut f, _key, cursor, _candidate) = qualification_fixture();
    let baseline = f.snapshot();
    let history = f.session.history_state().unwrap();
    let before_workers = f.port.worker_cursor_proofs.load(Ordering::SeqCst);
    f.port.arm_qualification();
    f.port.arm_proof(
        ProofStage::WorkerCursor,
        ProjectSessionErrorCode::Busy,
        usize::MAX,
    );
    f.controller.blueprint_author.attempted = None;
    assert!(f.controller.start_blueprint_refresh().is_some());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            assert!(
                outcome.error_code.is_none()
                    || outcome.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        )),
                "{outcome:?}"
            );
            assert!(
                !outcome.discard_submitted_edit,
                "readonly capture failure is not a rejected author command"
            );
        }
        let workers = f.port.worker_cursor_proofs.load(Ordering::SeqCst) - before_workers;
        assert!(
            workers <= 4,
            "unknown captured cursor renewed a false source epoch: workers={workers} retries={} lease={:?}",
            f.controller.blueprint_author.read_retries,
            f.controller.blueprint_author.read_lease
        );
        if workers == 4
            && !f.controller.tasks.is_pending()
            && !f.controller.blueprint_refresh_needed()
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "original unknown-cursor frontier did not stop"
        );
        std::thread::yield_now();
    }
    assert_eq!(f.controller.blueprint_author.read_retries, 3);
    assert!(!f.controller.blueprint_author.read_retry_requested);
    assert!(
        f.controller
            .blueprint_author
            .snapshot_qualification
            .is_none()
    );
    for _ in 0..16 {
        let _ = f.controller.poll_async_without_publication();
    }
    assert_eq!(
        f.port.worker_cursor_proofs.load(Ordering::SeqCst) - before_workers,
        4,
        "later polls must not mistake None-to-Some observation for a new author epoch"
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), cursor);
    f.port.assert_qualification_pure();
}

#[test]
fn retired_source_binding_key_graph_and_view_generation_never_install_old_candidates() {
    for retirement in ["source", "binding", "asset", "graph", "generation"] {
        let (mut f, key, cursor, candidate) = qualification_fixture();
        let baseline = f.snapshot();
        f.port.arm_closing_cursor_busy(1);
        assert!(
            deliver_decoded(&mut f, key, cursor, &candidate)
                .error_code
                .is_none()
        );
        let newer_request = match retirement {
            "source" => {
                f.controller.session = Some(f.port.inner.clone());
                false
            }
            "binding" => {
                f.controller.session_binding_generation += 1;
                false
            }
            "asset" => {
                let asset = cell_id::SystemIdGenerator.generate();
                f.controller.active_document = Some((asset, EditorKind::Blueprint));
                true
            }
            "graph" => {
                let GraphTarget::Definition { definition, .. } = candidate.graph;
                f.controller.blueprint_author.graph_targets.insert(
                    (key.0, key.1),
                    GraphTarget::Definition {
                        definition,
                        graph: cell_id::SystemIdGenerator.generate(),
                    },
                );
                true
            }
            "generation" => {
                f.controller
                    .blueprint_author
                    .generation
                    .fetch_add(1, Ordering::AcqRel);
                true
            }
            _ => unreachable!(),
        };
        if newer_request {
            f.controller.blueprint_author.attempted = f.controller.blueprint_key();
            f.controller.blueprint_author.read_retry_requested = true;
            f.controller.blueprint_author.error = Some("new view owns this read intent".into());
        }
        let outcomes = finish_qualification(&mut f);
        assert!(outcomes.iter().all(|outcome| outcome.error_code.is_none()));
        assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
        assert_eq!(
            f.port.closing_cursor_proofs.load(Ordering::SeqCst),
            1,
            "retired identity must be checked before any new proof"
        );
        assert_eq!(
            f.controller.blueprint_author.read_retry_requested, newer_request,
            "retiring {retirement} must only clear the old candidate's own intent"
        );
        f.port.assert_qualification_pure();
    }
}

#[test]
fn a_real_author_cursor_change_rejects_the_candidate_without_replaying_its_command() {
    let (mut f, key, cursor, candidate) = qualification_fixture();
    let baseline = f.snapshot();
    f.port.arm_closing_cursor_busy(1);
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    f.port.qualification_armed.store(false, Ordering::SeqCst);
    let accepted = f.edit_through_port("Independent accepted author change");
    let history = f.session.history_state().unwrap();
    f.port.arm_qualification();
    let outcomes = finish_qualification(&mut f);
    assert_eq!(
        outcomes.last().unwrap().error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &baseline));
    assert!(
        f.controller.blueprint_refresh_needed(),
        "new source may request its own authorized reader"
    );
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), accepted.to);
    f.port.assert_qualification_pure();
}

#[test]
fn a_real_original_recovery_worker_delays_closing_without_spending_an_attempt() {
    let (mut f, _key, _cursor, _candidate) = qualification_fixture();
    // Establish a real new recovery prefix before freezing the candidate.
    let accepted = f.edit_through_port("Original recovery prefix");
    let (key, cursor, candidate) = f.frozen_read();
    assert_eq!(cursor, accepted.to);
    let history = f.session.history_state().unwrap();
    let gate = Arc::new(RecoveryReadGate::default());
    let release = ReleaseRecovery(gate.clone());
    *f.port.recovery_gate.lock().unwrap() = Some(gate.clone());
    assert!(
        f.controller
            .session_recovery
            .tick_after_for_test(30_000)
            .is_none()
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate.entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "original recovery worker was not dispatched"
        );
        std::thread::yield_now();
    }
    assert!(
        f.controller
            .session_recovery
            .source_operation_in_flight(&f.session)
    );
    assert!(f.controller.background_read_in_flight());
    f.port.arm_qualification();
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    for _ in 0..16 {
        qualification_due(&mut f.controller);
        let _ = f.controller.poll_async_without_publication();
    }
    assert_eq!(f.port.closing_asset_proofs.load(Ordering::SeqCst), 0);
    assert_eq!(f.port.closing_cursor_proofs.load(Ordering::SeqCst), 0);
    assert_eq!(
        f.controller
            .blueprint_author
            .snapshot_qualification
            .as_ref()
            .unwrap()
            .attempts,
        0
    );
    drop(release);
    assert!(
        finish_qualification(&mut f)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &candidate));
    assert_eq!(f.port.closing_asset_proofs.load(Ordering::SeqCst), 1);
    assert_eq!(f.port.closing_cursor_proofs.load(Ordering::SeqCst), 1);
    assert_eq!(f.session.history_state().unwrap(), history);
    assert_eq!(f.cursor(), accepted.to);
    f.port.assert_qualification_pure();
}

#[test]
fn fourth_reader_waiting_for_original_root_io_still_has_its_first_closing_proof() {
    let (mut f, key, cursor, candidate) = qualification_fixture();
    // This is the boundary state established by three earlier reader failures.
    // The separate shared-frontier test drives real failed readers to that lane.
    f.controller.blueprint_author.read_retries = 3;
    let (sender, receiver) = std::sync::mpsc::channel();
    let source = f.session.clone();
    let original = candidate.clone();
    let task = f.controller.dispatch_task(
        move || async move {
            receiver.recv().unwrap();
            ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Loaded {
                key,
                session: Some(source),
                cursor: Some(cursor),
                result: Ok(original),
            })
        },
        "original controlled Blueprint reader completion".into(),
    );
    assert!(task.error_code.is_none());
    f.port.arm_qualification();
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    assert_eq!(
        f.controller
            .blueprint_author
            .snapshot_qualification
            .as_ref()
            .unwrap()
            .attempts,
        3
    );
    for _ in 0..8 {
        qualification_due(&mut f.controller);
        let _ = f.controller.poll_async_without_publication();
    }
    assert_eq!(f.port.closing_cursor_proofs.load(Ordering::SeqCst), 0);
    sender.send(()).unwrap();
    assert!(
        finish_qualification(&mut f)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &candidate));
    assert_eq!(
        f.port.closing_cursor_proofs.load(Ordering::SeqCst),
        1,
        "waiting was not a fifth attempt; fourth reader still owns its first closing check"
    );
    f.port.assert_qualification_pure();
}

#[test]
fn saved_candidate_qualification_preserves_original_publication_and_history() {
    let (mut f, _key, _cursor, _candidate) = qualification_fixture();
    let saved = f.controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    // Save has its own task host. A settled reader/recovery lane does not prove
    // that the original publication receipt has been consumed.
    let deadline = Instant::now() + Duration::from_secs(10);
    while f.controller.has_pending_publication() {
        if let Some(outcome) = f.controller.poll_async_without_publication() {
            assert!(
                outcome.error_code.is_none(),
                "original Save failed: {outcome:?}"
            );
        }
        assert!(
            Instant::now() < deadline,
            "original Save receipt did not finish"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&mut f.controller);
    settle_recovery_work(&mut f.controller);
    let (key, cursor, candidate) = f.frozen_read();
    assert!(!candidate.dirty);
    assert!(f.session.session_is_fully_published(key.0, cursor).unwrap());
    let history = f.session.history_state().unwrap();
    let published = candidate.project_revision;
    f.port.arm_closing_cursor_busy(1);
    assert!(
        deliver_decoded(&mut f, key, cursor, &candidate)
            .error_code
            .is_none()
    );
    assert!(
        finish_qualification(&mut f)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert!(Arc::ptr_eq(&f.snapshot(), &candidate));
    assert!(!f.snapshot().dirty);
    assert_eq!(f.snapshot().project_revision, published);
    assert_eq!(f.cursor(), cursor);
    assert_eq!(f.session.history_state().unwrap(), history);
    assert!(f.session.session_is_fully_published(key.0, cursor).unwrap());
    f.port.assert_qualification_pure();
}
