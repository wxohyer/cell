use crate::VirtualPath;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    #[error("invalid virtual path: {0}")]
    InvalidPath(String),
    #[error("storage mount is not configured for {0}")]
    Unmounted(String),
    #[error("storage mount for {0} is in use")]
    MountBusy(crate::StorageScheme),
    #[error("storage object does not exist: {0}")]
    NotFound(VirtualPath),
    #[error("storage object already exists: {0}")]
    AlreadyExists(VirtualPath),
    #[error("storage mount is read-only: {0}")]
    ReadOnly(VirtualPath),
    #[error("storage operation was cancelled")]
    Cancelled,
    #[error("storage byte budget exceeded: requested {requested}, budget {budget}")]
    BudgetExceeded { requested: u64, budget: u64 },
    #[error("storage object exceeds size limit: requested {requested}, limit {limit}")]
    SizeLimitExceeded { requested: u64, limit: u64 },
    #[error("byte range is outside {path}: offset {offset}, length {length}, file size {size}")]
    InvalidRange {
        path: VirtualPath,
        offset: u64,
        length: u64,
        size: u64,
    },
    #[error("storage path escaped its configured mount: {0}")]
    PathEscape(VirtualPath),
    #[error("storage target is a directory: {0}")]
    IsDirectory(VirtualPath),
    #[error("storage target is not a directory: {0}")]
    NotDirectory(VirtualPath),
    #[error("storage backend does not support {0}")]
    Unsupported(&'static str),
    #[error("存储空间不足（{operation}）；腾出空间或提高浏览器存储配额后重试")]
    QuotaExceeded { operation: &'static str },
    #[error("storage I/O failed during {operation}: {message}")]
    Io {
        operation: &'static str,
        message: String,
    },
    #[error("injected storage failure during {0}")]
    InjectedFailure(&'static str),
}

impl StorageError {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn io(operation: &'static str, error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::StorageFull {
            return Self::QuotaExceeded { operation };
        }
        Self::Io {
            operation,
            message: error.to_string(),
        }
    }
}
