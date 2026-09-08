use crate::{AssetId, AssetRevisionId};

#[derive(Debug, thiserror::Error)]
pub enum ResourceError {
    #[error(transparent)]
    Storage(#[from] cell_storage::StorageError),
    #[error("resource catalog serialization failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid asset path: {0}")]
    InvalidAssetPath(String),
    #[error("asset path is already registered: {0}")]
    DuplicateAssetPath(String),
    #[error("asset ID is already registered: {0}")]
    DuplicateAssetId(AssetId),
    #[error("asset not found: {0}")]
    AssetNotFound(AssetId),
    #[error("revision not found: {0}")]
    RevisionNotFound(AssetRevisionId),
    #[error("revision {revision} has no blob with role {role}")]
    BlobRoleNotFound {
        revision: AssetRevisionId,
        role: String,
    },
    #[error("revision {revision} does not belong to asset {asset}")]
    RevisionAssetMismatch {
        asset: AssetId,
        revision: AssetRevisionId,
    },
    #[error("unsupported resource catalog schema {actual}; expected {expected}")]
    UnsupportedSchema { expected: u32, actual: u32 },
    #[error("resource catalog is inconsistent: {0}")]
    InconsistentCatalog(String),
}
