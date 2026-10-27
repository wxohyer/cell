//! Stable source/cache failures; project and package hosts map their own authority errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceErrorCode {
    InvalidRequest,
    /// The original command is settled; complete result details have retired.
    ResultDetailsExpired,
    InvalidTarget,
    BudgetExceeded,
    Cancelled,
    ReadOnly,
    Busy,
    LeaseBusy,
    NotFound,
    RevisionConflict,
    PermissionDenied,
    ExternalConflict,
    StorageUnavailable,
    AuthenticationRequired,
    Offline,
    Transport,
    Unsupported,
    RecoveryRequired,
    FaultedSession,
    Internal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceError {
    code: ResourceErrorCode,
    operation: &'static str,
    message: String,
}
impl ResourceError {
    pub fn new(
        code: ResourceErrorCode,
        operation: &'static str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            operation,
            message: message.into(),
        }
    }
    pub const fn code(&self) -> ResourceErrorCode {
        self.code
    }
    pub const fn operation(&self) -> &'static str {
        self.operation
    }
    pub fn provider_message(&self) -> &str {
        &self.message
    }
}
impl std::fmt::Display for ResourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "resource {} failed ({:?}): {}",
            self.operation, self.code, self.message
        )
    }
}
impl std::error::Error for ResourceError {}
