//! Formal HDR Texture and retained-source record preparation on the existing Project session.
//! The Host owns source capabilities and definite apply receipts. This type never applies.
use crate::import_sink::{ProjectBlobSink, staged_blocks};
use cell_3d::{asset::ResourceDraftData, import_record::IMPORT_RECORD_KIND};
use cell_3d_tools::{HdrTextureOptions, ImportControl, ImportError, import_hdr_texture};
use cell_project::{
    CandidateAssetKey, ImportAssetTarget, ImportBudget, ImportCandidateAsset, ImportCandidateGraph,
    ImportRun, ProjectEntryRef, ProjectPreparedCommand, ProjectRevision, ProjectSessionErrorCode,
    ProjectSessionPort, ProjectSessionPortError,
};
use cell_storage::OperationContext;
use db::{AssetKind, AssetPath, ProjectId};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Exact, caller-reviewed relative output paths. Project alone validates conflicts and allocates IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HdrImportTarget {
    pub destination: ProjectEntryRef,
    pub texture_path: AssetPath,
    pub record_path: AssetPath,
}
/// Retain this staging cleanup owner until apply has a definite outcome or recovery reconciles it.
/// Drop does not cancel an unknown write or replay a consumed command.
pub struct ProjectHdrTextureImport {
    project: ProjectId,
    run: ImportRun,
    revision: ProjectRevision,
    options: HdrTextureOptions,
    target: HdrImportTarget,
    context: OperationContext,
}
impl fmt::Debug for ProjectHdrTextureImport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectHdrTextureImport")
            .field("project", &self.project)
            .field("revision", &self.revision)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}
