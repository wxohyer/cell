use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::PrincipalContext;
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{ProjectManifest, ProjectWorkspace, ResourceCatalog, ResourceRepository};

use crate::host::{bootstrap_local_permissions, local_principal};
use crate::session_port::project_browser_query_port_error;
use crate::{
    DesktopProjectWatcher, ProjectAccessMode, ProjectBrowserQueryError, ProjectCommand,
    ProjectCommandId, ProjectCommandRequest, ProjectCommandResult, ProjectEntryRef,
    ProjectExplorerSnapshot, ProjectExternalChangeError, ProjectExternalChangeState,
    ProjectHistoryState, ProjectResourceSession, ProjectResourceSessionError, ProjectRevision,
    ProjectSessionAdapterPort, ProjectSessionCommandPort, ProjectSessionCore,
    ProjectSessionErrorCode, ProjectSessionExternalPort, ProjectSessionExternalState,
    ProjectSessionFuture, ProjectSessionPortError, ProjectSessionQueryPort, ProjectSnapshot,
    ProjectWriteLease, project_browser_snapshot, project_browser_snapshot_from_resource_state,
    project_explorer_snapshot_from_resource_state,
};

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

impl ProjectSessionQueryPort for DesktopProjectSession {
    fn query_project_settings(
        &self,
        query: crate::ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsView> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "query project settings",
                        "unmanaged project has no settings session",
                    )
                })?
                .lock()
                .map_err(|_| {
                    desktop_port_error(
                        "query project settings",
                        DesktopProjectCommandError::Poisoned,
                    )
                })?;
            pollster::block_on(resource.query_project_settings(&self.principal, &query)).map_err(
                |e| {
                    ProjectSessionPortError::from_command(
                        "query project settings",
                        e.code,
                        e.message,
                    )
                },
            )
        })
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "authorize asset views",
                    "unmanaged project has no bound asset authority",
                )
            })?
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "authorize asset views",
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "authorize asset views",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
        resource.authorize_asset_views(&self.principal, project, assets, expected_revision)
    }
    #[cfg(feature = "memory-first-authoring")]
    fn author_cursor(&self) -> Result<Option<crate::ProjectEditCursor>, ProjectSessionPortError> {
        self.edit_cursor().map(Some)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn edit_cursor(&self) -> Result<crate::ProjectEditCursor, ProjectSessionPortError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "edit cursor",
                    "unmanaged project has no author session",
                )
            })?
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "edit cursor",
                    "resource session is busy",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error("edit cursor", DesktopProjectCommandError::Poisoned)
                }
            })?;
        Ok(resource.edit_cursor())
    }
    #[cfg(feature = "memory-first-authoring")]
    fn session_is_fully_published(
        &self,
        project: db::ProjectId,
        expected: crate::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "session publication state",
                    "unmanaged project has no author session",
                )
            })?
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "session publication state",
                    "resource session is busy",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "session publication state",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
        resource.session_is_fully_published(project, expected)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_author_image(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        expected_published: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<crate::ProjectSessionAuthorImage, ProjectSessionPortError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "session author image",
                    "unmanaged project has no author session",
                )
            })?
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "session author image",
                    "resource session is busy",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error("session author image", DesktopProjectCommandError::Poisoned)
                }
            })?;
        resource.session_author_image(
            &self.principal,
            project,
            asset,
            expected_published,
            expected_cursor,
            max_bytes,
        )
    }
    #[cfg(feature = "memory-first-authoring")]
    fn recovery_candidates(
        &self,
    ) -> ProjectSessionFuture<'_, Vec<crate::session_recovery::RecoveryCandidate>> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "recovery candidates",
                        "unmanaged project has no author session",
                    )
                })?
                .try_lock()
                .map_err(|error| match error {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "recovery candidates",
                        "resource session is busy",
                    ),
                    std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                        "recovery candidates",
                        DesktopProjectCommandError::Poisoned,
                    ),
                })?;
            pollster::block_on(resource.recovery_candidates()).map_err(|error| {
                crate::session_port::recovery_port_error("recovery candidates", error)
            })
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn reconcile_session_recovery(
        &self,
        request: crate::session_recovery::RecoveryReconciliationRequest,
    ) -> ProjectSessionFuture<'_, crate::session_recovery::RecoveryRestoreReport> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "reconcile session recovery",
                        "unmanaged project has no recovery authority",
                    )
                })?
                .try_lock()
                .map_err(|cause| match cause {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "reconcile session recovery",
                        "resource session is busy",
                    ),
                    std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                        "reconcile session recovery",
                        DesktopProjectCommandError::Poisoned,
                    ),
                })?;
            pollster::block_on(resource.reconcile_session_recovery(&self.principal, &request))
        })
    }
    fn resource_package_companions(
        &self,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<Vec<db::AssetId>, ProjectSessionPortError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "resource package companions",
                    "unmanaged project has no ownership registry",
                )
            })?
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "resource package companions",
                    "another operation owns the resource session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "resource package companions",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
        resource.resource_package_companions(&self.principal, assets, expected_revision)
    }
    fn read_author_document(
        &self,
        request: crate::ProjectAuthorDocumentRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectAuthorDocument> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "read author document",
                        "unmanaged project has no author session",
                    )
                })?
                .try_lock()
                .map_err(|error| match error {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "read author document",
                        "another operation owns the resource session",
                    ),
                    std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                        "read author document",
                        DesktopProjectCommandError::Poisoned,
                    ),
                })?;
            pollster::block_on(resource.read_author_document(&self.principal, &request, &context))
        })
    }
    fn read_saved_author_document(
        &self,
        request: crate::ProjectSavedAuthorDocumentRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectSavedAuthorDocument> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "read saved author document",
                        "unmanaged project has no author session",
                    )
                })?
                .try_lock()
                .map_err(|error| match error {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "read saved author document",
                        "another operation owns the resource session",
                    ),
                    std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                        "read saved author document",
                        DesktopProjectCommandError::Poisoned,
                    ),
                })?;
            pollster::block_on(resource.read_saved_author_document(
                &self.principal,
                &request,
                &context,
            ))
        })
    }
    fn read_resource_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "read resource blob",
                        "unmanaged project has no resource session",
                    )
                })?
                .try_lock()
                .map_err(|error| match error {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "read resource blob",
                        "another project operation owns the resource session",
                    ),
                    std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                        "read resource blob",
                        DesktopProjectCommandError::Poisoned,
                    ),
                })?;
            pollster::block_on(resource.read_resource_blob(&self.principal, &request, &context))
        })
    }

    fn read_asset_metadata(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::AuthorizedAssetEntry> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "read asset metadata",
                        "unmanaged project has no authorized metadata read",
                    )
                })?
                .try_lock()
                .map_err(|error| match error {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "read asset metadata",
                        "another operation owns the project session",
                    ),
                    std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                        "read asset metadata",
                        DesktopProjectCommandError::Poisoned,
                    ),
                })?;
            pollster::block_on(resource.read_asset_metadata(
                &self.principal,
                project,
                asset,
                expected_revision,
            ))
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "read asset metadata",
                    error.code,
                    error.message,
                )
            })
        })
    }

    fn query_entrypoint(
        &self,
        query: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "query entrypoint",
                        "unmanaged project has no authoritative entrypoint state",
                    )
                })?
                .try_lock()
                .map_err(|error| match error {
                    std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "query entrypoint",
                        "resource session is busy",
                    ),
                    std::sync::TryLockError::Poisoned(_) => {
                        desktop_port_error("query entrypoint", DesktopProjectCommandError::Poisoned)
                    }
                })?;
            pollster::block_on(resource.query_entrypoint(&self.principal, &query)).map_err(
                |error| {
                    ProjectSessionPortError::from_command(
                        "query entrypoint",
                        error.code,
                        error.message,
                    )
                },
            )
        })
    }

    fn query_assets(
        &self,
        request: crate::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPage> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "query assets",
                        "unmanaged project has no authorized asset enumeration",
                    )
                })?
                // Like query_domain, this worker read queues behind short snapshot
                // critical sections instead of repeatedly racing try_lock().
                .lock()
                .map_err(|_| {
                    desktop_port_error("query assets", DesktopProjectCommandError::Poisoned)
                })?;
            pollster::block_on(resource.query_assets(&self.principal, &request)).map_err(|error| {
                ProjectSessionPortError::from_command("query assets", error.code, error.message)
            })
        })
    }

    fn query_domain(
        &self,
        request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Unsupported,
                        "query domain",
                        "unmanaged project has no domain state",
                    )
                })?
                .lock()
                .map_err(|_| {
                    desktop_port_error("query domain", DesktopProjectCommandError::Poisoned)
                })?;
            let mut view = pollster::block_on(resource.query_domain(&self.principal, &request))
                .map_err(|e| {
                    ProjectSessionPortError::from_command("query domain", e.code, e.message)
                })?;
            let lease_unhealthy = self
                ._lease
                .as_ref()
                .and_then(ProjectWriteLease::health_error)
                .is_some();
            let external = self
                .external
                .lock()
                .map_err(|_| {
                    desktop_port_error("query domain", DesktopProjectCommandError::Poisoned)
                })?
                .poll(resource.has_uncommitted_changes())
                .map_err(|e| {
                    desktop_port_error("query domain", DesktopProjectCommandError::External(e))
                })?;
            if lease_unhealthy || external != ProjectExternalChangeState::Unchanged {
                view.mark_read_only();
            }
            Ok(view)
        })
    }

    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        Ok(self.access_mode)
    }

    fn manifest(&self) -> &ProjectManifest {
        DesktopProjectSession::manifest(self)
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(DesktopProjectSession::current_explorer_snapshot(self))
    }

    fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        DesktopProjectSession::current_browser_snapshot(self, location)
            .map_err(project_browser_query_port_error)
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(DesktopProjectSession::history_state(self))
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(DesktopProjectSession::current_catalog(self))
    }
}

