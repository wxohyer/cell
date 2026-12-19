//! Browser fixture created through the same commands and reader as the Workbench.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectCommandResult, ProjectDocumentProjectHandle, ProjectDocumentSessionPort,
    ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use scene_editor::{DocumentGltfImportTarget, created_scene_entity, prepare_document_glb_import};

pub(super) async fn create_demo(
    provider: &dyn ProjectStoreProvider,
    request: ProjectCreateRequest,
) -> Result<ProjectDocumentProjectHandle, ProjectTaskFailure> {
    let source = cell_project::ProjectLifecycleCommands::trusted_local(provider)
        .create_empty_document_project(request)
        .await
        .map_err(ProjectTaskFailure::Store)?;
    let documents = source.as_ref();
    let project = documents.manifest().project_id;
    let created = project_command(
        documents,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "Main.scene".into(),
            kind: AssetKind::Scene,
        },
    )
    .await?;
    let scene = created
        .diff
        .changes
        .iter()
        .find_map(|change| match change {
            cell_project::ProjectChange::EntryCreated { entry } => match entry.key {
                ProjectEntryRef::Asset { id } => Some(id),
                _ => None,
            },
            _ => None,
        })
        .ok_or_else(|| ProjectTaskFailure::Internal("Demo Scene was not created".into()))?;

    let command = SystemIdGenerator.generate();
    let imported = prepare_document_glb_import(
        crate::scene_demo::CUBE_GLB,
        "two-material-cube.glb",
        DocumentGltfImportTarget {
            project,
            command,
            directory: None,
        },
        OperationContext::default(),
    )
    .await
    .map_err(|error| ProjectTaskFailure::Internal(error.to_string()))?;
    let (result, _) = crate::session_api::execute_document_resource_command(
        documents,
        documents
            .current_revision()
            .map_err(ProjectTaskFailure::Session)?,
        command,
        imported.command,
    )
    .await
    .map_err(|failure| match failure.ticket {
        Some(ticket) => {
            ProjectTaskFailure::Internal(format!("{}；原命令票据 {ticket:?}", failure.error))
        }
        None => ProjectTaskFailure::Session(failure.error),
    })?;
    observe(documents, &result).await?;

    let opened = documents
        .open_document(scene)
        .await
        .map_err(ProjectTaskFailure::Session)?;
    let port = document_project::SelectedDocumentPort::mount(
        source.clone(),
        Some(&opened),
        None,
        Instant::now(),
    )
    .map_err(ProjectTaskFailure::Session)?;
    let mut ids = SystemIdGenerator;
    let mut instances = Vec::with_capacity(2);
    for (name, x) in crate::scene_demo::CUBE_INSTANCES {
        // The included cube is static. Its verified raw Prefab needs no
        // animation discovery before the Scene command authorizes its reference.
        let baseline = documents
            .current_open_document(scene)
            .map_err(ProjectTaskFailure::Session)?
            .baseline;
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: scene_editor::scene_root_ref(scene),
            operation: "scene.prefab_instantiate".parse().expect("Scene operation"),
            arguments: BTreeMap::from([
                (
                    "scene.prefab".parse().expect("Prefab argument"),
                    SemanticValue::Text(imported.prefab.to_string()),
                ),
                (
                    "scene.name".parse().expect("Name argument"),
                    SemanticValue::Text(name.into()),
                ),
            ]),
            expected_revision: Some(baseline.document_revision()),
            dry_run: false,
        };
        let result = documents
            .execute_document_command(
                baseline,
                ProjectCommand::ApplySemanticAction {
                    asset: scene,
                    request,
                },
            )
            .await
            .map_err(ProjectTaskFailure::Session)?
            .result;
        observe(documents, &result).await?;
        let entity = created_scene_entity(&result, scene).ok_or_else(|| {
            ProjectTaskFailure::Internal("Demo import did not create one instance".into())
        })?;
        let result = crate::scene_demo::edit(
            &port,
            scene,
            SceneEditRequest::SetTranslation {
                entity,
                translation: [x, 0., 0.],
            },
            &mut ids,
        )
        .await
        .map_err(ProjectTaskFailure::Internal)?;
        observe(documents, &result).await?;
        instances.push((entity, x));
    }
    project_command(
        documents,
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(scene),
        },
    )
    .await?;
    let saved = project_command(documents, ProjectCommand::SaveAll).await?;
    let context = OperationContext::default();
    let input = crate::run_input::resolve_asset(
        &port,
        scene,
        saved.revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        context.clone(),
    )
    .await
    .map_err(ProjectTaskFailure::Session)?;
    let snapshot = crate::frozen_scene_input::prepare_scene(&input, &port, input.root, context)
        .await
        .map_err(ProjectTaskFailure::Internal)?;
    crate::scene_demo::validate_demo_snapshot(&snapshot.source, &instances)
        .map_err(ProjectTaskFailure::Internal)?;
    Ok(source)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn finish_desktop_demo_open(
    provider: &ProjectStoreProviderHandle,
    source: ProjectDocumentProjectHandle,
) -> Result<ProjectTaskEvent, ProjectTaskFailure> {
    let author = document_project::open_author_main(source.as_ref())
        .await
        .map_err(ProjectTaskFailure::Session)?;
    let main = author.as_ref().map(|snapshot| snapshot.asset.id);
    let port = document_project::SelectedDocumentPort::mount(
        source,
        author.as_ref(),
        None,
        Instant::now(),
    )
    .map_err(ProjectTaskFailure::Session)?;
    let projects = provider.list_document_projects().await.unwrap_or_default();
    Ok(document_project::into_open_event(port, main, |session| {
        ProjectTaskEvent::ProjectOpened {
            session,
            projects,
            label: "已保存独立三维验收工程".into(),
            browser_state: None,
            scene_tool_state: None,
            scene_tool_warning: None,
        }
    }))
}