#[derive(Debug)]
pub enum HdrImportError {
    Session(ProjectSessionPortError),
    Import(ImportError),
    Cleanup {
        error: Box<HdrImportError>,
        cleanup: ProjectSessionPortError,
    },
}
impl fmt::Display for HdrImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(error) => error.fmt(f),
            Self::Import(error) => error.fmt(f),
            Self::Cleanup { error, cleanup } => {
                write!(f, "{error}; HDR staging cleanup failed: {cleanup}")
            }
        }
    }
}
impl std::error::Error for HdrImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Session(e) => Some(e),
            Self::Import(e) => Some(e),
            Self::Cleanup { error, .. } => Some(error.as_ref()),
        }
    }
}
impl From<ImportError> for HdrImportError {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}
impl From<ProjectSessionPortError> for HdrImportError {
    fn from(error: ProjectSessionPortError) -> Self {
        Self::Session(error)
    }
}
impl From<cell_3d::asset::AssetError> for HdrImportError {
    fn from(error: cell_3d::asset::AssetError) -> Self {
        Self::Import(error.into())
    }
}
const OP: &str = "prepare HDR Texture source import";
fn invalid(message: impl Into<String>) -> HdrImportError {
    ProjectSessionPortError::new(ProjectSessionErrorCode::InvalidRequest, OP, message).into()
}
fn check_context(context: &OperationContext) -> Result<(), HdrImportError> {
    context.check(0).map_err(|e| {
        ProjectSessionPortError::new(ProjectSessionErrorCode::Cancelled, OP, e.to_string())
    })?;
    Ok(())
}
fn check_basis<P: ProjectSessionPort + ?Sized>(
    port: &P,
    project: ProjectId,
    revision: ProjectRevision,
) -> Result<(), HdrImportError> {
    let snapshot = port.current_explorer_snapshot()?;
    if port.manifest().project_id != project
        || snapshot.project_id != project
        || snapshot.generation != revision.value()
    {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            OP,
            "HDR import project or frozen revision changed",
        )
        .into());
    }
    Ok(())
}
impl ProjectHdrTextureImport {
    /// Freeze destination, paths, source identity/name and ProjectRevision before staging.
    pub async fn begin<P: ProjectSessionPort + ?Sized>(
        port: &P,
        options: HdrTextureOptions,
        target: HdrImportTarget,
        revision: ProjectRevision,
        context: OperationContext,
    ) -> Result<Self, HdrImportError> {
        check_context(&context)?;
        let project = port.manifest().project_id;
        check_basis(port, project, revision)?;
        options
            .source
            .validate()
            .map_err(|e| invalid(e.to_string()))?;
        AssetPath::new(&options.source_name).map_err(|e| invalid(e.to_string()))?;
        if target.texture_path == target.record_path {
            return Err(invalid(
                "HDR Texture and source record require distinct output paths",
            ));
        }
        match &target.destination {
            ProjectEntryRef::Project { id } if *id == project => {}
            ProjectEntryRef::Folder { .. } => {}
            _ => {
                return Err(invalid(
                    "HDR import destination must be the frozen project or one of its folders",
                ));
            }
        }
        let chunks = u32::try_from(options.limits.max_output_blocks)
            .map_err(|_| invalid("HDR staging chunk count exceeds platform range"))?;
        let budget = ImportBudget {
            chunk_bytes: options.limits.block_bytes as u64,
            total_bytes: options.limits.max_output_bytes,
            chunks,
        };
        let run = port.begin_import(budget, revision, context.clone()).await?;
        Ok(Self {
            project,
            run,
            revision,
            options,
            target,
            context,
        })
    }
    pub fn target(&self) -> &HdrImportTarget {
        &self.target
    }
    pub fn revision(&self) -> ProjectRevision {
        self.revision
    }
    /// Explicit original-session reconciliation. True is a Project proof that
    /// the exact pre-import Head remains settled, and staging has been retired.
    /// False/error never authorizes a retry or a guessed cancellation.
    pub async fn retire_if_not_published<P: ProjectSessionPort + ?Sized>(
        &self,
        port: &P,
        context: OperationContext,
    ) -> Result<bool, ProjectSessionPortError> {
        port.retire_import_if_not_published(&self.run, context)
            .await
    }
    /// Explicit pre-apply/definite-rejection cleanup. Unknown apply must be reconciled first.
    pub async fn cancel<P: ProjectSessionPort + ?Sized>(
        &self,
        port: &P,
    ) -> Result<(), ProjectSessionPortError> {
        port.cancel_import(&self.run, OperationContext::default())
            .await
    }
    /// Prepare one Texture + real source record. No author publication/history until caller apply.
    /// Preparation failure cleans staging with a fresh context; cleanup failure remains visible.
    pub async fn prepare<P: ProjectSessionPort + ?Sized>(
        &self,
        port: &P,
        bytes: &[u8],
    ) -> Result<ProjectPreparedCommand, HdrImportError> {
        match self.prepare_inner(port, bytes).await {
            Ok(command) => Ok(command),
            Err(error) => match self.cancel(port).await {
                Ok(()) => Err(error),
                Err(cleanup) => Err(HdrImportError::Cleanup {
                    error: Box::new(error),
                    cleanup,
                }),
            },
        }
    }
    async fn prepare_inner<P: ProjectSessionPort + ?Sized>(
        &self,
        port: &P,
        bytes: &[u8],
    ) -> Result<ProjectPreparedCommand, HdrImportError> {
        check_context(&self.context)?;
        check_basis(port, self.project, self.revision)?;
        let cancelled = || self.context.cancellation.is_cancelled();
        let control = ImportControl::new(&cancelled);
        let mut sink = ProjectBlobSink::new(port, &self.run, &self.context);
        let converted = import_hdr_texture(bytes, &self.options, &mut sink, &control).await?;
        control.check()?;
        if converted.statistics.output_bytes != sink.bytes
            || converted.statistics.output_blobs != sink.chunks
            || converted.statistics.output_assets != 1
        {
            return Err(invalid(
                "HDR converter statistics differ from actual staged Texture/source outputs",
            ));
        }
        let ResourceDraftData::Texture(texture) = &converted.asset.document.data else {
            return Err(invalid("HDR converter did not return a Texture"));
        };
        if !converted.asset.bindings.is_empty() {
            return Err(invalid(
                "HDR Texture unexpectedly requires additional asset bindings",
            ));
        }
        let record = converted.source_record_draft()?;
        let texture_key =
            CandidateAssetKey::new(&converted.asset.key).map_err(|e| invalid(e.to_string()))?;
        let record_key =
            CandidateAssetKey::new("hdr-source-record").map_err(|e| invalid(e.to_string()))?;
        if texture_key == record_key {
            return Err(invalid("HDR source record key collides with Texture key"));
        }
        let label = format!("导入 HDR Texture {}", converted.asset.name);
        let graph = ImportCandidateGraph {
            assets: vec![
                ImportCandidateAsset {
                    key: texture_key.clone(),
                    kind: AssetKind::Texture,
                    path: self.target.texture_path.clone(),
                    display_name: converted.asset.name.clone(),
                    tags: BTreeSet::new(),
                    document: converted.asset.document.encode()?,
                    blobs: staged_blocks(&texture.blocks, &sink.blobs)?,
                    bindings: BTreeMap::new(),
                },
                ImportCandidateAsset {
                    key: record_key,
                    kind: AssetKind::Custom(IMPORT_RECORD_KIND.into()),
                    path: self.target.record_path.clone(),
                    display_name: format!("{} source", converted.asset.name),
                    tags: BTreeSet::new(),
                    document: record.encode()?,
                    blobs: staged_blocks(&record.blocks, &sink.blobs)?,
                    bindings: BTreeMap::from([(
                        converted.asset.key.clone(),
                        ImportAssetTarget::Candidate {
                            key: texture_key,
                            pinned: true,
                        },
                    )]),
                },
            ],
            ..Default::default()
        };
        control.check()?;
        let seal = port.seal_import(&self.run, self.context.clone()).await?;
        let command = port
            .prepare_import_graph(
                seal,
                graph,
                self.target.destination.clone(),
                label,
                self.revision,
                self.context.clone(),
            )
            .await?;
        check_context(&self.context)?;
        Ok(command)
    }
}
