use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::PrincipalContext;
use cell_storage::{
    AsyncStorage, OperationContext, StorageError, StorageScheme, VirtualPath, WebHybridStorage,
    WebStorage, WebStorageTier,
};
use chrono::{DateTime, Utc};
use db::{ProjectId, ProjectManifest, ResourceCatalog};
use serde::{Deserialize, Serialize};

use crate::host::{bootstrap_local_permissions, local_principal};
use crate::session_port::project_browser_query_port_error;
use crate::{
    ProjectAccessMode, ProjectBrowserQueryError, ProjectCommand, ProjectCommandId,
    ProjectCommandRequest, ProjectCommandResult, ProjectCommandStatus, ProjectDomainAdapter,
    ProjectEntryRef, ProjectExplorerSnapshot, ProjectHistoryState, ProjectResourceSession,
    ProjectResourceSessionError, ProjectResourceState, ProjectRevision, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionErrorCode, ProjectSessionExternalPort,
    ProjectSessionFuture, ProjectSessionPortError, ProjectSessionQueryPort,
    WebProjectGenerationChannel, WebProjectLeaseError, WebProjectWriteLease,
    project_browser_snapshot_from_resource_state, project_explorer_snapshot_from_resource_state,
};

const INDEX_DATABASE: &str = "cell-baseline-1-project-index";
const INDEX_PATH: &str = "projects/index.json";
const INDEX_SCHEMA_VERSION: u32 = 1;
const MANIFEST_PATH: &str = "project.json";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WebProjectRecord {
    pub project_id: ProjectId,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_opened_at: DateTime<Utc>,
}

impl ProjectSessionQueryPort for WebProjectSession {
    fn query_effective_capabilities(
        &self,
        query: crate::ProjectEffectiveCapabilitiesQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEffectiveCapabilities> {
        Box::pin(async move {
            let operation = "query effective authoring capabilities";
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error(operation, error))?;
            resource.read_authority_receipt().await.map_err(|error| {
                web_port_error(operation, WebProjectError::ResourceSession(error))
            })?;
            let result = resource
                .query_effective_capabilities(&self.principal, &query)
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
            resource.read_authority_receipt().await.map_err(|error| {
                web_port_error(operation, WebProjectError::ResourceSession(error))
            })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            Ok(result)
        })
    }

    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "current project revision",
                "another operation owns the project session",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "current project revision",
                "external project generation changed",
            ));
        }
        Ok(resource.revision())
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
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error(operation, e))?;
            let result = resource
                .capture_resource_package_source(
                    &self.principal,
                    project,
                    revision,
                    cursor,
                    &context,
                )
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            Ok(result)
        })
    }
    fn verify_resource_package_source(
        &self,
        source: &crate::ResourcePackageSourceEvidence,
    ) -> Result<(), ProjectSessionPortError> {
        let operation = "verify resource package source";
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                operation,
                "another operation owns the project session",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                operation,
                "external project generation changed",
            ));
        }
        resource.verify_resource_package_source(&self.principal, source)
    }
    #[cfg(feature = "memory-first-authoring")]
    fn query_command_result(
        &self,
        query: &crate::ProjectCommandResultQuery,
        context: &OperationContext,
    ) -> Result<crate::ProjectCommandResultState, ProjectSessionPortError> {
        let operation = "query original command result";
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                operation,
                "another operation owns the project session",
            )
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
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                operation,
                "another operation owns the project session",
            )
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
            let resource = self.resource.try_borrow().map_err(|_| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    operation,
                    "another operation owns the project session",
                )
            })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            resource
                .prepared_session_edit_outcome(&self.principal, ticket, expected_edit)
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))
        })
    }

    fn prepared_command_outcome<'a>(
        &'a self,
        ticket: &'a crate::ProjectPreparedOutcomeTicket,
    ) -> ProjectSessionFuture<'a, crate::ProjectPreparedCommandOutcome> {
        Box::pin(async move {
            let resource = self.resource.try_borrow().map_err(|_| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "prepared command outcome",
                    "another operation owns the project session",
                )
            })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "prepared command outcome",
                    "external project generation changed",
                ));
            }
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
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "query unsaved author changes",
                "another operation owns the project session",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "query unsaved author changes",
                "external project generation changed",
            ));
        }
        Ok(resource.has_dirty_author_copies())
    }

    fn query_project_settings(
        &self,
        query: crate::ProjectSettingsQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsView> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("query project settings", e))?;
            let view = resource
                .query_project_settings(&self.principal, &query)
                .await
                .map_err(|e| {
                    ProjectSessionPortError::from_command(
                        "query project settings",
                        e.code,
                        e.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query project settings",
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }
    fn query_project_settings_source(
        &self,
        query: crate::ProjectSettingsSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectSettingsSourceView> {
        Box::pin(async move {
            let operation = "query project settings source";
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error(operation, error))?;
            let view = resource
                .query_project_settings_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }
    fn query_project_folders_source(
        &self,
        query: crate::ProjectFoldersSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectFoldersSourceView> {
        Box::pin(async move {
            let operation = "query project folders source";
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error(operation, error))?;
            let view = resource
                .query_project_folders_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }
    fn query_project_resource_archive_source(
        &self,
        query: crate::ProjectResourceArchiveSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceArchiveSourceView> {
        Box::pin(async move {
            let operation = "query project resource archive source";
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error(operation, error))?;
            let view = resource
                .query_project_resource_archive_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }
    fn query_project_asset_paths_source(
        &self,
        query: crate::ProjectAssetPathsSourceQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPathsSourceView> {
        Box::pin(async move {
            let operation = "query project asset paths source";
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error(operation, error))?;
            let view = resource
                .query_project_asset_paths_source(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    operation,
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "authorize asset views",
                "another operation owns the project session",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "authorize asset views",
                "external project generation changed",
            ));
        }
        resource.authorize_asset_views(&self.principal, project, assets, expected_revision)
    }
    fn authorize_resource_archive_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "authorize resource archive asset views",
                "another operation owns the project session",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "authorize resource archive asset views",
                "external project generation changed",
            ));
        }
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
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "authorize saved publication asset views",
                "another operation owns the project session",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "authorize saved publication asset views",
                "external project generation changed",
            ));
        }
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
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "edit cursor",
                    "resource session is busy",
                )
            })?
            .edit_cursor())
    }
    #[cfg(feature = "memory-first-authoring")]
    fn session_is_fully_published(
        &self,
        project: db::ProjectId,
        expected: crate::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.resource
            .try_borrow()
            .map_err(|_| web_port_error("session publication state", WebProjectError::SessionBusy))?
            .session_is_fully_published(project, expected)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn query_session_lifecycle(
        &self,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
    ) -> Result<crate::ProjectSessionLifecycleStatus, ProjectSessionPortError> {
        let resource = self
            .resource
            .try_borrow()
            .map_err(|_| web_port_error("query session lifecycle", WebProjectError::SessionBusy))?;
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
        let resource = self.resource.try_borrow().map_err(|_| {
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
        let resource = self.resource.try_borrow().map_err(|_| {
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
        let resource = self.resource.try_borrow().map_err(|_| {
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
        let resource = self.resource.try_borrow().map_err(|_| {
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
        let resource = self.resource.try_borrow().map_err(|_| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "session saved root lease",
                "resource session is busy",
            )
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::ExternalConflict,
                "session saved root lease",
                "external project generation changed",
            ));
        }
        resource.session_saved_root_lease(&self.principal, request, max_retained_bytes)
    }
    #[cfg(feature = "memory-first-authoring")]
    fn validate_saved_root_lease<'a>(
        &'a self,
        lease: &'a crate::ProjectSavedRootLease,
        context: &'a OperationContext,
        meter: &'a mut crate::ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("validate saved root lease", e))?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "validate saved root lease",
                    "external project generation changed",
                ));
            }
            resource
                .validate_saved_root_lease(&self.principal, lease, context, meter)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "validate saved root lease",
                    "external project generation changed during read",
                ));
            }
            Ok(())
        })
    }
    #[cfg(feature = "memory-first-authoring")]
    fn read_saved_root_full<'a>(
        &'a self,
        lease: &'a crate::ProjectSavedRootLease,
        context: &'a OperationContext,
        meter: &'a mut crate::ProjectSavedDocumentReadMeter,
    ) -> ProjectSessionFuture<'a, crate::ProjectResourceBlob> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("read saved root full", e))?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "read saved root full",
                    "external project generation changed",
                ));
            }
            let read = resource
                .read_saved_root_full(&self.principal, lease, context, meter)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "read saved root full",
                    "external project generation changed during read",
                ));
            }
            Ok(read)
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
        self.resource
            .try_borrow()
            .map_err(|_| web_port_error("session author image", WebProjectError::SessionBusy))?
            .session_author_image(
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
                .take()
                .map_err(|error| web_port_error("recovery candidates", error))?;
            resource.recovery_candidates().await.map_err(|error| {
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
                .take()
                .map_err(|cause| web_port_error("reconcile session recovery", cause))?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "reconcile session recovery",
                    "external project generation changed",
                ));
            }
            let report = resource
                .reconcile_session_recovery(&self.principal, &request)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "reconcile session recovery",
                    "external project generation changed",
                ));
            }
            Ok(report)
        })
    }
    fn resource_package_companions(
        &self,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<Vec<db::AssetId>, ProjectSessionPortError> {
        let resource = self.resource.try_borrow().map_err(|_| {
            web_port_error("resource package companions", WebProjectError::SessionBusy)
        })?;
        if self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::ExternalConflict,
                "resource package companions",
                "external project generation changed during ownership query",
            ));
        }
        resource.resource_package_companions(&self.principal, assets, expected_revision)
    }
    fn read_author_document(
        &self,
        request: crate::ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectAuthorDocument> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("read author document", e))?;
            let result = resource
                .read_author_document(&self.principal, &request, &context)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "read author document",
                    "external project generation changed during author read",
                ));
            }
            Ok(result)
        })
    }
    fn read_saved_author_document(
        &self,
        request: crate::ProjectSavedAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectSavedAuthorDocument> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("read saved author document", e))?;
            let result = resource
                .read_saved_author_document(&self.principal, &request, &context)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "read saved author document",
                    "external project generation changed during author read",
                ));
            }
            Ok(result)
        })
    }
    fn saved_publication_snapshot(
        &self,
        project: db::ProjectId,
        expected: ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("saved publication snapshot", e))?;
            let snapshot = resource
                .saved_publication_snapshot(&self.principal, project, expected)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "saved publication snapshot",
                    "external project generation changed",
                ));
            }
            Ok(snapshot)
        })
    }
    fn read_saved_publication_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("read saved publication blob", e))?;
            let blob = resource
                .read_saved_publication_blob(&self.principal, &request, &context)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "read saved publication blob",
                    "external project generation changed",
                ));
            }
            Ok(blob)
        })
    }

    fn read_resource_blob(
        &self,
        request: crate::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectResourceBlob> {
        Box::pin(async move {
            // The RAII owner returns the resource to its slot even when the read is dropped
            // while awaiting browser storage. Reads never mark an uncertain publication.
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("read resource blob", e))?;
            let result = resource
                .read_resource_blob(&self.principal, &request, &context)
                .await?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "read resource blob",
                    "external project generation changed during resource read",
                ));
            }
            Ok(result)
        })
    }

    fn read_asset_metadata_batch(
        &self,
        project: db::ProjectId,
        assets: Vec<db::AssetId>,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, Vec<crate::AuthorizedAssetEntry>> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("read asset metadata batch", error))?;
            let metadata = resource
                .read_asset_metadata_batch(&self.principal, project, &assets, expected_revision)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "read asset metadata batch",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "read asset metadata batch",
                    "external project generation changed",
                ));
            }
            Ok(metadata)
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
                .take()
                .map_err(|error| web_port_error("read asset metadata", error))?;
            let metadata = resource
                .read_asset_metadata(&self.principal, project, asset, expected_revision)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "read asset metadata",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "read asset metadata",
                    "external project generation changed",
                ));
            }
            Ok(metadata)
        })
    }

    fn query_saved_assets(
        &self,
        request: crate::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPage> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query saved assets", error))?;
            let view = resource
                .query_saved_assets(&self.principal, &request)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "query saved assets",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query saved assets",
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }

    fn query_saved_projected_domain(
        &self,
        request: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query saved projected domain", error))?;
            let view = resource
                .query_saved_projected_domain(&self.principal, &request, &projection)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "query saved projected domain",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query saved projected domain",
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }

    fn query_saved_domain(
        &self,
        request: crate::ProjectDomainQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainView> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query saved domain", error))?;
            let view = resource
                .query_saved_domain(&self.principal, &request)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "query saved domain",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query saved domain",
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }

    fn query_saved_entrypoint(
        &self,
        request: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query saved entrypoint", error))?;
            let view = resource
                .query_saved_entrypoint(&self.principal, &request)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "query saved entrypoint",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query saved entrypoint",
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }

    fn query_entrypoint(
        &self,
        query: crate::ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectEntrypointView> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query entrypoint", error))?;
            let view = resource
                .query_entrypoint(&self.principal, &query)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "query entrypoint",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query entrypoint",
                    "external project generation changed",
                ));
            }
            Ok(view)
        })
    }

    fn query_assets(
        &self,
        request: crate::ProjectAssetQuery,
    ) -> ProjectSessionFuture<'_, crate::ProjectAssetPage> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query assets", error))?;
            let page = resource
                .query_assets(&self.principal, &request)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command("query assets", error.code, error.message)
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "query assets",
                    "external project generation changed",
                ));
            }
            Ok(page)
        })
    }

    fn query_projected_domain(
        &self,
        request: crate::ProjectDomainQuery,
        projection: crate::ProjectDomainProjection,
    ) -> ProjectSessionFuture<'_, crate::ProjectDomainProjectedView> {
        Box::pin(async move {
            let resource = self
                .resource
                .take()
                .map_err(|error| web_port_error("query projected domain", error))?;
            let mut view = resource
                .query_projected_domain(&self.principal, &request, &projection)
                .await
                .map_err(|error| {
                    ProjectSessionPortError::from_command(
                        "query projected domain",
                        error.code,
                        error.message,
                    )
                })?;
            if self.generation.has_external_generation(resource.revision()) {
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
            let resource = self
                .resource
                .take()
                .map_err(|e| web_port_error("query domain", e))?;
            let mut view = resource
                .query_domain(&self.principal, &request)
                .await
                .map_err(|e| {
                    ProjectSessionPortError::from_command("query domain", e.code, e.message)
                })?;
            if self.generation.has_external_generation(resource.revision()) {
                view.mark_read_only();
            }
            Ok(view)
        })
    }

    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        WebProjectSession::access_mode(self)
            .map_err(|error| web_port_error("read access mode", error))
    }

    fn manifest(&self) -> &ProjectManifest {
        WebProjectSession::manifest(self)
    }

    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        WebProjectSession::current_explorer_snapshot(self)
            .map_err(|error| web_port_error("read explorer snapshot", error))
    }

    fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        match WebProjectSession::current_browser_snapshot(self, location) {
            Ok(snapshot) => Ok(snapshot),
            Err(WebProjectError::BrowserQuery(error)) => {
                Err(project_browser_query_port_error(error))
            }
            Err(error) => Err(web_port_error("read browser snapshot", error)),
        }
    }

    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        WebProjectSession::history_state(self)
            .map_err(|error| web_port_error("read history", error))
    }

    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        WebProjectSession::current_catalog(self)
            .map_err(|error| web_port_error("read catalog", error))
    }
}

