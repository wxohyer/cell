use db::AssetId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectErrorCode {
    /// The original command is settled; only its large details retired. Never retry it.
    ResultDetailsExpired,
    InvalidRequest,
    InvalidTarget,
    BudgetExceeded,
    Cancelled,
    RevisionConflict,
    PermissionDenied,
    TargetNotFound,
    PathConflict,
    Unsupported,
    AdapterFailure,
    OperationFailed,
    RevisionOverflow,
    RecoveryRequired,
    FaultedSession,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProjectDiagnostic {
    pub code: ProjectErrorCode,
    pub message: String,
    #[serde(default)]
    pub related_assets: Vec<AssetId>,
}

impl ProjectDiagnostic {
    pub fn new(code: ProjectErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            related_assets: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct ProjectCommandError {
    pub code: ProjectErrorCode,
    pub message: String,
}

impl ProjectCommandError {
    pub fn new(code: ProjectErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn diagnostic(&self) -> ProjectDiagnostic {
        ProjectDiagnostic::new(self.code, self.message.clone())
    }
}