impl ProjectSessionAdapterPort for DesktopProjectSession {
    fn configure_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn crate::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "configure domain adapter",
                    "unmanaged project has no local adapter registry",
                )
            })?
            .lock()
            .map_err(|_| {
                desktop_port_error(
                    "configure domain adapter",
                    DesktopProjectCommandError::Poisoned,
                )
            })?
            .configure_domain_adapter(adapter)
            .map_err(|e| {
                ProjectSessionPortError::from_command("configure domain adapter", e.code, e.message)
            })
    }
    fn register_entrypoint_policy(
        &self,
        policy: crate::ProjectEntrypointPolicy,
    ) -> Result<(), ProjectSessionPortError> {
        self.resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "register entrypoint policy",
                    "unmanaged project has no entrypoint state",
                )
            })?
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "register entrypoint policy",
                    "resource session is busy",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "register entrypoint policy",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?
            .register_entrypoint_policy(policy)
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "register entrypoint policy",
                    error.code,
                    error.message,
                )
            })
    }

    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    crate::ProjectSessionErrorCode::Unsupported,
                    "list adapter domains",
                    "current project authority is unavailable",
                )
            })?
            .lock()
            .map(|resource| resource.domain_adapter_names())
            .map_err(|_| {
                ProjectSessionPortError::new(
                    crate::ProjectSessionErrorCode::FaultedSession,
                    "list adapter domains",
                    "resource session poisoned",
                )
            })
    }

    fn register_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn crate::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        DesktopProjectSession::register_domain_adapter(self, adapter)
            .map_err(|error| desktop_port_error("register adapter", error))
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(DesktopProjectSession::registered_domain_adapter_count(self))
    }
}

