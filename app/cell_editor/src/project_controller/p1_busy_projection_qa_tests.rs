//! Exact Native receipt/root-lease Busy injection; no command replay or fake roots.
#![cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
use super::*;
use cell_project::*;
use db::{ProjectManifest, ResourceCatalog};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
#[path = "s2_receipt_scheduler_tests.rs"]
mod s2_receipt_scheduler;

struct BusyPort {
    #[cfg(feature = "resource-mutex-test-support")]
    resource_root_gate: Mutex<Option<Arc<s2_receipt_scheduler::resource_mutex_busy::RootReadGate>>>,
    inner: ProjectSessionHandle,
    arm: AtomicBool,
    busy_to: Mutex<Option<ProjectEditCursor>>,
    accepts: AtomicUsize,
    legacy_accepts: AtomicUsize,
    images: AtomicUsize,
    full: AtomicUsize,
    roots: AtomicUsize,
    busy_hits: AtomicUsize,
    remaining_busy: AtomicUsize,
    capability_gate: Mutex<Option<Arc<s2_receipt_scheduler::CapabilityGate>>>,
    capability_busy_once: AtomicBool,
    accepted_receipts: Mutex<Vec<ProjectSessionEditReceipt>>,
    result_pages: Mutex<Vec<(ProjectChangeSetRef, usize, usize)>>,
    result_page_limit: AtomicUsize,
    presentation_read_only: AtomicBool,
    lease_validation_error: Mutex<Option<ProjectSessionErrorCode>>,
    lease_validation_checks: AtomicUsize,
}
impl BusyPort {
    fn new(inner: ProjectSessionHandle) -> Self {
        Self {
            #[cfg(feature = "resource-mutex-test-support")]
            resource_root_gate: Mutex::new(None),
            inner,
            arm: AtomicBool::new(false),
            busy_to: Mutex::new(None),
            accepts: AtomicUsize::new(0),
            legacy_accepts: AtomicUsize::new(0),
            images: AtomicUsize::new(0),
            full: AtomicUsize::new(0),
            roots: AtomicUsize::new(0),
            busy_hits: AtomicUsize::new(0),
            remaining_busy: AtomicUsize::new(1),
            capability_gate: Mutex::new(None),
            capability_busy_once: AtomicBool::new(false),
            accepted_receipts: Mutex::new(Vec::new()),
            result_pages: Mutex::new(Vec::new()),
            result_page_limit: AtomicUsize::new(usize::MAX),
            presentation_read_only: AtomicBool::new(false),
            lease_validation_error: Mutex::new(None),
            lease_validation_checks: AtomicUsize::new(0),
        }
    }
}
impl ProjectSessionQueryPort for BusyPort {
    fn query_effective_capabilities(
        &self,
        query: ProjectEffectiveCapabilitiesQuery,
    ) -> ProjectSessionFuture<'_, ProjectEffectiveCapabilities> {
        Box::pin(async move {
            let gate = query
                .asset
                .and_then(|_| self.capability_gate.lock().unwrap().clone());
            if let Some(gate) = gate {
                gate.wait();
            }
            if query.asset.is_some() && self.capability_busy_once.swap(false, Ordering::SeqCst) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "S2 capability retry",
                    "one controlled transient read failure",
                ));
            }
            self.inner.query_effective_capabilities(query).await
        })
    }

    fn capture_resource_package_source(
        &self,
        _project: db::ProjectId,
        _revision: cell_project::ProjectRevision,
        _cursor: Option<cell_project::ProjectEditCursor>,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ResourcePackageSourceHead> {
        self.inner
            .capture_resource_package_source(_project, _revision, _cursor, _context)
    }
    fn verify_resource_package_source(
        &self,
        _source: &cell_project::ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.verify_resource_package_source(_source)
    }
    fn prepared_session_edit_outcome<'a>(
        &'a self,
        _ticket: &'a cell_project::ProjectPreparedOutcomeTicket,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'a, Option<cell_project::ProjectSessionEditResult>> {
        self.inner
            .prepared_session_edit_outcome(_ticket, _expected_edit)
    }
    fn supports_local_paths(&self) -> bool {
        self.inner.supports_local_paths()
    }
    fn query_local_project_root(
        &self,
        _project: db::ProjectId,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, std::path::PathBuf> {
        self.inner
            .query_local_project_root(_project, _expected_revision)
    }
    fn prepared_command_outcome<'a>(
        &'a self,
        _ticket: &'a cell_project::ProjectPreparedOutcomeTicket,
    ) -> ProjectSessionFuture<'a, cell_project::ProjectPreparedCommandOutcome> {
        self.inner.prepared_command_outcome(_ticket)
    }
    fn authorize_asset_views(
        &self,
        _project: db::ProjectId,
        _assets: &[db::AssetId],
        _expected_revision: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner
            .authorize_asset_views(_project, _assets, _expected_revision)
    }
    fn authorize_saved_publication_asset_views(
        &self,
        _project: db::ProjectId,
        _assets: &[db::AssetId],
        _expected_revision: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner
            .authorize_saved_publication_asset_views(_project, _assets, _expected_revision)
    }
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.inner.has_unsaved_author_changes()
    }
    fn edit_cursor(&self) -> Result<cell_project::ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    fn session_is_fully_published(
        &self,
        _project: db::ProjectId,
        _expected: cell_project::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(_project, _expected)
    }
    fn query_session_lifecycle(
        &self,
        _project: db::ProjectId,
        _expected_revision: cell_project::ProjectRevision,
        _expected_cursor: cell_project::ProjectEditCursor,
    ) -> Result<cell_project::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        self.inner
            .query_session_lifecycle(_project, _expected_revision, _expected_cursor)
    }
    fn session_edit_result_byte_page(
        &self,
        _reference: &cell_project::ProjectChangeSetRef,
        _offset: usize,
        _limit: usize,
        _max_bytes: usize,
    ) -> Result<cell_project::ProjectSessionResultBytePage, ProjectSessionPortError> {
        let page = self.inner.session_edit_result_byte_page(
            _reference,
            _offset,
            _limit.min(self.result_page_limit.load(Ordering::SeqCst)),
            _max_bytes,
        )?;
        self.result_pages.lock().unwrap().push((
            page.reference.clone(),
            page.offset,
            page.next_offset,
        ));
        Ok(page)
    }
    fn session_edit_change_page(
        &self,
        _reference: &cell_project::ProjectChangeSetRef,
        _offset: usize,
        _limit: usize,
        _max_bytes: usize,
    ) -> Result<cell_project::ProjectSessionChangePage, ProjectSessionPortError> {
        self.inner
            .session_edit_change_page(_reference, _offset, _limit, _max_bytes)
    }
    fn session_author_root_lease(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _expected_published: cell_project::ProjectRevision,
        _expected_cursor: cell_project::ProjectEditCursor,
        _max_retained_bytes: u64,
    ) -> Result<cell_project::ProjectAuthorRootLease, ProjectSessionPortError> {
        self.roots.fetch_add(1, Ordering::SeqCst);
        #[cfg(feature = "resource-mutex-test-support")]
        let resource_gate = { self.resource_root_gate.lock().unwrap().clone() };
        #[cfg(feature = "resource-mutex-test-support")]
        if let Some(gate) = &resource_gate {
            gate.before_read(_project, _asset, _expected_cursor);
        }
        let injected = {
            let mut pending = self.busy_to.lock().unwrap();
            if *pending == Some(_expected_cursor) {
                let left = self.remaining_busy.fetch_sub(1, Ordering::SeqCst);
                assert!(left > 0, "Busy injection budget may never underflow");
                if left == 1 {
                    pending.take();
                }
                true
            } else {
                false
            }
        };
        if injected {
            self.busy_hits.fetch_add(1, Ordering::SeqCst);
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "QA next accepted root",
                "one controlled projection read Busy",
            ));
        }
        let result = self.inner.session_author_root_lease(
            _project,
            _asset,
            _expected_published,
            _expected_cursor,
            _max_retained_bytes,
        );
        #[cfg(feature = "resource-mutex-test-support")]
        if let Some(gate) = &resource_gate {
            gate.observe(_expected_cursor, &result);
        }
        result
    }
    fn validate_author_root_lease(
        &self,
        _lease: &cell_project::ProjectAuthorRootLease,
    ) -> Result<(), ProjectSessionPortError> {
        self.lease_validation_checks.fetch_add(1, Ordering::SeqCst);
        self.inner.validate_author_root_lease(_lease)?;
        if let Some(code) = *self.lease_validation_error.lock().unwrap() {
            return Err(ProjectSessionPortError::new(
                code,
                "QA root lease validation",
                "controlled current asset.view denial while Desktop access remains Writable",
            ));
        }
        Ok(())
    }
    fn session_author_image(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _expected_published: cell_project::ProjectRevision,
        _expected_cursor: cell_project::ProjectEditCursor,
        _max_bytes: u64,
    ) -> Result<cell_project::ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.images.fetch_add(1, Ordering::SeqCst);
        self.inner.session_author_image(
            _project,
            _asset,
            _expected_published,
            _expected_cursor,
            _max_bytes,
        )
    }
    fn recovery_candidates(
        &self,
    ) -> ProjectSessionFuture<'_, Vec<cell_project::session_recovery::RecoveryCandidate>> {
        self.inner.recovery_candidates()
    }
    fn reconcile_session_recovery(
        &self,
        _request: cell_project::session_recovery::RecoveryReconciliationRequest,
    ) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport> {
        self.inner.reconcile_session_recovery(_request)
    }
    fn resource_package_companions(
        &self,
        _assets: &[db::AssetId],
        _expected_revision: cell_project::ProjectRevision,
    ) -> Result<Vec<db::AssetId>, ProjectSessionPortError> {
        self.inner
            .resource_package_companions(_assets, _expected_revision)
    }
    fn read_author_document(
        &self,
        _request: cell_project::ProjectAuthorDocumentRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAuthorDocument> {
        self.full.fetch_add(1, Ordering::SeqCst);
        self.inner.read_author_document(_request, _context)
    }
    fn read_saved_author_document(
        &self,
        _request: cell_project::ProjectSavedAuthorDocumentRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSavedAuthorDocument> {
        self.inner.read_saved_author_document(_request, _context)
    }
    fn saved_publication_snapshot(
        &self,
        _project: db::ProjectId,
        _expected: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSavedPublicationSnapshot> {
        self.inner.saved_publication_snapshot(_project, _expected)
    }
    fn read_saved_publication_blob(
        &self,
        _request: cell_project::ProjectResourceBlobRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.inner.read_saved_publication_blob(_request, _context)
    }
    fn read_resource_blob(
        &self,
        _request: cell_project::ProjectResourceBlobRequest,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.inner.read_resource_blob(_request, _context)
    }
    fn read_asset_metadata(
        &self,
        _project: db::ProjectId,
        _asset: db::AssetId,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, cell_project::AuthorizedAssetEntry> {
        self.inner
            .read_asset_metadata(_project, _asset, _expected_revision)
    }
    fn read_asset_metadata_batch(
        &self,
        _project: db::ProjectId,
        _assets: Vec<db::AssetId>,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, Vec<cell_project::AuthorizedAssetEntry>> {
        self.inner
            .read_asset_metadata_batch(_project, _assets, _expected_revision)
    }
    fn query_assets(
        &self,
        _request: cell_project::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
        self.inner.query_assets(_request)
    }
    fn query_saved_assets(
        &self,
        _request: cell_project::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectAssetPage> {
        self.inner.query_saved_assets(_request)
    }
    fn query_saved_projected_domain(
        &self,
        _request: cell_project::ProjectDomainQuery,
        _projection: cell_project::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainProjectedView> {
        self.inner
            .query_saved_projected_domain(_request, _projection)
    }
    fn query_saved_domain(
        &self,
        _request: cell_project::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainView> {
        self.inner.query_saved_domain(_request)
    }
    fn query_saved_entrypoint(
        &self,
        _query: cell_project::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectEntrypointView> {
        self.inner.query_saved_entrypoint(_query)
    }
    fn query_projected_domain(
        &self,
        _request: cell_project::ProjectDomainQuery,
        _projection: cell_project::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainProjectedView> {
        self.inner.query_projected_domain(_request, _projection)
    }
    fn query_domain(
        &self,
        _request: cell_project::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectDomainView> {
        self.inner.query_domain(_request)
    }
    fn query_entrypoint(
        &self,
        _query: cell_project::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectEntrypointView> {
        self.inner.query_entrypoint(_query)
    }
    fn manifest(&self) -> &ProjectManifest {
        self.inner.manifest()
    }
    fn query_project_settings(
        &self,
        _query: cell_project::ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSettingsView> {
        self.inner.query_project_settings(_query)
    }
    fn access_mode(&self) -> Result<cell_project::ProjectAccessMode, ProjectSessionPortError> {
        if self.presentation_read_only.load(Ordering::SeqCst) {
            return Ok(cell_project::ProjectAccessMode::ReadOnly);
        }
        self.inner.access_mode()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_explorer_snapshot()
    }
    fn current_project_revision(
        &self,
    ) -> Result<cell_project::ProjectRevision, ProjectSessionPortError> {
        self.inner.current_project_revision()
    }
    fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.inner.current_browser_snapshot(location)
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
}
impl ProjectSessionAdapterPort for BusyPort {
    fn configure_domain_adapter(
        &self,
        _adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.configure_domain_adapter(_adapter)
    }
    fn register_entrypoint_policy(
        &self,
        _policy: cell_project::ProjectEntrypointPolicy,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_entrypoint_policy(_policy)
    }
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(adapter)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl ProjectSessionCommandPort for BusyPort {
    fn discard_all_session_edits(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _label: String,
        _project: db::ProjectId,
        _expected_revision: cell_project::ProjectRevision,
        _expected_cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionDiscardResult> {
        self.inner.discard_all_session_edits(
            _command_id,
            _label,
            _project,
            _expected_revision,
            _expected_cursor,
        )
    }
    fn reconcile_discard_all_session_edits(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _label: String,
        _project: db::ProjectId,
        _expected_revision: cell_project::ProjectRevision,
        _expected_cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionDiscardResult> {
        self.inner.reconcile_discard_all_session_edits(
            _command_id,
            _label,
            _project,
            _expected_revision,
            _expected_cursor,
        )
    }
    fn execute_command_at_revision(
        &self,
        _command: ProjectCommand,
        _label: String,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner
            .execute_command_at_revision(_command, _label, _expected_revision)
    }
    fn accept_session_edit(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _command: ProjectCommand,
        _label: String,
        _expected_published_revision: cell_project::ProjectRevision,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditResult> {
        self.legacy_accepts.fetch_add(1, Ordering::SeqCst);
        self.inner.accept_session_edit(
            _command_id,
            _command,
            _label,
            _expected_published_revision,
            _expected_edit,
        )
    }
    fn accept_session_edit_receipt(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _command: ProjectCommand,
        _label: String,
        _expected_published_revision: cell_project::ProjectRevision,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditReceipt> {
        Box::pin(async move {
            self.accepts.fetch_add(1, Ordering::SeqCst);
            let result = self
                .inner
                .accept_session_edit_receipt(
                    _command_id,
                    _command,
                    _label,
                    _expected_published_revision,
                    _expected_edit,
                )
                .await?;
            self.accepted_receipts.lock().unwrap().push(result.clone());
            if result.status == ProjectSessionEditStatus::AcceptedInSession
                && self.arm.swap(false, Ordering::SeqCst)
            {
                *self.busy_to.lock().unwrap() = Some(result.to);
            }
            Ok(result)
        })
    }
    fn apply_prepared_session_edit_receipt(
        &self,
        _plan: cell_project::ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditReceipt> {
        self.inner.apply_prepared_session_edit_receipt(_plan)
    }
    fn prepare_session_edit(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _command: ProjectCommand,
        _label: String,
        _expected_published_revision: cell_project::ProjectRevision,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectPreparedSessionEdit> {
        self.inner.prepare_session_edit(
            _command_id,
            _command,
            _label,
            _expected_published_revision,
            _expected_edit,
        )
    }
    fn apply_prepared_session_edit(
        &self,
        _plan: cell_project::ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditResult> {
        self.inner.apply_prepared_session_edit(_plan)
    }
    fn prepare_session_save(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _asset: Option<db::AssetId>,
        _label: String,
        _expected_published_revision: cell_project::ProjectRevision,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectPreparedSessionSave> {
        self.inner.prepare_session_save(
            _command_id,
            _asset,
            _label,
            _expected_published_revision,
            _expected_edit,
        )
    }
    fn prepare_session_save_scoped(
        &self,
        command_id: cell_project::ProjectCommandId,
        scope: cell_project::ProjectSessionSaveScope,
        label: String,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectPreparedSessionSave> {
        self.inner
            .prepare_session_save_scoped(command_id, scope, label, revision, cursor)
    }
    fn save_settings_session_edits(
        &self,
        command_id: cell_project::ProjectCommandId,
        label: String,
        revision: cell_project::ProjectRevision,
        cursor: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner
            .save_settings_session_edits(command_id, label, revision, cursor)
    }
    fn apply_prepared_session_save(
        &self,
        _plan: cell_project::ProjectPreparedSessionSave,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner.apply_prepared_session_save(_plan)
    }
    fn accept_prepared_session_edit(
        &self,
        _plan: cell_project::ProjectPreparedCommand,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionEditResult> {
        self.inner
            .accept_prepared_session_edit(_plan, _expected_edit)
    }
    fn save_all_session_edits_with_history(
        &self,
        command_id: cell_project::ProjectCommandId,
        label: String,
        expected_published_revision: cell_project::ProjectRevision,
        expected_edit: cell_project::ProjectEditCursor,
        history: cell_project::ProjectSessionSaveHistory,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner.save_all_session_edits_with_history(
            command_id,
            label,
            expected_published_revision,
            expected_edit,
            history,
        )
    }
    fn save_all_session_edits(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _label: String,
        _expected_published_revision: cell_project::ProjectRevision,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner.save_all_session_edits(
            _command_id,
            _label,
            _expected_published_revision,
            _expected_edit,
        )
    }
    fn save_document_session_edits(
        &self,
        _command_id: cell_project::ProjectCommandId,
        _asset: db::AssetId,
        _label: String,
        _expected_published_revision: cell_project::ProjectRevision,
        _expected_edit: cell_project::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectSessionSaveResult> {
        self.inner.save_document_session_edits(
            _command_id,
            _asset,
            _label,
            _expected_published_revision,
            _expected_edit,
        )
    }
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        self.inner.flush_session_recovery()
    }
    fn restore_session_recovery(
        &self,
        _paths: Vec<cell_storage::VirtualPath>,
    ) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport> {
        self.inner.restore_session_recovery(_paths)
    }
    fn begin_import(
        &self,
        _budget: cell_project::ImportBudget,
        _expected_revision: cell_project::ProjectRevision,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ImportRun> {
        self.inner
            .begin_import(_budget, _expected_revision, _context)
    }
    fn stage_import_blob<'a>(
        &'a self,
        _run: &'a cell_project::ImportRun,
        _bytes: &'a [u8],
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, cell_project::StagedBlob> {
        self.inner.stage_import_blob(_run, _bytes, _context)
    }
    fn seal_import<'a>(
        &'a self,
        _run: &'a cell_project::ImportRun,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, cell_project::SealedImport> {
        self.inner.seal_import(_run, _context)
    }
    fn cancel_import<'a>(
        &'a self,
        _run: &'a cell_project::ImportRun,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        self.inner.cancel_import(_run, _context)
    }
    fn retire_import_if_not_published<'a>(
        &'a self,
        _run: &'a cell_project::ImportRun,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, bool> {
        self.inner.retire_import_if_not_published(_run, _context)
    }
    fn prepare_import_graph(
        &self,
        _seal: cell_project::SealedImport,
        _graph: cell_project::ImportCandidateGraph,
        _destination: cell_project::ProjectEntryRef,
        _label: String,
        _expected_revision: cell_project::ProjectRevision,
        _context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectPreparedCommand> {
        self.inner.prepare_import_graph(
            _seal,
            _graph,
            _destination,
            _label,
            _expected_revision,
            _context,
        )
    }
    fn prepare_command(
        &self,
        _command: ProjectCommand,
        _label: String,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, cell_project::ProjectPreparedCommand> {
        self.inner
            .prepare_command(_command, _label, _expected_revision)
    }
    fn apply_prepared(
        &self,
        _plan: cell_project::ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.apply_prepared(_plan)
    }
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.inner.execute_command(command, label)
    }
}
impl ProjectSessionExternalPort for BusyPort {
    fn poll_external_changes(
        &self,
    ) -> Result<ProjectSessionExternalState, ProjectSessionPortError> {
        self.inner.poll_external_changes()
    }
    fn prepare_external_changes(
        &self,
    ) -> ProjectSessionFuture<'_, cell_project::ExternalChangePlan> {
        self.inner.prepare_external_changes()
    }
    fn apply_external_changes(
        &self,
        _plan: cell_project::ExternalChangePlan,
        _resolutions: std::collections::BTreeMap<String, cell_project::ExternalChangeResolution>,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        self.inner.apply_external_changes(_plan, _resolutions)
    }
    fn recover_failed_publication_and_reset_history(
        &self,
        _expected_revision: cell_project::ProjectRevision,
    ) -> ProjectSessionFuture<'_, ()> {
        self.inner
            .recover_failed_publication_and_reset_history(_expected_revision)
    }
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        self.inner.reload_external_changes()
    }
}

fn settle_busy_fixture(controller: &mut ProjectController) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none()
                    || outcome.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        )),
                "{outcome:?}"
            );
        }
        if !controller.has_pending_operation()
            && !controller.blueprint_refresh_needed()
            && !controller.background_read_in_flight()
            && !controller.authoring_activation_retry_scheduled()
            && !controller.authoring_activation_retry_pending()
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "fixture settle: {}",
            controller.blueprint_status()
        );
        std::thread::yield_now();
    }
}
fn title_edit(
    controller: &mut ProjectController,
    node: NodeId,
    title: &str,
) -> ProjectControllerOutcome {
    let context = controller.blueprint_edit_context().unwrap();
    controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text(title.into()),
        },
    })
}
#[test]
fn one_busy_after_real_accept_retries_only_projection_without_whole_body_work() {
    const CHILD: &str = "CELL_P1_BUSY_PROJECTION_QA_CHILD";
    const MARKER: &str = "P1_BUSY_PROJECTION_QA_COMPLETE";
    let exact = std::thread::current().name().unwrap().to_owned();
    if std::env::var(CHILD).ok().as_deref() != Some(exact.as_str()) {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &exact, "--nocapture", "--test-threads=1"])
            .env(CHILD, &exact)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let evidence =
            std::env::temp_dir().join(format!("busy-projection-child-{}.log", std::process::id()));
        std::fs::write(&evidence, format!("STDOUT\n{stdout}\nSTDERR\n{stderr}")).unwrap();
        eprintln!("BUSY_CHILD_EVIDENCE {}", evidence.display());
        assert!(output.status.success(), "{stdout}\n{stderr}");
        assert!(
            stdout.contains("1 passed") && stdout.contains(MARKER),
            "exact child must complete: {stdout}\n{stderr}"
        );
        return;
    }
    let base = &std::env::temp_dir();
    std::fs::create_dir_all(base).unwrap();
    let temporary = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(base)
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_author_interaction_active(true);
    controller.set_user_state_root_for_test(temporary.path().join("state"));
    let created = controller.create_session_project_for_test(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Busy.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let original = controller.session.as_ref().unwrap().clone();
    assert_eq!(original.edit_cursor().unwrap().seq, 0);
    controller.session_recovery.retire(&original);
    let port = Arc::new(BusyPort::new(original));
    let session: ProjectSessionHandle = port.clone();
    controller.session = Some(session.clone());
    controller.activate_production_authoring().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    controller
        .session_recovery
        .hold_background_publication_for_test(true);
    let created = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle_busy_fixture(&mut controller);
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    let warm = title_edit(&mut controller, node, "Busy warm native title");
    assert!(warm.error_code.is_none(), "{warm:?}");
    settle_busy_fixture(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Busy warm native title"
    );
    let warm_typed = title_edit(&mut controller, node, "Busy second native warm title");
    assert!(warm_typed.error_code.is_none(), "{warm_typed:?}");
    settle_busy_fixture(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Busy second native warm title"
    );
    // Drain the real cold prefix before opening the measured window. Recovery
    // admission and execution remain the exact inner Session behavior throughout.
    let warm_seq = session.edit_cursor().unwrap().seq;
    assert_eq!(
        pollster::block_on(session.flush_session_recovery()).unwrap(),
        warm_seq
    );
    let ack_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut cold_prefix_ack = false;
    while !cold_prefix_ack {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none(),
                "cold recovery ACK: {outcome:?}"
            );
        }
        for observation in controller.session_recovery.drain_observations_for_test() {
            if observation.project == session.manifest().project_id
                && observation.latest_edit_seq >= warm_seq
                && observation.recovery_synced_seq >= warm_seq
                && !observation.task_host_pending
                && observation.pending_through.is_none()
                && !observation.observation_catchup_pending
            {
                cold_prefix_ack = true;
            }
        }
        assert!(
            std::time::Instant::now() < ack_deadline,
            "real recovery lifecycle must ACK the cold prefix before capture"
        );
        std::thread::yield_now();
    }
    settle_busy_fixture(&mut controller);
    let before = session.edit_cursor().unwrap();
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let lifecycle = session
        .query_session_lifecycle(session.manifest().project_id, revision, before)
        .unwrap();
    assert_eq!(lifecycle.cursor, before);
    assert_eq!(lifecycle.published_revision, revision);
    assert_eq!(lifecycle.recovery_synced.session, before.session);
    assert!(lifecycle.recovery_synced.seq >= before.seq);
    assert!(
        !lifecycle.save_in_flight
            && !lifecycle.publication_uncertain
            && !lifecycle.recovery_required
    );
    eprintln!("BUSY_COLD_PREFIX_LIFECYCLE {lifecycle:?}");
    {
        let lease = session
            .session_author_root_lease(
                session.manifest().project_id,
                asset,
                revision,
                before,
                32 * 1024 * 1024,
            )
            .unwrap();
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let schema = adapter.working_state_schema().unwrap();
        assert_eq!(lease.working_schema(), Some(schema));
        let component = lease
            .read_component(session.as_ref(), schema)
            .unwrap()
            .unwrap();
        assert!(blueprint_editor::working_definition_from_component(component).is_some());
        assert!(
            lease
                .read_component(session.as_ref(), "qa.wrong.working.schema")
                .unwrap()
                .is_none()
        );
        eprintln!("BUSY_WARM_COMPONENT_READY schema={schema} cursor={before:?}");
    }
    let history = session.history_state().unwrap();
    let counts = (
        port.accepts.load(Ordering::SeqCst),
        port.legacy_accepts.load(Ordering::SeqCst),
        port.images.load(Ordering::SeqCst),
        port.full.load(Ordering::SeqCst),
    );
    port.arm.store(true, Ordering::SeqCst);
    let core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    let definition = blueprint_definition::DefinitionWorkCapture::start();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let immediate = title_edit(&mut controller, node, "Busy exact accepted title");
    let mut outcomes = vec![format!("{immediate:?}")];
    let mut terminal_errors = Vec::new();
    if immediate.error_code.is_some()
        && immediate.error_code
            != Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Busy,
            ))
    {
        terminal_errors.push(format!("{immediate:?}"));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    // Capture the whole operation. Separate the command's validation and codec
    // work from the retry at the first Busy read of the accepted lease.
    while port.busy_hits.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "missing accepted lease read: {outcomes:?}"
        );
        if let Some(result) = controller.poll_async() {
            assert!(
                result.error_code.is_none()
                    || result.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        )),
                "{result:?}"
            );
            outcomes.push(format!("{result:?}"));
        }
        std::thread::yield_now();
    }
    assert!(
        controller
            .blueprint_author
            .pending_local_projection
            .is_some()
    );
    let accepted_definition = definition.snapshot();
    let accepted_blueprint = blueprint.snapshot();
    let mut projected = false;
    while std::time::Instant::now() < deadline {
        if let Some(outcome) = controller.poll_async() {
            if outcome.error_code.is_some()
                && outcome.error_code
                    != Some(ProjectControllerErrorCode::Session(
                        ProjectSessionErrorCode::Busy,
                    ))
            {
                terminal_errors.push(format!("{outcome:?}"));
            }
            outcomes.push(format!("{outcome:?}"));
        }
        if controller.blueprint_snapshot().is_some_and(|snapshot| {
            snapshot.edit_cursor.is_some_and(|cursor| {
                cursor.session == before.session && cursor.seq == before.seq + 1
            }) && snapshot
                .document
                .node(node)
                .is_some_and(|node| node.title == "Busy exact accepted title")
        }) {
            projected = true;
            break;
        }
        std::thread::yield_now();
    }
    core.stop();
    definition.stop();
    blueprint.stop();
    ui.stop();
    let core_work = core.snapshot();
    let definition_work = definition.snapshot();
    let blueprint_work = blueprint.snapshot();
    let ui_work = ui.snapshot().work;
    let after = session.edit_cursor().unwrap();
    let after_history = session.history_state().unwrap();
    let accept_delta = port.accepts.load(Ordering::SeqCst) - counts.0;
    let legacy_delta = port.legacy_accepts.load(Ordering::SeqCst) - counts.1;
    let image_delta = port.images.load(Ordering::SeqCst) - counts.2;
    let full_delta = port.full.load(Ordering::SeqCst) - counts.3;
    println!(
        "P1_BUSY_PROJECTION_RAW {}",
        serde_json::json!({"before": before, "after": after, "history_before": history, "history_after": after_history, "accept_delta": accept_delta, "legacy_accept_delta": legacy_delta, "image_delta": image_delta, "full_delta": full_delta, "busy_hits": port.busy_hits.load(Ordering::SeqCst), "root_queries": port.roots.load(Ordering::SeqCst), "projected": projected, "outcomes": outcomes, "terminal_errors": terminal_errors, "core": core_work, "definition": definition_work, "blueprint": blueprint_work, "ui": ui_work})
    );
    assert!(
        terminal_errors.is_empty(),
        "projection retry must not report terminal error: {terminal_errors:?}"
    );
    assert_eq!(
        accept_delta, 1,
        "projection retry must never replay accepted command"
    );
    assert_eq!(
        legacy_delta, 0,
        "small receipt may not retry via legacy accept"
    );
    assert_eq!(port.busy_hits.load(Ordering::SeqCst), 1);
    assert_eq!(after.session, before.session);
    assert_eq!(after.seq, before.seq + 1);
    assert_eq!(after_history.undo_len, history.undo_len + 1);
    assert!(
        projected,
        "one transient lease Busy must complete the exact accepted projection"
    );
    assert_eq!((image_delta, full_delta), (0, 0));
    assert_eq!(
        definition_work, accepted_definition,
        "retry repeated definition work"
    );
    assert_eq!(
        blueprint_work, accepted_blueprint,
        "retry repeated codec work"
    );
    assert_eq!(definition_work.full_clone_calls, 0);
    assert_eq!(
        (
            blueprint_work.graph_projection_clones,
            blueprint_work.graph_projection_clone_nodes,
            blueprint_work.graph_projection_clone_edges
        ),
        (0, 0, 0)
    );
    assert_eq!(
        (
            ui_work.full_decodes,
            ui_work.full_encodes,
            ui_work.full_layout_clones,
            ui_work.materializations
        ),
        (0, 0, 0, 0)
    );
    for stage in [
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterializeRequest,
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterialize,
        cell_project::diagnostics::ProjectPerformanceStage::TypedColdOpen,
    ] {
        assert!(
            !core_work
                .totals
                .iter()
                .any(|total| total.stage == stage && total.records > 0),
            "projection-only Busy retry performed {stage:?}"
        );
    }
    println!("{MARKER}");
}

fn setup_busy_branch() -> (
    tempfile::TempDir,
    ProjectController,
    Arc<BusyPort>,
    ProjectSessionHandle,
    AssetId,
    NodeId,
) {
    setup_busy_branch_in(&std::env::temp_dir())
}

fn setup_busy_branch_in(
    base: &std::path::Path,
) -> (
    tempfile::TempDir,
    ProjectController,
    Arc<BusyPort>,
    ProjectSessionHandle,
    AssetId,
    NodeId,
) {
    std::fs::create_dir_all(base).unwrap();
    let temporary = tempfile::Builder::new()
        .prefix("native-")
        .tempdir_in(base)
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_author_interaction_active(true);
    controller.set_user_state_root_for_test(temporary.path().join("state"));
    let created = controller.create_session_project_for_test(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Busy.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let original = controller.session.as_ref().unwrap().clone();
    assert_eq!(original.edit_cursor().unwrap().seq, 0);
    controller.session_recovery.retire(&original);
    let port = Arc::new(BusyPort::new(original));
    let session: ProjectSessionHandle = port.clone();
    controller.session = Some(session.clone());
    controller.activate_production_authoring().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    controller
        .session_recovery
        .hold_background_publication_for_test(true);
    let created = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    assert!(created.error_code.is_none(), "{created:?}");
    settle_busy_fixture(&mut controller);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle_busy_fixture(&mut controller);
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    let warm = title_edit(&mut controller, node, "Busy warm native title");
    assert!(warm.error_code.is_none(), "{warm:?}");
    settle_busy_fixture(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Busy warm native title"
    );
    let warm_typed = title_edit(&mut controller, node, "Busy second native warm title");
    assert!(warm_typed.error_code.is_none(), "{warm_typed:?}");
    settle_busy_fixture(&mut controller);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Busy second native warm title"
    );
    // Drain the real cold prefix before opening the measured window. Recovery
    // admission and execution remain the exact inner Session behavior throughout.
    let warm_seq = session.edit_cursor().unwrap().seq;
    assert_eq!(
        pollster::block_on(session.flush_session_recovery()).unwrap(),
        warm_seq
    );
    let ack_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut cold_prefix_ack = false;
    while !cold_prefix_ack {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none(),
                "cold recovery ACK: {outcome:?}"
            );
        }
        for observation in controller.session_recovery.drain_observations_for_test() {
            if observation.project == session.manifest().project_id
                && observation.latest_edit_seq >= warm_seq
                && observation.recovery_synced_seq >= warm_seq
                && !observation.task_host_pending
                && observation.pending_through.is_none()
                && !observation.observation_catchup_pending
            {
                cold_prefix_ack = true;
            }
        }
        assert!(
            std::time::Instant::now() < ack_deadline,
            "real recovery lifecycle must ACK the cold prefix before capture"
        );
        std::thread::yield_now();
    }
    settle_busy_fixture(&mut controller);
    let before = session.edit_cursor().unwrap();
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let lifecycle = session
        .query_session_lifecycle(session.manifest().project_id, revision, before)
        .unwrap();
    assert_eq!(lifecycle.cursor, before);
    assert_eq!(lifecycle.published_revision, revision);
    assert_eq!(lifecycle.recovery_synced.session, before.session);
    assert!(lifecycle.recovery_synced.seq >= before.seq);
    assert!(
        !lifecycle.save_in_flight
            && !lifecycle.publication_uncertain
            && !lifecycle.recovery_required
    );
    eprintln!("BUSY_COLD_PREFIX_LIFECYCLE {lifecycle:?}");
    {
        let lease = session
            .session_author_root_lease(
                session.manifest().project_id,
                asset,
                revision,
                before,
                32 * 1024 * 1024,
            )
            .unwrap();
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let schema = adapter.working_state_schema().unwrap();
        assert_eq!(lease.working_schema(), Some(schema));
        let component = lease
            .read_component(session.as_ref(), schema)
            .unwrap()
            .unwrap();
        assert!(blueprint_editor::working_definition_from_component(component).is_some());
        assert!(
            lease
                .read_component(session.as_ref(), "qa.wrong.working.schema")
                .unwrap()
                .is_none()
        );
        eprintln!("BUSY_WARM_COMPONENT_READY schema={schema} cursor={before:?}");
    }
    (temporary, controller, port, session, asset, node)
}
fn exact_branch_child(marker: &str) -> bool {
    const CHILD: &str = "CELL_P1_BUSY_BRANCH_CHILD";
    let exact = std::thread::current().name().unwrap().to_owned();
    if std::env::var(CHILD).ok().as_deref() == Some(exact.as_str()) {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &exact, "--nocapture", "--test-threads=1"])
        .env(CHILD, &exact)
        .output()
        .unwrap();
    let logs = std::env::temp_dir();
    std::fs::create_dir_all(&logs).unwrap();
    let evidence_name = format!("{marker}-{}", std::process::id());
    std::fs::write(
        logs.join(format!("{evidence_name}.stdout.log")),
        &output.stdout,
    )
    .unwrap();
    std::fs::write(
        logs.join(format!("{evidence_name}.stderr.log")),
        &output.stderr,
    )
    .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("1 passed") && stdout.contains(marker),
        "exact branch did not complete: {stdout}\n{stderr}"
    );
    false
}

