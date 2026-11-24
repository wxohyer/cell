//! Bounded glTF/GLB source import through the existing project staging authority.

use std::{fmt, sync::Arc};

use cell_3d_tools::{DependencyRequest, ImportError, ImportFuture, ImportOptions, SourceResolver};
use cell_id::{IdGenerator, IdGeneratorExt};
use cell_project::{
    ImportBudget, ImportCandidateGraph, ImportRun, ProjectChange, ProjectCommand,
    ProjectCommandPreview, ProjectCommandResult, ProjectCommandStatus, ProjectEntryKind,
    ProjectEntryRef, ProjectPreparedCommand, ProjectRevision, ProjectSessionCommandPort,
    ProjectSessionErrorCode, ProjectSessionFuture, ProjectSessionPort, ProjectSessionPortError,
    SealedImport, StagedBlob,
};
use cell_semantics::SemanticRequestId;
use cell_storage::{OperationContext, StorageError};
use db::{AssetId, AssetKind, AssetPath, ProjectId};

use crate::StaticGltfImport;

/// Hosts must enforce this before allocating a selected source file's bytes.
pub const MAX_SELF_CONTAINED_GLB_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum combined root and external source bytes in the interactive import profile.
pub const MAX_GLTF_INPUT_BYTES: u64 = 128 * 1024 * 1024;
const WORKING_BYTES: u64 = 128 * 1024 * 1024;

/// Host-selected cumulative budgets. Extended is for native projects importing multi-part
/// models with many RGBA textures; it does not increase the per-file or live working-set limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GltfImportProfile {
    Standard,
    Extended,
}

impl GltfImportProfile {
    const fn cumulative_bytes(self) -> u64 {
        match self {
            Self::Standard => WORKING_BYTES,
            Self::Extended => 768 * 1024 * 1024,
        }
    }

    pub(crate) fn options(
        self,
        namespace: String,
        source_name: &str,
        input_budget: u64,
    ) -> ImportOptions {
        let mut options = ImportOptions::new(namespace, source_name);
        options.limits.max_root_bytes = MAX_SELF_CONTAINED_GLB_BYTES;
        options.limits.max_input_bytes = input_budget;
        options.limits.max_decoded_bytes = self.cumulative_bytes();
        options.limits.max_working_bytes = WORKING_BYTES;
        options.limits.max_output_bytes = self.cumulative_bytes();
        options
    }
}
const OPERATION: &str = "import glTF source";

#[derive(Debug)]
pub struct ImportedScenePrefab {
    /// The unique Prefab allocated by this import, never a pre-existing catalog selection.
    pub prefab: AssetId,
    /// A definite acceptance/publication which the host must consume after late cancellation.
    /// AcceptedInSession does not imply the imported Prefab has been saved.
    pub applied: ProjectCommandResult,
}

/// A sealed reviewable Project command and the exact staging lease which produced it.
/// This contains no project writer, native source path or retained source bytes.
/// Dropping it does not publish or implicitly cancel an unknown write result.
pub struct PreparedGltfImport {
    command: ProjectPreparedCommand,
    cleanup: GltfImportCleanup,
    prefab: AssetId,
}
impl fmt::Debug for PreparedGltfImport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PreparedGltfImport")
            .field("command_id", &self.command.preview().command_id)
            .field("prefab", &self.prefab)
            .field("cleanup", &self.cleanup)
            .finish()
    }
}
impl PreparedGltfImport {
    pub fn preview(&self) -> &ProjectCommandPreview {
        self.command.preview()
    }
    pub fn prefab(&self) -> AssetId {
        self.prefab
    }
    /// The Host moves the command into its existing prepared-plan registry, and
    /// keeps cleanup until apply is definitely Applied/rejected or the plan expires.
    pub fn into_parts(self) -> (ProjectPreparedCommand, GltfImportCleanup, AssetId) {
        (self.command, self.cleanup, self.prefab)
    }
}
/// A preparation failure may still own the exact original staging job.
#[derive(Debug)]
pub struct GltfImportPreparationFailure {
    pub error: GltfImportError,
    pub cleanup: Option<GltfImportCleanup>,
}
impl From<GltfImportError> for GltfImportPreparationFailure {
    fn from(error: GltfImportError) -> Self {
        Self {
            error,
            cleanup: None,
        }
    }
}
impl From<ImportError> for GltfImportPreparationFailure {
    fn from(error: ImportError) -> Self {
        GltfImportError::Import(error).into()
    }
}
/// Exact ImportRun ownership for explicit cancellation/TTL cleanup. There is no
/// Drop side effect: after an unknown apply, retain this lease until recovery.
pub struct GltfImportCleanup {
    job: StaticGltfImport,
    output_budget: u64,
}
impl fmt::Debug for GltfImportCleanup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GltfImportCleanup")
            .field("output_budget", &self.output_budget)
            .finish_non_exhaustive()
    }
}
impl GltfImportCleanup {
    pub fn output_budget_bytes(&self) -> u64 {
        self.output_budget
    }
    /// Safe before apply, or after a definite rejected result. An Unknown result
    /// must first be reconciled through the same Project operation receipt.
    pub async fn cancel<P: ProjectSessionCommandPort + ?Sized>(
        &self,
        port: &P,
    ) -> Result<(), ImportError> {
        self.job.cancel(port).await
    }
}