impl ProjectSessionCommandPort for DesktopProjectSession {
    #[cfg(feature = "memory-first-authoring")]
    fn accept_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async move {
            let mut resource = self.import_resource("accept session edit", false)?;
            let request = crate::ProjectSessionEditRequest {
                command: ProjectCommandRequest {
                    command_id,
                    expected_revision: expected_published_revision,
                    principal: self.principal.clone(),
                    label,
                    merge_key: None,
                    dry_run: false,
                    command,
                },
                expected: expected_edit,
            };
            Ok(pollster::block_on(resource.accept_in_session(&request)))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn accept_prepared_session_edit(
        &self,
        plan: crate::ProjectPreparedCommand,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async move {
            let plan = plan.into_local()?;
            if plan.request.principal != self.principal {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "accept prepared session edit",
                    "plan principal differs from this session",
                ));
            }
            let mut resource = self.import_resource("accept prepared session edit", true)?;
            Ok(pollster::block_on(
                resource.accept_prepared_in_session(plan, expected_edit),
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_edit(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionEdit> {
        Box::pin(async move {
            let resource = self.import_resource("prepare session edit", true)?;
            let request = crate::ProjectSessionEditRequest {
                command: ProjectCommandRequest {
                    command_id,
                    command,
                    label,
                    expected_revision: expected_published_revision,
                    principal: self.principal.clone(),
                    merge_key: None,
                    dry_run: false,
                },
                expected: expected_edit,
            };
            pollster::block_on(resource.prepare_session_edit(&request)).map_err(|error| {
                ProjectSessionPortError::from_command(
                    "prepare session edit",
                    error.code,
                    error.message,
                )
            })
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn apply_prepared_session_edit(
        &self,
        plan: crate::ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async move {
            if plan.principal() != &self.principal {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "apply prepared session edit",
                    "review principal differs from this provider",
                ));
            }
            let mut resource = self.import_resource("apply prepared session edit", true)?;
            Ok(pollster::block_on(
                resource.apply_prepared_session_edit(plan),
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save(
        &self,
        command_id: ProjectCommandId,
        asset: Option<db::AssetId>,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionSave> {
        self.prepare_session_save_scoped(
            command_id,
            asset.map_or(
                crate::ProjectSessionSaveScope::Project,
                crate::ProjectSessionSaveScope::Document,
            ),
            label,
            expected_published_revision,
            expected_edit,
        )
    }

    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save_scoped(
        &self,
        command_id: ProjectCommandId,
        scope: crate::ProjectSessionSaveScope,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionSave> {
        Box::pin(async move {
            let resource = self.import_resource("prepare session save", false)?;
            let reconcile = resource.session_save_needs_reconciliation();
            drop(resource);
            if !reconcile {
                self.ensure_discovery_write_ready()
                    .map_err(|e| desktop_port_error("prepare session save", e))?;
            }
            let resource = self.import_resource("prepare session save", false)?;
            let request = ProjectCommandRequest {
                command_id,
                expected_revision: expected_published_revision,
                principal: self.principal.clone(),
                label: label.clone(),
                merge_key: None,
                dry_run: false,
                command: match scope {
                    crate::ProjectSessionSaveScope::Project => ProjectCommand::SaveAll,
                    crate::ProjectSessionSaveScope::Document(asset) => {
                        ProjectCommand::CommitWorkingCopy {
                            asset,
                            message: label,
                        }
                    }
                    crate::ProjectSessionSaveScope::Settings => ProjectCommand::SaveSettings,
                },
            };
            pollster::block_on(resource.prepare_session_save(&request, expected_edit)).map_err(
                |e| {
                    ProjectSessionPortError::from_command("prepare session save", e.code, e.message)
                },
            )
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn apply_prepared_session_save(
        &self,
        plan: crate::ProjectPreparedSessionSave,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async move {
            if plan.principal() != &self.principal {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "apply prepared session save",
                    "save plan principal differs",
                ));
            }
            if !plan.is_reconciliation() {
                self.ensure_discovery_write_ready()
                    .map_err(|e| desktop_port_error("apply prepared session save", e))?;
            }
            let frozen = {
                let mut resource = self.import_resource("apply prepared session save", false)?;
                if let Err(error) = pollster::block_on(resource.check_reviewed_save_head(&plan)) {
                    return Err(ProjectSessionPortError::from_command(
                        "apply prepared session save",
                        error.code,
                        error.message,
                    ));
                }
                match resource.freeze_prepared_session_save(plan) {
                    Ok(frozen) => frozen,
                    Err(result) => return Ok(result),
                }
            };
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|error| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::StorageUnavailable,
                        "apply prepared session save",
                        error.to_string(),
                    )
                })?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self.import_resource("apply prepared session save", false)?;
            let result = resource.complete_session_save(completed);
            if result.command.status == crate::ProjectCommandStatus::Applied {
                self.external
                    .lock()
                    .map_err(|_| {
                        desktop_port_error(
                            "apply prepared session save",
                            DesktopProjectCommandError::Poisoned,
                        )
                    })?
                    .acknowledge(
                        resource
                            .last_publication()
                            .expect("reviewed save published"),
                    );
            }
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn save_all_session_edits(
        &self,
        command_id: ProjectCommandId,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        self.save_all_session_edits_with_history(
            command_id,
            label,
            expected_published_revision,
            expected_edit,
            crate::ProjectSessionSaveHistory::Checkpoint,
        )
    }

    #[cfg(feature = "memory-first-authoring")]
    fn save_all_session_edits_with_history(
        &self,
        command_id: ProjectCommandId,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async move {
            let reconcile = {
                let resource = self.import_resource("save all session edits", false)?;
                if resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save all session edits",
                        "another frozen save is active",
                    ));
                }
                resource.session_save_needs_reconciliation()
            };
            // Our own uncertain Head can look external to the watcher. Only the
            // original frozen request can reconcile; its exact old/new Head is checked.
            if !reconcile {
                self.ensure_discovery_write_ready()
                    .map_err(|error| desktop_port_error("save all session edits", error))?;
            }
            let request = ProjectCommandRequest {
                command_id,
                expected_revision: expected_published_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::SaveAll,
            };
            let frozen = {
                let mut resource = self.import_resource("save all session edits", false)?;
                if resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save all session edits",
                        "another frozen save is active",
                    ));
                }
                match resource.freeze_session_save_with_history(&request, expected_edit, history) {
                    Err(result) => return Ok(result),
                    Ok(None) => {
                        let result = pollster::block_on(
                            resource.save_all_in_session(&request, expected_edit),
                        );
                        if result.command.status == crate::ProjectCommandStatus::Applied {
                            self.external
                                .lock()
                                .map_err(|_| {
                                    desktop_port_error(
                                        "save all session edits",
                                        DesktopProjectCommandError::Poisoned,
                                    )
                                })?
                                .acknowledge(
                                    resource.last_publication().expect("save published receipt"),
                                );
                        }
                        return Ok(result);
                    }
                    Ok(Some(frozen)) => frozen,
                }
            };
            // Same mounted authority as recovery flush, while the Session remains available.
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|error| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::StorageUnavailable,
                        "save all session edits",
                        error.to_string(),
                    )
                })?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self.import_resource("save all session edits", false)?;
            let result = resource.complete_session_save(completed);
            if result.command.status == crate::ProjectCommandStatus::Applied {
                self.external
                    .lock()
                    .map_err(|_| {
                        desktop_port_error(
                            "save all session edits",
                            DesktopProjectCommandError::Poisoned,
                        )
                    })?
                    .acknowledge(resource.last_publication().expect("save published receipt"));
            }
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn save_document_session_edits(
        &self,
        command_id: ProjectCommandId,
        asset: db::AssetId,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async move {
            let reconcile = {
                let resource = self.import_resource("save document session edits", false)?;
                if resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save document session edits",
                        "another frozen save is active",
                    ));
                }
                resource.session_save_needs_reconciliation()
            };
            // Our own uncertain Head can look external to the watcher. Only the
            // original frozen request can reconcile; its exact old/new Head is checked.
            if !reconcile {
                self.ensure_discovery_write_ready()
                    .map_err(|error| desktop_port_error("save document session edits", error))?;
            }
            let request = ProjectCommandRequest {
                command_id,
                expected_revision: expected_published_revision,
                principal: self.principal.clone(),
                label: label.clone(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: label,
                },
            };
            let frozen = {
                let mut resource = self.import_resource("save document session edits", false)?;
                if resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save document session edits",
                        "another frozen save is active",
                    ));
                }
                match resource.freeze_session_save(&request, expected_edit) {
                    Err(result) => return Ok(result),
                    Ok(None) => {
                        let result = pollster::block_on(
                            resource.save_all_in_session(&request, expected_edit),
                        );
                        if result.command.status == crate::ProjectCommandStatus::Applied {
                            self.external
                                .lock()
                                .map_err(|_| {
                                    desktop_port_error(
                                        "save document session edits",
                                        DesktopProjectCommandError::Poisoned,
                                    )
                                })?
                                .acknowledge(
                                    resource.last_publication().expect("save published receipt"),
                                );
                        }
                        return Ok(result);
                    }
                    Ok(Some(frozen)) => frozen,
                }
            };
            // Same mounted authority as recovery flush, while the Session remains available.
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|error| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::StorageUnavailable,
                        "save document session edits",
                        error.to_string(),
                    )
                })?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self.import_resource("save document session edits", false)?;
            let result = resource.complete_session_save(completed);
            if result.command.status == crate::ProjectCommandStatus::Applied {
                self.external
                    .lock()
                    .map_err(|_| {
                        desktop_port_error(
                            "save document session edits",
                            DesktopProjectCommandError::Poisoned,
                        )
                    })?
                    .acknowledge(resource.last_publication().expect("save published receipt"));
            }
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        Box::pin(async move {
            let (snapshot, already_synced) = {
                let resource = self.import_resource("flush session recovery", false)?;
                (
                    resource.freeze_recovery_batch().map_err(|error| {
                        crate::session_port::recovery_port_error("flush session recovery", error)
                    })?,
                    resource.recovery_synced_seq(),
                )
            };
            let Some(snapshot) = snapshot else {
                return Ok(already_synced);
            };
            let prepared = snapshot.prepare().map_err(|error| {
                crate::session_port::recovery_port_error("flush session recovery", error)
            })?;
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error.into())
                })?;
            prepared.persist(&storage).await.map_err(|error| {
                crate::session_port::recovery_port_error("flush session recovery", error)
            })?;
            self.import_resource("flush session recovery", false)?
                .ack_recovery_batch(prepared)
                .map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error)
                })
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn restore_session_recovery(
        &self,
        paths: Vec<cell_storage::VirtualPath>,
    ) -> ProjectSessionFuture<'_, crate::session_recovery::RecoveryRestoreReport> {
        Box::pin(async move {
            self.ensure_discovery_write_ready()
                .map_err(|error| desktop_port_error("restore session recovery", error))?;
            let mut resource = self.import_resource("restore session recovery", false)?;
            pollster::block_on(resource.restore_recovery_segments(&self.principal, &paths)).map_err(
                |error| crate::session_port::recovery_port_error("restore session recovery", error),
            )
        })
    }
    fn begin_import(
        &self,
        budget: crate::ImportBudget,
        expected_revision: ProjectRevision,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ImportRun> {
        Box::pin(async move {
            let mut resource = self.import_resource("begin import", true)?;
            pollster::block_on(resource.begin_import(
                &self.principal,
                expected_revision,
                budget,
                &context,
            ))
            .map_err(|e| desktop_port_error("begin import", e.into()))
        })
    }
    fn stage_import_blob<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        bytes: &'a [u8],
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, crate::StagedBlob> {
        Box::pin(async move {
            let mut resource = self.import_resource("stage import blob", true)?;
            pollster::block_on(resource.stage_import_blob(run, &self.principal, bytes, &context))
                .map_err(|e| desktop_port_error("stage import blob", e.into()))
        })
    }
    fn seal_import<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, crate::SealedImport> {
        Box::pin(async move {
            let mut resource = self.import_resource("seal import", true)?;
            pollster::block_on(resource.seal_import(run, &self.principal, &context))
                .map_err(|e| desktop_port_error("seal import", e.into()))
        })
    }
    fn cancel_import<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            let mut resource = self.import_resource("cancel import", false)?;
            pollster::block_on(resource.cancel_import(run, &self.principal, &context))
                .map_err(|e| desktop_port_error("cancel import", e.into()))
        })
    }
    fn prepare_import_graph(
        &self,
        seal: crate::SealedImport,
        graph: crate::ImportCandidateGraph,
        destination: ProjectEntryRef,
        label: String,
        expected_revision: ProjectRevision,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        Box::pin(async move {
            let resource = self.import_resource("prepare import graph", true)?;
            let request = ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ImportResourceGraph { destination },
            };
            pollster::block_on(resource.prepare_import_graph(&request, seal, graph, &context))
                .map(crate::ProjectPreparedCommand::local)
                .map_err(|e| {
                    ProjectSessionPortError::from_command("prepare import graph", e.code, e.message)
                })
        })
    }

    fn prepare_command(
        &self,
        command: ProjectCommand,
        label: String,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        Box::pin(async move {
            self.ensure_settings_write_ready(&command)
                .map_err(|e| desktop_port_error("prepare command", e))?;
            let resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    desktop_port_error("prepare command", DesktopProjectCommandError::ReadOnly)
                })?
                .lock()
                .map_err(|_| {
                    desktop_port_error("prepare command", DesktopProjectCommandError::Poisoned)
                })?;
            let request = ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command,
            };
            pollster::block_on(resource.prepare_command(&request))
                .map(crate::ProjectPreparedCommand::local)
                .map_err(|e| {
                    ProjectSessionPortError::from_command("prepare command", e.code, e.message)
                })
        })
    }
    fn apply_prepared(
        &self,
        plan: crate::ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            let plan = plan.into_local()?;
            self.ensure_settings_write_ready(&plan.request.command)
                .map_err(|e| desktop_port_error("apply prepared command", e))?;
            if plan.request.principal != self.principal {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "apply prepared command",
                    "plan principal differs from this session",
                ));
            }
            let mut resource = self
                .resource
                .as_ref()
                .ok_or_else(|| {
                    desktop_port_error(
                        "apply prepared command",
                        DesktopProjectCommandError::ReadOnly,
                    )
                })?
                .lock()
                .map_err(|_| {
                    desktop_port_error(
                        "apply prepared command",
                        DesktopProjectCommandError::Poisoned,
                    )
                })?;
            let result = pollster::block_on(resource.apply_prepared(plan));
            if result.status == crate::ProjectCommandStatus::Applied {
                self.external
                    .lock()
                    .map_err(|_| {
                        desktop_port_error(
                            "apply prepared command",
                            DesktopProjectCommandError::Poisoned,
                        )
                    })?
                    .acknowledge(resource.last_publication().expect("applied publication"));
            }
            Ok(result)
        })
    }

    fn execute_command_at_revision(
        &self,
        command: ProjectCommand,
        label: String,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            DesktopProjectSession::execute_command_at_revision(
                self,
                command,
                label,
                expected_revision,
            )
            .map_err(|error| desktop_port_error("execute command at revision", error))
        })
    }

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async move {
            DesktopProjectSession::execute_command(self, command, label)
                .map_err(|error| desktop_port_error("execute command", error))
        })
    }
}

