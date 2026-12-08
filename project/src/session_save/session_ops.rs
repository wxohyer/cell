//! ProjectResourceSession 保存队列记录、状态查询与冻结提交准备实现。

use super::*;

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Exact save-only rebase. The original request remains the idempotency key;
    /// all preparation/authorization uses the actual current published revision.
    /// Receipts continue reporting that actual revision, never the UI's old alias.
    pub(in super::super) fn session_edit_command<'a>(
        &self,
        request: &'a ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> Result<std::borrow::Cow<'a, ProjectCommandRequest>, ProjectCommandError> {
        if saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .is_some_and(|flight| {
                flight.lock().expect("save flight lock").tail.len() >= MAX_SAVE_TAIL
            })
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "frozen save edit tail exceeds budget",
            ));
        }
        if request.expected_revision == self.revision {
            self.validate_request(request)?;
            return Ok(std::borrow::Cow::Borrowed(request));
        }
        let proven = if expected == self.edit_cursor() && !self.recovery_required {
            let aliases = save_aliases().lock().expect("save alias lock");
            aliases.get(&self.edit_session).is_some_and(|chain| {
                if chain.back().is_none_or(|last| {
                    last.after != self.revision
                        || last.cursor.seq != self.saved_through_seq
                        || last.project != self.state.catalog.project_id
                }) {
                    return false;
                }
                let mut revision = request.expected_revision;
                for alias in chain {
                    if alias.before != revision {
                        continue;
                    }
                    if alias.project != self.state.catalog.project_id
                        || alias.cursor.session != expected.session
                        || expected.seq < alias.cursor.seq
                    {
                        return false;
                    }
                    revision = alias.after;
                    if revision == self.revision {
                        return true;
                    }
                }
                false
            })
        } else {
            false
        };
        if !proven {
            self.validate_request(request)?;
        }
        let mut rebased = request.clone();
        rebased.expected_revision = self.revision;
        self.validate_request(&rebased)?;
        Ok(std::borrow::Cow::Owned(rebased))
    }

    /// Immutable accepted-effect capture; independent of recovery-log support.
    /// This never encodes a body or clones the Project state/history on warm edits.
    pub(in super::super) fn record_session_save_edit(
        &self,
        command: &ProjectCommandRequest,
        receipt: &crate::ProjectSessionEditResult,
    ) {
        let flight = saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .cloned();
        let Some(flight) = flight else {
            return;
        };
        let mut flight = flight.lock().expect("save flight lock");
        if receipt.to.seq <= flight.cursor.seq {
            return;
        }
        let (kind, change) = match command.command {
            ProjectCommand::Undo => (TailKind::Undo, self.history.next_redo()),
            ProjectCommand::Redo => (TailKind::Redo, self.history.next_undo()),
            _ => (TailKind::Execute, self.history.next_undo()),
        };
        let change = change
            .expect("accepted command has an operation history entry")
            .clone();
        let copies = change
            .operations()
            .iter()
            .filter_map(copy_asset)
            .map(|asset| (asset, self.state.working_copies.get(&asset).cloned()))
            .collect();
        flight.tail.push(SavedTailEdit {
            seq: receipt.to.seq,
            command_id: command.command_id,
            kind,
            change,
            copies,
        });
    }

    pub(in super::super) fn record_session_checkpoint_save_edit(
        &self,
        change: &ProjectChangeSet,
        receipt: &crate::ProjectSessionEditResult,
    ) {
        let flight = saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .cloned();
        let Some(flight) = flight else {
            return;
        };
        let mut flight = flight.lock().expect("save flight lock");
        if receipt.to.seq > flight.cursor.seq {
            flight.tail.push(SavedTailEdit {
                seq: receipt.to.seq,
                command_id: receipt.command_id,
                kind: TailKind::Checkpoint,
                change: change.clone(),
                copies: BTreeMap::new(),
            });
        }
    }

    /// Read-only GC roots, not another author model. Both old/new outcomes and
    /// accepted suffixes remain rooted until the original flight is consumed.
    pub(in super::super) fn save_flight_retention_roots(
        &self,
    ) -> Result<Vec<serde_json::Value>, crate::ProjectCommitError> {
        let flight = saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .cloned();
        let Some(flight) = flight else {
            return Ok(Vec::new());
        };
        let flight = flight.lock().expect("save flight lock");
        let mut roots = vec![serde_json::json!({"flight_objects": flight.retention_objects})];
        if let Some(prepared) = &flight.prepared {
            roots.push(
                serde_json::json!({"author": prepared.author, "published": prepared.published,
                "candidate": prepared.candidate, "relation_objects": prepared.evidence.objects,
                "checkpoint": prepared.checkpoint.backup_record()}),
            );
            let (undo, redo) = prepared.history.entries_for_backup();
            roots.extend(undo.iter().chain(redo).map(ProjectChangeSet::backup_record));
        }
        for edit in &flight.tail {
            roots.push(
                serde_json::json!({"change": edit.change.backup_record(), "copies": edit.copies}),
            );
        }
        Ok(roots)
    }

    pub fn session_save_needs_reconciliation(&self) -> bool {
        if let Some(reference) = &self.reference {
            return reference
                .lane
                .lock()
                .map(|lane| lane.needs_reconciliation())
                .unwrap_or(true);
        }
        saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .is_some_and(|flight| {
                matches!(
                    flight.lock().expect("save flight lock").phase,
                    SavePhase::Complete | SavePhase::Uncertain | SavePhase::Reconciling
                )
            })
    }

    pub(in super::super) fn session_discard_pending(&self) -> bool {
        saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .is_some_and(|f| {
                matches!(
                    f.lock().expect("save flight lock").request.command,
                    ProjectCommand::DiscardAllSessionEdits
                )
            })
    }

    pub fn session_save_in_progress(&self) -> bool {
        if let Some(reference) = &self.reference {
            return reference
                .lane
                .lock()
                .map(|lane| lane.save.is_some())
                .unwrap_or(true);
        }
        saves()
            .lock()
            .expect("save registry lock")
            .get(&self.edit_session)
            .is_some_and(|flight| {
                matches!(
                    flight.lock().expect("save flight lock").phase,
                    SavePhase::Preparing | SavePhase::Publishing | SavePhase::Reconciling
                )
            })
    }

    pub(in super::super) fn reject_archived_only_save(
        &self,
        request: &ProjectCommandRequest,
    ) -> Result<(), ProjectCommandError> {
        if matches!(request.command, ProjectCommand::SaveAll)
            && self.has_dirty_author_copies()
            && !self.state.working_copies.values().any(|c| c.dirty)
            && self
                .published_state
                .as_ref()
                .is_none_or(|saved| *saved == self.state)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "retired dirty author bodies require explicit project discard or restore and save; project save does not commit retired documents",
            ));
        }
        Ok(())
    }

    /// Short memory-only freeze. None preserves the existing nonmemory SaveAll path.
    pub fn freeze_session_save(
        &mut self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
    ) -> Result<Option<FrozenSessionSave>, Box<ProjectSessionSaveResult>> {
        self.freeze_session_save_with_history(
            request,
            expected,
            crate::ProjectSessionSaveHistory::Checkpoint,
        )
    }

    pub fn freeze_session_save_with_history(
        &mut self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        history_policy: crate::ProjectSessionSaveHistory,
    ) -> Result<Option<FrozenSessionSave>, Box<ProjectSessionSaveResult>> {
        if self.reference.is_some() {
            let plan = self
                .reference_save_review(request, expected, history_policy)
                .map_err(|error| Box::new(self.save_failure(request, error)))?;
            return self.freeze_prepared_session_save(plan).map(Some);
        }
        let _performance = crate::diagnostics::ProjectPerformanceSpan::start(
            crate::diagnostics::ProjectPerformanceStage::SaveFreeze,
            Some(request.command_id),
        );
        let fail = |session: &Self, error| Box::new(session.save_failure(request, error));
        if history_policy == crate::ProjectSessionSaveHistory::Preserve
            && !matches!(request.command, ProjectCommand::SaveAll)
        {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "history-preserving automatic publication requires SaveAll",
                ),
            ));
        }
        if !matches!(
            request.command,
            ProjectCommand::SaveAll
                | ProjectCommand::CommitWorkingCopy { .. }
                | ProjectCommand::DiscardAllSessionEdits
        ) || request.dry_run
        {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "session save requires SaveAll or CommitWorkingCopy with dry_run=false",
                ),
            ));
        }
        let registry = saves().lock().expect("save registry lock");
        if let Some(flight) = registry.get(&self.edit_session) {
            let mut pending = flight.lock().expect("save flight lock");
            if matches!(
                pending.phase,
                SavePhase::Preparing | SavePhase::Publishing | SavePhase::Reconciling
            ) {
                return Err(fail(
                    self,
                    ProjectCommandError::new(
                        ProjectErrorCode::OperationFailed,
                        "another frozen save is active",
                    ),
                ));
            }
            if pending.request != *request
                || pending.cursor != expected
                || pending.history_policy != history_policy
            {
                return Err(fail(
                    self,
                    ProjectCommandError::new(
                        ProjectErrorCode::RecoveryRequired,
                        "reconcile the original save request before starting another save",
                    ),
                ));
            }
            // A finished outcome may still need installation if its host future was dropped.
            if pending.phase == SavePhase::Uncertain {
                pending.phase = SavePhase::Reconciling;
            }
            return Ok(Some(FrozenSessionSave {
                reference: None,
                author: None,
                flight: Some(flight.clone()),
                finished: false,
                reviewed_ready: false,
            }));
        }
        drop(registry);
        if expected != self.edit_cursor() {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "session edit cursor changed before save",
                ),
            ));
        }
        self.validate_request(request)
            .map_err(|error| fail(self, error))?;
        self.reject_archived_only_save(request)
            .map_err(|error| fail(self, error))?;
        if let ProjectCommand::CommitWorkingCopy { asset, .. } = request.command {
            crate::external_plan::authorize(
                &self.state,
                &request.principal,
                "project.domain.commit",
                Some(asset),
            )
            .map_err(|error| fail(self, error))?;
            if !self.state.catalog.assets.contains_key(&asset) {
                return Err(fail(
                    self,
                    ProjectCommandError::new(
                        ProjectErrorCode::TargetNotFound,
                        "document asset missing",
                    ),
                ));
            }
            if self
                .state
                .working_copies
                .get(&asset)
                .is_none_or(|copy| !copy.dirty)
            {
                return Err(Box::new(ProjectSessionSaveResult {
                    command: self.validated(request),
                    saved_through: ProjectEditCursor {
                        session: self.edit_session,
                        seq: self.saved_through_seq,
                    },
                }));
            }
        }
        if matches!(request.command, ProjectCommand::DiscardAllSessionEdits) {
            self.authorize(&request.principal, "project.session.discard")
                .map_err(|e| fail(self, e))?;
            self.authorize(&request.principal, "project.view")
                .map_err(|e| fail(self, e))?;
            if request.label.len() > 4096 || request.merge_key.is_some() {
                return Err(fail(
                    self,
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        "discard requires a bounded unmerged request",
                    ),
                ));
            }
            if !self.recovery_required
                && !self.has_unpublished_edits()
                && !self.has_dirty_author_copies()
                && self.saved_through_seq == self.edit_seq
            {
                return Err(Box::new(ProjectSessionSaveResult {
                    command: self.validated(request),
                    saved_through: expected,
                }));
            }
        }
        if self.published_state.is_none()
            && !matches!(request.command, ProjectCommand::DiscardAllSessionEdits)
        {
            if history_policy == crate::ProjectSessionSaveHistory::Preserve {
                return Err(Box::new(ProjectSessionSaveResult {
                    command: self.validated(request),
                    saved_through: ProjectEditCursor {
                        session: self.edit_session,
                        seq: self.saved_through_seq,
                    },
                }));
            }
            return Ok(None);
        }
        let mut registry = saves().lock().expect("save registry lock");
        if registry.len() >= MAX_SAVE_FLIGHTS {
            return Err(fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "too many unreconciled frozen saves",
                ),
            ));
        }
        self.next_revision().map_err(|error| fail(self, error))?;
        let dirty = self
            .state
            .working_copies
            .iter()
            .filter(|(asset, copy)| copy.dirty && save_selects_asset(&request.command, **asset))
            .count();
        // prepare_commit_working_copy uses an AssetRevisionId and ChangeSetId per
        // dirty asset, then the combined candidate uses one ChangeSetId. Consume
        // them from the LIVE generator now; never install a worker's older clone.
        let allocation_epoch = self.review_allocation_epoch.checked_add(1).ok_or_else(|| {
            fail(
                self,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionOverflow,
                    "review ID reservation epoch exhausted",
                ),
            )
        })?;
        let ids = ReservedIds((0..dirty * 2 + 1).map(|_| self.ids.next_raw()).collect());
        self.review_allocation_epoch = allocation_epoch;
        let author = FrozenAuthor {
            history_policy,
            last_publication: self.last_publication.clone(),
            state: self.state.clone(),
            published: self.published_state.as_ref().unwrap_or(&self.state).clone(),
            revision: self.revision,
            epoch: self.state_epoch,
            policies: self.entrypoint_policies.clone(),
            policy_generation: self.entrypoint_policy_generation,
            history: self.history.clone(),
            adapters: self.domain_adapters.clone(),
            ids,
        };
        let flight = Arc::new(Mutex::new(SaveFlight {
            request: request.clone(),
            history_policy,
            cursor: expected,
            phase: SavePhase::Preparing,
            prepared: None,
            outcome: None,
            diagnostics: Vec::new(),
            tail: Vec::new(),
            retention_objects: Default::default(),
        }));
        registry.insert(self.edit_session, flight.clone());
        Ok(Some(FrozenSessionSave {
            reference: None,
            author: Some(author),
            flight: Some(flight),
            finished: false,
            reviewed_ready: false,
        }))
    }

}
