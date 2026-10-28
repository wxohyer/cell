//! Frozen-prefix publication. The live author state is never moved into a save worker.
use super::*;
use db::{AssetId, ChangeSetId, ReversibleOperation};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, OnceLock};

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "session_save_concurrency_tests.rs"]
mod concurrency_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "session_document_save_tests.rs"]
mod document_save_tests;
#[path = "session_save_review.rs"]
mod review;
pub use review::ProjectPreparedSessionSave;
#[path = "session_lifecycle.rs"]
mod lifecycle;
pub use lifecycle::{
    PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES, ProjectSessionDiscardResult,
    ProjectSessionLifecycleStatus,
};

/// Publication scope is explicit; Settings is never represented by asset=None.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectSessionSaveScope {
    Project,
    Document(AssetId),
    Settings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSessionSaveResult {
    pub command: ProjectCommandResult,
    pub saved_through: ProjectEditCursor,
}

// Only in-flight transaction coordination lives here, never mutable author authority.
// Keeping this bounded sidecar local to the save module avoids changing the Session
// layout owned by the parallel incremental-authoring work. Uncertain candidates stay
// rooted until their original request reconciles the journal; they are never evicted.
const MAX_SAVE_FLIGHTS: usize = 64;
static SAVES: OnceLock<Mutex<BTreeMap<ProjectEditSessionId, Arc<Mutex<SaveFlight>>>>> =
    OnceLock::new();
// Save-only revision edges, bounded independently of uncertain publication roots.
// Evicting an old proof only makes stale requests conflict; it never grants access.
static SAVE_ALIASES: OnceLock<Mutex<BTreeMap<ProjectEditSessionId, VecDeque<SaveAlias>>>> =
    OnceLock::new();
struct SaveAlias {
    project: db::ProjectId,
    before: ProjectRevision,
    after: ProjectRevision,
    cursor: ProjectEditCursor,
}
fn save_aliases() -> &'static Mutex<BTreeMap<ProjectEditSessionId, VecDeque<SaveAlias>>> {
    SAVE_ALIASES.get_or_init(Default::default)
}
pub(super) fn record_save_alias(
    project: db::ProjectId,
    before: ProjectRevision,
    after: ProjectRevision,
    cursor: ProjectEditCursor,
) {
    let mut aliases = save_aliases().lock().expect("save alias lock");
    if !aliases.contains_key(&cursor.session) && aliases.len() >= MAX_SAVE_FLIGHTS {
        aliases.pop_first();
    }
    let chain = aliases.entry(cursor.session).or_default();
    if chain
        .back()
        .is_some_and(|last| last.after != before || last.project != project)
    {
        chain.clear();
    }
    chain.push_back(SaveAlias {
        project,
        before,
        after,
        cursor,
    });
    while chain.len() > 16 {
        chain.pop_front();
    }
}

fn saves() -> &'static Mutex<BTreeMap<ProjectEditSessionId, Arc<Mutex<SaveFlight>>>> {
    SAVES.get_or_init(Default::default)
}

#[derive(Clone, Copy, PartialEq)]
enum SavePhase {
    Preparing,
    Publishing,
    Uncertain,
    // Original uncertain request exclusively claimed; never a new publication.
    Reconciling,
    Complete,
}
struct SaveFlight {
    request: ProjectCommandRequest,
    history_policy: crate::ProjectSessionSaveHistory,
    cursor: ProjectEditCursor,
    phase: SavePhase,
    prepared: Option<Arc<PreparedSessionSave>>,
    outcome: Option<Result<crate::ProjectPublicationReceipt, ProjectCommandError>>,
    diagnostics: Vec<ProjectDiagnostic>,
    tail: Vec<SavedTailEdit>,
    retention_objects: std::collections::BTreeSet<db::BlobId>,
}

const MAX_SAVE_TAIL: usize = 10_000;
#[derive(Clone, Copy)]
enum TailKind {
    Execute,
    Checkpoint,
    Undo,
    Redo,
}
#[derive(Clone)]
struct SavedTailEdit {
    seq: u64,
    command_id: crate::ProjectCommandId,
    kind: TailKind,
    change: ProjectChangeSet,
    copies: BTreeMap<AssetId, Option<crate::ProjectWorkingCopy>>,
}

