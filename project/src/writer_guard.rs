//! Exclusive writer lease guard shared by V3 document sessions and storage control.

#![allow(dead_code)]
use db::ProjectId;
use std::sync::Arc;

use crate::{ProjectCommandError, ProjectErrorCode};

type Result<T> = std::result::Result<T, ProjectCommandError>;

fn invalid(text: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}

fn io(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::OperationFailed, error.to_string())
}

fn require(ok: bool, text: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(invalid(text)) }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct ProjectReferenceWriterGuard(Arc<dyn Fn(ProjectId, bool) -> Result<()> + Send + Sync>);

#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
pub struct ProjectReferenceWriterGuard(std::rc::Rc<dyn Fn(ProjectId, bool) -> Result<()>>);

pub(crate) type PublicationFence = ProjectReferenceWriterGuard;

impl ProjectReferenceWriterGuard {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn native(lease: Arc<std::sync::Mutex<crate::ProjectWriteLease>>) -> Self {
        Self(Arc::new(move |project, publication| {
            let mut held = lease.lock().map_err(|_| invalid("writer lease poisoned"))?;
            require(
                held.record().project_id == project,
                "writer guard project binding",
            )?;
            if let Some(error) = held.health_error() {
                return Err(io(error));
            }
            if publication {
                held.heartbeat().map_err(io)
            } else {
                Ok(())
            }
        }))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web(lease: std::rc::Rc<crate::WebProjectWriteLease>) -> Self {
        Self(std::rc::Rc::new(move |project, _publication| {
            require(lease.project() == project, "writer guard project binding")?;
            lease.check_held().map_err(io)
        }))
    }

    /// Trusted backend boundary for an external exclusive writer implementation.
    /// The owned capability must hold its actual lock until final Drop, including
    /// all outstanding publication/reconciliation futures. A boolean is not a lock.
    pub fn backend(owner: Arc<dyn ProjectExclusiveBackendWriter>) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let check = Arc::new(move |project, _publication| {
            require(owner.project() == project, "writer guard project binding")?;
            owner.check_exclusive()
        });
        #[cfg(target_arch = "wasm32")]
        let check = std::rc::Rc::new(move |project, _publication| {
            require(owner.project() == project, "writer guard project binding")?;
            owner.check_exclusive()
        });
        Self(check)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn unpublished_workspace(
        owner: Arc<std::sync::Mutex<db::StagedProjectWorkspace>>,
    ) -> Self {
        Self(Arc::new(move |project, _publication| {
            let held = owner
                .lock()
                .map_err(|_| invalid("creation workspace owner poisoned"))?;
            require(
                held.manifest().project_id == project && held.layout().root().is_dir(),
                "unpublished workspace ownership",
            )
        }))
    }

    pub(crate) fn check(&self, project: ProjectId) -> Result<()> {
        (self.0)(project, false)
    }

    pub(crate) fn publication_check(&self, project: ProjectId) -> Result<()> {
        (self.0)(project, true)
    }
}

pub trait ProjectExclusiveBackendWriter: Send + Sync {
    fn project(&self) -> ProjectId;
    fn check_exclusive(&self) -> std::result::Result<(), crate::ProjectCommandError>;
}
