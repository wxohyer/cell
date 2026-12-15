use super::*;
use cell_id::IdGeneratorExt;
use cell_project::{ProjectEntryRef, ProjectRevision};
use scene_editor::{DocumentGltfImportTarget, GltfImportError, ImportedScenePrefab};

impl ProjectController {
    pub(super) fn import_document_gltf(
        &mut self,
        session: ProjectSessionHandle,
        revision: ProjectRevision,
        generation: u64,
        destination: ProjectEntryRef,
        source: crate::gltf_source::GltfSource,
        context: OperationContext,
    ) -> ProjectControllerOutcome {
        let project = session.manifest().project_id;
        let command = cell_id::SystemIdGenerator.generate();
        let directory = match destination {
            ProjectEntryRef::Folder { path } => Some(path),
            _ => None,
        };
        let dispatched = self.dispatch_task(
            move || async move {
                let result = async {
                    let document = session.document_session().expect("document project");
                    let crate::gltf_source::GltfSource {
                        bytes,
                        name,
                        mut dependencies,
                    } = source;
                    let prepared = scene_editor::prepare_document_gltf_import(
                        &bytes,
                        &name,
                        &mut dependencies,
                        DocumentGltfImportTarget {
                            project,
                            command,
                            directory,
                        },
                        context,
                    )
                    .await?;
                    let (applied, _) = crate::session_api::execute_document_resource_command(
                        document,
                        revision,
                        command,
                        prepared.command,
                    )
                    .await
                    .map_err(|failure| {
                        if let Some(ticket) = failure.ticket {
                            GltfImportError::Session(ProjectSessionPortError::new(
                                failure.error.code(),
                                "import document glTF",
                                format!(
                                    "{}；请按原票据查询导入结果：{}",
                                    failure.error,
                                    serde_json::to_string(&ticket).expect("typed result ticket")
                                ),
                            ))
                        } else {
                            GltfImportError::Session(failure.error)
                        }
                    })?;
                    if !matches!(
                        applied.status,
                        ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
                    ) {
                        return Err(GltfImportError::NotApplied(Box::new(applied)));
                    }
                    // As for CreateAsset, expose the new selection to the explorer
                    // before the first scene refresh. The full directory paginates
                    // independently and a failed projection cannot undo the import.
                    let _ = session
                        .read_asset_metadata(project, prepared.prefab, applied.revision)
                        .await;
                    Ok(ImportedScenePrefab {
                        prefab: prepared.prefab,
                        applied,
                    })
                }
                .await;
                ProjectTaskEvent::SceneImportCompleted {
                    project,
                    session,
                    generation,
                    result,
                }
            },
            "正在导入 glTF…".into(),
        );
        if dispatched.error_code.is_some() {
            self.scene_import_cancel = None;
        }
        dispatched
    }
}
