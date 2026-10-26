//! Scoped publication over the existing author state and one history.
//! The original request/policy/source are frozen before materialization. IDs
//! never consume a competing tail's generator; no producer is inferred from ID.
use super::*;
use crate::reference_format as refs;
use db::AssetId;
use serde::Serialize;
use std::sync::Mutex;

#[derive(Clone)]
pub(super) struct SaveSelection {
    pub owner: db::AssetId,
    pub author: refs::AuthorOwner,
    pub before: refs::SavedOwner,
    pub body: crate::ProjectDocumentBytes,
    pub domain: Arc<dyn ProjectDomainAdapter>,
    pub revision: db::AssetRevisionId,
}
pub(super) struct SaveBinding {
    pub project: db::ProjectId,
    pub request: ProjectCommandRequest,
    pub expected: ProjectEditCursor,
    pub policy: crate::ProjectSessionSaveHistory,
    pub digest: db::BlobId,
    pub frozen_digest: db::BlobId,
    pub live_source: refs::LiveSource,
    pub source: refs::ProjectionSource,
    pub epoch: u64,
    pub allocation: u64,
    pub policy_generation: u64,
    pub history: OperationHistory<ProjectChangeSet>,
    pub selected: Vec<SaveSelection>,
    pub at: chrono::DateTime<chrono::Utc>,
    pub checkpoint_id: Option<db::ChangeSetId>,
    pub preview: crate::ProjectCommandPreview,
    pub requirements: Vec<crate::AuthorizationRequirement>,
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn prepare_reference_save_binding(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        policy: crate::ProjectSessionSaveHistory,
    ) -> Result<SaveBinding, ProjectCommandError> {
        self.validate_request(request)?;
        self.authorize(&request.principal, "project.view")?;
        refs::require(expected == self.edit_cursor(), "Save author cursor changed")?;
        refs::require(
            !request.dry_run && request.merge_key.is_none(),
            "Save request flags",
        )?;
        let reference = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("reference authority missing"))?;
        let profile = match &request.command {
            ProjectCommand::SaveAll => None,
            ProjectCommand::CommitWorkingCopy { asset, .. } => Some(*asset),
            _ => {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "Save scope is outside scalar profile",
                ));
            }
        };
        if let Some(owner) = profile {
            refs::require(
                reference.owners.contains_key(&owner),
                "Save selected owner missing",
            )?;
        }
        let history_name = match policy {
            crate::ProjectSessionSaveHistory::Checkpoint => "checkpoint",
            crate::ProjectSessionSaveHistory::Preserve => "preserve",
        };
        let mut budget = refs::Budget::hot();
        let digest = refs::save_binding(request, expected, policy.into(), &mut budget)?;
        let selected_ids: Vec<_> = reference
            .owners
            .iter()
            .filter_map(|(id, author)| {
                (profile.is_none_or(|target| target == *id)
                    && reference
                        .selections
                        .get(id)
                        .is_some_and(|saved| saved.image != author.image))
                .then_some(*id)
            })
            .collect();
        let frozen_digest =
            refs::frozen_save_binding(digest, &reference.state_root, &selected_ids, &mut budget)?;
        let namespace = cell_id::NamespacedIdGenerator::new(reference.project.into_raw());
        let mut selected = Vec::new();
        let mut requirements = BTreeSet::new();
        let mut changes = Vec::new();
        for (&owner, author) in &reference.owners {
            if profile.is_some_and(|target| target != owner) {
                continue;
            }
            let before = reference
                .selections
                .get(&owner)
                .ok_or_else(|| refs::invalid("saved selection missing"))?;
            let copy = self
                .state
                .working_copies
                .get(&owner)
                .ok_or_else(|| refs::invalid("selected author copy missing"))?;
            refs::require(
                copy.revision == author.revision && copy.dirty == (author.image != before.image),
                "selected author source metadata",
            )?;
            let domain = self.adapter_for(owner)?;
            let descriptor = domain
                .persistence_descriptor()
                .ok_or_else(|| refs::invalid("selected domain profile absent"))?;
            refs::require(
                copy.bytes.size_upper_bound() as u64 <= descriptor.max_body_bytes,
                "selected body bound before materialization",
            )?;
            for capability in ["asset.view", "project.domain.commit"] {
                let required =
                    crate::AuthorizationRequirement::asset(&self.state.catalog, capability, owner);
                self.authorize_requirement(&request.principal, &required)?;
                requirements.insert(required);
            }
            // A true no-op still passed the exact selected-owner permissions.
            // It does not materialize, allocate IDs or write a result/WAL.
            if author.image == before.image {
                continue;
            }
            let revision = namespace.derive::<db::AssetRevisionId>(format!(
                "reference-saved-revision/1/{}/{frozen_digest}/{owner}/{}",
                request.command_id, author.image
            ));
            refs::require(
                !self.state.catalog.revisions.contains_key(&revision),
                "saved revision key already bound",
            )?;
            changes.push(ProjectChange::AssetRevisionChanged {
                asset: owner,
                before: Some(before.revision),
                after: Some(revision),
            });
            changes.push(ProjectChange::WorkingCopyChanged {
                asset: owner,
                dirty: false,
            });
            selected.push(SaveSelection {
                owner,
                author: author.clone(),
                before: before.clone(),
                body: copy.bytes.clone(),
                domain,
                revision,
            });
        }
        refs::require(selected.len() <= 2, "Save K bound")?;
        let checkpoint_id =
            if !selected.is_empty() && policy == crate::ProjectSessionSaveHistory::Checkpoint {
                Some(namespace.derive::<db::ChangeSetId>(format!(
                    "reference-save-checkpoint/1/{}/{frozen_digest}",
                    request.command_id
                )))
            } else {
                None
            };
        let preview = crate::ProjectCommandPreview {
            command_id: request.command_id,
            expected_revision: request.expected_revision,
            changes,
            affected_assets: selected.iter().map(|s| s.owner).collect(),
            semantic_mapping: Vec::new(),
            imported_assets: Default::default(),
        };
        Ok(SaveBinding {
            project: reference.project,
            request: request.clone(),
            expected,
            policy,
            digest,
            frozen_digest,
            live_source: reference.live_source(),
            source: reference.projection_source(),
            epoch: self.state_epoch,
            allocation: self.review_allocation_epoch,
            policy_generation: self.entrypoint_policy_generation,
            history: self.history.clone(),
            selected,
            at: chrono::Utc::now(),
            checkpoint_id,
            preview,
            requirements: requirements.into_iter().collect(),
        })
    }
}