#[test]
fn exhausted_projection_busy_has_four_total_attempts_then_explicit_cold_without_reaccept() {
    const MARKER: &str = "P1_BUSY_EXHAUSTED_QA_COMPLETE";
    if !exact_branch_child(MARKER) {
        return;
    }
    let (_temporary, mut controller, port, session, _asset, node) = setup_busy_branch();
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let legacy = port.legacy_accepts.load(Ordering::SeqCst);
    port.remaining_busy.store(4, Ordering::SeqCst);
    port.arm.store(true, Ordering::SeqCst);
    let core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    let definition = blueprint_definition::DefinitionWorkCapture::start();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let immediate = title_edit(&mut controller, node, "Busy exhausted accepted title");
    let mut outcomes = vec![format!("{immediate:?}")];
    let mut explicit_cold = false;
    let mut projected = false;
    let mut maximum_pending_attempts = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        if let Some(pending) = controller
            .blueprint_author
            .pending_local_projection
            .as_ref()
        {
            maximum_pending_attempts = maximum_pending_attempts.max(pending.attempts);
            assert!(
                pending.attempts < 4,
                "exhaustion must end this frontier instead of resetting its budget"
            );
        }
        if let Some(outcome) = controller.poll_async() {
            explicit_cold |= outcome.status.contains("等待当前来源重新投影");
            outcomes.push(format!("{outcome:?}"));
        }
        projected = controller.blueprint_snapshot().is_some_and(|snapshot| {
            snapshot.edit_cursor.is_some_and(|cursor| {
                cursor.session == before.session && cursor.seq == before.seq + 1
            }) && snapshot
                .document
                .node(node)
                .is_some_and(|node| node.title == "Busy exhausted accepted title")
        });
        if projected
            && controller
                .blueprint_author
                .pending_local_projection
                .is_none()
            && !controller.background_read_in_flight()
        {
            break;
        }
        std::thread::yield_now();
    }
    core.stop();
    definition.stop();
    blueprint.stop();
    ui.stop();
    let after = session.edit_cursor().unwrap();
    let after_history = session.history_state().unwrap();
    println!(
        "P1_BUSY_EXHAUSTED_RAW {}",
        serde_json::json!({"before": before, "after": after, "accept_delta": port.accepts.load(Ordering::SeqCst)-accepts, "legacy_delta": port.legacy_accepts.load(Ordering::SeqCst)-legacy, "busy_hits": port.busy_hits.load(Ordering::SeqCst), "remaining_busy": port.remaining_busy.load(Ordering::SeqCst), "maximum_pending_attempts": maximum_pending_attempts, "explicit_cold": explicit_cold, "projected": projected, "outcomes": outcomes, "core": core.snapshot(), "definition": definition.snapshot(), "blueprint": blueprint.snapshot(), "ui": ui.snapshot()})
    );
    assert_eq!(
        port.busy_hits.load(Ordering::SeqCst),
        4,
        "initial attempt plus three retries must exhaust exactly once"
    );
    assert_eq!(port.remaining_busy.load(Ordering::SeqCst), 0);
    assert_eq!(maximum_pending_attempts, 3);
    assert_eq!(port.accepts.load(Ordering::SeqCst) - accepts, 1);
    assert_eq!(port.legacy_accepts.load(Ordering::SeqCst) - legacy, 0);
    assert_eq!(after.seq, before.seq + 1);
    assert_eq!(after.session, before.session);
    assert_eq!(after_history.undo_len, history.undo_len + 1);
    assert!(
        explicit_cold && projected,
        "exhausted read budget must explicitly fall back and present the accepted authority"
    );
    assert!(
        controller
            .blueprint_author
            .pending_local_projection
            .is_none()
    );
    assert!(
        core.snapshot().totals.iter().any(|total| total.records > 0),
        "retain actual cold-path evidence; zero codec is not a gate for this branch"
    );
    println!("{MARKER}");
}