#[derive(Debug)]
pub enum GltfImportError {
    InvalidInput(String),
    Session(ProjectSessionPortError),
    Import(ImportError),
    NotApplied(Box<ProjectCommandResult>),
    Cleanup {
        error: Box<GltfImportError>,
        cleanup: ImportError,
    },
}

impl fmt::Display for GltfImportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(message) => formatter.write_str(message),
            Self::Session(error) => fmt::Display::fmt(error, formatter),
            Self::Import(error) => fmt::Display::fmt(error, formatter),
            Self::NotApplied(result) => match result.diagnostics.first() {
                Some(diagnostic) => write!(
                    formatter,
                    "glTF import was not applied: {}",
                    diagnostic.message
                ),
                None => write!(
                    formatter,
                    "glTF import was not applied: {:?}",
                    result.status
                ),
            },
            Self::Cleanup { error, cleanup } => {
                write!(formatter, "{error}; staging cleanup failed: {cleanup}")
            }
        }
    }
}

impl std::error::Error for GltfImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Session(error) => Some(error),
            Self::Import(error) => Some(error),
            Self::Cleanup { error, .. } => Some(error.as_ref()),
            Self::InvalidInput(_) | Self::NotApplied(_) => None,
        }
    }
}

impl From<ProjectSessionPortError> for GltfImportError {
    fn from(error: ProjectSessionPortError) -> Self {
        Self::Session(error)
    }
}

impl From<ImportError> for GltfImportError {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}

impl GltfImportError {
    pub fn error_code(&self) -> ProjectSessionErrorCode {
        match self {
            Self::Session(error) => error.code(),
            Self::Import(ImportError::Unsupported(_)) => ProjectSessionErrorCode::Unsupported,
            Self::Import(ImportError::Budget(_)) => ProjectSessionErrorCode::BudgetExceeded,
            Self::Import(ImportError::Cancelled) => ProjectSessionErrorCode::Cancelled,
            Self::NotApplied(result) if result.status == ProjectCommandStatus::Conflict => {
                ProjectSessionErrorCode::RevisionConflict
            }
            Self::Cleanup { .. } => ProjectSessionErrorCode::StorageUnavailable,
            _ => ProjectSessionErrorCode::InvalidRequest,
        }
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
/// this wrapper cleans up later cancellation and failed application. An `Applied` or
/// `AcceptedInSession` result remains success even after late cancellation. Source
/// retention/CAS reclamation follows the project's existing staging policy.
pub async fn import_self_contained_glb<G: IdGenerator>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    ids: &mut G,
    context: OperationContext,
) -> Result<ImportedScenePrefab, GltfImportError> {
    validate_input(bytes, source_name, true)?;
    import_gltf_inner(
        port,
        project,
        revision,
        bytes,
        source_name,
        &mut NoExternalDependencies,
        MAX_SELF_CONTAINED_GLB_BYTES,
        ids,
        context,
        false,
        ProjectEntryRef::Project { id: project },
        GltfImportProfile::Standard,
    )
    .await
}

/// Import a bounded glTF/GLB source package. The resolver is an authorized Host capability;
/// it must honor each request budget and may only read the selected package's dependencies.
/// GUI, CLI and acceptance generators use this same preparation and atomic publication path.
#[allow(clippy::too_many_arguments)]
pub async fn import_gltf_source<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    ids: &mut G,
    context: OperationContext,
) -> Result<ImportedScenePrefab, GltfImportError> {
    import_gltf_source_into(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        ids,
        context,
        ProjectEntryRef::Project { id: project },
    )
    .await
}

