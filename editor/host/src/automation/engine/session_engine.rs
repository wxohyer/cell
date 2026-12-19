//! Session lifecycle operations in the original Automation receipt and authority lane.
use super::*;

#[cfg(feature = "memory-authoring-test")]
pub(super) fn recovery_report_value(
    report: &cell_project::session_recovery::RecoveryRestoreReport,
    expected_cursor: cell_project::ProjectEditCursor,
) -> Value {
    json!({"status":"restored","expected_cursor":expected_cursor,
        "restored_through_seq":report.restored_through_seq,
        "saved_through_seq":report.saved_through_seq,
        "recovery_synced_seq":report.recovery_synced_seq,
        "frame_count":report.frame_count,"ignored_tail_bytes":report.ignored_tail_bytes})
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn retain_new_request(
    source: &mut SourceLease,
    request: &Request,
) -> Result<(), BridgeError> {
    match request {
        Request::DiscardAll { expected_revision } => {
            if source.author_cursor.is_none() {
                return Err(BridgeError::unsupported(
                    "discard requires the original Session authoring protocol",
                ));
            }
            if *expected_revision != source.published_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "discard revision differs from original context",
                ));
            }
            source.original_write = Some(OriginalWrite::Discard {
                command_id: cell_id::SystemIdGenerator.generate(),
                label: "明确放弃全部未发布作者状态".into(),
            });
        }
        Request::RecoveryRestore { candidate } => {
            candidate.validate()?;
            if !candidate.base_matches_current_head {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "selected recovery epoch is stale",
                ));
            }
            let before_cursor = source.author_cursor.ok_or_else(|| {
                BridgeError::unsupported("recovery requires original Session author cursor")
            })?;
            source.original_write = Some(OriginalWrite::Restore(
                cell_project::session_recovery::RecoveryReconciliationRequest {
                    project: source.project,
                    expected_published_revision: source.published_revision,
                    before_cursor,
                    expected_cursor: cell_project::ProjectEditCursor {
                        session: candidate.session,
                        seq: candidate.last_seq,
                    },
                    base_head: candidate.base_head,
                    first_seq: candidate.first_seq,
                    segment_count: candidate.paths.len(),
                    trailing_bytes: candidate.trailing_bytes,
                },
            ));
        }
        _ => {}
    }
    Ok(())
}

