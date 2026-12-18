//! Trusted product assembly for an already opened Provider/Session binding.
//!
//! GUI and CLI composition roots share these registrations and capability rules.
//! These Rust helpers neither open a project nor expose a Session to an external
//! caller. The Provider/Session retains its Principal, permission, lease, author
//! state and recovery authority. A Host must retain that original binding and
//! outstanding receipts when a probe fails; it must not reopen or replay writes.
use cell_project::{
    ProjectAccessMode, ProjectDomainAdapter, ProjectEntrypointPolicy, ProjectSessionErrorCode,
    ProjectSessionPort, ProjectSessionPortError,
};
use db::AssetKind;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
pub use scene_editor::{DocumentGltfImportTarget, GltfImportError, PreparedDocumentGltfImport};

pub async fn mount_document_session_port(
    session: cell_project::ProjectDocumentProjectHandle,
    path: Option<std::path::PathBuf>,
    source: cell_project::ProjectDocumentSource,
) -> Result<cell_project::ProjectSessionHandle, ProjectSessionPortError> {
    crate::document_port::mount_headless_document_port(session, path, source).await
}

pub fn mount_selected_document_session_port(
    session: cell_project::ProjectDocumentProjectHandle,
    snapshot: Option<&cell_project::ProjectDocumentSnapshot>,
    path: Option<std::path::PathBuf>,
) -> Result<cell_project::ProjectSessionHandle, ProjectSessionPortError> {
    crate::document_port::mount_selected_document_port(session, snapshot, path)
}

/// Read the selected native source under the same limit as the GUI picker and
/// convert it into the shared document-project resource command.
#[cfg(not(target_arch = "wasm32"))]
pub async fn prepare_native_document_glb_import(
    path: &std::path::Path,
    target: DocumentGltfImportTarget,
) -> Result<PreparedDocumentGltfImport, GltfImportError> {
    let source =
        crate::gltf_source::GltfSource::read_native(path).map_err(GltfImportError::InvalidInput)?;
    scene_editor::prepare_document_glb_import(
        &source.bytes,
        &source.name,
        target,
        Default::default(),
    )
    .await
}

pub struct DocumentResourceCommandError {
    pub error: ProjectSessionPortError,
    pub ticket: Option<Box<cell_project::ProjectDocumentCommandTicket>>,
}

/// A host-side size diagnostic before a ticket is created. The authoritative
/// document command still validates the resource identities, contents and limits.
fn preflight_document_resource_sizes<'a>(
    sizes: impl IntoIterator<Item = (&'a str, usize, impl IntoIterator<Item = usize>)>,
) -> Result<(), ProjectSessionPortError> {
    const RESOURCE: usize = cell_project::PROJECT_DOCUMENT_RESOURCE_MAX_BYTES;
    const BATCH: usize = cell_project::PROJECT_DOCUMENT_IMPORT_MAX_BYTES;
    let error = |message: String| {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::BudgetExceeded,
            "import document resources",
            message,
        )
    };
    let mut total = 0usize;
    for (name, body, attachments) in sizes {
        let bytes = attachments.into_iter().try_fold(body, usize::checked_add);
        let bytes = bytes.filter(|&bytes| bytes <= RESOURCE).ok_or_else(|| {
            error(format!(
                "资源“{name}”的正文与附件合计超过 {} MiB",
                RESOURCE >> 20
            ))
        })?;
        total = total
            .checked_add(bytes)
            .filter(|&bytes| bytes <= BATCH)
            .ok_or_else(|| {
                error(format!(
                    "资源批次的正文与附件合计超过 {} MiB，请分批导入",
                    BATCH >> 20
                ))
            })?;
    }
    Ok(())
}

