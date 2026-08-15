//! Runtime variables and registered commands for Cell applications.
//!
//! The control layer is intentionally transport and UI agnostic. Applications
//! may drive it from an EUI overlay, a terminal, startup arguments, tests, or a
//! remote adapter without giving those callers direct access to domain state.

mod command;
mod parser;
mod policy;
mod registry;
mod request;
mod service;
mod value;
mod variable;

pub use command::{ArgumentSpec, CommandInvocation, CommandOutput, CommandSpec, CommandState};
pub use parser::{ParsedLine, parse_line, split_args};
pub use policy::{
    BuildMode, EntryFlags, Permission, Persistence, Principal, PrincipalOrigin, ValueSource,
};
pub use registry::{ControlRegistry, EntryKind, EntrySnapshot};
pub use request::{
    ControlEvent, ControlEventKind, ControlOperation, ControlPayload, ControlRequest,
    ControlResponse, ControlStatus, HistoryEntry, RequestId,
};
pub use service::{ControlConfig, ControlHandle, ControlService};
pub use value::{ControlValue, ValueConstraints, ValueKind};
pub use variable::{VariableChange, VariableSnapshot, VariableSpec};

/// Errors returned by registration, validation, dispatch, and transport-neutral
/// request handling.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlError {
    InvalidName(String),
    DuplicateName(String),
    NotFound(String),
    WrongEntryKind { name: String, expected: EntryKind },
    InvalidSyntax(String),
    InvalidValue { expected: ValueKind, value: String },
    ConstraintViolation(String),
    PermissionDenied(String),
    Unavailable(String),
    ReadOnly(String),
    Handler(String),
    Disconnected,
}

impl std::fmt::Display for ControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidName(name) => write!(f, "invalid control name: {name}"),
            Self::DuplicateName(name) => write!(f, "control name already registered: {name}"),
            Self::NotFound(name) => write!(f, "unknown control object: {name}"),
            Self::WrongEntryKind { name, expected } => {
                write!(f, "{name} is not a {expected}")
            }
            Self::InvalidSyntax(message) => f.write_str(message),
            Self::InvalidValue { expected, value } => {
                write!(f, "expected {expected}, received `{value}`")
            }
            Self::ConstraintViolation(message)
            | Self::PermissionDenied(message)
            | Self::Unavailable(message)
            | Self::ReadOnly(message)
            | Self::Handler(message) => f.write_str(message),
            Self::Disconnected => f.write_str("control service is no longer available"),
        }
    }
}

impl std::error::Error for ControlError {}