#[derive(Clone)]
struct RuntimeCapture {
    project: db::ProjectId,
    head: refs::ConfirmedHead,
    fence: crate::ProjectReferenceWriterGuard,
    author: refs::Index,
    saved: refs::Index,
    images: refs::Index,
    results: refs::Index,
    result_ledger: refs::QuotaSet,
    history_ledger: refs::HistoryLedger,
    history_baseline: BTreeMap<AssetId, refs::ObjectRef>,
    owners: BTreeMap<AssetId, refs::AuthorOwner>,
    selections: BTreeMap<AssetId, refs::SavedOwner>,
    physical: BTreeMap<AssetId, refs::SavedOwner>,
    catalog: refs::ObjectRef,
    settings: refs::ObjectRef,
    sequence: u64,
    tip: Option<refs::ObjectRef>,
    state: refs::ObjectRef,
    live_source: refs::LiveSource,
    projection_source: refs::ProjectionSource,
    objects: refs::ObjectBatch,
    projection: refs::HistoryProjection,
    expired: u64,
}
impl RuntimeCapture {
    fn from_runtime(value: &refs::Runtime) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            project: value.project,
            head: value.head.clone(),
            fence: value
                .fence
                .clone()
                .ok_or_else(|| refs::invalid("Save requires writer guard"))?,
            author: value.author.clone(),
            saved: value.saved.clone(),
            images: value.images.clone(),
            results: value.results.clone(),
            result_ledger: value.result_ledger.clone(),
            history_ledger: value.history_ledger.clone(),
            history_baseline: value.history_baseline.clone(),
            owners: value.owners.clone(),
            selections: value.selections.clone(),
            physical: value.physical_selections.clone(),
            catalog: value.catalog.clone(),
            settings: value.settings.clone(),
            sequence: value.sequence,
            tip: value.latest_frame.clone(),
            state: value.state_root.clone(),
            live_source: value.live_source(),
            projection_source: value.projection_source(),
            objects: value.pending.clone(),
            projection: value.source_history.clone(),
            expired: value.expired_result_snapshots_through,
        })
    }
}
#[derive(Clone)]
struct LiveSnapshot {
    runtime: RuntimeCapture,
    copies: BTreeMap<AssetId, crate::ProjectWorkingCopy>,
    asset_publication:
        BTreeMap<AssetId, (Option<db::AssetRevisionId>, chrono::DateTime<chrono::Utc>)>,
    catalog_time: chrono::DateTime<chrono::Utc>,
    cursor: ProjectEditCursor,
    revision: ProjectRevision,
    epoch: u64,
    policy: u64,
    allocation: u64,
    history: OperationHistory<ProjectChangeSet>,
}
impl LiveSnapshot {
    fn capture<S: AsyncStorage, G: IdGenerator + Clone>(
        session: &ProjectResourceSession<S, G>,
    ) -> Result<Self, ProjectCommandError> {
        let runtime = RuntimeCapture::from_runtime(
            session
                .reference
                .as_ref()
                .ok_or_else(|| refs::invalid("reference Save source missing"))?,
        )?;
        refs::require(
            session.state.catalog.assets.len() <= 2
                && session.state.tombstones.is_empty()
                && session.state.catalog.retired_assets.is_empty()
                && session.state.working_copies.len() == runtime.owners.len(),
            "Save live owner scope",
        )?;
        Ok(Self {
            runtime,
            copies: session.state.working_copies.clone(),
            asset_publication: session
                .state
                .catalog
                .assets
                .iter()
                .map(|(id, a)| (*id, (a.current_revision, a.updated_at)))
                .collect(),
            catalog_time: session.state.catalog.updated_at,
            cursor: session.edit_cursor(),
            revision: session.revision,
            epoch: session.state_epoch,
            policy: session.entrypoint_policy_generation,
            allocation: session.review_allocation_epoch,
            history: session.history.clone(),
        })
    }
}
#[derive(Clone, Copy)]
pub(super) enum AcceptedTailKind {
    Execute,
    Undo,
    Redo,
    Noop,
}
#[derive(Clone)]
pub(super) struct AcceptedSaveTail {
    kind: AcceptedTailKind,
    entry: Option<db::operation_history::HistoryEntryLease<ProjectChangeSet>>,
    before: refs::ObjectRef,
    after: refs::ObjectRef,
    live_before: refs::LiveSource,
    live_after: refs::LiveSource,
    frame: refs::ObjectRef,
    sequence: u64,
    from: ProjectEditCursor,
    to: ProjectEditCursor,
    before_history: OperationHistory<ProjectChangeSet>,
    after_history: OperationHistory<ProjectChangeSet>,
}
struct SaveCapture {
    binding: Arc<SaveBinding>,
    author: ProjectResourceState,
    physical: ProjectResourceState,
    live: LiveSnapshot,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum ReferenceSavePhase {
    Preparing,
    Sealed,
    Writing,
    KnownFailed,
    Unknown,
    Confirmed,
    Complete,
}
struct SaveFlightData {
    publisher: std::sync::Weak<()>,
    phase: ReferenceSavePhase,
    live: LiveSnapshot,
    tail: Vec<AcceptedSaveTail>,
    plan: Option<Arc<refs::PreparedPublication>>,
    candidate: Option<Arc<SaveCandidate>>,
    outcome: Option<Result<refs::ConfirmedHead, ProjectCommandError>>,
}
pub(crate) struct ReferenceSaveFlight {
    capture: Arc<SaveCapture>,
    data: Mutex<SaveFlightData>,
}
struct SaveCandidate {
    images: refs::Index,
    saved: refs::Index,
    results: refs::Index,
    result_ledger: refs::QuotaSet,
    history_ledger: refs::HistoryLedger,
    history_baseline: BTreeMap<AssetId, refs::ObjectRef>,
    selections: BTreeMap<AssetId, refs::SavedOwner>,
    physical_selections: BTreeMap<AssetId, refs::SavedOwner>,
    history: OperationHistory<ProjectChangeSet>,
    catalog: refs::ObjectRef,
    settings: refs::ObjectRef,
    state: refs::ObjectRef,
    sequence: u64,
    next_revision: ProjectRevision,
    physical: ProjectResourceState,
    records: Vec<db::AssetRevision>,
    current_time: chrono::DateTime<chrono::Utc>,
    changes: Vec<ProjectChange>,
    live: LiveSnapshot,
    expired: u64,
    next_epoch: u64,
}
pub(super) struct FrozenReferenceSave {
    publisher: Arc<()>,
    pub(super) flight: Arc<ReferenceSaveFlight>,
    lane: Arc<Mutex<refs::PublicationLane>>,
    finished: bool,
}
pub(super) struct CompletedReferenceSave {
    pub(super) flight: Arc<ReferenceSaveFlight>,
    lane: Arc<Mutex<refs::PublicationLane>>,
}
impl ReferenceSaveFlight {
    pub(crate) fn acceptance_gate(&self) -> Result<(), ProjectCommandError> {
        let data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        if data.phase == ReferenceSavePhase::Preparing && data.tail.len() < 256 {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::OperationFailed,
                "Save publication Busy; command has not been accepted",
            ))
        }
    }
    pub(crate) fn needs_reconcile(&self) -> bool {
        self.data
            .lock()
            .map(|data| {
                matches!(
                    data.phase,
                    ReferenceSavePhase::Unknown | ReferenceSavePhase::Confirmed
                )
            })
            .unwrap_or(true)
    }
    pub(crate) fn uncertain(&self) -> bool {
        self.data
            .lock()
            .map(|d| d.phase == ReferenceSavePhase::Unknown)
            .unwrap_or(true)
    }
    pub(crate) fn owns_transition(
        &self,
        source: &[u8],
        actual: &[u8],
    ) -> Result<bool, ProjectCommandError> {
        let data = self
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        Ok(data
            .plan
            .as_ref()
            .is_some_and(|p| p.source() == Some(source) && p.recognizes_head(actual)))
    }
}

