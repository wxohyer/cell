//! `DesktopProjectSession` 的 `ProjectSessionCommandPort` 命令执行与保存端口实现。

use super::*;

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

