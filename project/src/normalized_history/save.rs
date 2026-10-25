//! Memory-only publication proof and scoped interpretation. No Head/CAS claims.
use super::*;
use db::{AssetRevision, BlobReference};

#[derive(Clone)]
pub(super) struct SaveBinding {
    request: ProjectCommandRequest,
    expected: ProjectEditCursor,
    policy: ProjectSessionSaveHistory,
    source: Coordinates,
    policies: PolicySet,
    pub(super) at: DateTime<Utc>,
}
impl SaveBinding {
    pub(super) fn command_id(&self) -> crate::ProjectCommandId {
        self.request.command_id
    }
    pub(super) fn capture(
        t: &Target,
        request: ProjectCommandRequest,
        policy: ProjectSessionSaveHistory,
        at: DateTime<Utc>,
    ) -> Result<Arc<Self>> {
        let b = Arc::new(Self {
            request,
            expected: t.coordinates.cursor,
            policy,
            source: t.coordinates,
            policies: t.author.catalog.policies.clone(),
            at,
        });
        require(
            b.request.expected_revision == t.coordinates.revision
                && !b.request.dry_run
                && b.request.merge_key.is_none()
                && b.request.label.len() <= 1024,
            "original save binding",
        )?;
        Ok(b)
    }
    pub(super) fn check_completion_source(&self, t: &Target) -> Result<()> {
        require(
            self.policies == t.author.catalog.policies
                && self.source.generation == t.coordinates.generation
                && self.expected.session == t.coordinates.cursor.session,
            "save authority source",
        )
    }
}
pub(super) struct Frozen {
    pub(super) source: Snapshot,
    pub(super) binding: Arc<SaveBinding>,
    pub(super) selected: Vec<(AssetId, Endpoint, Selection)>,
}
pub(super) struct Candidate {
    pub generation: u64,
    pub records: Vec<AssetRevision>,
    pub selected: Vec<(AssetId, AssetRevisionId, DateTime<Utc>)>,
    pub manifest: Option<BlobId>,
}
struct Facts {
    selected: Vec<SelectionEdge>,
    records: Vec<AssetRevision>,
    physical: Arc<Physical>,
    completion: Snapshot,
}
impl Target {
    pub(super) fn select(&mut self, owner: AssetId, selection: Selection) -> Result<()> {
        let record = self
            .author
            .catalog
            .revisions
            .get(&selection.revision)
            .ok_or_else(|| error("selection record missing"))?;
        require(
            record.asset_id == owner && selection.image.0.owner == owner,
            "selection owner",
        )?;
        let old = self.author.catalog.assets[&owner].current_revision;
        let asset = self.author.catalog.assets.get_mut(&owner).unwrap();
        asset.current_revision = Some(selection.revision);
        asset.updated_at = selection.asset_updated_at;
        let mut slot = self.slot(owner)?.clone();
        slot.selection = selection;
        self.put(owner, slot);
        if old != self.author.catalog.assets[&owner].current_revision {
            self.changes.push(ProjectChange::AssetRevisionChanged {
                asset: owner,
                before: old,
                after: self.author.catalog.assets[&owner].current_revision,
            });
        }
        self.dirty_change(owner);
        Ok(())
    }
}
pub(super) fn freeze(
    t: &Target,
    h: &OperationHistory<Entry>,
    binding: Arc<SaveBinding>,
) -> Result<Frozen> {
    t.validate()?;
    binding.check_completion_source(t)?;
    require(
        binding.source == t.coordinates && binding.expected == t.coordinates.cursor,
        "save freeze source",
    )?;
    let mut selected = match &binding.request.command {
        ProjectCommand::CommitWorkingCopy { asset, .. } => vec![*asset],
        ProjectCommand::SaveAll => t.owners.to_vec(),
        _ => return Err(error("unsupported Save scope")),
    };
    selected.sort();
    selected.dedup();
    require(selected.len() <= 2, "save K budget")?;
    let mut out = vec![];
    for owner in selected {
        authorize(t, &binding.request, owner, "project.domain.commit")?;
        let slot = t.slot(owner)?;
        require(
            !slot.image.same(&slot.selection.image),
            "save requires dirty selected owner",
        )?;
        out.push((owner, slot.image.clone(), slot.selection.clone()));
    }
    Ok(Frozen {
        source: Snapshot {
            target: t.clone(),
            history: h.clone(),
        },
        binding,
        selected: out,
    })
}
fn validate_tail(
    frozen: &Frozen,
    current: &Target,
    h: &OperationHistory<Entry>,
    tail: &[Accepted],
) -> Result<()> {
    require(tail.len() <= 10_000, "tail work budget")?;
    let mut expected = &frozen.source;
    for item in tail {
        require(
            item.source.matches(&expected.target, &expected.history),
            "noncontiguous accepted tail source",
        )?;
        let Original::Edit(binding) = &item.original else {
            return Err(error("non-edit tail"));
        };
        binding.check(&item.source.target)?;
        require(
            binding.request.command.command_id == item.command_id,
            "accepted original command ID",
        )?;
        require(
            item.after.target.coordinates.cursor.session
                == expected.target.coordinates.cursor.session
                && item.after.target.coordinates.cursor.seq
                    == expected
                        .target
                        .coordinates
                        .cursor
                        .seq
                        .checked_add(1)
                        .ok_or_else(|| error("tail seq overflow"))?,
            "tail cursor edge",
        )?;
        // Do not trust caller-declared outcome/target: reproduce this ONE original
        // accepted move on scratch and bind the recorded endpoints/history target.
        let mut scratch = item.source.target.clone();
        scratch.changes.clear();
        let mut history = item.source.history.clone();
        match &item.step {
            Step::Execute(entry) => {
                require(
                    matches!(
                        binding.request.command.command,
                        ProjectCommand::ApplySemanticAction { .. }
                    ),
                    "tail execute command",
                )?;
                let p = history
                    .prepare_execute(&mut scratch, entry.clone())
                    .map_err(history_error)?;
                history.commit_prepared::<Target>(p);
            }
            Step::Undo(entry) => {
                require(
                    matches!(binding.request.command.command, ProjectCommand::Undo)
                        && history.next_undo().is_some_and(|e| e.same(entry)),
                    "tail Undo target",
                )?;
                history.prepare_undo(&mut scratch).map_err(history_error)?;
                history.commit_undo::<Target>();
            }
            Step::Redo(entry) => {
                require(
                    matches!(binding.request.command.command, ProjectCommand::Redo)
                        && history.next_redo().is_some_and(|e| e.same(entry)),
                    "tail Redo target",
                )?;
                history.prepare_redo(&mut scratch).map_err(history_error)?;
                history.commit_redo::<Target>();
            }
            Step::Save => return Err(error("publication in edit tail")),
        }
        for owner in current.owners.iter().copied() {
            require(
                scratch
                    .slot(owner)?
                    .image
                    .same(&item.after.target.slot(owner)?.image)
                    && scratch.slot(owner)?.selection.revision
                        == item.after.target.slot(owner)?.selection.revision,
                "tail endpoint evidence",
            )?;
        }
        require(
            item.after.target.coordinates.epoch
                == item
                    .source
                    .target
                    .coordinates
                    .epoch
                    .checked_add(1)
                    .ok_or_else(|| error("tail epoch"))?,
            "tail source epoch",
        )?;
        expected = &item.after;
    }
    require(
        expected.matches(current, h),
        "tail completion source differs from freeze/accepted chain",
    )
}
fn verify_memory_publication(
    frozen: &Frozen,
    current: &Target,
    h: &OperationHistory<Entry>,
    tail: &[Accepted],
    proposal: Candidate,
) -> Result<Facts> {
    validate_tail(frozen, current, h, tail)?;
    frozen.binding.check_completion_source(current)?;
    require(
        proposal.selected.len() == frozen.selected.len()
            && proposal.records.len() == frozen.selected.len(),
        "publication K budget",
    )?;
    require(
        proposal.generation
            == frozen
                .source
                .target
                .interpretation
                .physical
                .generation
                .checked_add(1)
                .ok_or_else(|| error("physical generation"))?
            && Arc::ptr_eq(
                &frozen.source.target.interpretation.physical,
                &current.interpretation.physical,
            ),
        "physical predecessor/coordinates",
    )?;
    // This slice has no project-manifest producer; cannot bless arbitrary hashes.
    require(
        proposal.manifest == current.author.catalog.project_manifest_hash,
        "manifest update unsupported",
    )?;
    let mut records = proposal.records;
    let mut ids = std::collections::BTreeSet::new();
    let mut selected = vec![];
    for ((owner, image, before), (actual, id, asset_time)) in
        frozen.selected.iter().zip(&proposal.selected)
    {
        require(
            actual == owner && *asset_time == before.asset_updated_at && ids.insert(*id),
            "owner/order/duplicate publication",
        )?;
        authorize(
            current,
            &frozen.binding.request,
            *owner,
            "project.domain.commit",
        )?;
        let record = records
            .iter()
            .find(|r| r.id == *id)
            .ok_or_else(|| error("missing selected revision"))?;
        require(
            record.asset_id == *owner
                && record.parent == Some(before.revision)
                && record.author == frozen.binding.request.principal.principal()
                && record.message == frozen.binding.request.label
                && record.message.len() <= 1024
                && record.created_at == frozen.binding.at,
            "revision owner/parent/metadata",
        )?;
        let parent = current
            .author
            .catalog
            .revisions
            .get(&before.revision)
            .ok_or_else(|| error("revision parent absent"))?;
        require(parent.asset_id == *owner, "foreign revision parent")?;
        if let Some(old) = current.author.catalog.revisions.get(id) {
            require(old == record, "immutable revision overwrite")?;
        }
        // Explicit selected-K Save-proof projection, separately counted from replay.
        let bytes = image.0.body.materialize(24)?;
        require(
            record.blobs
                == vec![BlobReference {
                    role: "content".into(),
                    blob: BlobId::for_bytes(bytes),
                    len: bytes.len() as u64,
                }],
            "publication content/endpoint binding",
        )?;
        selected.push(SelectionEdge {
            owner: *owner,
            image: image.clone(),
            before: before.clone(),
            after: Selection {
                image: image.clone(),
                revision: *id,
                asset_updated_at: *asset_time,
            },
        });
    }
    require(
        records.iter().all(|r| ids.contains(&r.id))
            && records
                .iter()
                .map(|r| r.id)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == records.len(),
        "extra/duplicate revision records",
    )?;
    records.sort_by_key(|r| r.id);
    Ok(Facts {
        selected,
        records,
        physical: Arc::new(Physical {
            project: frozen.source.target.author.catalog.project_id,
            saved_through: frozen.binding.expected,
            generation: proposal.generation,
            manifest: proposal.manifest,
            catalog_time: frozen.binding.at,
        }),
        completion: Snapshot {
            target: current.clone(),
            history: h.clone(),
        },
    })
}
pub(super) fn complete(
    current: &Target,
    h: &OperationHistory<Entry>,
    frozen: &Frozen,
    tail: &[Accepted],
    proposal: Candidate,
    checkpoint_id: ChangeSetId,
) -> Result<Prepared> {
    let facts = verify_memory_publication(frozen, current, h, tail, proposal)?;
    let mut candidate = frozen.source.target.clone();
    candidate.changes.clear();
    let mut history = frozen.source.history.clone();
    for record in &facts.records {
        candidate
            .author
            .catalog
            .revisions
            .insert(record.id, record.clone());
    }
    if frozen.binding.policy == ProjectSessionSaveHistory::Checkpoint {
        let checkpoint = Entry(Arc::new(EntryData {
            id: checkpoint_id,
            label: frozen.binding.request.label.clone(),
            kind: Kind::Checkpoint {
                selected: facts.selected.clone(),
            },
        }));
        let p = history
            .prepare_execute(&mut candidate, checkpoint)
            .map_err(history_error)?;
        history.commit_prepared::<Target>(p);
    } else {
        for edge in &facts.selected {
            candidate.select(edge.owner, edge.after.clone())?;
        }
    }
    candidate.interpretation = Arc::new(Interpretation {
        owners: candidate.interpretation.owners.clone(),
        physical: facts.physical,
    });
    // Reinterpret the already accepted original tail, never issue its commands again.
    for accepted in tail {
        match &accepted.step {
            Step::Execute(entry) => {
                let p = history
                    .prepare_execute(&mut candidate, entry.clone())
                    .map_err(history_error)?;
                history.commit_prepared::<Target>(p);
            }
            Step::Undo(entry) => {
                if !history.next_undo().is_some_and(|e| e.same(entry)) {
                    require(
                        history
                            .next_undo()
                            .is_some_and(|e| matches!(e.0.kind, Kind::Checkpoint { .. })),
                        "crossing checkpoint missing",
                    )?;
                    history
                        .prepare_undo(&mut candidate)
                        .map_err(history_error)?;
                    history.commit_undo::<Target>();
                }
                require(
                    history.next_undo().is_some_and(|e| e.same(entry)),
                    "crossing original target",
                )?;
                history
                    .prepare_undo(&mut candidate)
                    .map_err(history_error)?;
                history.commit_undo::<Target>();
            }
            Step::Redo(entry) => {
                if history.next_redo().is_some_and(|e| e.same(entry)) {
                    history
                        .prepare_redo(&mut candidate)
                        .map_err(history_error)?;
                    history.commit_redo::<Target>();
                } else {
                    let p = history
                        .prepare_execute(&mut candidate, entry.clone())
                        .map_err(history_error)?;
                    history.commit_prepared::<Target>(p);
                }
            }
            Step::Save => return Err(error("unsupported tail")),
        }
    }
    // Contextual replay proves semantic endpoints first. Its temporary wrappers
    // are NOT a new author edit: keep every already accepted body/root/reducer,
    // including owners outside K, while retaining candidate selection/dirty.
    for owner in current.owners.iter().copied() {
        let accepted = current.slot(owner)?;
        let mut interpreted = candidate.slot(owner)?.clone();
        require(
            interpreted.image.same(&accepted.image),
            "completion author endpoint",
        )?;
        let old_copy = current
            .author
            .working_copies
            .get(&owner)
            .ok_or_else(|| error("accepted copy missing"))?;
        let copy = candidate
            .author
            .working_copies
            .get_mut(&owner)
            .ok_or_else(|| error("candidate copy missing"))?;
        require(
            copy.domain == old_copy.domain && copy.revision == old_copy.revision,
            "completion body metadata",
        )?;
        if !copy.bytes.ptr_eq(&old_copy.bytes)
            || interpreted.root != accepted.root
            || !Arc::ptr_eq(&interpreted.reducer, &accepted.reducer)
        {
            copy.bytes = old_copy.bytes.clone();
            interpreted.root = accepted.root;
            interpreted.reducer = accepted.reducer.clone();
            candidate.put(owner, interpreted);
        }
    }
    candidate.coordinates = current.coordinates;
    advance(&mut candidate, false, frozen.binding.at)?;
    candidate.author.catalog.updated_at = candidate
        .author
        .catalog
        .updated_at
        .max(current.author.catalog.updated_at);
    candidate.validate()?;
    // Generate coverage for the actual completion edge, not each historical tail edge.
    candidate.changes = actual_changes(current, &candidate)?;
    Ok(Prepared {
        source: facts.completion,
        candidate,
        history,
        original: Original::Save(frozen.binding.clone()),
        step: Step::Save,
    })
}
fn actual_changes(before: &Target, after: &Target) -> Result<Vec<ProjectChange>> {
    let mut changes = vec![];
    for owner in before.owners.iter().copied() {
        let a = &before.author.catalog.assets[&owner];
        let b = &after.author.catalog.assets[&owner];
        if a.current_revision != b.current_revision {
            changes.push(ProjectChange::AssetRevisionChanged {
                asset: owner,
                before: a.current_revision,
                after: b.current_revision,
            });
        }
        // Save completion retains actual already-accepted author image endpoints.
        require(
            before.slot(owner)?.image.same(&after.slot(owner)?.image),
            "completion changed accepted author endpoint",
        )?;
        if before.author.working_copies[&owner].dirty != after.author.working_copies[&owner].dirty {
            changes.push(ProjectChange::WorkingCopyChanged {
                asset: owner,
                dirty: after.author.working_copies[&owner].dirty,
            });
        }
    }
    require(
        before.author.catalog.dependencies == after.author.catalog.dependencies,
        "completion lost accepted literal pin",
    )?;
    Ok(changes)
}
