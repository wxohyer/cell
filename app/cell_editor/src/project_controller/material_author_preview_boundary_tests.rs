//! A narrow transport over one real ProjectResourceSession. Permission decisions,
//! author bytes, command reduction, dirty state and history all remain in Core.
use super::*;
use cell_id::IdGeneratorExt;
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticName, SemanticPath, SemanticRef,
    SemanticValue,
};
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::sync::{Mutex, MutexGuard};

type Core = ProjectResourceSession<DesktopFsStorage>;
struct AuthorityPort {
    core: Mutex<Core>,
    principal: PrincipalContext,
    manifest: db::ProjectManifest,
    busy_author: std::sync::atomic::AtomicBool,
    author_reads: std::sync::atomic::AtomicUsize,
    cursor_visible: std::sync::atomic::AtomicBool,
    busy_identity: std::sync::atomic::AtomicBool,
    busy_authorization: std::sync::atomic::AtomicBool,
    explorer_queries: std::sync::atomic::AtomicUsize,
    cursor_queries: std::sync::atomic::AtomicUsize,
    busy_cursor_query: std::sync::atomic::AtomicUsize,
}
impl AuthorityPort {
    fn core(&self) -> Result<MutexGuard<'_, Core>, ProjectSessionPortError> {
        self.core
            .try_lock()
            .map_err(|_| fail(ProjectSessionErrorCode::Busy, "真实Core正在执行操作"))
    }
    fn revision(&self) -> ProjectRevision {
        self.core.lock().unwrap().revision()
    }
    fn command(&self, command: ProjectCommand) -> ProjectCommandResult {
        let mut core = self.core.lock().unwrap();
        let request = ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: core.revision(),
            principal: self.principal.clone(),
            label: "Host来源边界回归".into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        pollster::block_on(core.execute(&request))
    }
    fn deny_view(&self, asset: AssetId) {
        let mut core = self.core.lock().unwrap();
        let mut policy = core.state().catalog.policies.clone();
        policy
            .insert(PolicyRule::new(
                cell_id::SystemIdGenerator.generate(),
                SubjectSelector::Principal(self.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&core.state().catalog, asset).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        // Trusted authority setup, not a fabricated permission result. The same
        // Core validates/publishes the policy and advances its actual revision.
        pollster::block_on(core.replace_policies_from_trusted_host(policy)).unwrap();
    }
}
fn core_error(error: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("real Material Host authority", error.code, error.message)
}
impl ProjectSessionQueryPort for AuthorityPort {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        Ok(ProjectAccessMode::Writable)
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        self.explorer_queries.fetch_add(1, Ordering::SeqCst);
        let core = self.core()?;
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            core.state(),
            core.revision(),
            false,
        ))
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        Ok(self.core()?.state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.core()?.history_state())
    }
    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        if self.busy_identity.load(Ordering::SeqCst)
            || self.busy_authorization.load(Ordering::SeqCst)
        {
            return Err(fail(ProjectSessionErrorCode::Busy, "authority query busy"));
        }
        self.core()?
            .authorize_asset_views(&self.principal, project, assets, revision)
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        let query = self.cursor_queries.fetch_add(1, Ordering::SeqCst) + 1;
        if self.busy_cursor_query.load(Ordering::SeqCst) == query {
            return Err(fail(
                ProjectSessionErrorCode::Busy,
                "closing cursor query busy",
            ));
        }
        if self.busy_identity.load(Ordering::SeqCst) {
            return Err(fail(ProjectSessionErrorCode::Busy, "cursor query busy"));
        }
        if self.cursor_visible.load(Ordering::SeqCst) {
            Ok(Some(self.core()?.edit_cursor()))
        } else {
            Ok(None)
        }
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.author_reads.fetch_add(1, Ordering::SeqCst);
            if self.busy_author.load(Ordering::SeqCst) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read author document",
                    "another operation owns the resource session",
                ));
            }
            pollster::block_on(self.core()?.read_author_document(
                &self.principal,
                &request,
                &context,
            ))
        })
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        expected: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            pollster::block_on(self.core()?.saved_publication_snapshot(
                &self.principal,
                project,
                expected,
            ))
        })
    }
    fn read_saved_publication_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            pollster::block_on(self.core()?.read_saved_publication_blob(
                &self.principal,
                &request,
                &context,
            ))
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            pollster::block_on(
                self.core()?
                    .read_resource_blob(&self.principal, &request, &context),
            )
        })
    }
    fn query_assets(
        &self,
        request: ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, ProjectAssetPage> {
        Box::pin(async move {
            pollster::block_on(self.core()?.query_assets(&self.principal, &request))
                .map_err(core_error)
        })
    }
    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            pollster::block_on(self.core()?.read_asset_metadata(
                &self.principal,
                project,
                asset,
                revision,
            ))
            .map_err(core_error)
        })
    }
}
impl ProjectSessionAdapterPort for AuthorityPort {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.core()?
            .register_domain_adapter(adapter)
            .map_err(core_error)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.core()?.domain_adapter_count())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self.core()?.domain_adapter_names())
    }
}
impl ProjectSessionCommandPort for AuthorityPort {
    fn execute_command(
        &self,
        command: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move { Ok(self.command(command)) })
    }
}
impl ProjectSessionExternalPort for AuthorityPort {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async {
            Err(fail(
                ProjectSessionErrorCode::Unsupported,
                "此fixture不模拟external reload",
            ))
        })
    }
}

