use std::path::PathBuf;

/// 外部内容资源定位、清单解析与安全读取错误。
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    #[error("external content root was not found")]
    RootNotFound,
    #[error("invalid relative content path '{0}'")]
    InvalidRelativePath(String),
    #[error("path '{0}' escapes content mount root")]
    PathEscape(PathBuf),
    #[error("content file '{path}' exceeds size limit ({actual} > {limit} bytes)")]
    FileTooLarge {
        path: PathBuf,
        actual: u64,
        limit: u64,
    },
    #[error("unsupported manifest schema version {actual} (expected {expected})")]
    UnsupportedSchema { expected: u32, actual: u32 },
    #[error("invalid sha256 hex digest '{0}'")]
    InvalidSha256(String),
    #[error("sha256 mismatch for '{path}': expected {expected}, got {actual}")]
    Sha256Mismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    #[error("content item not found: {0}")]
    NotFound(String),
    #[error("failed to parse manifest '{path}': {source}")]
    ManifestParse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("I/O error accessing '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}
