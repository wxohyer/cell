use serde::Serialize;

pub type NodeResult<T> = Result<T, NodeError>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeErrorKind {
    InvalidContract,
    InvalidInput,
    InvalidOutput,
    BudgetExceeded,
    ContextUnavailable,
    Cancelled,
    PermissionDenied,
    UnsupportedCall,
    IdentityMismatch,
    UndeclaredError,
    Business,
}

/// Only the SDK creates system classifications. Function authors can return a
/// declared business code or one of the fixed scalar validation failures.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NodeError {
    kind: NodeErrorKind,
    code: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<String>,
}

impl NodeError {
    pub(crate) fn contract_validation(
        error: blueprint_definition::function_library::LibraryValidationError,
    ) -> Self {
        if error.code == blueprint_definition::function_library::LibraryErrorCode::BudgetExceeded {
            Self::sdk(NodeErrorKind::BudgetExceeded, error.to_string())
        } else {
            Self::invalid_contract(error.to_string())
        }
    }
    pub(crate) fn definition_validation(error: blueprint_definition::DefinitionError) -> Self {
        if error == blueprint_definition::DefinitionError::Budget {
            Self::sdk(NodeErrorKind::BudgetExceeded, error.to_string())
        } else {
            Self::invalid_contract(error.to_string())
        }
    }
    pub fn business(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: NodeErrorKind::Business,
            code: code.into(),
            message: message.into(),
            field: None,
        }
    }
    pub fn invalid_contract(message: impl Into<String>) -> Self {
        Self::sdk(NodeErrorKind::InvalidContract, message)
    }
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::sdk(NodeErrorKind::InvalidInput, message)
    }
    pub fn invalid_output(message: impl Into<String>) -> Self {
        Self::sdk(NodeErrorKind::InvalidOutput, message)
    }
    pub fn context_unavailable(message: impl Into<String>) -> Self {
        Self::sdk(NodeErrorKind::ContextUnavailable, message)
    }
    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
    pub fn kind(&self) -> NodeErrorKind {
        self.kind
    }
    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn field(&self) -> Option<&str> {
        self.field.as_deref()
    }

    pub(crate) fn sdk(kind: NodeErrorKind, message: impl Into<String>) -> Self {
        let suffix = match kind {
            NodeErrorKind::InvalidContract => "invalid_contract",
            NodeErrorKind::InvalidInput => "invalid_input",
            NodeErrorKind::InvalidOutput => "invalid_output",
            NodeErrorKind::BudgetExceeded => "budget_exceeded",
            NodeErrorKind::ContextUnavailable => "context_unavailable",
            NodeErrorKind::Cancelled => "cancelled",
            NodeErrorKind::PermissionDenied => "permission_denied",
            NodeErrorKind::UnsupportedCall => "unsupported_call",
            NodeErrorKind::IdentityMismatch => "identity_mismatch",
            NodeErrorKind::UndeclaredError => "undeclared_error",
            NodeErrorKind::Business => {
                unreachable!("business errors require explicit library code")
            }
        };
        Self {
            kind,
            code: format!("cell.sdk.{suffix}"),
            message: message.into(),
            field: None,
        }
    }
}

impl std::fmt::Display for NodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for NodeError {}
