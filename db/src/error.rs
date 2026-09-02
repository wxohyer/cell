use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DocError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("storage error: {0}")]
    Storage(#[from] cell_storage::StorageError),

    #[error("serialization error: {0}")]
    Serialize(#[from] ron::Error),

    #[error("deserialization error: {0}")]
    Deserialize(String),

    #[error("document not found: {0}")]
    DocumentNotFound(String),

    #[error("project manifest missing at {0:?}")]
    MissingManifest(PathBuf),

    #[error("invalid transaction state: {0}")]
    InvalidTransactionState(String),
}

impl From<ron::error::SpannedError> for DocError {
    fn from(value: ron::error::SpannedError) -> Self {
        Self::Deserialize(value.to_string())
    }
}