#[cfg(feature = "memory-authoring-test")]
fn project_requirements(
    project: db::ProjectId,
    capabilities: &[&str],
) -> Vec<AuthorizationRequirement> {
    let scope = "project"
        .parse::<cell_permission::ScopePath>()
        .expect("project scope")
        .child(project.to_string())
        .expect("typed project scope");
    capabilities
        .iter()
        .map(|capability| AuthorizationRequirement {
            capability: capability.parse().expect("built-in capability"),
            scope: scope.clone(),
        })
        .collect()
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn authorize_lifecycle_request(
    source: &SourceLease,
    request: &Request,
    ctx: &HostContext<'_>,
) -> Result<(), BridgeError> {
    let (operation, requirements) = match request {
        Request::DiscardAll { .. } => (
            "session.discard",
            project_requirements(source.project, &["project.session.discard"]),
        ),
        Request::RecoveryRestore { .. } => (
            "recovery.restore",
            project_requirements(
                source.project,
                &[
                    "project.domain.edit",
                    "project.resource.restore",
                    "project.settings.edit",
                ],
            ),
        ),
        Request::RecoveryReconcile { .. } => match source
            .original_write
            .as_ref()
            .expect("original proof checked")
        {
            OriginalWrite::Import { requirements, .. } => ("command.apply", requirements.clone()),
            OriginalWrite::Save {
                scope,
                requirements,
                ..
            } => (
                match scope {
                    cell_project::ProjectSessionSaveScope::Project => "project.save_all",
                    cell_project::ProjectSessionSaveScope::Document(_) => "document.save",
                    cell_project::ProjectSessionSaveScope::Settings => "project.save_settings",
                },
                requirements.clone(),
            ),
            OriginalWrite::Discard { .. } => (
                "session.discard",
                project_requirements(source.project, &["project.session.discard"]),
            ),
            OriginalWrite::Restore(_) => (
                "recovery.restore",
                project_requirements(
                    source.project,
                    &[
                        "project.domain.edit",
                        "project.resource.restore",
                        "project.settings.edit",
                    ],
                ),
            ),
        },
        _ => return Ok(()),
    };
    if !(ctx.authorize)(operation, &requirements)
        || !(ctx.authorize)("command.apply", &requirements)
        || matches!(request, Request::RecoveryReconcile { .. })
            && !(ctx.authorize)("recovery.reconcile", &requirements)
    {
        return Err(BridgeError::new(
            "permission_denied",
            "original affected project requirements are outside the current Host grant",
        ));
    }
    Ok(())
}

impl Automation {
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn reconciliation_source(
        &self,
        operation: &str,
        ctx: &HostContext<'_>,
    ) -> Result<SourceLease, BridgeError> {
        if operation.is_empty() || operation.len() > 128 {
            return Err(BridgeError::new(
                "invalid_request",
                "original operation ID must contain 1..128 bytes",
            ));
        }
        let operation = canonical_operation_id(operation);
        let source = self.unresolved_sources.get(&operation).ok_or_else(|| BridgeError::new("recovery_required", "original operation has no retained uncertain publication/restore; query its original receipt"))?;
        if source.generation != ctx.session_generation
            || ctx
                .session
                .as_ref()
                .is_none_or(|session| !ProjectSessionHandle::ptr_eq(session, &source.session))
        {
            return Err(BridgeError::new(
                "instance_changed",
                "original uncertain operation does not belong to this retained Session",
            ));
        }
        if source.original_write.is_none() {
            return Err(BridgeError::new(
                "recovery_required",
                "this original uncertain author operation has no frozen publication/restore reconciliation contract; do not replay",
            ));
        }
        Ok(source.clone())
    }

    /// Terminal receipt is returned in this same response before ingress retirement.
    /// The Host callback only records intent; actual release follows all socket replies.
    pub(super) fn start_session_close(
        &mut self,
        id: String,
        expected_revision: cell_project::ProjectRevision,
        ctx: &HostContext<'_>,
        host: &mut dyn FnMut(ViewIntent) -> Reply,
    ) -> Reply {
        if self.instance().host_kind != HostKind::HeadlessSession {
            return Err(BridgeError::unsupported(
                "session close is not implemented by this Host",
            ));
        }
        if self.receipts.len() >= MAX_OPERATIONS
            || self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES
        {
            return Err(BridgeError::new(
                "budget_exceeded",
                "operation registry is full",
            ));
        }
        let result = (|| {
            ctx.admission.check(OperationClass::SaveHistory)?;
            #[cfg(feature = "memory-authoring-test")]
            let close_requirements = project_requirements(
                ctx.session
                    .as_ref()
                    .ok_or_else(|| BridgeError::new("not_found", "Session is not bound"))?
                    .manifest()
                    .project_id,
                &["project.domain.commit"],
            );
            #[cfg(not(feature = "memory-authoring-test"))]
            let close_requirements = Vec::new();
            if !(ctx.authorize)("session.close", &close_requirements) {
                return denied();
            }
            let session = ctx
                .session
                .as_ref()
                .ok_or_else(|| BridgeError::new("not_found", "Session is not bound"))?;
            let source = SourceLease::capture(session.clone(), ctx.session_generation)?;
            if expected_revision != source.published_revision {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "close revision differs from original context",
                ));
            }
            if self.in_flight || self.mutating || ctx.busy || !self.completed_results.is_empty() {
                return Err(BridgeError::new(
                    "busy",
                    "drain original author work before closing",
                ));
            }
            if self.has_unresolved_project_results() {
                return Err(BridgeError::new(
                    "unknown",
                    "original publication remains unresolved; reconcile before closing",
                ));
            }
            // Only this exact authorized close may retire known unused plans.
            let cleanup_queued = self
                .imports
                .values()
                .any(|lease| matches!(lease.status, import_engine::ImportStatus::Prepared));
            self.queue_prepared_import_cleanup();
            self.schedule_import_cleanup();
            if cleanup_queued {
                return Ok(
                    json!({"status":"failed","close_accepted":false,"cleanup_queued":true,"project":source.project,"context":source.context(&self.instance().instance),"diagnostics":[{"code":"busy","message":"original prepared import cleanup was queued; close was not accepted; explicitly close again after it drains"}],"retry_safe":false}),
                );
            }
            if self.in_flight {
                return Err(BridgeError::new(
                    "busy",
                    "original import cleanup is still running",
                ));
            }
            #[cfg(feature = "memory-authoring-test")]
            if !crate::session_api::check_session_fully_published(session.as_ref(), source.project)?
            {
                return Err(BridgeError::new(
                    "unpublished_state",
                    "explicitly save or discard all unpublished state before closing",
                ));
            }
            #[cfg(not(feature = "memory-authoring-test"))]
            {
                let _ = host;
                Err(BridgeError::unsupported(
                    "full Session close proof is unavailable",
                ))
            }
            #[cfg(feature = "memory-authoring-test")]
            {
                host(ViewIntent::SessionClose)?;
                // Freeze engine author admission immediately. Remaining envelopes in
                // this same pump cannot observe stale Ready HostContext and write.
                self.set_accepting_requests(false);
                Ok(
                    json!({"status":"close_accepted","project":source.project,"context":source.context(&self.instance().instance)}),
                )
            }
        })();
        let state = terminal(result);
        let bytes = encode_bounded(&state, MAX_RESULT_BYTES)?.len();
        self.receipts.insert(
            id.clone(),
            Receipt {
                bytes,
                generation: ctx.session_generation,
                state: state.clone(),
                changed: Instant::now(),
            },
        );
        Ok(json!({"operation":id,"session_generation":ctx.session_generation,"receipt":state}))
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn finish_session_reconciliation(&mut self, completion: Completion) {
        let Finished::Reconciled {
            original_operation,
            source,
            result,
        } = completion.result
        else {
            unreachable!()
        };
        self.in_flight = false;
        self.mutating = false;
        let proved = result.as_ref().is_ok_and(|outcome| {
            let applied = match outcome {
                CompletedProjectOutcome::SessionSave(save) => {
                    save.command.status == cell_project::ProjectCommandStatus::Applied
                }
                CompletedProjectOutcome::SessionDiscard(discard) => {
                    discard.command.status == cell_project::ProjectCommandStatus::Applied
                }
                CompletedProjectOutcome::SessionEdit(edit) => {
                    edit.status == cell_project::ProjectSessionEditStatus::AcceptedInSession
                }
                CompletedProjectOutcome::SessionRecovery { .. } => true,
                _ => false,
            };
            if applied {
                return true;
            }
            // A rejected permission/precondition check is not proof of an old
            // publication outcome. Only a settled original Core flight permits
            // replacing the earlier Unknown with a definite NotApplied result.
            let settled = (|| {
                let cursor = source.session.edit_cursor().ok()?;
                let revision = cell_project::ProjectRevision::new(
                    source.session.current_explorer_snapshot().ok()?.generation,
                );
                source
                    .session
                    .query_session_lifecycle(source.project, revision, cursor)
                    .ok()
            })();
            settled.is_some_and(|status| {
                !status.save_in_flight && !status.publication_uncertain && !status.recovery_required
            })
        });
        let reply = match result {
            Ok(result) => {
                self.retain_result_read_guard(&original_operation, &source, &result);
                self.retain_result_read_guard(&completion.id, &source, &result);
                let reply = result.wire_value();
                self.completed_results.push(CompletedProjectResult {
                    project: source.project,
                    session_generation: source.generation,
                    source: source.session.clone(),
                    result,
                });
                reply
            }
            Err(error) => Err(error),
        };
        if proved {
            self.finish_import_apply(&original_operation, &reply);
        }
        let original_state = terminal(reply.clone());
        if proved && is_acknowledgeable(&original_state) {
            if let Some(original) = self.receipts.get_mut(&original_operation) {
                original.bytes = encode_bounded(&original_state, MAX_RESULT_BYTES)
                    .map(|bytes| bytes.len())
                    .unwrap_or(MAX_RESULT_BYTES);
                original.state = original_state;
                original.changed = Instant::now();
                self.unresolved_sources.remove(&original_operation);
            }
        }
        let reply = reply.map(|mut value| {
            if let Some(object) = value.as_object_mut() {
                object.insert("reconciled_operation".into(), json!(original_operation));
            }
            value
        });
        let state = terminal(reply);
        let bytes = encode_bounded(&state, MAX_RESULT_BYTES)
            .map(|bytes| bytes.len())
            .unwrap_or(MAX_RESULT_BYTES);
        if let Some(receipt) = self.receipts.get_mut(&completion.id) {
            receipt.state = state;
            receipt.bytes = bytes;
            receipt.changed = Instant::now();
        }
    }
}

