//! Storage-neutral project session boundary consumed by editor business logic.

use std::{future::Future, pin::Pin, sync::Arc};

use db::{ProjectManifest, ResourceCatalog};

use crate::{
    ProjectCommand, ProjectCommandResult, ProjectDomainAdapter, ProjectExplorerSnapshot,
    ProjectHistoryState,
};

/// A local future that works for both native thread-safe sessions and browser-local sessions.
pub type ProjectSessionFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ProjectSessionPortError>> + 'a>>;

/// Normalized external-change state exposed to application business logic.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum ProjectSessionExternalState {
    #[default]
    Unchanged,
    ReloadAvailable {
        paths: Vec<String>,
    },
    Conflict {
        paths: Vec<String>,
    },
}

/// Backend-neutral error preserving the failed operation and provider message.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("project session {operation} failed: {message}")]
pub struct ProjectSessionPortError {
    operation: &'static str,
    message: String,
}

impl ProjectSessionPortError {
    pub fn new(operation: &'static str, message: impl Into<String>) -> Self {
        Self {
            operation,
            message: message.into(),
        }
    }

    pub const fn operation(&self) -> &'static str {
        self.operation
    }

    pub fn provider_message(&self) -> &str {
        &self.message
    }
}

/// High-level project operations available to editors regardless of persistence backend.
///
/// Implementations own storage, leases, journals and platform coordination. Callers only see
/// manifests, snapshots, commands and domain adapters.
pub trait ProjectSessionPort {
    fn manifest(&self) -> &ProjectManifest;

    fn current_explorer_snapshot(&self)
    -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError>;

    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError>;

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult>;

    fn poll_external_changes(
        &self,
    ) -> Result<ProjectSessionExternalState, ProjectSessionPortError> {
        Ok(ProjectSessionExternalState::Unchanged)
    }

    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
}

#[cfg(not(target_arch = "wasm32"))]
pub type ProjectSessionHandle = std::sync::Arc<dyn ProjectSessionPort + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub type ProjectSessionHandle = std::rc::Rc<dyn ProjectSessionPort>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_error_keeps_operation_separate_from_provider_message() {
        let error = ProjectSessionPortError::new("open", "lease busy");
        assert_eq!(error.operation(), "open");
        assert_eq!(error.provider_message(), "lease busy");
        assert_eq!(error.to_string(), "project session open failed: lease busy");
    }
}