impl ProjectSessionAdapterPort for WebProjectSession {
    fn configure_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.resource
            .try_borrow_mut()
            .map_err(|_| web_port_error("configure domain adapter", WebProjectError::SessionBusy))?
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
            .try_borrow_mut()
            .map_err(|_| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "register entrypoint policy",
                    "resource session is busy",
                )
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
            .try_borrow()
            .map(|resource| resource.domain_adapter_names())
            .map_err(|_| web_port_error("list adapter domains", WebProjectError::SessionBusy))
    }

    fn register_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        WebProjectSession::register_domain_adapter(self, adapter)
            .map_err(|error| web_port_error("register adapter", error))
    }

    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        WebProjectSession::registered_domain_adapter_count(self)
            .map_err(|error| web_port_error("count registered adapters", error))
    }
}

impl ProjectSessionCommandPort for WebProjectSession {
    #[cfg(feature = "memory-first-authoring")]
    fn discard_all_session_edits(
        &self,
        command_id: crate::ProjectCommandId,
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
        command_id: crate::ProjectCommandId,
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
        command_id: crate::ProjectCommandId,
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
        command_id: crate::ProjectCommandId,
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
                    return resource
                        .accept_reference_import(*prepared)
                        .await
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
            Ok(resource
                .accept_prepared_in_session(plan, expected_edit)
                .await)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_edit(
        &self,
        command_id: crate::ProjectCommandId,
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
            Ok(resource.apply_prepared_session_edit(plan).await)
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
            let result = resource.apply_prepared_session_edit(plan).await;
            Ok(resource.compact_session_edit_result(result))
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn prepare_session_save(
        &self,
        command_id: crate::ProjectCommandId,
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
        command_id: crate::ProjectCommandId,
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
        command_id: crate::ProjectCommandId,
        scope: crate::ProjectSessionSaveScope,
        history: crate::ProjectSessionSaveHistory,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedSessionSave> {
        Box::pin(async move {
            let resource = self.import_resource("prepare session save", false)?;
            if !resource.session_save_needs_reconciliation()
                && self.generation.has_external_generation(resource.revision())
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "prepare session save",
                    "external generation changed",
                ));
            }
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
            resource
                .prepare_session_save_with_history(&request, expected_edit, history)
                .await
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
            let mut resource = self.import_resource("apply prepared session save", false)?;
            if !plan.is_reconciliation()
                && self.generation.has_external_generation(resource.revision())
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "apply prepared session save",
                    "external generation changed",
                ));
            }
            resource
                .check_reviewed_save_head(&plan)
                .await
                .map_err(|e| {
                    ProjectSessionPortError::from_command(
                        "apply prepared session save",
                        e.code,
                        e.message,
                    )
                })?;
            let frozen = match resource.freeze_prepared_session_save(plan) {
                Ok(frozen) => frozen,
                Err(result) => return Ok(*result),
            };
            drop(resource);
            let storage = WebHybridStorage::open(&self.database)
                .await
                .map_err(|e| web_port_error("apply prepared session save", e.into()))?;
            let completion = frozen.publish(&storage).await;
            let mut resource = self
                .writable_resource()
                .map_err(|e| web_port_error("apply prepared session save", e))?;
            let mut result = resource.complete_session_save(completion);
            if result.command.status == ProjectCommandStatus::Applied {
                if let Err(error) = self.generation.publish(result.command.revision) {
                    result
                        .command
                        .diagnostics
                        .push(crate::ProjectDiagnostic::new(
                            crate::ProjectErrorCode::OperationFailed,
                            format!(
                                "generation notification failed after reviewed save: {}",
                                js_message(error)
                            ),
                        ));
                }
            }
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn save_all_session_edits(
        &self,
        command_id: crate::ProjectCommandId,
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
        command_id: crate::ProjectCommandId,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async move {
            let resource = self
                .writable_resource()
                .map_err(|error| web_port_error("save all session edits", error))?;
            if !resource.session_save_needs_reconciliation()
                && self.generation.has_external_generation(resource.revision())
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "save all session edits",
                    "external project generation changed",
                ));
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
            // 引用保存由 Core 按原 CID 区分活动任务与可续接的原结果。
            let (mut resource, reference_plan) = if resource.reference_runtime().is_some() {
                drop(resource);
                let prepared = self
                    .prepare_reference_save_port(
                        &request,
                        expected_edit,
                        history,
                        "save all session edits",
                    )
                    .await?;
                let resource = self
                    .writable_resource()
                    .map_err(|error| web_port_error("save all session edits", error))?;
                match prepared {
                    Ok(plan) => (resource, Some(plan)),
                    Err(error) => {
                        return Ok(resource.reference_save_prepare_failure(&request, error));
                    }
                }
            } else {
                (resource, None)
            };
            if reference_plan.is_none() && resource.session_save_in_progress() {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "save all session edits",
                    "another frozen save is active",
                ));
            }
            let prepared = match reference_plan {
                Some(plan) => resource.freeze_prepared_session_save(plan).map(Some),
                None => resource.freeze_session_save_with_history(&request, expected_edit, history),
            };
            let frozen = match prepared {
                Err(result) => return Ok(*result),
                Ok(None) => {
                    resource.begin_write();
                    let mut result = resource.save_all_in_session(&request, expected_edit).await;
                    resource.finish();
                    if result.command.status == ProjectCommandStatus::Applied {
                        if let Err(error) = self.generation.publish(result.command.revision) {
                            result
                                .command
                                .diagnostics
                                .push(crate::ProjectDiagnostic::new(
                                    crate::ProjectErrorCode::OperationFailed,
                                    format!(
                                        "generation notification failed after save: {}",
                                        js_message(error)
                                    ),
                                ));
                        }
                    }
                    return Ok(result);
                }
                Ok(Some(frozen)) => frozen,
            };
            drop(resource); // Put the live author authority back before validation/I/O.
            let storage = WebHybridStorage::open(&self.database)
                .await
                .map_err(|error| web_port_error("save all session edits", error.into()))?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self
                .writable_resource()
                .map_err(|error| web_port_error("save all session edits", error))?;
            let mut result = resource.complete_session_save(completed);
            if result.command.status == ProjectCommandStatus::Applied {
                if let Err(error) = self.generation.publish(result.command.revision) {
                    result
                        .command
                        .diagnostics
                        .push(crate::ProjectDiagnostic::new(
                            crate::ProjectErrorCode::OperationFailed,
                            format!(
                                "generation notification failed after save: {}",
                                js_message(error)
                            ),
                        ));
                }
            }
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn save_document_session_edits(
        &self,
        command_id: crate::ProjectCommandId,
        asset: db::AssetId,
        label: String,
        expected_published_revision: ProjectRevision,
        expected_edit: crate::ProjectEditCursor,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionSaveResult> {
        Box::pin(async move {
            let resource = self
                .writable_resource()
                .map_err(|error| web_port_error("save document session edits", error))?;
            if !resource.session_save_needs_reconciliation()
                && self.generation.has_external_generation(resource.revision())
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "save document session edits",
                    "external project generation changed",
                ));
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
            // 引用保存由 Core 按原 CID 区分活动任务与可续接的原结果。
            let (mut resource, reference_plan) = if resource.reference_runtime().is_some() {
                drop(resource);
                let prepared = self
                    .prepare_reference_save_port(
                        &request,
                        expected_edit,
                        crate::ProjectSessionSaveHistory::Checkpoint,
                        "save document session edits",
                    )
                    .await?;
                let resource = self
                    .writable_resource()
                    .map_err(|error| web_port_error("save document session edits", error))?;
                match prepared {
                    Ok(plan) => (resource, Some(plan)),
                    Err(error) => {
                        return Ok(resource.reference_save_prepare_failure(&request, error));
                    }
                }
            } else {
                (resource, None)
            };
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
            let frozen = match prepared {
                Err(result) => return Ok(*result),
                Ok(None) => {
                    resource.begin_write();
                    let mut result = resource.save_all_in_session(&request, expected_edit).await;
                    resource.finish();
                    if result.command.status == ProjectCommandStatus::Applied {
                        if let Err(error) = self.generation.publish(result.command.revision) {
                            result
                                .command
                                .diagnostics
                                .push(crate::ProjectDiagnostic::new(
                                    crate::ProjectErrorCode::OperationFailed,
                                    format!(
                                        "generation notification failed after save: {}",
                                        js_message(error)
                                    ),
                                ));
                        }
                    }
                    return Ok(result);
                }
                Ok(Some(frozen)) => frozen,
            };
            drop(resource); // Put the live author authority back before validation/I/O.
            let storage = WebHybridStorage::open(&self.database)
                .await
                .map_err(|error| web_port_error("save document session edits", error.into()))?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self
                .writable_resource()
                .map_err(|error| web_port_error("save document session edits", error))?;
            let mut result = resource.complete_session_save(completed);
            if result.command.status == ProjectCommandStatus::Applied {
                if let Err(error) = self.generation.publish(result.command.revision) {
                    result
                        .command
                        .diagnostics
                        .push(crate::ProjectDiagnostic::new(
                            crate::ProjectErrorCode::OperationFailed,
                            format!(
                                "generation notification failed after save: {}",
                                js_message(error)
                            ),
                        ));
                }
            }
            Ok(result)
        })
    }

    #[cfg(feature = "memory-first-authoring")]
    fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64> {
        Box::pin(async move {
            let (target, mut snapshot, already_synced) = {
                let resource = self
                    .writable_resource()
                    .map_err(|error| web_port_error("flush session recovery", error))?;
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
            let storage = WebStorage::open(&self.database).await.map_err(|error| {
                crate::session_port::recovery_port_error("flush session recovery", error.into())
            })?;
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
                let mut resource = self
                    .writable_resource()
                    .map_err(|error| web_port_error("flush session recovery", error))?;
                let through = resource.ack_recovery_batch(prepared).map_err(|error| {
                    crate::session_port::recovery_port_error("flush session recovery", error)
                })?;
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
            let mut resource = self
                .writable_resource()
                .map_err(|error| web_port_error("restore session recovery", error))?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "restore session recovery",
                    "external project generation changed",
                ));
            }
            resource
                .restore_recovery_segments(&self.principal, &paths)
                .await
                .map_err(|error| {
                    crate::session_port::recovery_port_error("restore session recovery", error)
                })
        })
    }
    fn begin_import(
        &self,
        budget: crate::ImportBudget,
        expected_revision: ProjectRevision,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ImportRun> {
        Box::pin(async move {
            let mut resource = self.import_resource("begin import", true)?;
            resource
                .begin_import(&self.principal, expected_revision, budget, &context)
                .await
                .map_err(|e| web_port_error("begin import", e.into()))
        })
    }
    fn stage_import_blob<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        bytes: &'a [u8],
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, crate::StagedBlob> {
        Box::pin(async move {
            let mut resource = self.import_resource("stage import blob", true)?;
            resource
                .stage_import_blob(run, &self.principal, bytes, &context)
                .await
                .map_err(|e| web_port_error("stage import blob", e.into()))
        })
    }
    fn seal_import<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, crate::SealedImport> {
        Box::pin(async move {
            let mut resource = self.import_resource("seal import", true)?;
            resource
                .seal_import(run, &self.principal, &context)
                .await
                .map_err(|e| web_port_error("seal import", e.into()))
        })
    }
    fn cancel_import<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            let mut resource = self.import_resource("cancel import", false)?;
            resource
                .cancel_import(run, &self.principal, &context)
                .await
                .map_err(|e| web_port_error("cancel import", e.into()))
        })
    }
    fn retire_import_if_not_published<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: OperationContext,
    ) -> ProjectSessionFuture<'a, bool> {
        Box::pin(async move {
            let mut resource = self.import_resource("retire import if not published", true)?;
            resource
                .retire_import_if_not_published(run, &self.principal, &context)
                .await
                .map_err(|e| web_port_error("retire import if not published", e.into()))
        })
    }

    fn prepare_import_graph(
        &self,
        seal: crate::SealedImport,
        graph: crate::ImportCandidateGraph,
        destination: ProjectEntryRef,
        label: String,
        expected_revision: ProjectRevision,
        context: OperationContext,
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
                        resource
                            .capture_reference_import(request.clone(), seal, graph, &context)
                            .await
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

            resource
                .prepare_import_graph(&request, seal, graph, &context)
                .await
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
            let resource = self
                .writable_resource()
                .map_err(|e| web_port_error("prepare command", e))?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "prepare command",
                    "external generation changed",
                ));
            }
            let request = ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command,
            };
            resource
                .prepare_command(&request)
                .await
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
            let mut resource = self
                .writable_resource()
                .map_err(|e| web_port_error("apply prepared command", e))?;
            if self.generation.has_external_generation(resource.revision()) {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "apply prepared command",
                    "external generation changed",
                ));
            }
            #[cfg(feature = "memory-first-authoring")]
            let plan = match plan.body {
                crate::prepared::PreparedCommandBody::ReferenceImport(prepared) => {
                    if prepared.plan.principal() != &self.principal {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::PermissionDenied,
                            "apply import",
                            "import principal differs from this session",
                        ));
                    }
                    return resource
                        .apply_reference_import(*prepared)
                        .await
                        .map_err(|error| {
                            ProjectSessionPortError::from_command(
                                "apply import",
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
                    "apply prepared command",
                    "plan principal differs from this session",
                ));
            }
            resource.begin_write();
            let mut result = resource.apply_prepared(plan).await;
            resource.finish();
            self.update_settings_index(&mut result, resource.state())
                .await;
            if result.status == ProjectCommandStatus::Applied {
                if let Err(error) = self.generation.publish(result.revision) {
                    // The durable project write has already completed. A failed
                    // cross-tab notification cannot turn Applied into an unknown
                    // result that callers might retry as a second edit.
                    result.diagnostics.push(crate::ProjectDiagnostic::new(
                        crate::ProjectErrorCode::OperationFailed,
                        format!(
                            "project generation notification failed: {}",
                            js_message(error)
                        ),
                    ));
                }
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
            WebProjectSession::execute_command_at_revision(self, command, label, expected_revision)
                .await
                .map_err(|error| web_port_error("execute command at revision", error))
        })
    }

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async move {
            WebProjectSession::execute_command(self, command, label)
                .await
                .map_err(|error| web_port_error("execute command", error))
        })
    }
}