impl ProjectSessionExternalPort for DesktopProjectSession {
    fn poll_external_changes(
        &self,
    ) -> Result<ProjectSessionExternalState, ProjectSessionPortError> {
        DesktopProjectSession::poll_external_changes(self)
            .map(|state| match state {
                ProjectExternalChangeState::Unchanged => ProjectSessionExternalState::Unchanged,
                ProjectExternalChangeState::ReloadAvailable { paths } => {
                    ProjectSessionExternalState::ReloadAvailable {
                        paths: paths.into_iter().map(|path| path.to_string()).collect(),
                    }
                }
                ProjectExternalChangeState::Conflict { paths } => {
                    ProjectSessionExternalState::Conflict {
                        paths: paths.into_iter().map(|path| path.to_string()).collect(),
                    }
                }
            })
            .map_err(|error| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "poll external changes",
                    error.to_string(),
                )
            })
    }

    fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, crate::ExternalChangePlan> {
        Box::pin(async move {
            DesktopProjectSession::prepare_external_changes(self)
                .map_err(|error| desktop_port_error("prepare external changes", error))
        })
    }
    fn apply_external_changes(
        &self,
        plan: crate::ExternalChangePlan,
        resolutions: std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            DesktopProjectSession::apply_external_changes(self, plan, &resolutions)
                .map_err(|error| desktop_port_error("apply external changes", error))
        })
    }

    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            DesktopProjectSession::reload_external_changes(self)
                .map_err(|error| desktop_port_error("reload external changes", error))
        })
    }
}

