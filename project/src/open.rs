#[cfg(feature = "memory-first-authoring")]
pub(crate) mod post_save_gc;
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

impl ProjectSessionQueryPort for DesktopProjectSession {
    #[cfg(feature = "resource-mutex-test-support")]
    fn hold_resource_mutex_for_test(
        &self,
        token: &crate::ProjectResourceMutexTestToken,
    ) -> Result<(), ProjectSessionPortError> {
        if token.project() != self.manifest.project_id {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "resource mutex test barrier",
                "barrier belongs to another project",
            ));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let _resource_guard = loop {
            match self.resource.try_lock() {
                Ok(guard) => break guard,
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Internal,
                        "resource mutex test barrier",
                        "poisoned resource mutex",
                    ));
                }
                Err(std::sync::TryLockError::WouldBlock)
                    if std::time::Instant::now() < deadline =>
                {
                    std::thread::yield_now()
                }
                Err(_) => {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "resource mutex test barrier",
                        "real resource guard did not become available before deadline",
                    ));
                }
            }
        };
        // The real private guard stays alive through the handshake. No resource
        // reference, write closure, authorization or fabricated Busy is exposed.
        token.hold_entered()
    }
    fn query_effective_capabilities(
        &self,
        query: crate::ProjectEffectiveCapabilitiesQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEffectiveCapabilities> {
        Box::pin(async move {
            let operation = "query effective authoring capabilities";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            resource.read_authority_receipt().await.map_err(|error| {
                desktop_port_error(
                    operation,
                    DesktopProjectCommandError::ResourceSession(error),
                )
            })?;
            let result = resource
                .query_effective_capabilities(&self.principal, &query)
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
            resource.read_authority_receipt().await.map_err(|error| {
                desktop_port_error(
                    operation,
                    DesktopProjectCommandError::ResourceSession(error),
                )
            })?;
            Ok(result)
        })
    }

    fn capture_resource_package_source(
        &self,
        project: db::ProjectId,
        revision: ProjectRevision,
        cursor: Option<crate::ProjectEditCursor>,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ResourcePackageSourceHead> {
        Box::pin(async move {
            let operation = "capture resource package source";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            pollster::block_on(resource.capture_resource_package_source(
                &self.principal,
                project,
                revision,
                cursor,
                &context,
            ))
        })
    }
    fn verify_resource_package_source(
        &self,
        source: &crate::ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        let operation = "verify resource package source";
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                operation,
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => {
                desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
            }
        })?;
        resource.verify_resource_package_source(&self.principal, source)
    }
    #[cfg(feature = "memory-first-authoring")]
    fn query_command_result(
        &self,
        query: &crate::ProjectCommandResultQuery,
        context: &cell_storage::OperationContext,
    ) -> Result<crate::ProjectCommandResultState, ProjectSessionPortError> {
        let operation = "query original command result";
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                operation,
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => {
                desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
            }
        })?;
        resource
            .query_command_result(&self.principal, query, context)
            .map_err(|error| {
                ProjectSessionPortError::from_command(operation, error.code, error.message)
            })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn command_result_availability(
        &self,
        command_id: crate::ProjectCommandId,
        context: &cell_storage::OperationContext,
    ) -> Result<crate::ProjectCommandResultAvailability, ProjectSessionPortError> {
        let operation = "authorize original command result";
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                operation,
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => {
                desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
            }
        })?;
        resource
            .command_result_availability(&self.principal, command_id, context)
            .map_err(|error| {
                ProjectSessionPortError::from_command(operation, error.code, error.message)
            })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn prepared_session_edit_outcome<'a>(
        &'a self,
        ticket: &'a crate::ProjectPreparedOutcomeTicket,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'a, Option<crate::ProjectSessionEditResult>> {
        Box::pin(async move {
            let operation = "prepared session edit outcome";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            resource
                .prepared_session_edit_outcome(&self.principal, ticket, expected_edit)
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))
        })
    }

    fn supports_local_paths(&self) -> bool {
        true
    }

    fn query_local_project_root(
        &self,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, std::path::PathBuf> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "query local project root",
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "query local project root",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            pollster::block_on(resource.authorize_local_location(
                &self.principal,
                project,
                expected_revision,
            ))
            .map_err(|e| {
                ProjectSessionPortError::from_command("query local project root", e.code, e.message)
            })?;
            Ok(self.root.clone())
        })
    }

    fn prepared_command_outcome<'a>(
        &'a self,
        ticket: &'a crate::ProjectPreparedOutcomeTicket,
    ) -> ProjectSessionFuture<'a, crate::ProjectPreparedCommandOutcome> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "prepared command outcome",
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "prepared command outcome",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            resource
                .prepared_command_outcome(&self.principal, ticket)
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "prepared command outcome",
                        error.code,
                        error.message,
                    )
                })
        })
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "query unsaved author changes",
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                "query unsaved author changes",
                DesktopProjectCommandError::Poisoned,
            ),
        })?;
        Ok(resource.has_dirty_author_copies())
    }

    fn query_project_settings(
        &self,
        query: crate::ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsView> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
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
    fn query_project_settings_source(
        &self,
        query: crate::ProjectSettingsSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsSourceView> {
        Box::pin(async move {
            let operation = "query project settings source";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            resource
                .query_project_settings_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })
        })
    }
    fn query_project_folders_source(
        &self,
        query: crate::ProjectFoldersSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectFoldersSourceView> {
        Box::pin(async move {
            let operation = "query project folders source";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            resource
                .query_project_folders_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })
        })
    }
    fn query_project_resource_archive_source(
        &self,
        query: crate::ProjectResourceArchiveSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceArchiveSourceView> {
        Box::pin(async move {
            let operation = "query project resource archive source";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            resource
                .query_project_resource_archive_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })
        })
    }
    fn query_project_asset_paths_source(
        &self,
        query: crate::ProjectAssetPathsSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPathsSourceView> {
        Box::pin(async move {
            let operation = "query project asset paths source";
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error(operation, DesktopProjectCommandError::Poisoned)
                }
            })?;
            resource
                .query_project_asset_paths_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })
        })
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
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
    fn authorize_resource_archive_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "authorize resource archive asset views",
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                "authorize resource archive asset views",
                DesktopProjectCommandError::Poisoned,
            ),
        })?;
        resource.authorize_resource_archive_asset_views(
            &self.principal,
            project,
            assets,
            expected_revision,
        )
    }
    fn authorize_saved_publication_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "authorize saved publication asset views",
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                "authorize saved publication asset views",
                DesktopProjectCommandError::Poisoned,
            ),
        })?;
        resource.authorize_saved_publication_asset_views(
            &self.principal,
            project,
            assets,
            expected_revision,
        )
    }
    #[cfg(feature = "memory-first-authoring")]
    fn author_cursor(&self) -> Result<Option<crate::ProjectEditCursor>, ProjectSessionPortError> {
        self.edit_cursor().map(Some)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn edit_cursor(&self) -> Result<crate::ProjectEditCursor, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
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
        let resource = self.resource.try_lock().map_err(|error| match error {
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
    fn query_session_lifecycle(
        &self,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
    ) -> Result<crate::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "query session lifecycle",
                "resource session is busy",
            ),
            std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                "query session lifecycle",
                DesktopProjectCommandError::Poisoned,
            ),
        })?;
        resource.query_session_lifecycle(
            &self.principal,
            project,
            expected_revision,
            expected_cursor,
        )
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_edit_change_page(
        &self,
        reference: &crate::ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<crate::ProjectSessionChangePage, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "read session change page",
                "resource session is busy",
            )
        })?;
        resource.session_edit_change_page(&self.principal, reference, offset, limit, max_bytes)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_edit_result_byte_page(
        &self,
        reference: &crate::ProjectChangeSetRef,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<crate::ProjectSessionResultBytePage, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "read session change page",
                "resource session is busy",
            )
        })?;
        resource.session_edit_result_byte_page(&self.principal, reference, offset, limit, max_bytes)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_author_root_lease(
        &self,
        project: db::ProjectId,
        asset: db::AssetId,
        expected_published: crate::ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
        max_retained_bytes: u64,
    ) -> Result<crate::ProjectAuthorRootLease, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "author root lease",
                "resource session is busy",
            )
        })?;
        resource.session_author_root_lease(
            &self.principal,
            project,
            asset,
            expected_published,
            expected_cursor,
            max_retained_bytes,
        )
    }
    #[cfg(feature = "memory-first-authoring")]
    fn validate_author_root_lease(
        &self,
        lease: &crate::ProjectAuthorRootLease,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "author root lease",
                "resource session is busy",
            )
        })?;
        resource.validate_author_root_lease(&self.principal, lease)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn session_saved_root_lease(
        &self,
        request: crate::ProjectFullSavedReadRequest,
        max_retained_bytes: u64,
    ) -> Result<crate::ProjectSavedRootLease, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "session saved root lease",
                "resource session is busy",
            )
        })?;
        resource.session_saved_root_lease(&self.principal, request, max_retained_bytes)
    }
    #[cfg(feature = "memory-first-authoring")]
    fn validate_saved_root_lease<'a>(
        &'a self,
        lease: &'a crate::ProjectSavedRootLease,
        context: &'a cell_storage::OperationContext,
        meter: &'a mut crate::ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|_| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "validate saved root lease",
                    "resource session is busy",
                )
            })?;
            pollster::block_on(resource.validate_saved_root_lease(
                &self.principal,
                lease,
                context,
                meter,
            ))
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn read_saved_root_full<'a>(
        &'a self,
        lease: &'a crate::ProjectSavedRootLease,
        context: &'a cell_storage::OperationContext,
        meter: &'a mut crate::ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, crate::ProjectResourceBlob> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|_| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read saved root full",
                    "resource session is busy",
                )
            })?;
            pollster::block_on(resource.read_saved_root_full(
                &self.principal,
                lease,
                context,
                meter,
            ))
        })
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
        let resource = self.resource.try_lock().map_err(|error| match error {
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
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "recovery candidates",
                    "resource session is busy",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error("recovery candidates", DesktopProjectCommandError::Poisoned)
                }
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
            let resource = self.resource.try_lock().map_err(|cause| match cause {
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
        let resource = self.resource.try_lock().map_err(|error| match error {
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
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read author document",
                    "another operation owns the resource session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error("read author document", DesktopProjectCommandError::Poisoned)
                }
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
            let resource = self.resource.try_lock().map_err(|error| match error {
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
    fn saved_publication_snapshot(
        &self,
        project: db::ProjectId,
        expected: ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "saved publication snapshot",
                    "another project operation owns the resource session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "saved publication snapshot",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            pollster::block_on(resource.saved_publication_snapshot(
                &self.principal,
                project,
                expected,
            ))
        })
    }
    fn read_saved_publication_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read saved publication blob",
                    "another project operation owns the resource session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "read saved publication blob",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            pollster::block_on(resource.read_saved_publication_blob(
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
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read resource blob",
                    "another project operation owns the resource session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error("read resource blob", DesktopProjectCommandError::Poisoned)
                }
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
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read asset metadata",
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => {
                    desktop_port_error("read asset metadata", DesktopProjectCommandError::Poisoned)
                }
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

    fn read_asset_metadata_batch(
        &self,
        project: db::ProjectId,
        assets: Vec<db::AssetId>,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, Vec<crate::AuthorizedAssetEntry>> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read asset metadata batch",
                    "another operation owns the project session",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "read asset metadata batch",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            pollster::block_on(resource.read_asset_metadata_batch(
                &self.principal,
                project,
                &assets,
                expected_revision,
            ))
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "read asset metadata batch",
                    error.code,
                    error.message,
                )
            })
        })
    }

    fn query_saved_assets(
        &self,
        request: crate::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPage> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error("query saved assets", DesktopProjectCommandError::Poisoned)
            })?;
            let view = pollster::block_on(resource.query_saved_assets(&self.principal, &request))
                .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "query saved assets",
                    error.code,
                    error.message,
                )
            })?;
            Ok(view)
        })
    }

    fn query_saved_projected_domain(
        &self,
        request: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error(
                    "query saved projected domain",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            pollster::block_on(resource.query_saved_projected_domain(
                &self.principal,
                &request,
                &projection,
            ))
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "query saved projected domain",
                    error.code,
                    error.message,
                )
            })
        })
    }

    fn query_saved_domain(
        &self,
        request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error("query saved domain", DesktopProjectCommandError::Poisoned)
            })?;
            let view = pollster::block_on(resource.query_saved_domain(&self.principal, &request))
                .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "query saved domain",
                    error.code,
                    error.message,
                )
            })?;
            Ok(view)
        })
    }

    fn query_saved_entrypoint(
        &self,
        request: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error(
                    "query saved entrypoint",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            let view =
                pollster::block_on(resource.query_saved_entrypoint(&self.principal, &request))
                    .map_err(|error| {
                        ProjectSessionPortError::from_command(
                            "query saved entrypoint",
                            error.code,
                            error.message,
                        )
                    })?;
            Ok(view)
        })
    }

    fn query_entrypoint(
        &self,
        query: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async move {
            let resource = self.resource.try_lock().map_err(|error| match error {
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

    fn query_projected_domain(
        &self,
        request: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error(
                    "query projected domain",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            let mut view = pollster::block_on(resource.query_projected_domain(
                &self.principal,
                &request,
                &projection,
            ))
            .map_err(|error| {
                ProjectSessionPortError::from_command(
                    "query projected domain",
                    error.code,
                    error.message,
                )
            })?;
            let lease_unhealthy = self
                ._lease
                .as_ref()
                .and_then(|lease| match lease.lock() {
                    Ok(held) => held.health_error(),
                    Err(_) => Some("writer lease poisoned".into()),
                })
                .is_some();
            let external = self
                .external
                .lock()
                .map_err(|_| {
                    desktop_port_error(
                        "query projected domain",
                        DesktopProjectCommandError::Poisoned,
                    )
                })?
                .poll(resource.has_uncommitted_changes())
                .map_err(|error| {
                    desktop_port_error(
                        "query projected domain",
                        DesktopProjectCommandError::External(error),
                    )
                })?;
            if lease_unhealthy || external != ProjectExternalChangeState::Unchanged {
                view.mark_read_only();
            }
            Ok(view)
        })
    }

    fn query_domain(
        &self,
        request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error("query domain", DesktopProjectCommandError::Poisoned)
            })?;
            let mut view = pollster::block_on(resource.query_domain(&self.principal, &request))
                .map_err(|e| {
                    ProjectSessionPortError::from_command("query domain", e.code, e.message)
                })?;
            let lease_unhealthy = self
                ._lease
                .as_ref()
                .and_then(|lease| match lease.lock() {
                    Ok(held) => held.health_error(),
                    Err(_) => Some("writer lease poisoned".into()),
                })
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

    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        let resource = self.resource.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "current project revision",
                "another operation owns the project session",
            ),
            std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                "current project revision",
                DesktopProjectCommandError::Poisoned,
            ),
        })?;
        Ok(resource.revision())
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
    fn discard_all_session_edits(
        &self,
        command_id: ProjectCommandId,
        label: String,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        self.discard_session_edits_internal(
            command_id,
            label,
            project,
            expected_revision,
            expected_cursor,
            false,
        )
    }
    #[cfg(feature = "memory-first-authoring")]
    fn reconcile_discard_all_session_edits(
        &self,
        command_id: ProjectCommandId,
        label: String,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        self.discard_session_edits_internal(
            command_id,
            label,
            project,
            expected_revision,
            expected_cursor,
            true,
        )
    }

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
            let result = self
                .accept_reference_port(&request, "accept session edit")
                .await?;
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn accept_session_edit_receipt(
        &self,
        command_id: ProjectCommandId,
        command: ProjectCommand,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditReceipt> {
        Box::pin(async move {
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
            let result = self
                .accept_reference_port(&request, "accept session edit")
                .await?;
            let mut resource = self.import_resource("accept session edit receipt", false)?;
            Ok(resource.compact_session_edit_result(result))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn accept_prepared_session_edit(
        &self,
        plan: crate::ProjectPreparedCommand,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditResult> {
        Box::pin(async move {
            let plan = match plan.body {
                crate::prepared::PreparedCommandBody::ReferenceImport(prepared) => {
                    if prepared.plan.principal() != &self.principal {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::PermissionDenied,
                            "accept import",
                            "import principal differs from this session",
                        ));
                    }
                    if prepared.plan.expected_edit() != expected_edit {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "accept import",
                            "original import cursor differs",
                        ));
                    }
                    let mut resource = self.import_resource("accept import", true)?;
                    return pollster::block_on(resource.accept_reference_import(*prepared))
                        .map_err(|error| {
                            ProjectSessionPortError::from_command(
                                "accept import",
                                error.code,
                                error.message,
                            )
                        });
                }
                body => crate::ProjectPreparedCommand {
                    preview: plan.preview,
                    body,
                },
            };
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
            self.prepare_reference_port(&request, "prepare session edit")
                .await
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
            self.maintain_reference_plan(&plan, "apply prepared session edit")
                .await?;
            let mut resource = self.import_resource("apply prepared session edit", true)?;
            resource.require_reference_acceptance_available("apply prepared session edit")?;
            Ok(pollster::block_on(
                resource.apply_prepared_session_edit(plan),
            ))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn apply_prepared_session_edit_receipt(
        &self,
        plan: crate::ProjectPreparedSessionEdit,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionEditReceipt> {
        Box::pin(async move {
            if plan.principal() != &self.principal {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "apply prepared session edit",
                    "review principal differs from this provider",
                ));
            }
            self.maintain_reference_plan(&plan, "apply prepared session edit")
                .await?;
            let mut resource = self.import_resource("apply prepared session edit", true)?;
            resource.require_reference_acceptance_available("apply prepared session edit")?;
            let result = pollster::block_on(resource.apply_prepared_session_edit(plan));
            Ok(resource.compact_session_edit_result(result))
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
        self.prepare_session_save_scoped_with_history(
            command_id,
            scope,
            crate::ProjectSessionSaveHistory::Checkpoint,
            label,
            expected_published_revision,
            expected_edit,
        )
    }
    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save_scoped_with_history(
        &self,
        command_id: ProjectCommandId,
        scope: crate::ProjectSessionSaveScope,
        history: crate::ProjectSessionSaveHistory,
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
            if resource.reference_runtime().is_some() {
                drop(resource);
                return self
                    .prepare_reference_save_port(
                        &request,
                        expected_edit,
                        history,
                        "prepare session save",
                    )
                    .await?
                    .map_err(|error| {
                        ProjectSessionPortError::from_command(
                            "prepare session save",
                            error.code,
                            error.message,
                        )
                    });
            }
            pollster::block_on(resource.prepare_session_save_with_history(
                &request,
                expected_edit,
                history,
            ))
            .map_err(|e| {
                ProjectSessionPortError::from_command("prepare session save", e.code, e.message)
            })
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
                    Err(result) => return Ok(*result),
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
                self.queue_collection_after_save(&resource);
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
            let (reconcile, reference) = {
                let resource = self.import_resource("save all session edits", false)?;
                // 引用保存由 Core 按原 CID 区分活动任务与可续接的原结果。
                if resource.reference_runtime().is_none() && resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save all session edits",
                        "another frozen save is active",
                    ));
                }
                (
                    resource.session_save_needs_reconciliation(),
                    resource.reference_runtime().is_some(),
                )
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
            let reference_plan = if reference {
                match self
                    .prepare_reference_save_port(
                        &request,
                        expected_edit,
                        history,
                        "save all session edits",
                    )
                    .await?
                {
                    Ok(plan) => Some(plan),
                    Err(error) => {
                        let resource = self.import_resource("save all session edits", false)?;
                        return Ok(resource.reference_save_prepare_failure(&request, error));
                    }
                }
            } else {
                None
            };
            let frozen = {
                let mut resource = self.import_resource("save all session edits", false)?;
                if reference_plan.is_none() && resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save all session edits",
                        "another frozen save is active",
                    ));
                }
                let prepared = match reference_plan {
                    Some(plan) => resource.freeze_prepared_session_save(plan).map(Some),
                    None => {
                        resource.freeze_session_save_with_history(&request, expected_edit, history)
                    }
                };
                match prepared {
                    Err(result) => return Ok(*result),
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
                self.queue_collection_after_save(&resource);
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
            let (reconcile, reference) = {
                let resource = self.import_resource("save document session edits", false)?;
                // 引用保存由 Core 按原 CID 区分活动任务与可续接的原结果。
                if resource.reference_runtime().is_none() && resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save document session edits",
                        "another frozen save is active",
                    ));
                }
                (
                    resource.session_save_needs_reconciliation(),
                    resource.reference_runtime().is_some(),
                )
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
            let reference_plan = if reference {
                match self
                    .prepare_reference_save_port(
                        &request,
                        expected_edit,
                        crate::ProjectSessionSaveHistory::Checkpoint,
                        "save document session edits",
                    )
                    .await?
                {
                    Ok(plan) => Some(plan),
                    Err(error) => {
                        let resource =
                            self.import_resource("save document session edits", false)?;
                        return Ok(resource.reference_save_prepare_failure(&request, error));
                    }
                }
            } else {
                None
            };
            let frozen = {
                let mut resource = self.import_resource("save document session edits", false)?;
                if reference_plan.is_none() && resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "save document session edits",
                        "another frozen save is active",
                    ));
                }
                let prepared = match reference_plan {
                    Some(plan) => resource.freeze_prepared_session_save(plan).map(Some),
                    None => resource.freeze_session_save(&request, expected_edit),
                };
                match prepared {
                    Err(result) => return Ok(*result),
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
                self.queue_collection_after_save(&resource);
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
            let (target, mut snapshot, already_synced) = {
                let resource = self.import_resource("flush session recovery", false)?;
                let target = resource.recovery_flush_target();
                let snapshot =
                    resource
                        .freeze_recovery_batch_through(&target)
                        .map_err(|error| {
                            crate::session_port::recovery_port_error(
                                "flush session recovery",
                                error,
                            )
                        })?;
                (target, snapshot, resource.recovery_synced_seq())
            };
            if snapshot.is_none() {
                return Ok(already_synced);
            }
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error.into())
                })?;
            // One public request confirms its original WAL ordinal, even when
            // that prefix requires several <=513-ref jobs. Later tail is not
            // chased, and each original job owns its budget/plan on failure.
            for _ in 0..=256 {
                let batch = snapshot.take().ok_or_else(|| {
                    crate::session_port::recovery_port_error(
                        "flush session recovery",
                        crate::session_recovery::RecoveryLogError::Precondition,
                    )
                })?;
                let prepared = batch.prepare().map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error)
                })?;
                prepared.persist(&storage).await.map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error)
                })?;
                let mut resource = self.import_resource("flush session recovery", false)?;
                let through = resource.ack_recovery_batch(prepared).map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error)
                })?;
                if let Some(receipt) = resource.last_publication() {
                    self.external
                        .lock()
                        .map_err(|_| {
                            desktop_port_error(
                                "flush session recovery",
                                DesktopProjectCommandError::Poisoned,
                            )
                        })?
                        .acknowledge(receipt);
                }
                if resource.recovery_flush_reached(&target).map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error)
                })? {
                    return Ok(through);
                }
                snapshot = resource
                    .freeze_recovery_batch_through(&target)
                    .map_err(|error| {
                        crate::session_port::recovery_port_error("flush session recovery", error)
                    })?;
            }
            Err(crate::session_port::recovery_port_error(
                "flush session recovery",
                crate::session_recovery::RecoveryLogError::Budget,
            ))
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
    fn retire_import_if_not_published<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, bool> {
        Box::pin(async move {
            let mut resource = self.import_resource("retire import if not published", true)?;
            pollster::block_on(resource.retire_import_if_not_published(
                run,
                &self.principal,
                &context,
            ))
            .map_err(|e| desktop_port_error("retire import if not published", e.into()))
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
            let mut original = Some((seal, graph));
            let request = ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ImportResourceGraph { destination },
            };
            #[cfg(feature = "memory-first-authoring")]
            let reference = {
                let resource = self.import_resource("prepare import graph", true)?;
                if resource.has_reference_authority() {
                    let (seal, graph) = original.take().expect("original import input");
                    Some(
                        pollster::block_on(resource.capture_reference_import(
                            request.clone(),
                            seal,
                            graph,
                            &context,
                        ))
                        .map_err(|error| {
                            ProjectSessionPortError::from_command(
                                "prepare import graph",
                                error.code,
                                error.message,
                            )
                        })?,
                    )
                } else {
                    None
                }
            };
            #[cfg(feature = "memory-first-authoring")]
            if let Some(captured) = reference {
                let plan = self
                    .prepare_reference_port_with_import(
                        &captured.request,
                        "prepare import graph",
                        Some(captured.task),
                    )
                    .await?;
                return Ok(crate::ProjectPreparedCommand::reference_import(
                    plan,
                    captured.control,
                ));
            }
            let (seal, graph) = original.expect("legacy import input");
            let resource = self.import_resource("prepare import graph", true)?;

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
            let resource = self.resource.lock().map_err(|_| {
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
            #[cfg(feature = "memory-first-authoring")]
            let plan = match plan.body {
                crate::prepared::PreparedCommandBody::ReferenceImport(prepared) => {
                    self.ensure_discovery_write_ready()
                        .map_err(|error| desktop_port_error("apply import", error))?;
                    if prepared.plan.principal() != &self.principal {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::PermissionDenied,
                            "apply import",
                            "import principal differs from this session",
                        ));
                    }
                    let mut resource = self.import_resource("apply import", true)?;
                    return pollster::block_on(resource.apply_reference_import(*prepared)).map_err(
                        |error| {
                            ProjectSessionPortError::from_command(
                                "apply import",
                                error.code,
                                error.message,
                            )
                        },
                    );
                }
                body => crate::ProjectPreparedCommand {
                    preview: plan.preview,
                    body,
                },
            };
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
            let mut resource = self.resource.lock().map_err(|_| {
                desktop_port_error(
                    "apply prepared command",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            // Acquire every fallible guard before Core can install an Applied result.
            let mut external = self.external.lock().map_err(|_| {
                desktop_port_error(
                    "apply prepared command",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            let result = pollster::block_on(resource.apply_prepared(plan));
            if result.status == crate::ProjectCommandStatus::Applied {
                external.acknowledge(resource.last_publication().expect("applied publication"));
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

    fn recover_failed_publication_and_reset_history(
        &self,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            if self.access_mode == ProjectAccessMode::ReadOnly {
                return Err(desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::ReadOnly,
                ));
            }
            if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
                Ok(held) => held.health_error(),
                Err(_) => Some("writer lease poisoned".into()),
            }) {
                return Err(desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::LeaseUnhealthy(message),
                ));
            }
            let mut resource = self.resource.try_lock().map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "recover failed publication and reset history",
                    "another operation owns the original writer",
                ),
                std::sync::TryLockError::Poisoned(_) => desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::Poisoned,
                ),
            })?;
            // Acquire every fallible guard before recovery can install state or
            // reset history. A watcher-lock error must not disguise known success.
            let mut external = self.external.lock().map_err(|_| {
                desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            pollster::block_on(
                resource.recover_failed_publication_and_reset_history(expected_revision),
            )
            .map_err(|e| {
                desktop_port_error(
                    "recover failed publication and reset history",
                    DesktopProjectCommandError::ResourceSession(e),
                )
            })?;
            external.acknowledge(
                resource
                    .last_publication()
                    .expect("validated recovered publication"),
            );
            Ok(())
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
                ProjectResourceSessionError::Command(error)
                | ProjectResourceSessionError::CreationPublication { error, .. } => {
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
                ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
                    crate::ProjectReadAdmissionError::BudgetExceeded
                    | crate::ProjectReadAdmissionError::Overflow,
                )) => ProjectSessionErrorCode::BudgetExceeded,
                ProjectResourceSessionError::Commit(crate::ProjectCommitError::ReadAdmission(
                    crate::ProjectReadAdmissionError::Unavailable,
                )) => ProjectSessionErrorCode::Unsupported,
                ProjectResourceSessionError::DirtyExternalReload => {
                    ProjectSessionErrorCode::ExternalConflict
                }
                ProjectResourceSessionError::UnsupportedSchema { .. }
                | ProjectResourceSessionError::AtomicReplaceRequired => {
                    ProjectSessionErrorCode::Unsupported
                }
                ProjectResourceSessionError::Commit(_)
                | ProjectResourceSessionError::Json(_)
                | ProjectResourceSessionError::Operation(_) => ProjectSessionErrorCode::Internal,
            };
            ProjectSessionPortError::new(code, operation, error.to_string())
        }
    }
}

