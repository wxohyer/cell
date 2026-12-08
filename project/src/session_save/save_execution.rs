//! ProjectResourceSession 设置保存、全量/单文档保存执行与完成收尾实现。

use super::*;

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub async fn save_settings_in_session(
        &mut self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> ProjectSessionSaveResult {
        if !matches!(request.command, ProjectCommand::SaveSettings) {
            return self.save_failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "Settings scope requires SaveSettings",
                ),
            );
        }
        match self.prepare_session_save(request, expected).await {
            Ok(plan) => self.apply_prepared_session_save(plan).await,
            Err(error) => self.save_failure(request, error),
        }
    }
    pub(in super::super) fn authorize_settings_publication(
        &self,
        principal: &PrincipalContext,
    ) -> Result<(), ProjectCommandError> {
        crate::external_plan::authorize(&self.state, principal, "project.settings.edit", None)?;
        self.authorize_settings_main(principal, self.state.entrypoints.get("main").copied())
    }
    pub(super) async fn prepare_settings_save_candidate(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<PreparedSessionSave, ProjectCommandError> {
        self.authorize_settings_publication(&request.principal)?;
        self.check_review_body_budget(&self.state)?;
        let published = self.published_state.as_ref().unwrap_or(&self.state).clone();
        let mut candidate = published.clone();
        candidate.catalog.project_name = self.state.catalog.project_name.clone();
        candidate.catalog.project_metadata = self.state.catalog.project_metadata.clone();
        match self.state.entrypoints.get("main").copied() {
            Some(asset) => {
                if !published.catalog.assets.contains_key(&asset) {
                    return Err(ProjectCommandError::new(
                        ProjectErrorCode::InvalidTarget,
                        "Settings main targets an unpublished asset; publish that asset explicitly first",
                    ));
                }
                candidate.entrypoints.insert("main".into(), asset);
                self.validate_entrypoint_target("main", asset, &candidate)?;
            }
            None => {
                candidate.entrypoints.remove("main");
            }
        }
        candidate.catalog.updated_at = chrono::Utc::now().max(published.catalog.updated_at);
        self.bind_settings_manifest_from(&published, &mut candidate, None)
            .await?;
        candidate.validate().map_err(operation_error)?;
        self.validate_entrypoint_transition(&published, &candidate)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate,
                &BTreeMap::new(),
                &Default::default(),
            )
            .await?;
        let before = super::settings::current_settings(&published);
        let after = super::settings::current_settings(&candidate);
        let mut forward = vec![ProjectChange::ProjectSettingsChanged {
            before: Box::new(before.clone()),
            after: Box::new(after.clone()),
        }];
        if before.main != after.main {
            forward.push(ProjectChange::EntrypointChanged {
                role: "main".into(),
                before: before.main,
                after: after.main,
            });
        }
        // Metadata publication adds no empty author Undo entry. The original
        // settings command remains reversible against the new Published baseline.
        let checkpoint = ProjectChangeSet::from_states(
            self.ids.clone().generate::<ChangeSetId>(),
            &request.label,
            None,
            &self.state,
            &self.state,
            Vec::new(),
            Vec::new(),
            "project.settings.edit",
            crate::ProjectDependencyImpact {
                affected_assets: before.main.into_iter().chain(after.main).collect(),
                blocking_dependents: Vec::new(),
            },
        );
        let saved_through = {
            let mut author = self.state.clone();
            author.catalog.project_manifest_hash = candidate.catalog.project_manifest_hash;
            author.catalog.updated_at = candidate.catalog.updated_at;
            if author == candidate && !author.has_dirty_author_copies() {
                self.edit_seq
            } else {
                self.saved_through_seq
            }
        };
        Ok(PreparedSessionSave {
            published,
            author: self.state.clone(),
            candidate,
            revision: self.revision,
            next_revision: self.next_revision()?,
            forward,
            evidence,
            history: self.history.clone(),
            checkpoint,
            settings_only: true,
            discard: None,
            saved_through,
            accepted_ids: self.accepted_edit_ids.clone(),
        })
    }

    pub(super) fn save_failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectSessionSaveResult {
        ProjectSessionSaveResult {
            command: self.failure(request, error),
            saved_through: ProjectEditCursor {
                session: self.edit_session,
                seq: self.saved_through_seq,
            },
        }
    }

    /// Compatibility entrypoint for callers owning &mut Session. Native/Web Port
    /// callers use freeze/publish/complete so this borrow does not span heavy I/O.
    pub async fn save_all_in_session(
        &mut self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> ProjectSessionSaveResult {
        if self.reference.is_some() {
            return match self
                .prepare_session_save_with_history(
                    request,
                    expected,
                    crate::ProjectSessionSaveHistory::Checkpoint,
                )
                .await
            {
                Ok(plan) => self.apply_prepared_session_save(plan).await,
                Err(error) => self.reference_save_prepare_failure(request, error),
            };
        }
        let frozen = match self.freeze_session_save(request, expected) {
            Err(result) => return *result,
            Ok(Some(frozen)) => frozen,
            Ok(None) => {
                return ProjectSessionSaveResult {
                    command: if self.state.working_copies.values().any(|copy| copy.dirty) {
                        self.execute(request).await
                    } else {
                        self.validated(request)
                    },
                    saved_through: self.edit_cursor(),
                };
            }
        };
        let completed = frozen.publish(&self.storage).await;
        self.complete_session_save(completed)
    }

    /// Commit the selected document through the same frozen publication lane.
    /// Other working copies remain dirty and never gain a saved asset revision.
    pub async fn save_document_in_session(
        &mut self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> ProjectSessionSaveResult {
        if !matches!(request.command, ProjectCommand::CommitWorkingCopy { .. }) {
            return self.save_failure(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "document save requires CommitWorkingCopy",
                ),
            );
        }
        self.save_all_in_session(request, expected).await
    }

    pub fn complete_session_save(
        &mut self,
        mut completed: CompletedSessionSave,
    ) -> ProjectSessionSaveResult {
        if let Some(reference) = completed.reference.take() {
            return self.complete_reference_save(reference);
        }
        let (request, cursor, prepared, outcome, uncertain, diagnostics, tail, _performance) = {
            let flight = completed
                .flight
                .as_ref()
                .expect("legacy completed save")
                .lock()
                .expect("save flight lock");
            let performance = crate::diagnostics::ProjectPerformanceSpan::start(
                crate::diagnostics::ProjectPerformanceStage::SaveComplete,
                Some(flight.request.command_id),
            );
            (
                flight.request.clone(),
                flight.cursor,
                flight.prepared.clone(),
                flight.outcome.clone().expect("save worker has an outcome"),
                flight.phase == SavePhase::Uncertain,
                flight.diagnostics.clone(),
                flight.tail.clone(),
                performance,
            )
        };
        let release = || {
            saves()
                .lock()
                .expect("save registry lock")
                .remove(&cursor.session);
        };
        if cursor.session != self.edit_session {
            return self.save_failure(
                &request,
                ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    "save completion belongs to another author session",
                ),
            );
        }
        let receipt = match outcome {
            Err(error) => {
                self.recovery_required |= uncertain;
                if !uncertain {
                    self.recovery_required = false;
                    release();
                }
                return self.save_failure(&request, error);
            }
            Ok(receipt) => receipt,
        };
        let prepared = prepared.expect("successful publication has a frozen candidate");
        if let Some(discard) = &prepared.discard {
            let authorization = self
                .authorize(&request.principal, "project.session.discard")
                .and_then(|()| {
                    self.authorize(&request.principal, "project.view")?;
                    for asset in prepared
                        .author
                        .catalog
                        .assets
                        .keys()
                        .chain(prepared.candidate.catalog.assets.keys())
                        .chain(prepared.author.catalog.retired_assets.keys())
                        .chain(prepared.candidate.catalog.retired_assets.keys())
                        .chain(prepared.evidence.assets.iter())
                    {
                        crate::external_plan::authorize(
                            &self.state,
                            &request.principal,
                            "asset.view",
                            Some(*asset),
                        )?;
                    }
                    Ok(())
                });
            if let Err(error) = authorization {
                self.recovery_required = true;
                return self.save_failure(&request, ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!("discard Head is published but current authorization prevents installation ({:?}); original request retained", error.code),
                ));
            }
            if self.revision != prepared.revision
                || self.edit_cursor() != cursor
                || self.state_epoch != discard.epoch
                || self.entrypoint_policy_generation != discard.policy_generation
                || self.domain_adapters.len() != discard.adapter_count
                || !tail.is_empty()
            {
                self.recovery_required = true;
                return self.save_failure(
                    &request,
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "discard original authority changed before installation",
                    ),
                );
            }
            self.install_state(prepared.candidate.clone(), prepared.next_revision);
            self.last_publication = Some(receipt);
            self.history.clear();
            self.published_state = None;
            self.edit_session = discard.next_cursor.session;
            self.author_lease_lifecycle = std::sync::Arc::new(());
            self.edit_seq = 0;
            self.saved_through_seq = 0;
            self.recovery_synced_seq = 0;
            self.recovery_log = None;
            self.recovery_pending.clear();
            self.recovery_disabled = false;
            self.recovery_restore_source = None;
            self.edit_receipts.clear();
            self.edit_delivery_refs.clear();
            self.edit_receipt_order.clear();
            self.accepted_edit_ids.clear();
            self.recovery_required = false;
            save_aliases()
                .lock()
                .expect("save alias lock")
                .remove(&cursor.session);
            let mut command = self.applied(
                &request,
                prepared.next_revision,
                prepared.forward.clone(),
                self.history_state(),
            );
            command.diagnostics.extend(diagnostics);
            release();
            return ProjectSessionSaveResult {
                command,
                saved_through: self.edit_cursor(),
            };
        }
        if self.revision == prepared.next_revision
            && self.saved_through_seq == prepared.saved_through
        {
            release();
            return ProjectSessionSaveResult {
                command: self.applied(
                    &request,
                    prepared.next_revision,
                    prepared.forward.clone(),
                    self.history_state(),
                ),
                saved_through: ProjectEditCursor {
                    session: cursor.session,
                    seq: prepared.saved_through,
                },
            };
        }
        if self.revision != prepared.revision
            || self.edit_seq < cursor.seq
            || tail.len() as u64 != self.edit_seq - cursor.seq
        {
            self.recovery_required = true;
            return self.save_failure(
                &request,
                ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    "save prefix/tail identity changed before installation; author state retained",
                ),
            );
        }
        let replay = replay_save_tail(&prepared, &tail, cursor);
        let (mut live, history, pending) = match replay {
            Ok(replay) => replay,
            Err(error) => {
                self.recovery_required = true;
                return self.save_failure(&request, error);
            }
        };
        if let Err(error) = live.retain_published_history(&prepared.candidate) {
            self.recovery_required = true;
            return self.save_failure(&request, operation_error(error));
        }
        self.install_state(live, prepared.next_revision);
        self.history = history;
        self.last_publication = Some(receipt.clone());
        self.published_state = ((prepared.settings_only && self.state != prepared.candidate)
            || !tail.is_empty()
            || self.has_dirty_author_copies())
        .then(|| prepared.candidate.clone());
        self.saved_through_seq = prepared.saved_through;
        record_save_alias(
            self.state.catalog.project_id,
            prepared.revision,
            prepared.next_revision,
            cursor,
        );
        self.recovery_required = false;
        self.recovery_synced_seq = cursor.seq;
        let mut command = self.applied(
            &request,
            prepared.next_revision,
            prepared.forward.clone(),
            self.history_state(),
        );
        command.diagnostics.extend(diagnostics);
        match pending {
            Ok(pending) if !pending.is_empty() => {
                use crate::session_recovery::{RecoveryHeader, RecoveryLog};
                self.recovery_log = Some(RecoveryLog::new(RecoveryHeader {
                    schema_version: 1,
                    project: self.state.catalog.project_id,
                    session: cursor.session,
                    first_seq: cursor.seq + 1,
                    base_head: receipt.paths[crate::publication::PROJECT_HEAD_PATH]
                        .expect("published Head digest"),
                }));
                self.recovery_pending = pending;
                self.recovery_disabled = false;
            }
            Ok(_) => {
                self.recovery_log = None;
                self.recovery_pending.clear();
                self.recovery_disabled = false;
            }
            Err(error) => {
                self.recovery_log = None;
                self.recovery_pending.clear();
                self.recovery_disabled = true;
                command.diagnostics.push(ProjectDiagnostic::new(ProjectErrorCode::OperationFailed,
                    format!("save published; later edits/history retained but recovery capture failed: {error}")));
            }
        }
        release();
        ProjectSessionSaveResult {
            command,
            saved_through: ProjectEditCursor {
                session: cursor.session,
                seq: prepared.saved_through,
            },
        }
    }

    pub(super) async fn prepare_session_save_candidate(
        &self,
        request: &ProjectCommandRequest,
        history_policy: crate::ProjectSessionSaveHistory,
    ) -> Result<PreparedSessionSave, ProjectCommandError> {
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::SavePrepare,
            Some(request.command_id),
        );
        if matches!(request.command, ProjectCommand::DiscardAllSessionEdits) {
            return self.prepare_discard_candidate(request).await;
        }
        if matches!(request.command, ProjectCommand::SaveSettings) {
            return self.prepare_settings_save_candidate(request).await;
        }
        let published = self
            .published_state
            .as_ref()
            .expect("frozen memory baseline")
            .clone();
        let mut ids = self.ids.clone();
        let mut candidate = self.state.clone();
        let mut forward = Vec::new();
        let mut reverse_chunks = Vec::new();
        let dirty = candidate
            .working_copies
            .iter()
            .filter_map(|(asset, copy)| {
                (copy.dirty && save_selects_asset(&request.command, *asset)).then_some(*asset)
            })
            .collect::<Vec<_>>();
        for asset in &dirty {
            let adapter = self.adapter_for(*asset)?;
            let mut change = prepare_commit_working_copy(
                &candidate,
                *asset,
                &request.label,
                adapter.as_ref(),
                request.principal.principal(),
                &mut ids,
            )?;
            self.authorize_change_set(&request.principal, &change, false)?;
            forward.extend_from_slice(change.forward_changes());
            reverse_chunks.push(change.reverse_changes().to_vec());
            change.apply(&mut candidate).map_err(operation_error)?;
        }
        let mut checkpoint = ProjectChangeSet::from_states(
            ids.generate::<ChangeSetId>(),
            &request.label,
            None,
            &self.state,
            &candidate,
            forward.clone(),
            reverse_chunks.into_iter().rev().flatten().collect(),
            "project.domain.commit",
            crate::ProjectDependencyImpact {
                affected_assets: dirty,
                blocking_dependents: Vec::new(),
            },
        );
        self.authorize_change_set(&request.principal, &checkpoint, false)?;
        if history_policy == crate::ProjectSessionSaveHistory::Preserve {
            // Authorization and the published versions above are unchanged.
            // Only the extra author-history effect is omitted; never clear Redo.
            checkpoint = ProjectChangeSet::from_states(
                checkpoint.id,
                &request.label,
                None,
                &candidate,
                &candidate,
                Vec::new(),
                Vec::new(),
                "project.domain.commit",
                crate::ProjectDependencyImpact::default(),
            );
        }
        // The existing history/version contract includes an UndoSave checkpoint.
        let mut checked = self.state.clone();
        if !checkpoint.operations().is_empty() {
            // Snapshot request/cursor are the original SaveFlight inputs, not
            // an effective alias or a later history-move request.
            checkpoint = checkpoint.with_fresh_entry_producer(
                crate::entry_origin::EntryProducer::from_validated_request(
                    self.state.catalog.project_id,
                    request,
                    crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
                    Some(self.edit_cursor().into()),
                ),
            )?;
            self.history
                .prepare_execute(&mut checked, checkpoint.clone())
                .map_err(history_error)?;
        }
        candidate
            .retain_published_history(&published)
            .map_err(operation_error)?;
        candidate.catalog.updated_at = chrono::Utc::now().max(self.state.catalog.updated_at);
        self.bind_settings_manifest_from(&published, &mut candidate, None)
            .await?;
        candidate.validate().map_err(operation_error)?;
        let evidence = self
            .validate_candidate_relations(
                &request.principal,
                &candidate,
                &BTreeMap::new(),
                &cell_storage::OperationContext::default(),
            )
            .await?;
        for asset in &evidence.assets {
            self.authorize_requirement(
                &request.principal,
                &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", *asset),
            )?;
        }
        let history = if history_policy == crate::ProjectSessionSaveHistory::Preserve {
            let (undo, redo) = self.history.entries_for_backup();
            // Explicit legacy publication-metadata rebase still visits all
            // entries; logical ChangeSetId is not immutable storage identity.
            let rebase = |entries: db::operation_history::HistoryEntries<'_, ProjectChangeSet>| {
                entries
                    .iter()
                    .map(|change| change.rebase_publication_metadata(&self.state, &candidate))
                    .collect()
            };
            OperationHistory::from_entries::<ProjectResourceState>(
                rebase(undo),
                rebase(redo),
                self.history.limits(),
            )
            .map_err(history_error)?
        } else {
            self.history.clone()
        };
        Ok(PreparedSessionSave {
            published,
            author: self.state.clone(),
            candidate,
            revision: self.revision,
            next_revision: self.next_revision()?,
            forward,
            evidence,
            history,
            checkpoint,
            settings_only: false,
            discard: None,
            saved_through: self.edit_seq,
            accepted_ids: self.accepted_edit_ids.clone(),
        })
    }
}