fn desktop_port_error(
    operation: &'static str,
    error: DesktopProjectCommandError,
) -> ProjectSessionPortError {
    match error {
        DesktopProjectCommandError::LeaseUnhealthy(message) => ProjectSessionPortError::new(
            ProjectSessionErrorCode::FaultedSession,
            operation,
            message,
        ),
        DesktopProjectCommandError::ReadOnly => ProjectSessionPortError::new(
            ProjectSessionErrorCode::ReadOnly,
            operation,
            "project session is read-only",
        ),
        DesktopProjectCommandError::Poisoned => ProjectSessionPortError::new(
            ProjectSessionErrorCode::Internal,
            operation,
            "project session state lock is poisoned",
        ),
        DesktopProjectCommandError::Command(error) => {
            ProjectSessionPortError::from_command(operation, error.code, error.message)
        }
        DesktopProjectCommandError::External(error) => ProjectSessionPortError::new(
            ProjectSessionErrorCode::StorageUnavailable,
            operation,
            error.to_string(),
        ),
        DesktopProjectCommandError::ExternalChangesPending(state) => ProjectSessionPortError::new(
            ProjectSessionErrorCode::ExternalConflict,
            operation,
            format!("external project changes require resolution: {state:?}"),
        ),
        DesktopProjectCommandError::ResourceSession(error) => {
            let code = match &error {
                ProjectResourceSessionError::Command(error) => {
                    return ProjectSessionPortError::from_command(
                        operation,
                        error.code,
                        error.message.clone(),
                    );
                }
                ProjectResourceSessionError::Storage(error)
                | ProjectResourceSessionError::Commit(crate::ProjectCommitError::Storage(error)) => {
                    return crate::session_port::storage_port_error(operation, error);
                }
                ProjectResourceSessionError::DirtyExternalReload => {
                    ProjectSessionErrorCode::ExternalConflict
                }
                ProjectResourceSessionError::UnsupportedSchema { .. }
                | ProjectResourceSessionError::AtomicReplaceRequired => {
                    ProjectSessionErrorCode::Unsupported
                }
                ProjectResourceSessionError::Commit(_)
                | ProjectResourceSessionError::Json(_)
                | ProjectResourceSessionError::Operation(_)
                | ProjectResourceSessionError::DeltaJournalProtocol(_) => {
                    ProjectSessionErrorCode::Internal
                }
                ProjectResourceSessionError::DeltaJournal(_) => {
                    ProjectSessionErrorCode::StorageUnavailable
                }
            };
            ProjectSessionPortError::new(code, operation, error.to_string())
        }
    }
}