impl DesktopProjectSession {
    #[cfg(feature = "memory-first-authoring")]
    fn discard_session_edits_internal(
        &self,
        command_id: ProjectCommandId,
        label: String,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
        reconcile_only: bool,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        Box::pin(async move {
            let reconcile = self
                .import_resource("discard all session edits", false)?
                .session_save_needs_reconciliation();
            if !reconcile {
                self.ensure_discovery_write_ready()
                    .map_err(|e| desktop_port_error("discard all session edits", e))?;
            }
            let request = ProjectCommandRequest {
                command_id,
                label,
                expected_revision,
                principal: self.principal.clone(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::DiscardAllSessionEdits,
            };
            let frozen = {
                let mut resource = self.import_resource("discard all session edits", false)?;
                if resource.session_save_in_progress() {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "discard all session edits",
                        "another frozen publication is active",
                    ));
                }
                let frozen = if reconcile_only {
                    resource.freeze_session_discard_reconciliation(
                        &request,
                        project,
                        expected_cursor,
                    )
                } else {
                    resource.freeze_session_discard(&request, project, expected_cursor)
                };
                match frozen {
                    Err(result) => {
                        return Ok(crate::ProjectSessionDiscardResult {
                            command: result.command,
                            from: expected_cursor,
                            to: resource.edit_cursor(),
                        });
                    }
                    Ok(None) => unreachable!("discard always freezes or validates"),
                    Ok(Some(frozen)) => frozen,
                }
            };
            let storage = DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &self.root)
                .build()
                .map_err(|e| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::StorageUnavailable,
                        "discard all session edits",
                        e.to_string(),
                    )
                })?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self.import_resource("discard all session edits", false)?;
            let result = resource.complete_session_discard(completed, expected_cursor);
            if result.command.status == crate::ProjectCommandStatus::Applied {
                self.external
                    .lock()
                    .map_err(|_| {
                        desktop_port_error(
                            "discard all session edits",
                            DesktopProjectCommandError::Poisoned,
                        )
                    })?
                    .acknowledge(
                        resource
                            .last_publication()
                            .expect("discard publication receipt"),
                    );
            }
            Ok(result)
        })
    }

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
            if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
                Ok(held) => held.health_error(),
                Err(_) => Some("writer lease poisoned".into()),
            }) {
                return Err(desktop_port_error(
                    operation,
                    DesktopProjectCommandError::LeaseUnhealthy(message),
                ));
            }
        }
        self.resource
            .lock()
            .map_err(|_| desktop_port_error(operation, DesktopProjectCommandError::Poisoned))
    }
    fn ensure_discovery_write_ready(&self) -> Result<(), DesktopProjectCommandError> {
        if self.access_mode == ProjectAccessMode::ReadOnly {
            return Err(DesktopProjectCommandError::ReadOnly);
        }
        if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
            Ok(held) => held.health_error(),
            Err(_) => Some("writer lease poisoned".into()),
        }) {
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
        Self::open_with_read_admission(root, access_mode, None).await
    }
    pub async fn open_with_read_admission(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
        read_admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Result<Self, DesktopProjectOpenError> {
        Self::open_with_domains(root, access_mode, read_admission, Vec::new()).await
    }
    pub(crate) async fn open_with_domains(
        root: impl AsRef<Path>,
        access_mode: ProjectAccessMode,
        read_admission: Option<crate::ProjectReadAdmissionHandle>,
        domains: Vec<std::sync::Arc<dyn crate::ProjectDomainAdapter>>,
    ) -> Result<Self, DesktopProjectOpenError> {
        if read_admission.is_some() && access_mode != ProjectAccessMode::ReadOnly {
            return Err(crate::ProjectReadAdmissionError::Unavailable.into());
        }
        let workspace = open_workspace_read(root.as_ref(), read_admission.as_ref())?;
        // The bootstrap only discovers identity and topology. Own the shared
        // project mount before reading HEAD or preparing any physical write.
        let storage = match access_mode {
            ProjectAccessMode::Writable => DesktopFsStorage::builder()
                .mount(StorageScheme::Project, workspace.layout().root())
                .build()?,
            ProjectAccessMode::ReadOnly => DesktopFsStorage::builder()
                .mount_read_only(StorageScheme::Project, workspace.layout().root())
                .build()?,
        };
        let before_manifest = read_open_image(
            &workspace.layout().manifest_path(),
            crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes,
            read_admission.as_ref(),
            Some(64 * 1024),
        )?;
        let before_head = read_open_image(
            &workspace
                .layout()
                .root()
                .join(crate::publication::PROJECT_HEAD_PATH),
            crate::ProjectReadAdmissionPhase::HeadBytes,
            read_admission.as_ref(),
            Some(1024 * 1024),
        )?;
        let lease = match access_mode {
            ProjectAccessMode::ReadOnly => None,
            ProjectAccessMode::Writable => Some(std::sync::Arc::new(Mutex::new(
                ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id)?,
            ))),
        };
        if read_open_image(
            &workspace.layout().manifest_path(),
            crate::ProjectReadAdmissionPhase::WorkspaceManifestBytes,
            read_admission.as_ref(),
            Some(64 * 1024),
        )? != before_manifest
            || read_open_image(
                &workspace
                    .layout()
                    .root()
                    .join(crate::publication::PROJECT_HEAD_PATH),
                crate::ProjectReadAdmissionPhase::HeadBytes,
                read_admission.as_ref(),
                Some(1024 * 1024),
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
        let guard = lease
            .as_ref()
            .map(|lease| crate::ProjectReferenceWriterGuard::native(lease.clone()));
        let authority = ProjectResourceSession::open_with_domains(
            storage,
            access_mode,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            domains,
            guard,
        )
        .await?;
        let project = workspace.manifest().project_id;
        if authority.state().catalog.project_id != project {
            return Err(DesktopProjectOpenError::ProjectIdentityMismatch {
                manifest: project,
                catalog: authority.state().catalog.project_id,
            });
        }
        let settings = authority.reference_settings().ok_or_else(|| {
            ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "project settings missing",
            ))
        })?;
        let mut manifest = ProjectManifest::new(project, &settings.name);
        manifest.apply_settings(&settings);
        manifest.created_at = authority.state().catalog.created_at;
        manifest.updated_at = authority.state().catalog.updated_at;
        let canonical_root = workspace.layout().root().canonicalize()?;
        let mut external = DesktopProjectWatcher::new(&canonical_root)?;
        external.initialize_from_publication(
            authority
                .last_publication()
                .expect("validated reference HEAD"),
        );
        Ok(Self {
            root: canonical_root,
            manifest,
            access_mode,
            principal: local_principal(project, "desktop"),
            #[cfg(feature = "memory-first-authoring")]
            retry_collection_on_close: (access_mode == ProjectAccessMode::Writable
                && authority.revision().value() > 1)
                .into(),
            resource: Mutex::new(authority),
            command_ids: Mutex::new(SystemIdGenerator),
            external: Mutex::new(external),
            _lease: lease,
            read_admission,
        })
    }

    pub(crate) fn read_admission_handle(&self) -> Option<&crate::ProjectReadAdmissionHandle> {
        self.read_admission.as_ref()
    }

    /// Adopt only the authority consumed from an exact creation proof. The
    /// provider passes its continuously held (possibly relocated) lease;
    /// this path neither opens/restarts HEAD nor acquires another writer.
    pub(crate) fn adopt_confirmed_creation(
        root: &Path,
        authority: ProjectResourceSession<DesktopFsStorage>,
        lease: std::sync::Arc<Mutex<ProjectWriteLease>>,
    ) -> Result<Self, DesktopProjectOpenError> {
        let canonical_root = root.canonicalize()?;
        let project = authority.state().catalog.project_id;
        {
            let mut held = lease.lock().map_err(|_| {
                ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::RecoveryRequired,
                    "creation writer lease poisoned",
                ))
            })?;
            if held.record().project_id != project
                || held.path() != canonical_root.join(".cell/session.lock")
            {
                return Err(
                    ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                        crate::ProjectErrorCode::RecoveryRequired,
                        "creation writer lease target changed",
                    ))
                    .into(),
                );
            }
            held.heartbeat()?;
        }
        let settings = authority.reference_settings().ok_or_else(|| {
            ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "confirmed creation settings missing",
            ))
        })?;
        let mut manifest = ProjectManifest::new(project, &settings.name);
        manifest.apply_settings(&settings);
        manifest.created_at = authority.state().catalog.created_at;
        manifest.updated_at = authority.state().catalog.updated_at;
        let mut external = DesktopProjectWatcher::new(&canonical_root)?;
        let receipt = authority.last_publication().ok_or_else(|| {
            ProjectResourceSessionError::Command(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::RecoveryRequired,
                "confirmed creation receipt missing",
            ))
        })?;
        external.initialize_from_publication(receipt);
        Ok(Self {
            root: canonical_root,
            manifest,
            access_mode: ProjectAccessMode::Writable,
            principal: local_principal(project, "desktop"),
            resource: Mutex::new(authority),
            command_ids: Mutex::new(SystemIdGenerator),
            external: Mutex::new(external),
            _lease: Some(lease),
            #[cfg(feature = "memory-first-authoring")]
            retry_collection_on_close: false.into(),
            read_admission: None,
        })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub const fn access_mode(&self) -> ProjectAccessMode {
        self.access_mode
    }

    pub fn current_explorer_snapshot(&self) -> ProjectExplorerSnapshot {
        let resource = self
            .resource
            .lock()
            .expect("project resource session poisoned");
        project_explorer_snapshot_from_resource_state(
            &self.manifest,
            resource.state(),
            resource.revision(),
            self.access_mode == ProjectAccessMode::ReadOnly,
        )
    }

    pub fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectBrowserQueryError> {
        let resource = self
            .resource
            .lock()
            .expect("project resource session poisoned");
        project_browser_snapshot_from_resource_state(
            &self.manifest,
            resource.state(),
            resource.revision(),
            self.access_mode == ProjectAccessMode::ReadOnly,
            location,
        )
    }

    pub fn history_state(&self) -> ProjectHistoryState {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .history_state()
    }

    pub fn current_catalog(&self) -> ResourceCatalog {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .state()
            .catalog
            .clone()
    }

    /// Current typed-editor input: working copy first, then saved Blob, then initial document.
    /// This read never creates a working copy. Saved-only/initial documents use revision 0.
    /// Available to managed read-only sessions when their domain adapter is registered.
    pub fn read_domain_document(
        &self,
        asset: db::AssetId,
    ) -> Result<crate::ProjectWorkingCopy, ProjectSessionPortError> {
        let resource = self.resource.lock().map_err(|_| {
            desktop_port_error("read domain document", DesktopProjectCommandError::Poisoned)
        })?;
        pollster::block_on(resource.read_domain_document(&self.principal, asset)).map_err(|error| {
            ProjectSessionPortError::from_command("read domain document", error.code, error.message)
        })
    }

    pub fn working_copy(&self, asset: db::AssetId) -> Option<crate::ProjectWorkingCopy> {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .state()
            .working_copies
            .get(&asset)
            .cloned()
    }

    pub fn revision(&self) -> ProjectRevision {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .revision()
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
        if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
            Ok(held) => held.health_error(),
            Err(_) => Some("writer lease poisoned".into()),
        }) {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let command_id = self
            .command_ids
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .generate::<ProjectCommandId>();
        let mut resource = self
            .resource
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
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .register_domain_adapter(adapter)
            .map_err(DesktopProjectCommandError::Command)
    }

    pub fn registered_domain_adapter_count(&self) -> usize {
        self.resource
            .lock()
            .expect("project resource session poisoned")
            .domain_adapter_count()
    }

    pub fn poll_external_changes(
        &self,
    ) -> Result<ProjectExternalChangeState, DesktopProjectCommandError> {
        let dirty = self
            .resource
            .lock()
            .map_err(|_| DesktopProjectCommandError::Poisoned)?
            .has_uncommitted_changes();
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
        if let Some(message) = self._lease.as_ref().and_then(|lease| match lease.lock() {
            Ok(held) => held.health_error(),
            Err(_) => Some("writer lease poisoned".into()),
        }) {
            return Err(DesktopProjectCommandError::LeaseUnhealthy(message));
        }
        let mut resource = self
            .resource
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
        let mut resource = self
            .resource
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "asset_view_authorization_desktop_tests.rs"]
mod asset_view_authorization_desktop_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "saved_resource_package_access_tests.rs"]
mod saved_resource_package_access_tests;

