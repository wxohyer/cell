use std::path::{Path, PathBuf};

use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceCatalog, ResourceRepository};

use crate::{
    ProjectAccessMode, ProjectExplorerSnapshot, ProjectRevision, ProjectSessionCore,
    ProjectSnapshot, ProjectWriteLease, project_explorer_snapshot,
};

pub struct DesktopProjectSession {
    root: PathBuf,
    manifest: ProjectManifest,
    catalog: ResourceCatalog,
    access_mode: ProjectAccessMode,
    snapshot: ProjectSnapshot,
    explorer: ProjectExplorerSnapshot,
    _lease: Option<ProjectWriteLease>,
}

impl DesktopProjectSession {
    pub async fn open(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, DesktopProjectOpenError> {
        let workspace = ProjectWorkspace::open(root.as_ref())?;
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()?;
        let repository = ResourceRepository::open_with_system_ids(storage).await?;
        let catalog = repository.catalog().clone();
        if workspace.manifest().project_id != catalog.project_id {
            return Err(DesktopProjectOpenError::ProjectIdentityMismatch {
                manifest: workspace.manifest().project_id,
                catalog: catalog.project_id,
            });
        }
        let lease = match access_mode {
            ProjectAccessMode::ReadOnly => None,
            ProjectAccessMode::Writable => Some(ProjectWriteLease::acquire(
                workspace.layout(),
                workspace.manifest().project_id,
            )?),
        };
        let mut core = ProjectSessionCore::new(
            workspace.manifest().project_id,
            workspace.manifest().name.clone(),
        );
        core.set_state(match access_mode {
            ProjectAccessMode::ReadOnly => crate::ProjectSessionState::ReadOnly,
            ProjectAccessMode::Writable => crate::ProjectSessionState::Writable,
        });
        let explorer = project_explorer_snapshot(
            workspace.manifest(),
            &catalog,
            ProjectRevision::INITIAL,
            access_mode == ProjectAccessMode::ReadOnly,
        );
        let snapshot = core.snapshot_with_entries(explorer.entries.clone());
        Ok(Self {
            root: workspace.layout().root().canonicalize()?,
            manifest: workspace.manifest().clone(),
            catalog,
            access_mode,
            snapshot,
            explorer,
            _lease: lease,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn catalog(&self) -> &ResourceCatalog {
        &self.catalog
    }

    pub const fn access_mode(&self) -> ProjectAccessMode {
        self.access_mode
    }

    pub fn snapshot(&self) -> &ProjectSnapshot {
        &self.snapshot
    }

    pub fn explorer_snapshot(&self) -> &ProjectExplorerSnapshot {
        &self.explorer
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DesktopProjectOpenError {
    #[error(transparent)]
    Layout(#[from] db::ProjectLayoutError),
    #[error(transparent)]
    Storage(#[from] cell_storage::StorageError),
    #[error(transparent)]
    Resource(#[from] db::ResourceError),
    #[error(transparent)]
    Lease(#[from] crate::ProjectLeaseError),
    #[error("project identity differs between manifest {manifest} and catalog {catalog}")]
    ProjectIdentityMismatch {
        manifest: db::ProjectId,
        catalog: db::ProjectId,
    },
    #[error("canonical project path failed: {0}")]
    Canonicalize(#[from] std::io::Error),
    #[error("project already has a read-only session and cannot be silently upgraded")]
    ExistingSessionReadOnly,
}