/// Import into a specific project directory using the same staged Project Command as the
/// project-root import. The session checks that the destination still exists at publication.
#[allow(clippy::too_many_arguments)]
pub async fn import_gltf_source_into<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    ids: &mut G,
    context: OperationContext,
    destination: ProjectEntryRef,
) -> Result<ImportedScenePrefab, GltfImportError> {
    import_gltf_inner(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        MAX_GLTF_INPUT_BYTES,
        ids,
        context,
        false,
        destination,
        GltfImportProfile::Standard,
    )
    .await
}

/// Choose the node-animation profile when the selected source declares animation clips, then
/// import into the requested project folder through one staged command. Malformed or over-budget
/// JSON is left to the importer's normal validation path; profile probing never admits it.
#[allow(clippy::too_many_arguments)]
pub async fn import_gltf_source_auto_into<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    ids: &mut G,
    context: OperationContext,
    destination: ProjectEntryRef,
    profile: GltfImportProfile,
) -> Result<ImportedScenePrefab, GltfImportError> {
    let prepared = prepare_gltf_source_auto_into(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        ids,
        context,
        destination,
        profile,
    )
    .await?;
    apply_gltf_prepared(port, prepared).await
}

/// Prepare the exact same automatic static/animated import as the interactive
/// entry, without publishing assets or advancing author history. Native/Web source
/// resolution stays in the caller's bounded SourceResolver capability.
#[allow(clippy::too_many_arguments)]
pub async fn prepare_gltf_source_auto_into<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    ids: &mut G,
    context: OperationContext,
    destination: ProjectEntryRef,
    profile: GltfImportProfile,
) -> Result<PreparedGltfImport, GltfImportError> {
    prepare_gltf_inner(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        MAX_GLTF_INPUT_BYTES,
        ids,
        context,
        declares_node_animation(bytes),
        destination,
        profile,
    )
    .await
}

pub async fn prepare_gltf_source_auto_into_retained<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    ids: &mut G,
    context: OperationContext,
    destination: ProjectEntryRef,
    profile: GltfImportProfile,
) -> Result<PreparedGltfImport, GltfImportPreparationFailure> {
    prepare_gltf_inner_retained(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        MAX_GLTF_INPUT_BYTES,
        ids,
        context,
        declares_node_animation(bytes),
        destination,
        profile,
    )
    .await
}

pub(crate) fn declares_node_animation(bytes: &[u8]) -> bool {
    let json = if bytes.starts_with(b"glTF") {
        if bytes.len() < 20 || bytes.get(16..20) != Some(b"JSON") {
            return false;
        }
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let Some(end) = 20_usize.checked_add(length) else {
            return false;
        };
        let Some(json) = bytes.get(20..end) else {
            return false;
        };
        json
    } else {
        bytes
    };
    if json.len() > 16 * 1024 * 1024 {
        return false;
    }
    serde_json::from_slice::<serde_json::Value>(json)
        .ok()
        .and_then(|root| {
            root.get("animations")
                .and_then(|value| value.as_array())
                .map(|items| !items.is_empty())
        })
        .unwrap_or(false)
}

