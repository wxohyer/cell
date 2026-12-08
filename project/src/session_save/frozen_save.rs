//! FrozenSessionSave 冻结快照发布、对象写入与结果构造实现。

use super::*;

impl FrozenSessionSave {
    pub(super) fn legacy_flight(&self) -> &Arc<Mutex<SaveFlight>> {
        self.flight.as_ref().expect("legacy-only save helper")
    }
    pub(in super::super) fn for_reference(value: super::reference_save::FrozenReferenceSave) -> Self {
        Self {
            author: None,
            flight: None,
            reference: Some(value),
            finished: false,
            reviewed_ready: false,
        }
    }
    pub async fn publish<S: AsyncStorage>(mut self, storage: &S) -> CompletedSessionSave {
        if let Some(reference) = self.reference.take() {
            self.finished = true;
            return CompletedSessionSave {
                flight: None,
                reference: Some(reference.publish(storage).await),
            };
        }
        let (request, cursor) = {
            let flight = self.legacy_flight().lock().expect("save flight lock");
            (flight.request.clone(), flight.cursor)
        };
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::SaveWorker,
            Some(request.command_id),
        );
        if self.reviewed_ready {
            let prepared = self
                .legacy_flight()
                .lock()
                .expect("save flight lock")
                .prepared
                .clone()
                .expect("reviewed save candidate");
            self.publish_candidate(storage, cursor.session, request.command_id, &prepared)
                .await;
        } else if let Some(author) = self.author.take() {
            let snapshot = ProjectResourceSession {
                reference: None,
                storage: crate::project_storage_host::ProjectStorageHost::new(
                    crate::staging::BorrowedStorage(storage),
                ),
                ids: author.ids,
                state: author.state,
                revision: author.revision,
                state_epoch: author.epoch,
                author_lease_lifecycle: Arc::new(()),
                review_allocation_epoch: 0,
                entrypoint_policy_generation: author.policy_generation,
                entrypoint_policies: author.policies,
                edit_session: cursor.session,
                edit_seq: cursor.seq,
                saved_through_seq: 0,
                published_state: Some(author.published),
                edit_receipts: Default::default(),
                edit_receipt_order: Default::default(),
                edit_delivery_refs: Default::default(),
                accepted_edit_ids: Default::default(),
                recovery_log: None,
                recovery_pending: Vec::new(),
                recovery_disabled: false,
                recovery_synced_seq: 0,
                recovery_restore_source: None,
                history: author.history,
                access_mode: ProjectAccessMode::Writable,
                recovery_required: false,
                domain_adapters: author.adapters,
                last_publication: author.last_publication,
                imports: Default::default(),
                prepared_outcomes: Default::default(),
                prepared_publication_fault: None,
            };
            match snapshot
                .prepare_session_save_candidate(&request, author.history_policy)
                .await
            {
                Err(error) => self.set_outcome(Err(error), false),
                Ok(prepared) => {
                    let prepared = Arc::new(prepared);
                    {
                        let mut flight = self.legacy_flight().lock().expect("save flight lock");
                        flight.prepared = Some(prepared.clone());
                        flight.phase = SavePhase::Publishing;
                    }
                    self.publish_candidate(storage, cursor.session, request.command_id, &prepared)
                        .await;
                }
            }
        } else {
            self.reconcile(storage).await;
        }
        self.finished = true;
        CompletedSessionSave {
            flight: Some(self.legacy_flight().clone()),
            reference: None,
        }
    }

    async fn publish_candidate<S: AsyncStorage>(
        &self,
        storage: &S,
        session: ProjectEditSessionId,
        command_id: crate::ProjectCommandId,
        prepared: &PreparedSessionSave,
    ) {
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::SavePublish,
            Some(command_id),
        );
        if let Some(discard) = &prepared.discard {
            let result = lifecycle::publish_discard(storage, discard).await;
            match result {
                Ok(receipt) => {
                    self.cleanup(storage, session).await;
                    self.set_outcome(Ok(receipt), false);
                }
                Err(error) => {
                    let uncertain = matches!(
                        error,
                        crate::ProjectCommitError::PublishIncomplete { .. }
                            | crate::ProjectCommitError::RecoveryRequired { .. }
                    );
                    self.set_outcome(Err(persistence_error(error.into())), uncertain);
                }
            }
            return;
        }
        let retained = if prepared.settings_only {
            let mut author = prepared.author.clone();
            author.catalog.project_manifest_hash = prepared.candidate.catalog.project_manifest_hash;
            author.catalog.updated_at = prepared.candidate.catalog.updated_at;
            let seq = self
                .legacy_flight()
                .lock()
                .expect("save flight lock")
                .cursor
                .seq;
            match crate::session_refs::persist_retained(
                storage,
                crate::session_refs::RetainedAuthorInput {
                    published: &prepared.candidate,
                    author: &author,
                    revision: prepared.next_revision,
                    cursor: ProjectEditCursor { session, seq },
                    saved_through: prepared.saved_through,
                    history: &prepared.history,
                    accepted_ids: &prepared.accepted_ids,
                },
                |hash| {
                    self.legacy_flight()
                        .lock()
                        .expect("save flight lock")
                        .retention_objects
                        .insert(hash);
                },
            )
            .await
            {
                Ok(bytes) => Some(bytes),
                Err(error) => {
                    self.set_outcome(Err(persistence_error(error.into())), false);
                    return;
                }
            }
        } else {
            None
        };
        let result = crate::staging::commit_resource_state_with_session(
            storage,
            prepared.revision,
            prepared.next_revision,
            &prepared.published,
            &prepared.candidate,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
            &prepared.evidence.objects,
            retained.as_deref(),
        )
        .await;
        match result {
            Ok(receipt) => {
                self.cleanup(storage, session).await;
                self.set_outcome(Ok(receipt), false);
            }
            Err(error) => {
                let uncertain = matches!(
                    error,
                    crate::ProjectCommitError::PublishIncomplete { .. }
                        | crate::ProjectCommitError::RecoveryRequired { .. }
                );
                self.set_outcome(Err(persistence_error(error.into())), uncertain);
            }
        }
    }

    async fn cleanup<S: AsyncStorage>(&self, storage: &S, session: ProjectEditSessionId) {
        // No new-Head recovery log is installed until completion, so this cleanup
        // cannot remove recovery segments already based on our new publication.
        if let Err(error) =
            crate::session_recovery::discard_published_segments(storage, session).await
        {
            let mut flight = self.legacy_flight().lock().expect("save flight lock");
            let discard = matches!(
                flight.request.command,
                ProjectCommand::DiscardAllSessionEdits
            );
            // Discard's complete preflight reserves one bounded diagnostic. Keep
            // its first cleanup failure across repeated original reconciliations.
            if !discard || flight.diagnostics.is_empty() {
                let mut message =
                    format!("save published; stale recovery segment cleanup failed: {error}");
                if discard && message.len() > 2048 {
                    let mut cut = 1980;
                    while !message.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    message.truncate(cut);
                    message.push_str(" [cleanup diagnostic exceeded display budget]");
                }
                flight.diagnostics.push(ProjectDiagnostic::new(
                    ProjectErrorCode::OperationFailed,
                    message,
                ));
            }
        }
    }

    pub(super) fn set_outcome(
        &self,
        outcome: Result<crate::ProjectPublicationReceipt, ProjectCommandError>,
        uncertain: bool,
    ) {
        let mut flight = self.legacy_flight().lock().expect("save flight lock");
        flight.outcome = Some(outcome);
        flight.phase = if uncertain {
            SavePhase::Uncertain
        } else {
            SavePhase::Complete
        };
    }

    async fn reconcile<S: AsyncStorage>(&self, storage: &S) {
        let prepared = {
            let mut flight = self.legacy_flight().lock().expect("save flight lock");
            if flight.phase == SavePhase::Complete {
                return;
            }
            flight.phase = SavePhase::Reconciling;
            flight.prepared.clone()
        };
        let Some(prepared) = prepared else {
            self.set_outcome(
                Err(ProjectCommandError::new(
                    ProjectErrorCode::Cancelled,
                    "save has no publication candidate",
                )),
                false,
            );
            return;
        };
        let mut old_confirmed = false;
        let result = async {
            recover_resource_state(storage).await.map_err(|e| persistence_error(e.into()))?;
            let stored = crate::managed::load(storage).await.map_err(|e| persistence_error(e.into()))?;
            if let Some(discard) = &prepared.discard {
                return lifecycle::reconcile_discard(storage, discard, &mut old_confirmed).await;
            }
            if stored.revision == prepared.next_revision && (stored.published_state.as_ref().unwrap_or(&stored.state) == &prepared.candidate) {
                // Build an acknowledgement from the actual Head image, not a guessed receipt.
                let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(storage));
                let (head, image, _, _) = publisher.load_state_with_head_image().await
                    .map_err(|e| persistence_error(e.into()))?.ok_or_else(||
                        ProjectCommandError::new(ProjectErrorCode::RecoveryRequired, "recovered Head missing"))?;
                if head.generation != prepared.next_revision.value() {
                    return Err(ProjectCommandError::new(ProjectErrorCode::RevisionConflict, "Head changed after recovery"));
                }
                let mut receipt = crate::ProjectPublicationReceipt {
                    head_storage_image: Some(db::BlobId::for_bytes(&image)),
                    ..Default::default()
                };
                receipt.paths.insert(crate::publication::PROJECT_HEAD_PATH.into(),
                    Some(db::BlobId::for_bytes(&serde_json::to_vec(&head).map_err(|e|
                        ProjectCommandError::new(ProjectErrorCode::OperationFailed, e.to_string()))?)));
                if let Some(hash) = prepared.candidate.catalog.project_manifest_hash {
                    receipt.paths.insert("project.json".into(), Some(hash));
                }
                for asset in prepared.candidate.catalog.assets.values() {
                    let hash = asset.current_revision.and_then(|id| prepared.candidate.catalog.revisions.get(&id))
                        .and_then(|r| r.blobs.iter().find(|b| b.role == "content")).map(|b| b.blob)
                        .or_else(|| prepared.candidate.working_copies.get(&asset.id).filter(|c| !c.dirty)
                            .map(|c| db::BlobId::for_bytes(&c.bytes)));
                    receipt.paths.insert(format!("Content/{}", asset.path.as_str()), hash);
                }
                Ok(receipt)
            } else if stored.revision == prepared.revision && stored.published_state.as_ref().unwrap_or(&stored.state) == &prepared.published {
                old_confirmed = true;
                Err(ProjectCommandError::new(ProjectErrorCode::OperationFailed,
                    "save recovery confirmed the old published state; no new publication was attempted"))
            } else {
                Err(ProjectCommandError::new(ProjectErrorCode::RecoveryRequired,
                    "external Head differs from both frozen save outcomes; author state retained"))
            }
        }.await;
        let uncertain = result.is_err() && !old_confirmed;
        if result.is_ok() {
            let session = self
                .legacy_flight()
                .lock()
                .expect("save flight lock")
                .cursor
                .session;
            self.cleanup(storage, session).await;
        }
        self.set_outcome(result, uncertain);
    }
}

