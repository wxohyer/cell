//! Product publication assembly shared by GUI, connected and local CLI Hosts.
//! The original Session/Publish pipeline owns source reads, compilation and validation.
use cell_project::{ProjectDocumentSource, ProjectRevision, ProjectSessionPort};
use cell_storage::OperationContext;

pub use cell_editor_protocol::wire_types::PublicationProfile;

fn supports_function_release_profile(
    target: cell_blueprint_function::LibraryTarget,
    profile: &str,
) -> bool {
    use cell_blueprint_function::LibraryTarget;
    use cell_blueprint_function_wasm::section::{BUFFER_PROFILE, PROFILE, TYPED_PROFILE};
    match target {
        LibraryTarget::Native | LibraryTarget::Web => {
            matches!(
                profile,
                PROFILE
                    | BUFFER_PROFILE
                    | TYPED_PROFILE
                    | cell_blueprint_function::HOST_TASK_WASM_PROFILE
                    | cell_blueprint_function::node_v2::UNIFIED_NODE_V2_PROFILE
            )
        }
    }
}

/// The actual product's immutable builtin/function-profile contract. No execution approval.
pub fn publication_contracts() -> cell_publish::PublishContracts<'static> {
    cell_publish::PublishContracts {
        builtin_catalog: crate::builtin_function_libraries::catalog(),
        supports_function_profile: supports_function_release_profile,
        authorize_builtin: |catalog, call| {
            crate::builtin_function_libraries::authorize(catalog, call).map_err(|e| e.to_string())
        },
    }
}

/// Build and read back one real `.cellapp` from the original last-saved root.
/// Dirty author state is allowed but never published by this read-only operation.
/// Returned bytes stay in-process; an external delivery Host must retain source
/// evidence and revalidate it at final installation, never encode bytes in IPC.
pub async fn build_saved(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    profile: PublicationProfile,
    context: OperationContext,
) -> Result<cell_publish::build::RuntimePublication, String> {
    // The application title is saved metadata too. Bind this read to the same
    // caller PR and cursor used by the builder, never to the opening Manifest or
    // a current author settings view.
    let cursor = cell_project::retry_immutable_session_read(
        &context,
        "capture saved publication title source",
        || std::future::ready(session.author_cursor()),
    )
    .await
    .map_err(|error| error.to_string())?;
    let project = session.manifest().project_id;
    let title = if let Some(documents) = session.document_session() {
        let manifest = cell_project::retry_immutable_session_read(
            &context,
            "read saved publication title",
            || std::future::ready(documents.project_manifest(ProjectDocumentSource::Saved)),
        )
        .await
        .map_err(|error| error.to_string())?;
        if documents
            .current_revision()
            .map_err(|error| error.to_string())?
            != expected
            || manifest.project_id != project
        {
            return Err("saved publication title belongs to a different source".into());
        }
        manifest.name
    } else {
        let saved = cell_project::retry_immutable_session_read(
            &context,
            "read saved publication title",
            || session.saved_publication_snapshot(project, expected),
        )
        .await
        .map_err(|error| error.to_string())?;
        if saved.project_revision != expected || saved.catalog.project_id != project {
            return Err("saved publication title belongs to a different source".into());
        }
        // Retain only the title, not another complete Catalog beside the build.
        saved.catalog.project_name
    };
    let registry = cell_ui_eui::widget_registry().map_err(|e| e.to_string())?;
    let specs = blueprint::builtin_operation_specs();
    let publication = cell_publish::build::publish_saved_main(
        session,
        expected,
        cell_publish::build::PublishOptions {
            title,
            target_profile: profile.id().into(),
            target: profile.target(),
            host_specs: &specs,
            contracts: publication_contracts(),
            validate_ui: &|data| {
                cell_ui_eui::lowering::validate_public_slots(
                    &data.nodes,
                    &data.public_slots,
                    &registry,
                )
                .map_err(|error| error.to_string())?;
                cell_ui_eui::lowering::UiTree {
                    root: data.root,
                    nodes: &data.nodes,
                    title: "",
                    stylesheet: &data.stylesheet,
                }
                .validate(&registry, Default::default())
                .map_err(|error| error.to_string())
            },
            limits: Default::default(),
        },
        context,
    )
    .await?;
    if publication.source.author_cursor() != cursor {
        return Err("author source changed while binding the saved publication title".into());
    }
    Ok(publication)
}

