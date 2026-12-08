//! 同一次 cold open、严格不变上下文下已验证原因/owning root 的借用。
//! 命中仍鲜读并hash全部闭合材料，当前权限/validator仍执行；无持久标记或CAS存在信用。
use super::*;
use crate::reference_format::history_ledger::{
    AppendOnlyReuseMap, Fact, Key, ReuseCauseScratch, reserve_reuse_tree_insert,
    reserve_reuse_vec_push,
};
use cell_permission::{PrincipalContext, PrincipalId};
use cell_semantics::SemanticActionRequest;
use std::mem::size_of;

#[cfg(test)]
thread_local! {
    static PROBE: std::cell::Cell<(u64,u64,u64)> = const { std::cell::Cell::new((0,0,0)) };
    static SAVED_IMAGE_PROBE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(super) fn probe() -> (u64, u64, u64) {
    PROBE.with(std::cell::Cell::get)
}
#[cfg(test)]
pub(super) fn reset_probe() {
    PROBE.with(|p| p.set((0, 0, 0)));
}
#[cfg(test)]
pub(super) fn saved_image_probe() -> u64 {
    SAVED_IMAGE_PROBE.with(std::cell::Cell::get)
}
#[cfg(test)]
pub(super) fn reset_saved_image_probe() {
    SAVED_IMAGE_PROBE.with(|p| p.set(0));
}
#[cfg(test)]
fn probe_attempt() {
    PROBE.with(|p| {
        let (a, b, c) = p.get();
        p.set((a.saturating_add(1), b, c));
    });
}
#[cfg(test)]
fn probe_entry_hit() {
    PROBE.with(|p| {
        let (a, b, c) = p.get();
        p.set((a, b.saturating_add(1), c));
    });
}
#[cfg(test)]
fn probe_image_hit() {
    PROBE.with(|p| {
        let (a, b, c) = p.get();
        p.set((a, b, c.saturating_add(1)));
    });
}
#[cfg(test)]
fn probe_saved_image_hit() {
    SAVED_IMAGE_PROBE.with(|p| p.set(p.get().saturating_add(1)));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReuseKind {
    Forward,
    FrozenSave,
    CheckpointSaveProof,
    SavedImages,
}
impl ReuseKind {
    fn supports(self, adapter: &dyn ProjectDomainAdapter) -> bool {
        match self {
            Self::Forward => false,
            Self::FrozenSave => adapter.supports_same_job_frozen_save_reuse(),
            Self::CheckpointSaveProof => adapter.supports_same_job_checkpoint_save_reuse(),
            Self::SavedImages => adapter.supports_same_job_saved_image_reuse(),
        }
    }
    fn rules_changed(self) -> &'static str {
        match self {
            Self::Forward | Self::FrozenSave => FROZEN_RULES_CHANGED,
            Self::CheckpointSaveProof => {
                "checkpoint Save reuse rules changed after validation began"
            }
            Self::SavedImages => {
                "same-publication Saved image reuse rules changed after validation began"
            }
        }
    }
}

pub(super) struct RetainedCause {
    reference: ObjectRef,
    principal: PrincipalId,
    action: Arc<SemanticActionRequest>,
    owner: AssetId,
    before: ImageId,
    before_key: String,
    revision: u64,
    before_root: ProjectDocumentBytes,
    full: bool,
    output_bytes: u64,
    paired_diff_bytes: u64,
}
/// Once-per-job evidence for an exact cause carried under one receiving
/// catalog. The old Entry still has a final fresh physical obligation.
pub(super) struct ReadyCause {
    catalog_ref: ObjectRef,
    catalog: Arc<db::ResourceCatalog>,
    cause: Arc<RetainedCause>,
    change: crate::ProjectChangeSet,
    adapter: Arc<dyn ProjectDomainAdapter>,
}
impl ReadyCause {
    pub(super) fn key(&self, project: db::ProjectId) -> Result<(BlobId, BlobId)> {
        self.catalog_ref.check(project, Role::Catalog)?;
        self.cause.reference.check(project, Role::HistoryEntry)?;
        require(
            self.catalog.project_id == project,
            "Ready cause policy project",
        )?;
        Ok((self.catalog_ref.digest, self.cause.reference.digest))
    }
    pub(super) fn matches(&self, catalog: &ObjectRef, entry: &ObjectRef) -> bool {
        self.catalog_ref == *catalog && self.cause.reference == *entry
    }
    pub(super) fn same_scope(&self, other: &Self) -> bool {
        self.matches(&other.catalog_ref, &other.cause.reference)
            && Arc::ptr_eq(&self.adapter, &other.adapter)
            && self.cause.owner == other.cause.owner
            && self.cause.principal == other.cause.principal
            && self.cause.before == other.cause.before
            && self.cause.revision == other.cause.revision
            && self.cause.before_root.ptr_eq(&other.cause.before_root)
            && Arc::ptr_eq(&self.cause.action, &other.cause.action)
    }
    pub(super) fn verify_current(
        &self,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        b: &mut Budget,
    ) -> Result<()> {
        let adapter = runtime::adapter_for_catalog(&self.catalog, self.cause.owner, domains)?;
        require(
            Arc::ptr_eq(adapter, &self.adapter),
            "Ready final original owner adapter",
        )?;
        let stored = self
            .change
            .reference_entry()
            .ok_or_else(|| invalid("Ready exact cause entry"))?;
        let codec = match &stored.effect {
            Effect::Domain { codec, .. } | Effect::DomainFull { codec, .. } => codec,
            _ => return Err(invalid("Ready exact domain cause")),
        };
        require(
            stored.reference == self.cause.reference && current_codec(adapter.as_ref(), codec, b)?,
            "Ready current codec or entry differs",
        )?;
        let principal = PrincipalContext::new(self.cause.principal);
        let required = crate::AuthorizationRequirement::asset(
            &self.catalog,
            "project.domain.edit",
            self.cause.owner,
        );
        require(
            self.catalog
                .policies
                .authorize(cell_permission::AuthorizationRequest::new(
                    &principal,
                    &required.capability,
                    &required.scope,
                ))
                .is_allowed(),
            "Ready final domain edit authorization",
        )?;
        super::authorize_entry_catalog(&self.catalog, &principal, &self.change, false)?;
        let root = self
            .cause
            .before_root
            .working_state()
            .ok_or_else(|| invalid("Ready exact cause root"))?;
        require(
            crate::history::reference_domain_full::validate_retained_cause(
                adapter.as_ref(),
                self.cause.owner,
                root.as_ref(),
                self.cause.revision,
                &self.cause.action,
                stored.request.length,
                self.cause.full.then_some(
                    crate::history::reference_domain_full::RetainedFullBounds {
                        codec,
                        output_bytes: self.cause.output_bytes,
                        paired_diff_bytes: self.cause.paired_diff_bytes,
                    },
                ),
                b,
            )?,
            "Ready current persistent action differs",
        )
    }
}

pub(super) fn record_ready_source_causes(
    audit: &mut super::ready_audit::ReadyAudit,
    source: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<()> {
    for change in source.history.iter_undo().chain(source.history.iter_redo()) {
        b.work(size_of::<crate::ProjectChangeSet>() as u64)?;
        let Some(stored) = change.reference_entry() else {
            continue;
        };
        let Some(cause) = source.causes.get(&stored.reference.digest) else {
            continue;
        };
        let adapter = runtime::adapter(&source.state, cause.owner, domains)?;
        if cause.reference != stored.reference || !audit.permits(adapter, b)? {
            continue;
        }
        // Preserve the actual validated source context, even when its old
        // history is absent from the eventual checkpoint or WAL stack.
        audit.remember_source_cause(
            source.reference.digest,
            ReadyCause {
                catalog_ref: source.root.catalog.clone(),
                catalog: source.catalog_value.clone(),
                cause: cause.clone(),
                change: change.clone(),
                adapter: adapter.clone(),
            },
            b,
        )?;
    }
    Ok(())
}

pub(super) type RetainedCauses = AppendOnlyReuseMap<BlobId, Arc<RetainedCause>>;

pub(super) struct FrozenAbsentResult<'a> {
    change: &'a crate::ProjectChangeSet,
    cause: &'a Arc<RetainedCause>,
    delta: &'a ObjectRef,
    payload: &'a serde_json::Value,
}

impl FrozenAbsentResult<'_> {
    pub(super) fn change(&self) -> &crate::ProjectChangeSet {
        self.change
    }

    /// The receiving resolver has now authenticated the physical Delta and
    /// paired Diff objects. Both selectors must still qualify on the same
    /// immutable value proved by the earlier complete Entry.
    pub(super) fn exact_selectors(
        &self,
        delta: &ObjectRef,
        proof: &super::transition_reuse::VerifiedDeltaTransition,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work((2 * size_of::<ObjectRef>() + size_of::<FrozenAbsentResult<'_>>()) as u64)?;
        Ok(self.delta == delta && proof.exact_selectors(delta, self.payload))
    }

    pub(super) fn retain(
        self,
        b: &mut Budget,
    ) -> Result<(crate::ProjectChangeSet, Arc<RetainedCause>)> {
        metadata(
            size_of::<crate::ProjectChangeSet>() + size_of::<Arc<RetainedCause>>(),
            b,
        )?;
        Ok((self.change.clone(), self.cause.clone()))
    }
}

pub(super) struct EntryReuse<'a> {
    prior: &'a ValidatedState,
    kind: ReuseKind,
    image_mappings: RetainedImageMappings<'a>,
    entries: AppendOnlyReuseMap<BlobId, &'a crate::ProjectChangeSet>,
    frozen_absent_results: AppendOnlyReuseMap<BlobId, &'a crate::ProjectChangeSet>,
    // 三种本state信用仅在scratch的同源密集标记中记录，绝不从prior复制。
    scratch: ReuseCauseScratch,
    // None is ordinary forward-WAL reuse with inherited coverage. Both closed
    // modes have their own fresh ledger and only the exact Image intersection.
    frozen_profiles: Option<Vec<FrozenImageProfile<'a>>>,
    frozen_committed: bool,
    ready: Option<ReadyOrdinary<'a>>,
    save_delta_audit: Option<&'a super::ready_audit::ReadyAudit>,
    frozen_delta_adapters: AppendOnlyReuseMap<AssetId, Arc<dyn ProjectDomainAdapter>>,
    terminal_facts: Option<AppendOnlyReuseMap<crate::ProjectCommandId, &'a Arc<TerminalResult>>>,
}

pub(super) struct ReadyOrdinary<'a> {
    pub(super) audit: &'a mut super::ready_audit::ReadyAudit,
    actual_entry: Option<ObjectRef>,
    moved_entry: bool,
    result_only: bool,
}