/// Execute the original command once. If the call loses the receipt, look up
/// that same ticket and preserve it for the caller when the outcome is unknown.
pub async fn execute_document_resource_command(
    session: &dyn cell_project::ProjectDocumentSessionPort,
    revision: cell_project::ProjectRevision,
    id: cell_project::ProjectCommandId,
    command: cell_project::ProjectCommand,
) -> Result<
    (
        cell_project::ProjectCommandResult,
        cell_project::ProjectDocumentCommandTicket,
    ),
    DocumentResourceCommandError,
> {
    if let cell_project::ProjectCommand::ImportDocumentResources { resources } = &command {
        preflight_document_resource_sizes(resources.iter().map(|resource| {
            (
                resource.asset.display_name.as_str(),
                resource.asset.bytes.len(),
                resource.blobs.iter().map(|blob| blob.bytes.len()),
            )
        }))
        .map_err(|error| DocumentResourceCommandError {
            error,
            ticket: None,
        })?;
    }
    let ticket = session
        .project_command_result_ticket(revision, id, &command)
        .map_err(|error| DocumentResourceCommandError {
            error,
            ticket: None,
        })?;
    let result = session.execute_project_command(revision, id, command).await;
    let result = resolve_document_result(session, &ticket, result).await?;
    Ok((result, ticket))
}

pub(crate) async fn resolve_document_result(
    session: &dyn cell_project::ProjectDocumentSessionPort,
    ticket: &cell_project::ProjectDocumentCommandTicket,
    result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
) -> Result<cell_project::ProjectCommandResult, DocumentResourceCommandError> {
    use cell_project::ProjectDocumentCommandOutcome;
    match result {
        Ok(result) => Ok(result),
        Err(error) => {
            let mut outcome = session.query_command_result(ticket.clone()).await;
            if matches!(outcome, Ok(ProjectDocumentCommandOutcome::AwaitingRecovery))
                && session.flush_document_recovery().await.is_ok()
            {
                outcome = session.query_command_result(ticket.clone()).await;
            }
            match outcome {
                Ok(ProjectDocumentCommandOutcome::Synced { result }) => Ok(result),
                Ok(ProjectDocumentCommandOutcome::NotCommitted) => {
                    return Err(DocumentResourceCommandError {
                        error,
                        ticket: None,
                    });
                }
                _ => {
                    return Err(DocumentResourceCommandError {
                        error,
                        ticket: Some(Box::new(ticket.clone())),
                    });
                }
            }
        }
    }
}

/// Product policy for the `main` entrypoint, shared with the GUI selection gate.
pub fn main_entrypoint_policy() -> ProjectEntrypointPolicy {
    ProjectEntrypointPolicy {
        role: "main".into(),
        allowed_kinds: vec![
            AssetKind::Blueprint,
            AssetKind::Scene,
            AssetKind::Custom("ui".into()),
        ],
    }
}

struct ProductDomainAssembly {
    adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
}

/// The single formal product domain assembly. Session configuration and closed
/// migration validation consume the same complete Adapter list, including codecs
/// without a working-state schema. Only explicitly supported raw sources may
/// preserve bytes without a matching document Adapter.
fn product_domains() -> ProductDomainAssembly {
    ProductDomainAssembly {
        adapters: vec![
            Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
            Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            Arc::new(blueprint_editor::FunctionPackageProjectAdapter),
            Arc::new(ui_editor::UiProjectAdapter::new()),
            Arc::new(scene_editor::SceneProjectAdapter::new()),
            Arc::new(scene_editor::PrefabProjectAdapter::new()),
            Arc::new(scene_editor::ThreeDResourceAdapter::new()),
            Arc::new(scene_editor::ImportRecordAdapter::new()),
            Arc::new(scene_editor::RenderRecipeProjectAdapter::new()),
            Arc::new(scene_editor::EffectAdapter::new()),
        ],
    }
}

/// Explicitly selected trusted pair; registration never changes empty Create.
pub const BLUEPRINT_SCALAR_PAIR_PROFILE: &str = "cell.blueprint.scalar-pair.v1";