#[derive(Clone)]
struct ReservedIds(VecDeque<cell_id::CellId>);
impl IdGenerator for ReservedIds {
    fn next_raw(&mut self) -> cell_id::CellId {
        self.0.pop_front().expect("save IDs reserved at freeze")
    }
}

struct FrozenAuthor {
    required_capabilities: Vec<String>,
    history_policy: crate::ProjectSessionSaveHistory,
    last_publication: Option<crate::ProjectPublicationReceipt>,
    state: ProjectResourceState,
    published: ProjectResourceState,
    revision: ProjectRevision,
    epoch: u64,
    policies: BTreeMap<String, ProjectEntrypointPolicy>,
    policy_generation: u64,
    history: OperationHistory<ProjectChangeSet>,
    adapters: Vec<Arc<dyn ProjectDomainAdapter>>,
    ids: ReservedIds,
}

/// Owned immutable capture. Run `publish` after releasing the Session guard, then
/// consume `complete_session_save` under a short guard. Do not discard a write future.
/// Reusing the *same* request after an uncertain result reconciles, never republishes.
pub struct FrozenSessionSave {
    author: Option<FrozenAuthor>,
    flight: Option<Arc<Mutex<SaveFlight>>>,
    reference: Option<super::reference_save::FrozenReferenceSave>,
    finished: bool,
    reviewed_ready: bool,
}

/// Publication outcome rooted independently of the live Session until installation.
pub struct CompletedSessionSave {
    flight: Option<Arc<Mutex<SaveFlight>>>,
    reference: Option<super::reference_save::CompletedReferenceSave>,
}

struct PreparedSessionSave {
    published: ProjectResourceState,
    author: ProjectResourceState,
    candidate: ProjectResourceState,
    revision: ProjectRevision,
    next_revision: ProjectRevision,
    forward: Vec<ProjectChange>,
    evidence: crate::domain_relations::ProjectRelationEvidence,
    history: OperationHistory<ProjectChangeSet>,
    checkpoint: ProjectChangeSet,
    settings_only: bool,
    discard: Option<lifecycle::DiscardPublication>,
    saved_through: u64,
    accepted_ids: std::collections::BTreeSet<crate::ProjectCommandId>,
}

impl Drop for FrozenSessionSave {
    fn drop(&mut self) {
        if self.reference.is_some() {
            return;
        }
        if !self.finished {
            let mut flight = self.legacy_flight().lock().expect("save flight lock");
            if flight.phase == SavePhase::Preparing {
                flight.outcome = Some(Err(ProjectCommandError::new(
                    ProjectErrorCode::Cancelled,
                    "frozen save abandoned before publication",
                )));
                flight.phase = SavePhase::Complete;
            } else if matches!(flight.phase, SavePhase::Publishing | SavePhase::Reconciling) {
                flight.phase = SavePhase::Uncertain;
            }
        }
    }
}