/// Import a bounded animated glTF/GLB package. Node TRS clips become Animation resources;
/// skin/morph profiles remain explicitly rejected by the converter until their geometry profile
/// is enabled. The ProjectSession staging and authorization path is identical to static import.
#[allow(clippy::too_many_arguments)]
pub async fn import_animated_gltf_source<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    ids: &mut G,
    context: OperationContext,
) -> Result<ImportedScenePrefab, GltfImportError> {
    import_gltf_inner(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        MAX_GLTF_INPUT_BYTES,
        ids,
        context,
        true,
        ProjectEntryRef::Project { id: project },
        GltfImportProfile::Standard,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn import_gltf_inner<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    input_budget: u64,
    ids: &mut G,
    context: OperationContext,
    animated: bool,
    destination: ProjectEntryRef,
    profile: GltfImportProfile,
) -> Result<ImportedScenePrefab, GltfImportError> {
    let prepared = prepare_gltf_inner(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        input_budget,
        ids,
        context,
        animated,
        destination,
        profile,
    )
    .await?;
    apply_gltf_prepared(port, prepared).await
}

#[allow(clippy::too_many_arguments)]
async fn prepare_gltf_inner<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    input_budget: u64,
    ids: &mut G,
    context: OperationContext,
    animated: bool,
    destination: ProjectEntryRef,
    profile: GltfImportProfile,
) -> Result<PreparedGltfImport, GltfImportError> {
    prepare_gltf_inner_retained(
        port,
        project,
        revision,
        bytes,
        source_name,
        resolver,
        input_budget,
        ids,
        context,
        animated,
        destination,
        profile,
    )
    .await
    .map_err(|failure| failure.error)
}

async fn prepare_gltf_inner_retained<G: IdGenerator, R: SourceResolver>(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    bytes: &[u8],
    source_name: &str,
    resolver: &mut R,
    input_budget: u64,
    ids: &mut G,
    context: OperationContext,
    animated: bool,
    destination: ProjectEntryRef,
    profile: GltfImportProfile,
) -> Result<PreparedGltfImport, GltfImportPreparationFailure> {
    check_context(&context, 0)?;
    check_project(port, project, revision)?;
    validate_input(bytes, source_name, false)?;
    check_context(&context, bytes.len() as u64)?;

    let import_id = ids.generate::<SemanticRequestId>();
    let prefixed = ImportPrefixPort {
        port,
        prefix: format!("import-{}", import_id.as_raw().as_uuid().simple()),
    };
    let options = profile.options(format!("{project}:{import_id}"), source_name, input_budget);
    let job = if animated {
        StaticGltfImport::begin_animated(&prefixed, options, revision, context.clone()).await?
    } else {
        StaticGltfImport::begin(&prefixed, options, revision, context.clone()).await?
    };
    // Use the sole converter without automatic retirement so this boundary can
    // return the exact original job if cleanup cannot be confirmed.
    let prepared = match job
        .prepare_retained(&prefixed, bytes, resolver, ids, destination)
        .await
    {
        Ok(prepared) => prepared,
        Err(error) => {
            return Err(cancel_failed_retained(
                job,
                &prefixed,
                GltfImportError::Import(error),
                profile.cumulative_bytes(),
            )
            .await);
        }
    };
    let prefab = match imported_prefab(&prepared) {
        Some(prefab) => prefab,
        None => {
            let error = GltfImportError::InvalidInput(
                "glTF import did not prepare one unique new Prefab identity".into(),
            );
            return Err(
                cancel_failed_retained(job, &prefixed, error, profile.cumulative_bytes()).await,
            );
        }
    };
    if let Err(error) = check_context(&context, 0) {
        return Err(
            cancel_failed_retained(job, &prefixed, error, profile.cumulative_bytes()).await,
        );
    }
    Ok(PreparedGltfImport {
        command: prepared,
        prefab,
        cleanup: GltfImportCleanup {
            job,
            output_budget: profile.cumulative_bytes(),
        },
    })
}

