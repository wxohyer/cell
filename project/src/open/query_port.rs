//! `DesktopProjectSession` 的 `ProjectSessionQueryPort` 只读查询端口实现。

use super::*;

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