impl DesktopProjectSession {
    fn import_resource(
        &self,
        operation: &'static str,
        check_external: bool,
    ) -> Result<
        std::sync::MutexGuard<'_, ProjectResourceSession<DesktopFsStorage>>,
        ProjectSessionPortError,
    > {
        if check_external {
            self.ensure_discovery_write_ready()
                .map_err(|e| desktop_port_error(operation, e))?;
        } else {
            if self.access_mode == ProjectAccessMode::ReadOnly {
                return Err(desktop_port_error(
                    operation,
                    DesktopProjectCommandError::ReadOnly,
                ));
            }
            if let Some(message) = self
                ._lease
                .as_ref()
                .and_then(ProjectWriteLease::health_error)
            {
                return Err(desktop_port_error(
                    operation,
                    DesktopProjectCommandError::LeaseUnhealthy(message),
                ));
            }
        }
        self.resource
            .as_ref()
            .ok_or_else(|| desktop_port_error(operation, DesktopProjectCommandError::ReadOnly))?
            .lock()
            .map_err(|_| desktop_port_error(operation, DesktopProjectCommandError::Poisoned))
    }
    fn ensure_discovery_write_ready(&self) -> Result<(), DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self
            ._lease
            .as_ref()
            .and_then(ProjectWriteLease::health_error)
        {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let external = self.poll_external_changes()?;
        if external != ProjectExternalChangeState::Unchanged {
            return Err(DesktopProjectCommandError::ExternalChangesPending(external));
        }
        Ok(())
    }

