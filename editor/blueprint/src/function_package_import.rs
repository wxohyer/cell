//! GUI/Agent/CLI share this bounded preparation path; Project owns acceptance.
use crate::function_package_document::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
use db::AssetPath;
use std::collections::BTreeMap;

/// Keep the cancellation handle with the frozen plan until acceptance resolves.
/// A dispatched unknown outcome must be reconciled, never cancelled or retried blindly.
pub struct FunctionPackageImportCandidate {
    /// Only staged imports have an external run to cancel. Document plans own their bytes.
    pub run: Option<ImportRun>,
    pub prepared: ProjectPreparedCommand,
}
/// Original staging ownership retained when preparation cleanup did not settle.
#[derive(Debug)]
pub struct FunctionPackageImportFailure {
    pub error: ProjectSessionPortError,
    pub run: Option<ImportRun>,
}
impl From<ProjectSessionPortError> for FunctionPackageImportFailure {
    fn from(error: ProjectSessionPortError) -> Self {
        Self { error, run: None }
    }
}
const OPERATION: &str = "prepare function package import";
fn error(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(ProjectSessionErrorCode::InvalidRequest, OPERATION, message)
}
fn convert(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command(OPERATION, e.code, e.message)
}

/// Validate a selected `.cellfn` without running guest code, then stage the original
/// archive in bounded chunks. `path` is a relative `.cellfunclib` resource path.
/// Returning a plan creates no accepted author edit and publishes no Head.
pub async fn prepare_function_package_import(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    path: AssetPath,
    display_name: String,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<FunctionPackageImportCandidate, ProjectSessionPortError> {
    prepare_function_package_import_retained(
        session,
        bytes,
        destination,
        path,
        display_name,
        expected_revision,
        context,
    )
    .await
    .map_err(|failure| failure.error)
}

pub async fn prepare_function_package_import_retained(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    path: AssetPath,
    display_name: String,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<FunctionPackageImportCandidate, FunctionPackageImportFailure> {
    context
        .check(bytes.len() as u64)
        .map_err(|e| error(e.to_string()))?;
    if !path.as_str().ends_with(".cellfunclib") {
        return Err(error("function package resource path must end in .cellfunclib").into());
    }
    let document = FunctionPackageDocument::from_archive(bytes).map_err(convert)?;
    let encoded = encode_function_package_document(&document).map_err(convert)?;
    if let Some(project) = session.document_session() {
        // Resolve the selected directory before allocating a plan. The project rechecks
        // the same author revision at preparation and at acceptance.
        let location = session.current_browser_snapshot(Some(&destination))?;
        if location.generation != expected_revision.value() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                OPERATION,
                "function package destination changed",
            )
            .into());
        }
        let path = match destination {
            ProjectEntryRef::Project { id } if id == location.project_id => path,
            ProjectEntryRef::Folder { path: folder } => {
                AssetPath::new(format!("{}/{}", folder.as_str(), path.as_str()))
                    .map_err(|e| error(e.to_string()))?
            }
            _ => return Err(error("expected the current project or a folder").into()),
        };
        let blobs = document
            .blob_references()
            .into_iter()
            .zip(bytes.chunks(FUNCTION_PACKAGE_CHUNK_BYTES))
            .map(|(reference, part)| ProjectDocumentBlobImport {
                reference,
                bytes: part.to_vec(),
            })
            .collect();
        let resource = ProjectDocumentResourceImport {
            asset: db::AssetImport {
                id: SystemIdGenerator.generate(),
                kind: function_package_kind(),
                path,
                display_name,
                tags: Default::default(),
                message: "导入外部函数包".into(),
                bytes: encoded,
            },
            revision: SystemIdGenerator.generate(),
            blobs,
        };
        context
            .check(bytes.len() as u64)
            .map_err(|e| error(e.to_string()))?;
        let prepared = project
            .prepare_project_command(
                expected_revision,
                SystemIdGenerator.generate(),
                ProjectCommand::ImportDocumentResources {
                    resources: vec![resource],
                },
            )
            .await?;
        return Ok(FunctionPackageImportCandidate {
            run: None,
            prepared,
        });
    }
    let run = session
        .begin_import(
            ImportBudget {
                chunk_bytes: FUNCTION_PACKAGE_CHUNK_BYTES as u64,
                total_bytes: FUNCTION_PACKAGE_ARCHIVE_BYTES as u64,
                chunks: 4,
            },
            expected_revision,
            context.clone(),
        )
        .await?;
    let prepared = async {
        let mut blobs = Vec::with_capacity(document.chunks.len());
        for chunk in &document.chunks {
            let data = &bytes[chunk.offset as usize..(chunk.offset + chunk.len) as usize];
            let blob = session
                .stage_import_blob(&run, data, context.clone())
                .await?;
            blobs.push(ImportCandidateBlob {
                role: chunk.role.clone(),
                blob,
            });
        }
        let graph = ImportCandidateGraph {
            assets: vec![ImportCandidateAsset {
                key: CandidateAssetKey::new("function-package").map_err(convert)?,
                kind: function_package_kind(),
                path,
                display_name,
                tags: Default::default(),
                document: encoded,
                blobs,
                bindings: BTreeMap::new(),
            }],
            ..Default::default()
        };
        let seal = session.seal_import(&run, context.clone()).await?;
        session
            .prepare_import_graph(
                seal,
                graph,
                destination,
                "导入外部函数包".into(),
                expected_revision,
                context,
            )
            .await
    }
    .await;
    match prepared {
        Ok(prepared) => Ok(FunctionPackageImportCandidate {
            run: Some(run),
            prepared,
        }),
        Err(failure) => {
            if let Err(cleanup) = session
                .cancel_import(&run, OperationContext::default())
                .await
            {
                return Err(FunctionPackageImportFailure {
                    error: ProjectSessionPortError::new(
                        ProjectSessionErrorCode::RecoveryRequired,
                        OPERATION,
                        format!(
                            "{}; import staging cleanup also failed: {}",
                            failure.provider_message(),
                            cleanup.provider_message()
                        ),
                    ),
                    run: Some(run),
                });
            }
            Err(failure.into())
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod retained_tests {
    use super::*;
    use std::sync::Arc;
    struct TestDirectory(std::path::PathBuf);
    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    struct FailStageAndCleanup {
        inner: ProjectSessionHandle,
    }
    impl ProjectSessionQueryPort for FailStageAndCleanup {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            self.inner.current_explorer_snapshot()
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            self.inner.current_catalog()
        }
    }
    impl ProjectSessionAdapterPort for FailStageAndCleanup {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for FailStageAndCleanup {
        fn execute_command(
            &self,
            command: ProjectCommand,
            label: String,
        ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
            self.inner.execute_command(command, label)
        }
        fn begin_import(
            &self,
            budget: ImportBudget,
            revision: ProjectRevision,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ImportRun> {
            self.inner.begin_import(budget, revision, context)
        }
        fn stage_import_blob<'a>(
            &'a self,
            _run: &'a ImportRun,
            _bytes: &'a [u8],
            _context: OperationContext,
        ) -> ProjectSessionFuture<'a, StagedBlob> {
            Box::pin(async {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "test named stage failure",
                    "injected stage rejection",
                ))
            })
        }
        fn cancel_import<'a>(
            &'a self,
            _run: &'a ImportRun,
            _context: OperationContext,
        ) -> ProjectSessionFuture<'a, ()> {
            Box::pin(async {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "test named cleanup failure",
                    "injected cleanup rejection",
                ))
            })
        }
    }
    impl ProjectSessionExternalPort for FailStageAndCleanup {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            self.inner.reload_external_changes()
        }
    }
    #[test]
    fn retained_function_preparation_failure_returns_original_run_without_accepting_author_state() {
        pollster::block_on(async {
            let id: db::ProjectId =
                cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
            let temporary = TestDirectory(std::env::temp_dir().join(format!(
                "function-retained-{}",
                id.as_raw().as_uuid().simple()
            )));
            std::fs::create_dir_all(&temporary.0).unwrap();
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temporary.0.join("state"));
            let inner = provider
                .create_project(ProjectCreateRequest {
                    name: "retained function".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temporary.0.join("Function.cell"),
                    )),
                })
                .await
                .unwrap();
            let before = (
                inner.current_catalog().unwrap(),
                inner.current_explorer_snapshot().unwrap().generation,
                inner.history_state().unwrap(),
            );
            let probe = FailStageAndCleanup {
                inner: inner.clone(),
            };
            let failure = prepare_function_package_import_retained(
                &probe,
                include_bytes!(
                    "../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
                ),
                ProjectEntryRef::Project {
                    id: inner.manifest().project_id,
                },
                AssetPath::new("Probe.cellfunclib").unwrap(),
                "Probe".into(),
                ProjectRevision::new(before.1),
                OperationContext::default(),
            )
            .await
            .err()
            .expect("named faults must fail");
            assert_eq!(
                failure.error.code(),
                ProjectSessionErrorCode::RecoveryRequired
            );
            let run = failure
                .run
                .expect("cleanup failure must return its original opaque run");
            assert_eq!(
                (
                    inner.current_catalog().unwrap(),
                    inner.current_explorer_snapshot().unwrap().generation,
                    inner.history_state().unwrap()
                ),
                before
            );
            inner
                .cancel_import(&run, OperationContext::default())
                .await
                .unwrap();
        });
    }
}
