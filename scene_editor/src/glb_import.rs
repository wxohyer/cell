//! Self-contained GLB import through one existing project session and its staging authority.

use std::{fmt, sync::Arc};

use cell_3d_tools::{DependencyRequest, ImportError, ImportFuture, ImportOptions, SourceResolver};
use cell_id::{IdGenerator, IdGeneratorExt};
use cell_project::{
    ImportBudget, ImportCandidateGraph, ImportRun, ProjectChange, ProjectCommand,
    ProjectCommandResult, ProjectCommandStatus, ProjectEntryKind, ProjectEntryRef,
    ProjectPreparedCommand, ProjectRevision, ProjectSessionCommandPort, ProjectSessionErrorCode,
    ProjectSessionFuture, ProjectSessionPort, ProjectSessionPortError, SealedImport, StagedBlob,
};
use cell_semantics::SemanticRequestId;
use cell_storage::{OperationContext, StorageError};
use db::{AssetId, AssetKind, AssetPath, ProjectId};

use crate::StaticGltfImport;

/// Hosts must enforce this before allocating a selected source file's bytes.
pub const MAX_SELF_CONTAINED_GLB_BYTES: u64 = 64 * 1024 * 1024;
const WORKING_BYTES: u64 = 128 * 1024 * 1024;
const OPERATION: &str = "import self-contained GLB";

#[derive(Debug)]
pub struct ImportedScenePrefab {
    /// The unique Prefab allocated by this import, never a pre-existing catalog selection.
    pub prefab: AssetId,
    /// A successful publication which the host must consume even after a late cancellation.
    pub applied: ProjectCommandResult,
}

#[derive(Debug)]
pub enum GlbImportError {
    InvalidInput(String),
    Session(ProjectSessionPortError),
    Import(ImportError),
    NotApplied(ProjectCommandResult),
    Cleanup {
        error: Box<GlbImportError>,
        cleanup: ImportError,
    },
}

impl fmt::Display for GlbImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) => formatter.write_str(message),
            Self::Session(error) => fmt::Display::fmt(error, formatter),
            Self::Import(error) => fmt::Display::fmt(error, formatter),
            Self::NotApplied(result) => match result.diagnostics.first() {
                Some(diagnostic) => write!(
                    formatter,
                    "GLB import was not applied: {}",
                    diagnostic.message
                ),
                None => write!(formatter, "GLB import was not applied: {:?}", result.status),
            },
            Self::Cleanup { error, cleanup } => {
                write!(formatter, "{error}; staging cleanup failed: {cleanup}")
            }
        }
    }
}

impl std::error::Error for GlbImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Session(error) => Some(error),
            Self::Import(error) => Some(error),
            Self::Cleanup { error, .. } => Some(error.as_ref()),
            Self::InvalidInput(_) | Self::NotApplied(_) => None,
        }
    }
}

impl From<ProjectSessionPortError> for GlbImportError {
    fn from(error: ProjectSessionPortError) -> Self {
        Self::Session(error)
    }
}

impl From<ImportError> for GlbImportError {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}

/// Import one self-contained GLB into an independent namespace and candidate directory.
///
/// The application runs this entire future on its existing `ProjectTaskHost`, retaining the
/// same session handle until completion. Do not abandon or drop the running future: request
/// cancellation through `context.cancellation`, then keep awaiting the result and cleanup.
/// Nothing here opens a session or creates a second author state, catalog, or history.
///
/// Input validation precedes staging. The existing importer cleans up preparation failures;
/// this wrapper cleans up later cancellation and failed application. An `Applied` result is
/// always returned as success, including when cancellation arrives after publication. Source
/// retention/CAS reclamation follows the project's existing staging policy.
pub async fn import_self_contained_glb<G: IdGenerator>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    ids: &mut G,
    context: OperationContext,
) -> Result<ImportedScenePrefab, GlbImportError> {
    check_context(&context, 0)?;
    check_project(port, project, revision)?;
    validate_input(bytes, source_name)?;
    check_context(&context, bytes.len() as u64)?;

    let import_id = ids.generate::<SemanticRequestId>();
    let prefixed = ImportPrefixPort {
        port,
        prefix: format!("import-{}", import_id.as_raw().as_uuid().simple()),
    };
    let mut options = ImportOptions::new(format!("{project}:{import_id}"), source_name);
    options.limits.max_root_bytes = MAX_SELF_CONTAINED_GLB_BYTES;
    options.limits.max_input_bytes = MAX_SELF_CONTAINED_GLB_BYTES;
    options.limits.max_decoded_bytes = WORKING_BYTES;
    options.limits.max_working_bytes = WORKING_BYTES;
    options.limits.max_output_bytes = WORKING_BYTES;
    let job = StaticGltfImport::begin(&prefixed, options, revision, context.clone()).await?;
    // StaticGltfImport::prepare already cancels its run when conversion/preparation fails.
    let prepared = job
        .prepare(
            &prefixed,
            bytes,
            &mut NoExternalDependencies,
            ids,
            ProjectEntryRef::Project { id: project },
        )
        .await?;
    let prefab = match imported_prefab(&prepared) {
        Some(prefab) => prefab,
        None => {
            let error = GlbImportError::InvalidInput(
                "GLB import did not prepare one unique new Prefab identity".into(),
            );
            return Err(cancel_failed(&job, &prefixed, error).await);
        }
    };
    if let Err(error) = check_context(&context, 0) {
        return Err(cancel_failed(&job, &prefixed, error).await);
    }
    match port.apply_prepared(prepared).await {
        Ok(applied) if applied.status == ProjectCommandStatus::Applied => {
            // A late token must never hide an already-published project change.
            Ok(ImportedScenePrefab { prefab, applied })
        }
        Ok(result) => Err(cancel_failed(&job, &prefixed, GlbImportError::NotApplied(result)).await),
        Err(error) => Err(cancel_failed(&job, &prefixed, error.into()).await),
    }
}

