//! 会话级引用保存的启动、完成、恢复与尾提交接受控制。

use super::*;

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(in super::super) fn start_reference_save(
        &mut self,
        binding: Arc<SaveBinding>,
    ) -> Result<FrozenReferenceSave, ProjectCommandError> {
        self.reference_save_preflight(&binding.request, binding.expected)?;
        for requirement in &binding.requirements {
            self.authorize_requirement(&binding.request.principal, requirement)?;
        }
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference Save authority missing"))?;
        let lane = reference.lane.clone();
        let mut guard = lane
            .lock()
            .map_err(|_| refs::invalid("publication lane poisoned"))?;
        if guard.save.is_some() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "Save Busy: the original frozen publisher owns this lane; query/reconcile its original outcome",
            ));
        }

        refs::require(
            reference.live_source() == binding.live_source
                && reference.projection_source().as_ref() == Some(&binding.source)
                && self.state_epoch == binding.epoch
                && self.review_allocation_epoch == binding.allocation
                && self.entrypoint_policy_generation == binding.policy_generation
                && self.edit_cursor() == binding.expected
                && self.history.shares_root_with(&binding.history),
            "reviewed Save original source changed",
        )?;
        refs::require(
            !binding.selected.is_empty()
                || binding.settings.is_some()
                || binding.folders.is_some()
                || binding.resource_catalog.is_some()
                || binding.archive.is_some()
                || binding.physical_changed,
            "no-op Save must return Validated without a publication flight",
        )?;
        for selected in &binding.selected {
            let actual = self
                .state
                .working_copies
                .get(&selected.owner)
                .ok_or_else(|| refs::invalid("selected actual author missing"))?;
            refs::require(
                actual.bytes.ptr_eq(&selected.body) && actual.revision == selected.author.revision,
                "selected frozen body source changed",
            )?;
        }
        let mut budgets = match guard.take_projection_budget_for_save(&binding.live_source)? {
            Some(budgets) => budgets,
            None => refs::ProjectionBudgets::new_save(&reference.control_reservation)?,
        };
        super::super::reference_folders::reserve_state(&self.state, 1, &mut budgets.parent)?;
        if let Some(physical) = &self.published_state {
            super::super::reference_folders::reserve_state(physical, 1, &mut budgets.parent)?;
        }
        let live = LiveSnapshot::capture(self)?;
        let physical = self
            .published_state
            .as_ref()
            .ok_or_else(|| refs::invalid("physical publication metadata missing"))?
            .clone();
        let capture = Arc::new(SaveCapture {
            binding,
            author: self.state.clone(),
            physical,
            live: live.clone(),
        });
        let publisher = Arc::new(());
        let flight = Arc::new(ReferenceSaveFlight {
            capture,
            data: Mutex::new(SaveFlightData {
                publisher: Arc::downgrade(&publisher),
                phase: ReferenceSavePhase::Preparing,
                live,
                tail: Vec::new(),
                plan: None,
                candidate: None,
                outcome: None,
                budgets: Some(budgets),
                projection_task: None,
                prepublication_failure: false,
            }),
        });
        guard.save = Some(flight.clone());
        drop(guard);
        Ok(FrozenReferenceSave {
            publisher,
            flight,
            lane,
            finished: false,
        })
    }
    pub(in super::super) fn complete_reference_save(
        &mut self,
        completed: CompletedReferenceSave,
    ) -> crate::ProjectSessionSaveResult {
        let binding = completed.flight.capture.binding.clone();
        let owns_completion = self.reference.as_ref().is_some_and(|runtime| {
            runtime.project == binding.project
                && Arc::ptr_eq(&runtime.lane, &completed.lane)
                && runtime.head.head.root_view.wal_epoch == binding.expected.session
        }) && self.edit_session == binding.expected.session;
        if !owns_completion {
            // 外来完成不属于接收方，也不能借接收方处理原lane的失败/退役。
            // 必须早于cache、outcome及recovery flag；真正本lane源错仍由下方处理。
            return self.reference_save_failure(
                &binding.request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "Save completion belongs to another owning Session/project/epoch",
                ),
            );
        }
        if self.state.catalog.project_id == binding.project {
            if let Some((digest, result)) = self
                .reference
                .as_ref()
                .and_then(|runtime| runtime.saved_results.get(&binding.request.command_id))
            {
                if *digest == binding.digest {
                    return crate::ProjectSessionSaveResult {
                        command: result.command.clone(),
                        saved_through: result.saved_through,
                    };
                }
            }
        }

        let (candidate, outcome) = {
            let data = match completed.flight.data.lock() {
                Ok(d) => d,
                Err(_) => {
                    return self.reference_save_failure(
                        &binding.request,
                        refs::invalid("Save flight poisoned"),
                    );
                }
            };
            (data.candidate.clone(), data.outcome.clone())
        };
        let confirmed = match outcome {
            Some(Ok(head)) => head,
            Some(Err(error)) => {
                if error.code != ProjectErrorCode::RecoveryRequired {
                    if let Ok(mut lane) = completed.lane.lock() {
                        if lane
                            .save
                            .as_ref()
                            .is_some_and(|f| Arc::ptr_eq(f, &completed.flight))
                        {
                            if let Ok(mut data) = completed.flight.data.lock() {
                                let data = &mut *data;
                                if data.prepublication_failure
                                    && lane
                                        .return_save_projection(
                                            &binding.live_source,
                                            &binding.source,
                                            &mut data.projection_task,
                                            &mut data.budgets,
                                        )
                                        .is_ok()
                                {
                                    lane.save = None;
                                } else if data.prepublication_failure {
                                    data.phase = ReferenceSavePhase::Preparing;
                                }
                            }
                        }
                    }
                } else {
                    self.recovery_required = true;
                }
                refs::notify_lane(&completed.lane);
                return self.reference_save_failure(&binding.request, error);
            }
            None => {
                return self.reference_save_failure(
                    &binding.request,
                    refs::invalid("Save worker returned no outcome"),
                );
            }
        };
        let Some(candidate) = candidate else {
            return self.reference_save_failure(
                &binding.request,
                refs::invalid("confirmed Save candidate missing"),
            );
        };
        let check: std::result::Result<(), ProjectCommandError> = (|| {
            let runtime = self
                .reference
                .as_ref()
                .ok_or_else(|| refs::invalid("completion reference authority missing"))?;
            refs::require(
                self.state.catalog.project_id == binding.project,
                "Save completion current project source changed",
            )?;
            refs::require(
                self.edit_cursor() == candidate.live.cursor
                    && self.state_epoch == candidate.live.epoch
                    && self.entrypoint_policy_generation == candidate.live.policy
                    && self.review_allocation_epoch == candidate.live.allocation
                    && runtime.live_source() == candidate.live.runtime.live_source
                    && runtime.projection_source() == candidate.live.runtime.projection_source
                    && self.history.shares_root_with(&candidate.live.history)
                    && runtime.head.bytes.as_ref() == candidate.live.runtime.head.bytes.as_ref(),
                "Save completion exact sealed current source changed",
            )?;
            refs::require(
                self.state.catalog.assets.len() == candidate.live.copies.len()
                    && self.state.working_copies.len() == candidate.live.copies.len()
                    && self
                        .state
                        .catalog
                        .assets
                        .len()
                        .checked_add(self.state.catalog.retired_assets.len())
                        .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES),
                "Save completion owner set changed",
            )?;
            for (owner, copy) in &candidate.live.copies {
                let actual = self
                    .state
                    .working_copies
                    .get(owner)
                    .ok_or_else(|| refs::invalid("completion author owner missing"))?;
                refs::require(
                    actual.bytes.ptr_eq(&copy.bytes)
                        && actual.domain == copy.domain
                        && actual.revision == copy.revision
                        && actual.dirty == copy.dirty,
                    "completion actual accepted body/root changed",
                )?;
                let asset = self
                    .state
                    .catalog
                    .assets
                    .get(owner)
                    .ok_or_else(|| refs::invalid("completion asset missing"))?;
                refs::require(
                    candidate.live.asset_publication.get(owner)
                        == Some(&(asset.current_revision, asset.updated_at)),
                    "completion current publication fields changed",
                )?;
            }
            refs::require(
                self.state.folders == candidate.author_folders
                    && self.state.tombstones == candidate.author_tombstones
                    && self.state.catalog.updated_at == candidate.live.catalog_time
                    && self.state.catalog.project_name == candidate.author_catalog.project_name
                    && self.state.catalog.project_metadata
                        == candidate.author_catalog.project_metadata,
                "completion global catalog metadata changed",
            )?;
            for record in &candidate.records {
                refs::require(
                    !self.state.catalog.revisions.contains_key(&record.id),
                    "completion revision key was rebound",
                )?;
            }
            Ok(())
        })();
        if let Err(error) = check {
            self.recovery_required = true;
            return self.reference_save_failure(
                &binding.request,
                ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!("Save published; current source cannot be replaced: {error}"),
                ),
            );
        }
        // Commit updates the real current author in place. Already accepted body
        // roots/reducers and every unrelated field survive; only K publication
        // fields and permanent selected revision records are installed.
        for record in &candidate.records {
            self.state
                .catalog
                .revisions
                .insert(record.id, record.clone());
        }
        if let Err(error) = super::super::reference_resources::normalize_active_from_sparse(
            &mut self.state,
            &candidate.live.runtime.owners,
            &candidate.selections,
        ) {
            self.recovery_required = true;
            return self.reference_save_failure(&binding.request, error);
        }

        self.state.catalog = candidate.author_catalog.as_ref().clone();
        self.history = candidate.history.clone();
        self.revision = candidate.next_revision;
        self.state_epoch = candidate.next_epoch;
        self.published_state = Some(candidate.physical.clone());
        self.saved_through_seq = binding.saved_through.seq;
        self.recovery_synced_seq = candidate.live.cursor.seq;
        let runtime = self
            .reference
            .as_mut()
            .expect("checked reference authority");
        runtime.images = candidate.images.clone();
        runtime.saved = candidate.saved.clone();
        runtime.results = candidate.results.clone();
        runtime.result_ledger = candidate.result_ledger.clone();
        runtime.result_fact_ledger = candidate.result_fact_ledger.clone();
        runtime.result_facts.insert(
            candidate.terminal_fact.command_id,
            candidate.terminal_fact.clone(),
        );
        // Older completion facts remain available for late original ACKs, while
        // their large Diff bodies retire. The current completion is delivered below.
        for (_, receipt) in runtime.saved_results.values_mut() {
            receipt.principal = None;
            receipt.command.status = ProjectCommandStatus::ResultDetailsExpired;
            receipt.command.diff.changes = Vec::new();
            receipt.command.diagnostics = vec![ProjectDiagnostic::new(
                ProjectErrorCode::ResultDetailsExpired,
                "original Save settled; result details expired; never retry",
            )];
        }
        runtime.wal_ledger = refs::QuotaSet::default();
        runtime.pending_reservations = refs::PendingReservations::default();
        runtime.maintenance_requested = false;
        runtime.history_ledger = candidate.history_ledger.clone();
        runtime.history_baseline = candidate.history_baseline.clone();
        runtime.selections = candidate.selections.clone();
        runtime.physical_selections = candidate.physical_selections.clone();
        runtime.physical_archive = candidate.physical_archive.clone();
        runtime.physical_folders = candidate.physical_folders.clone();
        runtime.physical_settings = candidate.physical_settings.clone();
        runtime.catalog = candidate.catalog.clone();
        runtime.catalog_value = candidate.author_catalog.clone();
        runtime.settings = candidate.settings.clone();
        runtime.selected_settings = candidate.selected_settings.clone();
        runtime.selected_settings_value = candidate.selected_settings_value.clone();
        runtime.archive = candidate.archive.clone();
        runtime.selected_archive = candidate.selected_archive.clone();
        runtime.archive_value = candidate.archive_value.clone();
        runtime.selected_archive_value = candidate.selected_archive_value.clone();
        runtime.folders_value = candidate.folders_value.clone();
        runtime.selected_folders_value = candidate.selected_folders_value.clone();
        runtime.selected_resource_catalog = candidate.selected_resource_catalog.clone();

        runtime.selected_resource_catalog_value = candidate.selected_resource_catalog_value.clone();
        runtime.folders = candidate.folders.clone();
        runtime.selected_folders = candidate.selected_folders.clone();
        runtime.folders_ref = candidate.folders_ref.clone();
        runtime.selected_folders_ref = candidate.selected_folders_ref.clone();
        runtime.state_root = candidate.state.clone();
        runtime.sequence = candidate.sequence;
        runtime.saved_through = binding.saved_through;
        runtime.latest_frame = None;
        runtime.pending = refs::ObjectBatch::default();
        runtime.pending_count = 0;
        runtime.pending_bytes = 0;
        runtime.expired_result_snapshots_through = candidate.expired;
        runtime.head = confirmed;
        self.recovery_required = false;
        self.last_publication = Some(self.reference_publication_receipt());
        let result = crate::ProjectSessionSaveResult {
            command: self.applied(
                &binding.request,
                self.revision,
                candidate.changes.clone(),
                self.history_state(),
            ),
            saved_through: binding.saved_through,
        };
        if let Ok(mut lane) = completed.lane.lock() {
            if lane
                .save
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &completed.flight))
            {
                // Only the confirmed, installed Save retires its covered
                // registry prefix; later carriers keep their original owner.
                lane.retire_projection_carriers(candidate.sequence);
                lane.save = None;
            }
        }
        refs::notify_lane(&completed.lane);
        if let Ok(mut data) = completed.flight.data.lock() {
            data.phase = ReferenceSavePhase::Complete;
        }
        if let Some(runtime) = self.reference.as_mut() {
            runtime.saved_results.insert(
                binding.request.command_id,
                (
                    binding.digest,
                    refs::SavedReceipt {
                        principal: Some(candidate.receipt_principal.clone()),
                        command: result.command.clone(),
                        saved_through: result.saved_through,
                    },
                ),
            );
        }
        self.retire_reference_result_deliveries();
        super::super::session_save::record_save_alias(
            self.state.catalog.project_id,
            completed.flight.capture.live.revision,
            self.revision,
            binding.expected,
        );
        result
    }
    pub(super) fn reference_save_failure(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> crate::ProjectSessionSaveResult {
        crate::ProjectSessionSaveResult {
            command: self.failure(request, error),
            saved_through: ProjectEditCursor {
                session: self.edit_session,
                seq: self.saved_through_seq,
            },
        }
    }
}