#[test]
fn newer_real_command_retires_pending_projection_without_installing_old_after_or_replay() {
    const MARKER: &str = "P1_BUSY_NEWER_CURSOR_QA_COMPLETE";
    if !exact_branch_child(MARKER) {
        return;
    }
    let (_temporary, mut controller, port, session, asset, node) = setup_busy_branch();
    let before = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let accepts = port.accepts.load(Ordering::SeqCst);
    let legacy = port.legacy_accepts.load(Ordering::SeqCst);
    let baseline = controller.blueprint_snapshot().unwrap().clone();
    port.arm.store(true, Ordering::SeqCst);
    let immediate = title_edit(&mut controller, node, "Old pending accepted title");
    let mut outcomes = vec![format!("{immediate:?}")];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while controller
        .blueprint_author
        .pending_local_projection
        .is_none()
    {
        if let Some(outcome) = controller.poll_async() {
            outcomes.push(format!("{outcome:?}"));
        }
        assert!(
            std::time::Instant::now() < deadline,
            "must observe the actual accepted pending frontier"
        );
        std::thread::yield_now();
    }
    assert_eq!(port.busy_hits.load(Ordering::SeqCst), 1);
    let first_to = session.edit_cursor().unwrap();
    assert_eq!(first_to.seq, before.seq + 1);
    assert_eq!(
        controller
            .blueprint_author
            .pending_local_projection
            .as_ref()
            .unwrap()
            .accepted
            .to,
        first_to
    );
    // A distinct official command advances the same source while the old local
    // projection is pending. It is never a replay of the Controller command.
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: blueprint_editor::node_semantic_ref(asset.into_raw(), baseline.graph, node),
            operation: "blueprint.property_set".parse().unwrap(),
            arguments: [
                (
                    "blueprint.property_name".parse().unwrap(),
                    SemanticValue::Text("blueprint.title".into()),
                ),
                (
                    "blueprint.property_value".parse().unwrap(),
                    SemanticValue::Text("Newer authoritative title".into()),
                ),
            ]
            .into(),
            expected_revision: Some(baseline.document_revision + 1),
            dry_run: false,
        },
    };
    let receipt = pollster::block_on(session.accept_session_edit_receipt(
        cell_id::SystemIdGenerator.generate(),
        command,
        "Independent newer command".into(),
        session.current_project_revision().unwrap(),
        first_to,
    ))
    .unwrap();
    assert_eq!(
        receipt.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        receipt.diagnostics
    );
    assert_eq!(receipt.from, first_to);
    assert_eq!(receipt.to.seq, before.seq + 2);
    let mut installed_old_after = false;
    let mut projected = false;
    let mut retired = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        if let Some(outcome) = controller.poll_async() {
            outcomes.push(format!("{outcome:?}"));
        }
        if let Some(snapshot) = controller.blueprint_snapshot() {
            installed_old_after |= snapshot.edit_cursor == Some(first_to)
                || snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.title == "Old pending accepted title");
            projected = snapshot.edit_cursor == Some(receipt.to)
                && snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.title == "Newer authoritative title");
        }
        retired |= controller
            .blueprint_author
            .pending_local_projection
            .is_none();
        if projected && retired && !controller.background_read_in_flight() {
            break;
        }
        std::thread::yield_now();
    }
    println!(
        "P1_BUSY_NEWER_CURSOR_RAW {}",
        serde_json::json!({"before": before, "first_to": first_to, "newer_to": receipt.to, "latest_cursor": session.edit_cursor().unwrap(), "accept_delta": port.accepts.load(Ordering::SeqCst)-accepts, "legacy_delta": port.legacy_accepts.load(Ordering::SeqCst)-legacy, "busy_hits": port.busy_hits.load(Ordering::SeqCst), "installed_old_after": installed_old_after, "projected": projected, "retired": retired, "outcomes": outcomes})
    );
    assert_eq!(
        port.accepts.load(Ordering::SeqCst) - accepts,
        2,
        "one original and one distinct newer command, no replay"
    );
    assert_eq!(port.legacy_accepts.load(Ordering::SeqCst) - legacy, 0);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 2
    );
    assert_eq!(session.edit_cursor().unwrap(), receipt.to);
    assert!(
        !installed_old_after,
        "superseded accepted result must never install or label itself latest"
    );
    assert!(
        retired && projected,
        "new authority must replace the retired frontier"
    );
    assert!(
        controller
            .blueprint_author
            .pending_local_projection
            .is_none()
    );
    // Additional polls cannot clear the already qualified newer snapshot.
    for _ in 0..8 {
        let _ = controller.poll_async();
        let snapshot = controller
            .blueprint_snapshot()
            .expect("retired old frontier must preserve newer snapshot");
        assert_eq!(snapshot.edit_cursor, Some(receipt.to));
        assert_eq!(
            snapshot.document.node(node).unwrap().title,
            "Newer authoritative title"
        );
    }
    println!("{MARKER}");
}

