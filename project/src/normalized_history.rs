//! Unactivated Core resident-scalar replay kernel. No Session dispatch, codec or I/O.
//! Existing ProjectResourceState owns all author content; endpoint evidence is provenance,
//! not another value store or revision. Captured roots are snapshots of ONE history.
#![cfg(feature = "memory-first-authoring")]
#![allow(dead_code)]

mod owner_context_map;
mod save;
mod scalar;
#[cfg(test)]
mod tests;
use crate::{
    ProjectChange, ProjectCommand, ProjectCommandError, ProjectCommandRequest,
    ProjectDocumentBytes, ProjectDocumentRootId, ProjectEditCursor, ProjectErrorCode,
    ProjectResourceState, ProjectRevision, ProjectSessionEditRequest, ProjectSessionSaveHistory,
};
use cell_permission::PolicySet;
use chrono::{DateTime, Utc};
use db::{AssetId, AssetRevisionId, BlobId, ChangeSetId, OperationHistory, ReversibleOperation};
use owner_context_map::OwnerMap;
use scalar::Seed;
use std::sync::Arc;

type Result<T> = std::result::Result<T, ProjectCommandError>;
fn error(text: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, text)
}
fn require(ok: bool, text: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(error(text)) }
}
fn history_error<E: std::error::Error>(e: E) -> ProjectCommandError {
    error(&e.to_string())
}