async fn apply_gltf_prepared(
    port: &dyn ProjectSessionPort,
    prepared: PreparedGltfImport,
) -> Result<ImportedScenePrefab, GltfImportError> {
    let (command, cleanup, prefab) = prepared.into_parts();
    match port.apply_prepared(command).await {
        Ok(applied)
            if matches!(
                applied.status,
                ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
            ) =>
        {
            // A late token must never hide an already-accepted project change.
            Ok(ImportedScenePrefab { prefab, applied })
        }
        Ok(result) => Err(cancel_failed(
            &cleanup.job,
            port,
            GltfImportError::NotApplied(Box::new(result)),
        )
        .await),
        // A transport/provider failure is not proof that publication failed.
        // Keep staging conservatively; never cancel an already-accepted or
        // unknown result, and never replay the consumed prepared command.
        Err(error) => Err(error.into()),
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

async fn cancel_failed_retained(
    job: StaticGltfImport,
    port: &dyn ProjectSessionCommandPort,
    error: GltfImportError,
    output_budget: u64,
) -> GltfImportPreparationFailure {
    match job.cancel(port).await {
        Ok(()) => error.into(),
        Err(cleanup) => GltfImportPreparationFailure {
            error: GltfImportError::Cleanup {
                error: Box::new(error),
                cleanup,
            },
            cleanup: Some(GltfImportCleanup { job, output_budget }),
        },
    }
}

async fn cancel_failed(
    job: &StaticGltfImport,
    port: &dyn ProjectSessionCommandPort,
    error: GltfImportError,
) -> GltfImportError {
    match job.cancel(port).await {
        Ok(()) => error,
        Err(cleanup) => GltfImportError::Cleanup {
            error: Box::new(error),
            cleanup,
        },
    }
}

fn check_project(
    port: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
) -> Result<(), GltfImportError> {
    if port.manifest().project_id != project {
        return Err(session_error(
            ProjectSessionErrorCode::InvalidTarget,
            "glTF import belongs to another project",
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
            "glTF import project revision is stale",
        ));
    }
    Ok(())
}

pub(crate) fn validate_input(
    bytes: &[u8],
    source_name: &str,
    glb_only: bool,
) -> Result<(), GltfImportError> {
    if bytes.len() as u64 > MAX_SELF_CONTAINED_GLB_BYTES {
        return Err(GltfImportError::InvalidInput(
            "glTF root exceeds the 64 MiB source budget".into(),
        ));
    }
    // Match the importer's canonical relative source-path contract before creating a run.
    if source_name.is_empty()
        || source_name.len() > 255
        || source_name.starts_with('@')
        || source_name.contains(['/', '\\', ':', '?', '#', '%'])
        || source_name.chars().any(char::is_control)
        || !(source_name.to_ascii_lowercase().ends_with(".glb")
            || (!glb_only && source_name.to_ascii_lowercase().ends_with(".gltf")))
    {
        return Err(GltfImportError::InvalidInput(
            "source name must be one canonical glTF/GLB filename".into(),
        ));
    }
    if !glb_only && source_name.to_ascii_lowercase().ends_with(".gltf") {
        if bytes.starts_with(b"glTF") {
            return Err(GltfImportError::InvalidInput(
                "GLB content requires a .glb filename".into(),
            ));
        }
        return Ok(());
    }
    if bytes.len() < 12 || &bytes[..4] != b"glTF" {
        return Err(GltfImportError::InvalidInput(
            "source is not a GLB file".into(),
        ));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("GLB header length checked"));
    let declared = u32::from_le_bytes(bytes[8..12].try_into().expect("GLB header length checked"));
    if version != 2 || u64::from(declared) != bytes.len() as u64 {
        return Err(GltfImportError::InvalidInput(
            "GLB version or declared file length is invalid".into(),
        ));
    }
    Ok(())
}

pub(crate) fn check_context(context: &OperationContext, bytes: u64) -> Result<(), GltfImportError> {
    context.check(bytes).map_err(|error| {
        let code = match error {
            StorageError::Cancelled => ProjectSessionErrorCode::Cancelled,
            _ => ProjectSessionErrorCode::BudgetExceeded,
        };
        session_error(code, error.to_string())
    })
}

fn session_error(code: ProjectSessionErrorCode, message: impl Into<String>) -> GltfImportError {
    GltfImportError::Session(ProjectSessionPortError::new(code, OPERATION, message))
}

pub(crate) struct NoExternalDependencies;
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

#[cfg(test)]
mod profile_tests {
    use super::declares_node_animation;

    #[test]
    fn glb_with_clips_selects_animation_profile() {
        let json = br#"{"asset":{"version":"2.0"},"animations":[{"channels":[]}]}"#;
        let mut glb = Vec::new();
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&((20 + json.len()) as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(json);
        assert!(declares_node_animation(&glb));
        assert!(!declares_node_animation(br#"{"asset":{"version":"2.0"}}"#));
        assert!(!declares_node_animation(&glb[..glb.len() - 1]));
    }
}
