//! Complete authorized author input, independent of paged semantic projections.
use super::*;
use db::{AssetId, AssetRevisionId, ProjectId};

const OPERATION: &str = "read author document";
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAuthorDocumentRequest {
    pub project: ProjectId,
    pub asset: AssetId,
    pub expected_project_revision: ProjectRevision,
    pub max_bytes: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectAuthorDocument {
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub asset: AssetId,
    /// Current saved version, independent of the working document's revision counter.
    pub saved_revision: Option<AssetRevisionId>,
    /// Working copy first, otherwise saved or initial document; reads never create a copy.
    pub document: crate::ProjectWorkingCopy,
    /// Domain-validated references from the exact author bytes returned above.
    pub references: Vec<crate::ProjectDomainAssetReference>,
}
fn error(
    code: crate::ProjectSessionErrorCode,
    message: impl Into<String>,
) -> crate::ProjectSessionPortError {
    crate::ProjectSessionPortError::new(code, OPERATION, message)
}
