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

/// 两份已验证Index的完整旧映射子集比较。线性归并避免每个旧key都重新
/// 从当前树根查找；不是省略节点费用，实际entries遍历仍逐节点消费visit。
/// 只移动保留本state已付费的旧行载体，并绑定原两份不可变Index借用；
/// 不复制节点、跨state保留证明，或为物理材料读取提供信用。
struct RetainedImageMappings<'a> {
    before: &'a Index,
    current: &'a Index,
    rows: Vec<(&'a str, &'a ObjectRef)>,
    intersection: bool,
    same_tree: bool,
}
impl RetainedImageMappings<'_> {
    fn old_reference_copy(&self, key: &str, b: &mut Budget) -> Result<Option<ObjectRef>> {
        if self.same_tree {
            return self.before.get(key, b).map(|reference| reference.cloned());
        }
        let levels = u64::from(usize::BITS - self.rows.len().leading_zeros()) + 2;
        let work = (key.len() as u64)
            .checked_add(256 + size_of::<ObjectRef>() as u64 + 32)
            .and_then(|n| n.checked_mul(levels))
            .ok_or_else(|| budget("retained image reference lookup work"))?;
        b.work(work)?;
        let Ok(at) = self.rows.binary_search_by(|(old, _)| old.cmp(&key)) else {
            return Ok(None);
        };
        // 闭合ObjectRef无heap字段；读取与固定副本在复制前付费。
        b.work((2 * size_of::<ObjectRef>()) as u64)?;
        Ok(Some(self.rows[at].1.clone()))
    }
    fn exact_reference(
        &self,
        before: &Index,
        current: &Index,
        key: &str,
        b: &mut Budget,
    ) -> Result<Option<ObjectRef>> {
        b.work((4 * size_of::<&Index>()) as u64)?;
        if std::ptr::eq(self.before, before) && std::ptr::eq(self.current, current) {
            // 旧行不存在时不具备可复用的prior表示，即便current刚新增了同名key。
            return self.old_reference_copy(key, b);
        }
        let Some(actual) = current.get(key, b)? else {
            return Ok(None);
        };
        let prior = before.get(key, b)?;
        b.work((3 * size_of::<ObjectRef>() + 32) as u64)?;
        if prior == Some(actual) {
            Ok(Some(actual.clone()))
        } else {
            Ok(None)
        }
    }
    fn current_reference(
        &self,
        current: &Index,
        key: &str,
        b: &mut Budget,
    ) -> Result<Option<ObjectRef>> {
        b.work((2 * size_of::<&Index>()) as u64)?;
        if std::ptr::eq(self.current, current) {
            if let Some(reference) = self.old_reference_copy(key, b)? {
                return Ok(Some(reference));
            }
        }
        let actual = current.get(key, b)?;
        b.work((2 * size_of::<ObjectRef>()) as u64)?;
        Ok(actual.cloned())
    }
    fn matches(&self, before: &Index, current: &Index, key: &str, b: &mut Budget) -> Result<bool> {
        b.work((4 * size_of::<&Index>()) as u64)?;
        if !std::ptr::eq(self.before, before) || !std::ptr::eq(self.current, current) {
            let actual = current.get(key, b)?;
            let old = before.get(key, b)?;
            return Ok((!self.intersection || actual.is_some()) && actual == old);
        }
        // 只复用刚刚完成的同一对不可变Index子集证明，不再重复访问两棵树。
        // 输入key按实际长度计费；已验证行的key仍受原256-byte上限约束。
        if self.same_tree {
            return Ok(true);
        }
        let levels = u64::from(usize::BITS - self.rows.len().leading_zeros()) + 2;
        let work = (key.len() as u64)
            .checked_add(256 + size_of::<ObjectRef>() as u64 + 32)
            .and_then(|n| n.checked_mul(levels))
            .ok_or_else(|| budget("retained image mapping lookup work"))?;
        b.work(work)?;
        if self.rows.binary_search_by(|(old, _)| old.cmp(&key)).is_ok() {
            return Ok(true);
        }
        if self.intersection {
            // An omitted row may exist on both sides with different full refs.
            // It is not the ordinary subset proof's None == None case.
            return Ok(false);
        }
        // 旧表无此键并不证明当前表也没有；保持原None==None的精确含义。
        Ok(current.get(key, b)?.is_none())
    }
}

fn retain_exact_image_mappings<'a>(
    before: &'a Index,
    current: &'a Index,
    b: &mut Budget,
) -> Result<Option<RetainedImageMappings<'a>>> {
    retain_image_mappings(before, current, false, b)
}

fn retain_ready_image_mappings<'a>(
    before: &'a Index,
    current: &'a Index,
    b: &mut Budget,
) -> Result<Option<RetainedImageMappings<'a>>> {
    if before.shares_root_with(current) {
        return Ok(Some(RetainedImageMappings {
            before,
            current,
            rows: Vec::new(),
            intersection: false,
            same_tree: true,
        }));
    }
    let count = usize::try_from(before.len()).map_err(|_| budget("Ready old image count"))?;
    let bytes = (count as u64)
        .checked_mul(size_of::<(&str, &ObjectRef)>() as u64)
        .and_then(|bytes| bytes.checked_add(128))
        .ok_or_else(|| budget("Ready image rows allocation"))?;
    let work = before
        .len()
        .checked_add(current.len())
        .and_then(|rows| rows.checked_mul(512 + 2 * size_of::<ObjectRef>() as u64))
        .and_then(|work| work.checked_add(bytes))
        .ok_or_else(|| budget("Ready image index comparison work"))?;
    b.work(work)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(count)
        .map_err(|_| budget("Ready image row allocation failed"))?;
    require(rows.capacity() == count, "Ready image row capacity")?;
    let mut old = before.entry_walk();
    let mut new = current.entry_walk();
    let mut candidate = new.next(b)?;
    while let Some((key, reference)) = old.next(b)? {
        while candidate.is_some_and(|(actual, _)| actual < key) {
            candidate = new.next(b)?;
        }
        if candidate != Some((key, reference)) {
            return Ok(None);
        }
        rows.push((key, reference));
        candidate = new.next(b)?;
    }
    require(
        rows.len() == count,
        "Ready exact old image enumeration count",
    )?;
    Ok(Some(RetainedImageMappings {
        before,
        current,
        rows,
        intersection: false,
        same_tree: false,
    }))
}

fn retain_image_mappings<'a>(
    before: &'a Index,
    current: &'a Index,
    intersection: bool,
    b: &mut Budget,
) -> Result<Option<RetainedImageMappings<'a>>> {
    if before.len() == 0 {
        return Ok(Some(RetainedImageMappings {
            before,
            current,
            rows: Vec::new(),
            intersection,
            same_tree: false,
        }));
    }
    let row = size_of::<(&str, &ObjectRef)>() as u64;
    let mut carriers = 0u64;
    for count in [before.len(), current.len()] {
        // 锁定std Vec增长：最终capacity≤2len+8，几何增长的所有buffer
        // 累计≤两倍最终容量。完整预收两Vec累计分配，保留entries原stage；
        // 不因函数结束丢弃buffer退resident，也不把旧carrier当已付款。
        let growths = u64::from(u64::BITS - count.max(1).leading_zeros()) + 2;
        let headers = growths
            .checked_mul(128)
            .and_then(|n| n.checked_add(size_of::<Vec<(&str, &ObjectRef)>>() as u64))
            .ok_or_else(|| budget("image subset carrier growth headers"))?;
        let bytes = count
            .checked_mul(4)
            .and_then(|n| n.checked_add(16))
            .and_then(|n| n.checked_mul(row))
            .and_then(|n| n.checked_add(headers))
            .ok_or_else(|| budget("image subset carrier allocation"))?;
        carriers = carriers
            .checked_add(bytes)
            .ok_or_else(|| budget("image subset paired carriers"))?;
    }
    b.work(carriers)?;
    b.stage(carriers)?;
    b.resident(carriers)?;
    // Index key最多256 UTF-8 bytes；每步至多两次key比较及完整固定Ref比较。
    let comparison = before
        .len()
        .checked_add(current.len())
        .and_then(|n| n.checked_mul(512 + 2 * size_of::<ObjectRef>() as u64 + 32))
        .ok_or_else(|| budget("image subset comparison work"))?;
    b.work(comparison)?;
    let mut old = before.entries(b)?;
    let new = current.entries(b)?;
    for (values, count) in [(&old, before.len()), (&new, current.len())] {
        let slots = count
            .checked_mul(2)
            .and_then(|n| n.checked_add(8))
            .ok_or_else(|| budget("image subset carrier capacity"))?;
        require(
            values.len() as u64 == count && values.capacity() as u64 <= slots,
            "image subset controlled enumeration",
        )?;
    }
    let mut at = 0;
    let mut exact = 0;
    for row in 0..old.len() {
        let (key, reference) = old[row];
        while at < new.len() && new[at].0 < key {
            at += 1;
        }
        if new
            .get(at)
            .is_none_or(|(actual_key, actual)| *actual_key != key || *actual != reference)
        {
            if intersection {
                continue;
            }
            return Ok(None);
        }
        old[exact] = (key, reference);
        exact += 1;
        at += 1;
    }
    old.truncate(exact);
    Ok(Some(RetainedImageMappings {
        before,
        current,
        rows: old,
        intersection,
        same_tree: false,
    }))
}

#[cfg(test)]
fn retains_exact_image_mappings(before: &Index, current: &Index, b: &mut Budget) -> Result<bool> {
    Ok(retain_exact_image_mappings(before, current, b)?.is_some())
}

fn stable_roots(a: &StateRoot, c: &StateRoot) -> bool {
    a.catalog == c.catalog
        && a.selected_resource_catalog == c.selected_resource_catalog
        && a.settings == c.settings
        && a.selected_settings == c.selected_settings
        && a.folders == c.folders
        && a.selected_folders == c.selected_folders
        && a.archive == c.archive
        && a.selected_archive == c.selected_archive
        && same_index(&a.saved, &c.saved)
        && a.saved_through == c.saved_through
        && a.cursor.session == c.cursor.session
        && a.expired_result_snapshots_through == c.expired_result_snapshots_through
}

/// Save may add exactly its published revisions and advance publication
/// pointers/timestamps. All author metadata, policies and dependency inputs
/// remain exact. Exhaustive patterns make new fields require an explicit gate.
fn frozen_catalog_matches(
    frozen: &db::ResourceCatalog,
    after: &db::ResourceCatalog,
    records: &[db::AssetRevision],
) -> bool {
    let db::ResourceCatalog {
        schema_version,
        project_id,
        project_name,
        project_metadata,
        project_manifest_hash,
        created_at,
        updated_at: _,
        assets,
        retired_assets,
        revisions,
        dependencies,
        checkpoints,
        policies,
    } = frozen;
    let db::ResourceCatalog {
        schema_version: a_schema,
        project_id: a_project,
        project_name: a_name,
        project_metadata: a_metadata,
        project_manifest_hash: a_manifest,
        created_at: a_created,
        updated_at: _,
        assets: a_assets,
        retired_assets: a_retired,
        revisions: a_revisions,
        dependencies: a_dependencies,
        checkpoints: a_checkpoints,
        policies: a_policies,
    } = after;
    if schema_version != a_schema
        || project_id != a_project
        || project_name != a_name
        || project_metadata != a_metadata
        || project_manifest_hash != a_manifest
        || created_at != a_created
        || retired_assets != a_retired
        || dependencies != a_dependencies
        || checkpoints != a_checkpoints
        || policies != a_policies
        || assets.len() != a_assets.len()
    {
        return false;
    }
    for (key, asset) in assets {
        let Some(current) = a_assets.get(key) else {
            return false;
        };
        let db::AssetRecord {
            id,
            kind,
            path,
            display_name,
            tags,
            current_revision: _,
            created_at,
            updated_at: _,
        } = asset;
        let db::AssetRecord {
            id: a_id,
            kind: a_kind,
            path: a_path,
            display_name: a_display,
            tags: a_tags,
            current_revision: _,
            created_at: a_created,
            updated_at: _,
        } = current;
        if id != a_id
            || kind != a_kind
            || path != a_path
            || display_name != a_display
            || tags != a_tags
            || created_at != a_created
        {
            return false;
        }
    }
    revisions
        .iter()
        .all(|(id, revision)| a_revisions.get(id) == Some(revision))
        && a_revisions.iter().all(|(id, revision)| {
            revisions.contains_key(id) || records.iter().any(|record| record == revision)
        })
}