const FROZEN_RULES_CHANGED: &str = "frozen Save reuse rules changed after validation began";

/// Private borrow minted only at the actual, freshly decoded Save seam. No
/// constructor accepts a cache/cursor alone, and no instance outlives its
/// already validated after-state in this load job.
pub(super) struct FrozenSaveSource<'a> {
    after: &'a ValidatedState,
    frame: &'a WalFrame,
    publication: &'a ObjectRef,
    generation: u64,
    checkpoint_audit: Option<&'a super::ready_audit::ReadyAudit>,
    delta_audit: Option<&'a super::ready_audit::ReadyAudit>,
}
impl<'a> FrozenSaveSource<'a> {
    pub(super) fn new(
        after: &'a ValidatedState,
        frame: &'a WalFrame,
        published: &PublishedCommit,
        publication: &'a ObjectRef,
        generation: u64,
        audit: Option<&'a super::ready_audit::ReadyAudit>,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        let Some(proof) = &frame.save else {
            return Ok(None);
        };
        b.work(2048)?;
        let eligible_policy = match (proof.history, &proof.checkpoint_entry) {
            (SavePolicy::Preserve, None) => true,
            (SavePolicy::Checkpoint, Some(_)) => audit.is_some(),
            _ => false,
        };
        if !matches!(frame.kind, WalKind::Save)
            || !eligible_policy
            || !proof.tail.is_empty()
            || frame.state != after.reference
            || frame.source != proof.frozen_state
            || proof.through_state != proof.frozen_state
            || frame.from != proof.frozen_cursor
            || frame.to != proof.frozen_cursor
            || after.root.cursor != proof.frozen_cursor
            || frame.epoch != proof.frozen_cursor.session
            || proof.frozen_sequence.checked_add(1) != Some(frame.sequence)
            || frame.previous != proof.frozen_previous
            || after.publication != proof.published_commit
            || published.parent.as_ref() != Some(publication)
            || generation.checked_add(1) != Some(published.publication_generation)
            || after.generation != published.publication_generation
            || !after
                .domain_registry
                .iter()
                .any(|adapter| adapter.supports_same_job_frozen_save_reuse())
        {
            return Ok(None);
        }
        metadata(size_of::<Self>(), b)?;
        Ok(Some(Self {
            after,
            frame,
            publication,
            generation,
            // A Checkpoint Save lends exact closed entries and images only.
            // The special SavedAbsent forward proof is for Preserve Save.
            checkpoint_audit: audit.filter(|_| proof.history == SavePolicy::Checkpoint),
            delta_audit: audit.filter(|_| proof.history == SavePolicy::Preserve),
        }))
    }
}