impl ProjectSessionExternalPort for WebProjectSession {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            WebProjectSession::reload_external_changes(self)
                .await
                .map_err(|error| web_port_error("reload external changes", error))
        })
    }

    fn recover_failed_publication_and_reset_history(
        &self,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            let mut resource = self.resource.take().map_err(|error| {
                web_port_error("recover failed publication and reset history", error)
            })?;
            resource.begin_write();
            let result = resource
                .recover_failed_publication_and_reset_history(expected_revision)
                .await;
            let recovered_revision = resource.revision();
            resource.finish();
            result.map_err(|error| {
                web_port_error("recover failed publication and reset history", error.into())
            })?;
            if let Err(error) = self.generation.publish(recovered_revision) {
                // Recovery has already installed a durable, validated Head. A
                // best-effort notification failure must not invite write replay.
                eprintln!(
                    "publication recovery completed at {recovered_revision:?}; cross-tab notification failed: {error:?}"
                );
            }
            Ok(())
        })
    }
}

fn web_port_error(operation: &'static str, error: WebProjectError) -> ProjectSessionPortError {
    let code = match &error {
        WebProjectError::CreationUnknown { .. } | WebProjectError::CreationNeedsOpen { .. } => {
            ProjectSessionErrorCode::RecoveryRequired
        }
        WebProjectError::Storage(error) => {
            return crate::session_port::storage_port_error(operation, error);
        }
        WebProjectError::Json(_)
        | WebProjectError::Manifest(_)
        | WebProjectError::ResourceOperation(_)
        | WebProjectError::Permission(_) => ProjectSessionErrorCode::Internal,
        WebProjectError::ResourceSession(error) => match error {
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
            ProjectResourceSessionError::Json(_)
            | ProjectResourceSessionError::Operation(_)
            | ProjectResourceSessionError::Commit(_) => ProjectSessionErrorCode::Internal,
        },
        WebProjectError::Lease(WebProjectLeaseError::Busy(_)) => ProjectSessionErrorCode::LeaseBusy,
        WebProjectError::Lease(WebProjectLeaseError::Unsupported) => {
            ProjectSessionErrorCode::Unsupported
        }
        WebProjectError::Lease(_) | WebProjectError::Browser(_) => {
            ProjectSessionErrorCode::Transport
        }
        WebProjectError::Command(error) => {
            return ProjectSessionPortError::from_command(
                operation,
                error.code,
                error.message.clone(),
            );
        }
        WebProjectError::InvalidProjectName => ProjectSessionErrorCode::InvalidRequest,
        WebProjectError::BrowserQuery(error) => match error {
            ProjectBrowserQueryError::LocationNotFound { .. } => ProjectSessionErrorCode::NotFound,
            ProjectBrowserQueryError::InvalidLocation { .. } => {
                ProjectSessionErrorCode::InvalidRequest
            }
        },
        WebProjectError::UnsupportedIndexSchema { .. } => ProjectSessionErrorCode::Unsupported,
        WebProjectError::ProjectNotIndexed(_) => ProjectSessionErrorCode::NotFound,
        WebProjectError::ProjectIdentityMismatch { .. }
        | WebProjectError::ExternalGeneration { .. } => ProjectSessionErrorCode::ExternalConflict,
        WebProjectError::ReadOnly | WebProjectError::ExistingSessionReadOnly => {
            ProjectSessionErrorCode::ReadOnly
        }
        WebProjectError::SessionBusy => ProjectSessionErrorCode::Busy,
    };
    ProjectSessionPortError::new(code, operation, error.to_string())
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
struct StoredWebProjectIndex {
    schema_version: u32,
    projects: BTreeMap<ProjectId, WebProjectRecord>,
    /// Imported projects are staged in a separate database before index publication.
    #[serde(default)]
    databases: BTreeMap<ProjectId, String>,
}

pub struct WebProjectIndex {
    storage: WebStorage,
}

impl WebProjectIndex {
    pub async fn open() -> Result<Self, WebProjectError> {
        Ok(Self {
            storage: WebStorage::open(INDEX_DATABASE).await?,
        })
    }

    pub async fn projects(&self) -> Result<Vec<WebProjectRecord>, WebProjectError> {
        let mut projects = self
            .read()
            .await?
            .projects
            .into_values()
            .collect::<Vec<_>>();
        projects.sort_by(|left, right| {
            right
                .last_opened_at
                .cmp(&left.last_opened_at)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok(projects)
    }

    async fn contains(&self, project: ProjectId) -> Result<bool, WebProjectError> {
        Ok(self.read().await?.projects.contains_key(&project))
    }

    async fn upsert(&self, manifest: &ProjectManifest) -> Result<(), WebProjectError> {
        let _lease = WebProjectWriteLease::acquire_index(manifest.project_id).await?;
        let mut index = self.read().await?;
        let now = Utc::now();
        index
            .projects
            .entry(manifest.project_id)
            .and_modify(|record| {
                record.name.clone_from(&manifest.name);
                record.last_opened_at = now;
            })
            .or_insert_with(|| WebProjectRecord {
                project_id: manifest.project_id,
                name: manifest.name.clone(),
                created_at: manifest.created_at,
                last_opened_at: now,
            });
        self.write(&index).await
    }

    /// 恢复只补完原创建的导航映射；同一项目 ID 的导入数据库仍属于外来映射。
    fn validate_creation_mapping(
        index: &StoredWebProjectIndex,
        project: ProjectId,
        database: &str,
        name: &str,
    ) -> Result<(), WebProjectError> {
        if index
            .databases
            .get(&project)
            .is_some_and(|registered| registered != database)
            || index
                .projects
                .get(&project)
                .is_some_and(|record| record.project_id != project || record.name != name)
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::RevisionConflict,
                "creation recovery cannot replace a foreign browser index mapping",
            )
            .into());
        }
        Ok(())
    }

    async fn acknowledge_creation(
        &self,
        project: ProjectId,
        database: &str,
        name: &str,
        created_at: DateTime<Utc>,
    ) -> Result<(), WebProjectError> {
        let _lease = WebProjectWriteLease::acquire_index(project).await?;
        let mut index = self.read().await?;
        Self::validate_creation_mapping(&index, project, database, name)?;
        let now = Utc::now();
        index
            .projects
            .entry(project)
            .and_modify(|record| record.last_opened_at = now)
            .or_insert_with(|| WebProjectRecord {
                project_id: project,
                name: name.into(),
                // 已有索引使用初次 Manifest 时间，不能要求等于重开后的 Catalog 时间。
                created_at,
                last_opened_at: now,
            });
        // false 不能证明原写入没有发生；持真实索引锁，对兼容的原映射重新取得 ACK。
        self.write(&index).await?;
        if self.read().await? != index {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::RecoveryRequired,
                "creation browser index ACK/readback changed",
            )
            .into());
        }
        Ok(())
    }

    async fn read(&self) -> Result<StoredWebProjectIndex, WebProjectError> {
        let path = index_path()?;
        match self
            .storage
            .read_async(&path, &OperationContext::default())
            .await
        {
            Ok(bytes) => {
                let index: StoredWebProjectIndex = serde_json::from_slice(&bytes)?;
                if index.schema_version != INDEX_SCHEMA_VERSION {
                    return Err(WebProjectError::UnsupportedIndexSchema {
                        expected: INDEX_SCHEMA_VERSION,
                        actual: index.schema_version,
                    });
                }
                Ok(index)
            }
            Err(StorageError::NotFound(_)) => Ok(StoredWebProjectIndex {
                schema_version: INDEX_SCHEMA_VERSION,
                projects: BTreeMap::new(),
                databases: BTreeMap::new(),
            }),
            Err(error) => Err(error.into()),
        }
    }

    async fn write(&self, index: &StoredWebProjectIndex) -> Result<(), WebProjectError> {
        let bytes = serde_json::to_vec_pretty(index)?;
        self.storage
            .write_atomic_async(&index_path()?, &bytes, &OperationContext::default())
            .await?;
        Ok(())
    }
}

