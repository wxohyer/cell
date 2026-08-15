use thiserror::Error;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum IdError {
    #[error("Cell ID cannot be nil")]
    Nil,
    #[error("invalid Cell ID: {0}")]
    InvalidUuid(String),
    #[error("typed ID must use the '{expected}:' prefix")]
    MissingPrefix { expected: &'static str },
    #[error("typed ID prefix '{actual}' does not match expected prefix '{expected}'")]
    UnexpectedPrefix {
        expected: &'static str,
        actual: String,
    },
}