fn same_owner(a: &refs::AuthorOwner, b: &refs::AuthorOwner) -> bool {
    a.owner == b.owner && a.image == b.image && a.revision == b.revision
}
fn same_selection(a: &refs::SavedOwner, b: &refs::SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
fn actual_selection_changes(
    live: &LiveSnapshot,
    selections: &BTreeMap<AssetId, refs::SavedOwner>,
) -> Result<Vec<ProjectChange>, ProjectCommandError> {
    let mut changes = Vec::new();
    for (owner, after) in selections {
        let before = live
            .asset_publication
            .get(owner)
            .ok_or_else(|| refs::invalid("completion current asset metadata"))?;
        if before.0 != Some(after.revision) {
            changes.push(ProjectChange::AssetRevisionChanged {
                asset: *owner,
                before: before.0,
                after: Some(after.revision),
            });
        }
        let image = live
            .runtime
            .owners
            .get(owner)
            .ok_or_else(|| refs::invalid("completion semantic owner"))?;
        let dirty = image.image != after.image;
        if live
            .copies
            .get(owner)
            .ok_or_else(|| refs::invalid("completion actual body missing"))?
            .dirty
            != dirty
        {
            changes.push(ProjectChange::WorkingCopyChanged {
                asset: *owner,
                dirty,
            });
        }
    }
    Ok(changes)
}
fn replay_history(
    capture: &SaveCapture,
    live: &LiveSnapshot,
    tail: &[AcceptedSaveTail],
    checkpoint: Option<&ProjectChangeSet>,
    published: &[refs::SelectionChange],
) -> Result<
    (
        OperationHistory<ProjectChangeSet>,
        BTreeMap<AssetId, refs::SavedOwner>,
    ),
    ProjectCommandError,
> {
    refs::require(tail.len() <= 256, "accepted Save tail bound")?;
    let mut original_history = capture.binding.history.clone();
    let mut original_state = capture.binding.source.state.clone();
    let mut original_live = capture.binding.live_source.clone();
    let mut sequence = capture.live.runtime.sequence;
    let mut cursor = capture.binding.expected;
    let mut history = capture.binding.history.clone();
    let mut owners = capture.live.runtime.owners.clone();
    let mut selections = capture.live.runtime.selections.clone();
    if let Some(checkpoint) = checkpoint {
        let effect = &checkpoint
            .reference_entry()
            .ok_or_else(|| refs::invalid("Save checkpoint proof"))?
            .effect;
        refs::interpret_save_effect(effect, false, &mut owners, &mut selections)?;
        let plan = history
            .prepare_record::<ProjectResourceState>(checkpoint.clone())
            .map_err(history_error)?;
        history.commit_prepared::<ProjectResourceState>(plan);
    }
    if checkpoint.is_none() {
        for edge in published {
            selections.insert(edge.owner, edge.after.clone());
        }
    }
    for accepted in tail {
        refs::require(
            sequence.checked_add(1) == Some(accepted.sequence)
                && accepted.before == original_state
                && accepted.live_before == original_live
                && accepted.live_after == original_live.next_event(accepted.sequence)?
                && accepted.from == cursor
                && accepted.before_history.shares_root_with(&original_history),
            "continuous actual accepted Save tail",
        )?;
        refs::replay_save_step(
            match accepted.kind {
                AcceptedTailKind::Execute => refs::SaveReplayKind::Execute,
                AcceptedTailKind::Undo => refs::SaveReplayKind::Undo,
                AcceptedTailKind::Redo => refs::SaveReplayKind::Redo,
                AcceptedTailKind::Noop => refs::SaveReplayKind::Noop,
            },
            accepted.entry.as_ref(),
            checkpoint,
            &mut history,
            &mut owners,
            &mut selections,
        )?;
        if !matches!(accepted.kind, AcceptedTailKind::Noop) {
            refs::require(
                accepted.from.seq.checked_add(1) == Some(accepted.to.seq),
                "tail author step",
            )?;
        }
        sequence = accepted.sequence;
        cursor = accepted.to;
        original_state = accepted.after.clone();
        original_live = accepted.live_after.clone();
        original_history = accepted.after_history.clone();
    }
    refs::require(
        sequence == live.runtime.sequence
            && cursor == live.cursor
            && original_state == live.runtime.state
            && original_live == live.runtime.live_source
            && original_history.shares_root_with(&live.history),
        "completion source is exact accepted tail, not refreshed freeze baseline",
    )?;
    refs::require(
        owners.len() == live.runtime.owners.len()
            && owners.iter().all(|(owner, a)| {
                live.runtime
                    .owners
                    .get(owner)
                    .is_some_and(|b| same_owner(a, b))
            }),
        "Save changed actual accepted semantic endpoints",
    )?;
    for (owner, selection) in &live.runtime.selections {
        if !capture.binding.selected.iter().any(|s| s.owner == *owner) {
            refs::require(
                selections
                    .get(owner)
                    .is_some_and(|s| same_selection(s, selection)),
                "Save overwrote unselected owner metadata",
            )?;
        }
    }
    Ok((history, selections))
}

/// Materialized frozen K, prepared before sealing the actual accepted tail.
/// The one cold budget is moved into final construction; no phase borrows a
/// fresh allowance for work already performed here.
struct PreparedSelection {
    witness: refs::FrozenSaveWitness,
    baseline_updates: BTreeMap<AssetId, refs::ObjectRef>,
    budget: refs::Budget,
    objects: refs::ObjectBatch,
    image_refs: Vec<(refs::ImageId, refs::ObjectRef)>,
    records: Vec<db::AssetRevision>,
    selected: Vec<refs::SelectionChange>,
    physical: ProjectResourceState,
    physical_selections: BTreeMap<AssetId, refs::SavedOwner>,
}
impl ReferenceSaveFlight {
    async fn prepare_selected<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<PreparedSelection, ProjectCommandError> {
        let capture = &self.capture;
        let binding = &capture.binding;
        let project = binding.project;
        capture.live.runtime.fence.check(project)?;
        let mut b = refs::Budget::cold();
        let mut objects = capture.live.runtime.objects.clone();
        let header: refs::StateRoot = refs::read_mixed(
            storage,
            &objects,
            &binding.source.state,
            project,
            refs::Role::StateRoot,
            &mut b,
        )
        .await?;
        refs::require(header.cursor == binding.expected, "frozen header cursor")?;
        let mut author_paths = Vec::new();
        let mut saved_paths = Vec::new();
        let mut image_paths = BTreeMap::new();
        for (owner, author) in &capture.live.runtime.owners {
            author_paths.push(capture.live.runtime.author.membership(
                &owner.to_string(),
                project,
                &mut objects,
                &mut b,
            )?);
            saved_paths.push(capture.live.runtime.saved.membership(
                &owner.to_string(),
                project,
                &mut objects,
                &mut b,
            )?);
            let saved = capture
                .live
                .runtime
                .selections
                .get(owner)
                .ok_or_else(|| refs::invalid("frozen Saved owner"))?;
            for image in [author.image, saved.image] {
                let key = image.to_string();
                if !image_paths.contains_key(&key) {
                    image_paths.insert(
                        key.clone(),
                        capture.live.runtime.images.membership(
                            &key,
                            project,
                            &mut objects,
                            &mut b,
                        )?,
                    );
                }
            }
        }
        let witness = refs::FrozenSaveWitness {
            source: binding.source.state.clone(),
            header,
            author: author_paths,
            saved: saved_paths,
            images: image_paths.into_values().collect(),
        };

        let mut image_refs = Vec::new();
        let mut baseline_updates = BTreeMap::new();
        let mut records = Vec::new();
        let mut selected = Vec::new();
        let mut physical = capture.physical.clone();
        let mut physical_selections = capture.live.runtime.physical.clone();
        for selection in &binding.selected {
            let descriptor = selection
                .domain
                .persistence_descriptor()
                .ok_or_else(|| refs::invalid("selected domain profile missing"))?;
            let bound = selection.body.size_upper_bound() as u64;
            refs::require(
                bound <= descriptor.max_body_bytes,
                "selected body before allocation",
            )?;
            b.stage(
                bound
                    .checked_mul(3)
                    .ok_or_else(|| refs::budget("selected body staging"))?,
            )?;
            // Reserve each domain pass before materialization/validation can
            // encode or traverse. The adapter's proven upper bound is escrow;
            // no second fresh allowance is borrowed after those passes run.
            b.work(
                bound
                    .checked_mul(4)
                    .ok_or_else(|| refs::budget("selected domain passes"))?,
            )?;
            let bytes = selection
                .body
                .materialize(descriptor.max_body_bytes as usize)?;
            selection.domain.validate_document(bytes)?;
            let canonical = selection
                .domain
                .canonical_image_bytes(selection.owner, bytes)?;
            refs::require(
                canonical.len() as u64 <= descriptor.max_body_bytes,
                "selected canonical byte budget",
            )?;
            let raw = objects.raw(project, Arc::from(bytes), &mut b)?;
            baseline_updates.insert(selection.owner, raw.clone());
            let old_image = capture
                .live
                .runtime
                .images
                .get(&selection.author.image.to_string(), &mut b)?
                .ok_or_else(|| refs::invalid("frozen selected image missing"))?;
            let mut image: refs::Image = refs::read_mixed(
                storage,
                &objects,
                old_image,
                project,
                refs::Role::Image,
                &mut b,
            )
            .await?;
            refs::require(
                image.id == selection.author.image
                    && image.owner == selection.owner
                    && image.author_revision == selection.author.revision,
                "selected exact frozen image witness",
            )?;
            refs::descriptor_matches(&refs::descriptor(selection.domain.as_ref())?, &image.codec)?;
            image.representation = refs::Representation::Full {
                body: raw.clone(),
                semantic_digest: db::BlobId::for_bytes(&canonical),
            };
            let image_ref = objects.put(project, refs::Role::Image, &image, &mut b)?;
            objects.ledger_image(&image_ref, &image);
            image_refs.push((image.id, image_ref));
            let message = match &binding.request.command {
                ProjectCommand::CommitWorkingCopy { message, .. } => message.clone(),
                _ => binding.request.label.clone(),
            };
            let record = db::AssetRevision {
                id: selection.revision,
                asset_id: selection.owner,
                parent: Some(selection.before.revision),
                author: binding.request.principal.principal(),
                created_at: binding.at,
                message,
                blobs: vec![db::BlobReference {
                    role: "content".into(),
                    blob: raw.digest,
                    len: raw.length,
                }],
            };
            refs::require(
                !physical.catalog.revisions.contains_key(&record.id),
                "immutable saved revision already bound",
            )?;
            physical.catalog.revisions.insert(record.id, record.clone());
            records.push(record);
            let after = refs::SavedOwner {
                owner: selection.owner,
                image: selection.author.image,
                author_revision: selection.author.revision,
                revision: selection.revision,
                updated_at: binding.at,
            };
            selected.push(refs::SelectionChange {
                owner: selection.owner,
                before: selection.before.clone(),
                after: after.clone(),
            });
            physical_selections.insert(selection.owner, after);
            let asset = physical
                .catalog
                .assets
                .get_mut(&selection.owner)
                .ok_or_else(|| refs::invalid("physical selected asset missing"))?;
            asset.current_revision = Some(selection.revision);
            asset.updated_at = binding.at;
            physical.working_copies.insert(
                selection.owner,
                crate::ProjectWorkingCopy {
                    domain: selection.domain.domain().to_string(),
                    revision: selection.author.revision,
                    bytes: selection.body.clone(),
                    dirty: false,
                },
            );
        }
        Ok(PreparedSelection {
            witness,
            baseline_updates,
            budget: b,
            objects,
            image_refs,
            records,
            selected,
            physical,
            physical_selections,
        })
    }
    async fn build<S: AsyncStorage>(
        &self,
        storage: &S,
        live: LiveSnapshot,
        tail: &[AcceptedSaveTail],
        prepared: PreparedSelection,
    ) -> Result<(Arc<refs::PreparedPublication>, Arc<SaveCandidate>), ProjectCommandError> {
        use db::ReversibleOperation;
        let capture = &self.capture;
        let binding = &capture.binding;
        let project = binding.project;
        live.runtime.fence.check(project)?;
        refs::require(
            live.runtime.head.bytes.as_ref() == capture.live.runtime.head.bytes.as_ref(),
            "Save lane physical source changed",
        )?;
        let PreparedSelection {
            witness,
            baseline_updates,
            budget: mut b,
            objects: selected_objects,
            image_refs,
            records,
            selected,
            mut physical,
            physical_selections,
        } = prepared;
        refs::require(
            live.runtime.results.len() < 4096,
            "settled result details need compaction/backpressure",
        )?;
        let mut objects = live.runtime.objects.clone();
        let prefix_objects: BTreeSet<_> = objects.refs.keys().cloned().collect();
        objects.merge(selected_objects);
        let mut images = live.runtime.images.clone();
        for (id, reference) in image_refs {
            images = images.put(id.to_string(), reference, &mut b)?;
        }
        let published_time = binding.at.max(live.catalog_time);
        physical.catalog.updated_at = published_time;
        // Unselected physical slots and metadata are copied from the actual
        // previous publication, never from a whole logical Saved-root switch.
        for (owner, old) in &live.runtime.physical {
            if !selected.iter().any(|edge| edge.owner == *owner) {
                refs::require(
                    physical_selections
                        .get(owner)
                        .is_some_and(|now| same_selection(old, now)),
                    "unselected physical Saved metadata changed",
                )?;
            }
        }
        let revision = self
            .capture
            .live
            .runtime
            .head
            .head
            .root_view
            .published_commit
            .clone();
        let predecessor: refs::PublishedCommit = refs::read_mixed(
            storage,
            &objects,
            &revision,
            project,
            refs::Role::PublishedCommit,
            &mut b,
        )
        .await?;
        let next_revision = ProjectRevision::new(
            predecessor
                .publication_generation
                .checked_add(1)
                .ok_or_else(|| refs::budget("publication revision"))?,
        );
        physical
            .validate()
            .map_err(|e| refs::invalid(e.to_string()))?;
        let catalog = objects.put(project, refs::Role::Catalog, &physical.catalog, &mut b)?;
        let settings = live.runtime.settings.clone();
        let mut physical_index = refs::Index::default();
        for (owner, selection) in &physical_selections {
            let r = objects.put(project, refs::Role::SavedOwner, selection, &mut b)?;
            physical_index = physical_index.put(owner.to_string(), r, &mut b)?;
        }
        let published = refs::PublishedCommit {
            parent: Some(live.runtime.head.head.root_view.published_commit.clone()),
            publication_generation: next_revision.value(),
            catalog: catalog.clone(),
            settings: settings.clone(),
            owners: physical_index.project(project, &mut objects, &mut b)?,
            principal: binding.request.principal.clone(),
            at: published_time,
        };
        let published_ref =
            objects.put(project, refs::Role::PublishedCommit, &published, &mut b)?;
        let original = objects.put(
            project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Save {
                value: &binding.request,
                expected: binding.expected,
                history: binding.policy.into(),
            },
            &mut b,
        )?;
        let checkpoint_change = if binding.policy == crate::ProjectSessionSaveHistory::Checkpoint {
            let effect = refs::Effect::SavedSelection {
                owners: selected.clone(),
                frozen_owners: capture.live.runtime.owners.values().cloned().collect(),
                frozen_saved: capture.live.runtime.selections.values().cloned().collect(),
                witness,
            };
            let effect_ref = objects.put(project, refs::Role::Effect, &effect, &mut b)?;
            let forward = selected
                .iter()
                .flat_map(|edge| {
                    [
                        ProjectChange::AssetRevisionChanged {
                            asset: edge.owner,
                            before: Some(edge.before.revision),
                            after: Some(edge.after.revision),
                        },
                        ProjectChange::WorkingCopyChanged {
                            asset: edge.owner,
                            dirty: false,
                        },
                    ]
                })
                .collect();
            let reverse = selected
                .iter()
                .rev()
                .flat_map(|edge| {
                    [
                        ProjectChange::AssetRevisionChanged {
                            asset: edge.owner,
                            before: Some(edge.after.revision),
                            after: Some(edge.before.revision),
                        },
                        ProjectChange::WorkingCopyChanged {
                            asset: edge.owner,
                            dirty: edge.after.image != edge.before.image,
                        },
                    ]
                })
                .collect();
            let producer = crate::entry_origin::EntryProducer::from_validated_request(
                project,
                &binding.request,
                crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
                Some(binding.expected.into()),
            );
            let change = ProjectChangeSet::from_reference_selection(
                binding
                    .checkpoint_id
                    .ok_or_else(|| refs::invalid("genuine Save checkpoint ID missing"))?,
                &binding.request.label,
                selected.iter().map(|edge| edge.owner).collect(),
                forward,
                reverse,
                binding.requirements.clone(),
            )
            .with_fresh_entry_producer(producer)?;
            let wire = refs::Entry {
                logical_id: change.id,
                label: change.label.clone(),
                origin: refs::Origin::Single {
                    request: original.clone(),
                },
                effect: effect_ref,
                forward_requirements: binding.requirements.clone(),
                reverse_requirements: binding.requirements.clone(),
                charge: change.estimated_bytes() as u64,
            };
            let reference = objects.put(project, refs::Role::HistoryEntry, &wire, &mut b)?;
            objects.ledger_entry(&reference, &wire, &effect);
            Some(change.with_reference_entry(refs::StoredEntry {
                reference,
                effect,
                request: original.clone(),
            }))
        } else {
            None
        };
        let (history, selections) =
            replay_history(capture, &live, tail, checkpoint_change.as_ref(), &selected)?;
        let mut saved = live.runtime.saved.clone();
        for (owner, selection) in &selections {
            let r = objects.put(project, refs::Role::SavedOwner, selection, &mut b)?;
            saved = saved.put(owner.to_string(), r, &mut b)?;
        }
        let history_ref = live.runtime.projection.project(
            &history,
            project,
            published_ref.clone(),
            &mut objects,
            &mut b,
        )?;
        let mut history_baseline = live.runtime.history_baseline.clone();
        history_baseline.extend(baseline_updates);
        let history_ledger = live.runtime.history_ledger.transition(
            project,
            objects.ledger_plan(&mut b)?,
            history_ref.clone(),
            &history_baseline.values().cloned().collect::<Vec<_>>(),
            &mut b,
        )?;
        let changes = actual_selection_changes(&live, &selections)?;
        let actual_diff = objects.put(project, refs::Role::Diff, &changes, &mut b)?;
        let sequence = live
            .runtime
            .sequence
            .checked_add(1)
            .ok_or_else(|| refs::budget("Save WAL sequence"))?;
        let terminal = refs::TerminalResult {
            wal_sequence: sequence,
            snapshot_owners: Vec::new(),
            snapshot_saved: Vec::new(),
            snapshot_catalog: catalog.clone(),
            snapshot_settings: settings.clone(),
            request: original.clone(),
            command_id: binding.request.command_id,
            binding: binding.digest,
            outcome: refs::TerminalOutcome::Publication {
                status: ProjectCommandStatus::Applied,
                saved_through: binding.expected,
            },
            published_revision: next_revision,
            from: live.cursor,
            to: live.cursor,
            history_summary: history_state(&history),
            actual_diff: actual_diff.clone(),
            changed_images: Vec::new(),
        };
        let terminal_ref = objects.put(project, refs::Role::TerminalResult, &terminal, &mut b)?;
        let result_ledger = refs::admit_result_details(
            &live.runtime.result_ledger,
            project,
            &[terminal.request.clone(), actual_diff, terminal_ref.clone()],
            &mut b,
        )?;
        let results = live.runtime.results.put(
            binding.request.command_id.to_string(),
            terminal_ref.clone(),
            &mut b,
        )?;
        let root = refs::StateRoot {
            expired_result_snapshots_through: sequence,
            author: live.runtime.author.project(project, &mut objects, &mut b)?,
            saved: saved.project(project, &mut objects, &mut b)?,
            images: images.project(project, &mut objects, &mut b)?,
            results: results.project(project, &mut objects, &mut b)?,
            history: history_ref,
            catalog: catalog.clone(),
            settings: settings.clone(),
            cursor: live.cursor,
            saved_through: binding.expected,
        };
        let state = objects.put(project, refs::Role::StateRoot, &root, &mut b)?;
        let save = refs::SaveCompletion {
            original,
            frozen_state: binding.source.state.clone(),
            frozen_binding: binding.frozen_digest,
            frozen_cursor: binding.expected,
            frozen_sequence: capture.live.runtime.sequence,
            frozen_previous: capture
                .live
                .runtime
                .tip
                .as_ref()
                .map(|r| r.digest)
                .or(capture.live.runtime.head.head.root_view.covered_frame_id),
            through_state: live.runtime.state.clone(),
            history: binding.policy.into(),
            selected: selected.clone(),
            records: records.clone(),
            checkpoint_entry: checkpoint_change
                .as_ref()
                .and_then(|c| c.reference_entry())
                .map(|e| e.reference.clone()),
            tail: tail.iter().map(|t| t.frame.clone()).collect(),
            published_commit: published_ref.clone(),
        };
        let frame = refs::WalFrame {
            save: Some(save),
            source: live.runtime.state.clone(),
            entry: checkpoint_change
                .as_ref()
                .and_then(|c| c.reference_entry())
                .map(|e| e.reference.clone()),
            new_objects: objects
                .refs
                .iter()
                .filter(|(key, _)| !prefix_objects.contains(key))
                .map(|(_, value)| value.clone())
                .collect(),
            epoch: live.cursor.session,
            sequence,
            previous: live.runtime.tip.as_ref().map(|r| r.digest).or(live
                .runtime
                .head
                .head
                .root_view
                .covered_frame_id),
            command_id: binding.request.command_id,
            binding: binding.digest,
            kind: refs::WalKind::Save,
            from: live.cursor,
            to: live.cursor,
            state: state.clone(),
            terminal: terminal_ref,
        };
        let frame = objects.put(project, refs::Role::WalFrame, &frame, &mut b)?;
        let checkpoint = objects.put(
            project,
            refs::Role::Checkpoint,
            &refs::Checkpoint {
                save_proof: Some(frame.clone()),
                source_state_digest: state.digest,
                reanchored: Vec::new(),
                state: state.clone(),
                epoch: live.cursor.session,
                covered_sequence: sequence,
                covered_frame_id: Some(frame.digest),
            },
            &mut b,
        )?;
        let mut head = live.runtime.head.head.clone();
        head.root_view.published_commit = published_ref;
        head.root_view.checkpoint = checkpoint;
        head.root_view.covered_sequence = sequence;
        head.root_view.covered_frame_id = Some(frame.digest);
        head.root_view.last_sequence = sequence;
        head.root_view.wal_tip = None;
        let next_epoch = live
            .epoch
            .checked_add(1)
            .ok_or_else(|| refs::budget("Save completion epoch"))?;
        let plan = Arc::new(refs::PreparedPublication::prepare(
            project,
            Some(live.runtime.head.bytes.to_vec()),
            head,
            binding.request.command_id,
            vec![state.clone()],
            objects,
            &mut b,
        )?);
        let candidate = Arc::new(SaveCandidate {
            images,
            saved,
            results,
            result_ledger,
            history_ledger,
            history_baseline,
            selections,
            physical_selections,
            history,
            catalog,
            settings,
            state,
            sequence,
            next_revision,
            physical,
            records,
            current_time: published_time,
            changes,
            live,
            expired: sequence,
            next_epoch,
        });
        Ok((plan, candidate))
    }
}

impl Drop for FrozenReferenceSave {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if let Ok(mut lane) = self.lane.lock() {
            if let Ok(mut data) = self.flight.data.lock() {
                if !data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)) {
                    return;
                }
                match data.phase {
                    ReferenceSavePhase::Preparing | ReferenceSavePhase::Sealed => {
                        data.phase = ReferenceSavePhase::Complete;
                        if lane
                            .save
                            .as_ref()
                            .is_some_and(|f| Arc::ptr_eq(f, &self.flight))
                        {
                            lane.save = None;
                        }
                    }
                    ReferenceSavePhase::Writing => {
                        data.phase = ReferenceSavePhase::Unknown;
                    }
                    _ => {}
                }
            }
        }
        refs::notify_lane(&self.lane);
    }
}
impl FrozenReferenceSave {
    pub(super) async fn publish<S: AsyncStorage>(mut self, storage: &S) -> CompletedReferenceSave {
        let was_uncertain = self.flight.uncertain();
        let result = self.publish_checked(storage).await;
        if let Err(mut error) = result {
            if was_uncertain && error.code != ProjectErrorCode::RecoveryRequired {
                error = ProjectCommandError::new(
                    ProjectErrorCode::RecoveryRequired,
                    format!(
                        "original Save remains Unknown; reconciliation did not prove an outcome: {error}"
                    ),
                );
            }
            if let Ok(mut data) = self.flight.data.lock() {
                if !data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)) {
                    self.finished = true;
                    return CompletedReferenceSave {
                        flight: self.flight.clone(),
                        lane: self.lane.clone(),
                    };
                }
                data.phase = if error.code == ProjectErrorCode::RecoveryRequired {
                    ReferenceSavePhase::Unknown
                } else {
                    ReferenceSavePhase::KnownFailed
                };
                data.outcome = Some(Err(error));
            }
        }
        self.finished = true;
        CompletedReferenceSave {
            flight: self.flight.clone(),
            lane: self.lane.clone(),
        }
    }
    async fn publish_checked<S: AsyncStorage>(
        &self,
        storage: &S,
    ) -> Result<(), ProjectCommandError> {
        let existing = {
            let lane = self
                .lane
                .lock()
                .map_err(|_| refs::invalid("Save lane poisoned"))?;
            refs::require(
                lane.save
                    .as_ref()
                    .is_some_and(|f| Arc::ptr_eq(f, &self.flight)),
                "original Save lane changed",
            )?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            refs::require(
                data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)),
                "Save publisher owner changed",
            )?;
            if data.phase == ReferenceSavePhase::Confirmed {
                return Ok(());
            }
            if data.phase == ReferenceSavePhase::Writing {
                return Err(refs::invalid("Save already publishing"));
            }
            data.plan.clone()
        };
        let plan = if let Some(plan) = existing {
            plan
        } else {
            // No lane/data mutex is held across reads or materialization.
            // The unique publisher owns the worker, while accepted commands
            // keep advancing data.live/tail under the original source proof.
            let prepared = self.flight.prepare_selected(storage).await?;
            let (live, tail) = {
                let lane = self
                    .lane
                    .lock()
                    .map_err(|_| refs::invalid("Save lane poisoned"))?;
                refs::require(
                    lane.save
                        .as_ref()
                        .is_some_and(|f| Arc::ptr_eq(f, &self.flight)),
                    "original Save lane changed before seal",
                )?;
                let mut data = self
                    .flight
                    .data
                    .lock()
                    .map_err(|_| refs::invalid("Save flight poisoned"))?;
                refs::require(
                    data.phase == ReferenceSavePhase::Preparing
                        && data.publisher.ptr_eq(&Arc::downgrade(&self.publisher)),
                    "Save preparation owner/phase changed",
                )?;
                data.phase = ReferenceSavePhase::Sealed;
                (data.live.clone(), data.tail.clone())
            };
            let (plan, candidate) = self.flight.build(storage, live, &tail, prepared).await?;
            let mut data = self
                .flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?;
            data.plan = Some(plan.clone());
            data.candidate = Some(candidate);
            plan
        };
        {
            self.flight
                .data
                .lock()
                .map_err(|_| refs::invalid("Save flight poisoned"))?
                .phase = ReferenceSavePhase::Writing;
        }
        let fence = &self.flight.capture.live.runtime.fence;
        let mut budget = refs::Budget::cold();
        let confirmed = match plan.reconcile(storage, fence, &mut budget).await? {
            Some(head) => head,
            None => plan.persist(storage, fence, &mut budget).await?,
        };
        let mut data = self
            .flight
            .data
            .lock()
            .map_err(|_| refs::invalid("Save flight poisoned"))?;
        data.phase = ReferenceSavePhase::Confirmed;
        data.outcome = Some(Ok(confirmed));
        Ok(())
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn start_reference_save(
        &mut self,
        binding: Arc<SaveBinding>,
    ) -> Result<FrozenReferenceSave, ProjectCommandError> {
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
        refs::require(!guard.occupied(), "another publication owns the lane")?;
        refs::require(
            reference.live_source() == binding.live_source
                && reference.projection_source() == binding.source
                && self.state_epoch == binding.epoch
                && self.review_allocation_epoch == binding.allocation
                && self.entrypoint_policy_generation == binding.policy_generation
                && self.edit_cursor() == binding.expected
                && self.history.shares_root_with(&binding.history),
            "reviewed Save original source changed",
        )?;
        refs::require(
            !binding.selected.is_empty(),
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
    pub(super) fn complete_reference_save(
        &mut self,
        completed: CompletedReferenceSave,
    ) -> crate::ProjectSessionSaveResult {
        let binding = completed.flight.capture.binding.clone();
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
                            lane.save = None;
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
                    && self.state.tombstones.is_empty()
                    && self.state.catalog.retired_assets.is_empty(),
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
                self.state.catalog.updated_at == candidate.live.catalog_time,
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
        for (owner, selection) in &candidate.selections {
            if candidate
                .live
                .runtime
                .selections
                .get(owner)
                .is_some_and(|old| same_selection(old, selection))
            {
                continue;
            }
            let asset = self
                .state
                .catalog
                .assets
                .get_mut(owner)
                .expect("checked selected asset");
            asset.current_revision = Some(selection.revision);
            asset.updated_at = selection.updated_at;
            let image = candidate
                .live
                .runtime
                .owners
                .get(owner)
                .expect("checked semantic owner");
            self.state
                .working_copies
                .get_mut(owner)
                .expect("checked actual author")
                .dirty = image.image != selection.image;
        }
        self.state.catalog.updated_at = candidate.current_time;
        self.history = candidate.history.clone();
        self.revision = candidate.next_revision;
        self.state_epoch = candidate.next_epoch;
        self.published_state = Some(candidate.physical.clone());
        self.saved_through_seq = binding.expected.seq;
        self.recovery_synced_seq = candidate.live.cursor.seq;
        let runtime = self
            .reference
            .as_mut()
            .expect("checked reference authority");
        runtime.images = candidate.images.clone();
        runtime.saved = candidate.saved.clone();
        runtime.results = candidate.results.clone();
        runtime.result_ledger = candidate.result_ledger.clone();
        runtime.wal_ledger = refs::QuotaSet::default();
        runtime.pending_reservations = refs::PendingReservations::default();
        runtime.maintenance_requested = false;
        runtime.history_ledger = candidate.history_ledger.clone();
        runtime.history_baseline = candidate.history_baseline.clone();
        runtime.selections = candidate.selections.clone();
        runtime.physical_selections = candidate.physical_selections.clone();
        runtime.catalog = candidate.catalog.clone();
        runtime.settings = candidate.settings.clone();
        runtime.state_root = candidate.state.clone();
        runtime.sequence = candidate.sequence;
        runtime.saved_through = binding.expected;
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
            saved_through: binding.expected,
        };
        if let Ok(mut lane) = completed.lane.lock() {
            if lane
                .save
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &completed.flight))
            {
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
                        command: result.command.clone(),
                        saved_through: result.saved_through,
                    },
                ),
            );
        }
        super::session_save::record_save_alias(
            self.state.catalog.project_id,
            completed.flight.capture.live.revision,
            self.revision,
            binding.expected,
        );
        result
    }
    fn reference_save_failure(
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

pub(super) struct SaveAcceptance<'a> {
    data: std::sync::MutexGuard<'a, SaveFlightData>,
    after: LiveSnapshot,
    tail: AcceptedSaveTail,
}
impl ReferenceSaveFlight {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn before_accept<'a, S: AsyncStorage, G: IdGenerator + Clone>(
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
                && data.live.runtime.projection_source == runtime.projection_source()
                && data.live.cursor == session.edit_cursor()
                && data.live.history.shares_root_with(&session.history),
            "accepted Save tail current source is discontinuous",
        )?;
        data.tail
            .try_reserve(1)
            .map_err(|_| refs::budget("accepted Save tail allocation"))?;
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
            result_ledger: event.result_ledger.clone(),
            history_ledger: event.history_ledger.clone(),
            history_baseline: runtime.history_baseline.clone(),
            owners: event.owners.clone(),
            selections: event.selections.clone(),
            physical: runtime.physical_selections.clone(),
            catalog: runtime.catalog.clone(),
            settings: runtime.settings.clone(),
            sequence: event.sequence,
            tip: Some(event.frame.clone()),
            state: event.state_root.clone(),
            live_source: runtime.live_source().next_event(event.sequence)?,
            projection_source: refs::ProjectionSource {
                state: event.state_root.clone(),
                previous_frame: Some(event.frame.digest),
            },
            objects: refs::ObjectBatch::default(),
            projection: runtime.source_history.clone(),
            expired: runtime.expired_result_snapshots_through,
        };
        let next = LiveSnapshot {
            runtime: metadata,
            copies: after.working_copies.clone(),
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
            before: runtime.state_root.clone(),
            after: event.state_root.clone(),
            live_before: runtime.live_source(),
            live_after: next.runtime.live_source.clone(),
            frame: event.frame.clone(),
            sequence: event.sequence,
            from: result.from,
            to: result.to,
            before_history: session.history.clone(),
            after_history: history.clone(),
        };
        // All allocations/proofs happen before the actual author acceptance.
        // The caller holds the SINGLE lane plus this flight guard until commit.
        data.live.runtime.objects.merge(event.objects.clone());
        Ok(SaveAcceptance {
            data,
            after: next,
            tail,
        })
    }
}
impl SaveAcceptance<'_> {
    pub(super) fn commit(mut self) {
        self.after.runtime.objects = std::mem::take(&mut self.data.live.runtime.objects);
        self.data.live = self.after;
        self.data.tail.push(self.tail);
    }
}
impl ReferenceSaveFlight {
    pub(super) fn original_binding(&self) -> Arc<SaveBinding> {
        self.capture.binding.clone()
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn resume_reference_save(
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
            refs::require(
                matches!(
                    data.phase,
                    ReferenceSavePhase::Unknown | ReferenceSavePhase::Confirmed
                ),
                "original Save is not awaiting reconciliation/installation",
            )?;
            refs::require(
                data.publisher.upgrade().is_none(),
                "original publisher is still active",
            )?;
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