pub struct WebProjectSession {
    manifest: ProjectManifest,
    #[cfg(feature = "memory-first-authoring")]
    database: String,
    principal: PrincipalContext,
    resource: crate::web_resource_cell::WebResourceCell,
    command_ids: RefCell<SystemIdGenerator>,
    generation: WebProjectGenerationChannel,
    _lease: Option<Rc<WebProjectWriteLease>>,
}

impl WebProjectSession {
    async fn update_settings_index(
        &self,
        result: &mut ProjectCommandResult,
        state: &ProjectResourceState,
    ) {
        if result.status != ProjectCommandStatus::Applied
            || !result
                .diff
                .changes
                .iter()
                .any(|change| matches!(change, crate::ProjectChange::ProjectSettingsChanged { .. }))
        {
            return;
        }
        let mut manifest = self.manifest.clone();
        manifest.apply_settings(&crate::history::settings::current_settings(state));
        let refreshed = async { WebProjectIndex::open().await?.upsert(&manifest).await }.await;
        if let Err(error) = refreshed {
            result.diagnostics.push(crate::ProjectDiagnostic::new(
                crate::ProjectErrorCode::OperationFailed,
                format!("settings were saved; recent-project index refresh failed: {error}"),
            ));
        }
    }
    // Reject session access mode before command preparation or publication, as Desktop does.
    // Resource-level authorization still returns its original PermissionDenied diagnostics.
    fn writable_resource(
        &self,
    ) -> Result<crate::web_resource_cell::WebResourceOperation<'_>, WebProjectError> {
        let resource = self.resource.take()?;
        if resource.access_mode() == ProjectAccessMode::ReadOnly {
            return Err(WebProjectError::ReadOnly);
        }
        Ok(resource)
    }

    #[cfg(feature = "memory-first-authoring")]
    fn discard_session_edits_internal(
        &self,
        command_id: crate::ProjectCommandId,
        label: String,
        project: db::ProjectId,
        expected_revision: ProjectRevision,
        expected_cursor: crate::ProjectEditCursor,
        reconcile_only: bool,
    ) -> ProjectSessionFuture<'_, crate::ProjectSessionDiscardResult> {
        Box::pin(async move {
            let mut resource = self
                .writable_resource()
                .map_err(|e| web_port_error("discard all session edits", e))?;
            if !resource.session_save_needs_reconciliation()
                && self.generation.has_external_generation(resource.revision())
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::ExternalConflict,
                    "discard all session edits",
                    "external generation changed",
                ));
            }
            if resource.session_save_in_progress() {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "discard all session edits",
                    "another frozen publication is active",
                ));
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
            let frozen = if reconcile_only {
                resource.freeze_session_discard_reconciliation(&request, project, expected_cursor)
            } else {
                resource.freeze_session_discard(&request, project, expected_cursor)
            };
            let frozen = match frozen {
                Err(result) => {
                    return Ok(crate::ProjectSessionDiscardResult {
                        command: result.command,
                        from: expected_cursor,
                        to: resource.edit_cursor(),
                    });
                }
                Ok(None) => unreachable!("discard always freezes or validates"),
                Ok(Some(frozen)) => frozen,
            };
            drop(resource);
            let storage = WebHybridStorage::open(&self.database)
                .await
                .map_err(|e| web_port_error("discard all session edits", e.into()))?;
            let completed = frozen.publish(&storage).await;
            let mut resource = self
                .writable_resource()
                .map_err(|e| web_port_error("discard all session edits", e))?;
            let mut result = resource.complete_session_discard(completed, expected_cursor);
            if result.command.status == ProjectCommandStatus::Applied {
                if let Err(e) = self.generation.publish(result.command.revision) {
                    result
                        .command
                        .diagnostics
                        .push(crate::ProjectDiagnostic::new(
                            crate::ProjectErrorCode::OperationFailed,
                            format!(
                                "generation notification failed after discard: {}",
                                js_message(e)
                            ),
                        ));
                }
            }
            Ok(result)
        })
    }

    fn import_resource(
        &self,
        operation: &'static str,
        check_external: bool,
    ) -> Result<crate::web_resource_cell::WebResourceOperation<'_>, ProjectSessionPortError> {
        let resource = self
            .writable_resource()
            .map_err(|e| web_port_error(operation, e))?;
        if check_external && self.generation.has_external_generation(resource.revision()) {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::ExternalConflict,
                operation,
                "external generation changed",
            ));
        }
        Ok(resource)
    }
    async fn create(project: ProjectId, name: &str) -> Result<Self, WebProjectError> {
        Self::create_with_profile(project, name, None, Vec::new()).await
    }
    async fn create_with_profile(
        project: ProjectId,
        name: &str,
        template: Option<crate::reference_format::RegisteredTemplate>,
        domains: Vec<std::sync::Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<Self, WebProjectError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(WebProjectError::InvalidProjectName);
        }
        let lease = Rc::new(WebProjectWriteLease::acquire(project).await?);
        let manifest = ProjectManifest::new(project, name);
        let settings = manifest.settings();
        let storage = WebHybridStorage::open(&project_database_name(project)).await?;
        let principal = local_principal(project, "web");
        let mut catalog = ResourceCatalog::new(project, name);
        catalog.project_metadata = Some(settings.metadata());
        bootstrap_local_permissions(&mut catalog, &principal, "web")?;
        let mut state = ProjectResourceState::new(catalog, manifest.entrypoints.clone())?;
        let mut ids = SystemIdGenerator;
        let mut creation_budget = crate::reference_format::Budget::cold();
        crate::reference_format::populate_template(
            &mut state,
            template.as_ref(),
            &domains,
            &principal,
            &mut ids,
            &mut creation_budget,
        )
        .map_err(ProjectResourceSessionError::Command)?;
        let resource = ProjectResourceSession::create_with_domains_budgeted(
            storage,
            state,
            settings,
            ids,
            db::HistoryLimits::default(),
            domains,
            principal.clone(),
            crate::ProjectReferenceWriterGuard::web(lease.clone()),
            creation_budget,
        )
        .await
        .map_err(|error| {
            if let ProjectResourceSessionError::CreationPublication { recovery, .. } = &error {
                WebProjectError::CreationUnknown {
                    context: crate::ProjectCreationRecoveryContext {
                        publication: recovery.clone(),
                        stage: crate::ProjectCreationRecoveryStage::HeadPublication,
                        rename_confirmed: false,
                        target: crate::ProjectStoreRecord {
                            project_id: project,
                            name: name.into(),
                            locator: crate::ProjectLocator::BrowserProject(project),
                        },
                        retained_locator: Some(crate::ProjectLocator::BrowserProject(project)),
                        browser_database: Some(project_database_name(project)),
                        index_registered: false,
                    },
                    error: Box::new(WebProjectError::ResourceSession(error)),
                }
            } else {
                WebProjectError::ResourceSession(error)
            }
        })?;
        let publication = resource.creation_publication_context().ok_or_else(|| {
            WebProjectError::Browser(
                "confirmed creation omitted original publication context".into(),
            )
        })?;
        let generation = WebProjectGenerationChannel::open(project).map_err(|e| {
            WebProjectError::CreationNeedsOpen {
                context: crate::ProjectCreationRecoveryContext {
                    publication: publication.clone(),
                    stage: crate::ProjectCreationRecoveryStage::BrowserNotification,
                    rename_confirmed: false,
                    target: crate::ProjectStoreRecord {
                        project_id: project,
                        name: name.into(),
                        locator: crate::ProjectLocator::BrowserProject(project),
                    },
                    retained_locator: Some(crate::ProjectLocator::BrowserProject(project)),
                    browser_database: Some(project_database_name(project)),
                    index_registered: false,
                },
                error: Box::new(WebProjectError::Browser(js_message(e))),
            }
        })?;
        Ok(Self {
            manifest,
            #[cfg(feature = "memory-first-authoring")]
            database: project_database_name(project),
            principal,
            resource: crate::web_resource_cell::WebResourceCell::new(resource),
            command_ids: RefCell::new(SystemIdGenerator),
            generation,
            _lease: Some(lease),
        })
    }
    async fn open(
        project: ProjectId,
        access_mode: ProjectAccessMode,
        database: &str,
    ) -> Result<Self, WebProjectError> {
        Self::open_with_domains(project, access_mode, database, Vec::new()).await
    }
    async fn open_with_domains(
        project: ProjectId,
        access_mode: ProjectAccessMode,
        database: &str,
        domains: Vec<std::sync::Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<Self, WebProjectError> {
        let before = WebHybridStorage::open(database).await?;
        let context = OperationContext::default().with_budget(1024 * 1024);
        let before_bootstrap = before.read_async(&manifest_path()?, &context).await?;
        let bootstrap: db::ProjectBootstrap = serde_json::from_slice(&before_bootstrap)?;
        bootstrap.validate()?;
        if bootstrap.project != project {
            return Err(WebProjectError::ProjectIdentityMismatch {
                requested: project,
                stored: bootstrap.project,
            });
        }
        let head_path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )?;
        let before_head = before.read_async(&head_path, &context).await?;
        let lease = match access_mode {
            ProjectAccessMode::ReadOnly => None,
            ProjectAccessMode::Writable => Some(WebProjectWriteLease::acquire(project).await?),
        };
        if before.read_async(&manifest_path()?, &context).await? != before_bootstrap
            || before.read_async(&head_path, &context).await? != before_head
        {
            return Err(WebProjectError::Browser(
                "project changed while acquiring writer guard".into(),
            ));
        }
        Self::open_with_lease_and_domains(project, access_mode, database, lease, domains).await
    }
    async fn open_with_lease(
        project: ProjectId,
        access_mode: ProjectAccessMode,
        database: &str,
        lease: Option<WebProjectWriteLease>,
    ) -> Result<Self, WebProjectError> {
        Self::open_with_lease_and_domains(project, access_mode, database, lease, Vec::new()).await
    }
    async fn open_with_lease_and_domains(
        project: ProjectId,
        access_mode: ProjectAccessMode,
        database: &str,
        lease: Option<WebProjectWriteLease>,
        domains: Vec<std::sync::Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<Self, WebProjectError> {
        let lease = lease.map(Rc::new);
        let storage = WebHybridStorage::open(database).await?;
        let resource = ProjectResourceSession::open_with_domains(
            storage,
            access_mode,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            domains,
            lease
                .as_ref()
                .map(|l| crate::ProjectReferenceWriterGuard::web(l.clone())),
        )
        .await?;
        if resource.state().catalog.project_id != project {
            return Err(WebProjectError::ProjectIdentityMismatch {
                requested: project,
                stored: resource.state().catalog.project_id,
            });
        }
        let settings = resource
            .reference_settings()
            .ok_or_else(|| WebProjectError::Browser("verified project settings missing".into()))?;
        let mut manifest = ProjectManifest::new(project, &settings.name);
        manifest.apply_settings(&settings);
        manifest.created_at = resource.state().catalog.created_at;
        manifest.updated_at = resource.state().catalog.updated_at;
        let generation = WebProjectGenerationChannel::open(project)
            .map_err(|e| WebProjectError::Browser(js_message(e)))?;
        Ok(Self {
            manifest,
            #[cfg(feature = "memory-first-authoring")]
            database: database.into(),
            principal: local_principal(project, "web"),
            resource: crate::web_resource_cell::WebResourceCell::new(resource),
            command_ids: RefCell::new(SystemIdGenerator),
            generation,
            _lease: lease,
        })
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn storage_tier(&self) -> Result<WebStorageTier, WebProjectError> {
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .storage()
            .tier())
    }

    pub fn access_mode(&self) -> Result<ProjectAccessMode, WebProjectError> {
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .access_mode())
    }

    pub fn revision(&self) -> Result<ProjectRevision, WebProjectError> {
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .revision())
    }

    pub fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, WebProjectError> {
        let resource = self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?;
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            resource.state(),
            resource.revision(),
            resource.access_mode() == ProjectAccessMode::ReadOnly,
        ))
    }

    pub fn current_browser_snapshot(
        &self,
        location: Option<&ProjectEntryRef>,
    ) -> Result<ProjectExplorerSnapshot, WebProjectError> {
        let resource = self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?;
        Ok(project_browser_snapshot_from_resource_state(
            &self.manifest,
            resource.state(),
            resource.revision(),
            resource.access_mode() == ProjectAccessMode::ReadOnly,
            location,
        )?)
    }

    pub fn history_state(&self) -> Result<ProjectHistoryState, WebProjectError> {
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .history_state())
    }

    pub fn current_catalog(&self) -> Result<ResourceCatalog, WebProjectError> {
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .state()
            .catalog
            .clone())
    }

    pub fn entry(&self, key: &str) -> Result<Option<ProjectEntryRef>, WebProjectError> {
        Ok(self
            .current_explorer_snapshot()?
            .entries
            .into_iter()
            .find(|entry| web_entry_key(&entry.key) == key)
            .map(|entry| entry.key))
    }

    pub fn register_domain_adapter(
        &self,
        adapter: std::sync::Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), WebProjectError> {
        self.resource
            .try_borrow_mut()
            .map_err(|_| WebProjectError::SessionBusy)?
            .register_domain_adapter(adapter)?;
        Ok(())
    }

    pub fn registered_domain_adapter_count(&self) -> Result<usize, WebProjectError> {
        Ok(self
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .domain_adapter_count())
    }

    pub async fn execute_command(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
    ) -> Result<ProjectCommandResult, WebProjectError> {
        self.execute_bound_command(command, label, None).await
    }

    pub async fn execute_command_at_revision(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        expected_revision: ProjectRevision,
    ) -> Result<ProjectCommandResult, WebProjectError> {
        self.execute_bound_command(command, label, Some(expected_revision))
            .await
    }

    async fn execute_bound_command(
        &self,
        command: ProjectCommand,
        label: impl Into<String>,
        expected_revision: Option<ProjectRevision>,
    ) -> Result<ProjectCommandResult, WebProjectError> {
        let mut resource = self.writable_resource()?;
        let current = resource.revision();
        if self.generation.has_external_generation(current) {
            return Err(WebProjectError::ExternalGeneration {
                current,
                observed: self.generation.observed_revision(),
                dirty: resource.has_uncommitted_changes(),
            });
        }
        let command_id = self
            .command_ids
            .try_borrow_mut()
            .map_err(|_| WebProjectError::SessionBusy)?
            .generate::<ProjectCommandId>();
        let request = ProjectCommandRequest {
            command_id,
            expected_revision: expected_revision.unwrap_or(current),
            principal: self.principal.clone(),
            label: label.into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        resource.begin_write();
        let mut result = resource.execute(&request).await;
        resource.finish();
        self.update_settings_index(&mut result, resource.state())
            .await;
        if result.status == ProjectCommandStatus::Applied {
            if let Err(error) = self.generation.publish(result.revision) {
                result.diagnostics.push(crate::ProjectDiagnostic::new(
                    crate::ProjectErrorCode::OperationFailed,
                    format!(
                        "project was saved; generation notification failed: {}",
                        js_message(error)
                    ),
                ));
            }
        }
        Ok(result)
    }

    pub async fn reload_external_changes(&self) -> Result<(), WebProjectError> {
        let mut resource = self.resource.take()?;
        resource.begin_write();
        let result = resource.reload_from_storage().await;
        resource.finish();
        result?;
        Ok(())
    }
}