fn imported_prefab(prepared: &ProjectPreparedCommand) -> Option<AssetId> {
    let preview = prepared.preview();
    let mut prefabs = preview.changes.iter().filter_map(|change| match change {
        ProjectChange::EntryCreated { entry }
            if entry.kind
                == (ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Prefab,
                }) =>
        {
            match &entry.key {
                ProjectEntryRef::Asset { id }
                    if preview
                        .imported_assets
                        .values()
                        .any(|identity| identity.asset == *id) =>
                {
                    Some(*id)
                }
                _ => None,
            }
        }
        _ => None,
    });
    match (prefabs.next(), prefabs.next()) {
        (Some(prefab), None) => Some(prefab),
        _ => None,
    }
}

async fn cancel_failed(
    job: &StaticGltfImport,
    port: &dyn ProjectSessionCommandPort,
    error: GlbImportError,
) -> GlbImportError {
    match job.cancel(port).await {
        Ok(()) => error,
        Err(cleanup) => GlbImportError::Cleanup {
            error: Box::new(error),
            cleanup,
        },
    }
}

fn check_project(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
) -> Result<(), GlbImportError> {
    if port.manifest().project_id != project {
        return Err(session_error(
            ProjectSessionErrorCode::InvalidTarget,
            "GLB import belongs to another project",
        ));
    }
    let current = port.current_explorer_snapshot()?;
    if current.project_id != project {
        return Err(session_error(
            ProjectSessionErrorCode::InvalidTarget,
            "project snapshot identity changed",
        ));
    }
    if current.generation != revision.value() {
        return Err(session_error(
            ProjectSessionErrorCode::RevisionConflict,
            "GLB import project revision is stale",
        ));
    }
    Ok(())
}

fn validate_input(bytes: &[u8], source_name: &str) -> Result<(), GlbImportError> {
    if bytes.len() as u64 > MAX_SELF_CONTAINED_GLB_BYTES {
        return Err(GlbImportError::InvalidInput(
            "GLB exceeds the 64 MiB source budget".into(),
        ));
    }
    // Match the importer's canonical relative source-path contract before creating a run.
    if source_name.is_empty()
        || source_name.len() > 255
        || source_name.starts_with('@')
        || source_name.contains(['/', '\\', ':', '?', '#', '%'])
        || source_name.chars().any(char::is_control)
        || !source_name.to_ascii_lowercase().ends_with(".glb")
    {
        return Err(GlbImportError::InvalidInput(
            "source name must be one canonical .glb filename".into(),
        ));
    }
    if bytes.len() < 12 || &bytes[..4] != b"glTF" {
        return Err(GlbImportError::InvalidInput(
            "source is not a GLB file".into(),
        ));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("GLB header length checked"));
    let declared = u32::from_le_bytes(bytes[8..12].try_into().expect("GLB header length checked"));
    if version != 2 || u64::from(declared) != bytes.len() as u64 {
        return Err(GlbImportError::InvalidInput(
            "GLB version or declared file length is invalid".into(),
        ));
    }
    Ok(())
}

fn check_context(context: &OperationContext, bytes: u64) -> Result<(), GlbImportError> {
    context.check(bytes).map_err(|error| {
        let code = match error {
            StorageError::Cancelled => ProjectSessionErrorCode::Cancelled,
            _ => ProjectSessionErrorCode::BudgetExceeded,
        };
        session_error(code, error.to_string())
    })
}

fn session_error(code: ProjectSessionErrorCode, message: impl Into<String>) -> GlbImportError {
    GlbImportError::Session(ProjectSessionPortError::new(code, OPERATION, message))
}

struct NoExternalDependencies;
impl SourceResolver for NoExternalDependencies {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            Err(ImportError::Resolver(format!(
                "self-contained GLB cannot resolve external dependency {}",
                request.path
            )))
        })
    }
}

/// Adjust candidate paths before the same session prepares the graph. All other fields and
/// arguments, including identity, bindings, bytes, revision and authorization, pass unchanged.
struct ImportPrefixPort<'a> {
    port: &'a dyn ProjectSessionCommandPort,
    prefix: String,
}

impl ProjectSessionCommandPort for ImportPrefixPort<'_> {
    fn begin_import(
        &self,
        budget: ImportBudget,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ImportRun> {
        self.port.begin_import(budget, revision, context)
    }

    fn stage_import_blob<'a>(
        &'a self,
        run: &'a ImportRun,
        bytes: &'a [u8],
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, StagedBlob> {
        self.port.stage_import_blob(run, bytes, context)
    }

    fn seal_import<'a>(
        &'a self,
        run: &'a ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, SealedImport> {
        self.port.seal_import(run, context)
    }

    fn cancel_import<'a>(
        &'a self,
        run: &'a ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        self.port.cancel_import(run, context)
    }

    fn prepare_import_graph(
        &self,
        seal: SealedImport,
        mut graph: ImportCandidateGraph,
        destination: ProjectEntryRef,
        label: String,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectPreparedCommand> {
        Box::pin(async move {
            for candidate in &mut graph.assets {
                candidate.path =
                    AssetPath::new(format!("{}/{}", self.prefix, candidate.path.as_str()))
                        .map_err(|error| {
                            ProjectSessionPortError::new(
                                ProjectSessionErrorCode::InvalidRequest,
                                "import destination",
                                error.to_string(),
                            )
                        })?;
            }
            self.port
                .prepare_import_graph(seal, graph, destination, label, revision, context)
                .await
        })
    }

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        self.port.execute_command(command, label)
    }
}