pub fn blueprint_scalar_pair_template()
-> Result<Arc<dyn cell_project::ProjectCreationTemplate>, cell_project::ProjectStoreError> {
    let factory = blueprint_editor::BlueprintCreationTemplate::new(
        BLUEPRINT_SCALAR_PAIR_PROFILE,
        vec![
            cell_project::ProjectTemplateAsset {
                kind: AssetKind::Blueprint,
                path: db::AssetPath::new("Blueprints/A.bp").expect("static asset path"),
                display_name: "A".into(),
            },
            cell_project::ProjectTemplateAsset {
                kind: AssetKind::Blueprint,
                path: db::AssetPath::new("Blueprints/B.bp").expect("static asset path"),
                display_name: "B".into(),
            },
        ],
    )
    .map_err(|error| {
        cell_project::ProjectStoreError::provider_with_code(
            cell_project::ProjectStoreErrorCode::InvalidRequest,
            "assemble trusted Blueprint creation template",
            error,
        )
    })?;
    Ok(Arc::new(factory))
}

/// Configure actual implementations BEFORE Provider create/open. Live Sessions
/// keep the original Adapter Arcs chosen by that guarded lifecycle operation.
pub fn configure_product_provider(
    provider: &dyn cell_project::ProjectStoreProvider,
) -> Result<(), cell_project::ProjectStoreError> {
    provider.register_domain_adapters(product_domains().adapters)?;
    if provider.capabilities().create {
        provider.register_creation_template(blueprint_scalar_pair_template()?)?;
    }
    Ok(())
}

/// Install the editor product's one domain/policy table without a Browser or Tab.
/// Existing domain implementations are retained; new-format source bindings
/// must not be rewritten by post-open UI/CLI assembly.
/// Unsupported registration is tolerated only for an explicitly read-only
/// provider, whose domain capability remains owned by that provider.
pub fn configure_product_session(
    session: &dyn ProjectSessionPort,
) -> Result<(), ProjectSessionPortError> {
    if let Err(error) = session.register_entrypoint_policy(main_entrypoint_policy())
        && !(error.code() == ProjectSessionErrorCode::Unsupported
            && session
                .access_mode()
                .is_ok_and(|mode| mode == ProjectAccessMode::ReadOnly))
    {
        return Err(error);
    }
    let registered = match session.registered_domain_names() {
        Ok(names) => names,
        Err(error)
            if error.code() == ProjectSessionErrorCode::Unsupported
                && session.access_mode()? == ProjectAccessMode::ReadOnly =>
        {
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    for adapter in product_domains().adapters {
        if registered
            .iter()
            .any(|name| name == adapter.domain().as_str())
        {
            continue;
        } else {
            session.register_domain_adapter(adapter)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProjectAuthoringMode {
    Session,
    Document,
    #[default]
    PublishedOnly,
    ReadOnly,
}

/// Capability observation, never a write grant or proof of saved/recovery state.
#[cfg(feature = "memory-authoring-test")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthoringCapability {
    pub mode: ProjectAuthoringMode,
    pub cursor: Option<cell_project::ProjectEditCursor>,
}

/// Select the existing provider capability without materializing author bodies.
/// Only explicit Unsupported *and* absence of an author cursor select the
/// PublishedOnly branch. Busy, permission, recovery and unknown failures remain
/// errors on the original binding. Scheduling/retry belongs to the owning Host.
#[cfg(feature = "memory-authoring-test")]
pub fn inspect_authoring_capability(
    session: &dyn ProjectSessionPort,
) -> Result<AuthoringCapability, ProjectSessionPortError> {
    if session.access_mode()? != ProjectAccessMode::Writable {
        return Ok(AuthoringCapability {
            mode: ProjectAuthoringMode::ReadOnly,
            cursor: None,
        });
    }
    if session.document_session().is_some() {
        return Ok(AuthoringCapability {
            mode: ProjectAuthoringMode::Document,
            cursor: session.author_cursor()?,
        });
    }
    let (mode, cursor) = match session.edit_cursor() {
        Ok(cursor) => {
            if session
                .author_cursor()?
                .is_some_and(|author| author != cursor)
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "activate authoring",
                    "provider author and edit cursors disagree",
                ));
            }
            (ProjectAuthoringMode::Session, Some(cursor))
        }
        Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {
            if session.author_cursor()?.is_some() {
                return Err(error);
            }
            (ProjectAuthoringMode::PublishedOnly, None)
        }
        Err(error) => return Err(error),
    };
    Ok(AuthoringCapability { mode, cursor })
}

/// Exact-source publication gate used before retiring a retained Session root.
/// False/Unsupported/Busy/error never authorize discarding the binding or its
/// receipts. This is not a recovery scheduler, flush, close or automatic retry.
#[cfg(feature = "memory-authoring-test")]
pub fn check_session_fully_published(
    session: &dyn ProjectSessionPort,
    project: db::ProjectId,
) -> Result<bool, ProjectSessionPortError> {
    if session.manifest().project_id != project {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::InvalidTarget,
            "session publication state",
            "retained Session belongs to another project",
        ));
    }
    let cursor = session.edit_cursor()?;
    session.session_is_fully_published(project, cursor)
}