pub struct WebProjectSessionRegistry {
    index: WebProjectIndex,
    sessions: RefCell<BTreeMap<ProjectId, Weak<WebProjectSession>>>,
}

impl WebProjectSessionRegistry {
    pub async fn open() -> Result<Self, WebProjectError> {
        Ok(Self {
            index: WebProjectIndex::open().await?,
            sessions: RefCell::new(BTreeMap::new()),
        })
    }

    /// Resolve the registered physical database without opening an author
    /// Session. Migration must retire every old local Session before leasing.
    pub(crate) async fn migration_database(
        &self,
        project: ProjectId,
    ) -> Result<String, WebProjectError> {
        if self.current(project).is_some() {
            return Err(WebProjectError::SessionBusy);
        }
        if !self.index.contains(project).await? {
            return Err(WebProjectError::ProjectNotIndexed(project));
        }
        Ok(self
            .index
            .read()
            .await?
            .databases
            .get(&project)
            .cloned()
            .unwrap_or_else(|| project_database_name(project)))
    }

    pub async fn projects(&self) -> Result<Vec<WebProjectRecord>, WebProjectError> {
        self.index.projects().await
    }

    pub async fn create_project(
        &self,
        name: &str,
    ) -> Result<Rc<WebProjectSession>, WebProjectError> {
        self.create_project_with_profile(name, None, Vec::new())
            .await
    }
    pub(crate) async fn create_project_with_profile(
        &self,
        name: &str,
        template: Option<crate::reference_format::RegisteredTemplate>,
        domains: Vec<std::sync::Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<Rc<WebProjectSession>, WebProjectError> {
        let project = SystemIdGenerator.generate::<ProjectId>();
        let session = Rc::new(
            WebProjectSession::create_with_profile(project, name, template, domains).await?,
        );
        let publication = session
            .resource
            .try_borrow()
            .map_err(|_| WebProjectError::SessionBusy)?
            .creation_publication_context()
            .ok_or_else(|| {
                WebProjectError::Browser(
                    "confirmed creation omitted original publication context".into(),
                )
            })?;
        self.index
            .upsert(session.manifest())
            .await
            .map_err(|error| WebProjectError::CreationNeedsOpen {
                context: crate::ProjectCreationRecoveryContext {
                    publication,
                    stage: crate::ProjectCreationRecoveryStage::BrowserIndex,
                    rename_confirmed: false,
                    target: crate::ProjectStoreRecord {
                        project_id: project,
                        name: session.manifest().name.clone(),
                        locator: crate::ProjectLocator::BrowserProject(project),
                    },
                    retained_locator: Some(crate::ProjectLocator::BrowserProject(project)),
                    browser_database: Some(project_database_name(project)),
                    index_registered: false,
                },
                error: Box::new(error),
            })?;
        self.sessions
            .borrow_mut()
            .insert(project, Rc::downgrade(&session));
        Ok(session)
    }

    pub(crate) async fn recover_project_creation(
        &self,
        mut context: crate::ProjectCreationRecoveryContext,
        domains: Vec<std::sync::Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<Rc<WebProjectSession>, WebProjectError> {
        crate::ProjectCreationRecoveryRequest::new(context.clone()).validate()?;
        let project = context.publication.project();
        let database = project_database_name(project);
        let locator = crate::ProjectLocator::BrowserProject(project);
        if context.target.project_id != project
            || context.target.locator != locator
            || context.retained_locator.as_ref() != Some(&locator)
            || context.browser_database.as_deref() != Some(database.as_str())
            || context.rename_confirmed
            || !matches!(
                context.stage,
                crate::ProjectCreationRecoveryStage::HeadPublication
                    | crate::ProjectCreationRecoveryStage::BrowserNotification
                    | crate::ProjectCreationRecoveryStage::BrowserIndex
                    | crate::ProjectCreationRecoveryStage::Open
            )
            || (context.index_registered
                && !matches!(
                    context.stage,
                    crate::ProjectCreationRecoveryStage::BrowserIndex
                        | crate::ProjectCreationRecoveryStage::Open
                ))
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "creation recovery browser coordinates are inconsistent",
            )
            .into());
        }
        if self.current(project).is_some() {
            // 活动 Session 独占其发布 lane 和租约，不另建 writer 或旁路恢复作业。
            return Err(WebProjectError::CreationUnknown {
                context,
                error: Box::new(WebProjectError::SessionBusy),
            });
        }
        // 标志只是待核对的观察值；返回的索引确认只能来自本次真实后端 ACK。
        context.index_registered = false;
        let lease = WebProjectWriteLease::acquire(project)
            .await
            .map_err(|error| WebProjectError::CreationUnknown {
                context: context.clone(),
                error: Box::new(error.into()),
            })?;
        let lease = Rc::new(lease);
        let guard = crate::ProjectReferenceWriterGuard::web(lease.clone());
        let storage = WebHybridStorage::open(&database).await.map_err(|error| {
            WebProjectError::CreationUnknown {
                context: context.clone(),
                error: Box::new(error.into()),
            }
        })?;
        let allow_initial_source = {
            let _index_lease =
                WebProjectWriteLease::acquire_index(project)
                    .await
                    .map_err(|error| WebProjectError::CreationUnknown {
                        context: context.clone(),
                        error: Box::new(error.into()),
                    })?;
            let index =
                self.index
                    .read()
                    .await
                    .map_err(|error| WebProjectError::CreationUnknown {
                        context: context.clone(),
                        error: Box::new(error),
                    })?;
            WebProjectIndex::validate_creation_mapping(
                &index,
                project,
                &database,
                &context.target.name,
            )
            .map_err(|error| WebProjectError::CreationUnknown {
                context: context.clone(),
                error: Box::new(error),
            })?;
            // 已登记项目丢失 HEAD 不能凭旧创建提示回退为初始作品；此限制来自
            // 真实索引，而非 hint。持续持有的项目租约阻止同项目再登记。
            !index.projects.contains_key(&project) && !index.databases.contains_key(&project)
        };
        let confirmed = crate::creation_recovery::recover_publication(
            &storage,
            &context.publication,
            &guard,
            &domains,
            db::HistoryLimits::default(),
            allow_initial_source,
            &context.target.name,
        )
        .await
        .map_err(|error| WebProjectError::CreationUnknown {
            context: context.clone(),
            error: Box::new(error.into()),
        })?;
        if confirmed.name() != context.target.name.as_str() {
            context.target.name = confirmed.name().into();
            context.stage = crate::ProjectCreationRecoveryStage::BrowserNotification;
            return Err(WebProjectError::CreationNeedsOpen {
                context,
                error: Box::new(
                    crate::ProjectCommandError::new(
                        crate::ProjectErrorCode::InvalidRequest,
                        "creation recovery name differs from the original verified candidate",
                    )
                    .into(),
                ),
            });
        }
        context.stage = crate::ProjectCreationRecoveryStage::BrowserNotification;
        let generation = WebProjectGenerationChannel::open(project).map_err(|error| {
            WebProjectError::CreationNeedsOpen {
                context: context.clone(),
                error: Box::new(WebProjectError::Browser(js_message(error))),
            }
        })?;
        generation
            .publish(ProjectRevision::new(1))
            .map_err(|error| WebProjectError::CreationNeedsOpen {
                context: context.clone(),
                error: Box::new(WebProjectError::Browser(js_message(error))),
            })?;
        context.stage = crate::ProjectCreationRecoveryStage::BrowserIndex;
        self.index
            .acknowledge_creation(project, &database, confirmed.name(), confirmed.created_at())
            .await
            .map_err(|error| WebProjectError::CreationNeedsOpen {
                context: context.clone(),
                error: Box::new(error),
            })?;
        context.index_registered = true;
        context.stage = crate::ProjectCreationRecoveryStage::Open;
        // 持同一真实写租约打开完整验证后的原结果，不重复模板或身份分配。
        let resource =
            ProjectResourceSession::open_confirmed_creation(storage, confirmed, SystemIdGenerator)
                .await
                .map_err(|error| WebProjectError::CreationNeedsOpen {
                    context: context.clone(),
                    error: Box::new(error.into()),
                })?;
        let settings =
            resource
                .reference_settings()
                .ok_or_else(|| WebProjectError::CreationNeedsOpen {
                    context: context.clone(),
                    error: Box::new(WebProjectError::Browser(
                        "recovered project settings missing".into(),
                    )),
                })?;
        let mut manifest = ProjectManifest::new(project, &settings.name);
        manifest.apply_settings(&settings);
        manifest.created_at = resource.state().catalog.created_at;
        manifest.updated_at = resource.state().catalog.updated_at;
        let session = Rc::new(WebProjectSession {
            manifest,
            #[cfg(feature = "memory-first-authoring")]
            database,
            principal: local_principal(project, "web"),
            resource: crate::web_resource_cell::WebResourceCell::new(resource),
            command_ids: RefCell::new(SystemIdGenerator),
            generation,
            _lease: Some(lease),
        });
        self.sessions
            .borrow_mut()
            .insert(project, Rc::downgrade(&session));
        Ok(session)
    }

    /// Import a complete saved workspace. Index publication is the visibility boundary;
    /// neither partial staging nor duplicate identity can replace a registered project.
    pub async fn import_project(
        &self,
        request: crate::ProjectImportRequest,
    ) -> Result<Rc<WebProjectSession>, crate::ProjectStoreError> {
        use crate::{ProjectStoreError, ProjectStoreErrorCode};
        let store_error = |error: WebProjectError| {
            let code = match &error {
                WebProjectError::Lease(WebProjectLeaseError::Busy(_)) => {
                    ProjectStoreErrorCode::LeaseBusy
                }
                _ => ProjectStoreErrorCode::StorageUnavailable,
            };
            ProjectStoreError::provider_with_code(code, "import project", error)
        };
        let validated = crate::project_import::validate(request).await?;
        let project = validated.manifest.project_id;
        if self.index.contains(project).await.map_err(store_error)? {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::AlreadyExists,
                "import project",
                "浏览器中已存在相同身份的项目，请从“打开项目”中打开；导入不会覆盖已有项目",
            ));
        }
        let project_lease = WebProjectWriteLease::acquire(project)
            .await
            .map_err(|error| store_error(error.into()))?;
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let database = format!("cell-baseline-1-project-import-{project}-{unique}");
        let storage = WebHybridStorage::open(&database)
            .await
            .map_err(|error| store_error(error.into()))?;
        let context = OperationContext::default().with_budget(crate::PROJECT_IMPORT_MAX_FILE_BYTES);
        let staged = async {
            for path in &validated.paths {
                let bytes = validated.storage.read_async(path, &context).await?;
                storage.write_atomic_async(path, &bytes, &context).await?;
            }
            WebProjectSession::open_with_lease(
                project,
                ProjectAccessMode::Writable,
                &database,
                Some(project_lease),
            )
            .await
        }
        .await;
        let session = match staged {
            Ok(session) => Rc::new(session),
            Err(error) => {
                // Only this attempt's fresh database is affected. No index entry exists yet.
                cleanup_import_storage(&storage).await;
                return Err(store_error(error));
            }
        };
        // Serialize all registry updates across tabs; reread under the lock to avoid
        // overwriting another project's registration with a stale index snapshot.
        let _index_lease = match WebProjectWriteLease::acquire_index(project).await {
            Ok(lease) => lease,
            Err(error) => {
                cleanup_import_storage(&storage).await;
                return Err(store_error(error.into()));
            }
        };
        let mut index = match self.index.read().await {
            Ok(index) => index,
            Err(error) => {
                cleanup_import_storage(&storage).await;
                return Err(store_error(error));
            }
        };
        if index.projects.contains_key(&project) {
            cleanup_import_storage(&storage).await;
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::AlreadyExists,
                "import project",
                "项目已导入，未覆盖已有项目",
            ));
        }
        let manifest = session.manifest();
        index.projects.insert(
            project,
            WebProjectRecord {
                project_id: project,
                name: manifest.name.clone(),
                created_at: manifest.created_at,
                last_opened_at: Utc::now(),
            },
        );
        index.databases.insert(project, database);
        // A write error may have an unknown result: retain staged data, never auto-retry.
        self.index.write(&index).await.map_err(store_error)?;
        self.sessions
            .borrow_mut()
            .insert(project, Rc::downgrade(&session));
        Ok(session)
    }

    pub async fn open_project(
        &self,
        project: ProjectId,
        access_mode: ProjectAccessMode,
    ) -> Result<Rc<WebProjectSession>, WebProjectError> {
        self.open_project_with_domains(project, access_mode, Vec::new())
            .await
    }
    pub(crate) async fn open_project_with_domains(
        &self,
        project: ProjectId,
        access_mode: ProjectAccessMode,
        domains: Vec<std::sync::Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<Rc<WebProjectSession>, WebProjectError> {
        if let Some(session) = self.current(project) {
            if access_mode == ProjectAccessMode::Writable
                && session.access_mode()? == ProjectAccessMode::ReadOnly
            {
                return Err(WebProjectError::ExistingSessionReadOnly);
            }
            return Ok(session);
        }
        if !self.index.contains(project).await? {
            return Err(WebProjectError::ProjectNotIndexed(project));
        }
        let database = self
            .index
            .read()
            .await?
            .databases
            .get(&project)
            .cloned()
            .unwrap_or_else(|| project_database_name(project));
        let session = Rc::new(
            WebProjectSession::open_with_domains(project, access_mode, &database, domains).await?,
        );
        self.index.upsert(session.manifest()).await?;
        let mut sessions = self.sessions.borrow_mut();
        if let Some(existing) = sessions.get(&project).and_then(Weak::upgrade) {
            return Ok(existing);
        }
        sessions.insert(project, Rc::downgrade(&session));
        sessions.retain(|_, session| session.strong_count() > 0);
        Ok(session)
    }

    /// Refresh navigation metadata after a successful open, including cached sessions.
    pub async fn remember_opened_project(&self, project: ProjectId) -> Result<(), WebProjectError> {
        let session = self
            .current(project)
            .ok_or(WebProjectError::ProjectNotIndexed(project))?;
        self.index.upsert(&session.manifest).await
    }

    pub fn current(&self, project: ProjectId) -> Option<Rc<WebProjectSession>> {
        self.sessions.borrow().get(&project).and_then(Weak::upgrade)
    }

    pub fn live_session_count(&self) -> usize {
        self.sessions
            .borrow()
            .values()
            .filter(|session| session.strong_count() > 0)
            .count()
    }
}

