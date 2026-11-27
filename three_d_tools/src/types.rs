use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

use cell_3d::{
    asset::ResourceImportDraft,
    document::PrefabImportDraft,
    provenance::{
        ImportFidelity, ImportLoss, ImportStatistics, ImportWarning, ImporterIdentity,
        SourceIdentity, SourceObjectIdentity,
    },
};
use db::BlobId;
use serde::{Deserialize, Serialize};

pub type ImportResult<T> = Result<T, ImportError>;
/// No Send requirement: browser hosts may await browser-local dependency and staging futures.
pub type ImportFuture<'a, T> = Pin<Box<dyn Future<Output = ImportResult<T>> + 'a>>;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("invalid source input: {0}")]
    Invalid(String),
    #[error("unsupported source input: {0}")]
    Unsupported(String),
    #[error("import budget exceeded: {0}")]
    Budget(&'static str),
    #[error("source identity conflict: {0}")]
    Conflict(String),
    #[error("import cancelled")]
    Cancelled,
    #[error("dependency resolver failed: {0}")]
    Resolver(String),
    #[error("output sink failed: {0}")]
    Sink(String),
}
impl From<cell_3d::asset::AssetError> for ImportError {
    fn from(value: cell_3d::asset::AssetError) -> Self {
        Self::Invalid(value.to_string())
    }
}
impl From<serde_json::Error> for ImportError {
    fn from(value: serde_json::Error) -> Self {
        Self::Invalid(value.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyRequest {
    /// A canonical relative package path. Never a data, native, file, or network URI.
    pub path: String,
    /// The host must enforce this before and while allocating the response.
    pub max_bytes: u64,
}
pub trait SourceResolver {
    fn resolve<'a>(&'a mut self, request: &'a DependencyRequest) -> ImportFuture<'a, Arc<[u8]>>;
}
pub trait BlobSink {
    /// Accept one bounded block, returning its actual SHA-256 identity. The host owns its storage.
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId>;
}

/// Adapts the host's existing cancellation authority; this does not create a second token.
pub struct ImportControl<'a> {
    cancelled: &'a dyn Fn() -> bool,
}
impl<'a> ImportControl<'a> {
    pub fn new(cancelled: &'a dyn Fn() -> bool) -> Self {
        Self { cancelled }
    }
    pub fn check(&self) -> ImportResult<()> {
        if (self.cancelled)() {
            Err(ImportError::Cancelled)
        } else {
            Ok(())
        }
    }
}
fn never_cancelled() -> bool {
    false
}
impl Default for ImportControl<'_> {
    fn default() -> Self {
        Self {
            cancelled: &never_cancelled,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportLimits {
    pub max_root_bytes: u64,
    pub max_json_bytes: u64,
    /// Original root plus distinct external dependency bytes. Embedded views and sidecar are excluded.
    pub max_input_bytes: u64,
    /// Cumulative decoded geometry and pixel bytes; reuse does not reset this budget.
    pub max_decoded_bytes: u64,
    /// Conservative working-set admission; third-party decoder internal allocation is best-effort.
    pub max_working_bytes: u64,
    /// All emitted blocks, including retained original sources and the generated sidecar.
    pub max_output_bytes: u64,
    pub max_output_blocks: usize,
    pub max_assets: usize,
    pub max_objects: usize,
    pub max_dependencies: usize,
    pub max_vertices: u64,
    pub max_indices: u64,
    pub max_image_dimension: u32,
    pub max_image_pixels: u64,
    pub block_bytes: usize,
}
impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            max_root_bytes: 512 * 1024 * 1024,
            max_json_bytes: 16 * 1024 * 1024,
            max_input_bytes: 512 * 1024 * 1024,
            max_decoded_bytes: 1024 * 1024 * 1024,
            max_working_bytes: 512 * 1024 * 1024,
            max_output_bytes: 512 * 1024 * 1024,
            max_output_blocks: 4096,
            max_assets: 2048,
            max_objects: 16_384,
            max_dependencies: 4096,
            max_vertices: 32_000_000,
            max_indices: 96_000_000,
            max_image_dimension: 16_384,
            max_image_pixels: 64 * 1024 * 1024,
            block_bytes: 4 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub namespace: String,
    /// Relative name of the supplied root; dependencies resolve inside its package directory.
    pub source_name: String,
    /// None selects the declared default, or the sole scene; ambiguous input is rejected.
    pub selected_scene: Option<u32>,
    pub sidecar: Option<SourceSidecar>,
    pub retain_source_bytes: bool,
    pub limits: ImportLimits,
}
impl ImportOptions {
    pub fn new(namespace: impl Into<String>, source_name: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            source_name: source_name.into(),
            selected_scene: None,
            sidecar: None,
            retain_source_bytes: false,
            limits: ImportLimits::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSidecar {
    pub schema_id: String,
    pub schema_version: u32,
    /// Hash of the sorted root/dependency snapshot manifest, not only the primary JSON bytes.
    pub snapshot_digest: BlobId,
    pub project_namespace: String,
    /// Locators are valid only within this exact snapshot. Values are persistent opaque IDs.
    pub entries: BTreeMap<String, SourceObjectIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFileKind {
    Root,
    Dependency,
    EmbeddedImage,
    Sidecar,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceChunk {
    pub blob: BlobId,
    pub len: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceFile {
    pub source: SourceIdentity,
    pub path: String,
    pub kind: SourceFileKind,
    pub digest: BlobId,
    pub len: u64,
    /// Ordered complete blocks; concatenation reproduces the exact original bytes.
    pub chunks: Vec<SourceChunk>,
}

#[derive(Clone, Debug)]
pub struct ImportedAsset {
    /// Import-local key. ProjectSession remains the allocator of final AssetId/Revision identities.
    pub key: String,
    pub name: String,
    pub document: ResourceImportDraft,
    pub bindings: BTreeMap<String, String>,
}
/// One selected-scene Prefab; model and ordered clip bindings remain import-local until project
/// preparation.
#[derive(Clone, Debug)]
pub struct ImportedPrefab {
    pub key: String,
    pub name: String,
    pub document: PrefabImportDraft,
    pub model_key: String,
    pub animation_keys: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedTarget {
    pub key: String,
    pub local_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedMapping {
    pub source: SourceIdentity,
    pub target: GeneratedTarget,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedOutcome {
    pub source: SourceIdentity,
    pub target: Option<GeneratedTarget>,
    pub fidelity: ImportFidelity,
    pub losses: Vec<ImportLoss>,
    pub required_action: Option<String>,
}
#[derive(Clone, Debug)]
pub struct ImportDraft {
    pub assets: Vec<ImportedAsset>,
    pub prefab: ImportedPrefab,
    pub files: Vec<SourceFile>,
    pub snapshot_digest: BlobId,
    pub sidecar: SourceSidecar,
    pub mappings: Vec<GeneratedMapping>,
    pub outcomes: Vec<GeneratedOutcome>,
    pub warnings: Vec<ImportWarning>,
    pub statistics: ImportStatistics,
    pub importer: ImporterIdentity,
    pub selected_scene: u32,
    /// All retained snapshot file lengths, including embedded image views and generated sidecar.
    pub retained_source_bytes: u64,
}

pub(crate) fn invalid(message: impl Into<String>) -> ImportError {
    ImportError::Invalid(message.into())
}
pub(crate) fn require(condition: bool, message: &str) -> ImportResult<()> {
    if condition {
        Ok(())
    } else {
        Err(invalid(message))
    }
}
pub(crate) fn check_text(value: &str, maximum: usize) -> bool {
    !value.trim().is_empty() && value.len() <= maximum && !value.chars().any(char::is_control)
}

pub(crate) struct Meter<'a> {
    pub limits: &'a ImportLimits,
    pub stats: ImportStatistics,
    pub working_bytes: u64,
    pub vertices: u64,
    pub indices: u64,
}
impl<'a> Meter<'a> {
    pub fn new(limits: &'a ImportLimits, root_bytes: usize) -> ImportResult<Self> {
        if limits.block_bytes < 16
            || limits.block_bytes > cell_3d::asset::MAX_BLOB_BYTES as usize
            || limits.max_assets > 2048
            || limits.max_objects > 16_384
            || limits.max_output_blocks > 4096
            || limits.max_dependencies > 4096
            || limits.max_image_dimension > 16_384
            || limits.max_dependencies < 2
        {
            return Err(ImportError::Budget(
                "configured limits exceed static profile",
            ));
        }
        if root_bytes as u64 > limits.max_root_bytes || root_bytes as u64 > limits.max_working_bytes
        {
            return Err(ImportError::Budget("root bytes"));
        }
        Ok(Self {
            limits,
            stats: ImportStatistics::default(),
            working_bytes: root_bytes as u64,
            vertices: 0,
            indices: 0,
        })
    }
    pub fn input(&mut self, bytes: usize) -> ImportResult<()> {
        self.stats.input_bytes = add(
            self.stats.input_bytes,
            bytes as u64,
            self.limits.max_input_bytes,
            "input bytes",
        )?;
        Ok(())
    }
    pub fn decoded(&mut self, bytes: u64) -> ImportResult<()> {
        self.stats.decoded_bytes = add(
            self.stats.decoded_bytes,
            bytes,
            self.limits.max_decoded_bytes,
            "decoded bytes",
        )?;
        Ok(())
    }
    pub fn reserve(&mut self, bytes: u64) -> ImportResult<()> {
        self.working_bytes = add(
            self.working_bytes,
            bytes,
            self.limits.max_working_bytes,
            "working bytes",
        )?;
        Ok(())
    }
    pub fn release(&mut self, bytes: u64) {
        self.working_bytes = self.working_bytes.saturating_sub(bytes);
    }
    pub async fn emit<S: BlobSink>(
        &mut self,
        sink: &mut S,
        bytes: &[u8],
        control: &ImportControl<'_>,
    ) -> ImportResult<BlobId> {
        control.check()?;
        if bytes.is_empty() || bytes.len() > self.limits.block_bytes {
            return Err(ImportError::Budget("output block bytes"));
        }
        let output = add(
            self.stats.output_bytes,
            bytes.len() as u64,
            self.limits.max_output_bytes,
            "output bytes",
        )?;
        let blocks = add(
            self.stats.output_blobs,
            1,
            self.limits.max_output_blocks as u64,
            "output blocks",
        )?;
        let expected = BlobId::for_bytes(bytes);
        let actual = sink.emit(bytes).await?;
        control.check()?;
        require(
            actual == expected,
            "sink returned a different blob identity",
        )?;
        self.stats.output_bytes = output;
        self.stats.output_blobs = blocks;
        Ok(actual)
    }
}
pub(crate) fn add(
    current: u64,
    amount: u64,
    maximum: u64,
    field: &'static str,
) -> ImportResult<u64> {
    let next = current
        .checked_add(amount)
        .ok_or(ImportError::Budget(field))?;
    if next > maximum {
        Err(ImportError::Budget(field))
    } else {
        Ok(next)
    }
}
