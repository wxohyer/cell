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
use db::ProjectLayout;
#[cfg(test)]
use db::ProjectWorkspace;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

struct CleanDocumentStaging {
    staging: PathBuf,
    destination: PathBuf,
    cleanup: bool,
}

impl CleanDocumentStaging {
    fn create(
        destination: &Path,
        operation: &'static str,
    ) -> std::result::Result<Self, ProjectStoreError> {
        let layout = ProjectLayout::new(destination.to_path_buf())
            .map_err(|e| crate::store::desktop::desktop_layout_error(operation, e))?;
        if std::fs::symlink_metadata(layout.root()).is_ok() {
            return Err(crate::store::desktop::desktop_layout_error(
                operation,
                db::ProjectLayoutError::AlreadyExists(layout.root().to_path_buf()),
            ));
        }
        let parent = layout.root().parent().ok_or_else(|| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidLocator,
                operation,
                "document project destination has no parent directory",
            )
        })?;
        std::fs::create_dir_all(parent).map_err(|e| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::StorageUnavailable,
                operation,
                e,
            )
        })?;
        let token: db::ProjectId = SystemIdGenerator.generate();
        let staging = parent.join(format!(
            ".cell-doc-stage-{}.cell",
            token.into_raw().as_uuid().simple()
        ));
        std::fs::create_dir(&staging).map_err(|e| {
            ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::StorageUnavailable,
                operation,
                e,
            )
        })?;
        Ok(Self {
            staging,
            destination: layout.root().to_path_buf(),
            cleanup: true,
        })
    }

    fn path(&self) -> &Path {
        &self.staging
    }

    fn publish(mut self, operation: &'static str) -> std::result::Result<(), ProjectStoreError> {
        if std::fs::symlink_metadata(&self.destination).is_ok() {
            return Err(crate::store::desktop::desktop_layout_error(
                operation,
                db::ProjectLayoutError::AlreadyExists(self.destination.clone()),
            ));
        }
        if let Ok(dir) = std::fs::File::open(&self.staging) {
            let _ = dir.sync_all();
        }
        std::fs::rename(&self.staging, &self.destination).map_err(|error| {
            self.cleanup = false;
            ProjectStoreError::OutcomeUnknown(Box::new(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::StorageUnavailable,
                operation,
                error,
            )))
        })?;
        self.cleanup = false;
        if let Some(parent) = self.destination.parent()
            && let Ok(dir) = std::fs::File::open(parent)
        {
            dir.sync_all().map_err(|error| {
                ProjectStoreError::OutcomeUnknown(Box::new(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    operation,
                    error,
                )))
            })?;
        }
        Ok(())
    }
}

impl Drop for CleanDocumentStaging {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = std::fs::remove_dir_all(&self.staging);
        }
    }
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
    let storage = mount(layout.root(), mode).map_err(|error| store_error(operation, error))?;
    // Select and authorize the new format before acquiring a writer.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let generation = storage
        .project_mount_identity()
        .map_err(|e| store_error(operation, storage_read_error(e)))?
        .map(|identity| runtime::gc_native::pin(&storage).map(|pin| (pin, identity)))
        .transpose()
        .map_err(|e| store_error(operation, e))?;
    let selected = runtime::select_mount(&storage)
        .await
        .map_err(|e| store_error(operation, e))?;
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
        .map_err(|error| store_error(operation, error))?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let session = {
        let mut session = session;
        if let Some((pin, identity)) = generation {
            session
                .install_native_maintenance(layout.root(), pin, &identity)
                .map_err(|e| store_error(operation, e))?;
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
    runtime::validate_initial(&initial).map_err(|e| store_error(operation, e))?;
    manifest
        .validate()
        .map_err(|error| crate::store::desktop::desktop_layout_error(operation, error))?;
    let staging = CleanDocumentStaging::create(&root, operation)?;
    manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
    manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
    let storage = mount(staging.path(), ProjectAccessMode::Writable)
        .map_err(|e| store_error(operation, e))?;
    let publisher = ProjectPublisher::new(storage);
    let namespace = crate::host::DOCUMENT_OWNER_NAMESPACE;
    let principal = crate::host::local_principal(project, namespace);
    let mut policies = PolicySet::new();
    crate::host::bootstrap_local_policy(project, &mut policies, &principal, namespace).map_err(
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
        .map_err(|e| store_error(operation, e))?;
    drop(publisher);
    staging.publish(operation)?;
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

pub(crate) async fn upgrade_v2(
    source_root: PathBuf,
    destination_root: PathBuf,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    transform_raw: &mut dyn FnMut(
        runtime::upgrade::RawResourceUpgradeInput,
    )
        -> runtime::Result<runtime::upgrade::RawResourceUpgradeOutput>,
) -> std::result::Result<runtime::upgrade::DocumentProjectUpgradeReport, ProjectStoreError> {
    let operation = "upgrade v2 document project";
    let source_canonical = std::fs::canonicalize(&source_root).map_err(|error| {
        let code = if error.kind() == std::io::ErrorKind::NotFound {
            ProjectStoreErrorCode::NotFound
        } else {
            ProjectStoreErrorCode::InvalidLocator
        };
        ProjectStoreError::provider_with_code(code, operation, error)
    })?;
    let source_layout = ProjectLayout::new(source_canonical).map_err(|error| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            operation,
            error,
        )
    })?;
    if source_layout.root() == destination_root {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidRequest,
            operation,
            "destination path must be distinct from the read-only v2 source path",
        ));
    }
    let source_storage = mount(source_layout.root(), ProjectAccessMode::ReadOnly)
        .map_err(|e| store_error(operation, e))?;
    let staging = CleanDocumentStaging::create(&destination_root, operation)?;
    let dst_storage = mount(staging.path(), ProjectAccessMode::Writable)
        .map_err(|e| store_error(operation, e))?;
    let publisher = ProjectPublisher::new(dst_storage);
    let report =
        runtime::upgrade::upgrade_v2_storage(&source_storage, &publisher, &domains, transform_raw)
            .await
            .map_err(|e| store_error(operation, e))?;
    drop(publisher);
    staging.publish(operation)?;
    let reopened = open(destination_root, ProjectAccessMode::ReadOnly, domains).await?;
    if reopened.manifest().project_id != report.project {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Internal,
            operation,
            "upgraded v3 project identity mismatch on verification reopen",
        ));
    }
    Ok(report)
}

#[cfg(test)]
#[path = "document_session_tests.rs"]
mod tests;
