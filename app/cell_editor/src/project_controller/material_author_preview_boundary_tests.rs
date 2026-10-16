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
        self.core()?
            .authorize_asset_views(&self.principal, project, assets, revision)
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            pollster::block_on(self.core()?.read_author_document(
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
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            dir.path().join(format!("{name}.cell")),
        )
        .build()
        .unwrap();
    let mut core = pollster::block_on(Core::open_with_system_ids(
        storage,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    core.register_domain_adapter(Arc::new(ModelNameFixtureAdapter))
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