#[derive(Clone)]
struct Endpoint(Arc<EndpointData>);
struct EndpointData {
    project: db::ProjectId,
    owner: AssetId,
    body: ProjectDocumentBytes,
    revision: u64,
    factory: Arc<scalar::Factory>,
}
impl Endpoint {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
#[derive(Clone)]
struct Selection {
    image: Endpoint,
    revision: AssetRevisionId,
    asset_updated_at: DateTime<Utc>,
}
#[derive(Clone)]
struct OwnerContext {
    image: Endpoint,
    root: ProjectDocumentRootId,
    reducer: Arc<dyn crate::ProjectDomainWorkingState>,
    selection: Selection,
}
#[derive(Clone)]
struct Physical {
    project: db::ProjectId,
    saved_through: ProjectEditCursor,
    generation: u64,
    manifest: Option<BlobId>,
    catalog_time: DateTime<Utc>,
}
#[derive(Clone)]
struct Interpretation {
    owners: OwnerMap,
    physical: Arc<Physical>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Coordinates {
    revision: ProjectRevision,
    cursor: ProjectEditCursor,
    epoch: u64,
    generation: u64,
}
#[derive(Clone)]
struct Target {
    author: ProjectResourceState,
    interpretation: Arc<Interpretation>,
    coordinates: Coordinates,
    owners: Arc<[AssetId]>,
    changes: Vec<ProjectChange>,
}
impl Target {
    fn bootstrap(
        author: ProjectResourceState,
        coordinates: Coordinates,
        seeds: &[Seed],
    ) -> Result<Self> {
        require(!seeds.is_empty() && seeds.len() <= 2, "resident scope")?;
        require(
            author.working_copies.len() == seeds.len()
                && author.catalog.assets.len() == seeds.len()
                && author.tombstones.is_empty(),
            "unsupported owner scope",
        )?;
        // Reject untrusted roots BEFORE any full source validator may encode a
        // clean body. Seed fields are sealed in the reviewed scalar module.
        for seed in seeds {
            let copy = author
                .working_copies
                .get(&seed.owner())
                .ok_or_else(|| error("missing resident copy"))?;
            require(
                copy.domain == scalar::SCHEMA && seed.matches_body(&copy.bytes),
                "untrusted factory/body binding",
            )?;
        }
        author.validate().map_err(history_error)?;
        let mut map = OwnerMap::default();
        let mut owners = Vec::new();
        for seed in seeds {
            require(map.get(seed.owner()).is_none(), "duplicate owner")?;
            let copy = author
                .working_copies
                .get(&seed.owner())
                .ok_or_else(|| error("missing resident copy"))?;
            let state = copy
                .bytes
                .working_state()
                .ok_or_else(|| error("untrusted byte bootstrap"))?;
            require(
                copy.domain == scalar::SCHEMA
                    && copy.bytes.root_identity() == seed.body().root_identity()
                    && Arc::ptr_eq(state, seed.body().working_state().unwrap()),
                "untrusted factory/body binding",
            )?;
            let record = &author.catalog.assets[&seed.owner()];
            let revision = record
                .current_revision
                .ok_or_else(|| error("unpublished baseline unsupported"))?;
            let saved = author
                .catalog
                .revisions
                .get(&revision)
                .ok_or_else(|| error("missing baseline revision"))?;
            require(
                saved.asset_id == seed.owner() && saved.id == revision && !copy.dirty,
                "baseline ownership/dirty",
            )?;
            let endpoint = Endpoint(Arc::new(EndpointData {
                project: author.catalog.project_id,
                owner: seed.owner(),
                body: seed.body().clone(),
                revision: copy.revision,
                factory: seed.factory().clone(),
            }));
            // Explicit resident bootstrap proof; bounded encode is NOT an ordinary replay.
            let bytes = copy.bytes.materialize(24)?;
            require(
                saved.blobs.len() == 1
                    && saved.blobs[0].role == "content"
                    && saved.blobs[0].blob == BlobId::for_bytes(bytes)
                    && saved.blobs[0].len == bytes.len() as u64,
                "baseline content proof",
            )?;
            map = map.put(
                seed.owner(),
                OwnerContext {
                    image: endpoint.clone(),
                    root: copy.bytes.root_identity(),
                    reducer: state.clone(),
                    selection: Selection {
                        image: endpoint,
                        revision,
                        asset_updated_at: record.updated_at,
                    },
                },
            );
            owners.push(seed.owner());
        }
        owners.sort();
        let physical = Arc::new(Physical {
            project: author.catalog.project_id,
            saved_through: coordinates.cursor,
            generation: 0,
            manifest: author.catalog.project_manifest_hash,
            catalog_time: author.catalog.updated_at,
        });
        Ok(Self {
            author,
            interpretation: Arc::new(Interpretation {
                owners: map,
                physical,
            }),
            coordinates,
            owners: owners.into(),
            changes: vec![],
        })
    }
    fn validate(&self) -> Result<()> {
        // Complete fixed resident scope, without ProjectDocumentBytes::eq or encoding.
        require(
            !self.owners.is_empty()
                && self.owners.len() <= 2
                && self.owners.windows(2).all(|p| p[0] < p[1])
                && self.author.tombstones.is_empty()
                && self
                    .author
                    .catalog
                    .assets
                    .keys()
                    .copied()
                    .eq(self.owners.iter().copied())
                && self
                    .author
                    .working_copies
                    .keys()
                    .copied()
                    .eq(self.owners.iter().copied()),
            "unsupported or changed resident owner scope",
        )?;

        require(
            self.interpretation.physical.project == self.author.catalog.project_id
                && self.interpretation.physical.saved_through.session
                    == self.coordinates.cursor.session
                && self.interpretation.physical.saved_through.seq <= self.coordinates.cursor.seq,
            "physical source/saved-through",
        )?;
        for owner in self.owners.iter().copied() {
            let slot = self.slot(owner)?;
            let copy = self
                .author
                .working_copies
                .get(&owner)
                .ok_or_else(|| error("copy absent"))?;
            require(
                slot.image.0.project == self.author.catalog.project_id
                    && slot.image.0.owner == owner
                    && copy.domain == scalar::SCHEMA
                    && copy.revision == slot.image.0.revision
                    && copy.bytes.root_identity() == slot.root
                    && copy
                        .bytes
                        .working_state()
                        .is_some_and(|s| Arc::ptr_eq(s, &slot.reducer)),
                "installed endpoint source",
            )?;
            let asset = self
                .author
                .catalog
                .assets
                .get(&owner)
                .ok_or_else(|| error("owner asset absent"))?;
            require(
                asset.current_revision == Some(slot.selection.revision)
                    && asset.updated_at == slot.selection.asset_updated_at
                    && copy.dirty == !slot.image.same(&slot.selection.image),
                "selection materialization",
            )?;
        }
        require(
            self.author.catalog.project_manifest_hash == self.interpretation.physical.manifest,
            "global manifest",
        )
    }
    fn slot(&self, owner: AssetId) -> Result<&OwnerContext> {
        self.interpretation
            .owners
            .get(owner)
            .ok_or_else(|| error("unsupported owner"))
    }
    fn put(&mut self, owner: AssetId, slot: OwnerContext) {
        self.interpretation = Arc::new(Interpretation {
            owners: self.interpretation.owners.put(owner, slot),
            physical: self.interpretation.physical.clone(),
        });
    }
    fn dirty_change(&mut self, owner: AssetId) {
        let slot = self.interpretation.owners.get(owner).unwrap();
        let dirty = !slot.image.same(&slot.selection.image);
        self.author.working_copies.get_mut(&owner).unwrap().dirty = dirty;
        self.changes.push(ProjectChange::WorkingCopyChanged {
            asset: owner,
            dirty,
        });
    }
}
#[derive(Clone)]
struct EditBinding {
    request: ProjectSessionEditRequest,
    coordinates: Coordinates,
    policies: PolicySet,
    at: DateTime<Utc>,
}
impl EditBinding {
    fn capture(
        target: &Target,
        request: ProjectSessionEditRequest,
        at: DateTime<Utc>,
    ) -> Result<Arc<Self>> {
        let b = Arc::new(Self {
            request,
            coordinates: target.coordinates,
            policies: target.author.catalog.policies.clone(),
            at,
        });
        b.check(target)?;
        Ok(b)
    }
    fn check(&self, t: &Target) -> Result<()> {
        require(
            self.coordinates == t.coordinates
                && self.request.expected == t.coordinates.cursor
                && self.request.command.expected_revision == t.coordinates.revision
                && self.policies == t.author.catalog.policies,
            "original request/source",
        )?;
        require(
            !self.request.command.dry_run
                && self.request.command.merge_key.is_none()
                && self.request.command.label.len() <= 1024,
            "unsupported command flags/budget",
        )
    }
}
fn authorize(
    t: &Target,
    request: &ProjectCommandRequest,
    owner: AssetId,
    capability: &str,
) -> Result<()> {
    crate::external_plan::authorize(&t.author, &request.principal, capability, Some(owner))
}
#[derive(Clone)]
struct Entry(Arc<EntryData>);
struct EntryData {
    id: ChangeSetId,
    label: String,
    kind: Kind,
}
#[derive(Clone)]
enum Kind {
    Scalar {
        owner: AssetId,
        before: Endpoint,
        after: Endpoint,
        delta: serde_json::Value,
        forward: cell_semantics::SemanticDiff,
        reverse: cell_semantics::SemanticDiff,
    },
    Checkpoint {
        selected: Vec<SelectionEdge>,
    },
    LiteralPin {
        source: AssetId,
        target: AssetId,
        role: String,
        before: Option<AssetRevisionId>,
        after: Option<AssetRevisionId>,
    },
}
#[derive(Clone)]
struct SelectionEdge {
    owner: AssetId,
    image: Endpoint,
    before: Selection,
    after: Selection,
}
impl Entry {
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    fn owners(&self) -> Vec<AssetId> {
        match &self.0.kind {
            Kind::Scalar { owner, .. } => vec![*owner],
            Kind::Checkpoint { selected } => selected.iter().map(|s| s.owner).collect(),
            Kind::LiteralPin { source, .. } => vec![*source],
        }
    }
    fn replay(&self, t: &mut Target, reverse: bool) -> Result<()> {
        let mut candidate = t.clone();
        self.replay_inner(&mut candidate, reverse)?;
        *t = candidate;
        Ok(())
    }
    fn replay_inner(&self, t: &mut Target, reverse: bool) -> Result<()> {
        t.validate()?;
        match &self.0.kind {
            Kind::Scalar {
                owner,
                before,
                after,
                delta,
                forward,
                reverse: inverse,
            } => {
                let (expected, replacement) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                let mut slot = t.slot(*owner)?.clone();
                require(slot.image.same(expected), "semantic endpoint differs")?;
                // This reducer is trusted inductively from the private reviewed factory,
                // not from a public schema string. It checks exact old values itself.
                let next = slot.reducer.transition(delta, reverse)?;
                let body = ProjectDocumentBytes::from_working_state(next.clone());
                let copy = t.author.working_copies.get_mut(owner).unwrap();
                let old = copy.revision;
                copy.bytes = body.clone();
                copy.revision = replacement.0.revision;
                slot.image = replacement.clone();
                slot.root = body.root_identity();
                slot.reducer = next;
                t.put(*owner, slot);
                t.changes.push(ProjectChange::Semantic {
                    asset: *owner,
                    diff: if reverse {
                        inverse.clone()
                    } else {
                        forward.clone()
                    },
                    before_author_revision: Some(old),
                    after_author_revision: Some(replacement.0.revision),
                });
                t.dirty_change(*owner);
            }
            Kind::Checkpoint { selected } => {
                // Validate the complete K before mutating even the scratch candidate.
                for edge in selected {
                    require(
                        t.slot(edge.owner)?.image.same(&edge.image),
                        "checkpoint author endpoint",
                    )?;
                }
                for edge in selected {
                    t.select(
                        edge.owner,
                        if reverse {
                            edge.before.clone()
                        } else {
                            edge.after.clone()
                        },
                    )?;
                }
            }
            Kind::LiteralPin {
                source,
                target,
                role,
                before,
                after,
            } => {
                let old = t.author.catalog.dependencies.clone();
                let edge = t
                    .author
                    .catalog
                    .dependencies
                    .iter_mut()
                    .find(|e| e.source == *source && e.target == *target && e.role == *role)
                    .ok_or_else(|| error("literal edge missing"))?;
                let (expected, new) = if reverse {
                    (after, before)
                } else {
                    (before, after)
                };
                require(edge.pinned_revision == *expected, "literal pin changed")?;
                edge.pinned_revision = *new;
                t.changes.push(ProjectChange::AssetDependenciesChanged {
                    asset: *source,
                    before: old,
                    after: t.author.catalog.dependencies.clone(),
                });
            }
        }
        Ok(())
    }
}
impl ReversibleOperation<Target> for Entry {
    type Error = ProjectCommandError;
    fn apply(&mut self, t: &mut Target) -> Result<()> {
        self.replay(t, false)
    }
    fn revert(&mut self, t: &mut Target) -> Result<()> {
        self.replay(t, true)
    }
    fn estimated_bytes(&self) -> usize {
        match &self.0.kind {
            Kind::Scalar { .. } => 2048 + self.0.label.len(),
            Kind::Checkpoint { selected } => 2048 + self.0.label.len() + selected.len() * 512,
            Kind::LiteralPin { role, .. } => 1024 + self.0.label.len() + role.len(),
        }
    }
}
#[derive(Clone)]
struct Snapshot {
    target: Target,
    history: OperationHistory<Entry>,
}
impl Snapshot {
    fn matches(&self, t: &Target, h: &OperationHistory<Entry>) -> bool {
        self.target.coordinates == t.coordinates
            && self.target.owners.as_ref() == t.owners.as_ref()
            && self.target.author.tombstones.is_empty()
            && t.author.tombstones.is_empty()
            && self.target.author.catalog == t.author.catalog
            && self.target.author.folders == t.author.folders
            && self.target.author.entrypoints == t.author.entrypoints
            && self.history.shares_root_with(h)
            && Arc::ptr_eq(&self.target.interpretation, &t.interpretation)
            && self.target.author.catalog.policies == t.author.catalog.policies
            && t.validate().is_ok()
    }
}
struct Prepared {
    source: Snapshot,
    candidate: Target,
    history: OperationHistory<Entry>,
    original: Original,
    step: Step,
}
#[derive(Clone)]
enum Original {
    Edit(Arc<EditBinding>),
    Save(Arc<save::SaveBinding>),
}
#[derive(Clone)]
enum Step {
    Execute(Entry),
    Undo(Entry),
    Redo(Entry),
    Save,
}
#[derive(Clone)]
struct Accepted {
    command_id: crate::ProjectCommandId,
    source: Snapshot,
    after: Snapshot,
    original: Original,
    step: Step,
}
fn advance(t: &mut Target, edit: bool, at: DateTime<Utc>) -> Result<()> {
    t.coordinates.epoch = t
        .coordinates
        .epoch
        .checked_add(1)
        .ok_or_else(|| error("epoch overflow"))?;
    if edit {
        t.coordinates.cursor.seq = t
            .coordinates
            .cursor
            .seq
            .checked_add(1)
            .ok_or_else(|| error("cursor overflow"))?;
    } else {
        t.coordinates.revision = t.coordinates.revision.next().map_err(history_error)?;
    }
    t.author.catalog.updated_at = t.author.catalog.updated_at.max(at);
    Ok(())
}
fn prepare_execute(
    t: &Target,
    h: &OperationHistory<Entry>,
    binding: Arc<EditBinding>,
    id: ChangeSetId,
) -> Result<Option<Prepared>> {
    binding.check(t)?;
    t.validate()?;
    let ProjectCommand::ApplySemanticAction { asset, request } = &binding.request.command.command
    else {
        return Err(error("scalar command required"));
    };
    authorize(t, &binding.request.command, *asset, "project.domain.edit")?;
    let slot = t.slot(*asset)?;
    let context = crate::ProjectDomainPrepareContext::new(
        t.author.catalog.project_id,
        *asset,
        binding.request.command.command_id,
        binding.request.expected,
    );
    let prepared = slot
        .reducer
        .prepare_action_with_context(*asset, slot.image.0.revision, request, Some(&context))?
        .ok_or_else(|| error("schema unsupported"))?;
    if crate::domain::verified_noop_action(
        slot.reducer.as_ref(),
        *asset,
        slot.image.0.revision,
        request,
        &prepared,
    )? {
        return Ok(None);
    }
    let next = slot.reducer.transition(&prepared.delta, false)?;
    let after = Endpoint(Arc::new(EndpointData {
        project: t.author.catalog.project_id,
        owner: *asset,
        body: ProjectDocumentBytes::from_working_state(next),
        revision: slot
            .image
            .0
            .revision
            .checked_add(1)
            .ok_or_else(|| error("author version overflow"))?,
        factory: slot.image.0.factory.clone(),
    }));
    let entry = Entry(Arc::new(EntryData {
        id,
        label: binding.request.command.label.clone(),
        kind: Kind::Scalar {
            owner: *asset,
            before: slot.image.clone(),
            after,
            delta: prepared.delta,
            forward: prepared.diff,
            reverse: prepared.reverse_diff,
        },
    }));
    prepare_entry(t, h, binding, entry)
}
fn prepare_entry(
    t: &Target,
    h: &OperationHistory<Entry>,
    binding: Arc<EditBinding>,
    entry: Entry,
) -> Result<Option<Prepared>> {
    binding.check(t)?;
    let mut candidate = t.clone();
    candidate.changes.clear();
    let mut next = h.clone();
    let plan = next
        .prepare_execute(&mut candidate, entry.clone())
        .map_err(history_error)?;
    require(next.matches_prepared(&plan), "history preparation source")?;
    next.commit_prepared::<Target>(plan);
    advance(&mut candidate, true, binding.at)?;
    candidate.validate()?;
    Ok(Some(Prepared {
        source: Snapshot {
            target: t.clone(),
            history: h.clone(),
        },
        candidate,
        history: next,
        original: Original::Edit(binding),
        step: Step::Execute(entry),
    }))
}
fn prepare_move(
    t: &Target,
    h: &OperationHistory<Entry>,
    binding: Arc<EditBinding>,
) -> Result<Prepared> {
    binding.check(t)?;
    t.validate()?;
    let undo = match binding.request.command.command {
        ProjectCommand::Undo => true,
        ProjectCommand::Redo => false,
        _ => return Err(error("history command required")),
    };
    let entry = if undo { h.next_undo() } else { h.next_redo() }
        .cloned()
        .ok_or_else(|| error("empty history"))?;
    for owner in entry.owners() {
        authorize(
            t,
            &binding.request.command,
            owner,
            if matches!(entry.0.kind, Kind::Checkpoint { .. }) {
                "project.domain.commit"
            } else {
                "project.domain.edit"
            },
        )?;
    }
    let mut candidate = t.clone();
    candidate.changes.clear();
    let mut next = h.clone();
    if undo {
        next.prepare_undo(&mut candidate).map_err(history_error)?;
        next.commit_undo::<Target>();
    } else {
        next.prepare_redo(&mut candidate).map_err(history_error)?;
        next.commit_redo::<Target>();
    }
    advance(&mut candidate, true, binding.at)?;
    candidate.validate()?;
    Ok(Prepared {
        source: Snapshot {
            target: t.clone(),
            history: h.clone(),
        },
        candidate,
        history: next,
        original: Original::Edit(binding),
        step: if undo {
            Step::Undo(entry)
        } else {
            Step::Redo(entry)
        },
    })
}
// One exclusive borrow encloses source validation and infallible move installation.
fn install(
    t: &mut Target,
    h: &mut OperationHistory<Entry>,
    prepared: Prepared,
) -> Result<Accepted> {
    if !prepared.source.matches(t, h) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "prepared source changed",
        ));
    }
    match &prepared.original {
        Original::Edit(b) => b.check(t)?,
        Original::Save(b) => b.check_completion_source(t)?,
    }
    let command_id = match &prepared.original {
        Original::Edit(b) => b.request.command.command_id,
        Original::Save(b) => b.command_id(),
    };
    let accepted = Accepted {
        command_id,
        source: prepared.source,
        after: Snapshot {
            target: prepared.candidate.clone(),
            history: prepared.history.clone(),
        },
        original: prepared.original,
        step: prepared.step,
    };
    *t = prepared.candidate;
    *h = prepared.history;
    Ok(accepted)
}