fn qualify_history_busy_root(
    controller: &mut ProjectController,
    session: &ProjectSessionHandle,
    asset: AssetId,
) {
    let warm_seq = session.edit_cursor().unwrap().seq;
    assert_eq!(
        pollster::block_on(session.flush_session_recovery()).unwrap(),
        warm_seq
    );
    let ack_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut cold_prefix_ack = false;
    while !cold_prefix_ack {
        if let Some(outcome) = controller.poll_async() {
            assert!(
                outcome.error_code.is_none(),
                "cold recovery ACK: {outcome:?}"
            );
        }
        for observation in controller.session_recovery.drain_observations_for_test() {
            if observation.project == session.manifest().project_id
                && observation.latest_edit_seq >= warm_seq
                && observation.recovery_synced_seq >= warm_seq
                && !observation.task_host_pending
                && observation.pending_through.is_none()
                && !observation.observation_catchup_pending
            {
                cold_prefix_ack = true;
            }
        }
        assert!(
            std::time::Instant::now() < ack_deadline,
            "real recovery lifecycle must ACK the cold prefix before capture"
        );
        std::thread::yield_now();
    }
    settle_busy_fixture(controller);
    let before = session.edit_cursor().unwrap();
    let revision = ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let lifecycle = session
        .query_session_lifecycle(session.manifest().project_id, revision, before)
        .unwrap();
    assert_eq!(lifecycle.cursor, before);
    assert_eq!(lifecycle.published_revision, revision);
    assert_eq!(lifecycle.recovery_synced.session, before.session);
    assert!(lifecycle.recovery_synced.seq >= before.seq);
    assert!(
        !lifecycle.save_in_flight
            && !lifecycle.publication_uncertain
            && !lifecycle.recovery_required
    );
    eprintln!("BUSY_COLD_PREFIX_LIFECYCLE {lifecycle:?}");
    {
        let lease = session
            .session_author_root_lease(
                session.manifest().project_id,
                asset,
                revision,
                before,
                32 * 1024 * 1024,
            )
            .unwrap();
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let schema = adapter.working_state_schema().unwrap();
        assert_eq!(lease.working_schema(), Some(schema));
        let component = lease
            .read_component(session.as_ref(), schema)
            .unwrap()
            .unwrap();
        assert!(blueprint_editor::working_definition_from_component(component).is_some());
        assert!(
            lease
                .read_component(session.as_ref(), "qa.wrong.working.schema")
                .unwrap()
                .is_none()
        );
        eprintln!("BUSY_WARM_COMPONENT_READY schema={schema} cursor={before:?}");
    }
}

