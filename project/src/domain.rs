use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticName};
use db::{AssetId, AssetKind};

use crate::ProjectCommandError;

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectDomainApplyResult {
    pub bytes: Vec<u8>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}

pub trait ProjectDomainAdapter: Send + Sync {
    fn domain(&self) -> SemanticName;
    fn supports(&self, kind: &AssetKind) -> bool;
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError>;
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError>;
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError>;
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validate_document(bytes)
    }
}