#[cfg(feature = "memory-authoring-test")]
pub(super) fn lifecycle_run(source: SourceLease, request: Request) -> Finished {
    let session = source.session.clone();
    let cursor = source.author_cursor;
    let result = match request {
        Request::DiscardAll { .. } => {
            let Some(OriginalWrite::Discard { command_id, label }) = source.original_write.clone()
            else {
                unreachable!()
            };
            pollster::block_on(session.discard_all_session_edits(
                command_id,
                label,
                source.project,
                source.published_revision,
                cursor.expect("discard Session cursor"),
            ))
            .map(CompletedProjectOutcome::SessionDiscard)
            .map_err(Into::into)
        }
        Request::RecoveryRestore { candidate } => (|| {
            let paths = candidate.validate()?;
            let candidates =
                pollster::block_on(session.recovery_candidates()).map_err(BridgeError::from)?;
            if !candidates
                .iter()
                .any(|actual| RecoveryCandidateRef::from_candidate(actual) == candidate)
            {
                return Err(BridgeError::new(
                    "revision_conflict",
                    "selected recovery identity changed or is absent; list explicitly again",
                ));
            }
            source.check_state()?;
            let report = pollster::block_on(session.restore_session_recovery(paths))
                .map_err(BridgeError::from)?;
            Ok(CompletedProjectOutcome::SessionRecovery {
                report,
                expected_cursor: cell_project::ProjectEditCursor {
                    session: candidate.session,
                    seq: candidate.last_seq,
                },
            })
        })(),
        Request::RecoveryReconcile { operation } => {
            let result = (|| {
                let original = source.original_write.as_ref().ok_or_else(|| {
                    BridgeError::new(
                        "recovery_required",
                        "original uncertain request identity is missing",
                    )
                })?;
                match original {
                    OriginalWrite::Import {
                        ticket,
                        expected_edit,
                        ..
                    } => {
                        match pollster::block_on(session.prepared_session_edit_outcome(ticket,*expected_edit)).map_err(BridgeError::from)? {
                            Some(result) if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession => Ok(CompletedProjectOutcome::SessionEdit(result)),
                            _ => Err(BridgeError::new("unknown","original sealed import acceptance is not observed; keep its run and ticket, do not replay or cancel")),
                        }
                    }
                    OriginalWrite::Save {
                        command_id,
                        scope,
                        label,
                        ..
                    } => {
                        let plan = pollster::block_on(session.prepare_session_save_scoped(
                            *command_id,
                            *scope,
                            label.clone(),
                            source.published_revision,
                            cursor.expect("save original cursor"),
                        ))
                        .map_err(BridgeError::from)?;
                        if !plan.is_reconciliation()
                            || plan.project() != source.project
                            || plan.expected_edit() != cursor.unwrap()
                            || plan.preview().command_id != *command_id
                        {
                            return Err(BridgeError::new(
                                "recovery_required",
                                "only the original frozen save may be reconciled; no new publication is admitted",
                            ));
                        }
                        pollster::block_on(session.apply_prepared_session_save(plan))
                            .map(CompletedProjectOutcome::SessionSave)
                            .map_err(Into::into)
                    }
                    OriginalWrite::Discard { command_id, label } => {
                        pollster::block_on(session.reconcile_discard_all_session_edits(
                            *command_id,
                            label.clone(),
                            source.project,
                            source.published_revision,
                            cursor.expect("discard original cursor"),
                        ))
                        .map(CompletedProjectOutcome::SessionDiscard)
                        .map_err(Into::into)
                    }
                    OriginalWrite::Restore(proof) => {
                        pollster::block_on(session.reconcile_session_recovery(proof.clone()))
                            .map(|report| CompletedProjectOutcome::SessionRecovery {
                                report,
                                expected_cursor: proof.expected_cursor,
                            })
                            .map_err(Into::into)
                    }
                }
            })();
            return Finished::Reconciled {
                original_operation: canonical_operation_id(&operation),
                source,
                result,
            };
        }
        _ => unreachable!(),
    };
    Finished::Project { source, result }
}
