//! Native source acquisition is bounded; the sole formal converter/Project staging owns author writes.
use super::*;
const IMPORT_COUNT: usize = 2;
const IMPORT_BYTES: u64 = 512 * 1024 * 1024;
const STANDARD_BYTES: u64 = 128 * 1024 * 1024;
#[derive(Clone, Debug)]
pub(super) enum ImportStatus {
    Preparing,
    Prepared,
    CleanupQueued,
    Cleaning,
    CleanupFailed,
    Applying,
    Unknown,
}
#[derive(Clone, Debug)]
pub(super) enum ImportCleanup {
    /// Dropping the unconsumed plan releases all in-memory payloads.
    Document,
    Gltf(Arc<scene_editor::GltfImportCleanup>),
    FunctionPackage(cell_project::ImportRun),
    ResourcePackage(cell_project::ImportRun),
}
impl ImportCleanup {
    pub(super) async fn cancel(
        &self,
        session: &dyn cell_project::ProjectSessionPort,
    ) -> Result<(), BridgeError> {
        match self {
            Self::Document => Ok(()),
            Self::Gltf(cleanup) => cleanup.cancel(session).await.map_err(|error| {
                BridgeError::new(
                    "storage_unavailable",
                    format!("import cleanup failed; reservation retained: {error}"),
                )
            }),
            Self::FunctionPackage(run) | Self::ResourcePackage(run) => session
                .cancel_import(run, cell_storage::OperationContext::default())
                .await
                .map_err(Into::into),
        }
    }
}
pub(super) struct ImportLease {
    pub operation: &'static str,
    pub failed_preparation: bool,
    pub apply_operation: Option<String>,
    pub source: SourceLease,
    pub session: ProjectSessionHandle,
    pub generation: u64,
    pub cleanup: Option<ImportCleanup>,
    pub budget: u64,
    pub created: Instant,
    pub status: ImportStatus,
}
#[derive(Debug)]
pub(super) struct ImportPreparationFailure {
    pub error: BridgeError,
    pub cleanup: Option<ImportCleanup>,
}
impl From<BridgeError> for ImportPreparationFailure {
    fn from(error: BridgeError) -> Self {
        Self {
            error,
            cleanup: None,
        }
    }
}
fn import_error(error: scene_editor::GltfImportError) -> BridgeError {
    match error {
        scene_editor::GltfImportError::Session(error) => error.into(),
        scene_editor::GltfImportError::Cleanup { .. } => BridgeError::new(
            "unknown",
            "import staging cleanup needs recovery; do not retry source preparation",
        ),
        _ => BridgeError::new(
            "invalid_input",
            "glTF conversion/preparation rejected; inspect source and editor diagnostics",
        ),
    }
}
impl Automation {
    pub(super) fn ensure_import_staging_capacity(&self, budget: u64) -> Result<(), BridgeError> {
        if self.prepared.len() >= MAX_PREPARED
            || self.imports.len() >= IMPORT_COUNT
            || self.imports.values().map(|l| l.budget).sum::<u64>() + budget > IMPORT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "import staging capacity is full",
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn start_import(
        &mut self,
        path: String,
        destination: cell_project::ProjectEntryRef,
        label: String,
        revision: cell_project::ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        let source = SourceLease::capture(
            ctx.session
                .clone()
                .ok_or_else(|| BridgeError::new("not_found", "no project session"))?,
            ctx.session_generation,
        )?;
        self.start_import_with_source(path, destination, label, revision, id, ctx, source)
    }
    pub(super) fn start_import_with_source(
        &mut self,
        path: String,
        destination: cell_project::ProjectEntryRef,
        label: String,
        revision: cell_project::ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
        source: SourceLease,
    ) -> Reply {
        super::super::import_protocol::validate_source(&path, &destination, &label)?;
        ctx.admission.check(OperationClass::AuthorWrite)?;
        self.ensure_operation_slot(&id)?;
        self.ensure_idle_for_operation(ctx)?;
        self.ensure_import_staging_capacity(STANDARD_BYTES)?;
        if !(ctx.authorize)("resource.import3d.prepare", &[]) {
            return denied();
        }
        source.check(ctx)?;
        let session = source.session.clone();
        let project = source.project;
        if source.published_revision != revision {
            return Err(BridgeError::new(
                "revision_conflict",
                "import requires its exact original checked revision",
            ));
        }
        if matches!(&destination,cell_project::ProjectEntryRef::Project{id} if *id!=project) {
            return Err(BridgeError::new(
                "invalid_target",
                "destination project is foreign",
            ));
        }
        self.imports.insert(
            id.clone(),
            ImportLease {
                operation: "resource.import3d.prepare",
                failed_preparation: false,
                apply_operation: None,
                source: source.clone(),
                session: session.clone(),
                generation: ctx.session_generation,
                cleanup: None,
                budget: STANDARD_BYTES,
                created: Instant::now(),
                status: ImportStatus::Preparing,
            },
        );
        let generation = ctx.session_generation;
        self.insert_pending_receipt(id.clone(), generation);
        self.in_flight = true;
        self.mutating = true;
        self.spawn_completion(
            id.clone(),
            project,
            generation,
            "resource.import3d.prepare".into(),
            move || {
                let result = (|| {
                    if !std::fs::symlink_metadata(&path)
                        .is_ok_and(|meta| meta.file_type().is_file())
                    {
                        return Err(BridgeError::new(
                            "invalid_input",
                            "source must be a regular native file, not a symlink",
                        )
                        .into());
                    }
                    let source =
                        crate::gltf_source::GltfSource::read_native(std::path::Path::new(&path))
                            .map_err(|_| {
                                BridgeError::new(
                                    "invalid_input",
                                    "native glTF source is unavailable or exceeds its byte budget",
                                )
                            })?;
                    let mut dependencies = source.dependencies;
                    let _ = label; // Label belongs to wire correlation; converter creates the authoritative prepared label.
                    pollster::block_on(scene_editor::prepare_gltf_source_auto_into_retained(
                        session.as_ref(),
                        project,
                        revision,
                        &source.bytes,
                        &source.name,
                        &mut dependencies,
                        &mut cell_id::SystemIdGenerator,
                        cell_storage::OperationContext::default(),
                        destination,
                        scene_editor::GltfImportProfile::Standard,
                    ))
                    .map_err(|failure| ImportPreparationFailure {
                        error: import_error(failure.error),
                        cleanup: failure
                            .cleanup
                            .map(|cleanup| ImportCleanup::Gltf(Arc::new(cleanup))),
                    })
                })();
                Finished::ImportPrepared(Box::new(result))
            },
            || {
                Finished::ImportPrepared(Box::new(Err(BridgeError::new(
                    "unknown",
                    "import worker panicked; retain staging reservation and inspect recovery",
                )
                .into())))
            },
        );
        Self::pending_reply(&id, generation)
    }
    pub(super) fn complete_import(
        &mut self,
        id: &str,
        generation: u64,
        result: Result<scene_editor::PreparedGltfImport, ImportPreparationFailure>,
        ctx: &HostContext<'_>,
    ) -> OperationState {
        let Some(mut lease) = self.imports.remove(id) else {
            return OperationState::Failed {
                error: BridgeError::new(
                    "unknown",
                    "import staging reservation disappeared; inspect recovery",
                ),
            };
        };
        match result {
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
                OperationState::Failed { error }
            }
            Ok(imported) => {
                let (plan, cleanup, prefab) = imported.into_parts();
                lease.budget = cleanup.output_budget_bytes();
                lease.cleanup = Some(ImportCleanup::Gltf(Arc::new(cleanup)));
                let check = (|| {
                    ctx.admission.check(OperationClass::AuthorWrite)?;
                    if generation != ctx.session_generation {
                        return Err(BridgeError::new(
                            "instance_changed",
                            "project changed during import preparation",
                        ));
                    }
                    let source = lease.source.clone();
                    source.check(ctx)?;
                    if source.published_revision != plan.preview().expected_revision {
                        return Err(BridgeError::new(
                            "revision_conflict",
                            "import source changed after its original preparation",
                        ));
                    }
                    if self.prepared.len() >= MAX_PREPARED
                        || self.imports.values().map(|l| l.budget).sum::<u64>() + lease.budget
                            > IMPORT_BYTES
                    {
                        return Err(BridgeError::new(
                            "budget_exceeded",
                            "prepared import capacity is full",
                        ));
                    }
                    let requirements = plan
                        .authorization_requirements()
                        .map_err(BridgeError::from)?;
                    if !(ctx.authorize)("resource.import3d.prepare", requirements) {
                        return Err(BridgeError::new(
                            "permission_denied",
                            "import affects requirements outside delegation",
                        ));
                    }
                    let plan = PreparedPlan::Import {
                        plan,
                        expected_edit: source.author_cursor,
                    };
                    let encoded = plan.encode_review(&source)?;
                    if self.prepared.values().map(|p| p.bytes).sum::<usize>() + encoded.len()
                        > MAX_PREPARED_BYTES
                    {
                        return Err(BridgeError::new(
                            "budget_exceeded",
                            "prepared review registry is full",
                        ));
                    }
                    Ok((encoded, source, plan))
                })();
                match check {
                    Err(error) => {
                        lease.status = if is_uncertain_code(&error.code) {
                            ImportStatus::Unknown
                        } else {
                            ImportStatus::CleanupQueued
                        };
                        self.imports.insert(id.into(), lease);
                        OperationState::Failed { error }
                    }
                    Ok((encoded, source, plan)) => {
                        let handle = uuid::Uuid::new_v4().to_string();
                        let review: Value =
                            serde_json::from_slice(&encoded).expect("formal bounded review");
                        self.prepared.insert(
                            handle.clone(),
                            Prepared {
                                generation,
                                bytes: encoded.len(),
                                operation: "resource.import3d.prepare".into(),
                                source: source.clone(),
                                plan,
                                created: Instant::now(),
                            },
                        );
                        lease.status = ImportStatus::Prepared;
                        lease.created = Instant::now();
                        self.imports.insert(handle.clone(), lease);
                        OperationState::Completed {
                            result: json!({"prepared":handle,"prefab":prefab,"review":review,"context":source.context(&self.instance().instance),"expires_in_seconds":300,"profile":"standard","output_budget_bytes":STANDARD_BYTES}),
                        }
                    }
                }
            }
        }
    }
    pub(super) fn mark_import_apply(&mut self, handle: &str, operation: &str) {
        if let Some(lease) = self.imports.get_mut(handle) {
            lease.apply_operation = Some(operation.into());
            lease.status = ImportStatus::Applying;
        }
    }
    pub(super) fn finish_import_apply(&mut self, operation: &str, result: &Reply) {
        let key = self
            .imports
            .iter()
            .find(|(_, lease)| lease.apply_operation.as_deref() == Some(operation))
            .map(|(k, _)| k.clone());
        let Some(key) = key else { return };
        let state = terminal(result.clone());
        if !is_acknowledgeable(&state) {
            self.imports.get_mut(&key).unwrap().status = ImportStatus::Unknown;
            return;
        }
        if matches!(result,Ok(value) if (value["status"]=="applied" || value["status"]=="accepted_in_session"))
        {
            self.imports.remove(&key);
        } else {
            self.imports.get_mut(&key).unwrap().status = ImportStatus::CleanupQueued;
        }
    }
    pub(super) fn cancel_import(
        &mut self,
        handle: String,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        self.cancel_import_for_operation(
            handle,
            id,
            ctx,
            "resource.import3d.cancel",
            "resource.import3d.prepare",
        )
    }
    pub(super) fn cancel_import_for_operation(
        &mut self,
        handle: String,
        id: String,
        ctx: &HostContext<'_>,
        operation: &'static str,
        prepared_operation: &'static str,
    ) -> Reply {
        if self.receipts.contains_key(&id) || self.tombstones.contains_key(&id) {
            return Err(
                BridgeError::new("already_submitted", "query original cancellation")
                    .with_operation(id),
            );
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new("busy", "project operation active"));
        }
        if handle.len() > 128 {
            return Err(BridgeError::new(
                "invalid_request",
                "opaque import handle exceeds its budget",
            ));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        if !(ctx.authorize)(operation, &[]) {
            return denied();
        }
        let lease = self.imports.get_mut(&handle).ok_or_else(|| {
            BridgeError::new(
                "unknown",
                "import ticket is unavailable; inspect original receipt",
            )
        })?;
        if lease.operation != prepared_operation {
            return Err(BridgeError::new(
                "invalid_target",
                "import handle belongs to a different declared source operation",
            ));
        }
        if lease.generation != ctx.session_generation
            || ctx
                .session
                .as_ref()
                .is_none_or(|session| !ProjectSessionHandle::ptr_eq(session, &lease.session))
        {
            return Err(BridgeError::new(
                "instance_changed",
                "import belongs to a retired project",
            ));
        }
        if !matches!(
            lease.status,
            ImportStatus::Prepared | ImportStatus::CleanupFailed
        ) || lease.cleanup.is_none()
        {
            return Err(BridgeError::new(
                "unknown",
                "import apply/preparation outcome is unresolved; never clean up unknown publication",
            ));
        }
        self.prepared.remove(&handle);
        lease.status = ImportStatus::CleanupQueued;
        // This is an explicit accepted cancellation; cleanup outcome is represented by its operation.
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: ctx.session_generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.import_cleanup_receipts
            .insert(handle.clone(), id.clone());
        self.schedule_import_cleanup();
        Ok(json!({"operation":id,"receipt":OperationState::Pending}))
    }
    pub(super) fn queue_prepared_import_cleanup(&mut self) {
        for (handle, lease) in &mut self.imports {
            if matches!(lease.status, ImportStatus::Prepared) {
                self.prepared.remove(handle);
                lease.status = ImportStatus::CleanupQueued;
            }
        }
    }
    pub(super) fn maintain_imports(&mut self, generation: u64, busy: bool) {
        for (handle, lease) in &mut self.imports {
            if matches!(lease.status, ImportStatus::Prepared)
                && (lease.generation != generation
                    || lease.created.elapsed() >= Duration::from_secs(300)
                    || self.closing)
            {
                self.prepared.remove(handle);
                lease.status = ImportStatus::CleanupQueued;
            }
        }
        if !busy {
            self.schedule_import_cleanup();
        }
    }
    pub(super) fn schedule_import_cleanup(&mut self) {
        if self.in_flight {
            return;
        }
        let Some((handle, lease)) = self
            .imports
            .iter_mut()
            .find(|(_, lease)| matches!(lease.status, ImportStatus::CleanupQueued))
        else {
            return;
        };
        let Some(cleanup) = lease.cleanup.clone() else {
            lease.status = ImportStatus::Unknown;
            return;
        };
        let (handle, session, generation, project) = (
            handle.clone(),
            lease.session.clone(),
            lease.generation,
            lease.session.manifest().project_id,
        );
        lease.status = ImportStatus::Cleaning;
        self.in_flight = true;
        self.mutating = true;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(cleanup.cancel(session.as_ref()))
            }))
            .map_err(|_| {
                BridgeError::new("unknown", "import cleanup panicked; reservation retained")
            })
            .and_then(|result| result);
            let _ = tx.send(Completion {
                id: handle.clone(),
                project,
                generation,
                operation: "resource.import3d.cancel".into(),
                result: Finished::ImportCleaned { handle, result },
            });
            wake();
        });
    }
    pub(super) fn complete_import_cleanup(
        &mut self,
        handle: String,
        result: Result<(), BridgeError>,
    ) -> OperationState {
        let removed = if result.is_ok() {
            self.imports.remove(&handle)
        } else {
            if let Some(lease) = self.imports.get_mut(&handle) {
                lease.status = ImportStatus::CleanupFailed;
            }
            None
        };
        // This flag comes only from a prepare failure which returned its exact
        // cleanup ownership before any Apply handle was exposed. Never use a
        // cleanup success to infer the outcome of an unknown author Apply.
        if let Some(lease) = removed.filter(|lease| lease.failed_preparation) {
            let context = lease.source.context(&self.instance().instance);
            if let Some(receipt) = self.receipts.get_mut(&handle) {
                if let OperationState::Failed { error } = &receipt.state {
                    let resolved = OperationState::Completed {
                        result: json!({"status":"failed","phase":"preparation_failed_cleanup_confirmed","original_error":error,"cleanup_confirmed":true,"context":context,"diagnostics":[{"code":"preparation_failed","message":"original preparation failed; its exact staging cleanup is confirmed; no Apply was dispatched"}],"retry_safe":false}),
                    };
                    if let Ok(encoded) = encode_bounded(&resolved, MAX_RESULT_BYTES) {
                        receipt.state = resolved;
                        receipt.bytes = encoded.len();
                        receipt.changed = Instant::now();
                    }
                }
            }
        }
        let state = match result {
            Ok(()) => terminal(Ok(json!({"cancelled":true,"staging_cleaned":true}))),
            Err(error) => OperationState::Completed {
                result: json!({"status":"failed","phase":"cleanup_failed","original_error":error,"reservation_retained":true,"diagnostics":[{"code":"cleanup_failed","message":"cleanup attempt did not confirm retirement; original reservation and source are retained"}],"retry_safe":false}),
            },
        };
        if let Some(operation) = self.import_cleanup_receipts.remove(&handle)
            && let Some(receipt) = self.receipts.get_mut(&operation)
        {
            receipt.state = state.clone();
            receipt.bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                .map(|b| b.len())
                .unwrap_or(MAX_RESULT_BYTES);
            receipt.changed = Instant::now();
        }
        state
    }
}