fn frozen_context_matches(
    source: &FrozenSaveSource<'_>,
    reference: &ObjectRef,
    root: &StateRoot,
    catalog: &db::ResourceCatalog,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    let Some(proof) = &source.frame.save else {
        return Ok(false);
    };
    let after = source.after;
    b.work(2048)?;
    if *reference != proof.frozen_state
        || *publication != *source.publication
        || generation != source.generation
        || root.cursor != proof.frozen_cursor
        || !same_index(&root.author, &after.root.author)
        || root.selected_resource_catalog != after.root.selected_resource_catalog
        || root.settings != after.root.settings
        || root.selected_settings != after.root.selected_settings
        || root.folders != after.root.folders
        || root.selected_folders != after.root.selected_folders
        || root.archive != after.root.archive
        || root.selected_archive != after.root.selected_archive
        || after.domain_registry.len() != domains.len()
        || !after
            .domain_registry
            .iter()
            .zip(domains)
            .all(|(old, current)| Arc::ptr_eq(old, current))
    {
        return Ok(false);
    }
    // Borrowed structural comparison only. Wire sizes bound strings, fields
    // and tree-lookup work; no clone/normalization of either catalog occurs.
    let levels =
        u64::from(usize::BITS - after.catalog_value.revisions.len().max(1).leading_zeros()) + 2;
    let work = root
        .catalog
        .length
        .checked_add(after.root.catalog.length)
        .and_then(|n| n.checked_mul(8))
        .and_then(|n| n.checked_mul(levels + MAX_ACTIVE_AUTHORS as u64))
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| budget("frozen Save catalog comparison"))?;
    b.work(work)?;
    Ok(frozen_catalog_matches(
        catalog,
        after.catalog_value.as_ref(),
        &proof.records,
    ))
}

fn closed_frozen_image(image: &ResolvedImage) -> bool {
    image.record.pinned_content.is_empty()
        && image.record.auxiliary.is_empty()
        && image
            .body
            .working_state()
            .is_some_and(|body| body.referenced_assets().is_empty())
}

