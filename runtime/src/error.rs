use blueprint::{InvocationScope, SourceLocation};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeErrorKind {
    InvalidLimits,
    InvalidHandle,
    NotReady,
    TypeMismatch,
    Budget,
    Stopped,
    Paused,
    UnknownEntry,
    Clock,
    Host,
    Protocol,
}
#[derive(Clone, Debug)]
pub struct RuntimeError {
    pub kind: RuntimeErrorKind,
    pub message: String,
    pub scope: Option<Box<InvocationScope>>,
    pub source: Option<Box<SourceLocation>>,
    pub library_error: Option<Box<blueprint::LibraryCallError>>,
}
impl RuntimeError {
    /// Convert an adapter installation failure into diagnostic data; grants no capability.
    pub fn host_failure(message: impl Into<String>) -> Self {
        Self::new(RuntimeErrorKind::Host, message)
    }
    pub(crate) fn new(kind: RuntimeErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            scope: None,
            source: None,
            library_error: None,
        }
    }
}
impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "runtime {:?}: {}", self.kind, self.message)
    }
}
impl std::error::Error for RuntimeError {}
pub type RuntimeResult<T> = Result<T, RuntimeError>;
