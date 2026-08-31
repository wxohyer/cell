use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_permission::{
    Effect, PolicyId, PolicyRule, PrincipalContext, PrincipalId, ScopePath, SubjectSelector,
};
use cell_storage::{DesktopFsStorage, StorageError, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceCatalog, ResourceRepository};

use crate::{
    DesktopProjectWatcher, ProjectAccessMode, ProjectCommand, ProjectCommandId,
    ProjectCommandRequest, ProjectCommandResult, ProjectExplorerSnapshot,
    ProjectExternalChangeError, ProjectExternalChangeState, ProjectHistoryState,
    ProjectResourceSession, ProjectResourceSessionError, ProjectResourceState, ProjectRevision,
    ProjectSessionCore, ProjectSnapshot, ProjectWriteLease, project_explorer_snapshot,
    project_explorer_snapshot_from_resource_state,
};

const LOCAL_RESOURCE_CAPABILITIES: &[&str] = &[
    "project.resource.create",
    "project.resource.rename",
    "project.resource.move",
    "project.resource.duplicate",
    "project.resource.delete",
    "project.resource.restore",
    "project.resource.set_entrypoint",
    "project.resource.import",
    "project.domain.edit",
    "project.domain.commit",
    "project.checkpoint",
];

pub struct DesktopProjectSession {
    root: PathBuf,
    manifest: ProjectManifest,
    catalog: ResourceCatalog,
    access_mode: ProjectAccessMode,
    snapshot: ProjectSnapshot,
    explorer: ProjectExplorerSnapshot,
    principal: PrincipalContext,
    resource: Option<Mutex<ProjectResourceSession<DesktopFsStorage>>>,
    command_ids: Mutex<SystemIdGenerator>,
    external: Mutex<DesktopProjectWatcher>,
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
        let principal = local_principal(workspace.manifest().project_id);
        let resource = if access_mode == ProjectAccessMode::Writable {
            let root_storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, workspace.layout().root())
                .build()?;
            let mut session = match ProjectResourceSession::open_with_system_ids(
                root_storage,
                ProjectAccessMode::Writable,
            )
            .await
            {
                Ok(session) => session,
                Err(ProjectResourceSessionError::Storage(StorageError::NotFound(_))) => {
                    let root_storage = DesktopFsStorage::builder()
                        .mount(StorageScheme::Project, workspace.layout().root())
                        .build()?;
                    let mut writable_catalog = catalog.clone();
                    bootstrap_local_permissions(&mut writable_catalog, &principal)?;
                    let state = ProjectResourceState::new(
                        writable_catalog,
                        workspace.manifest().entrypoints.clone(),
                    )?;
                    ProjectResourceSession::create_with_system_ids(
                        root_storage,
                        state,
                        ProjectAccessMode::Writable,
                    )
                    .await?
                }
                Err(error) => return Err(error.into()),
            };
            let mut authorized_catalog = session.state().catalog.clone();
            bootstrap_local_permissions(&mut authorized_catalog, &principal)?;
            session
                .replace_policies_from_trusted_host(authorized_catalog.policies)
                .await?;
            Some(Mutex::new(session))
        } else {
            None
        };
        let mut core = ProjectSessionCore::new(
            workspace.manifest().project_id,
            workspace.manifest().name.clone(),
        );
        core.set_state(match access_mode {
            ProjectAccessMode::ReadOnly => crate::ProjectSessionState::ReadOnly,
            ProjectAccessMode::Writable => crate::ProjectSessionState::Writable,
        });
        let explorer = resource.as_ref().map_or_else(
            || {
                project_explorer_snapshot(
                    workspace.manifest(),
                    &catalog,
                    ProjectRevision::INITIAL,
                    true,
                )
            },
            |resource| {
                let resource = resource.lock().expect("project resource session poisoned");
                project_explorer_snapshot_from_resource_state(
                    workspace.manifest(),
                    resource.state(),
                    resource.revision(),
                    false,
                )
            },
        );
        let snapshot = core.snapshot_with_entries(explorer.entries.clone());
        let canonical_root = workspace.layout().root().canonicalize()?;
        let external = DesktopProjectWatcher::new(&canonical_root)?;
        Ok(Self {
            root: canonical_root,
            manifest: workspace.manifest().clone(),
            catalog,
            access_mode,
            snapshot,
            explorer,
            principal,
            resource,
            command_ids: Mutex::new(SystemIdGenerator),
            external: Mutex::new(external),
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

    pub fn current_explorer_snapshot(&self) -> ProjectExplorerSnapshot {
        self.resource.as_ref().map_or_else(
            || self.explorer.clone(),
            |resource| {
                let resource = resource.lock().expect("project resource session poisoned");
                project_explorer_snapshot_from_resource_state(
                    &self.manifest,
                    resource.state(),
                    resource.revision(),
                    false,
                )
            },
        )
    }

    pub fn history_state(&self) -> ProjectHistoryState {
        self.resource
            .as_ref()
            .map_or_else(ProjectHistoryState::default, |resource| {
                resource
                    .lock()
                    .expect("project resource session poisoned")
                    .history_state()
            })
    }

    pub fn current_catalog(&self) -> ResourceCatalog {
        self.resource.as_ref().map_or_else(
            || self.catalog.clone(),
            |resource| {
                resource
                    .lock()
                    .expect("project resource session poisoned")
                    .state()
                    .catalog
                    .clone()
            },
        )
    }

    pub fn working_copy(&self, asset: db::AssetId) -> Option<crate::ProjectWorkingCopy> {
        self.resource.as_ref().and_then(|resource| {
            resource
                .lock()
                .expect("project resource session poisoned")
                .state()
                .working_copies
                .get(&asset)
                .cloned()
        })
    }

    pub fn revision(&self) -> ProjectRevision {
        self.resource
            .as_ref()
            .map_or(ProjectRevision::INITIAL, |resource| {
                resource
                    .lock()
                    .expect("project resource session poisoned")
                    .revision()
            })
    }

    pub fn execute_command(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        self.execute_command_with_merge(command, label, None)
    }

    pub fn execute_command_with_merge(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        merge_key: Option<String>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or(DesktopProjectCommandError::ReadOnly)?;
        let command_id = self
            .command_ids
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .generate::<ProjectCommandId>();
        let mut resource = resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        let external = self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        let external_state = external.poll(resource.has_uncommitted_changes())?;
        if external_state != ProjectExternalChangeState::Unchanged {
            return Err(DesktopProjectCommandError::ExternalChangesPending(
                external_state,
            ));
        }
        drop(external);
        let request = ProjectCommandRequest {
            command_id,
            expected_revision: resource.revision(),
            principal: self.principal.clone(),
            label: label.into(),
            merge_key,
            dry_run: false,
            command,
        };
        let result = pollster::block_on(resource.execute(&request));
        if result.status == crate::ProjectCommandStatus::Applied {
            self.external
                .lock()
                .map_err(|_| DesktopProjectCommandError::Poisoned)?
                .refresh()?;
        }
        Ok(result)
    }

    pub fn register_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn crate::ProjectDomainAdapter>,
    ) -> Result<(), DesktopProjectCommandError> {
        self.resource
            .as_ref()
            .ok_or(DesktopProjectCommandError::ReadOnly)?
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .register_domain_adapter(adapter)
            .map_err(DesktopProjectCommandError::Command)
    }

    pub fn registered_domain_adapter_count(&self) -> usize {
        self.resource.as_ref().map_or(0, |resource| {
            resource
                .lock()
                .expect("project resource session poisoned")
                .domain_adapter_count()
        })
    }

    pub fn poll_external_changes(
        &self,
    ) -> Result<ProjectExternalChangeState, DesktopProjectCommandError> {
        let dirty = self.resource.as_ref().is_some_and(|resource| {
            resource
                .lock()
                .expect("project resource session poisoned")
                .has_uncommitted_changes()
        });
        Ok(self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .poll(dirty)?)
    }

    pub fn reload_external_changes(&self) -> Result<(), DesktopProjectCommandError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or(DesktopProjectCommandError::ReadOnly)?;
        let mut resource = resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        pollster::block_on(resource.reload_from_storage())?;
        self.external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .refresh()?;
        Ok(())
    }
}