fn project_database_name(project: ProjectId) -> String {
    format!("cell-baseline-1-project-{project}")
}

/// Best effort cleanup of an attempt-owned, never-registered database. Remove individual
/// files through HybridStorage so Content mirrors and their stamps are removed together.
async fn cleanup_import_storage(storage: &WebHybridStorage) {
    let Ok(root) = VirtualPath::new(StorageScheme::Project, "") else {
        return;
    };
    let mut pending = vec![root];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = storage.list_async(&directory).await else {
            continue;
        };
        for entry in entries {
            if entry.is_directory {
                pending.push(entry.path);
            } else {
                let _ = storage.remove_async(&entry.path).await;
            }
        }
    }
}

fn manifest_path() -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, MANIFEST_PATH)
}

fn index_path() -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::User, INDEX_PATH)
}

fn js_message(value: wasm_bindgen::JsValue) -> String {
    value.as_string().unwrap_or_else(|| format!("{value:?}"))
}

fn web_entry_key(entry: &ProjectEntryRef) -> String {
    match entry {
        ProjectEntryRef::Project { id } => id.to_string(),
        ProjectEntryRef::Folder { path } => format!("folder:{}", path.as_str()),
        ProjectEntryRef::Asset { id } => id.to_string(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WebProjectError {
    #[error("original browser creation result is unknown: {error}")]
    CreationUnknown {
        context: crate::ProjectCreationRecoveryContext,
        error: Box<WebProjectError>,
    },
    #[error("browser project was published but requires opening/index completion: {error}")]
    CreationNeedsOpen {
        context: crate::ProjectCreationRecoveryContext,
        error: Box<WebProjectError>,
    },
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Manifest(#[from] db::ProjectLayoutError),
    #[error(transparent)]
    ResourceSession(#[from] ProjectResourceSessionError),
    #[error(transparent)]
    ResourceOperation(#[from] crate::ProjectResourceOperationError),
    #[error(transparent)]
    Permission(#[from] cell_permission::PermissionError),
    #[error(transparent)]
    Lease(#[from] crate::WebProjectLeaseError),
    #[error(transparent)]
    Command(#[from] crate::ProjectCommandError),
    #[error(transparent)]
    BrowserQuery(#[from] ProjectBrowserQueryError),
    #[error("browser project service failed: {0}")]
    Browser(String),
    #[error("project name cannot be empty")]
    InvalidProjectName,
    #[error("web project index schema {actual} is unsupported; expected {expected}")]
    UnsupportedIndexSchema { expected: u32, actual: u32 },
    #[error("project {0} is not present in the browser project index")]
    ProjectNotIndexed(ProjectId),
    #[error("requested project {requested} differs from stored project {stored}")]
    ProjectIdentityMismatch {
        requested: ProjectId,
        stored: ProjectId,
    },
    #[error("project already has a read-only session and cannot be silently upgraded")]
    ExistingSessionReadOnly,
    #[error("project session is read-only")]
    ReadOnly,
    #[error("web project session is already executing another operation")]
    SessionBusy,
    #[error(
        "another browser tab published project revision {observed:?}; current revision is {current:?}, dirty={dirty}"
    )]
    ExternalGeneration {
        current: ProjectRevision,
        observed: ProjectRevision,
        dirty: bool,
    },
}

#[cfg(test)]
#[path = "prepared_outcome_web_tests.rs"]
mod prepared_outcome_web_tests;

#[cfg(test)]
#[path = "creation_recovery_web_tests.rs"]
mod creation_recovery_web_tests;

#[cfg(all(test, feature = "memory-first-authoring"))]
#[path = "reference_save_projection_port_tests.rs"]
pub(crate) mod reference_save_projection_port_tests;

#[cfg(feature = "memory-first-authoring")]
impl WebProjectSession {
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
                    return Ok(resource.apply_prepared_session_edit(plan).await);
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
