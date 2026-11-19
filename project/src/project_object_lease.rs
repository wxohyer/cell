//! Native exclusion for destructive Reference object maintenance.
use std::path::Path;

use cell_storage::{
    DesktopExclusiveMount, DesktopFsStorage, DesktopProjectMountIdentity, Storage, StorageError,
    StorageScheme, VirtualPath,
};
use db::{BlobId, ProjectLayoutError, ProjectWorkspace};

use crate::{ProjectLeaseError, ProjectWriteLease};

#[derive(Debug, thiserror::Error)]
pub(crate) enum ProjectObjectLeaseError {
    #[error("the project has an active storage mount or writer record")]
    Busy,
    #[error("this project backend cannot exclude object readers and writers")]
    Unsupported,
    #[error(transparent)]
    Layout(#[from] ProjectLayoutError),
    #[error(transparent)]
    Storage(StorageError),
    #[error(transparent)]
    Writer(#[from] ProjectLeaseError),
    #[error("object maintenance cannot remove `{0}`")]
    NonObject(VirtualPath),
}

impl From<StorageError> for ProjectObjectLeaseError {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::MountBusy(StorageScheme::Project) => Self::Busy,
            StorageError::Unsupported(_) => Self::Unsupported,
            other => Self::Storage(other),
        }
    }
}

pub(crate) struct ProjectObjectMaintenance {
    // Release the old writer record before permitting any new project mounts.
    writer: ProjectWriteLease,
    mount: DesktopExclusiveMount,
}

impl ProjectObjectMaintenance {
    pub(crate) fn try_acquire(
        root: &Path,
        expected: &DesktopProjectMountIdentity,
    ) -> Result<Self, ProjectObjectLeaseError> {
        let mount = DesktopExclusiveMount::try_acquire(root, expected)?;
        // Do not allow native stale-writer recovery to create an audit record
        // through a symlink or under a substitute file.
        for directory in [".cell", ".cell/journal", ".cell/journal/stale-leases"] {
            let path = VirtualPath::new(StorageScheme::Project, directory)?;
            match mount.storage().metadata(&path) {
                Ok(metadata) if metadata.is_directory => {}
                Ok(_) => return Err(StorageError::NotDirectory(path).into()),
                Err(StorageError::NotFound(_)) if directory.ends_with("/stale-leases") => {}
                Err(error) => return Err(error.into()),
            }
        }
        let workspace = ProjectWorkspace::open(mount.root())?;
        let writer = ProjectWriteLease::try_reserve_for_object_maintenance(
            workspace.layout(),
            workspace.manifest().project_id,
        )?
        .ok_or(ProjectObjectLeaseError::Busy)?;
        let maintenance = Self { writer, mount };
        maintenance.verify_current_root()?;
        Ok(maintenance)
    }

    pub(crate) fn storage(&self) -> &DesktopFsStorage {
        self.mount.storage()
    }

    pub(crate) fn with_publication_storage<T>(
        &self,
        publish: impl FnOnce(&DesktopFsStorage) -> T,
    ) -> Result<T, ProjectObjectLeaseError> {
        self.verify_current_root()?;
        let result = self.mount.with_writable_storage(publish)?;
        self.verify_current_root()?;
        Ok(result)
    }

    pub(crate) fn verify_current_root(&self) -> Result<(), ProjectObjectLeaseError> {
        self.mount.verify_current_root()?;
        self.writer.verify_object_maintenance_owner()?;
        Ok(())
    }

    pub(crate) fn remove_objects<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a VirtualPath>,
    ) -> Result<(), ProjectObjectLeaseError> {
        let unlinked = (|| {
            for path in paths {
                verify_object_path(path)?;
                self.writer.verify_object_maintenance_owner()?;
                self.mount.unlink_file(path)?;
            }
            Ok::<_, ProjectObjectLeaseError>(())
        })();
        let flushed = self.mount.flush_removals();
        unlinked?;
        flushed?;
        self.verify_current_root()
    }
}

fn verify_object_path(path: &VirtualPath) -> Result<(), ProjectObjectLeaseError> {
    if crate::reference_format::collectible_path_digest(path).is_some() {
        return Ok(());
    }
    let digest = path.path().rsplit('/').next().unwrap_or_default();
    let digest: BlobId = format!("blob:{digest}")
        .parse()
        .map_err(|_| ProjectObjectLeaseError::NonObject(path.clone()))?;
    if crate::publication::resource_object_path(digest)? != *path {
        return Err(ProjectObjectLeaseError::NonObject(path.clone()));
    }
    Ok(())
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "project_object_lease_tests.rs"]
mod tests;