    fn ensure_settings_write_ready(
        &self,
        command: &ProjectCommand,
    ) -> Result<(), DesktopProjectCommandError> {
        if !matches!(command, ProjectCommand::RefreshProjectSettings { .. }) {
            return self.ensure_discovery_write_ready();
        }
        // Only the exact Manifest candidate may pass. Unrelated external files remain blocked.
        let resource = self
            .import_resource("project settings", false)
            .map_err(|e| {
                DesktopProjectCommandError::Command(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::PermissionDenied,
                    e.to_string(),
                ))
            })?;
        let pending = self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .poll(resource.has_uncommitted_changes())?;
        match &pending {
            ProjectExternalChangeState::Unchanged => Ok(()),
            ProjectExternalChangeState::ReloadAvailable { paths }
            | ProjectExternalChangeState::Conflict { paths }
                if paths.iter().all(|p| p == "project.json") =>
            {
                Ok(())
            }
            _ => Err(DesktopProjectCommandError::ExternalChangesPending(pending)),
        }
    }

    pub async fn open(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
    ) -> Result<Self, DesktopProjectOpenError> {
        let mut workspace = ProjectWorkspace::open(root.as_ref())?;
        let before_manifest = std::fs::read(workspace.layout().manifest_path())?;
        let preflight_storage = DesktopFsStorage::builder()
            .mount_read_only(StorageScheme::Project, workspace.layout().root())
            .build()?;
        crate::managed::preflight(&preflight_storage)
            .await
            .map_err(ProjectResourceSessionError::from)?;
        let before_head = std::fs::read(
            workspace
                .layout()
                .root()
                .join(crate::publication::PROJECT_HEAD_PATH),
        )?;
        let lease = match access_mode {
            ProjectAccessMode::ReadOnly => None,
            ProjectAccessMode::Writable => Some(ProjectWriteLease::acquire(
                workspace.layout(),
                workspace.manifest().project_id,
            )?),
        };
        let root_storage = match access_mode {
            ProjectAccessMode::Writable => DesktopFsStorage::builder()
                .mount(StorageScheme::Project, workspace.layout().root())
                .build()?,
            ProjectAccessMode::ReadOnly => DesktopFsStorage::builder()
                .mount_read_only(StorageScheme::Project, workspace.layout().root())
                .build()?,
        };
        // Revalidate after lease acquisition; replacement cannot become a recovery write.
        workspace = ProjectWorkspace::open(root.as_ref())?;
        crate::managed::preflight(&root_storage)
            .await
            .map_err(ProjectResourceSessionError::from)?;
        if std::fs::read(workspace.layout().manifest_path())? != before_manifest
            || std::fs::read(
                workspace
                    .layout()
                    .root()
                    .join(crate::publication::PROJECT_HEAD_PATH),
            )? != before_head
        {
            return Err(
                ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::RevisionConflict,
                    "project changed while acquiring writer lease",
                ))
                .into(),
            );
        }
        if access_mode == ProjectAccessMode::Writable {
            crate::managed::recover(&root_storage)
                .await
                .map_err(ProjectResourceSessionError::from)?;
            workspace = ProjectWorkspace::open(root.as_ref())?;
        }
        let storage = DesktopFsStorage::builder()
            .mount_read_only(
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
        let principal = local_principal(workspace.manifest().project_id, "desktop");
        let mut authority =
            ProjectResourceSession::open_with_system_ids(root_storage, access_mode).await?;
        if access_mode == ProjectAccessMode::Writable {
            let mut authorized_catalog = authority.state().catalog.clone();
            bootstrap_local_permissions(&mut authorized_catalog, &principal, "desktop")?;
            authority
                .replace_policies_from_trusted_host(authorized_catalog.policies)
                .await?;
        }
        let resource = Some(Mutex::new(authority));
        let mut core = ProjectSessionCore::new(
            workspace.manifest().project_id,
            workspace.manifest().name.clone(),
        );
        core.set_state(match access_mode {
            ProjectAccessMode::ReadOnly => crate::ProjectSessionState::ReadOnly,
            ProjectAccessMode::Writable => crate::ProjectSessionState::Writable,
        });
        let explorer = {
            let authority = resource
                .as_ref()
                .expect("current project authority")
                .lock()
                .expect("new resource mutex");
            project_explorer_snapshot_from_resource_state(
                workspace.manifest(),
                authority.state(),
                authority.revision(),
                access_mode == ProjectAccessMode::ReadOnly,
            )
        };
        let snapshot = core.snapshot_with_entries(explorer.entries.clone());
        let canonical_root = workspace.layout().root().canonicalize()?;
        let mut external = DesktopProjectWatcher::new(&canonical_root)?;
        if let Some(resource) = &resource {
            external.initialize_from_publication(
                resource
                    .lock()
                    .expect("new resource mutex")
                    .last_publication()
                    .expect("opened resource publication"),
            );
        }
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
                    self.access_mode == ProjectAccessMode::ReadOnly,
                )
            },
        )
    }

    pub fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
        self.resource.as_ref().map_or_else(
            || {
                project_browser_snapshot(
                    &self.manifest,
                    &self.catalog,
                    ProjectRevision::INITIAL,
                    true,
                    location,
                )
            },
            |resource| {
                let resource = resource.lock().expect("project resource session poisoned");
                project_browser_snapshot_from_resource_state(
                    &self.manifest,
                    resource.state(),
                    resource.revision(),
                    self.access_mode == ProjectAccessMode::ReadOnly,
                    location,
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

    /// Current typed-editor input: working copy first, then saved Blob, then initial document.
    /// This read never creates a working copy. Saved-only/initial documents use revision 0.
    /// Available to managed read-only sessions when their domain adapter is registered.
    pub fn read_domain_document(
        &self,
        asset: db::AssetId,
    ) -> Result<crate::ProjectWorkingCopy, ProjectSessionPortError> {
        let resource = self
            .resource
            .as_ref()
            .ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Unsupported,
                    "read domain document",
                    "unmanaged project has no domain state",
                )
            })?
            .lock()
            .map_err(|_| {
                desktop_port_error("read domain document", DesktopProjectCommandError::Poisoned)
            })?;
        pollster::block_on(resource.read_domain_document(&self.principal, asset)).map_err(|error| {
            ProjectSessionPortError::from_command("read domain document", error.code, error.message)
        })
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
        self.execute_bound_command(command, label, merge_key, None)
    }

    pub fn execute_command_at_revision(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        expected_revision: ProjectRevision,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        self.execute_bound_command(command, label, None, Some(expected_revision))
    }

    fn execute_bound_command(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        merge_key: Option<String>,
        expected_revision: Option<ProjectRevision>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self
            ._lease
            .as_ref()
            .and_then(ProjectWriteLease::health_error)
        {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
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
        let settings_only = matches!(command, ProjectCommand::RefreshProjectSettings { .. })
            && match &external_state {
                ProjectExternalChangeState::ReloadAvailable { paths }
                | ProjectExternalChangeState::Conflict { paths } => {
                    paths.iter().all(|p| p == "project.json")
                }
                ProjectExternalChangeState::Unchanged => true,
            };
        if external_state != ProjectExternalChangeState::Unchanged && !settings_only {
            return Err(DesktopProjectCommandError::ExternalChangesPending(
                external_state,
            ));
        }
        drop(external);
        let request = ProjectCommandRequest {
            command_id,
            expected_revision: expected_revision.unwrap_or_else(|| resource.revision()),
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
                .acknowledge(
                    resource
                        .last_publication()
                        .expect("applied command published images"),
                );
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

    pub fn prepare_external_changes(
        &self,
    ) -> Result<crate::ExternalChangePlan, DesktopProjectCommandError> {
        let pending = self.poll_external_changes()?;
        let paths = match pending {
            ProjectExternalChangeState::Unchanged => Vec::new(),
            ProjectExternalChangeState::ReloadAvailable { paths }
            | ProjectExternalChangeState::Conflict { paths } => paths,
        };
        let resource = self
            .resource
            .as_ref()
            .ok_or(DesktopProjectCommandError::ReadOnly)?
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        pollster::block_on(resource.prepare_external_changes(self.principal.clone(), &paths))
            .map_err(DesktopProjectCommandError::Command)
    }

    pub fn apply_external_changes(
        &self,
        plan: crate::ExternalChangePlan,
        resolutions: &std::collections::BTreeMap<String, crate::ExternalChangeResolution>,
    ) -> Result<ProjectCommandResult, DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self
            ._lease
            .as_ref()
            .and_then(ProjectWriteLease::health_error)
        {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let mut resource = self
            .resource
            .as_ref()
            .ok_or(DesktopProjectCommandError::ReadOnly)?
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        let result = pollster::block_on(resource.apply_external_changes(plan, resolutions));
        if result.status == crate::ProjectCommandStatus::Applied {
            self.external
                .lock()
                .map_err(|_| DesktopProjectCommandError::Poisoned)?
                .acknowledge(
                    resource
                        .last_publication()
                        .expect("external resolution published"),
                );
        }
        Ok(result)
    }

    pub fn reload_external_changes(&self) -> Result<(), DesktopProjectCommandError> {
        let pending = self.poll_external_changes()?;
        let paths = match &pending {
            ProjectExternalChangeState::Unchanged => &[][..],
            ProjectExternalChangeState::ReloadAvailable { paths }
            | ProjectExternalChangeState::Conflict { paths } => paths.as_slice(),
        };
        if paths == ["project.json"] {
            let query = crate::ProjectSettingsQuery {
                project: self.manifest.project_id,
                expected_revision: self.revision(),
            };
            let view =
                pollster::block_on(ProjectSessionQueryPort::query_project_settings(self, query))
                    .map_err(|e| {
                        DesktopProjectCommandError::Command(crate::ProjectCommandError::new(
                            crate::ProjectErrorCode::InvalidRequest,
                            e.to_string(),
                        ))
                    })?;
            let result = self.execute_command_at_revision(
                ProjectCommand::RefreshProjectSettings {
                    expected_manifest: view.manifest_hash,
                },
                "载入文件项目设置",
                view.revision,
            )?;
            if result.status != crate::ProjectCommandStatus::Applied {
                let diagnostic = result.diagnostics.first().ok_or_else(|| {
                    DesktopProjectCommandError::ExternalChangesPending(pending.clone())
                })?;
                return Err(DesktopProjectCommandError::Command(
                    crate::ProjectCommandError::new(diagnostic.code, diagnostic.message.clone()),
                ));
            }
            return Ok(());
        }
        if paths.iter().any(|path| path.starts_with("Content/")) {
            let plan = self.prepare_external_changes()?;
            // Reload receives valid clean updates only. Creation, deletion, and dirty conflict
            // require a reviewed plan and explicit per-path resolutions.
            if plan.entries().iter().any(|entry| {
                entry.dirty
                    || entry.diagnostic.is_some()
                    || entry.kind != crate::ExternalChangeKind::Updated
            }) {
                return Err(DesktopProjectCommandError::ExternalChangesPending(pending));
            }
            let resolutions = plan
                .entries()
                .iter()
                .map(|entry| {
                    (
                        entry.path.clone(),
                        crate::ExternalChangeResolution::AcceptExternal,
                    )
                })
                .collect();
            let result = self.apply_external_changes(plan, &resolutions)?;
            if result.status != crate::ProjectCommandStatus::Applied {
                let diagnostic = &result.diagnostics[0];
                return Err(DesktopProjectCommandError::Command(
                    crate::ProjectCommandError::new(diagnostic.code, &diagnostic.message),
                ));
            }
            return Ok(());
        }
        if paths
            .iter()
            .any(|path| path != crate::publication::PROJECT_HEAD_PATH)
        {
            return Err(DesktopProjectCommandError::ExternalChangesPending(pending));
        }
        let resource = self
            .resource
            .as_ref()
            .ok_or(DesktopProjectCommandError::ReadOnly)?;
        let mut resource = resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        pollster::block_on(resource.reload_from_storage())?;
        let mut external = self
            .external
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?;
        external.acknowledge(resource.last_publication().expect("reloaded publication"));
        let remaining = external.poll(resource.has_uncommitted_changes())?;
        if remaining != ProjectExternalChangeState::Unchanged {
            return Err(DesktopProjectCommandError::ExternalChangesPending(
                remaining,
            ));
        }
        Ok(())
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "asset_view_authorization_desktop_tests.rs"]
mod asset_view_authorization_desktop_tests;