fn prepare_literal_pin(
    t: &Target,
    h: &OperationHistory<Entry>,
    binding: Arc<EditBinding>,
    id: ChangeSetId,
) -> Result<Prepared> {
    binding.check(t)?;
    t.validate()?;
    let ProjectCommand::ApplySemanticAction { asset, request } = &binding.request.command.command
    else {
        return Err(error("pin semantic command"));
    };
    require(
        request.operation.as_str() == "scalar.pin"
            && request.target == scalar::semantic_ref(*asset)
            && request.expected_revision == Some(t.slot(*asset)?.image.0.revision)
            && request.arguments.len() == 3
            && !request.dry_run,
        "pin request binding",
    )?;
    use cell_semantics::SemanticValue;
    let get = |key: &str| {
        request
            .arguments
            .get(&key.parse::<cell_semantics::SemanticName>().unwrap())
    };
    let Some(SemanticValue::Text(target)) = get(scalar::TARGET) else {
        return Err(error("pin target"));
    };
    let target: AssetId = target.parse().map_err(|_| error("pin target id"))?;
    let Some(SemanticValue::Text(role)) = get(scalar::ROLE) else {
        return Err(error("pin role"));
    };
    require(role.len() <= 128, "pin role budget")?;
    let after = match get(scalar::REVISION) {
        Some(SemanticValue::Null) => None,
        Some(SemanticValue::Text(s)) => Some(
            s.parse::<AssetRevisionId>()
                .map_err(|_| error("pin revision"))?,
        ),
        _ => return Err(error("pin value")),
    };
    if let Some(id) = after {
        require(
            t.author
                .catalog
                .revisions
                .get(&id)
                .is_some_and(|r| r.asset_id == target),
            "pin revision owner",
        )?;
    }
    authorize(t, &binding.request.command, *asset, "project.domain.edit")?;
    let before = t
        .author
        .catalog
        .dependencies
        .iter()
        .find(|e| e.source == *asset && e.target == target && e.role == *role)
        .ok_or_else(|| error("pin edge absent"))?
        .pinned_revision;
    let entry = Entry(Arc::new(EntryData {
        id,
        label: binding.request.command.label.clone(),
        kind: Kind::LiteralPin {
            source: *asset,
            target,
            role: role.clone(),
            before,
            after,
        },
    }));
    prepare_entry(t, h, binding, entry)?.ok_or_else(|| error("literal entry preparation"))
}