/// A fixture-only bounded Model reducer using the formal SemanticAction/Project
/// history path. All decoding/reference rules delegate to the real 3D adapter.
/// It is never installed in a production controller.
struct ModelNameFixtureAdapter;
impl ProjectDomainAdapter for ModelNameFixtureAdapter {
    fn domain(&self) -> SemanticName {
        "cell.resource3d".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        scene_editor::ThreeDResourceAdapter::new().supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        scene_editor::ThreeDResourceAdapter::new().create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        scene_editor::ThreeDResourceAdapter::new().validate_document(bytes)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        scene_editor::ThreeDResourceAdapter::new().referenced_assets(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        assert_eq!(request.expected_revision, Some(revision));
        assert_eq!(
            request.target,
            SemanticRef::document_path(
                "cell.resource3d".parse().unwrap(),
                asset.into_raw(),
                SemanticPath::new("model").unwrap()
            )
        );
        assert_eq!(request.operation.as_str(), "test.model_name_set");
        let mut document = AssetDocument::decode(bytes).unwrap();
        let AssetData::Model(model) = &mut document.data else {
            panic!("fixture action only accepts Model")
        };
        let before = model.nodes[0].name.clone();
        let after = "Confirmed but unsaved Model".to_owned();
        model.nodes[0].name = after.clone();
        let change = |before: String, after: String| SemanticDiff {
            changes: vec![SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: "test.node_name".parse().unwrap(),
                before: Some(SemanticValue::Text(before)),
                after: Some(SemanticValue::Text(after)),
            }],
        };
        Ok(ProjectDomainApplyResult {
            bytes: document.encode().unwrap(),
            diff: change(before.clone(), after.clone()),
            reverse_diff: change(after, before),
        })
    }
}

