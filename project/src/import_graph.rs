//! Domain-neutral candidate graph. Payloads remain in sealed staging; adapters own formats.
use std::collections::BTreeMap;

use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, BlobReference};
use serde::{Deserialize, Serialize};

use crate::StagedBlob;

pub const IMPORT_DESCRIPTOR_BYTES: usize = 2 * 1024 * 1024;
pub const IMPORT_GRAPH_DESCRIPTOR_BYTES: usize = 16 * 1024 * 1024;
pub const IMPORT_GRAPH_ASSETS: usize = 2048;
pub const IMPORT_GRAPH_REFERENCES: usize = 16_384;

/// Import-local identity. It is never stored as a persistent AssetId.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct CandidateAssetKey(String);
impl CandidateAssetKey {
    pub fn new(value: impl Into<String>) -> Result<Self, crate::ProjectCommandError> {
        let value = value.into();
        if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "candidate asset key must contain 1..256 bytes without control characters",
            ));
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl<'de> Deserialize<'de> for CandidateAssetKey {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImportAssetIdentity {
    pub asset: AssetId,
    /// None follows the current version; Some pins an exact version owned by `asset`.
    pub revision: Option<AssetRevisionId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImportAssetTarget {
    Candidate {
        key: CandidateAssetKey,
        pinned: bool,
    },
    /// A package-only exact historical version of the same candidate asset.
    CandidateRevision {
        key: CandidateAssetKey,
        source_revision: AssetRevisionId,
    },
    Existing(ImportAssetIdentity),
}
impl ImportAssetTarget {
    pub fn candidate(key: CandidateAssetKey) -> Self {
        Self::Candidate { key, pinned: false }
    }
}

#[derive(Clone, Debug)]
pub struct ImportCandidateBlob {
    pub role: String,
    pub blob: StagedBlob,
}

/// Bindings use domain-defined slots. Only the selected adapter interprets those slot names.
#[derive(Clone, Debug)]
pub struct ImportCandidateAsset {
    pub key: CandidateAssetKey,
    pub kind: AssetKind,
    /// Relative to the command's destination folder. The graph may create nested folders.
    pub path: AssetPath,
    pub display_name: String,
    pub tags: std::collections::BTreeSet<String>,
    pub document: Vec<u8>,
    pub blobs: Vec<ImportCandidateBlob>,
    pub bindings: BTreeMap<String, ImportAssetTarget>,
}

#[derive(Clone, Debug, Default)]
pub struct ImportCandidateGraph {
    pub assets: Vec<ImportCandidateAsset>,
    /// Present only for portable author-resource packages. Source identities never become
    /// destination identities; registered domain adapters perform the remapping.
    pub package_sources: BTreeMap<CandidateAssetKey, ImportAssetIdentity>,
    pub package_project: Option<db::ProjectId>,
    /// Source current saved and older exact images, independent of author body.
    pub package_saved_images: BTreeMap<CandidateAssetKey, Vec<ImportPackageSavedImage>>,
}
#[derive(Clone, Debug)]
pub struct ImportPackageSavedImage {
    pub revision: AssetRevisionId,
    pub hash: db::BlobId,
    pub document: Vec<u8>,
    pub blobs: Vec<ImportCandidateBlob>,
}

/// Fully resolved identities, bounded blob metadata and slots for one candidate document.
/// The adapter must reject unknown slots, validate all layouts and return canonical author bytes.
pub struct ImportDocumentContext<'a> {
    pub destination_project: Option<db::ProjectId>,
    pub identity: ImportAssetIdentity,
    pub kind: &'a AssetKind,
    pub blobs: &'a [BlobReference],
    pub bindings: &'a BTreeMap<String, ImportAssetIdentity>,
}

pub(crate) struct PreparedImport {
    #[allow(dead_code)]
    pub(crate) seal: crate::SealedImport,
    pub(crate) assets: BTreeMap<CandidateAssetKey, ImportAssetIdentity>,
    #[allow(dead_code)]
    pub(crate) context: cell_storage::OperationContext,
}