/// The already validated current checkpoint can lend exact closed inputs to
/// the historical after-state named by its authenticated Save proof frame.
pub(super) struct CheckpointSaveProofSource<'a> {
    current: &'a ValidatedState,
    frame: &'a WalFrame,
    audit: Option<&'a super::ready_audit::ReadyAudit>,
}

impl<'a> CheckpointSaveProofSource<'a> {
    pub(super) fn new(
        current: &'a ValidatedState,
        checkpoint: &Checkpoint,
        reference: &ObjectRef,
        frame: &'a WalFrame,
        audit: Option<&'a super::ready_audit::ReadyAudit>,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        let Some(proof) = &frame.save else {
            return Ok(None);
        };
        b.work(2048)?;
        if !matches!(frame.kind, WalKind::Save)
            || checkpoint.save_proof.as_ref() != Some(reference)
            || checkpoint.state != current.reference
            || frame.epoch != checkpoint.epoch
            || frame.sequence >= checkpoint.covered_sequence
            || frame.sequence != current.root.expired_result_snapshots_through
            || proof.published_commit != current.publication
            || proof.history != SavePolicy::Preserve
            || !proof.tail.is_empty()
            || proof.checkpoint_entry.is_some()
            || frame.source != proof.frozen_state
            || proof.through_state != proof.frozen_state
            || frame.from != proof.frozen_cursor
            || frame.to != proof.frozen_cursor
            || frame.epoch != proof.frozen_cursor.session
            || proof.frozen_sequence.checked_add(1) != Some(frame.sequence)
            || frame.previous != proof.frozen_previous
            || current.root.cursor.session != frame.epoch
            || current.root.cursor.seq < frame.to.seq
            || !current
                .domain_registry
                .iter()
                .any(|adapter| ReuseKind::CheckpointSaveProof.supports(adapter.as_ref()))
        {
            return Ok(None);
        }
        metadata(size_of::<Self>(), b)?;
        Ok(Some(Self {
            current,
            frame,
            audit,
        }))
    }
}