#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "reference_save_projection_port_tests.rs"]
pub(crate) mod reference_save_projection_port_tests;

#[cfg(feature = "memory-first-authoring")]
impl DesktopProjectSession {
    // 只调度原 Core 的固定来源任务；投影等待期间归还整个会话。
    async fn prepare_reference_save_port(
        &self,
        request: &ProjectCommandRequest,
        expected: crate::ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
        operation: &'static str,
    ) -> Result<
        Result<crate::ProjectPreparedSessionSave, crate::ProjectCommandError>,
        ProjectSessionPortError,
    > {
        let mut step = {
            let resource = self.import_resource(operation, false)?;
            resource.begin_reference_save_prepare(request, expected, history)
        };
        loop {
            let next = match step {
                Ok(next) => next,
                Err(error) => return Ok(Err(error)),
            };
            match next {
                crate::history::ReferenceSavePrepareStep::Ready(plan) => return Ok(Ok(plan)),
                crate::history::ReferenceSavePrepareStep::Project { ticket, task } => {
                    // 此处没有 Native 锁或 Web 取走的 Resource；沿原任务让出。
                    let completion = match task.drive().await {
                        Ok(completion) => completion,
                        Err(error) => return Ok(Err(error)),
                    };
                    // 让出后重核 Host 外改信号；旧结果/Unknown 直接 Ready，不走此分支。
                    let resource = self.import_resource(operation, true)?;
                    // 复核原 N；不能读取当前游标后重建另一个保存请求。
                    step = resource.resume_reference_save_prepare(ticket, completion);
                }
            }
        }
    }