#[cfg(all(test, feature = "memory-authoring-test"))]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{
        ProjectCommand, ProjectCommandResult, ProjectEditCursor, ProjectExplorerSnapshot,
        ProjectHistoryState, ProjectSessionAdapterPort, ProjectSessionCommandPort,
        ProjectSessionExternalPort, ProjectSessionFuture, ProjectSessionQueryPort,
    };
    use std::sync::Mutex;

    /// A capability/registration port only: any body, browser or write access
    /// fails the test. This deliberately constructs no Widget/Controller.
    struct CapabilityPort {
        manifest: db::ProjectManifest,
        access: Result<ProjectAccessMode, ProjectSessionPortError>,
        edit: Result<ProjectEditCursor, ProjectSessionPortError>,
        author: Result<Option<ProjectEditCursor>, ProjectSessionPortError>,
        published: Result<bool, ProjectSessionPortError>,
        registration_error: Option<ProjectSessionErrorCode>,
        names: Mutex<Vec<String>>,
        configured: Mutex<Vec<String>>,
        policies: Mutex<Vec<ProjectEntrypointPolicy>>,
        publication_requests: Mutex<Vec<(db::ProjectId, ProjectEditCursor)>>,
    }

    fn error(code: ProjectSessionErrorCode) -> ProjectSessionPortError {
        ProjectSessionPortError::new(code, "capability test", "injected provider gate")
    }

    impl CapabilityPort {
        fn session() -> Self {
            let cursor = ProjectEditCursor {
                session: cell_id::SystemIdGenerator.generate(),
                seq: 7,
            };
            Self {
                manifest: db::ProjectManifest::new(cell_id::SystemIdGenerator.generate(), "D1"),
                access: Ok(ProjectAccessMode::Writable),
                edit: Ok(cursor),
                author: Ok(Some(cursor)),
                published: Ok(false),
                registration_error: None,
                names: Mutex::new(Vec::new()),
                configured: Mutex::new(Vec::new()),
                policies: Mutex::new(Vec::new()),
                publication_requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl ProjectSessionQueryPort for CapabilityPort {
        fn manifest(&self) -> &db::ProjectManifest {
            &self.manifest
        }
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
            self.access.clone()
        }
        fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
            self.edit.clone()
        }
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
            self.author.clone()
        }
        fn session_is_fully_published(
            &self,
            project: db::ProjectId,
            cursor: ProjectEditCursor,
        ) -> Result<bool, ProjectSessionPortError> {
            self.publication_requests
                .lock()
                .unwrap()
                .push((project, cursor));
            self.published.clone()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            panic!("product assembly must not construct a Browser projection")
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            panic!("product assembly must not touch history")
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            panic!("product assembly must not read author state")
        }
    }
    impl ProjectSessionAdapterPort for CapabilityPort {
        fn register_entrypoint_policy(
            &self,
            policy: ProjectEntrypointPolicy,
        ) -> Result<(), ProjectSessionPortError> {
            if let Some(code) = self.registration_error {
                return Err(error(code));
            }
            self.policies.lock().unwrap().push(policy);
            Ok(())
        }
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.names
                .lock()
                .unwrap()
                .push(adapter.domain().to_string());
            Ok(())
        }
        fn configure_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.configured
                .lock()
                .unwrap()
                .push(adapter.domain().to_string());
            Ok(())
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            Ok(self.names.lock().unwrap().len())
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            if let Some(code) = self.registration_error {
                return Err(error(code));
            }
            Ok(self.names.lock().unwrap().clone())
        }
    }
    impl ProjectSessionCommandPort for CapabilityPort {
        fn execute_command<'a>(
            &'a self,
            _: ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
            panic!("product assembly must not execute author commands")
        }
    }
    impl ProjectSessionExternalPort for CapabilityPort {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            panic!("product assembly must not reload or replace the original Session")
        }
    }

    #[test]
    fn headless_product_assembly_uses_all_ten_adapters_and_preserves_existing_binding() {
        let port = CapabilityPort::session();
        configure_product_session(&port).unwrap();
        let names = port.names.lock().unwrap().clone();
        assert_eq!(names.len(), 10);
        assert_eq!(
            names
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            10
        );
        assert_eq!(
            names,
            [
                "cell.blueprint",
                "cell.blueprint_library",
                "cell.blueprint_function_package",
                "cell.ui",
                "cell.scene",
                "cell.prefab",
                "cell.resource3d",
                "cell.import_record",
                "cell.render_recipe",
                "cell.effect",
            ]
            .map(String::from)
        );
        let policies = port.policies.lock().unwrap();
        assert_eq!(policies.len(), 1);
        assert_eq!(policies[0].role, "main");
        assert_eq!(
            policies[0].allowed_kinds,
            vec![
                AssetKind::Blueprint,
                AssetKind::Scene,
                AssetKind::Custom("ui".into()),
            ]
        );
        drop(policies);
        configure_product_session(&port).unwrap();
        assert_eq!(*port.names.lock().unwrap(), names);
        assert!(port.configured.lock().unwrap().is_empty());
    }

    #[test]
    fn unsupported_registration_is_allowed_only_for_explicit_readonly_provider() {
        let mut port = CapabilityPort::session();
        port.registration_error = Some(ProjectSessionErrorCode::Unsupported);
        assert_eq!(
            configure_product_session(&port).unwrap_err().code(),
            ProjectSessionErrorCode::Unsupported
        );
        port.access = Ok(ProjectAccessMode::ReadOnly);
        configure_product_session(&port).unwrap();
        assert!(port.names.lock().unwrap().is_empty());
        port.registration_error = Some(ProjectSessionErrorCode::Busy);
        assert_eq!(
            configure_product_session(&port).unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );
    }

    #[test]
    fn capability_modes_preserve_original_provider_gate_and_require_explicit_fallback() {
        let mut port = CapabilityPort::session();
        let cursor = port.edit.clone().unwrap();
        assert_eq!(
            inspect_authoring_capability(&port).unwrap(),
            AuthoringCapability {
                mode: ProjectAuthoringMode::Session,
                cursor: Some(cursor)
            }
        );
        port.access = Ok(ProjectAccessMode::ReadOnly);
        port.edit = Err(error(ProjectSessionErrorCode::Busy));
        assert_eq!(
            inspect_authoring_capability(&port).unwrap().mode,
            ProjectAuthoringMode::ReadOnly
        );
        port.access = Ok(ProjectAccessMode::Writable);
        for code in [
            ProjectSessionErrorCode::Busy,
            ProjectSessionErrorCode::RecoveryRequired,
            ProjectSessionErrorCode::PermissionDenied,
            ProjectSessionErrorCode::Transport,
            ProjectSessionErrorCode::Internal,
        ] {
            port.edit = Err(error(code));
            assert_eq!(
                inspect_authoring_capability(&port).unwrap_err().code(),
                code
            );
        }
        port.edit = Err(error(ProjectSessionErrorCode::Unsupported));
        assert_eq!(
            inspect_authoring_capability(&port).unwrap_err().code(),
            ProjectSessionErrorCode::Unsupported
        );
        port.author = Ok(None);
        assert_eq!(
            inspect_authoring_capability(&port).unwrap(),
            AuthoringCapability {
                mode: ProjectAuthoringMode::PublishedOnly,
                cursor: None
            }
        );
        port.author = Err(error(ProjectSessionErrorCode::Busy));
        assert_eq!(
            inspect_authoring_capability(&port).unwrap_err().code(),
            ProjectSessionErrorCode::Busy
        );
        port.edit = Ok(cursor);
        port.author = Ok(Some(ProjectEditCursor {
            seq: cursor.seq + 1,
            ..cursor
        }));
        assert_eq!(
            inspect_authoring_capability(&port).unwrap_err().code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        port.author = Ok(Some(cursor));
        assert_eq!(
            inspect_authoring_capability(&port).unwrap().mode,
            ProjectAuthoringMode::Session
        );
    }

    #[test]
    fn retirement_gate_requires_exact_project_cursor_and_definite_publication() {
        let mut port = CapabilityPort::session();
        let project = port.manifest.project_id;
        assert!(!check_session_fully_published(&port, project).unwrap());
        assert_eq!(
            port.publication_requests.lock().unwrap()[0],
            (project, port.edit.clone().unwrap())
        );
        port.published = Err(error(ProjectSessionErrorCode::Busy));
        assert_eq!(
            check_session_fully_published(&port, project)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::Busy
        );
        port.published = Err(error(ProjectSessionErrorCode::Unsupported));
        assert_eq!(
            check_session_fully_published(&port, project)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::Unsupported
        );
        let other = cell_id::SystemIdGenerator.generate();
        assert_eq!(
            check_session_fully_published(&port, other)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        port.published = Ok(true);
        assert!(check_session_fully_published(&port, project).unwrap());
    }
}

#[cfg(test)]
mod document_import_budget_tests {
    use super::*;

    #[test]
    fn document_budget_counts_attachments_per_resource_and_across_batch() {
        let limit = cell_project::PROJECT_DOCUMENT_RESOURCE_MAX_BYTES;
        let batch = cell_project::PROJECT_DOCUMENT_IMPORT_MAX_BYTES;
        assert!(preflight_document_resource_sizes([("模型", limit - 2, [1, 1])]).is_ok());
        let oversized =
            preflight_document_resource_sizes([("模型", limit - 1, [1, 1])]).unwrap_err();
        assert_eq!(oversized.code(), ProjectSessionErrorCode::BudgetExceeded);
        assert!(oversized.to_string().contains("模型"));
        assert!(oversized.to_string().contains("48 MiB"));
        assert!(
            preflight_document_resource_sizes([
                ("模型", limit - 1, [1]),
                ("纹理", limit - 1, [1]),
                ("音频", batch - limit * 2 - 1, [1]),
            ])
            .is_ok()
        );
        assert!(
            preflight_document_resource_sizes([
                ("模型", limit - 1, [1]),
                ("纹理", limit - 1, [1]),
                ("音频", batch - limit * 2, [1]),
            ])
            .unwrap_err()
            .to_string()
            .contains("128 MiB")
        );
        assert!(preflight_document_resource_sizes([("模型", usize::MAX, [1])]).is_err());
    }
}