#[test]
fn native_undo_redo_each_retry_one_accepted_projection_busy_without_full_work_or_replay() {
    const MARKER: &str = "P1_BUSY_UNDO_REDO_QA_COMPLETE";
    if !exact_branch_child(MARKER) {
        return;
    }
    let (_temporary, mut controller, port, session, asset, node) = setup_busy_branch();
    // setup owns two distinct formally accepted safe titles, with the second
    // already qualified through the real Native root/component lease.
    for (label, command, expected, undo) in [
        ("Undo", ProjectCommand::Undo, "Busy warm native title", true),
        (
            "Redo",
            ProjectCommand::Redo,
            "Busy second native warm title",
            false,
        ),
    ] {
        if !undo {
            qualify_history_busy_root(&mut controller, &session, asset);
        }
        let before = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let counts = (
            port.accepts.load(Ordering::SeqCst),
            port.legacy_accepts.load(Ordering::SeqCst),
            port.images.load(Ordering::SeqCst),
            port.full.load(Ordering::SeqCst),
            port.busy_hits.load(Ordering::SeqCst),
        );
        port.remaining_busy.store(1, Ordering::SeqCst);
        port.arm.store(true, Ordering::SeqCst);
        let core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
        let definition = blueprint_definition::DefinitionWorkCapture::start();
        let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
        let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
        let immediate =
            controller.execute_session_command(command, label, CommandCompletionEffects::default());
        let mut outcomes = vec![format!("{immediate:?}")];
        let mut terminal_errors = Vec::new();
        if immediate.error_code.is_some()
            && immediate.error_code
                != Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy,
                ))
        {
            terminal_errors.push(format!("{immediate:?}"));
        }
        let mut projected = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if let Some(outcome) = controller.poll_async() {
                if outcome.error_code.is_some()
                    && outcome.error_code
                        != Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy,
                        ))
                {
                    terminal_errors.push(format!("{outcome:?}"));
                }
                outcomes.push(format!("{outcome:?}"));
            }
            projected = controller.blueprint_snapshot().is_some_and(|snapshot| {
                snapshot.edit_cursor.is_some_and(|cursor| {
                    cursor.session == before.session && cursor.seq == before.seq + 1
                }) && snapshot
                    .document
                    .node(node)
                    .is_some_and(|node| node.title == expected)
            });
            if projected
                && controller
                    .blueprint_author
                    .pending_local_projection
                    .is_none()
            {
                break;
            }
            std::thread::yield_now();
        }
        core.stop();
        definition.stop();
        blueprint.stop();
        ui.stop();
        let core_work = core.snapshot();
        let definition_work = definition.snapshot();
        let blueprint_work = blueprint.snapshot();
        let ui_work = ui.snapshot().work;
        let after = session.edit_cursor().unwrap();
        let after_history = session.history_state().unwrap();
        let accept_delta = port.accepts.load(Ordering::SeqCst) - counts.0;
        let legacy_delta = port.legacy_accepts.load(Ordering::SeqCst) - counts.1;
        let image_delta = port.images.load(Ordering::SeqCst) - counts.2;
        let full_delta = port.full.load(Ordering::SeqCst) - counts.3;
        let busy_delta = port.busy_hits.load(Ordering::SeqCst) - counts.4;
        let evidence = serde_json::json!({"history_command": label, "before": before, "after": after, "history_before": history, "history_after": after_history, "accept_delta": accept_delta, "legacy_delta": legacy_delta, "image_delta": image_delta, "full_delta": full_delta, "busy_delta": busy_delta, "projected": projected, "outcomes": outcomes, "terminal_errors": terminal_errors, "core": core_work, "definition": definition_work, "blueprint": blueprint_work, "ui": ui_work});
        println!("P1_BUSY_HISTORY_RAW {evidence}");
        let output = std::env::temp_dir().join("history-evidence");
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(
            output.join(format!("{label}-{}.json", std::process::id())),
            serde_json::to_vec_pretty(&evidence).unwrap(),
        )
        .unwrap();
        assert_eq!(
            accept_delta, 1,
            "{label}: only the original history command may be accepted"
        );
        assert_eq!(legacy_delta, 0, "{label}: no legacy accept replay");
        assert_eq!(
            busy_delta, 1,
            "{label}: inject the accepted history result's root read exactly once"
        );
        assert_eq!(after.session, before.session);
        assert_eq!(after.seq, before.seq + 1);
        if undo {
            assert_eq!(after_history.undo_len + 1, history.undo_len);
            assert_eq!(after_history.redo_len, history.redo_len + 1);
        } else {
            assert_eq!(after_history.undo_len, history.undo_len + 1);
            assert_eq!(after_history.redo_len + 1, history.redo_len);
        }
        assert!(
            terminal_errors.is_empty(),
            "{label}: accepted history may not become a terminal failure: {terminal_errors:?}"
        );
        assert!(projected, "{label}: exact history projection must complete");
        assert_eq!(
            (image_delta, full_delta),
            (0, 0),
            "{label}: no whole-source fallback"
        );
        assert_eq!(
            (
                definition_work.full_clone_calls,
                definition_work.full_validate_calls
            ),
            (0, 0),
            "{label}"
        );
        assert_eq!(
            (
                blueprint_work.document_decodes,
                blueprint_work.document_encodes,
                blueprint_work.typed_decode_attempts,
                blueprint_work.typed_encode_attempts,
                blueprint_work.graph_projection_clones,
                blueprint_work.graph_projection_clone_nodes,
                blueprint_work.graph_projection_clone_edges
            ),
            (0, 0, 0, 0, 0, 0, 0),
            "{label}"
        );
        assert_eq!(
            (
                ui_work.full_decodes,
                ui_work.full_encodes,
                ui_work.full_layout_clones,
                ui_work.materializations
            ),
            (0, 0, 0, 0),
            "{label}"
        );
        assert_eq!(
            (ui_work.cold_opens, ui_work.full_encode_measurements),
            (0, 0),
            "{label}: UI full traversal attempts"
        );
        assert_eq!(
            core_work.dropped, 0,
            "{label}: retain complete hot-window evidence"
        );
        for stage in [
            cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterializeRequest,
            cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterialize,
            cell_project::diagnostics::ProjectPerformanceStage::TypedColdOpen,
        ] {
            assert!(
                !core_work
                    .totals
                    .iter()
                    .any(|total| total.stage == stage && total.records > 0),
                "{label}: unexpected full work {stage:?}"
            );
        }
    }
    println!("{MARKER}");
}