/// Recheck the exact built source and its actual closure permissions. All Hosts
/// use this same typed guard; Busy retains the original bounded artifact.
pub fn verify_current(
    session: &dyn ProjectSessionPort,
    publication: &cell_publish::build::RuntimePublication,
) -> Result<(), cell_project::ProjectSessionPortError> {
    publication.source.verify_current(session)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectCommandStatus, ProjectCreateRequest,
        ProjectDocumentProjectHandle, ProjectEntryRef, ProjectLifecycleCommands, ProjectLocator,
        ProjectSessionErrorCode,
    };
    use cell_release::{ReleaseReader, ResourceKey, SliceSource};
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    use ui_editor::{UiProjectAdapter, widget_ref};

    async fn execute(
        documents: &ProjectDocumentProjectHandle,
        command: ProjectCommand,
        status: ProjectCommandStatus,
    ) {
        let result = documents
            .execute_project_command(
                documents.current_revision().unwrap(),
                SystemIdGenerator.generate(),
                command,
            )
            .await
            .unwrap();
        assert_eq!(result.status, status, "{result:?}");
        documents.flush_document_recovery().await.unwrap();
    }

    async fn edit_root_hint(
        documents: &ProjectDocumentProjectHandle,
        asset: db::AssetId,
        value: SemanticValue,
    ) {
        let document = documents.open_document(asset).await.unwrap();
        let result = documents
            .execute_document_command(
                document.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: SemanticActionRequest {
                        request_id: SystemIdGenerator.generate(),
                        target: widget_ref(asset, UiProjectAdapter::initial_root(asset)),
                        operation: "ui.property_set".parse().unwrap(),
                        arguments: [
                            (
                                "ui.property_name".parse().unwrap(),
                                SemanticValue::Text("attribute.render-surface".into()),
                            ),
                            ("ui.property_value".parse().unwrap(), value),
                        ]
                        .into(),
                        expected_revision: Some(document.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(
            result.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        documents.flush_document_recovery().await.unwrap();
    }

    #[test]
    fn document_project_publication_uses_saved_render_hint_and_rechecks_source() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("Surface.cell");
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            crate::session_api::configure_product_provider(&provider).unwrap();
            let documents = ProjectLifecycleCommands::trusted_local(&provider)
                .create_empty_document_project(ProjectCreateRequest {
                    name: "Saved surface".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                })
                .await
                .unwrap();
            execute(
                &documents,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project {
                        id: documents.manifest().project_id,
                    },
                    name: "Main.eui".into(),
                    kind: db::AssetKind::Custom("ui".into()),
                },
                ProjectCommandStatus::AcceptedInSession,
            )
            .await;
            let asset = documents
                .list_project_documents(ProjectDocumentSource::Author, None, 1)
                .await
                .unwrap()
                .assets[0]
                .id;
            execute(
                &documents,
                ProjectCommand::SetEntrypoint {
                    role: "main".into(),
                    asset: Some(asset),
                },
                ProjectCommandStatus::AcceptedInSession,
            )
            .await;
            edit_root_hint(&documents, asset, SemanticValue::Text("cached".into())).await;
            execute(
                &documents,
                ProjectCommand::SaveAll,
                ProjectCommandStatus::Applied,
            )
            .await;
            edit_root_hint(&documents, asset, SemanticValue::Null).await;
            execute(
                &documents,
                ProjectCommand::SetEntrypoint {
                    role: "main".into(),
                    asset: None,
                },
                ProjectCommandStatus::AcceptedInSession,
            )
            .await;
            let state = documents.state().unwrap();
            assert!(state.dirty);
            let expected = documents.current_revision().unwrap();
            let port = crate::session_api::mount_document_session_port(
                documents.clone(),
                Some(path),
                ProjectDocumentSource::Saved,
            )
            .await
            .unwrap();
            let context = OperationContext::default();
            let frozen = cell_publish::input::resolve_main(
                port.as_ref(),
                expected,
                cell_publish::input::RunReadPolicy::SavedPublished,
                Default::default(),
                context.clone(),
            )
            .await
            .unwrap();
            let content = frozen
                .read_payload(port.as_ref(), frozen.root, "content", context.clone())
                .await
                .unwrap();
            assert_eq!(content, *frozen.assets[&frozen.root].bytes);
            let publication = build_saved(
                port.as_ref(),
                expected,
                PublicationProfile::NativeRaster,
                context.clone(),
            )
            .await
            .unwrap();
            publication
                .source
                .verify_saved_head(port.as_ref(), &context)
                .await
                .unwrap();
            assert_eq!(documents.state().unwrap(), state);
            let reader = ReleaseReader::open(
                SliceSource(&publication.cellapp),
                0,
                publication.cellapp.len() as u64,
                Default::default(),
                &context,
            )
            .unwrap();
            let manifest = &reader.index().manifest;
            assert_eq!(manifest.application.title, "Saved surface");
            let entry = manifest
                .resources
                .iter()
                .find(|record| record.key == manifest.application.entry_resource)
                .unwrap();
            let chunk = reader
                .read_chunk(&entry.runtime_descriptor_chunk, &context)
                .unwrap();
            let ui =
                cell_ui::runtime_codec::decode_runtime::<ResourceKey>(&chunk, Default::default())
                    .unwrap();
            assert_eq!(ui.nodes[&ui.root].attributes["render-surface"], "cached");
            edit_root_hint(&documents, asset, SemanticValue::Text("direct".into())).await;
            assert_eq!(
                publication
                    .source
                    .verify_current(port.as_ref())
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::RevisionConflict,
            );
        });
    }
}
