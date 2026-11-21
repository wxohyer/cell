//! Desktop mount and guarded workspace publication for document projects.
use super::runtime::{self, Result};
use super::*;
use crate::document_storage::storage_read_error;
use crate::publication::ProjectPublisher;
use crate::{
    ProjectDomainAdapter, ProjectReferenceWriterGuard, ProjectStoreError, ProjectStoreErrorCode,
    ProjectWriteLease,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::PolicySet;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{ProjectLayout, ProjectWorkspace};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

fn store(operation: &'static str, error: ProjectCommandError) -> ProjectStoreError {
    let code = match error.code {
        ProjectErrorCode::Unsupported => ProjectStoreErrorCode::Unsupported,
        ProjectErrorCode::InvalidRequest | ProjectErrorCode::InvalidTarget => {
            ProjectStoreErrorCode::InvalidRequest
        }
        ProjectErrorCode::BudgetExceeded => ProjectStoreErrorCode::BudgetExceeded,
        ProjectErrorCode::PermissionDenied => ProjectStoreErrorCode::PermissionDenied,
        ProjectErrorCode::RevisionConflict | ProjectErrorCode::PathConflict => {
            ProjectStoreErrorCode::Conflict
        }
        ProjectErrorCode::TargetNotFound => ProjectStoreErrorCode::NotFound,
        _ => ProjectStoreErrorCode::StorageUnavailable,
    };
    ProjectStoreError::provider_with_code(code, operation, error)
}

fn mount(root: &Path, mode: ProjectAccessMode) -> Result<DesktopFsStorage> {
    let builder = DesktopFsStorage::builder();
    match mode {
        ProjectAccessMode::ReadOnly => builder.mount_read_only(StorageScheme::Project, root),
        ProjectAccessMode::Writable => builder.mount(StorageScheme::Project, root),
    }
    .build()
    .map_err(storage_read_error)
}

pub(crate) async fn open(
    root: PathBuf,
    mode: ProjectAccessMode,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
) -> std::result::Result<ProjectDocumentProjectHandle, ProjectStoreError> {
    let operation = "open document project";
    // The writable storage builder can create mount directories. Discovery
    // first resolves an existing path so an open never creates its target.
    let root = std::fs::canonicalize(root).map_err(|error| {
        let code = if error.kind() == std::io::ErrorKind::NotFound {
            ProjectStoreErrorCode::NotFound
        } else {
            ProjectStoreErrorCode::InvalidLocator
        };
        ProjectStoreError::provider_with_code(code, operation, error)
    })?;
    let layout = ProjectLayout::new(root).map_err(|error| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            operation,
            error,
        )
    })?;
    let storage = mount(layout.root(), mode).map_err(|error| store(operation, error))?;
    // Select and authorize the new format before acquiring a writer.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let generation = storage
        .project_mount_identity()
        .map_err(|e| store(operation, storage_read_error(e)))?
        .map(|identity| runtime::gc_native::pin(&storage).map(|pin| (pin, identity)))
        .transpose()
        .map_err(|e| store(operation, e))?;
    let selected = runtime::select_mount(&storage, "desktop")
        .await
        .map_err(|e| store(operation, e))?;
    let writer = if mode == ProjectAccessMode::Writable {
        let lease = ProjectWriteLease::acquire(&layout, selected.project()).map_err(|error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::LeaseBusy,
                operation,
                error,
            )
        })?;
        Some(ProjectReferenceWriterGuard::native(Arc::new(Mutex::new(
            lease,
        ))))
    } else {
        None
    };
    let session = runtime::open_session(storage, mode, selected, writer, domains)
        .await
        .map_err(|error| store(operation, error))?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let session = {
        let mut session = session;
        if let Some((pin, identity)) = generation {
            session
                .install_native_maintenance(layout.root(), pin, &identity)
                .map_err(|e| store(operation, e))?;
        }
        session
    };
    Ok(Arc::new(session))
}

pub(crate) async fn create(
    root: PathBuf,
    name: String,
    initial: ProjectDocumentInitialState,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    command: ProjectCommandId,
) -> std::result::Result<ProjectDocumentProjectHandle, ProjectStoreError> {
    let operation = "create document project";
    let project = SystemIdGenerator.generate();
    let mut manifest = ProjectManifest::new(project, name.trim());
    if let Some(main) = initial.main {
        manifest.set_entrypoint("main", main);
    }
    runtime::validate_initial(&initial).map_err(|e| store(operation, e))?;
    let staging = ProjectWorkspace::stage(&root, manifest.clone())
        .map_err(|error| crate::store::desktop::desktop_layout_error(operation, error))?;
    manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
    manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
    let storage = mount(staging.layout().root(), ProjectAccessMode::Writable)
        .map_err(|e| store(operation, e))?;
    let publisher = ProjectPublisher::new(storage);
    let principal = crate::host::local_principal(project, "desktop");
    let mut policies = PolicySet::new();
    crate::host::bootstrap_local_policy(project, &mut policies, &principal, "desktop").map_err(
        |error| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                operation,
                error,
            )
        },
    )?;
    runtime::initialize(&publisher, manifest, initial, &domains, policies, command)
        .await
        .map_err(|e| store(operation, e))?;
    drop(publisher);
    match staging.publish() {
        Ok(_) => (),
        Err(error @ db::ProjectLayoutError::PublicationUncertain { .. }) => {
            return Err(ProjectStoreError::OutcomeUnknown(Box::new(
                crate::store::desktop::desktop_layout_error(operation, error),
            )));
        }
        Err(error) => {
            return Err(crate::store::desktop::desktop_layout_error(
                operation, error,
            ));
        }
    }
    open(root.clone(), ProjectAccessMode::Writable, domains)
        .await
        .map_err(|error| ProjectStoreError::PublishedNeedsOpen {
            record: crate::ProjectStoreRecord {
                project_id: project,
                name,
                locator: crate::ProjectLocator::DesktopPath(root),
            },
            error: Box::new(error),
        })
}

#[cfg(test)]
#[path = "document_session_tests.rs"]
mod tests;
