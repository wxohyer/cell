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
    Applying(String),
    Unknown,
}
#[derive(Clone)]
pub(super) enum ImportCleanup {
    Gltf(Arc<scene_editor::GltfImportCleanup>),
    FunctionPackage(cell_project::ImportRun),
}
impl ImportCleanup {
    pub(super) async fn cancel(
        &self,
        session: &dyn cell_project::ProjectSessionPort,
    ) -> Result<(), BridgeError> {
        match self {
            Self::Gltf(cleanup) => cleanup.cancel(session).await.map_err(|_| {
                BridgeError::new(
                    "storage_unavailable",
                    "import cleanup failed; reservation retained",
                )
            }),
            Self::FunctionPackage(run) => session
                .cancel_import(run, cell_storage::OperationContext::default())
                .await
                .map_err(Into::into),
        }
    }
}
pub(super) struct ImportLease {
    pub operation: &'static str,
    pub session: ProjectSessionHandle,
    pub generation: u64,
    pub cleanup: Option<ImportCleanup>,
    pub budget: u64,
    pub created: Instant,
    pub status: ImportStatus,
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
    pub(super) fn start_import(
        &mut self,
        path: String,
        destination: cell_project::ProjectEntryRef,
        label: String,
        revision: cell_project::ProjectRevision,
        id: String,
        ctx: &HostContext<'_>,
    ) -> Reply {
        super::super::import_protocol::validate_source(&path, &destination, &label)?;
        ctx.admission.check(OperationClass::AuthorWrite)?;
        if self.receipts.contains_key(&id) || self.tombstones.contains_key(&id) {
            return Err(BridgeError::new(
                "already_submitted",
                "query original import preparation instead of replaying",
            )
            .with_operation(id));
        }
        if self.in_flight || ctx.busy || !self.lifecycle_pending.is_empty() {
            return Err(BridgeError::new("busy", "a project operation is active"));
        }
        if self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
            || self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
                > MAX_RECEIPT_BYTES
            || self.prepared.len() >= MAX_PREPARED
            || self.imports.len() >= IMPORT_COUNT
            || self.imports.values().map(|l| l.budget).sum::<u64>() + STANDARD_BYTES > IMPORT_BYTES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "import staging or operation capacity is full",
            ));
        }
        if !(ctx.authorize)("resource.import3d.prepare", &[]) {
            return denied();
        }
        let session = ctx
            .session
            .clone()
            .ok_or_else(|| BridgeError::new("not_found", "no project session"))?;
        let project = session.manifest().project_id;
        if session
            .current_explorer_snapshot()
            .map_err(BridgeError::from)?
            .generation
            != revision.value()
        {
            return Err(BridgeError::new(
                "revision_conflict",
                "import requires the exact original project revision",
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
                session: session.clone(),
                generation: ctx.session_generation,
                cleanup: None,
                budget: STANDARD_BYTES,
                created: Instant::now(),
                status: ImportStatus::Preparing,
            },
        );
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes: 0,
                generation: ctx.session_generation,
                state: OperationState::Pending,
                changed: Instant::now(),
            },
        );
        self.in_flight = true;
        self.mutating = true;
        let (tx, wake, worker_id, generation) = (
            self.tx.clone(),
            self.wake.clone(),
            id.clone(),
            ctx.session_generation,
        );
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if !std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file()) {
                    return Err(BridgeError::new(
                        "invalid_input",
                        "source must be a regular native file, not a symlink",
                    ));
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
                pollster::block_on(scene_editor::prepare_gltf_source_auto_into(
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
                .map_err(import_error)
            }))
            .unwrap_or_else(|_| {
                Err(BridgeError::new(
                    "unknown",
                    "import worker panicked; retain staging reservation and inspect recovery",
                ))
            });
            let _ = tx.send(Completion {
                id: worker_id,
                project,
                generation,
                operation: "resource.import3d.prepare".into(),
                result: Finished::ImportPrepared(Box::new(result)),
            });
            wake();
        });
        Ok(
            json!({"operation":id,"receipt":OperationState::Pending,"session_generation":ctx.session_generation}),
        )
    }
    pub(super) fn complete_import(
        &mut self,
        id: &str,
        generation: u64,
        result: Result<scene_editor::PreparedGltfImport, BridgeError>,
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
            Err(error) => {
                if matches!(
                    error.code.as_str(),
                    "unknown"
                        | "transport"
                        | "storage_unavailable"
                        | "recovery_required"
                        | "faulted_session"
                ) {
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
                    let source = SourceLease::capture(lease.session.clone(), generation)?;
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
                    let encoded = encode_bounded(plan.preview(), MAX_RESULT_BYTES / 2)?;
                    if self.prepared.values().map(|p| p.bytes).sum::<usize>() + encoded.len()
                        > MAX_PREPARED_BYTES
                    {
                        return Err(BridgeError::new(
                            "budget_exceeded",
                            "prepared review registry is full",
                        ));
                    }
                    Ok((encoded, source))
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
                    Ok((encoded, source)) => {
                        let handle = uuid::Uuid::new_v4().to_string();
                        let review: Value =
                            serde_json::from_slice(&encoded).expect("formal bounded review");
                        self.prepared.insert(
                            handle.clone(),
                            Prepared {
                                generation,
                                bytes: encoded.len(),
                                operation: "resource.import3d.prepare".into(),
                                source,
                                plan: PreparedPlan::Durable(plan),
                                created: Instant::now(),
                            },
                        );
                        lease.status = ImportStatus::Prepared;
                        lease.created = Instant::now();
                        self.imports.insert(handle.clone(), lease);
                        OperationState::Completed {
                            result: json!({"prepared":handle,"prefab":prefab,"review":review,"expires_in_seconds":300,"profile":"standard","output_budget_bytes":STANDARD_BYTES}),
                        }
                    }
                }
            }
        }
    }
    pub(super) fn mark_import_apply(&mut self, handle: &str, operation: &str) {
        if let Some(lease) = self.imports.get_mut(handle) {
            lease.status = ImportStatus::Applying(operation.into());
        }
    }
    pub(super) fn finish_import_apply(&mut self, operation: &str, result: &Reply) {
        let key = self
            .imports
            .iter()
            .find(|(_, l)| matches!(&l.status,ImportStatus::Applying(id) if id==operation))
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
        if lease.generation != ctx.session_generation {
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
    pub(super) fn maintain_imports(&mut self, generation: u64, busy: bool) {
        for (handle, lease) in &mut self.imports {
            if matches!(lease.status, ImportStatus::Prepared)
                && (lease.generation != generation
                    || lease.created.elapsed() >= Duration::from_secs(300))
            {
                self.prepared.remove(handle);
                lease.status = ImportStatus::CleanupQueued;
            }
        }
        if !busy {
            self.schedule_import_cleanup();
        }
    }
    fn schedule_import_cleanup(&mut self) {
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
            .and_then(|r| {
                r.map_err(|_| {
                    BridgeError::new(
                        "storage_unavailable",
                        "import cleanup failed; reservation retained",
                    )
                })
            });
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
        if result.is_ok() {
            self.imports.remove(&handle);
        } else if let Some(lease) = self.imports.get_mut(&handle) {
            lease.status = ImportStatus::CleanupFailed;
        }
        let state = terminal(result.map(|_| json!({"cancelled":true,"staging_cleaned":true})));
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

#[cfg(test)]
mod tests {
    use super::*;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectLocator, ProjectStoreProvider,
    };
    fn fixture() -> (tempfile::TempDir, ProjectSessionHandle, Automation, String) {
        let temp = tempfile::tempdir().unwrap();
        let session = pollster::block_on(
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"))
                .create_project(ProjectCreateRequest {
                    name: "Import bridge".into(),
                    locator: Some(ProjectLocator::DesktopPath(temp.path().join("Import.cell"))),
                }),
        )
        .unwrap();
        session
            .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(scene_editor::ImportRecordAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
            .unwrap();
        let bin = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .chain([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes))
            .collect::<Vec<_>>();
        let mut json=serde_json::to_vec(&json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"name":"Triangle"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"buffers":[{"byteLength":bin.len()}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}]})).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bin = bin;
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let mut bytes = b"glTF".to_vec();
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes.extend((bin.len() as u32).to_le_bytes());
        bytes.extend(b"BIN\0");
        bytes.extend(bin);
        let path = temp.path().join("triangle.glb");
        std::fs::write(&path, bytes).unwrap();
        (
            temp,
            session,
            Automation::start(Arc::new(|| {})).unwrap(),
            path.to_str().unwrap().into(),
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
    fn revision(session: &ProjectSessionHandle) -> cell_project::ProjectRevision {
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation)
    }
    fn drain(app: &mut Automation, session: &ProjectSessionHandle) {
        let end = Instant::now() + Duration::from_secs(20);
        while app.in_flight {
            app.pump(ctx(session), &mut |_| panic!("import never calls widgets"));
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    fn prepare(app: &mut Automation, session: &ProjectSessionHandle, path: String) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        app.start_import(
            path,
            cell_project::ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            "QA import source".into(),
            revision(session),
            id.clone(),
            &ctx(session),
        )
        .unwrap();
        drain(app, session);
        let OperationState::Completed { result } = &app.receipts[&id].state else {
            panic!("{:?}", app.receipts[&id].state)
        };
        result["prepared"].as_str().unwrap().into()
    }
    #[test]
    fn native_source_prepare_is_unpublished_and_explicit_cancel_releases_exact_staging() {
        let (_temp, session, mut app, path) = fixture();
        let before = revision(&session);
        let handle = prepare(&mut app, &session, path);
        assert_eq!(revision(&session), before);
        assert!(
            pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
                session.manifest().project_id
            )))
            .unwrap()
            .assets
            .is_empty()
        );
        assert_eq!(app.imports.len(), 1);
        assert_eq!(app.imports[&handle].budget, STANDARD_BYTES);
        let cancel = uuid::Uuid::new_v4().to_string();
        app.cancel_import(handle.clone(), cancel.clone(), &ctx(&session))
            .unwrap();
        drain(&mut app, &session);
        assert!(app.imports.is_empty());
        assert!(!app.prepared.contains_key(&handle));
        assert_eq!(revision(&session), before);
        assert!(matches!(
            app.receipts[&cancel].state,
            OperationState::Completed { .. }
        ));
        app.acknowledge(&cancel, 0).unwrap();
    }
    #[test]
    fn formal_import_apply_consumes_same_plan_once_and_unknown_never_cleans_staging() {
        let (_temp, session, mut app, path) = fixture();
        let handle = prepare(&mut app, &session, path.clone());
        let id = uuid::Uuid::new_v4().to_string();
        app.start_project(
            Request::Apply {
                prepared: handle.clone(),
            },
            id.clone(),
            &ctx(&session),
            Some(test_author_context(&app, &session)),
        )
        .unwrap();
        drain(&mut app, &session);
        assert!(app.imports.is_empty());
        assert!(!app.prepared.contains_key(&handle));
        assert!(app.take_completed_results().iter().any(
            |r| matches!(&r.result, CompletedProjectOutcome::Command(result)
                    if result.status == cell_project::ProjectCommandStatus::Applied)
        ));
        assert!(
            !pollster::block_on(session.query_assets(cell_project::ProjectAssetQuery::new(
                session.manifest().project_id
            )))
            .unwrap()
            .assets
            .is_empty()
        );
        assert!(
            app.start_project(
                Request::Apply { prepared: handle },
                uuid::Uuid::new_v4().to_string(),
                &ctx(&session),
                Some(test_author_context(&app, &session))
            )
            .is_err()
        );
        let unknown = prepare(&mut app, &session, path);
        app.mark_import_apply(&unknown, "unknown-apply");
        app.prepared.remove(&unknown);
        app.finish_import_apply(
            "unknown-apply",
            &Err(BridgeError::new(
                "unknown",
                "simulated missing apply receipt",
            )),
        );
        app.maintain_imports(1, false);
        assert!(!app.in_flight);
        assert!(matches!(
            app.imports[&unknown].status,
            ImportStatus::Unknown
        ));
        assert!(
            app.cancel_import(
                unknown.clone(),
                uuid::Uuid::new_v4().to_string(),
                &ctx(&session)
            )
            .is_err()
        );
        // Test-only confirmed non-publication reconciliation releases the known staged fixture.
        let lease = app.imports.remove(&unknown).unwrap();
        pollster::block_on(lease.cleanup.unwrap().cancel(session.as_ref())).unwrap();
    }
    #[test]
    fn ttl_and_generation_retirement_cleanup_prepared_jobs_without_publication() {
        let (_temp, session, mut app, path) = fixture();
        let before = revision(&session);
        let handle = prepare(&mut app, &session, path.clone());
        app.imports.get_mut(&handle).unwrap().created = Instant::now() - Duration::from_secs(301);
        app.maintain_imports(0, false);
        drain(&mut app, &session);
        assert!(app.imports.is_empty());
        assert_eq!(revision(&session), before);
        let handle = prepare(&mut app, &session, path);
        app.maintain_imports(1, false);
        drain(&mut app, &session);
        assert!(!app.prepared.contains_key(&handle));
        assert!(app.imports.is_empty());
        assert_eq!(revision(&session), before);
    }
    #[test]
    fn independent_staging_admission_rejects_third_job_before_source_io() {
        let (_temp, session, mut app, path) = fixture();
        let first = prepare(&mut app, &session, path.clone());
        let second = prepare(&mut app, &session, path);
        assert_eq!(app.imports.len(), 2);
        assert_eq!(
            app.imports.values().map(|l| l.budget).sum::<u64>(),
            2 * STANDARD_BYTES
        );
        let error = app
            .start_import(
                "/tmp/nonexistent-budget-probe.glb".into(),
                cell_project::ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                "capacity".into(),
                revision(&session),
                uuid::Uuid::new_v4().to_string(),
                &ctx(&session),
            )
            .unwrap_err();
        assert_eq!(error.code, "budget_exceeded");
        assert!(!app.in_flight);
        for handle in [first, second] {
            app.cancel_import(handle, uuid::Uuid::new_v4().to_string(), &ctx(&session))
                .unwrap();
            drain(&mut app, &session);
        }
        assert!(app.imports.is_empty());
    }
}
