//! 桌面项目会话（`DesktopProjectSession`）门面：整合查询、命令、适配器与外部变更端口。

#[cfg(feature = "memory-first-authoring")]
pub(crate) mod post_save_gc;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::PrincipalContext;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceCatalog};

use crate::host::local_principal;
use crate::session_port::project_browser_query_port_error;
use crate::{
    DesktopProjectWatcher, ProjectAccessMode, ProjectBrowserQueryError, ProjectCommand,
    ProjectCommandId, ProjectCommandRequest, ProjectCommandResult, ProjectEntryRef,
    ProjectExplorerSnapshot, ProjectExternalChangeError, ProjectExternalChangeState,
    ProjectHistoryState, ProjectResourceSession, ProjectResourceSessionError, ProjectRevision,
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionErrorCode,
    ProjectSessionExternalPort, ProjectSessionExternalState, ProjectSessionFuture,
    ProjectSessionPortError, ProjectSessionQueryPort, ProjectWriteLease,
    project_browser_snapshot_from_resource_state, project_explorer_snapshot_from_resource_state,
};

/// Finish eligible saved-project maintenance after this Host has released its
/// project handles. A busy project remains eligible on its next writable open.
pub fn finish_idle_project_object_collection() {
    #[cfg(feature = "memory-first-authoring")]
    post_save_gc::finish_idle();
}

pub struct DesktopProjectSession {
    root: PathBuf,
    manifest: ProjectManifest,
    access_mode: ProjectAccessMode,
    principal: PrincipalContext,
    resource: Mutex<ProjectResourceSession<DesktopFsStorage>>,
    command_ids: Mutex<SystemIdGenerator>,
    external: Mutex<DesktopProjectWatcher>,
    _lease: Option<std::sync::Arc<Mutex<ProjectWriteLease>>>,
    #[cfg(feature = "memory-first-authoring")]
    retry_collection_on_close: std::sync::atomic::AtomicBool,
    // Last: all native Session owners retire before this same read-scope handle.
    read_admission: Option<crate::ProjectReadAdmissionHandle>,
}

#[cfg(feature = "memory-first-authoring")]
impl DesktopProjectSession {
    fn queue_collection_after_save(&self, authority: &ProjectResourceSession<DesktopFsStorage>) {
        authority.queue_saved_object_collection(&self.root);
        self.retry_collection_on_close
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(feature = "memory-first-authoring")]
impl Drop for DesktopProjectSession {
    fn drop(&mut self) {
        // A previous process may have exited mid-sweep. While this reopened
        // Session is alive its mount prevents deletion, and the foreground
        // opener has just performed the same cold recovery verification.
        if *self.retry_collection_on_close.get_mut()
            && let Ok(authority) = self.resource.get_mut()
        {
            authority.queue_saved_object_collection(&self.root);
        }
    }
}


#[derive(Debug, thiserror::Error)]
pub enum DesktopProjectCommandError {
    #[error("project write lease is unhealthy: {0}")]
    LeaseUnhealthy(String),
    #[error("project session is read-only")]
    ReadOnly,
    #[error("project session state lock is poisoned")]
    Poisoned,
    #[error(transparent)]
    Command(#[from] crate::ProjectCommandError),
    #[error(transparent)]
    External(#[from] ProjectExternalChangeError),
    #[error("external project changes require resolution: {0:?}")]
    ExternalChangesPending(ProjectExternalChangeState),
    #[error(transparent)]
    ResourceSession(#[from] ProjectResourceSessionError),
}

#[derive(Debug, thiserror::Error)]
pub enum DesktopProjectOpenError {
    #[error(transparent)]
    ReadAdmission(#[from] crate::ProjectReadAdmissionError),
    #[error(transparent)]
    Layout(#[from] db::ProjectLayoutError),
    #[error(transparent)]
    Storage(#[from] cell_storage::StorageError),
    #[error(transparent)]
    Resource(#[from] db::ResourceError),
    #[error(transparent)]
    ResourceSession(#[from] ProjectResourceSessionError),
    #[error(transparent)]
    ResourceOperation(#[from] crate::ProjectResourceOperationError),
    #[error(transparent)]
    Permission(#[from] cell_permission::PermissionError),
    #[error(transparent)]
    External(#[from] ProjectExternalChangeError),
    #[error(transparent)]
    Lease(#[from] crate::ProjectLeaseError),
    #[error("project identity differs between manifest {manifest} and catalog {catalog}")]
    ProjectIdentityMismatch {
        manifest: db::ProjectId,
        catalog: db::ProjectId,
    },
    #[error("canonical project path failed: {0}")]
    Canonicalize(#[from] std::io::Error),
    #[error("existing session access mode does not match the requested access mode")]
    ExistingSessionReadOnly,
}

fn read_open_image(
    path: &Path,
    phase: crate::ProjectReadAdmissionPhase,
    admission: Option<&crate::ProjectReadAdmissionHandle>,
    cap: Option<u64>,
) -> Result<Vec<u8>, DesktopProjectOpenError> {
    crate::read_admission::finite_fd_read(path, phase, admission, cap).map_err(
        |error| match error {
            crate::read_admission::FiniteFdReadError::Admission(e) => {
                DesktopProjectOpenError::ReadAdmission(e)
            }
            crate::read_admission::FiniteFdReadError::Io(e) => {
                DesktopProjectOpenError::Canonicalize(e)
            }
            crate::read_admission::FiniteFdReadError::InputCap { .. }
                if phase == crate::ProjectReadAdmissionPhase::HeadBytes =>
            {
                DesktopProjectOpenError::ResourceSession(ProjectResourceSessionError::Commit(
                    crate::ProjectCommitError::RecoveryRequired {
                        path: crate::publication::PROJECT_HEAD_PATH.into(),
                        message: "Head byte budget exceeded".into(),
                    },
                ))
            }
            crate::read_admission::FiniteFdReadError::InputCap { .. }
            | crate::read_admission::FiniteFdReadError::AddressSpace { .. }
            | crate::read_admission::FiniteFdReadError::Allocation { .. }
            | crate::read_admission::FiniteFdReadError::Capacity { .. } => {
                DesktopProjectOpenError::ReadAdmission(
                    crate::ProjectReadAdmissionError::BudgetExceeded,
                )
            }
            e => DesktopProjectOpenError::Canonicalize(std::io::Error::other(e)),
        },
    )
}
fn open_workspace_read(
    root: &Path,
    admission: Option<&crate::ProjectReadAdmissionHandle>,
) -> Result<ProjectWorkspace, DesktopProjectOpenError> {
    let Some(admission) = admission else {
        return ProjectWorkspace::open(root).map_err(Into::into);
    };
    let mut refusal = None;
    let result = ProjectWorkspace::open_with_manifest_reader(root, |path| {
        read_open_image(
            path,
            crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes,
            Some(admission),
            None,
        )
        .map_err(|e| {
            refusal = Some(e);
            db::ProjectLayoutError::Io(std::io::Error::other("admitted manifest read refused"))
        })
    });
    match result {
        Ok(value) => Ok(value),
        Err(e) => Err(refusal.unwrap_or_else(|| e.into())),
    }
}

#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "reference_save_projection_port_tests.rs"]
pub(crate) mod reference_save_projection_port_tests;

mod adapter_and_external;
mod command_port;
#[cfg(feature = "memory-first-authoring")]
mod memory_authoring;
mod query_port;
mod session_ops;

use adapter_and_external::desktop_port_error;