async fn project_command(
    source: &dyn ProjectDocumentSessionPort,
    command: ProjectCommand,
) -> Result<ProjectCommandResult, ProjectTaskFailure> {
    let revision = source
        .current_revision()
        .map_err(ProjectTaskFailure::Session)?;
    let result = source
        .execute_project_command(revision, SystemIdGenerator.generate(), command)
        .await
        .map_err(ProjectTaskFailure::Session)?;
    observe(source, &result).await?;
    Ok(result)
}

async fn observe(
    source: &dyn ProjectDocumentSessionPort,
    result: &ProjectCommandResult,
) -> Result<(), ProjectTaskFailure> {
    if !matches!(
        result.status,
        ProjectCommandStatus::AcceptedInSession | ProjectCommandStatus::Applied
    ) {
        return Err(ProjectTaskFailure::Internal(format!(
            "Demo command failed: {:?} · {:?}",
            result.status, result.diagnostics
        )));
    }
    source
        .flush_document_recovery()
        .await
        .map_err(ProjectTaskFailure::Session)?;
    source
        .acknowledge_observed_command_result(result.clone())
        .await
        .map_err(ProjectTaskFailure::Session)?;
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn document_demo_saves_and_reopens_selected_scene() {
        pollster::block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(dir.path().join("user"));
            crate::session_api::configure_product_provider(&provider).unwrap();
            let locator = ProjectLocator::DesktopPath(dir.path().join("Demo.cell"));
            let demo = create_demo(
                &provider,
                ProjectCreateRequest {
                    name: "Cell Scene Demo".into(),
                    locator: Some(locator.clone()),
                },
            )
            .await
            .map_err(|failure| match failure {
                ProjectTaskFailure::Session(error) => error.to_string(),
                ProjectTaskFailure::Store(error) => error.to_string(),
                ProjectTaskFailure::Internal(message) => message,
            })
            .unwrap();
            let project = demo.manifest().project_id;
            let state = demo.state().unwrap();
            assert!(!state.dirty);
            assert_eq!(state.author, state.saved_through);
            drop(demo);

            let reopened = provider
                .open_document_project(locator, ProjectAccessMode::ReadOnly)
                .await
                .unwrap();
            let main = document_project::open_author_main(reopened.as_ref())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(main.baseline.project(), project);
            assert_eq!(main.asset.kind, AssetKind::Scene);
            assert!(!main.dirty);
        });
    }
}
