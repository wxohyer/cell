//! 统一预览读取错误的可丢弃表示；ProjectSession 仍是权威来源。
use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};

#[derive(Debug)]
pub enum PreviewReadError {
    Cancelled,
    Busy(String),
    Failed(String),
}

impl From<ProjectSessionPortError> for PreviewReadError {
    fn from(error: ProjectSessionPortError) -> Self {
        let message = error.provider_message().to_owned();
        match error.code() {
            ProjectSessionErrorCode::Cancelled => Self::Cancelled,
            ProjectSessionErrorCode::Busy => Self::Busy(message),
            _ => Self::Failed(message),
        }
    }
}

impl From<String> for PreviewReadError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}
impl From<&str> for PreviewReadError {
    fn from(message: &str) -> Self {
        Self::Failed(message.into())
    }
}
impl std::fmt::Display for PreviewReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("preview read cancelled"),
            Self::Busy(message) | Self::Failed(message) => f.write_str(message),
        }
    }
}