fn local_principal(project: db::ProjectId) -> PrincipalContext {
    let generator = NamespacedIdGenerator::new(project.into_raw());
    PrincipalContext::new(generator.derive::<PrincipalId>("desktop-local-owner"))
}

fn bootstrap_local_permissions(
    catalog: &mut ResourceCatalog,
    principal: &PrincipalContext,
) -> Result<(), DesktopProjectOpenError> {
    let generator = NamespacedIdGenerator::new(catalog.project_id.into_raw());
    let scope = "project"
        .parse::<ScopePath>()?
        .child(catalog.project_id.to_string())?;
    for capability in LOCAL_RESOURCE_CAPABILITIES {
        let capability_id = capability.parse()?;
        if catalog.policies.rules().any(|rule| {
            rule.subject == SubjectSelector::Principal(principal.principal())
                && rule.capability == capability_id
                && rule.scope == scope
                && rule.effect == Effect::Allow
        }) {
            continue;
        }
        catalog.policies.insert(PolicyRule::new(
            generator.derive::<PolicyId>(format!("desktop-local-owner:{capability}")),
            SubjectSelector::Principal(principal.principal()),
            capability_id,
            scope.clone(),
            Effect::Allow,
        ))?;
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum DesktopProjectCommandError {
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
    #[error("project already has a read-only session and cannot be silently upgraded")]
    ExistingSessionReadOnly,
}