fn actual_authority_fixture(
    name: &str,
) -> (
    tempfile::TempDir,
    ProjectController,
    Arc<AuthorityPort>,
    AssetId,
    AssetId,
) {
    let (dir, mut original, material) = fixture(name);
    // This test deliberately closes the producer and reopens a published Core.
    // Material import is an accepted session edit until this explicit Save.
    let initial = original.save_project();
    let results = super::super::super::tests::drain_scene_tasks(&mut original, initial);
    assert!(
        results.iter().all(|result| result.error_code.is_none()),
        "{results:?}"
    );
    let model = original
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == AssetKind::Model)
        .unwrap()
        .id;
    let manifest = original.session.as_ref().unwrap().manifest().clone();
    // Close the producer's authority before opening its real published project.
    // There is no state clone, second active writer, mocked author or policy.
    drop(original);
    let root = dir.path().join(format!("{name}.cell"));
    let workspace = db::ProjectWorkspace::open(&root).unwrap();
    let lease = cell_project::ProjectWriteLease::acquire(
        workspace.layout(),
        workspace.manifest().project_id,
    )
    .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, &root)
        .build()
        .unwrap();
    let mut core = pollster::block_on(Core::open_with_domains(
        storage,
        ProjectAccessMode::Writable,
        cell_id::SystemIdGenerator,
        Default::default(),
        vec![
            Arc::new(scene_editor::ThreeDResourceAdapter::new()),
            Arc::new(ModelNameFixtureAdapter),
        ],
        Some(cell_project::ProjectReferenceWriterGuard::native(Arc::new(
            std::sync::Mutex::new(lease),
        ))),
    ))
    .unwrap();
    let principal = PrincipalContext::new(cell_id::SystemIdGenerator.generate());
    let mut policies = core.state().catalog.policies.clone();
    for capability in [
        "project.view",
        "asset.view",
        "project.checkpoint",
        "project.domain.edit",
        "project.domain.commit",
    ] {
        policies
            .insert(PolicyRule::new(
                cell_id::SystemIdGenerator.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&core.state().catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    pollster::block_on(core.replace_policies_from_trusted_host(policies)).unwrap();
    let port = Arc::new(AuthorityPort {
        core: Mutex::new(core),
        principal,
        manifest,
        busy_author: Default::default(),
        author_reads: Default::default(),
        cursor_visible: Default::default(),
        busy_identity: Default::default(),
        busy_authorization: Default::default(),
        explorer_queries: Default::default(),
        cursor_queries: Default::default(),
        busy_cursor_query: Default::default(),
    });
    let mut controller = ProjectController::new();
    controller.session = Some(port.clone());
    controller.document_revision = Some(port.revision());
    controller.active_document = Some((material, EditorKind::Material)); // View binding only.
    (dir, controller, port, material, model)
}

fn wait_rejected(controller: &mut ProjectController, material: AssetId) -> String {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        controller.request_material_author(Some(material));
        controller.request_author_material_preview(material);
        controller.poll_async();
        if let Some(error) = controller.author_material_preview_error(material) {
            return error.to_owned();
        }
        assert!(controller.author_material_preview_input(material).is_none());
        assert!(
            Instant::now() < deadline,
            "real authority rejection timeout"
        );
        std::thread::yield_now();
    }
}

#[test]
fn actual_semantic_model_edit_rejects_floating_saved_geometry_without_author_changes() {
    let (_dir, mut controller, port, material, model) = actual_authority_fixture("HostDirtyModel");
    controller.request_material_preview(material, Some(model));
    let old = wait_source(&mut controller, material);
    let saved = old.model.as_ref().unwrap().root;
    let author = pollster::block_on(port.read_author_document(
        ProjectAuthorDocumentRequest {
            project: port.manifest.project_id,
            asset: model,
            expected_project_revision: port.revision(),
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let result = port.command(ProjectCommand::ApplySemanticAction {
        asset: model,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: SemanticRef::document_path(
                "cell.resource3d".parse().unwrap(),
                model.into_raw(),
                SemanticPath::new("model").unwrap(),
            ),
            operation: "test.model_name_set".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(author.document.revision),
            dry_run: false,
        },
    });
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    let dirty = pollster::block_on(port.read_author_document(
        ProjectAuthorDocumentRequest {
            project: port.manifest.project_id,
            asset: model,
            expected_project_revision: port.revision(),
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert!(dirty.document.dirty);
    assert_eq!(dirty.saved_revision, Some(saved.revision));
    controller.document_revision = Some(port.revision());
    controller.invalidate_material_author_projection();
    let history = port.history_state().unwrap();
    let error = wait_rejected(&mut controller, material);
    assert!(
        error.contains("Unsupported") && error.contains("未保存"),
        "{error}"
    );
    assert!(controller.author_material_previews.input.is_none());
    assert_eq!(
        port.history_state().unwrap(),
        history,
        "rejection cannot edit/save Model"
    );
    assert_eq!(
        old.model.as_ref().unwrap().root,
        saved,
        "retained old input remains immutable"
    );
}

#[test]
fn actual_same_session_policy_revocation_rejects_warm_saved_model_without_fallback() {
    let (_dir, mut controller, port, material, model) = actual_authority_fixture("HostRevokeModel");
    controller.request_material_preview(material, Some(model));
    let old = wait_source(&mut controller, material);
    let session = controller.session.as_ref().unwrap().clone();
    let cache = controller.resource_cache.clone();
    let old_revision = port.revision();
    port.deny_view(model);
    assert_ne!(port.revision(), old_revision);
    assert!(std::ptr::addr_eq(
        session.as_ref(),
        controller.session.as_ref().unwrap().as_ref()
    ));
    assert!(Arc::ptr_eq(&cache, &controller.resource_cache));
    assert_eq!(
        port.authorize_asset_views(port.manifest.project_id, &[model], port.revision())
            .unwrap_err()
            .code(),
        ProjectSessionErrorCode::PermissionDenied
    );
    assert!(controller.author_material_preview_input(material).is_none());
    controller.document_revision = Some(port.revision());
    controller.invalidate_material_author_projection();
    let history = port.history_state().unwrap();
    let error = wait_rejected(&mut controller, material);
    assert!(error.contains("PermissionDenied"), "{error}");
    assert!(controller.author_material_previews.input.is_none());
    assert_eq!(port.history_state().unwrap(), history);
    assert!(
        matches!(old.source, MaterialPreviewSource::Author(_)),
        "cached pin/blob cannot authorize a denied source"
    );
}

#[test]
fn denial_before_material_read_key_surfaces_error_and_stops_preview_polling() {
    let (_dir, mut controller, port, material, _) = actual_authority_fixture("ColdDeniedMaterial");
    port.deny_view(material);
    controller.document_revision = Some(port.revision());
    controller.invalidate_material_author_projection();
    controller.request_material_author(Some(material));
    assert!(controller.material_definition_frame(material).is_none());
    assert!(controller.material_author_read_error(material).is_some());
    controller.request_author_material_preview(material);
    assert!(controller.author_material_preview_error(material).is_some());
    assert!(controller.author_material_preview_input(material).is_none());
    assert!(!controller.author_material_previews.is_pending());
    assert!(!controller.material_author_read_requested());
}

fn parameters_waiting_on_busy_full_read_with_cursor(
    name: &str,
    expose_cursor: bool,
) -> (
    tempfile::TempDir,
    ProjectController,
    Arc<AuthorityPort>,
    AssetId,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    let (dir, mut controller, port, material, _) = actual_authority_fixture(name);
    port.cursor_visible.store(expose_cursor, Ordering::SeqCst);
    let started = Instant::now();
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = wakes.clone();
    let gated = port.clone();
    controller
        .author_material_previews
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            // The first sealed Anchor is complete before the following full read
            // is admitted. Only immutable author reads become Busy; Core still owns
            // and verifies every permission, revision, byte and history operation.
            if observed.fetch_add(1, Ordering::SeqCst) == 0 {
                gated.busy_author.store(true, Ordering::SeqCst);
            }
        })));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        controller.request_material_author(Some(material));
        controller.request_author_material_preview(material);
        if expose_cursor {
            if let Some(Ok(ProjectTaskEvent::MaterialAuthorRead { key, result })) =
                controller.tasks.poll()
            {
                controller.finish_material_author_read(key, result);
            }
            controller.poll_author_material_preview();
        } else {
            controller.poll_async();
        }
        if controller
            .material_parameters_preview_input(material)
            .is_some()
            && controller.author_material_previews.read_in_flight()
        {
            break;
        }
        assert!(
            controller.author_material_preview_error(material).is_none(),
            "{:?}",
            controller.author_material_preview_error(material)
        );
        assert!(
            Instant::now() < deadline,
            "root-only source did not become ready"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    eprintln!("{name}: sealed parameters ready in {:?}", started.elapsed());
    (dir, controller, port, material, wakes)
}

fn parameters_waiting_on_busy_full_read(
    name: &str,
) -> (
    tempfile::TempDir,
    ProjectController,
    Arc<AuthorityPort>,
    AssetId,
    Arc<std::sync::atomic::AtomicUsize>,
) {
    parameters_waiting_on_busy_full_read_with_cursor(name, false)
}

// A worker can briefly hold the real Core query lock while entering its read.
// Display permission must withhold on that Busy, then recover without a new
// request or foreground task poll. Do not turn that required boundary into a
// racy immediate second getter unwrap in the fixture consumer.
fn wait_parameter_permission(
    controller: &ProjectController,
    material: AssetId,
) -> Arc<MaterialPreviewInput> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(input) = controller.material_parameters_preview_input(material) {
            return input;
        }
        assert!(
            Instant::now() < deadline,
            "fresh root authority did not recover"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn authorized_parameters_show_while_full_read_is_busy_and_waker_upgrades_without_foreground_polling()
 {
    let (_dir, mut controller, port, material, wakes) =
        parameters_waiting_on_busy_full_read("MaterialParameterFirst");
    let base = wait_parameter_permission(&controller, material);
    let MaterialPreviewSource::AuthorParameters(anchor) = &base.source else {
        panic!("must remain explicit root-only Author")
    };
    assert_eq!(anchor.key().asset, material);
    assert_eq!(anchor.key().project_revision, port.revision());
    assert!(controller.author_material_preview_input(material).is_none());
    assert!(
        !controller.needs_background_poll(),
        "read/backoff completion has an existing Host waker"
    );
    let reads = port.author_reads.load(Ordering::SeqCst);
    let notifications = wakes.load(Ordering::SeqCst);
    let waiting = Instant::now();
    std::thread::sleep(Duration::from_millis(180));
    let allowed = 2 + waiting.elapsed().as_millis() as usize / 16;
    eprintln!(
        "Busy author reads during {:?}: {} (minimum-backoff bound {allowed})",
        waiting.elapsed(),
        port.author_reads.load(Ordering::SeqCst) - reads
    );
    assert!(
        port.author_reads.load(Ordering::SeqCst) <= reads + allowed,
        "Busy waiting must respect the shared minimum backoff instead of spinning"
    );
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        notifications,
        "Busy must not wake paint frames"
    );
    assert!(Arc::ptr_eq(
        &base,
        &wait_parameter_permission(&controller, material)
    ));
    assert!(controller.author_material_preview_error(material).is_none());
    let history = port.history_state().unwrap();
    let released = Instant::now();
    port.busy_author.store(false, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(5);
    let full = loop {
        controller.poll_author_material_preview();
        if let Some(input) = controller.author_material_preview_input(material) {
            break input;
        }
        assert!(
            controller.author_material_preview_error(material).is_none(),
            "{:?}",
            controller.author_material_preview_error(material)
        );
        assert!(
            Instant::now() < deadline,
            "Busy release did not automatically recover"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    eprintln!(
        "material busy release -> complete Author: {:?}",
        released.elapsed()
    );
    assert!(matches!(full.source, MaterialPreviewSource::Author(_)));
    assert!(wakes.load(Ordering::SeqCst) > notifications);
    assert_eq!(port.history_state().unwrap(), history);
    assert!(!controller.needs_background_poll());
}

#[test]
fn busy_parameter_source_retires_on_actual_policy_change_and_cold_leave() {
    let (_dir, mut controller, port, material, _) =
        parameters_waiting_on_busy_full_read("MaterialBusyRetire");
    let old = wait_parameter_permission(&controller, material);
    port.deny_view(material);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none(),
        "old root proof cannot authorize a real policy change"
    );
    assert!(controller.author_material_preview_input(material).is_none());
    controller.active_document = None;
    controller.clear_material_preview();
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    port.busy_author.store(false, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(5);
    while controller.author_material_previews.read_in_flight() {
        controller.poll_author_material_preview();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    assert!(controller.author_material_previews.parameters.is_none());
    assert!(controller.author_material_previews.input.is_none());
    assert!(
        matches!(old.source, MaterialPreviewSource::AuthorParameters(_)),
        "retained DTO stays immutable but is no display permission"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn parameters_retire_on_real_author_cursor_change_without_published_revision_change() {
    let (_dir, mut controller, port, material, _) =
        parameters_waiting_on_busy_full_read_with_cursor("MaterialBusyCursor", true);
    let old = wait_parameter_permission(&controller, material);
    let published = port.revision();
    let cursor = port.author_cursor().unwrap().unwrap();
    let model = port
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|entry| entry.kind == AssetKind::Model)
        .unwrap()
        .id;
    {
        let mut core = port.core.lock().unwrap();
        let author = pollster::block_on(core.read_author_document(
            &port.principal,
            &ProjectAuthorDocumentRequest {
                project: port.manifest.project_id,
                asset: model,
                expected_project_revision: published,
                max_bytes: 8 * 1024 * 1024,
            },
            &OperationContext::default(),
        ))
        .unwrap();
        let request = ProjectSessionEditRequest {
            expected: cursor,
            command: ProjectCommandRequest {
                command_id: cell_id::SystemIdGenerator.generate(),
                expected_revision: published,
                principal: port.principal.clone(),
                label: "cursor retirement".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: model,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: SemanticRef::document_path(
                            "cell.resource3d".parse().unwrap(),
                            model.into_raw(),
                            SemanticPath::new("model").unwrap(),
                        ),
                        operation: "test.model_name_set".parse().unwrap(),
                        arguments: Default::default(),
                        expected_revision: Some(author.document.revision),
                        dry_run: false,
                    },
                },
            },
        };
        let plan = pollster::block_on(core.prepare_session_edit(&request)).unwrap();
        let applied = pollster::block_on(core.apply_prepared_session_edit(plan));
        assert_eq!(applied.status, ProjectSessionEditStatus::AcceptedInSession);
    }
    assert_eq!(port.revision(), published);
    assert_ne!(port.author_cursor().unwrap(), Some(cursor));
    port.busy_identity.store(true, Ordering::SeqCst);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none(),
        "Busy cursor query must not revive the previous sealed cursor"
    );
    port.busy_identity.store(false, Ordering::SeqCst);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    assert!(controller.author_material_preview_input(material).is_none());
    assert!(matches!(
        old.source,
        MaterialPreviewSource::AuthorParameters(_)
    ));
    let cancelled = Instant::now();
    controller.active_document = None;
    controller.clear_material_preview();
    port.busy_author.store(false, Ordering::SeqCst);
    while controller.author_material_previews.read_in_flight() {
        controller.poll_author_material_preview();
        assert!(cancelled.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!(
        "cursor-retired read cancellation/drain: {:?}",
        cancelled.elapsed()
    );
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    assert!(controller.author_material_preview_input(material).is_none());
}

#[test]
fn cold_return_after_cancelled_full_read_creates_a_fresh_root_owner() {
    let (_dir, mut controller, port, material, _) =
        parameters_waiting_on_busy_full_read("MaterialBusyColdReturn");
    let old = wait_parameter_permission(&controller, material);
    controller.active_document = None;
    controller.clear_material_preview();
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    controller.active_document = Some((material, EditorKind::Material));
    port.busy_author.store(false, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(5);
    let next = loop {
        controller.request_material_author(Some(material));
        controller.request_author_material_preview(material);
        controller.poll_async();
        if let Some(next) = controller.material_parameters_preview_input(material) {
            break next;
        }
        assert!(
            Instant::now() < deadline,
            "cold return did not recover after cancellation"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(
        !Arc::ptr_eq(&old, &next),
        "cancelled old owner cannot resurrect on same-asset return"
    );
    assert!(matches!(
        next.source,
        MaterialPreviewSource::AuthorParameters(_)
    ));
    controller.active_document = None;
    controller.clear_material_preview();
}

#[test]
fn busy_fresh_authority_query_never_reuses_an_old_parameter_permission() {
    let (_dir, mut controller, port, material, _) =
        parameters_waiting_on_busy_full_read("MaterialBusyFreshAuthority");
    // The worker may own Core briefly after the fixture's first proof. Wait for
    // a new real proof and keep its old view alive throughout the negative gates;
    // retaining that view must never authorize a later getter.
    let previous_permission = wait_parameter_permission(&controller, material);
    let queries = port.explorer_queries.load(Ordering::SeqCst);
    for _ in 0..8 {
        let _ = wait_parameter_permission(&controller, material);
    }
    assert_eq!(
        port.explorer_queries.load(Ordering::SeqCst),
        queries,
        "warm qualification must not rebuild the Explorer catalog"
    );
    let cursor_queries = port.cursor_queries.load(Ordering::SeqCst);
    port.busy_cursor_query
        .store(cursor_queries + 2, Ordering::SeqCst);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none(),
        "the cursor must close successfully after strict authorization"
    );
    port.busy_cursor_query.store(0, Ordering::SeqCst);
    port.busy_authorization.store(true, Ordering::SeqCst);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none(),
        "a successful first cursor cannot bypass a Busy permission check"
    );
    port.busy_authorization.store(false, Ordering::SeqCst);
    port.busy_identity.store(true, Ordering::SeqCst);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none(),
        "a running full read is no permission witness for an unrelated Busy query"
    );
    port.deny_view(material);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    port.busy_identity.store(false, Ordering::SeqCst);
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none(),
        "fresh authority must reject the changed published revision/policy"
    );
    assert!(matches!(
        &previous_permission.source,
        MaterialPreviewSource::AuthorParameters(_)
    ));
    controller.active_document = None;
    controller.clear_material_preview();
    port.busy_author.store(false, Ordering::SeqCst);
}

#[test]
fn terminal_complete_source_error_is_not_disguised_as_parameters_loading() {
    let (_dir, mut controller, port, material, _) =
        parameters_waiting_on_busy_full_read("MaterialParametersTerminalError");
    controller.author_material_previews.error = Some("unsupported complete Model source".into());
    assert!(
        controller
            .material_parameters_preview_input(material)
            .is_none()
    );
    assert!(
        controller
            .author_material_preview_error(material)
            .unwrap()
            .contains("unsupported")
    );
    controller.active_document = None;
    controller.clear_material_preview();
    port.busy_author.store(false, Ordering::SeqCst);
}

#[test]
fn full_source_qualification_recovery_notifies_ready_and_terminal_error_without_autosave() {
    let (_dir, mut controller, port, material, _) =
        actual_authority_fixture("MaterialReadyNotification");
    let original = wait_source(&mut controller, material);
    let history = port.history_state().unwrap();
    let reads = port.author_reads.load(Ordering::SeqCst);
    // Keep the real sealed source. Only its fresh authority query is withheld;
    // releasing the typed gate resumes actual Core validation, not fake Ready.
    port.busy_authorization.store(true, Ordering::SeqCst);
    assert!(controller.poll_author_material_preview().is_none());
    assert!(controller.author_material_previews.awaiting_validation);
    assert!(controller.author_material_preview_input(material).is_none());
    port.busy_authorization.store(false, Ordering::SeqCst);
    let ready = controller
        .poll_author_material_preview()
        .expect("fresh Ready must notify its consumer without another unrelated outcome");
    assert!(ready.error_code.is_none());
    let current = controller.author_material_preview_input(material).unwrap();
    assert!(Arc::ptr_eq(&original, &current));
    assert!(!controller.author_material_previews.awaiting_validation);
    assert!(
        controller.poll_author_material_preview().is_none(),
        "a stable Ready source cannot emit an outcome on every poll"
    );
    assert_eq!(port.author_reads.load(Ordering::SeqCst), reads);
    assert_eq!(port.history_state().unwrap(), history);
    port.busy_authorization.store(true, Ordering::SeqCst);
    assert!(controller.poll_author_material_preview().is_none());
    assert!(controller.author_material_previews.awaiting_validation);
    port.busy_authorization.store(false, Ordering::SeqCst);
    port.deny_view(material);
    assert!(
        controller.poll_author_material_preview().is_some(),
        "the same pending qualification must notify terminal rejection too"
    );
    assert!(controller.author_material_preview_input(material).is_none());
    assert!(controller.author_material_preview_error(material).is_some());
    assert!(controller.poll_author_material_preview().is_none());
}
