//! Exact saved author images for a portable closure. No working document is created.
use crate::*;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSavedAuthorDocumentRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub expected_project_revision: ProjectRevision,
    pub max_bytes: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSavedAuthorDocument {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub kind: AssetKind,
    pub hash: BlobId,
    pub bytes: Vec<u8>,
    pub references: Vec<ProjectDomainAssetReference>,
}