pub(super) enum SaveReuseSource<'a> {
    Frozen(&'a FrozenSaveSource<'a>),
    Checkpoint(&'a CheckpointSaveProofSource<'a>),
}

// Numeric maxima cover every eligible exact Image, including Full ancestors.
// Rechecking them also covers ancestors omitted from a later scratch plan
// because N has already freshly validated them. No root/body is cloned here.
struct FrozenImageProfile<'a> {
    owner: AssetId,
    codec: &'a CodecIdentity,
    body_bytes: u64,
    full_bytes: u64,
    delta_bytes: u64,
}

fn metadata(bytes: usize, b: &mut Budget) -> Result<()> {
    let bytes = (bytes as u64)
        .checked_add(64)
        .ok_or_else(|| budget("reuse metadata header"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}


#[path = "load_entry_reuse/mappings_and_profiles.rs"]
mod mappings_and_profiles;
#[path = "load_entry_reuse/ready_and_constructors.rs"]
mod ready_and_constructors;
#[path = "load_entry_reuse/frozen_and_refresh.rs"]
mod frozen_and_refresh;
#[path = "load_entry_reuse/image_reuse.rs"]
mod image_reuse;
#[path = "load_entry_reuse/exact_state.rs"]
mod exact_state;

#[allow(unused_imports)]
use exact_state::*;
#[allow(unused_imports)]
use frozen_and_refresh::*;
#[allow(unused_imports)]
use mappings_and_profiles::*;

pub(super) use exact_state::{
    exact_state_reuse_qualified, refresh_exact_state, retain_exact_profiles,
};
pub(super) use mappings_and_profiles::has_frozen_forward_cause;

#[cfg(test)]
#[path = "load_entry_reuse_boundary_tests.rs"]
mod boundary_tests;

#[cfg(test)]
#[path = "load_entry_reuse_domain_identity_tests.rs"]
mod domain_identity_tests;
