use thiserror::Error;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum PermissionError {
    #[error("invalid capability ID: {0}")]
    InvalidCapability(String),
    #[error("invalid scope path: {0}")]
    InvalidScope(String),
    #[error("policy already exists: {0}")]
    DuplicatePolicy(String),
}
