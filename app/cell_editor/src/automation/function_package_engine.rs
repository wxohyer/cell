//! Bounded Native function-package source preparation and explicit local permission intents.
use super::import_engine::{ImportCleanup, ImportPreparationFailure, ImportStatus};
use super::*;
use crate::function_package_execution::{
    FunctionPackageExecutionIntent, verify_function_package_execution,
};
use cell_project::{ProjectEntryRef, ProjectRevision};
use cell_storage::OperationContext;

const PREPARE: &str = "resource.function_package.prepare";
const ARCHIVE_BYTES: u64 = 16 * 1024 * 1024;

impl Automation {
    fn function_request_source(
        &self,
        operation: &str,
        id: &str,
        ctx: &HostContext<'_>,
        project: Option<db::ProjectId>,
        revision: ProjectRevision,
    ) -> Result<SourceLease, BridgeError> {
        ctx.admission
            .check(if operation == "function_package.catalog" {
                OperationClass::AuthorQuery
            } else {
                OperationClass::AuthorWrite
            })?;
        // Authorization precedes any external FD acquisition or source parsing.
        if !(ctx.authorize)(operation, &[]) {
            return Err(BridgeError::new(
                "permission_denied",
                "function package operation is outside the explicit Host grant",
            ));
        }
        if self.receipts.contains_key(id) || self.tombstones.contains_key(id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query original function operation; never replay",
            )
            .with_operation(id.into()));
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new("busy", "a project operation is active"));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|r| r.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "function operation receipt capacity is full",
            ));
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "no project session"))?;
        let source = SourceLease::capture(session, ctx.session_generation)?;
        if project.is_some_and(|project| source.project != project) {
            return Err(BridgeError::new(
                "invalid_target",
                "function package source belongs to another project",
            ));
        }
        if source.published_revision != revision {
            return Err(BridgeError::new(
                "revision_conflict",
                "function package request requires its original project revision",
            ));
        }
        Ok(source)
    }
    fn begin_function_receipt(&mut self, id: &str, generation: u64, mutating: bool) {
        self.receipts.insert(
            id.into(),
            Receipt {
                bytes: 0,
                generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = mutating;
    }
    #[cfg(test)]
    pub(super) fn start_function_import(
        &mut self,
        path: String,
        destination: ProjectEntryRef,
        resource_path: db::AssetPath,
        display_name: String,
        revision: ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        let source = self.function_request_source(PREPARE, &id, ctx, None, revision)?;
        self.start_function_import_with_source(
            path,
            destination,
            resource_path,
            display_name,
            revision,
            id,
            ctx,
            source,
        )
    }
    pub(super) fn start_function_import_with_source(
        &mut self,
        path: String,
        destination: ProjectEntryRef,
        resource_path: db::AssetPath,
        display_name: String,
        revision: ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
        source: SourceLease,
    ) -> Reply {
        super::super::import_protocol::validate_function_source(
            &path,
            &destination,
            &resource_path,
            &display_name,
        )?;
        let current = self.function_request_source(PREPARE, &id, ctx, None, revision)?;
        source.check(ctx)?;
        if current.context(&self.instance().instance) != source.context(&self.instance().instance) {
            return Err(BridgeError::new(
                "revision_conflict",
                "function preparation differs from original checked source",
            ));
        }
        if matches!(&destination, ProjectEntryRef::Project { id } if *id != source.project) {
            return Err(BridgeError::new(
                "invalid_target",
                "function package destination belongs to another project",
            ));
        }
        if self.prepared.len() >= MAX_PREPARED
            || self.imports.len() >= 2
            || self.imports.values().map(|lease| lease.budget).sum::<u64>() + ARCHIVE_BYTES
                > 512 * 1024 * 1024
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "function import staging capacity is full",
            ));
        }
        self.imports.insert(
            id.clone(),
            ImportLease {
                operation: PREPARE,
                failed_preparation: false,
                apply_operation: None,
                source: source.clone(),
                session: source.session.clone(),
                generation: source.generation,
                cleanup: None,
                budget: ARCHIVE_BYTES,
                created: Instant::now(),
                status: ImportStatus::Preparing,
            },
        );
        self.begin_function_receipt(&id, source.generation, true);
        let (tx, wake, operation_id) = (self.tx.clone(), self.wake.clone(), id.clone());
        let generation = source.generation;
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let bytes = super::function_package_source::read_native(&path)?;
                pollster::block_on(blueprint_editor::prepare_function_package_import_retained(
                    source.session.as_ref(),
                    &bytes,
                    destination,
                    resource_path,
                    display_name,
                    revision,
                    OperationContext::default(),
                ))
                .map_err(|failure| ImportPreparationFailure {
                    error: BridgeError::from(failure.error),
                    cleanup: failure.run.map(ImportCleanup::FunctionPackage),
                })
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "unknown",
                    "function import worker panicked; staging reservation retained",
                )
                .into())
            });
            let _ = tx.send(Completion {
                id: operation_id,
                project: source.project,
                generation: source.generation,
                operation: PREPARE.into(),
                result: Finished::FunctionImportPrepared { source, result },
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
    pub(super) fn complete_function_import(
        &mut self,
        id: &str,
        source: SourceLease,
        result: Result<blueprint_editor::FunctionPackageImportCandidate, ImportPreparationFailure>,
        ctx: &HostContext<'_>,
    ) -> OperationState {
        let Some(mut lease) = self.imports.remove(id) else {
            return OperationState::Failed {
                error: BridgeError::new("unknown", "function staging reservation disappeared"),
            };
        };
        let candidate = match result {
            Ok(candidate) => candidate,
            Err(failure) => {
                let error = failure.error;
                if let Some(cleanup) = failure.cleanup {
                    lease.cleanup = Some(cleanup);
                    lease.failed_preparation = true;
                    lease.status = ImportStatus::CleanupFailed;
                    self.imports.insert(id.into(), lease);
                } else if is_uncertain_code(&error.code) {
                    lease.status = ImportStatus::Unknown;
                    self.imports.insert(id.into(), lease);
                }
                return OperationState::Failed { error };
            }
        };
        lease.cleanup = Some(ImportCleanup::FunctionPackage(candidate.run));
        let plan = PreparedPlan::Import {
            plan: candidate.prepared,
            expected_edit: source.author_cursor,
        };
        let checked = (|| {
            source.check(ctx)?;
            ctx.admission.check(OperationClass::AuthorWrite)?;
            if ctx.busy {
                return Err(BridgeError::new(
                    "busy",
                    "Host became busy while function package was preparing",
                ));
            }
            if plan.preview().expected_revision != source.published_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "function plan has a different original revision",
                ));
            }
            if self.prepared.len() >= MAX_PREPARED {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "function prepared capacity is full",
                ));
            }
            if !(ctx.authorize)(PREPARE, plan.authorization_requirements()?) {
                return Err(BridgeError::new(
                    "permission_denied",
                    "function import requirements exceed Host delegation",
                ));
            }
            let review = plan.encode_review(&source)?;
            if self.prepared.values().map(|p| p.bytes).sum::<usize>() + review.len()
                > MAX_PREPARED_BYTES
            {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "function review registry is full",
                ));
            }
            Ok(review)
        })();
        match checked {
            Err(error) => {
                lease.status = if is_uncertain_code(&error.code) {
                    ImportStatus::Unknown
                } else {
                    ImportStatus::CleanupQueued
                };
                self.imports.insert(id.into(), lease);
                OperationState::Failed { error }
            }
            Ok(review) => {
                let handle = uuid::Uuid::new_v4().to_string();
                let bytes = review.len();
                let review: Value =
                    serde_json::from_slice(&review).expect("encoded formal function review");
                self.prepared.insert(
                    handle.clone(),
                    Prepared {
                        generation: source.generation,
                        bytes,
                        operation: PREPARE.into(),
                        source: source.clone(),
                        plan,
                        created: Instant::now(),
                    },
                );
                lease.status = ImportStatus::Prepared;
                lease.created = Instant::now();
                self.imports.insert(handle.clone(), lease);
                OperationState::Completed {
                    result: json!({"prepared":handle,"review":review,"context":source.context(&self.instance().instance),"expires_in_seconds":300,"execution_granted":false}),
                }
            }
        }
    }
    pub(super) fn start_function_execution(
        &mut self,
        intent: FunctionPackageExecutionIntent,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        intent.validate().map_err(BridgeError::from)?;
        let operation = intent.operation();
        let source = self.function_request_source(
            operation,
            &id,
            ctx,
            Some(intent.project),
            intent.expected_revision,
        )?;
        if intent.session_generation != ctx.session_generation {
            return Err(BridgeError::new(
                "instance_changed",
                "execution permission request belongs to a retired session",
            ));
        }
        self.begin_function_receipt(&id, source.generation, false);
        let (tx, wake, operation_id) = (self.tx.clone(), self.wake.clone(), id.clone());
        let generation = source.generation;
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(verify_function_package_execution(
                    source.session.clone(),
                    intent,
                    OperationContext::default(),
                ))
                .map_err(BridgeError::from)
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "operation_failed",
                    "function execution verification failed before granting permission",
                ))
            });
            let _ = tx.send(Completion {
                id: operation_id,
                project: source.project,
                generation: source.generation,
                operation: operation.into(),
                result: Finished::FunctionExecution { source, result },
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
    pub(super) fn start_function_catalog(
        &mut self,
        project: db::ProjectId,
        revision: ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        let operation = "function_package.catalog";
        let source = self.function_request_source(operation, &id, ctx, Some(project), revision)?;
        self.begin_function_receipt(&id, source.generation, false);
        let (tx, wake, operation_id) = (self.tx.clone(), self.wake.clone(), id.clone());
        let generation = source.generation;
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let packages = pollster::block_on(
                    crate::function_library_catalog::read_project_function_catalog(
                        source.session.as_ref(),
                        project,
                        revision,
                        OperationContext::default(),
                    ),
                )
                .map_err(BridgeError::from)?;
                // Contracts appear once per package. Duplicating LibrarySpec for each entry
                // would multiply bounded author descriptors into an unbounded response.
                let packages: Vec<_> = packages.into_iter().map(|package| json!({
                    "name":package.name,"source":package.source,"descriptor":package.descriptor,
                })).collect();
                let value =
                    json!({"project":project,"project_revision":revision,"packages":packages});
                encode_bounded(&value, MAX_RESULT_BYTES - 4096)?;
                Ok(value)
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "operation_failed",
                    "function catalog read failed",
                ))
            });
            let _ = tx.send(Completion {
                id: operation_id,
                project,
                generation: source.generation,
                operation: operation.into(),
                result: Finished::FunctionCatalog { source, result },
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":generation}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::function_package_execution::FunctionPackageExecutionAction;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation, String) {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Function bridge".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temp.path().join("Functions.cell"),
                    )),
                }),
        )
        .unwrap();
        session
            .register_domain_adapter(Arc::new(blueprint_editor::FunctionPackageProjectAdapter))
            .unwrap();
        let path = temp.path().join("Probe.cellfn");
        std::fs::write(
            &path,
            include_bytes!(
                "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
            ),
        )
        .unwrap();
        let path = path.canonicalize().unwrap().to_str().unwrap().to_owned();
        (
            temp,
            session,
            Automation::start(Arc::new(|| {})).unwrap(),
            path,
        )
    }
    fn ctx(session: &ProjectSessionHandle) -> HostContext<'_> {
        HostContext {
            session: Some(session.clone()),
            session_generation: 0,
            runtime_access: None,
            state: json!({}),
            busy: false,
            admission: HostAdmission::default(),
            authorize: &|_, _| true,
        }
    }
    fn revision(session: &ProjectSessionHandle) -> ProjectRevision {
        ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation)
    }
    fn drain(
        app: &mut Automation,
        session: &ProjectSessionHandle,
        callback: &mut dyn FnMut(ViewIntent) -> Reply,
    ) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while app.in_flight {
            app.pump(ctx(session), callback);
            assert!(Instant::now() < deadline, "function bridge timeout");
            std::thread::yield_now();
        }
    }
    fn prepare(app: &mut Automation, session: &ProjectSessionHandle, path: String) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        app.start_function_import(
            path,
            ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            db::AssetPath::new("Probe.cellfunclib").unwrap(),
            "Probe".into(),
            revision(session),
            id.clone(),
            &ctx(session),
        )
        .unwrap();
        drain(app, session, &mut |_| {
            panic!("import must not call Host view")
        });
        match &app.receipts[&id].state {
            OperationState::Completed { result } => result["prepared"].as_str().unwrap().into(),
            state => panic!("{state:?}"),
        }
    }
    struct FailedPreparationCleanup {
        inner: ProjectSessionHandle,
        failed_cancels: std::sync::atomic::AtomicUsize,
    }
    impl cell_project::ProjectSessionQueryPort for FailedPreparationCleanup {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, cell_project::ProjectSessionPortError>
        {
            self.inner.current_explorer_snapshot()
        }
        fn current_catalog(
            &self,
        ) -> Result<db::ResourceCatalog, cell_project::ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn history_state(
            &self,
        ) -> Result<cell_project::ProjectHistoryState, cell_project::ProjectSessionPortError>
        {
            self.inner.history_state()
        }
        fn author_cursor(
            &self,
        ) -> Result<Option<cell_project::ProjectEditCursor>, cell_project::ProjectSessionPortError>
        {
            self.inner.author_cursor()
        }
    }
    impl cell_project::ProjectSessionAdapterPort for FailedPreparationCleanup {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), cell_project::ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(
            &self,
        ) -> Result<usize, cell_project::ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(
            &self,
        ) -> Result<Vec<String>, cell_project::ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl cell_project::ProjectSessionCommandPort for FailedPreparationCleanup {
        fn execute_command(
            &self,
            command: cell_project::ProjectCommand,
            label: String,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
        fn begin_import(
            &self,
            budget: cell_project::ImportBudget,
            revision: ProjectRevision,
            context: OperationContext,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ImportRun> {
            self.inner.begin_import(budget, revision, context)
        }
        fn stage_import_blob<'a>(
            &'a self,
            _run: &'a cell_project::ImportRun,
            _bytes: &'a [u8],
            _context: OperationContext,
        ) -> cell_project::ProjectSessionFuture<'a, cell_project::StagedBlob> {
            Box::pin(async {
                Err(cell_project::ProjectSessionPortError::new(
                    cell_project::ProjectSessionErrorCode::PermissionDenied,
                    "named stage fault",
                    "stage rejected before any Apply",
                ))
            })
        }
        fn cancel_import<'a>(
            &'a self,
            run: &'a cell_project::ImportRun,
            context: OperationContext,
        ) -> cell_project::ProjectSessionFuture<'a, ()> {
            Box::pin(async move {
                if self
                    .failed_cancels
                    .fetch_update(
                        std::sync::atomic::Ordering::AcqRel,
                        std::sync::atomic::Ordering::Acquire,
                        |left| left.checked_sub(1),
                    )
                    .is_ok()
                {
                    return Err(cell_project::ProjectSessionPortError::new(
                        cell_project::ProjectSessionErrorCode::StorageUnavailable,
                        "named cleanup fault",
                        "cleanup completion not observed",
                    ));
                }
                self.inner.cancel_import(run, context).await
            })
        }
    }
    impl cell_project::ProjectSessionExternalPort for FailedPreparationCleanup {
        fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }
    #[test]
    fn failed_cleanup_attempt_can_ack_while_original_run_blocks_close_then_retry_settles_parent() {
        let (_temp, inner, mut app, path) = fixture();
        let before = (
            inner.current_catalog().unwrap(),
            inner.author_cursor().unwrap(),
            inner.history_state().unwrap(),
        );
        let session: ProjectSessionHandle = Arc::new(FailedPreparationCleanup {
            inner: inner.clone(),
            failed_cancels: std::sync::atomic::AtomicUsize::new(2),
        });
        let parent = uuid::Uuid::new_v4().to_string();
        app.start_function_import(
            path,
            ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            db::AssetPath::new("Retained.cellfunclib").unwrap(),
            "Retained".into(),
            revision(&session),
            parent.clone(),
            &ctx(&session),
        )
        .unwrap();
        drain(&mut app, &session, &mut |_| panic!("no GUI"));
        let original_error = match &app.receipts[&parent].state {
            OperationState::Failed { error } => error.clone(),
            state => panic!("{state:?}"),
        };
        assert!(app.imports[&parent].failed_preparation);
        assert!(app.acknowledge(&parent, 0).is_err());
        let run = match app.imports[&parent].cleanup.as_ref().unwrap() {
            ImportCleanup::FunctionPackage(run) => run.id(),
            _ => panic!("exact function run"),
        };
        let first = uuid::Uuid::new_v4().to_string();
        app.cancel_import_for_operation(
            parent.clone(),
            first.clone(),
            &ctx(&session),
            "resource.function_package.cancel",
            PREPARE,
        )
        .unwrap();
        drain(&mut app, &session, &mut |_| panic!("no GUI"));
        let OperationState::Completed { result } = &app.receipts[&first].state else {
            panic!("known cleanup attempt failure")
        };
        assert_eq!(result["status"], "failed");
        assert_eq!(result["phase"], "cleanup_failed");
        assert_eq!(result["reservation_retained"], true);
        assert_eq!(result["original_error"]["code"], "storage_unavailable");
        assert_eq!(
            result["original_error"]["message"],
            "cleanup completion not observed"
        );
        app.acknowledge(&first, 0).unwrap();
        assert!(app.has_unresolved_project_results());
        assert!(matches!(
            app.imports[&parent].status,
            ImportStatus::CleanupFailed
        ));
        assert!(
            matches!(app.imports[&parent].cleanup.as_ref(),Some(ImportCleanup::FunctionPackage(retained)) if retained.id()==run)
        );
        assert!(app.acknowledge(&parent, 0).is_err());
        let second = uuid::Uuid::new_v4().to_string();
        app.cancel_import_for_operation(
            parent.clone(),
            second.clone(),
            &ctx(&session),
            "resource.function_package.cancel",
            PREPARE,
        )
        .unwrap();
        drain(&mut app, &session, &mut |_| panic!("no GUI"));
        let OperationState::Completed { result } = &app.receipts[&parent].state else {
            panic!("original preparation must settle known failure")
        };
        assert_eq!(result["phase"], "preparation_failed_cleanup_confirmed");
        assert_eq!(result["status"], "failed");
        assert_eq!(result["cleanup_confirmed"], true);
        assert_eq!(
            result["original_error"],
            serde_json::to_value(original_error).unwrap()
        );
        assert!(result.get("changes").is_none() && result.get("diff").is_none());
        assert!(app.imports.is_empty() && !app.has_unresolved_project_results());
        app.acknowledge(&parent, 0).unwrap();
        assert!(matches!(
            app.receipts[&second].state,
            OperationState::Completed { .. }
        ));
        assert_eq!(
            (
                inner.current_catalog().unwrap(),
                inner.author_cursor().unwrap(),
                inner.history_state().unwrap()
            ),
            before
        );
    }
    #[test]
    fn function_import_prepare_permission_and_cancel_preserve_author_state() {
        let (_temp, session, mut app, path) = fixture();
        let before = session.author_cursor().unwrap();
        let rev = revision(&session);
        let mut denied = ctx(&session);
        denied.authorize = &|_, _| false;
        let error = app
            .start_function_import(
                "/missing/secret.cellfn".into(),
                ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                db::AssetPath::new("Probe.cellfunclib").unwrap(),
                "Probe".into(),
                rev,
                "denied".into(),
                &denied,
            )
            .unwrap_err();
        assert_eq!(error.code, "permission_denied");
        assert!(app.imports.is_empty());
        assert!(app.receipts.is_empty());
        let handle = prepare(&mut app, &session, path);
        assert_eq!(session.author_cursor().unwrap(), before);
        assert_eq!(revision(&session), rev);
        assert!(
            pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
                session.manifest().project_id
            )))
            .unwrap()
            .assets
            .is_empty()
        );
        assert!(
            app.cancel_import(handle.clone(), "wrong-operation".into(), &ctx(&session))
                .is_err()
        );
        app.cancel_import_for_operation(
            handle.clone(),
            "cancel".into(),
            &ctx(&session),
            "resource.function_package.cancel",
            PREPARE,
        )
        .unwrap();
        drain(&mut app, &session, &mut |_| {
            panic!("cleanup must not touch Host")
        });
        assert!(app.imports.is_empty());
        assert!(!app.prepared.contains_key(&handle));
        assert_eq!(session.author_cursor().unwrap(), before);
    }
    #[test]
    fn function_import_apply_preserves_session_acceptance_and_execution_proof_is_explicit() {
        let (_temp, session, mut app, path) = fixture();
        let before = session.author_cursor().unwrap();
        let rev = revision(&session);
        let handle = prepare(&mut app, &session, path);
        app.start_project(
            Request::Apply {
                prepared: handle.clone(),
            },
            "apply".into(),
            &ctx(&session),
            Some(test_author_context(&app, &session)),
        )
        .unwrap();
        drain(&mut app, &session, &mut |_| {
            panic!("import does not grant execution")
        });
        assert!(
            app.imports.is_empty(),
            "accepted import must not be queued for cleanup"
        );
        assert!(
            app.start_project(
                Request::Apply { prepared: handle },
                "again".into(),
                &ctx(&session),
                Some(test_author_context(&app, &session))
            )
            .is_err()
        );
        let completed = app.take_completed_results();
        assert_eq!(completed.len(), 1);
        #[cfg(feature = "memory-authoring-test")]
        {
            assert!(
                matches!(&completed[0].result, CompletedProjectOutcome::SessionEdit(edit) if edit.status == cell_project::ProjectSessionEditStatus::AcceptedInSession)
            );
            assert_eq!(revision(&session), rev);
            assert_eq!(
                session.author_cursor().unwrap().unwrap().seq,
                before.unwrap().seq + 1
            );
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            let _ = before;
            assert!(
                matches!(&completed[0].result, CompletedProjectOutcome::Command(result) if result.status == cell_project::ProjectCommandStatus::Applied)
            );
            assert!(revision(&session) > rev);
        }
        let packages = pollster::block_on(
            crate::function_library_catalog::read_project_function_catalog(
                session.as_ref(),
                session.manifest().project_id,
                revision(&session),
                OperationContext::default(),
            ),
        )
        .unwrap();
        assert_eq!(packages.len(), 1);
        let package = &packages[0];
        let intent = FunctionPackageExecutionIntent {
            action: FunctionPackageExecutionAction::Grant,
            project: session.manifest().project_id,
            session_generation: 0,
            expected_revision: revision(&session),
            source: package.source,
            package_digest: package.descriptor.package_digest.clone(),
        };
        let mut invalid = intent.clone();
        invalid.package_digest = format!("sha256:{}", "0".repeat(64));
        app.start_function_execution(invalid, "invalid-grant".into(), &ctx(&session))
            .unwrap();
        drain(&mut app, &session, &mut |_| {
            panic!("unverified digest must never reach local approvals")
        });
        assert!(matches!(
            app.receipts["invalid-grant"].state,
            OperationState::Failed { .. }
        ));
        let cursor = session.author_cursor().unwrap();
        let history = session.history_state().unwrap();
        app.start_function_execution(intent, "grant".into(), &ctx(&session))
            .unwrap();
        let mut deliveries = 0;
        drain(&mut app, &session, &mut |intent| {
            let ViewIntent::VerifiedFunctionPackageExecution { proof } = intent else {
                panic!("wrong Host intent")
            };
            proof.recheck(&session, 0).unwrap();
            assert_eq!(proof.intent().source, package.source);
            assert!(proof.recheck(&session, 1).is_err());
            deliveries += 1;
            Ok(json!({"status":"completed"}))
        });
        assert_eq!(deliveries, 1);
        assert_eq!(session.author_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert!(matches!(
            app.receipts["grant"].state,
            OperationState::Completed { .. }
        ));
    }
    #[test]
    fn unknown_function_import_keeps_original_staging_and_disallows_cancel() {
        let (_temp, session, mut app, path) = fixture();
        let handle = prepare(&mut app, &session, path);
        app.mark_import_apply(&handle, "unknown-apply");
        app.finish_import_apply(
            "unknown-apply",
            &Err(BridgeError::new("unknown", "transport outcome unknown")),
        );
        assert!(matches!(app.imports[&handle].status, ImportStatus::Unknown));
        assert_eq!(
            app.imports[&handle].apply_operation.as_deref(),
            Some("unknown-apply")
        );
        app.finish_import_apply(
            "unrelated-operation",
            &Ok(json!({"status":"accepted_in_session"})),
        );
        assert!(
            app.imports.contains_key(&handle),
            "another operation cannot retire an unknown import"
        );
        assert!(
            app.cancel_import_for_operation(
                handle,
                "cancel".into(),
                &ctx(&session),
                "resource.function_package.cancel",
                PREPARE
            )
            .is_err()
        );
        assert_eq!(app.imports.len(), 1);
        app.receipts.insert(
            "unknown-apply".into(),
            Receipt {
                bytes: 0,
                generation: 0,
                state: OperationState::Failed {
                    error: BridgeError::new("unknown", "original Apply unresolved"),
                },
                changed: Instant::now(),
            },
        );
        assert!(app.acknowledge("unknown-apply", 0).is_err());
    }
}