impl ReferenceSaveFlight {
    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn before_accept<'a, S: AsyncStorage, G: IdGenerator + Clone>(
        &'a self,
        session: &ProjectResourceSession<S, G>,
        after: &ProjectResourceState,
        history: &OperationHistory<ProjectChangeSet>,
        event: &refs::PreparedEvent,
        result: &ProjectSessionEditResult,
        epoch: u64,
        kind: AcceptedTailKind,
        entry: Option<db::operation_history::HistoryEntryLease<ProjectChangeSet>>,
    ) -> Result<SaveAcceptance<'a>, ProjectCommandError> {
        let mut data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save acceptance flight poisoned"))?;
        refs::require(
            data.phase == ReferenceSavePhase::Preparing && data.tail.len() < 256,
            "Save acceptance is sealed/Busy",
        )?;
        let runtime = session
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("Save tail reference authority missing"))?;
        refs::require(
            data.live.runtime.live_source == runtime.live_source()
                && data
                    .live
                    .runtime
                    .projection_source
                    .as_ref()
                    .is_none_or(|source| runtime.projection_source().as_ref() == Some(source))
                && data.live.cursor == session.edit_cursor()
                && data.live.history.shares_root_with(&session.history),
            "accepted Save tail current source is discontinuous",
        )?;
        data.tail
            .try_reserve(1)
            .map_err(|_| refs::budget("accepted Save tail allocation"))?;
        let reservation = event
            .reservation
            .clone()
            .ok_or_else(|| refs::invalid("Save tail reservation missing"))?;
        refs::require(
            event.facts.live_before == runtime.live_source()
                && event.facts.live_after == runtime.live_source().next_event(event.sequence)?,
            "Save tail accepted facts source",
        )?;
        let pending = runtime.pending_reservations.append(reservation.clone())?;
        let projected = reservation.projected();
        let projection_source = projected.as_ref().map(|event| refs::ProjectionSource {
            state: event.state.clone(),
            previous_frame: Some(event.frame.digest),
        });
        let metadata = RuntimeCapture {
            project: runtime.project,
            head: runtime.head.clone(),
            fence: runtime
                .fence
                .clone()
                .ok_or_else(|| refs::invalid("tail writer guard missing"))?,
            author: event.author.clone(),
            saved: event.saved.clone(),
            images: event.images.clone(),
            results: event.results.clone(),
            result_fact_ledger: event.result_fact_ledger.clone(),
            history_ledger: event.history_ledger.clone(),
            history_baseline: runtime.history_baseline.clone(),
            owners: event.owners.clone(),
            selections: event.selections.clone(),
            physical: runtime.physical_selections.clone(),
            catalog: event.facts.catalog.clone(),
            catalog_value: event.catalog_value.clone(),
            settings: event.facts.settings.clone(),
            selected_settings: event.facts.selected_settings.clone(),
            archive: event.facts.archive.clone(),
            selected_archive: event.facts.selected_archive.clone(),
            archive_value: event.archive_value.clone(),
            selected_archive_value: event.selected_archive_value.clone(),
            folders_value: event.folders_value.clone(),
            selected_folders_value: event.selected_folders_value.clone(),
            selected_resource_catalog_ref: event.facts.selected_resource_catalog.clone(),
            selected_resource_catalog_value: event.selected_resource_catalog_value.clone(),
            folders: event.facts.folders.clone(),
            selected_folders: event.facts.selected_folders.clone(),
            folders_ref: event.folders_ref.clone(),
            selected_folders_ref: event.selected_folders_ref.clone(),
            sequence: event.sequence,
            state: projected.as_ref().map(|event| event.state.clone()),
            live_source: event.facts.live_after.clone(),
            projection_source,
            pending,
            control: runtime.control_reservation.clone(),
        };
        let next = LiveSnapshot {
            runtime: metadata,
            copies: after.working_copies.clone(),
            tombstones: after.tombstones.clone(),
            asset_publication: after
                .catalog
                .assets
                .iter()
                .map(|(id, a)| (*id, (a.current_revision, a.updated_at)))
                .collect(),
            catalog_time: after.catalog.updated_at,
            cursor: result.to,
            revision: session.revision,
            epoch,
            policy: session.entrypoint_policy_generation,
            allocation: session.review_allocation_epoch,
            history: history.clone(),
        };
        let tail = AcceptedSaveTail {
            kind,
            entry,
            before: None,
            after: projected.as_ref().map(|event| event.state.clone()),
            live_before: runtime.live_source(),
            live_after: next.runtime.live_source.clone(),
            frame: projected.as_ref().map(|event| event.frame.clone()),
            reservation,
            command_id: event.facts.command_id,
            binding: event.facts.binding,
            terminal: event.facts.terminal.clone(),
            entry_ref: event.facts.entry.clone(),
            sequence: event.sequence,
            from: result.from,
            to: result.to,
            before_history: session.history.clone(),
            after_history: history.clone(),
        };
        // All allocations/proofs happen before the actual author acceptance.
        // The caller holds the SINGLE lane plus this flight guard until commit.
        Ok(SaveAcceptance {
            data,
            after: next,
            tail,
        })
    }
}
impl SaveAcceptance<'_> {
    pub(in super::super) fn commit(mut self) {
        self.data.live = self.after;
        self.data.tail.push(self.tail);
    }
}
impl ReferenceSaveFlight {
    pub(in super::super) fn original_binding(&self) -> Arc<SaveBinding> {
        self.capture.binding.clone()
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(in super::super) fn resume_reference_save(
        &self,
        flight: Arc<ReferenceSaveFlight>,
    ) -> Result<FrozenReferenceSave, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference authority missing"))?;
        let lane = runtime.lane.clone();
        refs::require(
            lane.lock()
                .map_err(|_| refs::invalid("publication lane poisoned"))?
                .save
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &flight)),
            "original uncertain Save retired",
        )?;
        let publisher = {
            let mut data = flight
                .data
                .lock()
                .map_err(|_| refs::invalid("original Save flight poisoned"))?;
            let prepublication = matches!(
                data.phase,
                ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed
            );
            refs::require(
                matches!(
                    data.phase,
                    ReferenceSavePhase::Unknown | ReferenceSavePhase::Confirmed
                ) || prepublication
                    || ReferenceSaveFlight::retained_prepublication_failure(&data),
                "original Save is not awaiting reconciliation/installation",
            )?;
            refs::require(
                data.publisher.upgrade().is_none(),
                "original publisher is still active",
            )?;
            if prepublication {
                data.phase = ReferenceSavePhase::Preparing;
            }
            let publisher = Arc::new(());
            data.publisher = Arc::downgrade(&publisher);
            publisher
        };
        Ok(FrozenReferenceSave {
            publisher,
            flight,
            lane,
            finished: false,
        })
    }
}