    async fn run_reference_maintenance(
        &self,
        ticket: &crate::history::ReferenceMaintenanceTicket,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
    ) -> Result<(), ProjectSessionPortError> {
        for _ in 0..=256 {
            let wait = {
                let resource = self.import_resource(operation, false)?;
                resource
                    .validate_reference_maintenance(ticket, request)
                    .map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?;
                if !resource.reference_maintenance_needed().map_err(|e| {
                    ProjectSessionPortError::from_command(operation, e.code, e.message)
                })? {
                    return Ok(());
                }
                resource
                    .reference_runtime()
                    .ok_or_else(|| {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Unsupported,
                            operation,
                            "reference maintenance unavailable",
                        )
                    })?
                    .wait_save_lane()
                    .map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?
            };
            wait.await
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?;
            self.flush_session_recovery().await?;
            let resource = self.import_resource(operation, false)?;
            resource
                .validate_reference_maintenance(ticket, request)
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?;
        }
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            operation,
            "maintenance prefix did not retire within bounded queue",
        ))
    }
    async fn prepare_reference_port(
        &self,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
    ) -> Result<crate::ProjectPreparedSessionEdit, ProjectSessionPortError> {
        self.prepare_reference_port_with_import(request, operation, None)
            .await
    }
    async fn prepare_reference_port_with_import(
        &self,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
        mut original_import: Option<
            crate::history::reference_resource_prepare::ReferenceResourceTask,
        >,
    ) -> Result<crate::ProjectPreparedSessionEdit, ProjectSessionPortError> {
        let mut prepared = None;
        let mut history_candidate = None;
        let mut resource_completion = None;
        for _ in 0..=crate::history::reference_maintenance::MAX_REFERENCE_PREPARE_CONTINUATIONS {
            let step = {
                // 每次让出后先重验 Host 外改，再续接同一候选；只有 None 才首次准备。
                let mut resource = self.import_resource(operation, true)?;
                if let Some(task) = original_import.take() {
                    Ok(crate::history::ReferencePrepareStep::Resource { task })
                } else if let Some(completion) = resource_completion.take() {
                    resource.continue_reference_resource(completion)
                } else {
                    match history_candidate.take() {
                        Some(candidate) => resource.continue_reference_candidate(candidate),
                        None => match prepared.take() {
                            Some(plan) => resource.continue_reference_prepared(plan),
                            None => resource.reference_prepare_step(request),
                        },
                    }
                }
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?
            };
            match step {
                crate::history::ReferencePrepareStep::Ready(plan) => return Ok(plan),
                crate::history::ReferencePrepareStep::Resource { task } => {
                    // 只克隆原Session的backend句柄；离开live锁/borrow后才读取源正文。
                    let storage = {
                        let resource = self.import_resource(operation, true)?;
                        resource.storage_host()
                    };
                    resource_completion = Some(task.run(&storage).await);
                    // 下一轮回到同一Core核验原source/policy，失败completion也消费原结果。
                }
                crate::history::ReferencePrepareStep::History { candidate, task } => {
                    // 历史派生准入在 Host 锁/owned Resource 归还后推进原候选。
                    task.drive().await.map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?;
                    history_candidate = Some(candidate);
                }
                crate::history::ReferencePrepareStep::Project {
                    prepared: plan,
                    task,
                } => {
                    // 原 Mutex / Resource 已归还；投影不重跑 reducer 或重新分配作者 ID。
                    task.drive().await.map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?;
                    prepared = Some(plan);
                }
                crate::history::ReferencePrepareStep::Maintenance {
                    ticket,
                    prepared: plan,
                } => {
                    self.run_reference_maintenance(&ticket, request, operation)
                        .await?;
                    prepared = plan;
                }
            }
        }
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            operation,
            "maintenance preparation bound",
        ))
    }
    async fn accept_reference_port(
        &self,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
    ) -> Result<crate::ProjectSessionEditResult, ProjectSessionPortError> {
        let mut prepared = None;
        let mut history_candidate = None;
        let mut resource_completion = None;
        for _ in 0..=crate::history::reference_maintenance::MAX_REFERENCE_PREPARE_CONTINUATIONS {
            let step = {
                // 同一原请求与候选跨等待保留；重取原 Session 后才验证并继续。
                let mut resource = self.import_resource(operation, true)?;
                let step = if let Some(completion) = resource_completion.take() {
                    resource.continue_reference_resource(completion)
                } else {
                    match history_candidate.take() {
                        Some(candidate) => resource.continue_reference_candidate(candidate),
                        None => match prepared.take() {
                            Some(plan) => resource.continue_reference_prepared(plan),
                            None => {
                                if let Some(result) = resource.reference_cached_edit(request) {
                                    return Ok(result);
                                }
                                resource.reference_prepare_step(request)
                            }
                        },
                    }
                };
                match step {
                    Ok(step) => step,
                    Err(error) => {
                        return Ok(resource.reference_failure_result(&request.command, error));
                    }
                }
            };
            match step {
                crate::history::ReferencePrepareStep::Ready(plan) => {
                    self.maintain_reference_plan(&plan, operation).await?;
                    let mut resource = self.import_resource(operation, true)?;
                    return Ok(pollster::block_on(
                        resource.apply_prepared_session_edit(plan),
                    ));
                }
                crate::history::ReferencePrepareStep::Resource { task } => {
                    // 只克隆原Session的backend句柄；离开live锁/borrow后才读取源正文。
                    let storage = {
                        let resource = self.import_resource(operation, true)?;
                        resource.storage_host()
                    };
                    resource_completion = Some(task.run(&storage).await);
                    // 下一轮回到同一Core核验原source/policy，失败completion也消费原结果。
                }
                crate::history::ReferencePrepareStep::History { candidate, task } => {
                    if let Err(error) = task.drive().await {
                        let resource = self.import_resource(operation, true)?;
                        return Ok(resource.reference_failure_result(&request.command, error));
                    }
                    history_candidate = Some(candidate);
                }
                crate::history::ReferencePrepareStep::Project {
                    prepared: plan,
                    task,
                } => {
                    // 此 await 不持有 Native 锁或 Web 的 owned Resource。
                    if let Err(error) = task.drive().await {
                        let resource = self.import_resource(operation, true)?;
                        return Ok(resource.reference_failure_result(&request.command, error));
                    }
                    prepared = Some(plan);
                }
                crate::history::ReferencePrepareStep::Maintenance {
                    ticket,
                    prepared: plan,
                } => {
                    self.run_reference_maintenance(&ticket, request, operation)
                        .await?;
                    prepared = plan;
                }
            }
        }
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            operation,
            "bounded preterminal maintenance did not complete",
        ))
    }
    async fn maintain_reference_plan(
        &self,
        plan: &crate::ProjectPreparedSessionEdit,
        operation: &'static str,
    ) -> Result<(), ProjectSessionPortError> {
        let Some(request) = plan.reference_request() else {
            return Ok(());
        };
        let ticket = {
            let resource = self.import_resource(operation, false)?;
            if !resource
                .reference_maintenance_needed()
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?
            {
                return Ok(());
            }
            resource
                .capture_reference_maintenance(request)
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?
        };
        self.run_reference_maintenance(&ticket, request, operation)
            .await
    }
}
