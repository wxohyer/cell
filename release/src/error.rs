use cell_storage::StorageError;

pub type Result<T> = std::result::Result<T, ReleaseError>;

#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    #[error("unsupported release format: {0}")]
    UnsupportedFormat(String),
    #[error("unsupported release capability: {0}")]
    UnsupportedCapability(String),
    #[error("invalid release structure: {0}")]
    InvalidStructure(String),
    #[error("invalid release reference: {0}")]
    InvalidReference(String),
    #[error("release integrity failure: {0}")]
    Integrity(String),
    #[error("corrupt chunk {chunk}: {reason}")]
    CorruptChunk { chunk: String, reason: String },
    #[error("release budget exceeded: {0}")]
    BudgetExceeded(String),
    #[error("release operation cancelled")]
    Cancelled,
    #[error("release JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("release I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("release storage: {0}")]
    Storage(StorageError),
}

impl From<StorageError> for ReleaseError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::Cancelled => Self::Cancelled,
            StorageError::BudgetExceeded { requested, budget } => {
                Self::BudgetExceeded(format!("operation requested {requested}, budget {budget}"))
            }
            error => Self::Storage(error),
        }
    }
}