pub(super) fn has_frozen_forward_cause(
    prior: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    for cause in prior.causes.values() {
        b.work((size_of::<RetainedCause>() + 64) as u64)?;
        if !cause.full
            && runtime::adapter(&prior.state, cause.owner, domains).is_ok_and(|adapter| {
                adapter.supports_same_job_frozen_save_reuse()
                    && adapter.supports_verified_forward_cause_for(&cause.action)
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn frozen_absent_delta_candidate(
    prior: &ValidatedState,
    audit: Option<&super::ready_audit::ReadyAudit>,
    adapter: &Arc<dyn ProjectDomainAdapter>,
    cause: &RetainedCause,
    effect: &Effect,
    b: &mut Budget,
) -> Result<Option<(ImageId, ImageId)>> {
    let Effect::Domain {
        owner,
        before,
        after,
        before_revision,
        saved_image_at_creation: None,
        source: Some(_),
        ..
    } = effect
    else {
        return Ok(None);
    };
    if cause.full
        || cause.owner != *owner
        || cause.before != *before
        || cause.revision != *before_revision
        || !adapter.supports_verified_forward_cause_for(&cause.action)
    {
        return Ok(None);
    }
    let Some(audit) = audit else {
        return Ok(None);
    };
    if !audit.permits(adapter, b)? {
        return Ok(None);
    }
    let levels = u64::from(usize::BITS - prior.resolved_images.len().max(1).leading_zeros()) + 2;
    b.work(2 * levels * (size_of::<ImageId>() + size_of::<ResolvedImage>()) as u64)?;
    let candidate = prior
        .resolved_images
        .get(before)
        .is_some_and(closed_frozen_image)
        && prior
            .resolved_images
            .get(after)
            .is_some_and(|image| closed_frozen_image(image) && image.transition_proof.is_some());
    Ok(candidate.then_some((*before, *after)))
}

fn current_frozen_profiles(
    profiles: &[FrozenImageProfile<'_>],
    kind: ReuseKind,
    state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    for found in profiles {
        let Ok(adapter) = runtime::adapter(state, found.owner, domains) else {
            return Ok(false);
        };
        if !kind.supports(adapter.as_ref()) || !current_codec(adapter.as_ref(), found.codec, b)? {
            return Ok(false);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(false);
        };
        // Keep the original descriptor admission even when its codec strings
        // are unchanged. An invalid current profile is a miss, never credit.
        if profile.max_body_bytes == 0
            || profile.max_body_bytes > 512 << 20
            || profile.max_delta_bytes == 0
            || profile.max_delta_bytes > DATA_BYTES
            || profile.max_paired_diff_bytes == 0
            || profile.max_paired_diff_bytes > DATA_BYTES
        {
            return Ok(false);
        }
        let Some(max_delta) = profile.max_delta_bytes.checked_add(1024) else {
            return Ok(false);
        };
        if found.body_bytes > profile.max_body_bytes
            || found.full_bytes > profile.max_body_bytes
            || found.delta_bytes > max_delta
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn retain_closed_profiles<'a>(
    before: &'a ValidatedState,
    image_mappings: &RetainedImageMappings<'a>,
    state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    kind: ReuseKind,
    b: &mut Budget,
) -> Result<Option<Vec<FrozenImageProfile<'a>>>> {
    let mut profiles: Vec<FrozenImageProfile<'a>> = Vec::new();
    for (id, image) in before.resolved_images.iter() {
        // The smaller map value still leads to one complete immutable record.
        b.work((size_of::<ResolvedImage>() + size_of::<Image>()) as u64)?;
        if !closed_frozen_image(image) {
            continue;
        }
        let Ok(adapter) = runtime::adapter(state, image.record.owner, domains) else {
            continue;
        };
        if !kind.supports(adapter.as_ref()) {
            continue;
        }
        let key = super::super::warm_image_lookup::image_key(*id, b)?;
        if image_mappings.old_reference_copy(&key, b)?.is_none() {
            continue;
        }
        let Some(body) = image.body.working_state() else {
            continue;
        };
        let codec_work = image
            .record
            .codec
            .domain
            .len()
            .checked_add(image.record.codec.canonical_codec.len())
            .and_then(|n| n.checked_add(image.record.codec.working_schema.len()))
            .and_then(|n| n.checked_add(size_of::<FrozenImageProfile<'_>>() * (profiles.len() + 1)))
            .ok_or_else(|| budget("frozen Save profile comparison"))?;
        b.work(codec_work as u64)?;
        if image.record.id != *id || body.schema() != image.record.codec.working_schema {
            return Ok(None);
        }
        let body_bytes = (image.body.size_upper_bound() as u64)
            .max(body.encoded_size_upper_bound() as u64)
            .max(image.canonical_len.unwrap_or(0));
        let (full_bytes, delta_bytes) = match &image.record.representation {
            Representation::Full { body, .. } => (body.length, 0),
            Representation::Delta { delta, .. } => (0, delta.length),
        };
        if let Some(found) = profiles.iter_mut().find(|p| p.owner == image.record.owner) {
            if found.codec != &image.record.codec {
                return Ok(None);
            }
            found.body_bytes = found.body_bytes.max(body_bytes);
            found.full_bytes = found.full_bytes.max(full_bytes);
            found.delta_bytes = found.delta_bytes.max(delta_bytes);
        } else {
            reserve_reuse_vec_push(&mut profiles, b)?;
            profiles.push(FrozenImageProfile {
                owner: image.record.owner,
                codec: &image.record.codec,
                body_bytes,
                full_bytes,
                delta_bytes,
            });
        }
    }
    if profiles.is_empty() || !current_frozen_profiles(&profiles, kind, state, domains, b)? {
        return Ok(None);
    }
    Ok(Some(profiles))
}

/// 当前collector从同一prior.coverage继承库存；完整Object在账本和该库存中
/// 都已精确存在，才省去重复carrier。该判断不提供本state物理读取/hash信用。
#[cfg(test)]
fn inherited_object_fact_is_redundant(
    prior: &ValidatedState,
    key: Key,
    fact: &crate::reference_format::history_ledger::Fact,
    b: &mut Budget,
) -> Result<bool> {
    let Some(coverage) = &prior.coverage else {
        return Ok(false);
    };
    if !prior
        .history_ledger
        .inherited_object_fact_is_noop(key, fact, b)?
    {
        return Ok(false);
    }
    let Some(reference) = &fact.reference else {
        return Ok(false);
    };
    // 对应原末尾record_verified的固定work；contains_exact另收实际lookup工作。
    b.work(size_of::<ObjectRef>() as u64)?;
    if !coverage.refs().contains_exact(reference, b)? {
        return Ok(false);
    }
    // 原define对相同fact也会先消费一次visit，不因省去carrier而获得该信用。
    b.visit()?;
    Ok(true)
}

impl<'a> EntryReuse<'a> {
    pub(super) fn enable_ready(
        &mut self,
        audit: &'a mut super::ready_audit::ReadyAudit,
        frame: &WalFrame,
        b: &mut Budget,
    ) -> Result<()> {
        audit.remember_source_images(self.prior, b)?;
        // A move's original Entry already existed at the exact source top.
        // Execute still constructs and validates the one actual new cause.
        let source_entry = match frame.kind {
            WalKind::Undo => self.prior.history.next_undo(),
            WalKind::Redo => self.prior.history.next_redo(),
            _ => None,
        }
        .and_then(|change| change.reference_entry());
        let moved_entry =
            source_entry.is_some_and(|stored| frame.entry.as_ref() == Some(&stored.reference));
        self.ready = Some(ReadyOrdinary {
            audit,
            actual_entry: frame.entry.clone(),
            moved_entry,
            result_only: matches!(frame.kind, WalKind::ResultOnly),
        });
        Ok(())
    }

    pub(super) fn carry_inventory_image(
        &mut self,
        current: &Index,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        key: &str,
        id: ImageId,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<bool> {
        let Some(ready) = self.ready.as_mut() else {
            return Ok(false);
        };
        if !super::ready_audit::ready_image_key(id, b, |canonical, _| Ok(canonical == key))?
            || self
                .image_mappings
                .exact_reference(&self.prior.images, current, key, b)?
                .as_ref()
                != Some(reference)
        {
            return Ok(false);
        }
        let Some(image) = ready.audit.image(id, reference, b)? else {
            return Ok(false);
        };
        let owner = image.record.owner;
        let adapter = runtime::adapter(state, owner, domains)?;
        if image.record.id != id
            || !closed_frozen_image(image)
            || !ready.audit.permits(adapter, b)?
            || !super::ready_audit::has_source_fact(self.prior, reference, Some((owner, id)), b)?
        {
            return Ok(false);
        }
        // No new Image carrier or fresh marker. The validated exact alias and
        // closed root remain in the original job map until the final seal.
        ready.audit.note_hit(2);
        Ok(true)
    }

    pub(super) fn ready_saved_image(
        &mut self,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        image: &ResolvedImage,
        selection: &SavedOwner,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<(ObjectRef, Option<ResolvedSaved>)>> {
        let Some(ready) = self.ready.as_mut() else {
            return Ok(None);
        };
        if !closed_frozen_image(image)
            || !ready.audit.permits(adapter, b)?
            || !matches!(&image.record.representation, Representation::Full { body, .. } if body == reference)
        {
            return Ok(None);
        }
        let Some(image_ref) = super::ready_audit::ready_image_key(selection.image, b, |key, b| {
            self.image_mappings.old_reference_copy(key, b)
        })?
        else {
            return Ok(None);
        };
        if !super::ready_audit::has_source_fact(
            self.prior,
            &image_ref,
            Some((selection.owner, selection.image)),
            b,
        )? || !super::ready_audit::has_source_fact(self.prior, reference, None, b)?
        {
            return Ok(None);
        }
        let result = ready.audit.saved(
            &self.prior.root.catalog,
            &image_ref,
            image,
            selection,
            reference,
            b,
        )?;
        Ok(Some((image_ref, result)))
    }

    pub(super) fn remember_ready_saved(
        &mut self,
        image: ObjectRef,
        body: &ResolvedSaved,
        b: &mut Budget,
    ) -> Result<()> {
        if let Some(ready) = self.ready.as_mut() {
            ready
                .audit
                .remember_saved(&self.prior.root.catalog, image, body, b)?;
        }
        Ok(())
    }

    /// Save proof readers retain their independent current terminal checks.
    /// For the exact same immutable ResultIndex material, they may use the
    /// original decoded carrier after freshly hashing the full Terminal.
    pub(super) fn retained_terminal_fact(
        &mut self,
        key: &str,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<Arc<TerminalResult>>> {
        if !matches!(
            self.kind,
            ReuseKind::CheckpointSaveProof | ReuseKind::FrozenSave
        ) || self.prior.results.get(key, b)? != Some(reference)
        {
            return Ok(None);
        }
        let id = key.parse::<crate::ProjectCommandId>().map_err(io)?;
        if self.terminal_facts.is_none() {
            let mut facts = AppendOnlyReuseMap::default();
            for terminal in &self.prior.result_facts {
                facts.insert_new(terminal.command_id, terminal, b)?;
            }
            self.terminal_facts = Some(facts);
        }
        let facts = self
            .terminal_facts
            .as_ref()
            .expect("initialized exact terminal index");
        let levels = u64::from(usize::BITS - facts.len().max(1).leading_zeros()) + 2;
        b.work(levels * 512)?;
        Ok(facts.get(&id).map(|terminal| (*terminal).clone()))
    }

    pub(super) fn begin_ready_history(&mut self, b: &mut Budget) -> Result<()> {
        if let Some(ready) = self.ready.as_mut() {
            ready.audit.recheck_state_rules(b)?;
            ready.audit.begin_history()?;
        }
        Ok(())
    }

    pub(super) fn mark_ready_history_seen(
        &mut self,
        digest: BlobId,
        entry: bool,
        b: &mut Budget,
    ) -> Result<Option<bool>> {
        self.ready
            .as_mut()
            .map(|ready| ready.audit.mark_history_seen(digest, entry, b))
            .transpose()
    }

    pub(super) fn begin_ready_inventory(
        &mut self,
        catalog: &ObjectRef,
        root: &IndexRoot,
        b: &mut Budget,
    ) -> Result<bool> {
        let Some(ready) = self.ready.as_mut() else {
            return Ok(false);
        };
        ready.audit.begin_inventory(
            catalog,
            root,
            (ready.moved_entry || ready.result_only) && self.image_mappings.same_tree,
            b,
        )
    }

    pub(super) fn ready_history_node(
        &mut self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<HistoryNode>> {
        let Some(ready) = self.ready.as_mut() else {
            return Ok(None);
        };
        ready.audit.history_node(reference, self.prior, b)
    }

    pub(super) fn ready_history_leaf(
        &mut self,
        reference: &ObjectRef,
        operation: crate::ProjectChangeSet,
        b: &mut Budget,
    ) -> Result<super::ready_audit::RuntimeHistoryTree> {
        use super::ready_audit::RuntimeHistoryTree as Tree;
        let Some(ready) = self.ready.as_mut() else {
            return Ok(Tree::leaf::<ProjectResourceState>(operation));
        };
        if let Some(tree) = ready.audit.history_tree(reference, b)?
            && tree.leaf_matches(|old| old.shares_exact_reference_payload(&operation))
        {
            let tree = tree.clone();
            ready.audit.note_hit(4);
            return Ok(tree);
        }
        let bytes = Tree::leaf_allocation_upper();
        crate::domain_preparation::charge(b, bytes, bytes, bytes)?;
        let tree = Tree::leaf::<ProjectResourceState>(operation);
        ready.audit.remember_history_tree(reference, &tree, b)?;
        Ok(tree)
    }

    pub(super) fn ready_history_branch(
        &mut self,
        reference: &ObjectRef,
        left: super::ready_audit::RuntimeHistoryTree,
        right: super::ready_audit::RuntimeHistoryTree,
        b: &mut Budget,
    ) -> Result<super::ready_audit::RuntimeHistoryTree> {
        use super::ready_audit::RuntimeHistoryTree as Tree;
        let Some(ready) = self.ready.as_mut() else {
            return Tree::branch(left, right).map_err(io);
        };
        if let Some(tree) = ready.audit.history_tree(reference, b)?
            && tree.branch_matches(&left, &right)
        {
            let tree = tree.clone();
            ready.audit.note_hit(4);
            return Ok(tree);
        }
        let bytes = Tree::branch_allocation_upper();
        crate::domain_preparation::charge(b, bytes, bytes, bytes)?;
        let tree = Tree::branch(left, right).map_err(io)?;
        ready.audit.remember_history_tree(reference, &tree, b)?;
        Ok(tree)
    }

    pub(super) fn remember_ready_history_node(
        &mut self,
        reference: &ObjectRef,
        node: &HistoryNode,
        b: &mut Budget,
    ) -> Result<()> {
        if let Some(ready) = self.ready.as_mut() {
            ready.audit.remember_history_node(reference, node, b)?;
        }
        Ok(())
    }

    pub(super) fn current_image_reference(
        &self,
        current: &Index,
        key: &str,
        b: &mut Budget,
    ) -> Result<Option<ObjectRef>> {
        self.image_mappings.current_reference(current, key, b)
    }
    /// Only an owner hint for the ordinary current resolver's existing get
    /// path. The complete old/current Ref and canonical spelling must agree;
    /// no root, record, fresh marker or validation credit leaves this helper.
    pub(super) fn inventory_owner_hint(
        &self,
        current: &Index,
        key: &str,
        id: ImageId,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<AssetId>> {
        if self.kind != ReuseKind::Forward {
            return Ok(None);
        }
        let spelling_work = (key.len() as u64)
            .checked_add(ImageId::PREFIX.len() as u64 + 1 + 2 * 36)
            .ok_or_else(|| budget("inventory canonical image key work"))?;
        b.work(spelling_work)?;
        let mut uuid = [0u8; 36];
        let canonical: &str = id.as_raw().as_uuid().hyphenated().encode_lower(&mut uuid);
        if key.split_once(':') != Some((ImageId::PREFIX, canonical)) {
            // Alternate UUID spellings retain the original decode path. This
            // fixed stack buffer uses the same formatter as ImageId::Display.
            return Ok(None);
        }
        let levels = u64::from(usize::BITS - self.prior.resolved_images.len().leading_zeros()) + 2;
        let lookup_work = (size_of::<(ImageId, ResolvedImage)>() as u64)
            .checked_add(64)
            .and_then(|n| n.checked_mul(levels))
            .and_then(|n| n.checked_add(size_of::<Image>() as u64))
            .ok_or_else(|| budget("inventory retained owner lookup work"))?;
        b.work(lookup_work)?;
        let Some(found) = self.prior.resolved_images.get(&id) else {
            return Ok(None);
        };
        if found.record.id != id {
            return Ok(None);
        }
        let Some(actual) =
            self.image_mappings
                .exact_reference(&self.prior.images, current, key, b)?
        else {
            return Ok(None);
        };
        b.work((2 * size_of::<ObjectRef>()) as u64)?;
        if actual != *reference {
            return Ok(None);
        }
        Ok(Some(found.record.owner))
    }
    #[cfg(test)]
    pub(super) fn new(
        before: &'a ValidatedState,
        frame: &WalFrame,
        root: &StateRoot,
        publication: &ObjectRef,
        generation: u64,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        images: &'a Index,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        Self::new_for_state(
            before,
            frame,
            root,
            publication,
            generation,
            domains,
            images,
            false,
            b,
        )
    }
    pub(super) fn new_for_state(
        before: &'a ValidatedState,
        frame: &WalFrame,
        root: &StateRoot,
        publication: &ObjectRef,
        generation: u64,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        images: &'a Index,
        ready: bool,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        if !matches!(
            frame.kind,
            WalKind::Execute | WalKind::Undo | WalKind::Redo | WalKind::ResultOnly
        ) || frame.source != before.reference
            || before.publication != *publication
            || before.generation != generation
            || !stable_roots(&before.root, root)
            || before.domain_registry.len() != domains.len()
            || !before
                .domain_registry
                .iter()
                .zip(domains)
                .all(|(a, c)| Arc::ptr_eq(a, c))
        {
            return Ok(None);
        }
        // append/Undo/Redo可共享旧原因；任何旧ImageId换了完整表示都保留原完整验证。
        let mappings = if ready {
            retain_ready_image_mappings(&before.images, images, b)?
        } else {
            retain_exact_image_mappings(&before.images, images, b)?
        };
        let Some(image_mappings) = mappings else {
            return Ok(None);
        };
        metadata(size_of::<Self>(), b)?;
        let mut entries = AppendOnlyReuseMap::default();
        for change in before.history.iter_undo().chain(before.history.iter_redo()) {
            let Some(stored) = change.reference_entry() else {
                continue;
            };
            let Some(cause) = before.causes.get(&stored.reference.digest) else {
                continue;
            };
            if cause.reference != stored.reference
                || !matches!(
                    stored.effect,
                    Effect::Domain { .. } | Effect::DomainFull { .. }
                )
            {
                continue;
            }
            entries
                .insert_new(stored.reference.digest, change, b)
                .map_err(|mut error| {
                    // insert_new唯一InvalidRequest是重复key；保留原调用方的稳定诊断。
                    if error.code == crate::ProjectErrorCode::InvalidRequest {
                        error.message = "duplicate reusable cause".into();
                    }
                    error
                })?;
        }
        Ok(Some(Self {
            prior: before,
            kind: ReuseKind::Forward,
            image_mappings,
            entries,
            frozen_absent_results: Default::default(),
            scratch: ReuseCauseScratch::default(),
            frozen_profiles: None,
            frozen_committed: false,
            ready: None,
            save_delta_audit: None,
            frozen_delta_adapters: Default::default(),
            terminal_facts: None,
        }))
    }

    pub(super) fn for_frozen_save(
        source: &FrozenSaveSource<'a>,
        reference: &ObjectRef,
        root: &StateRoot,
        state: &ProjectResourceState,
        publication: &ObjectRef,
        generation: u64,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        images: &'a Index,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        if !frozen_context_matches(
            source,
            reference,
            root,
            &state.catalog,
            publication,
            generation,
            domains,
            b,
        )? {
            return Ok(None);
        }
        if let Some(audit) = source.checkpoint_audit {
            // The closed intersection can resolve images from several owners.
            // Fall back if any adapter that could lend material lacks a stamp
            // from before the checkpoint after-state was validated.
            for adapter in domains
                .iter()
                .filter(|adapter| adapter.supports_same_job_frozen_save_reuse())
            {
                if !audit.permits(adapter, b)? {
                    return Ok(None);
                }
            }
        }
        Self::for_closed_save(
            source.after,
            ReuseKind::FrozenSave,
            state,
            domains,
            images,
            source.delta_audit,
            b,
        )
    }

    pub(super) fn for_checkpoint_save_proof(
        source: &CheckpointSaveProofSource<'a>,
        reference: &ObjectRef,
        root: &StateRoot,
        state: &ProjectResourceState,
        publication: &ObjectRef,
        generation: u64,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        images: &'a Index,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        let before = source.current;
        b.work(2048)?;
        if *reference != source.frame.state
            || root.cursor != source.frame.to
            || before.publication != *publication
            || before.generation != generation
            || !stable_roots(&before.root, root)
            || before.domain_registry.len() != domains.len()
            || !before
                .domain_registry
                .iter()
                .zip(domains)
                .all(|(old, new)| Arc::ptr_eq(old, new))
        {
            return Ok(None);
        }
        Self::for_closed_save(
            before,
            ReuseKind::CheckpointSaveProof,
            state,
            domains,
            images,
            source.audit,
            b,
        )
    }

    fn for_closed_save(
        before: &'a ValidatedState,
        kind: ReuseKind,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        images: &'a Index,
        save_delta_audit: Option<&'a super::ready_audit::ReadyAudit>,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        // Unknown adapters and histories without an eligible typed cause take
        // the old path before allocating an intersection or a scratch table.
        let mut eligible = false;
        for change in before.history.iter_undo().chain(before.history.iter_redo()) {
            b.work(size_of::<crate::ProjectChangeSet>() as u64)?;
            let Some(stored) = change.reference_entry() else {
                continue;
            };
            let Effect::Domain {
                owner,
                source,
                saved_image_at_creation,
                ..
            } = &stored.effect
            else {
                continue;
            };
            let Some(cause) = before.causes.get(&stored.reference.digest) else {
                continue;
            };
            let Ok(adapter) = runtime::adapter(state, *owner, domains) else {
                continue;
            };
            if cause.reference == stored.reference
                && kind.supports(adapter.as_ref())
                && ((source.is_none() && saved_image_at_creation.is_some())
                    || (kind == ReuseKind::FrozenSave
                        && frozen_absent_delta_candidate(
                            before,
                            save_delta_audit,
                            adapter,
                            cause,
                            &stored.effect,
                            b,
                        )?
                        .is_some()))
            {
                eligible = true;
                break;
            }
        }
        if !eligible && kind == ReuseKind::FrozenSave {
            return Ok(None);
        }
        let Some(image_mappings) = retain_image_mappings(&before.images, images, true, b)? else {
            return Ok(None);
        };
        let Some(profiles) =
            retain_closed_profiles(before, &image_mappings, state, domains, kind, b)?
        else {
            return Ok(None);
        };
        metadata(size_of::<Self>(), b)?;
        let mut reuse = Self {
            prior: before,
            kind,
            image_mappings,
            entries: AppendOnlyReuseMap::default(),
            frozen_absent_results: Default::default(),
            scratch: ReuseCauseScratch::default(),
            frozen_profiles: Some(profiles),
            frozen_committed: false,
            ready: None,
            save_delta_audit,
            frozen_delta_adapters: Default::default(),
            terminal_facts: None,
        };
        for change in before.history.iter_undo().chain(before.history.iter_redo()) {
            let Some(stored) = change.reference_entry() else {
                continue;
            };
            let Some(cause) = before.causes.get(&stored.reference.digest) else {
                continue;
            };
            if cause.reference != stored.reference {
                continue;
            }
            if reuse.frozen_entry_inputs(cause, &stored.effect, b)? {
                reuse
                    .entries
                    .insert_new(stored.reference.digest, change, b)?;
            } else if kind == ReuseKind::FrozenSave
                && save_delta_audit.is_some()
                && matches!(
                    stored.effect,
                    Effect::Domain {
                        saved_image_at_creation: None,
                        source: Some(_),
                        ..
                    }
                )
                && let Ok(adapter) = runtime::adapter(state, cause.owner, domains)
                && let Some((old, new)) = frozen_absent_delta_candidate(
                    before,
                    save_delta_audit,
                    adapter,
                    cause,
                    &stored.effect,
                    b,
                )?
                && reuse.frozen_image_reference(cause.owner, old, b)?.is_some()
                && reuse.frozen_image_reference(cause.owner, new, b)?.is_some()
            {
                reuse
                    .frozen_absent_results
                    .insert_new(stored.reference.digest, change, b)?;
            }
        }
        if kind == ReuseKind::FrozenSave
            && reuse.entries.is_empty()
            && reuse.frozen_absent_results.is_empty()
        {
            // Starting with an unsaved owner does not need any retained whole
            // Entry. Establish only the closed image intersection when a
            // specific absent cause has both exact endpoint mappings.
            return Ok(None);
        }
        Ok(Some(reuse))
    }

    /// Image-only borrow from this load's validated state. The target resolver
    /// must use that exact index and complete catalog in the same publication;
    /// the physical caller additionally checks all published metadata roots.
    /// No ordinary prior, Entry, coverage or previously filled scratch is used.
    pub(super) fn for_saved_images(
        before: &'a ValidatedState,
        state: &ProjectResourceState,
        publication: &ObjectRef,
        generation: u64,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        images: &'a Index,
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        let context_work = before
            .domain_registry
            .len()
            .checked_add(domains.len())
            .and_then(|n| n.checked_mul(4 * size_of::<Arc<dyn ProjectDomainAdapter>>()))
            .and_then(|n| n.checked_add(4 * size_of::<ObjectRef>() + 256))
            .ok_or_else(|| budget("Saved image reuse context comparison"))?;
        b.work(context_work as u64)?;
        if before.publication != *publication
            || before.generation != generation
            || before.reference.project != state.catalog.project_id
            || !std::ptr::eq(&before.images, images)
            || before.domain_registry.len() != domains.len()
            || !before
                .domain_registry
                .iter()
                .zip(domains)
                .all(|(old, current)| Arc::ptr_eq(old, current))
            || !domains
                .iter()
                .any(|adapter| adapter.supports_same_job_saved_image_reuse())
        {
            return Ok(None);
        }
        // Borrowed full structural Eq includes policies, owner kinds and all
        // revision metadata. No normalized catalog or owning clone is built.
        let catalog_work = before
            .root
            .catalog
            .length
            .checked_mul(32)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(|| budget("Saved image complete catalog comparison"))?;
        b.work(catalog_work)?;
        if state.catalog != before.state.catalog || &state.catalog != before.catalog_value.as_ref()
        {
            return Ok(None);
        }
        let Some(image_mappings) = retain_image_mappings(&before.images, images, true, b)? else {
            return Ok(None);
        };
        let Some(profiles) = retain_closed_profiles(
            before,
            &image_mappings,
            state,
            domains,
            ReuseKind::SavedImages,
            b,
        )?
        else {
            return Ok(None);
        };
        metadata(size_of::<Self>(), b)?;
        Ok(Some(Self {
            prior: before,
            kind: ReuseKind::SavedImages,
            image_mappings,
            entries: AppendOnlyReuseMap::default(),
            frozen_absent_results: Default::default(),
            scratch: ReuseCauseScratch::default(),
            frozen_profiles: Some(profiles),
            frozen_committed: false,
            ready: None,
            save_delta_audit: None,
            frozen_delta_adapters: Default::default(),
            terminal_facts: None,
        }))
    }

    fn frozen_image_reference(
        &self,
        owner: AssetId,
        id: ImageId,
        b: &mut Budget,
    ) -> Result<Option<ObjectRef>> {
        let Some(profiles) = &self.frozen_profiles else {
            return Ok(None);
        };
        let levels =
            u64::from(usize::BITS - self.prior.resolved_images.len().max(1).leading_zeros()) + 2;
        b.work(levels * (size_of::<ImageId>() + size_of::<ResolvedImage>()) as u64)?;
        let Some(image) = self.prior.resolved_images.get(&id) else {
            return Ok(None);
        };
        b.work(size_of::<Image>() as u64)?;
        if image.record.id != id || image.record.owner != owner || !closed_frozen_image(image) {
            return Ok(None);
        }
        b.work((profiles.len() * size_of::<FrozenImageProfile<'_>>()) as u64)?;
        let Some(profile) = profiles.iter().find(|p| p.owner == owner) else {
            return Ok(None);
        };
        let compare = image
            .record
            .codec
            .domain
            .len()
            .checked_add(image.record.codec.canonical_codec.len())
            .and_then(|n| n.checked_add(image.record.codec.working_schema.len()))
            .and_then(|n| n.checked_add(size_of::<CodecIdentity>()))
            .ok_or_else(|| budget("frozen Save complete codec comparison"))?;
        b.work(compare as u64)?;
        if profile.codec != &image.record.codec {
            return Ok(None);
        }
        let key = super::super::warm_image_lookup::image_key(id, b)?;
        self.image_mappings.old_reference_copy(&key, b)
    }

    fn frozen_entry_inputs(
        &self,
        cause: &RetainedCause,
        effect: &Effect,
        b: &mut Budget,
    ) -> Result<bool> {
        let Effect::Domain {
            owner,
            before,
            after,
            before_revision,
            after_revision,
            saved_image_at_creation: Some(saved),
            source: None,
            codec,
            ..
        } = effect
        else {
            return Ok(false);
        };
        if cause.full
            || cause.owner != *owner
            || cause.before != *before
            || cause.revision != *before_revision
        {
            return Ok(false);
        }
        for id in [*before, *after, *saved] {
            if self.frozen_image_reference(*owner, id, b)?.is_none() {
                return Ok(false);
            }
        }
        let old = &self.prior.resolved_images[before];
        let new = &self.prior.resolved_images[after];
        let comparison = codec
            .domain
            .len()
            .checked_add(codec.canonical_codec.len())
            .and_then(|n| n.checked_add(codec.working_schema.len()))
            .and_then(|n| n.checked_mul(2))
            .and_then(|n| n.checked_add(128))
            .ok_or_else(|| budget("frozen Save entry endpoint codec comparison"))?;
        b.work(comparison as u64)?;
        Ok(old.record.author_revision == *before_revision
            && new.record.author_revision == *after_revision
            && old.record.codec == *codec
            && new.record.codec == *codec)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn checkpoint_delta_proof(
        &self,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        before: &ResolvedImage,
        after: &ResolvedImage,
        owner: AssetId,
        before_revision: u64,
        after_revision: u64,
        codec: &CodecIdentity,
        delta: &ObjectRef,
        payload: &serde_json::Value,
        b: &mut Budget,
    ) -> Result<Option<&'a super::transition_reuse::VerifiedDeltaTransition>> {
        if self.kind != ReuseKind::CheckpointSaveProof {
            return Ok(None);
        }
        self.fresh_save_delta_proof(
            adapter,
            before,
            after,
            owner,
            before_revision,
            after_revision,
            codec,
            delta,
            payload,
            b,
        )
    }

    /// Called only after the receiving Entry revalidates its original complete
    /// SavedAbsent source. The after-state lends just the forward transition;
    /// the receiving resolver freshly verifies its own material and cause.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn frozen_delta_proof(
        &self,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        before: &ResolvedImage,
        after: &ResolvedImage,
        owner: AssetId,
        before_revision: u64,
        after_revision: u64,
        codec: &CodecIdentity,
        delta: &ObjectRef,
        payload: &serde_json::Value,
        b: &mut Budget,
    ) -> Result<Option<&'a super::transition_reuse::VerifiedDeltaTransition>> {
        if self.kind != ReuseKind::FrozenSave {
            return Ok(None);
        }
        self.fresh_save_delta_proof(
            adapter,
            before,
            after,
            owner,
            before_revision,
            after_revision,
            codec,
            delta,
            payload,
            b,
        )
    }

    /// Raw-only branch. The unforgeable result binds the exact prior operation
    /// to this complete Delta ref. Before retaining it, the caller still
    /// authenticates the current raw object and rechecks these selectors.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn frozen_absent_delta_proof(
        &self,
        prior: &FrozenAbsentResult<'a>,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        before: &ResolvedImage,
        after: &ResolvedImage,
        owner: AssetId,
        before_revision: u64,
        after_revision: u64,
        codec: &CodecIdentity,
        delta: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<&'a super::transition_reuse::VerifiedDeltaTransition>> {
        if prior.delta != delta {
            return Ok(None);
        }
        self.frozen_delta_proof(
            adapter,
            before,
            after,
            owner,
            before_revision,
            after_revision,
            codec,
            delta,
            prior.payload,
            b,
        )
    }

    /// Select a previously closed immutable result. The caller still needs
    /// N's frozen endpoint proof, original source, fresh physical reads and
    /// current cause/authorization checks before it can retain this result.
    pub(super) fn frozen_absent_result(
        &self,
        reference: &ObjectRef,
        entry: &Entry,
        effect: &Effect,
        old: &ResolvedImage,
        principal: &PrincipalContext,
        b: &mut Budget,
    ) -> Result<Option<FrozenAbsentResult<'a>>> {
        if self.kind != ReuseKind::FrozenSave || !self.frozen_committed {
            return Ok(None);
        }
        let Origin::Single { request } = &entry.origin else {
            return Ok(None);
        };
        let Effect::Domain {
            owner,
            before_revision,
            after_revision,
            codec,
            saved_image_at_creation: None,
            source: Some(_),
            delta,
            forward_diff,
            reverse_diff,
            ..
        } = effect
        else {
            return Ok(None);
        };
        let levels = u64::from(usize::BITS - self.prior.causes.len().max(1).leading_zeros()) + 2;
        let compare = reference
            .length
            .checked_add(512 * levels)
            .and_then(|n| n.checked_add(size_of::<crate::ProjectResourceOperation>() as u64))
            .and_then(|n| n.checked_add(2 * codec.domain.len() as u64))
            .and_then(|n| n.checked_add(codec.working_schema.len() as u64))
            .ok_or_else(|| budget("frozen SavedAbsent result identity"))?;
        b.work(compare)?;
        let Some(change) = self.frozen_absent_results.get(&reference.digest).copied() else {
            return Ok(None);
        };
        let Some(cause) = self.prior.causes.get(&reference.digest) else {
            return Ok(None);
        };
        let Some(stored) = change.reference_entry() else {
            return Ok(None);
        };
        let Effect::Domain {
            saved_image_at_creation: None,
            source: Some(_),
            delta: previous_delta,
            forward_diff: previous_forward,
            reverse_diff: previous_reverse,
            ..
        } = &stored.effect
        else {
            return Ok(None);
        };
        let [
            crate::ProjectResourceOperation::ApplyDomainDelta {
                asset,
                schema,
                before,
                after,
                delta: payload,
                reversed: false,
            },
        ] = change.operations()
        else {
            return Ok(None);
        };
        if asset != owner
            || schema != &codec.working_schema
            || before.domain != codec.domain
            || after.domain != codec.domain
            || before.revision != *before_revision
            || after.revision != *after_revision
            || !before.dirty
            || !after.dirty
        {
            return Ok(None);
        }
        if stored.reference != *reference
            || cause.reference != *reference
            || stored.request != *request
            || change.id != entry.logical_id
            || change.label != entry.label
            || delta != previous_delta
            || forward_diff != previous_forward
            || reverse_diff != previous_reverse
            || cause.full
            || cause.owner != old.record.owner
            || cause.before != old.record.id
            || cause.revision != old.record.author_revision
            || !cause.before_root.ptr_eq(&old.body)
            || *principal != PrincipalContext::new(cause.principal)
            || change.authorization_requirements(false) != entry.forward_requirements
            || change.authorization_requirements(true) != entry.reverse_requirements
            || [change.forward_changes(), change.reverse_changes()].iter().any(|changes| {
                !matches!(&**changes, [crate::ProjectChange::Semantic { diff, .. }, crate::ProjectChange::WorkingCopyChanged { .. }] if !diff.changes.is_empty())
            })
        {
            return Ok(None);
        }
        // The exact Entry bytes bind the full Effect Ref and accepted charge.
        // Require complete source facts, independently of its old coverage or
        // the receiving resolver's fresh byte observations.
        for object in [
            reference,
            request,
            &entry.effect,
            delta,
            forward_diff,
            reverse_diff,
        ] {
            if !self
                .prior
                .history_ledger
                .has_exact_complete_fact(object, None, b)?
            {
                return Ok(None);
            }
        }
        Ok(Some(FrozenAbsentResult {
            change,
            cause,
            delta: previous_delta,
            payload,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn fresh_save_delta_proof(
        &self,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        before: &ResolvedImage,
        after: &ResolvedImage,
        owner: AssetId,
        before_revision: u64,
        after_revision: u64,
        codec: &CodecIdentity,
        delta: &ObjectRef,
        payload: &serde_json::Value,
        b: &mut Budget,
    ) -> Result<Option<&'a super::transition_reuse::VerifiedDeltaTransition>> {
        let Some(audit) = self.save_delta_audit else {
            return Ok(None);
        };
        if !self.frozen_committed || !audit.permits(adapter, b)? {
            return Ok(None);
        }
        let levels =
            u64::from(usize::BITS - self.prior.resolved_images.len().max(1).leading_zeros()) + 2;
        b.work(2 * levels * (size_of::<ImageId>() + size_of::<ResolvedImage>()) as u64)?;
        let (Some(old), Some(new)) = (
            self.prior.resolved_images.get(&before.record.id),
            self.prior.resolved_images.get(&after.record.id),
        ) else {
            return Ok(None);
        };
        let Some(proof) = &new.transition_proof else {
            return Ok(None);
        };
        for (prior, receiving) in [(old, before), (new, after)] {
            if !Arc::ptr_eq(&prior.record, &receiving.record) || !prior.body.ptr_eq(&receiving.body)
            {
                return Ok(None);
            }
            let Some(reference) = self.frozen_image_reference(owner, receiving.record.id, b)?
            else {
                return Ok(None);
            };
            if !self
                .scratch
                .markers
                .bytes_were_read(&self.prior.history_ledger, &reference, b)?
            {
                return Ok(None);
            }
        }
        Ok(super::transition_reuse::matches_exact_proof(
            proof,
            adapter,
            before,
            after,
            owner,
            before_revision,
            after_revision,
            codec,
            delta,
            payload,
            b,
        )?
        .then_some(proof.as_ref()))
    }

    fn frozen_plan_matches(&self, b: &mut Budget) -> Result<bool> {
        if self.frozen_profiles.is_none() {
            return Ok(true);
        }
        for (key, fact) in self.scratch.planned_facts() {
            b.work((size_of::<Key>() + size_of::<Fact>()) as u64)?;
            match key {
                Key::Image(owner, id) => {
                    let Some(reference) = self.frozen_image_reference(*owner, *id, b)? else {
                        return Ok(false);
                    };
                    b.work(size_of::<crate::reference_format::history_ledger::Edge>() as u64)?;
                    if !fact.complete
                        || fact.reference.is_some()
                        || fact.edges.as_ref()
                            != [crate::reference_format::history_ledger::Edge::object(
                                &reference,
                            )]
                    {
                        return Ok(false);
                    }
                }
                Key::Object(Role::Image | Role::RawBody | Role::Delta, _) => {}
                Key::Object(Role::HistoryEntry | Role::Effect | Role::Diff | Role::Request, _)
                    if matches!(
                        self.kind,
                        ReuseKind::FrozenSave | ReuseKind::CheckpointSaveProof
                    ) => {}
                _ => return Ok(false),
            }
        }
        Ok(true)
    }

    fn current_frozen_rules(
        &self,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        cause: Option<(&RetainedCause, &Effect)>,
        b: &mut Budget,
    ) -> Result<bool> {
        let Some(profiles) = &self.frozen_profiles else {
            return Ok(true);
        };
        if !current_frozen_profiles(profiles, self.kind, state, domains, b)? {
            return Ok(false);
        }
        if let Some((cause, effect)) = cause {
            let Effect::Domain { codec, .. } = effect else {
                return Ok(false);
            };
            let adapter = runtime::adapter(state, cause.owner, domains)?;
            if !current_cause_profile(adapter.as_ref(), codec, cause, effect, b)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn note_frozen_delta(
        &mut self,
        owner: AssetId,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        b: &mut Budget,
    ) -> Result<()> {
        let audit = self
            .save_delta_audit
            .ok_or_else(|| invalid("frozen delta rule fence missing"))?;
        require(
            matches!(
                self.kind,
                ReuseKind::FrozenSave | ReuseKind::CheckpointSaveProof
            ) && self.frozen_committed
                && audit.permits(adapter, b)?,
            "frozen delta source or rules changed",
        )?;
        let levels =
            u64::from(usize::BITS - self.frozen_delta_adapters.len().max(1).leading_zeros()) + 2;
        b.work(
            levels * (size_of::<AssetId>() + size_of::<Arc<dyn ProjectDomainAdapter>>()) as u64,
        )?;
        if let Some(known) = self.frozen_delta_adapters.get(&owner) {
            return require(
                Arc::ptr_eq(known, adapter),
                "frozen delta owner adapter changed",
            );
        }
        self.frozen_delta_adapters
            .insert_new(owner, adapter.clone(), b)
    }

    pub(super) fn finish_reuse_validation(
        &self,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        b: &mut Budget,
    ) -> Result<()> {
        if self.frozen_committed {
            // Other paths may perform more I/O after a root was borrowed. Do
            // not return it if current rules changed during those later reads.
            require(
                self.current_frozen_rules(state, domains, None, b)?,
                self.kind.rules_changed(),
            )?;
        }
        if !self.frozen_delta_adapters.is_empty() {
            let audit = self
                .save_delta_audit
                .ok_or_else(|| invalid("frozen delta final rule fence missing"))?;
            for (owner, adapter) in self.frozen_delta_adapters.iter() {
                b.work((size_of::<AssetId>() + size_of::<Arc<dyn ProjectDomainAdapter>>()) as u64)?;
                require(
                    Arc::ptr_eq(runtime::adapter(state, *owner, domains)?, adapter)
                        && audit.permits(adapter, b)?,
                    self.kind.rules_changed(),
                )?;
            }
        }
        Ok(())
    }

    /// A specific current Image must have come from this Saved resolver's
    /// successful fresh reuse, not merely from another committed root. This
    /// only qualifies a local canonical-output handoff; it grants no new read,
    /// Image, Entry or coverage credit.
    pub(super) fn saved_canonical_target_is_current(
        &self,
        index: &Index,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        reference: &ObjectRef,
        current: &ResolvedImage,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work((4 * size_of::<ObjectRef>() + size_of::<ResolvedImage>()) as u64)?;
        if self.kind != ReuseKind::SavedImages
            || !self.frozen_committed
            || !std::ptr::eq(index, self.image_mappings.current)
            || !std::ptr::eq(index, &self.prior.images)
            || !closed_frozen_image(current)
        {
            return Ok(false);
        }
        let levels =
            u64::from(usize::BITS - self.prior.resolved_images.len().max(1).leading_zeros()) + 2;
        b.work(levels * (size_of::<ImageId>() + size_of::<ResolvedImage>()) as u64)?;
        let Some(prior) = self.prior.resolved_images.get(&current.record.id) else {
            return Ok(false);
        };
        if !Arc::ptr_eq(&prior.record, &current.record)
            || !prior.body.ptr_eq(&current.body)
            || prior.body.root_identity() != current.body.root_identity()
        {
            return Ok(false);
        }
        let exact = self.frozen_image_reference(current.record.owner, current.record.id, b)?;
        if exact.as_ref() != Some(reference)
            || !self
                .scratch
                .markers
                .bytes_were_read(&self.prior.history_ledger, reference, b)?
        {
            return Ok(false);
        }
        self.current_frozen_rules(state, domains, None, b)
    }

    async fn refresh<S: AsyncStorage>(
        &mut self,
        storage: &S,
        project: db::ProjectId,
        root: Key,
        reference: &ObjectRef,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        cause: Option<(&RetainedCause, &Effect)>,
        into: &mut ObjectBatch,
        b: &mut Budget,
    ) -> Result<bool> {
        if !self.prior.history_ledger.reuse_cause_plan(
            root,
            reference,
            &BTreeMap::new(),
            &mut self.scratch,
            b,
        )? {
            return Ok(false);
        }
        if !self.frozen_plan_matches(b)? {
            return Ok(false);
        }
        if !self.current_frozen_rules(state, domains, cause, b)? {
            if self.frozen_committed {
                return Err(invalid(self.kind.rules_changed()));
            }
            return Ok(false);
        }
        // 每份ObjectRef都有实际本state物理读取/hash；只省重复领域解码/纯原因重算。
        for at in 0..self.scratch.planned_facts().len() {
            // ObjectRef为闭合无heap字段；复制本项以结束只读Fact借用，再更新独立marker。
            b.work(size_of::<ObjectRef>() as u64)?;
            let reference = self
                .scratch
                .planned_facts()
                .get(at)
                .ok_or_else(|| invalid("readonly reuse plan length changed"))?
                .1
                .reference
                .clone();
            if let Some(reference) = reference {
                if !self.scratch.markers.bytes_were_read(
                    &self.prior.history_ledger,
                    &reference,
                    b,
                )? {
                    codec::read_raw(storage, &reference, project, reference.role, b).await?;
                    if !self.scratch.markers.record_fresh_bytes(
                        &self.prior.history_ledger,
                        &reference,
                        b,
                    )? {
                        return Ok(false);
                    }
                }
            }
        }
        // Reads can expose a current limit change. No strong fact is installed
        // in N until all borrowed ancestors and this cause still qualify.
        if !self.current_frozen_rules(state, domains, cause, b)? {
            // Returning to the normal path cannot revoke roots already
            // installed in this resolver. A change across this I/O boundary
            // invalidates the attempt, including the first fresh plan.
            return Err(invalid(self.kind.rules_changed()));
        }
        // 只有整计划鲜读成功后才升级已验证强/浅事实；失败scratch永不授信。
        let Some(committed) = self
            .scratch
            .commit_verified_plan(&self.prior.history_ledger, b)?
        else {
            return Ok(false);
        };
        if self.frozen_profiles.is_some() {
            self.frozen_committed = true;
        }
        for verified in committed.iter() {
            // receipt已在上方对这批不可变Fact完成同源完整Eq；这里不再运行
            // 第二次define查找/比较，其visit也不再发生。coverage仍独立精确验证。
            if let Some(reference) =
                verified.complete_object_reference_for(&self.prior.history_ledger, b)?
            {
                if let Some(coverage) = self
                    .prior
                    .coverage
                    .as_ref()
                    .filter(|_| self.frozen_profiles.is_none())
                {
                    b.work(size_of::<ObjectRef>() as u64)?;
                    if coverage.refs().contains_exact(reference, b)? {
                        continue;
                    }
                }
            }
            let (key, fact) = verified.pair();
            reserve_reuse_vec_push(&mut into.ledger_facts, b)?;
            into.ledger_facts.push((key, fact.clone()));
        }
        Ok(true)
    }
}

fn current_codec(
    adapter: &dyn ProjectDomainAdapter,
    expected: &CodecIdentity,
    b: &mut Budget,
) -> Result<bool> {
    let Some(d) = adapter.persistence_descriptor() else {
        return Ok(false);
    };
    // 原已验证codec给出同一注册身份的字符串长度；只为小型身份返回值预收，
    // 不clone领域正文，也不把此受控Adapter接缝声称成任意allocator沙箱。
    let identity = expected
        .domain
        .len()
        .checked_mul(2)
        .and_then(|n| n.checked_add(size_of::<cell_semantics::SemanticName>() + 64))
        .ok_or_else(|| budget("retained registered identity metadata"))?;
    // Keep the original Work/Stage admission before either identity accessor.
    // Only the explicit borrow avoids constructing a new SemanticName/String;
    // all other adapters retain the full Resident fee before domain() runs.
    let identity = (identity as u64)
        .checked_add(64)
        .ok_or_else(|| budget("reuse metadata header"))?;
    b.work(identity)?;
    b.stage(identity)?;
    let domain_matches = match adapter.borrowed_domain() {
        Some(domain) => domain == expected.domain,
        None => {
            b.resident(identity)?;
            adapter.domain().as_str() == expected.domain
        }
    };
    Ok(domain_matches
        && d.canonical_codec == expected.canonical_codec
        && d.canonical_version == expected.canonical_version
        && d.working_schema == expected.working_schema
        && d.delta_version == expected.delta_version)
}

impl<S: AsyncStorage> Images<'_, S> {
    pub(super) fn remember_cause(
        &mut self,
        original: crate::ProjectSessionEditRequest,
        change: &crate::ProjectChangeSet,
        b: &mut Budget,
    ) -> Result<()> {
        let Some(stored) = change.reference_entry() else {
            return Ok(());
        };
        let (owner, before, revision, full) = match &stored.effect {
            Effect::Domain {
                owner,
                before,
                before_revision,
                ..
            } => (*owner, *before, *before_revision, false),
            Effect::DomainFull {
                owner,
                before,
                before_revision,
                ..
            } => (*owner, *before, *before_revision, true),
            _ => return Ok(()),
        };
        let principal = original.command.principal.principal();
        if original.command.principal != PrincipalContext::new(principal) {
            return Ok(());
        }
        let crate::ProjectCommand::ApplySemanticAction {
            asset,
            request: action,
        } = original.command.command
        else {
            return Ok(());
        };
        require(
            asset == owner && action.expected_revision == Some(revision),
            "retained cause original owner/revision",
        )?;
        let (output_bytes, paired_diff_bytes) = match &stored.effect {
            Effect::DomainFull {
                forward_diff,
                reverse_diff,
                ..
            } => {
                let [
                    crate::ProjectResourceOperation::SetWorkingCopy {
                        after: Some(after), ..
                    },
                ] = change.operations()
                else {
                    return Ok(());
                };
                if !after.bytes.is_materialized() {
                    return Ok(());
                }
                (
                    after.bytes.size_upper_bound() as u64,
                    forward_diff
                        .length
                        .checked_add(reverse_diff.length)
                        .ok_or_else(|| budget("retained Full paired Diff"))?,
                )
            }
            _ => (0, 0),
        };
        let before_root = if full {
            let [
                crate::ProjectResourceOperation::SetWorkingCopy {
                    before: Some(old), ..
                },
            ] = change.operations()
            else {
                return Ok(());
            };
            old.bytes.clone()
        } else {
            let Some(old) = self.resolved.get(&before) else {
                return Ok(());
            };
            require(
                old.record.owner == owner && old.record.author_revision == revision,
                "retained typed source root identity",
            )?;
            old.body.clone()
        };
        // 只读资格查询先于保留Action；未知者原样不优化，不改变原作者资格。
        let adapter = runtime::adapter(self.state, owner, self.domains)?;
        let Some(body) = before_root.working_state() else {
            return Ok(());
        };
        metadata(256, b)?;
        let typed = if adapter.supports_incremental_action(&action) {
            match crate::history::reference_domain_full::scoped_typed_quote(
                body.as_ref(),
                &action,
                stored.request.length,
                b,
                || {
                    adapter.typed_action_upper_bound(
                        owner,
                        body.as_ref(),
                        revision,
                        &action,
                        stored.request.length,
                    )
                },
            )? {
                Ok(upper) => upper,
                Err(_) => return Ok(()),
            }
        } else {
            None
        };
        if typed.is_some() {
            if crate::history::reference_domain_full::native_retained_cause_root_upper(
                adapter.as_ref(),
                body.as_ref(),
                &action,
                full,
            )
            .is_none()
            {
                if !adapter.supports_retained_cause_validation()
                    || body.preparation_metrics().is_none()
                {
                    return Ok(());
                }
            }
        } else if full {
            return Ok(());
        }
        // 已认证Request的wire长度覆盖每个原字符串字节和每个值/字段visit；
        // 先收两次wire的借用walk上界，再计数，不能先遍历后充值。
        let walk_upper = stored
            .request
            .length
            .checked_mul(2)
            .ok_or_else(|| budget("retained action walk upper"))?;
        b.work(walk_upper)?;
        let allocation =
            crate::history::reference_domain_full::measure_cached_action_request(&action)?;
        require(
            allocation.work <= walk_upper,
            "retained action walk exceeds wire proof",
        )?;
        b.stage(allocation.bytes)?;
        b.resident(allocation.bytes)?;
        // Keep the old bounded formatting reservation, but allocate this
        // immutable canonical key once with its authenticated source cause.
        // Its String carrier is included in RetainedCause's fixed Arc charge.
        metadata(128, b)?;
        metadata(size_of::<RetainedCause>() + 2 * size_of::<usize>(), b)?;
        let retained = Arc::new(RetainedCause {
            reference: stored.reference.clone(),
            principal,
            action: Arc::new(action),
            owner,
            before,
            before_key: before.to_string(),
            revision,
            before_root,
            full,
            output_bytes,
            paired_diff_bytes,
        });
        self.causes
            .insert_new(stored.reference.digest, retained, b)
            .map_err(|mut error| {
                if error.code == crate::ProjectErrorCode::InvalidRequest {
                    error.message = "repeated retained cause".into();
                }
                error
            })
    }

    fn try_carry_ready_entry(
        &mut self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<crate::ProjectChangeSet>> {
        let Some(reuse) = self.entry_reuse.as_mut() else {
            return Ok(None);
        };
        let Some(ready) = reuse.ready.as_mut() else {
            return Ok(None);
        };
        if ready.actual_entry.as_ref() == Some(reference) && !ready.moved_entry {
            return Ok(None);
        }
        let source = reuse.prior;
        if let Some(receipt) = ready.audit.cause(&source.root.catalog, reference, b)?
            && ready.audit.old_entry_was_active(reference.digest, b)?
        {
            let adapter = runtime::adapter(self.state, receipt.cause.owner, self.domains)?;
            require(
                Arc::ptr_eq(adapter, &receipt.adapter) && ready.audit.permits(adapter, b)?,
                "Ready memoized active Entry owner/rules",
            )?;
            let principal = PrincipalContext::new(receipt.cause.principal);
            crate::external_plan::authorize(
                self.state,
                &principal,
                "project.domain.edit",
                Some(receipt.cause.owner),
            )?;
            authorize_entry(self.state, &principal, &receipt.change, false)?;
            let change = receipt.change.clone();
            ready.audit.note_hit(0);
            #[cfg(test)]
            probe_entry_hit();
            return Ok(Some(change));
        }

        let Some((change, cause)) = ready
            .audit
            .cause(&source.root.catalog, reference, b)?
            .map(|entry| (entry.change.clone(), entry.cause.clone()))
            .or_else(|| {
                Some((
                    (*reuse.entries.get(&reference.digest).copied()?).clone(),
                    source.causes.get(&reference.digest)?.clone(),
                ))
            })
        else {
            return Ok(None);
        };
        let Some(stored) = change.reference_entry() else {
            return Ok(None);
        };
        let Effect::Domain {
            owner,
            before,
            after,
            before_revision,
            after_revision,
            saved_image_at_creation: Some(saved),
            source: None,
            codec,
            delta,
            forward_diff,
            reverse_diff,
            ..
        } = &stored.effect
        else {
            return Ok(None);
        };
        if stored.reference != *reference
            || cause.reference != *reference
            || cause.owner != *owner
            || cause.before != *before
            || cause.revision != *before_revision
            || !super::ready_audit::has_source_fact(source, reference, None, b)?
        {
            return Ok(None);
        }
        // EntryReuse admitted the full unchanged source Image mapping against
        // this target index. All three exact closed endpoints must exist in it.
        for (id, revision) in [
            (*before, Some(*before_revision)),
            (*after, Some(*after_revision)),
            (*saved, None),
        ] {
            let Some(reference) = super::ready_audit::ready_image_key(id, b, |key, b| {
                reuse.image_mappings.old_reference_copy(key, b)
            })?
            else {
                return Ok(None);
            };
            let Some(image) = ready.audit.image(id, &reference, b)? else {
                return Ok(None);
            };
            if image.record.id != id
                || image.record.owner != *owner
                || revision.is_some_and(|value| image.record.author_revision != value)
                || image.record.codec != *codec
                || !closed_frozen_image(image)
            {
                return Ok(None);
            }
        }
        let adapter = runtime::adapter(self.state, *owner, self.domains)?;
        if !ready.audit.permits(adapter, b)? || !current_codec(adapter.as_ref(), codec, b)? {
            return Ok(None);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(None);
        };
        let Some(root) = cause.before_root.working_state() else {
            return Ok(None);
        };
        if !adapter.supports_incremental_action(&cause.action)
            || !profile
                .operations
                .contains(&cause.action.operation.as_str())
            || root.schema() != profile.working_schema
            || cause.before_root.size_upper_bound() as u64 > profile.max_body_bytes
            || delta.length > profile.max_delta_bytes.saturating_add(1024)
            || forward_diff
                .length
                .checked_add(reverse_diff.length)
                .is_none_or(|sum| sum > profile.max_paired_diff_bytes)
        {
            return Ok(None);
        }
        let principal = PrincipalContext::new(cause.principal);
        crate::external_plan::authorize(
            self.state,
            &principal,
            "project.domain.edit",
            Some(*owner),
        )?;
        authorize_entry(self.state, &principal, &change, false)?;
        if ready
            .audit
            .cause(&source.root.catalog, reference, b)?
            .is_none()
            && !crate::history::reference_domain_full::validate_retained_cause(
                adapter.as_ref(),
                *owner,
                root.as_ref(),
                cause.revision,
                &cause.action,
                stored.request.length,
                None,
                b,
            )?
        {
            return Ok(None);
        }
        // Old Entry facts remain in this ordinary target's independent
        // ledger transition; the Ready receipt grants no fresh-read marker.
        ready.audit.remember_cause(
            ReadyCause {
                catalog_ref: source.root.catalog.clone(),
                catalog: source.catalog_value.clone(),
                cause,
                change: change.clone(),
                adapter: adapter.clone(),
            },
            b,
        )?;
        #[cfg(test)]
        probe_entry_hit();
        Ok(Some(change))
    }

    async fn refresh_ready_moved_entry(
        &self,
        reference: &ObjectRef,
        change: &crate::ProjectChangeSet,
        b: &mut Budget,
    ) -> Result<()> {
        let reuse = self
            .entry_reuse
            .as_ref()
            .ok_or_else(|| invalid("Ready moved Entry reuse missing"))?;
        let ready = reuse
            .ready
            .as_ref()
            .ok_or_else(|| invalid("Ready moved Entry scope missing"))?;
        require(
            ready.moved_entry && ready.actual_entry.as_ref() == Some(reference),
            "Ready moved Entry actual source top",
        )?;
        let stored = change
            .reference_entry()
            .ok_or_else(|| invalid("Ready moved Entry missing proof"))?;
        let Effect::Domain {
            owner,
            delta,
            forward_diff,
            reverse_diff,
            ..
        } = &stored.effect
        else {
            return Err(invalid("Ready moved Entry requires an exact typed cause"));
        };
        // This frame still freshly reads the moved Entry and its direct
        // causal materials. The exact old endpoints and deeper already
        // validated Image closure remain final-audit obligations. verify_frame
        // separately reads and authorizes the new Undo/Redo request and
        // verifies exact source/target stacks, author state and actual Diff.
        #[cfg(test)]
        let moved_reads = super::ready_audit::MovedReadProbe::start();
        let entry: Entry =
            codec::read(self.storage, reference, self.project, Role::HistoryEntry, b).await?;
        for (material, role) in [
            (&entry.effect, Role::Effect),
            (&stored.request, Role::Request),
            (delta, Role::Delta),
            (forward_diff, Role::Diff),
            (reverse_diff, Role::Diff),
        ] {
            codec::read_raw(self.storage, material, self.project, role, b).await?;
        }
        let adapter = runtime::adapter(self.state, *owner, self.domains)?;
        require(
            ready.audit.permits(adapter, b)?,
            "Ready moved Entry current epoch",
        )?;
        let receipt = ready
            .audit
            .cause(&reuse.prior.root.catalog, reference, b)?
            .ok_or_else(|| invalid("Ready moved Entry rule receipt missing"))?;
        receipt.verify_current(self.domains, b)?;
        #[cfg(test)]
        moved_reads.verified();
        Ok(())
    }

    pub(super) async fn try_reuse_entry(
        &mut self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<crate::ProjectChangeSet>> {
        reference.check(self.project, Role::HistoryEntry)?;
        if let Some(change) = self.try_carry_ready_entry(reference, b)? {
            let moved = self
                .entry_reuse
                .as_ref()
                .and_then(|reuse| reuse.ready.as_ref())
                .is_some_and(|ready| {
                    ready.moved_entry && ready.actual_entry.as_ref() == Some(reference)
                });
            if moved {
                self.refresh_ready_moved_entry(reference, &change, b)
                    .await?;
            }
            return Ok(Some(change));
        }
        if self
            .entry_reuse
            .as_ref()
            .and_then(|reuse| reuse.ready.as_ref())
            .is_some_and(|ready| ready.actual_entry.as_ref() == Some(reference))
        {
            return Ok(None);
        }
        if self.entry_reuse.is_none() {
            return Ok(None);
        }
        require(
            self.warm_images.is_none(),
            "Cold entry reuse excludes warm lookup",
        )?;
        let index = self
            .index
            .ok_or_else(|| invalid("Cold entry reuse index missing"))?;
        let reuse = self.entry_reuse.as_mut().expect("checked Cold entry reuse");
        let prior = reuse.prior;
        let Some(change) = reuse.entries.get(&reference.digest).copied() else {
            return Ok(None);
        };
        let Some(cause) = prior.causes.get(&reference.digest) else {
            return Ok(None);
        };
        if cause.reference != *reference {
            return Ok(None);
        }
        let Some(stored) = change.reference_entry() else {
            return Ok(None);
        };
        if reuse.frozen_profiles.is_some()
            && !reuse.frozen_entry_inputs(cause, &stored.effect, b)?
        {
            return Ok(None);
        }
        let codec = match &stored.effect {
            Effect::Domain { codec, .. } | Effect::DomainFull { codec, .. } => codec,
            _ => return Ok(None),
        };
        let adapter = runtime::adapter(self.state, cause.owner, self.domains)?;
        if !current_codec(adapter.as_ref(), codec, b)? {
            return Ok(None);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(None);
        };
        let before_key = cause.before_key.as_str();
        if !reuse
            .image_mappings
            .matches(&prior.images, index, before_key, b)?
        {
            return Ok(None);
        }
        if cause.before_root.size_upper_bound() as u64 > profile.max_body_bytes {
            return Ok(None);
        }
        if let Effect::Domain {
            delta,
            forward_diff,
            reverse_diff,
            ..
        } = &stored.effect
        {
            let max_delta = profile
                .max_delta_bytes
                .checked_add(1024)
                .ok_or_else(|| budget("retained Delta bound"))?;
            if delta.length > max_delta
                || forward_diff
                    .length
                    .checked_add(reverse_diff.length)
                    .is_none_or(|n| n > profile.max_paired_diff_bytes)
            {
                return Ok(None);
            }
        }
        if !profile
            .operations
            .contains(&cause.action.operation.as_str())
            || (cause.full && !adapter.supports_full_action(&cause.action))
            || (!cause.full && !adapter.supports_incremental_action(&cause.action))
        {
            return Ok(None);
        }
        #[cfg(test)]
        probe_attempt();
        if !reuse
            .refresh(
                self.storage,
                self.project,
                Key::Object(Role::HistoryEntry, reference.digest),
                reference,
                self.state,
                self.domains,
                Some((cause, &stored.effect)),
                &mut self.ledger,
                b,
            )
            .await?
        {
            return Ok(None);
        }
        if let Effect::DomainFull { source, .. } = &stored.effect {
            // 原Full get_exact读取这个旧表示的完整输入；liveness中的浅membership
            // 不等于可省去该验证材料。仅这一个真实before proof展开，其它浅边不提升。
            let mut proofs = source.related_images.iter().filter(|m| m.key == before_key);
            let Some(exact) = proofs.next() else {
                return Ok(None);
            };
            if proofs.next().is_some() {
                return Ok(None);
            }
            if !reuse
                .refresh(
                    self.storage,
                    self.project,
                    Key::Object(Role::Image, exact.value.digest),
                    &exact.value,
                    self.state,
                    self.domains,
                    None,
                    &mut self.ledger,
                    b,
                )
                .await?
            {
                return Ok(None);
            }
        }
        // 原Actor输入也必须是本state实读的确切Request，不从旧principal/opaque ID授信。
        if !reuse
            .scratch
            .markers
            .bytes_were_read(&prior.history_ledger, &stored.request, b)?
        {
            return Ok(None);
        }
        let principal = PrincipalContext::new(cause.principal);
        if reuse.frozen_profiles.is_some() {
            // Ordinary reuse already requires the same catalog ObjectRef;
            // frozen N independently rechecks the original Domain entry gate.
            crate::external_plan::authorize(
                self.state,
                &principal,
                "project.domain.edit",
                Some(cause.owner),
            )?;
        }
        authorize_entry(self.state, &principal, change, false)?;
        let Some(root) = cause.before_root.working_state() else {
            return Ok(None);
        };
        require(
            root.schema() == codec.working_schema,
            "retained cause root codec",
        )?;
        if !crate::history::reference_domain_full::validate_retained_cause(
            adapter.as_ref(),
            cause.owner,
            root.as_ref(),
            cause.revision,
            &cause.action,
            stored.request.length,
            cause
                .full
                .then_some(crate::history::reference_domain_full::RetainedFullBounds {
                    codec,
                    output_bytes: cause.output_bytes,
                    paired_diff_bytes: cause.paired_diff_bytes,
                }),
            b,
        )? {
            return Ok(None);
        }
        self.causes
            .insert_or_replace(reference.digest, cause.clone(), b)?;
        // 只有Arc/固定引用，不重新留存或克隆完整ChangeSet/Diff/Action。
        metadata(size_of::<crate::ProjectChangeSet>(), b)?;
        #[cfg(test)]
        probe_entry_hit();
        Ok(Some(change.clone()))
    }

    pub(super) async fn try_reuse_image(
        &mut self,
        id: ImageId,
        owner: AssetId,
        b: &mut Budget,
    ) -> Result<Option<ResolvedImage>> {
        if self.entry_reuse.is_none() {
            return Ok(None);
        }
        require(
            self.warm_images.is_none(),
            "Cold entry reuse excludes warm lookup",
        )?;
        let index = self
            .index
            .ok_or_else(|| invalid("Cold entry reuse index missing"))?;
        let reuse = self.entry_reuse.as_mut().expect("checked Cold entry reuse");
        let prior = reuse.prior;
        let reference = {
            // This key never crosses await or becomes an owning value. Keep
            // image_key's original formatting work, but construct its exact
            // bytes on the stack instead of allocating a temporary String.
            const WIDTH: usize = ImageId::PREFIX.len() + 1 + 36;
            let work = (WIDTH as u64)
                .checked_mul(2)
                .and_then(|n| n.checked_add(size_of::<String>() as u64 + 32))
                .ok_or_else(|| budget("retained image stack key work"))?;
            b.work(work)?;
            let mut key = [0u8; WIDTH];
            let prefix = ImageId::PREFIX.as_bytes();
            key[..prefix.len()].copy_from_slice(prefix);
            key[prefix.len()] = b':';
            id.as_raw()
                .as_uuid()
                .hyphenated()
                .encode_lower(&mut key[prefix.len() + 1..]);
            let key = std::str::from_utf8(&key)
                .map_err(|_| invalid("retained image canonical key encoding"))?;
            reuse
                .image_mappings
                .exact_reference(&prior.images, index, key, b)?
        }; // No stack key or borrowed slice survives refresh.await.
        let Some(reference) = reference else {
            return Ok(None);
        };
        if reuse.frozen_profiles.is_some()
            && reuse.frozen_image_reference(owner, id, b)?.as_ref() != Some(&reference)
        {
            return Ok(None);
        }
        let ready_image = if let Some(ready) = reuse.ready.as_ref() {
            ready.audit.image(id, &reference, b)?.cloned()
        } else {
            None
        };
        let Some(found) = prior.resolved_images.get(&id).or(ready_image.as_ref()) else {
            return Ok(None);
        };
        require(
            found.record.id == id && found.record.owner == owner,
            "retained image exact owner/id",
        )?;
        let adapter = runtime::adapter(self.state, owner, self.domains)?;
        if !current_codec(adapter.as_ref(), &found.record.codec, b)? {
            return Ok(None);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(None);
        };
        let Some(root) = found.body.working_state() else {
            return Ok(None);
        };
        if root.schema() != profile.working_schema
            || found.body.size_upper_bound() as u64 > profile.max_body_bytes
        {
            return Ok(None);
        }
        match &found.record.representation {
            Representation::Full { body, .. } if body.length > profile.max_body_bytes => {
                return Ok(None);
            }
            Representation::Delta { delta, .. }
                if delta.length
                    > profile
                        .max_delta_bytes
                        .checked_add(1024)
                        .ok_or_else(|| budget("retained image Delta bound"))? =>
            {
                return Ok(None);
            }
            _ => {}
        }
        if let Some(ready) = reuse.ready.as_mut()
            && ready.audit.permits(adapter, b)?
            && closed_frozen_image(found)
            && super::ready_audit::has_source_fact(prior, &reference, Some((owner, id)), b)?
        {
            metadata(size_of::<ResolvedImage>(), b)?;
            reserve_reuse_tree_insert::<ImageId, ResolvedImage>(self.resolved.len(), b)?;
            let mut borrowed = found.clone();
            borrowed.transition_proof = None;
            ready.audit.note_hit(1);
            #[cfg(test)]
            probe_image_hit();
            return Ok(Some(borrowed));
        }
        if !reuse
            .refresh(
                self.storage,
                self.project,
                Key::Image(owner, id),
                &reference,
                self.state,
                self.domains,
                None,
                &mut self.ledger,
                b,
            )
            .await?
        {
            return Ok(None);
        }
        // The immutable record already owns its prepaid Arc allocation. Only
        // this resolver's wrapper and new map slots are created here; no codec
        // String or blob Vec is cloned. Exact Ref/current rules/fresh closure
        // validation above still precedes sharing any metadata or typed root.
        metadata(size_of::<ResolvedImage>(), b)?;
        reserve_reuse_tree_insert::<ImageId, ResolvedImage>(self.resolved.len(), b)?;
        #[cfg(test)]
        match reuse.kind {
            ReuseKind::SavedImages => probe_saved_image_hit(),
            ReuseKind::Forward | ReuseKind::FrozenSave | ReuseKind::CheckpointSaveProof => {
                probe_image_hit()
            }
        }
        let mut borrowed = found.clone();
        // An independently loaded resolver can use a separately bound exact
        // source proof, but never inherits another resolver's local token.
        borrowed.transition_proof = None;
        Ok(Some(borrowed))
    }
}

#[cfg(test)]
#[path = "load_entry_reuse_boundary_tests.rs"]
mod boundary_tests;

#[cfg(test)]
#[path = "load_entry_reuse_domain_identity_tests.rs"]
mod domain_identity_tests;

/// 当前typed/Full producer资格只借用数字/Ref；不合格走原完整state，
/// 不为量长度物化正文，也不让同registry指针替代当前descriptor。
fn current_cause_profile(
    adapter: &dyn ProjectDomainAdapter,
    codec: &CodecIdentity,
    cause: &RetainedCause,
    effect: &Effect,
    b: &mut Budget,
) -> Result<bool> {
    if !current_codec(adapter, codec, b)? {
        return Ok(false);
    }
    let Some(profile) = adapter.persistence_descriptor() else {
        return Ok(false);
    };
    let Some(body) = cause.before_root.working_state() else {
        return Ok(false);
    };
    if !profile
        .operations
        .contains(&cause.action.operation.as_str())
        || body.schema() != profile.working_schema
        || cause.before_root.size_upper_bound() as u64 > profile.max_body_bytes
        || (cause.full && !adapter.supports_full_action(&cause.action))
        || (!cause.full && !adapter.supports_incremental_action(&cause.action))
    {
        return Ok(false);
    }
    if let Effect::Domain {
        delta,
        forward_diff,
        reverse_diff,
        ..
    } = effect
    {
        let limit = profile
            .max_delta_bytes
            .checked_add(1024)
            .ok_or_else(|| budget("exact state typed Delta bound"))?;
        if delta.length > limit
            || forward_diff
                .length
                .checked_add(reverse_diff.length)
                .is_none_or(|n| n > profile.max_paired_diff_bytes)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 消费已验证map，只移动Ref/record及固定数值，独立body在此释放。
/// 先收受控Vec容量；不能拿metadata保留尚未证明驻留费用的typed root。
pub(super) fn retain_exact_profiles(
    exact: BTreeMap<BlobId, (ObjectRef, ResolvedImage)>,
    b: &mut Budget,
) -> Result<Vec<ExactImageProfile>> {
    let count = exact.len();
    let mut profiles = Vec::new();
    if count == 0 {
        return Ok(profiles);
    }
    let slots = count
        .checked_mul(2)
        .ok_or_else(|| budget("exact profile capacity"))?;
    let bytes = slots
        .checked_mul(size_of::<ExactImageProfile>())
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| budget("exact profile allocation"))?;
    metadata(bytes, b)?;
    profiles
        .try_reserve_exact(count)
        .map_err(|_| budget("exact profile allocation failed"))?;
    require(
        profiles.capacity() <= slots,
        "exact profile controlled capacity",
    )?;
    for (digest, (reference, image)) in exact {
        reference.check(reference.project, Role::Image)?;
        require(
            digest == reference.digest,
            "exact profile original key identity",
        )?;
        let typed = image
            .body
            .working_state()
            .ok_or_else(|| invalid("verified exact profile typed root missing"))?;
        require(
            typed.schema() == image.record.codec.working_schema,
            "verified exact profile schema identity",
        )?;
        let upper = image
            .body
            .size_upper_bound()
            .max(typed.encoded_size_upper_bound());
        let body_upper = u64::try_from(upper).map_err(|_| budget("exact profile body upper"))?;
        profiles.push(ExactImageProfile {
            reference,
            record: image.record,
            body_upper,
            canonical_len: image.canonical_len,
        });
        // image.body和typed在本轮尾部drop；不移入ValidatedState。
    }
    Ok(profiles)
}

fn current_exact_profile(
    project: db::ProjectId,
    exact: &ExactImageProfile,
    current: &ResolvedImage,
    adapter: &dyn ProjectDomainAdapter,
    b: &mut Budget,
) -> Result<bool> {
    exact.reference.check(project, Role::Image)?;
    let compare = [
        &exact.record.codec.domain,
        &exact.record.codec.canonical_codec,
        &exact.record.codec.working_schema,
    ]
    .into_iter()
    .try_fold(0usize, |n, s| n.checked_add(s.len()))
    .and_then(|n| n.checked_mul(2))
    .ok_or_else(|| budget("exact profile codec comparison"))?;
    b.work(u64::try_from(compare).map_err(|_| budget("exact profile codec work"))?)?;
    if exact.record.id != current.record.id
        || exact.record.owner != current.record.owner
        || exact.record.author_revision != current.record.author_revision
        || exact.record.codec != current.record.codec
        || !current_codec(adapter, &exact.record.codec, b)?
    {
        return Ok(false);
    }
    let Some(profile) = adapter.persistence_descriptor() else {
        return Ok(false);
    };
    if exact.body_upper > profile.max_body_bytes
        || exact
            .canonical_len
            .is_none_or(|n| n > profile.max_body_bytes)
    {
        return Ok(false);
    }
    match &exact.record.representation {
        Representation::Full { body, .. } => {
            body.check(project, Role::RawBody)?;
            Ok(body.length <= profile.max_body_bytes)
        }
        Representation::Delta { delta, .. } => {
            delta.check(project, Role::Delta)?;
            Ok(delta.length
                <= profile
                    .max_delta_bytes
                    .checked_add(1024)
                    .ok_or_else(|| budget("exact profile current Delta bound"))?)
        }
    }
}

fn current_resolved_profiles(
    current: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    // 所有已解owning根都重核当前opening资格，包含typed after和没有Domain
    // 历史的初始根；不能只检查before再借旧profile绕过收窄后的最大正文。
    for (id, image) in current.resolved_images.iter() {
        if image.record.id != *id {
            return Ok(false);
        }
        let adapter = runtime::adapter(&current.state, image.record.owner, domains)?;
        if !current_codec(adapter.as_ref(), &image.record.codec, b)? {
            return Ok(false);
        }
        let Some(profile) = adapter.persistence_descriptor() else {
            return Ok(false);
        };
        let Some(body) = image.body.working_state() else {
            return Ok(false);
        };
        if body.schema() != profile.working_schema
            || image.body.size_upper_bound() as u64 > profile.max_body_bytes
        {
            return Ok(false);
        }
        match &image.record.representation {
            Representation::Full { body, .. } if body.length > profile.max_body_bytes => {
                return Ok(false);
            }
            Representation::Delta { delta, .. }
                if delta.length
                    > profile
                        .max_delta_bytes
                        .checked_add(1024)
                        .ok_or_else(|| budget("exact state current image Delta bound"))? =>
            {
                return Ok(false);
            }
            _ => {}
        }
    }
    for exact in &current.exact_profiles {
        if !current
            .required
            .observed()
            .contains_exact(&exact.reference, b)?
        {
            return Ok(false);
        }
        let Some(image) = current.resolved_images.get(&exact.record.id) else {
            return Ok(false);
        };
        let adapter = runtime::adapter(&current.state, exact.record.owner, domains)?;
        if !current_exact_profile(current.reference.project, exact, image, adapter.as_ref(), b)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 只有完整同StateRef和同publisher/registry的二次用途可以借用已完成的state。
/// 初筛不运行validator/reducer；任何Domain材料不可保留时直接走原完整state。
pub(super) fn exact_state_reuse_qualified(
    current: &ValidatedState,
    target: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    if !current.required.has_complete_inventory()
        || current.reference != *target
        || current.publication != *publication
        || current.generation != generation
        || current.domain_registry.len() != domains.len()
        || !current
            .domain_registry
            .iter()
            .zip(domains)
            .all(|(a, c)| Arc::ptr_eq(a, c))
    {
        return Ok(false);
    }
    if !current_resolved_profiles(current, domains, b)? {
        return Ok(false);
    }
    for change in current
        .history
        .iter_undo()
        .chain(current.history.iter_redo())
    {
        let Some(stored) = change.reference_entry() else {
            return Ok(false);
        };
        if !matches!(
            stored.effect,
            Effect::Domain { .. } | Effect::DomainFull { .. }
        ) {
            continue;
        }
        let Some(cause) = current.causes.get(&stored.reference.digest) else {
            return Ok(false);
        };
        if cause.reference != stored.reference {
            return Ok(false);
        }
        let (after_id, after_revision, codec) = match &stored.effect {
            Effect::Domain {
                after,
                after_revision,
                codec,
                ..
            }
            | Effect::DomainFull {
                after,
                after_revision,
                codec,
                ..
            } => (*after, *after_revision, codec),
            _ => return Ok(false),
        };
        let Some(after) = current.resolved_images.get(&after_id) else {
            return Ok(false);
        };
        if after.record.owner != cause.owner
            || after.record.author_revision != after_revision
            || &after.record.codec != codec
        {
            return Ok(false);
        }
        let Some(body) = cause.before_root.working_state() else {
            return Ok(false);
        };
        let adapter = runtime::adapter(&current.state, cause.owner, domains)?;
        let codec = match &stored.effect {
            Effect::Domain { codec, .. } | Effect::DomainFull { codec, .. } => codec,
            _ => return Ok(false),
        };
        if !current_cause_profile(adapter.as_ref(), codec, cause, &stored.effect, b)? {
            return Ok(false);
        }
        metadata(256, b)?;
        let upper = match crate::history::reference_domain_full::scoped_typed_quote(
            body.as_ref(),
            &cause.action,
            stored.request.length,
            b,
            || {
                adapter.typed_action_upper_bound(
                    cause.owner,
                    body.as_ref(),
                    cause.revision,
                    &cause.action,
                    stored.request.length,
                )
            },
        )? {
            Ok(upper) => upper,
            Err(_) => return Ok(false),
        };
        if upper.is_some() {
            if crate::history::reference_domain_full::native_retained_cause_root_upper(
                adapter.as_ref(),
                body.as_ref(),
                &cause.action,
                cause.full,
            )
            .is_none()
            {
                if !adapter.supports_retained_cause_validation()
                    || body.preparation_metrics().is_none()
                {
                    return Ok(false);
                }
            }
        } else if cause.full {
            return Ok(false);
        }
    }
    Ok(true)
}

/// 先对完整已验证材料重新核物理存在/hash，再逐原因重核当前权限及Domain hook。
/// 不复制state/history/Doc/Diff，不接受不同Saved或不同根的近似相等。
pub(super) async fn refresh_exact_state<S: AsyncStorage>(
    storage: &S,
    current: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<bool> {
    let materials = current.required.observed().collect_exact_refs(b)?;
    require(
        materials.iter().any(|r| r == &current.reference),
        "exact state inventory lacks its own root",
    )?;
    #[cfg(test)]
    probe_attempt();
    for reference in &materials {
        codec::read_raw(
            storage,
            reference,
            current.reference.project,
            reference.role,
            b,
        )
        .await?;
    }
    #[cfg(debug_assertions)]
    if std::env::var("CELL_REFERENCE_BUDGET_TRACE").as_deref() == Ok("1") {
        eprintln!("COLD_EXACT_STATE_MATERIALS_VERIFIED");
    }
    // 物理读取可能让Host观察到配置变化；再次核当前全根profile，
    // 不能只依赖鲜读前的资格，更不能只核较小before漏掉较大typed after。
    if !current_resolved_profiles(current, domains, b)? {
        return Ok(false);
    }
    for change in current
        .history
        .iter_undo()
        .chain(current.history.iter_redo())
    {
        let stored = change
            .reference_entry()
            .ok_or_else(|| invalid("exact state cause missing stored entry"))?;
        let codec = match &stored.effect {
            Effect::Domain { codec, .. } | Effect::DomainFull { codec, .. } => Some(codec),
            _ => None,
        };
        if let Some(codec) = codec {
            let cause = current
                .causes
                .get(&stored.reference.digest)
                .ok_or_else(|| invalid("exact state cause unavailable"))?;
            require(
                cause.reference == stored.reference,
                "exact state retained cause identity",
            )?;
            let principal = PrincipalContext::new(cause.principal);
            authorize_entry(&current.state, &principal, change, false)?;
            let adapter = runtime::adapter(&current.state, cause.owner, domains)?;
            if !current_cause_profile(adapter.as_ref(), codec, cause, &stored.effect, b)? {
                return Ok(false);
            }
            let Some(body) = cause.before_root.working_state() else {
                return Ok(false);
            };
            if !crate::history::reference_domain_full::validate_retained_cause(
                adapter.as_ref(),
                cause.owner,
                body.as_ref(),
                cause.revision,
                &cause.action,
                stored.request.length,
                cause
                    .full
                    .then_some(crate::history::reference_domain_full::RetainedFullBounds {
                        codec,
                        output_bytes: cause.output_bytes,
                        paired_diff_bytes: cause.paired_diff_bytes,
                    }),
                b,
            )? {
                return Ok(false);
            }
        } else {
            // 少量非Domain原请求照原codec重解以取得完整principal；不以历史ID猜授权。
            let data: RequestData = codec::read(
                storage,
                &stored.request,
                current.reference.project,
                Role::Request,
                b,
            )
            .await?;
            match data {
                RequestData::Author { value } => {
                    authorize_entry(&current.state, &value.command.principal, change, false)?;
                }
                RequestData::Save { value, .. } => {
                    authorize_entry(&current.state, &value.principal, change, false)?;
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    if std::env::var("CELL_REFERENCE_BUDGET_TRACE").as_deref() == Ok("1") {
        eprintln!("COLD_EXACT_STATE_CURRENT_RULES_VERIFIED");
    }
    Ok(true)
}