impl FrozenSessionSave {
    fn legacy_flight(&self) -> &Arc<Mutex<SaveFlight>> {
        self.flight.as_ref().expect("legacy-only save helper")
    }
    pub(super) fn for_reference(value: super::reference_save::FrozenReferenceSave) -> Self {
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
                required_capabilities: author.required_capabilities,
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

    fn set_outcome(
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

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Exact save-only rebase. The original request remains the idempotency key;
    /// all preparation/authorization uses the actual current published revision.
    /// Receipts continue reporting that actual revision, never the UI's old alias.
    pub(super) fn session_edit_command<'a>(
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
    pub(super) fn record_session_save_edit(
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

    pub(super) fn record_session_checkpoint_save_edit(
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
    pub(super) fn save_flight_retention_roots(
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

    pub(super) fn session_discard_pending(&self) -> bool {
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

    pub(super) fn reject_archived_only_save(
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
            required_capabilities: self.required_capabilities.clone(),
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
    pub(super) fn authorize_settings_publication(
        &self,
        principal: &PrincipalContext,
    ) -> Result<(), ProjectCommandError> {
        crate::external_plan::authorize(&self.state, principal, "project.settings.edit", None)?;
        self.authorize_settings_main(principal, self.state.entrypoints.get("main").copied())
    }
    async fn prepare_settings_save_candidate(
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

    fn save_failure(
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

    async fn prepare_session_save_candidate(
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

fn save_selects_asset(command: &ProjectCommand, asset: AssetId) -> bool {
    match command {
        ProjectCommand::SaveAll => true,
        ProjectCommand::CommitWorkingCopy {
            asset: selected, ..
        } => *selected == asset,
        _ => false,
    }
}

fn copy_asset(operation: &crate::ProjectResourceOperation) -> Option<AssetId> {
    match operation {
        crate::ProjectResourceOperation::SetWorkingCopy { asset, .. }
        | crate::ProjectResourceOperation::ApplyDomainDelta { asset, .. } => Some(*asset),
        _ => None,
    }
}

fn tail_change(
    edit: &SavedTailEdit,
    state: &ProjectResourceState,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let mut record = edit.change.recovery_record();
    let mut before_dirty = BTreeMap::new();
    let mut after_dirty = BTreeMap::new();
    for operation in &mut record.operations {
        match operation {
            crate::ProjectResourceOperation::SetWorkingCopy {
                asset,
                before,
                after,
            } => {
                *before = state.working_copies.get(asset).cloned().map(Box::new);
                *after = edit.copies.get(asset).cloned().flatten().map(Box::new);
                before_dirty.insert(*asset, before.as_ref().is_some_and(|copy| copy.dirty));
                after_dirty.insert(*asset, after.as_ref().is_some_and(|copy| copy.dirty));
            }
            crate::ProjectResourceOperation::ApplyDomainDelta {
                asset,
                before,
                after,
                reversed,
                ..
            } => {
                let old =
                    crate::session_recovery::RecoveryCopyMeta::from(&state.working_copies[asset]);
                let new = crate::session_recovery::RecoveryCopyMeta::from(
                    edit.copies[asset].as_ref().expect("accepted delta body"),
                );
                before_dirty.insert(*asset, old.dirty);
                after_dirty.insert(*asset, new.dirty);
                (*before, *after) = if *reversed { (new, old) } else { (old, new) };
            }
            crate::ProjectResourceOperation::SetAsset { id, before, after } => {
                let unchanged_version = before.as_ref().map(|a| a.current_revision)
                    == after.as_ref().map(|a| a.current_revision);
                *before = state.catalog.assets.get(id).cloned().map(Box::new);
                if unchanged_version && let Some(after) = after {
                    after.current_revision = before.as_ref().and_then(|a| a.current_revision);
                }
            }
            crate::ProjectResourceOperation::SetRetiredAsset { id, before, after } => {
                *before = state.catalog.retired_assets.get(id).cloned().map(Box::new);
                if let (Some(after), Some(published)) = (after, state.catalog.assets.get(id)) {
                    after.current_revision = published.current_revision;
                }
            }
            crate::ProjectResourceOperation::SetCatalogUpdatedAt { before, .. } => {
                *before = state.catalog.updated_at;
            }
            _ => {}
        }
    }
    for (changes, flags) in [
        (&mut record.forward_changes, &after_dirty),
        (&mut record.reverse_changes, &before_dirty),
    ] {
        for change in changes {
            if let ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && let Some(flag) = flags.get(asset)
            {
                *dirty = *flag;
            }
        }
    }
    // Process-local contextual copy only. The current tail/move CID must NOT
    // replace the original entry producer, even in Redo-as-Execute fallback.
    ProjectChangeSet::from_recovery_record(&state.catalog, record)
        .with_contextual_origin_from(&edit.change)
}

type SaveReplay = (
    ProjectResourceState,
    OperationHistory<ProjectChangeSet>,
    Result<
        Vec<crate::session_recovery::PendingRecoveryFrame>,
        crate::session_recovery::RecoveryLogError,
    >,
);
fn replay_save_tail(
    prepared: &PreparedSessionSave,
    tail: &[SavedTailEdit],
    cursor: ProjectEditCursor,
) -> Result<SaveReplay, ProjectCommandError> {
    use crate::session_recovery::PendingRecoveryFrame;
    let mut state = prepared.author.clone();
    let mut history = prepared.history.clone();
    if !prepared.checkpoint.operations().is_empty() {
        let checkpoint = history
            .prepare_execute(&mut state, prepared.checkpoint.clone())
            .map_err(history_error)?;
        // Local synchronous scratch, no await or history mutation since prepare.
        require_history_source(&history, &checkpoint)?;
        history.commit_prepared::<ProjectResourceState>(checkpoint);
    }
    // Frames must start at the actual published image, including its final
    // catalog timestamp, not an earlier checkpoint-application intermediate.
    state = if prepared.settings_only {
        let mut author = prepared.author.clone();
        author.catalog.project_manifest_hash = prepared.candidate.catalog.project_manifest_hash;
        author.catalog.updated_at = prepared.candidate.catalog.updated_at;
        author
    } else {
        prepared.candidate.clone()
    };
    state
        .retain_published_history(&prepared.candidate)
        .map_err(operation_error)?;
    // Frozen capture is O(1); the unchanged legacy seed is enumerated only
    // later by PendingRecoveryFrame::to_frame_bounded.
    let seed = history.clone();
    let mut pending = Ok(Vec::new());
    for (index, edit) in tail.iter().enumerate() {
        if edit.seq != cursor.seq + index as u64 + 1 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RecoveryRequired,
                "save tail sequence differs",
            ));
        }
        let before = state.clone();
        let (change, move_direction, implicit_checkpoint_undo) = match edit.kind {
            TailKind::Checkpoint => {
                let mut change = tail_change(edit, &state)?;
                change.apply(&mut state).map_err(operation_error)?;
                (change, None, false)
            }
            TailKind::Execute => {
                let change = tail_change(edit, &state)?;
                let execution = history
                    .prepare_execute(&mut state, change.clone())
                    .map_err(history_error)?;
                // Local synchronous scratch, no await or history mutation since prepare.
                require_history_source(&history, &execution)?;
                history.commit_prepared::<ProjectResourceState>(execution);
                (change, None, false)
            }
            TailKind::Undo => {
                let mut implicit = false;
                if history
                    .next_undo()
                    .is_some_and(|c| c.id == prepared.checkpoint.id)
                    && edit.change.id != prepared.checkpoint.id
                {
                    // An Undo already accepted while the save was invisible targeted
                    // the earlier author command. Cross the newly inserted checkpoint
                    // before that target; both entries remain on the Redo stack.
                    history.prepare_undo(&mut state).map_err(history_error)?;
                    state
                        .retain_published_history(&prepared.candidate)
                        .map_err(operation_error)?;
                    history.commit_undo::<ProjectResourceState>();
                    implicit = true;
                }
                let change = history
                    .next_undo()
                    .filter(|c| c.id == edit.change.id)
                    .cloned()
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            ProjectErrorCode::RecoveryRequired,
                            "save tail Undo target differs",
                        )
                    })?;
                history.prepare_undo(&mut state).map_err(history_error)?;
                history.commit_undo::<ProjectResourceState>();
                (change, Some(true), implicit)
            }
            TailKind::Redo if history.next_redo().is_some_and(|c| c.id == edit.change.id) => {
                let change = history.next_redo().expect("same Redo target").clone();
                history.prepare_redo(&mut state).map_err(history_error)?;
                history.commit_redo::<ProjectResourceState>();
                (change, Some(false), false)
            }
            TailKind::Redo => {
                // Save cleared a frozen Redo branch, but this Redo was accepted
                // before publication. Preserve its identity as a suffix execution.
                let change = tail_change(edit, &state)?;
                let execution = history
                    .prepare_execute(&mut state, change.clone())
                    .map_err(history_error)?;
                // Local synchronous scratch, no await or history mutation since prepare.
                require_history_source(&history, &execution)?;
                history.commit_prepared::<ProjectResourceState>(execution);
                (change, None, false)
            }
        };
        state
            .retain_published_history(&prepared.candidate)
            .map_err(operation_error)?;
        // Retain the actual accepted COW body rather than a replay-created clone.
        // Metadata belongs to the contextual history; bodies are the same validated effect.
        for (asset, body) in &edit.copies {
            if let (Some(copy), Some(body)) = (state.working_copies.get_mut(asset), body) {
                copy.bytes = body.bytes.clone();
            }
        }
        let frame = (|| {
            // A crossing Undo is one accepted EditSeq but moves two existing
            // history entries. Keep Undo{id} pointed at its original target and
            // capture the complete checkpoint + target transition, including
            // Catalog/version changes and every affected working copy.
            let crossing_operations = implicit_checkpoint_undo.then(|| {
                prepared
                    .checkpoint
                    .operations()
                    .iter()
                    .chain(change.operations())
                    .cloned()
                    .collect::<Vec<_>>()
            });
            let operations = crossing_operations
                .as_deref()
                .unwrap_or(change.operations());
            let mut frame = if !implicit_checkpoint_undo && change.is_domain_delta() {
                PendingRecoveryFrame::from_domain_delta(
                    edit.seq,
                    edit.command_id,
                    change.operations(),
                    move_direction.unwrap_or(false),
                )?
            } else {
                PendingRecoveryFrame::from_author_transition(
                    edit.seq,
                    edit.command_id,
                    &before,
                    &state,
                    operations,
                )?
            };
            frame = match move_direction {
                Some(undo) => frame.with_history_move(change.id, undo),
                None if matches!(edit.kind, TailKind::Checkpoint) => frame.with_checkpoint(&change),
                None => frame.with_history_execute(&change),
            };
            if index == 0 {
                frame = frame.with_history_seed(Some(seed.clone()));
            }
            Ok(frame)
        })();
        match (&mut pending, frame) {
            (Ok(frames), Ok(frame)) => frames.push(frame),
            (slot @ Ok(_), Err(error)) => *slot = Err(error),
            _ => {}
        }
    }
    Ok((state, history, pending))
}

/// Prove a save checkpoint from its exact reversible effects, not its label or
/// serialized capability. Only a content commit with an unchanged author body,
/// clean-marker transition and matching immutable revision ancestry is eligible.
fn is_recovery_save_checkpoint(change: &ProjectChangeSet, state: &ProjectResourceState) -> bool {
    use crate::ProjectResourceOperation as Op;
    use std::collections::BTreeSet;
    if change.capability() != "project.domain.commit" {
        return false;
    }
    let mut assets = BTreeSet::new();
    let mut copies = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    for operation in change.operations() {
        match operation {
            Op::SetAsset {
                id,
                before: Some(before),
                after: Some(after),
            } => {
                let Some(revision_id) = after.current_revision else {
                    return false;
                };
                if before.current_revision == after.current_revision
                    || state.catalog.assets.get(id) != Some(after.as_ref())
                {
                    return false;
                }
                let mut metadata = before.as_ref().clone();
                metadata.current_revision = after.current_revision;
                if metadata != **after {
                    return false;
                }
                let Some(revision) = state.catalog.revisions.get(&revision_id) else {
                    return false;
                };
                if revision.asset_id != *id || revision.parent != before.current_revision {
                    return false;
                }
                if !assets.insert(*id) {
                    return false;
                }
            }
            Op::SetWorkingCopy {
                asset,
                before: Some(before),
                after: Some(after),
            } => {
                if !before.dirty
                    || after.dirty
                    || before.domain != after.domain
                    || before.revision != after.revision
                    || before.bytes != after.bytes
                    || state.working_copies.get(asset) != Some(after.as_ref())
                {
                    return false;
                }
                if !copies.insert(*asset) {
                    return false;
                }
            }
            Op::SetRevisionRecord {
                id,
                before: None,
                after: Some(record),
            } => {
                if record.id != *id
                    || state.catalog.revisions.get(id) != Some(record.as_ref())
                    || state
                        .catalog
                        .assets
                        .get(&record.asset_id)
                        .and_then(|a| a.current_revision)
                        != Some(*id)
                    || !revisions.insert(record.asset_id)
                {
                    return false;
                }
                let Some(copy) = state.working_copies.get(&record.asset_id) else {
                    return false;
                };
                if record.blobs.len() != 1
                    || record.blobs[0].role != "content"
                    || record.blobs[0].blob != db::BlobId::for_bytes(&copy.bytes)
                    || record.blobs[0].len != copy.bytes.len() as u64
                {
                    return false;
                }
            }
            Op::SetCatalogUpdatedAt { .. } => {}
            _ => return false,
        }
    }
    // A timestamp-only/no-op Save checkpoint grants no document/layout effect.
    // Its target step still gets independently authorized and identity-checked.
    assets == copies && assets == revisions
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Recovery hook for one accepted history move. It may cross exactly one
    /// proven Save checkpoint before the original Undo target. Caller must compare
    /// the resulting full transition against the frame before installing anything.
    /// The supplied initializer keeps codec/source validation in the restore owner.
    pub(super) fn apply_recovery_history_move<F>(
        &self,
        principal: &PrincipalContext,
        history: &mut OperationHistory<ProjectChangeSet>,
        candidate: &mut ProjectResourceState,
        target: ChangeSetId,
        undo: bool,
        mut initialize: F,
    ) -> Result<Vec<crate::ProjectResourceOperation>, crate::session_recovery::RecoveryLogError>
    where
        F: FnMut(
            &mut ProjectResourceState,
            &[crate::ProjectResourceOperation],
        ) -> Result<(), crate::session_recovery::RecoveryLogError>,
    {
        use crate::session_recovery::RecoveryLogError as Error;
        let next = if undo {
            history.next_undo()
        } else {
            history.next_redo()
        }
        .ok_or(Error::Precondition)?;
        let crossing = undo && next.id != target;
        if crossing {
            let (entries, _) = history.entries_for_backup();
            if entries.len() < 2
                || entries[entries.len() - 2].id != target
                || !is_recovery_save_checkpoint(next, candidate)
            {
                return Err(Error::Precondition);
            }
        } else if next.id != target {
            return Err(Error::Precondition);
        }
        let checkpoint_id = crossing.then_some(next.id);
        // Work on isolated candidates so authorization/shape/codec failure never
        // leaves even the caller's scratch history partially moved.
        let mut scratch = candidate.clone();
        let mut scratch_history = history.clone();
        let mut operations = Vec::new();
        for expected in checkpoint_id.into_iter().chain(std::iter::once(target)) {
            let change = if undo {
                scratch_history.next_undo()
            } else {
                scratch_history.next_redo()
            }
            .filter(|change| change.id == expected)
            .cloned()
            .ok_or(Error::Precondition)?;
            for requirement in change.requirements_for_history(&scratch.catalog, undo) {
                let authorization = cell_permission::AuthorizationRequest::new(
                    principal,
                    &requirement.capability,
                    &requirement.scope,
                );
                if !scratch
                    .catalog
                    .policies
                    .authorize(authorization)
                    .is_allowed()
                {
                    return Err(Error::Validation);
                }
            }
            initialize(&mut scratch, change.operations())?;
            let moved = if undo {
                scratch_history.prepare_undo(&mut scratch)
            } else {
                scratch_history.prepare_redo(&mut scratch)
            }
            .map_err(|_| Error::Precondition)?;
            if !moved {
                return Err(Error::Precondition);
            }
            scratch
                .retain_published_history(&self.state)
                .map_err(|_| Error::Validation)?;
            operations.extend_from_slice(change.operations());
            if undo {
                scratch_history.commit_undo::<ProjectResourceState>();
            } else {
                scratch_history.commit_redo::<ProjectResourceState>();
            }
        }
        *candidate = scratch;
        *history = scratch_history;
        Ok(operations)
    }
}
