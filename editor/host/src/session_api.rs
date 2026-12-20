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

/// Read the selected native glTF/GLB source under the same limit as the GUI picker and
/// convert it into the shared document-project resource command.
#[cfg(not(target_arch = "wasm32"))]
pub async fn prepare_native_document_gltf_import(
    path: &std::path::Path,
    target: DocumentGltfImportTarget,
) -> Result<PreparedDocumentGltfImport, GltfImportError> {
    let mut source =
        crate::gltf_source::GltfSource::read_native(path).map_err(GltfImportError::InvalidInput)?;
    scene_editor::prepare_document_gltf_import(
        &source.bytes,
        &source.name,
        &mut source.dependencies,
        target,
        Default::default(),
    )
    .await
}

/// Backward-compatible alias for native document glTF/GLB import.
#[cfg(not(target_arch = "wasm32"))]
pub async fn prepare_native_document_glb_import(
    path: &std::path::Path,
    target: DocumentGltfImportTarget,
) -> Result<PreparedDocumentGltfImport, GltfImportError> {
    prepare_native_document_gltf_import(path, target).await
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
    if session.document_session().is_none()
        && let Err(error) = session.register_entrypoint_policy(main_entrypoint_policy())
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

/// Select the existing provider capability without materializing author bodies.
/// Only explicit Unsupported *and* absence of an author cursor select the
/// PublishedOnly branch. Busy, permission, recovery and unknown failures remain
/// errors on the original binding. Scheduling/retry belongs to the owning Host.

/// Exact-source publication gate used before retiring a retained Session root.
/// False/Unsupported/Busy/error never authorize discarding the binding or its
/// receipts. This is not a recovery scheduler, flush, close or automatic retry.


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
