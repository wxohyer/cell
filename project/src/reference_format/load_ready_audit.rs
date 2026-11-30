//! Private proof lifetime for one Ready open. Borrowed old material is
//! conditional until the original load has freshly read and sealed its union.
use super::super::closure::VerifiedRefs;
use super::{entry_reuse::ReadyCause, *};
use crate::reference_format::history_ledger::AppendOnlyReuseMap;

#[cfg(test)]
thread_local! {
    static FINAL_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FINAL_EXPECTED: std::cell::Cell<Option<(BlobId, BlobId)>> =
        const { std::cell::Cell::new(None) };
    static FINAL_RECEIPT: std::cell::Cell<([u64; 6], bool)> =
        const { std::cell::Cell::new(([0; 6], false)) };
}
#[cfg(test)]
struct FinalReadProbe;
#[cfg(test)]
impl FinalReadProbe {
    fn start(audit: &ReadyAudit) -> Self {
        FINAL_READS.with(|active| active.set(true));
        FINAL_RECEIPT.with(|receipt| receipt.set((audit.counters(), false)));
        Self
    }
}
#[cfg(test)]
impl Drop for FinalReadProbe {
    fn drop(&mut self) {
        FINAL_READS.with(|active| active.set(false));
    }
}
#[cfg(test)]
pub(super) fn final_reads_active() -> bool {
    FINAL_READS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn final_receipt() -> ([u64; 6], bool) {
    FINAL_RECEIPT.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn expect_source_receipt(source: BlobId, entry: BlobId) {
    FINAL_EXPECTED.with(|expected| expected.set(Some((source, entry))));
    FINAL_RECEIPT.with(|receipt| receipt.set(([0; 6], false)));
}

#[cfg(test)]
thread_local! {
    static MOVED_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MOVED_VERIFIED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(super) struct MovedReadProbe;
#[cfg(test)]
impl MovedReadProbe {
    pub(super) fn start() -> Self {
        MOVED_READS.with(|active| active.set(true));
        Self
    }
    pub(super) fn verified(&self) {
        MOVED_VERIFIED.with(|count| count.set(count.get() + 1));
    }
}
#[cfg(test)]
impl Drop for MovedReadProbe {
    fn drop(&mut self) {
        MOVED_READS.with(|active| active.set(false));
    }
}
#[cfg(test)]
pub(super) fn moved_reads_active() -> bool {
    MOVED_READS.with(std::cell::Cell::get)
}
#[cfg(test)]
pub(super) fn take_moved_verified() -> u64 {
    MOVED_VERIFIED.with(|count| count.replace(0))
}

pub(super) type RuntimeHistoryTree = db::operation_history::HistoryTree<crate::ProjectChangeSet>;

struct ReadySaved {
    catalog: ObjectRef,
    image: ObjectRef,
    body: ResolvedSaved,
}

struct HistoryMaterial {
    reference: ObjectRef,
    shape: HistoryNode,
    tree: Option<RuntimeHistoryTree>,
}

#[derive(Default)]
struct SeenHistory {
    entries: AppendOnlyReuseMap<BlobId, (u64, u64)>,
    nodes: AppendOnlyReuseMap<BlobId, (u64, u64)>,
    entries_seen: usize,
    nodes_seen: usize,
    epoch: u64,
    accepted: u64,
    open: bool,
    suspended: bool,
}
fn history_seen_work(count: usize) -> u64 {
    // B-tree nodes contain at most eleven keys, and each non-root
    // level increases minimum leaf cardinality by at least five.
    let mut levels = 1;
    let mut leaves = count;
    while leaves >= 5 {
        leaves /= 5;
        levels += 1;
    }
    levels * 11 * (2 * std::mem::size_of::<BlobId>() + std::mem::size_of::<u64>()) as u64
}
impl SeenHistory {
    fn mark(&mut self, key: BlobId, entry: bool, b: &mut Budget) -> Result<bool> {
        let (table, count, limit) = if entry {
            (
                &mut self.entries,
                &mut self.entries_seen,
                HISTORY_COUNT as usize,
            )
        } else {
            (
                &mut self.nodes,
                &mut self.nodes_seen,
                2 * HISTORY_COUNT as usize + 64,
            )
        };
        if *count >= limit {
            return Ok(false);
        }
        b.work(history_seen_work(table.len()))?;
        if let Some((last, previous)) = table.get_mut(&key) {
            if *last == self.epoch {
                return Ok(false);
            }
            *previous = *last;
            *last = self.epoch;
        } else {
            table.insert_new(key, (self.epoch, 0), b)?;
        }
        *count += 1;
        Ok(true)
    }
    fn accepted(&self, key: BlobId, entry: bool, b: &mut Budget) -> Result<bool> {
        if self.accepted == 0 {
            return Ok(false);
        }
        let table = if entry { &self.entries } else { &self.nodes };
        b.work(history_seen_work(table.len()))?;
        Ok(table.get(&key).is_some_and(|(last, previous)| {
            *last == self.accepted || (*last == self.epoch && *previous == self.accepted)
        }))
    }
}

struct DomainStamp {
    adapter: Arc<dyn ProjectDomainAdapter>,
    epoch: Arc<dyn std::any::Any + Send + Sync>,
    profile: crate::ProjectDomainPersistenceDescriptor,
}
impl DomainStamp {
    fn matches(&self) -> bool {
        self.adapter.persistence_descriptor() == Some(self.profile)
            && self.adapter.supports_ready_cold_material_reuse()
            && self.adapter.supports_retained_cause_validation()
            && self
                .adapter
                .cold_ready_rules_epoch()
                .is_some_and(|epoch| Arc::ptr_eq(&epoch, &self.epoch))
    }
}

pub(super) struct ReadyAudit {
    project: db::ProjectId,
    storage: (usize, &'static str),
    budget: usize,
    head: BlobId,
    stamps: Vec<DomainStamp>,
    causes: AppendOnlyReuseMap<(BlobId, BlobId), ReadyCause>,
    source_causes: AppendOnlyReuseMap<(BlobId, BlobId), ReadyCause>,
    history_nodes: AppendOnlyReuseMap<BlobId, HistoryMaterial>,
    initial_images: Option<Arc<BTreeMap<ImageId, ResolvedImage>>>,
    initial_references: AppendOnlyReuseMap<ImageId, ObjectRef>,
    new_images: AppendOnlyReuseMap<(ImageId, BlobId), (ObjectRef, ResolvedImage)>,
    saved: AppendOnlyReuseMap<(BlobId, AssetId, db::AssetRevisionId), ReadySaved>,
    pub(super) indexes: super::super::index::ReadyIndexCache,
    used: bool,
    counts: [u64; 5],
    seen: SeenHistory,
    inventory: Option<(ObjectRef, IndexRoot)>,
    pending_inventory: Option<(ObjectRef, IndexRoot, u64, bool)>,
}
impl ReadyAudit {
    pub(super) fn new<S: AsyncStorage>(
        storage: &S,
        project: db::ProjectId,
        original_head: &[u8],
        domains: &[Arc<dyn ProjectDomainAdapter>],
        b: &mut Budget,
    ) -> Result<Option<Self>> {
        let bytes = (domains.len() as u64)
            .checked_mul((std::mem::size_of::<DomainStamp>() + 64) as u64)
            .and_then(|bytes| bytes.checked_add(std::mem::size_of::<Self>() as u64))
            .ok_or_else(|| budget("Ready domain stamp upper"))?;
        b.work(bytes)?;
        if !domains
            .iter()
            .any(|adapter| adapter.supports_ready_cold_material_reuse())
        {
            return Ok(None);
        }
        b.stage(bytes)?;
        b.resident(bytes)?;
        let mut stamps = Vec::with_capacity(domains.len());
        for adapter in domains {
            if !adapter.supports_ready_cold_material_reuse()
                || !adapter.supports_retained_cause_validation()
            {
                continue;
            }
            crate::domain_preparation::prepare_environment(adapter.as_ref(), b)?;
            let (Some(epoch), Some(profile)) = (
                adapter.cold_ready_rules_epoch(),
                adapter.persistence_descriptor(),
            ) else {
                continue;
            };
            stamps.push(DomainStamp {
                adapter: adapter.clone(),
                epoch,
                profile,
            });
        }
        if stamps.is_empty() {
            return Ok(None);
        }
        b.work(original_head.len() as u64)?;
        Ok(Some(Self {
            project,
            storage: (
                std::ptr::from_ref(storage) as usize,
                std::any::type_name::<S>(),
            ),
            budget: std::ptr::from_ref(b) as usize,
            head: BlobId::for_bytes(original_head),
            stamps,
            causes: Default::default(),
            source_causes: Default::default(),
            history_nodes: Default::default(),
            initial_images: None,
            initial_references: Default::default(),
            new_images: Default::default(),
            saved: Default::default(),
            indexes: Default::default(),
            used: false,
            counts: [0; 5],
            seen: SeenHistory::default(),
            inventory: None,
            pending_inventory: None,
        }))
    }

    pub(super) fn check<S: AsyncStorage>(
        &self,
        storage: &S,
        project: db::ProjectId,
        b: &Budget,
    ) -> Result<()> {
        require(
            self.project == project
                && self.storage
                    == (
                        std::ptr::from_ref(storage) as usize,
                        std::any::type_name::<S>(),
                    )
                && self.budget == std::ptr::from_ref(b) as usize,
            "Ready exact storage/project/budget",
        )
    }

    pub(super) fn permits(
        &self,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work((self.stamps.len() * (std::mem::size_of::<DomainStamp>() + 128)) as u64)?;
        let Some(stamp) = self
            .stamps
            .iter()
            .find(|stamp| Arc::ptr_eq(&stamp.adapter, adapter))
        else {
            return Ok(false);
        };
        require(
            stamp.matches(),
            "Ready current domain/epoch/profile changed",
        )?;
        Ok(true)
    }

    pub(super) fn note_hit(&mut self, kind: usize) {
        self.counts[kind] = self.counts[kind].saturating_add(1);
        self.mark_used();
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(super) fn counters(&self) -> [u64; 6] {
        [
            self.counts[0],
            self.counts[1],
            self.counts[2],
            self.counts[3],
            self.counts[4],
            self.indexes.hits(),
        ]
    }
    pub(super) fn mark_used(&mut self) {
        self.used = true;
    }
    pub(super) fn used(&self) -> bool {
        self.used || self.indexes.used
    }

    pub(super) fn cause(
        &self,
        catalog: &ObjectRef,
        entry: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<&ReadyCause>> {
        let levels = u64::from(usize::BITS - self.causes.len().max(1).leading_zeros()) + 2;
        b.work(levels * 512)?;
        Ok(self
            .causes
            .get(&(catalog.digest, entry.digest))
            .filter(|cause| cause.matches(catalog, entry)))
    }

    pub(super) fn remember_cause(&mut self, receipt: ReadyCause, b: &mut Budget) -> Result<()> {
        let key = receipt.key(self.project)?;
        if let Some(old) = self.causes.get(&key) {
            require(
                old.same_scope(&receipt),
                "Ready carried cause scope changed",
            )?;
        } else {
            self.causes.insert_new(key, receipt, b)?;
        }
        self.note_hit(0);
        Ok(())
    }

    pub(super) fn remember_source_cause(
        &mut self,
        source_state: BlobId,
        receipt: ReadyCause,
        b: &mut Budget,
    ) -> Result<()> {
        let (_, entry) = receipt.key(self.project)?;
        let key = (source_state, entry);
        let levels = u64::from(usize::BITS - self.source_causes.len().max(1).leading_zeros()) + 2;
        b.work(levels * 512)?;
        if let Some(existing) = self.source_causes.get(&key) {
            require(
                existing.same_scope(&receipt),
                "Ready early cause exact scope",
            )?;
        } else {
            self.source_causes.insert_new(key, receipt, b)?;
        }
        Ok(())
    }

    pub(super) fn remember_source_images(
        &mut self,
        source: &ValidatedState,
        b: &mut Budget,
    ) -> Result<()> {
        if self.initial_images.is_none() {
            for (key, reference) in source.images.entries(b)? {
                let id: ImageId = key.parse().map_err(io)?;
                if ready_image_key(id, b, |canonical, _| Ok(canonical == key))? {
                    self.initial_references
                        .insert_new(id, reference.clone(), b)?;
                }
            }
            self.initial_images = Some(source.resolved_images.clone());
            return Ok(());
        }
        for (id, image) in source.resolved_images.iter() {
            let Some(reference) = ready_image_key(*id, b, |key, b| {
                source.images.get(key, b).map(|value| value.cloned())
            })?
            else {
                return Err(invalid("Ready resolved source image index missing"));
            };
            if self.image(*id, &reference, b)?.is_none() {
                self.new_images.insert_new(
                    (*id, reference.digest),
                    (reference, image.clone()),
                    b,
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn image(
        &self,
        id: ImageId,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<&ResolvedImage>> {
        let levels = u64::from(usize::BITS - self.new_images.len().max(1).leading_zeros()) + 2;
        b.work(levels * (std::mem::size_of::<(ImageId, BlobId, ResolvedImage)>() + 64) as u64)?;
        if let Some((stored, image)) = self.new_images.get(&(id, reference.digest)) {
            require(
                stored == reference,
                "Ready retained image complete identity",
            )?;
            return Ok(Some(image));
        }
        let Some(images) = &self.initial_images else {
            return Ok(None);
        };
        let levels = u64::from(usize::BITS - images.len().max(1).leading_zeros()) + 2;
        b.work(levels * (std::mem::size_of::<(ImageId, ObjectRef, ResolvedImage)>() + 64) as u64)?;
        if self.initial_references.get(&id) == Some(reference) {
            Ok(images.get(&id))
        } else {
            Ok(None)
        }
    }

    pub(super) fn saved(
        &mut self,
        catalog: &ObjectRef,
        image_ref: &ObjectRef,
        image: &ResolvedImage,
        selection: &SavedOwner,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<ResolvedSaved>> {
        let levels = u64::from(usize::BITS - self.saved.len().max(1).leading_zeros()) + 2;
        b.work(levels * 768)?;
        let Some(found) = self
            .saved
            .get(&(catalog.digest, selection.owner, selection.revision))
        else {
            return Ok(None);
        };
        if found.catalog != *catalog
            || found.image != *image_ref
            || !same_saved(&found.body.selection, selection)
            || found.body.reference != *reference
            || !found
                .body
                .body
                .working_state()
                .zip(image.body.working_state())
                .is_some_and(|(a, c)| Arc::ptr_eq(a, c))
        {
            return Ok(None);
        }
        let body = found.body.clone();
        self.mark_used();
        Ok(Some(body))
    }

    pub(super) fn remember_saved(
        &mut self,
        catalog: &ObjectRef,
        image: ObjectRef,
        body: &ResolvedSaved,
        b: &mut Budget,
    ) -> Result<()> {
        let key = (
            catalog.digest,
            body.selection.owner,
            body.selection.revision,
        );
        let levels = u64::from(usize::BITS - self.saved.len().max(1).leading_zeros()) + 2;
        b.work(levels * 768)?;
        if !self.saved.contains_key(&key) {
            self.saved.insert_new(
                key,
                ReadySaved {
                    catalog: catalog.clone(),
                    image,
                    body: body.clone(),
                },
                b,
            )?;
        }
        Ok(())
    }

    pub(super) fn history_node(
        &mut self,
        reference: &ObjectRef,
        source: &ValidatedState,
        b: &mut Budget,
    ) -> Result<Option<HistoryNode>> {
        let levels = u64::from(usize::BITS - self.history_nodes.len().max(1).leading_zeros()) + 2;
        b.work(
            levels * (std::mem::size_of::<HistoryNode>() + std::mem::size_of::<ObjectRef>()) as u64,
        )?;
        let Some(material) = self.history_nodes.get(&reference.digest) else {
            return Ok(None);
        };
        require(
            material.reference == *reference,
            "Ready history node complete identity",
        )?;
        if !self.seen.accepted(reference.digest, false, b)?
            && !has_source_fact(source, reference, None, b)?
        {
            return Ok(None);
        }
        let node = material.shape.clone();
        self.note_hit(3);
        Ok(Some(node))
    }

    pub(super) fn remember_history_node(
        &mut self,
        reference: &ObjectRef,
        node: &HistoryNode,
        b: &mut Budget,
    ) -> Result<()> {
        if self.history_nodes.get(&reference.digest).is_none() {
            self.history_nodes.insert_new(
                reference.digest,
                HistoryMaterial {
                    reference: reference.clone(),
                    shape: node.clone(),
                    tree: None,
                },
                b,
            )?;
        }
        Ok(())
    }

    pub(super) fn active(&self) -> bool {
        !self.seen.suspended
    }
    pub(super) fn begin_history(&mut self) -> Result<()> {
        require(
            !self.seen.open && !self.seen.suspended,
            "Ready history repeated state",
        )?;
        self.seen.epoch = self
            .seen
            .epoch
            .checked_add(1)
            .ok_or_else(|| budget("Ready history epoch"))?;
        self.seen.entries_seen = 0;
        self.seen.nodes_seen = 0;
        self.seen.open = true;
        Ok(())
    }
    pub(super) fn begin_inventory(
        &mut self,
        catalog: &ObjectRef,
        index: &IndexRoot,
        same_index: bool,
        b: &mut Budget,
    ) -> Result<bool> {
        b.work((4 * std::mem::size_of::<ObjectRef>() + 256) as u64)?;
        let skip = same_index
            && self
                .inventory
                .as_ref()
                .is_some_and(|(old_catalog, old_index)| {
                    old_catalog == catalog && super::same_index(old_index, index)
                });
        self.pending_inventory = Some((catalog.clone(), index.clone(), self.counts[2], skip));
        if skip {
            self.mark_used();
        }
        Ok(skip)
    }

    pub(super) fn finish_frame(&mut self) {
        if self.seen.open {
            self.inventory =
                self.pending_inventory
                    .take()
                    .and_then(|(catalog, index, hits, skipped)| {
                        (skipped || self.counts[2].checked_sub(hits) == Some(index.count))
                            .then_some((catalog, index))
                    });
            self.seen.accepted = self.seen.epoch;
            self.seen.open = false;
        } else {
            // Losing the contiguous exact source qualification cannot erase
            // earlier final-fresh obligations, but stops all future carries.
            self.seen.suspended = true;
        }
    }
    pub(super) fn mark_history_seen(
        &mut self,
        digest: BlobId,
        entry: bool,
        b: &mut Budget,
    ) -> Result<bool> {
        require(self.seen.open, "Ready history state not begun")?;
        self.seen.mark(digest, entry, b)
    }
    pub(super) fn old_entry_was_active(&self, digest: BlobId, b: &mut Budget) -> Result<bool> {
        self.seen.accepted(digest, true, b)
    }
    pub(super) fn recheck_state_rules(&self, b: &mut Budget) -> Result<()> {
        for stamp in &self.stamps {
            b.work((std::mem::size_of::<DomainStamp>() + 128) as u64)?;
            require(stamp.matches(), "Ready state original rules changed")?;
        }
        Ok(())
    }

    pub(super) fn history_tree(
        &self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<&RuntimeHistoryTree>> {
        let levels = u64::from(usize::BITS - self.history_nodes.len().max(1).leading_zeros()) + 2;
        b.work(
            levels
                * (std::mem::size_of::<HistoryMaterial>() + std::mem::size_of::<ObjectRef>())
                    as u64,
        )?;
        let Some(material) = self.history_nodes.get(&reference.digest) else {
            return Err(invalid("Ready history shape missing before tree reuse"));
        };
        require(
            material.reference == *reference,
            "Ready history tree complete identity",
        )?;
        Ok(material.tree.as_ref())
    }

    pub(super) fn remember_history_tree(
        &mut self,
        reference: &ObjectRef,
        tree: &RuntimeHistoryTree,
        b: &mut Budget,
    ) -> Result<()> {
        let Some(material) = self.history_nodes.get(&reference.digest) else {
            return Err(invalid("Ready history shape missing before tree retention"));
        };
        require(
            material.reference == *reference,
            "Ready retained history tree reference",
        )?;
        self.history_nodes.insert_or_replace(
            reference.digest,
            HistoryMaterial {
                reference: material.reference.clone(),
                shape: material.shape.clone(),
                tree: Some(tree.clone()),
            },
            b,
        )?;
        Ok(())
    }

    pub(super) fn verify_working_profiles(
        &self,
        state: &ProjectResourceState,
        domains: &[Arc<dyn ProjectDomainAdapter>],
        b: &mut Budget,
    ) -> Result<()> {
        for (owner, copy) in &state.working_copies {
            let adapter = runtime::adapter(state, *owner, domains)?;
            if !self.permits(adapter, b)? {
                continue;
            }
            let profile = adapter
                .persistence_descriptor()
                .ok_or_else(|| invalid("Ready final working profile missing"))?;
            let root = copy
                .bytes
                .working_state()
                .ok_or_else(|| invalid("Ready final working state missing"))?;
            b.work((copy.domain.len() + profile.working_schema.len() + 512) as u64)?;
            require(
                root.schema() == profile.working_schema
                    && root.encoded_size_upper_bound() as u64 <= profile.max_body_bytes
                    && copy.bytes.size_upper_bound() as u64 <= profile.max_body_bytes
                    && adapter.borrowed_domain().map_or_else(
                        || adapter.domain().as_str() == copy.domain,
                        |domain| domain == copy.domain,
                    ),
                "Ready final actual working/Saved profile",
            )?;
        }
        Ok(())
    }

    pub(super) async fn seal<S: AsyncStorage>(
        &self,
        storage: &S,
        refs: &VerifiedRefs,
        original_head: &[u8],
        domains: &[Arc<dyn ProjectDomainAdapter>],
        fence: Option<&PublicationFence>,
        b: &mut Budget,
    ) -> Result<()> {
        self.check(storage, refs.project(), b)?;
        b.work(original_head.len() as u64)?;
        require(
            BlobId::for_bytes(original_head) == self.head,
            "Ready original HEAD scope",
        )?;
        let mut obligations = refs.borrow_exact_refs(b)?;
        let sort = (obligations.len() as u64)
            .checked_mul(u64::from(usize::BITS - obligations.len().max(1).leading_zeros()) + 2)
            .and_then(|n| n.checked_mul((2 * std::mem::size_of::<ObjectRef>()) as u64))
            .ok_or_else(|| budget("Ready complete identity order work"))?;
        b.work(sort)?;
        obligations.sort_unstable_by_key(|reference| reference.digest);
        for pair in obligations.windows(2) {
            require(
                pair[0].digest != pair[1].digest || pair[0] == pair[1],
                "Ready conflicting physical object identity",
            )?;
        }
        #[cfg(test)]
        let _final_reads = FinalReadProbe::start(self);
        for reference in &obligations {
            // read_raw checks the role/project and conditional length before
            // hashing the full material; its existing budget charges apply.
            codec::read_raw(storage, reference, self.project, reference.role, b).await?;
        }
        require(
            codec::head_bytes(storage).await?.as_deref() == Some(original_head),
            "HEAD changed during Ready final validation",
        )?;
        for stamp in &self.stamps {
            require(
                domains
                    .iter()
                    .any(|adapter| Arc::ptr_eq(adapter, &stamp.adapter))
                    && stamp.matches(),
                "Ready final current domain/epoch/profile",
            )?;
        }
        for receipt in self.source_causes.values().chain(self.causes.values()) {
            receipt.verify_current(domains, b)?;
            #[cfg(test)]
            FINAL_EXPECTED.with(|expected| {
                if expected
                    .get()
                    .and_then(|key| self.source_causes.get(&key))
                    .is_some_and(|source| std::ptr::eq(source, receipt))
                {
                    FINAL_RECEIPT.with(|final_receipt| {
                        let (hits, _) = final_receipt.get();
                        final_receipt.set((hits, true));
                    });
                }
            });
        }
        if let Some(fence) = fence {
            fence.check(self.project)?;
        }
        Ok(())
    }
}

pub(super) fn has_source_fact(
    source: &ValidatedState,
    reference: &ObjectRef,
    image: Option<(AssetId, ImageId)>,
    b: &mut Budget,
) -> Result<bool> {
    let Some(coverage) = &source.coverage else {
        return Ok(false);
    };
    Ok(coverage.refs().contains_exact(reference, b)?
        && source
            .history_ledger
            .has_exact_complete_fact(reference, image, b)?)
}

pub(super) fn ready_image_key<T>(
    id: ImageId,
    b: &mut Budget,
    use_key: impl FnOnce(&str, &mut Budget) -> Result<T>,
) -> Result<T> {
    const WIDTH: usize = ImageId::PREFIX.len() + 1 + 36;
    b.work((2 * WIDTH + 64) as u64)?;
    let mut key = [0u8; WIDTH];
    let prefix = ImageId::PREFIX.as_bytes();
    key[..prefix.len()].copy_from_slice(prefix);
    key[prefix.len()] = b':';
    id.as_raw()
        .as_uuid()
        .hyphenated()
        .encode_lower(&mut key[prefix.len() + 1..]);
    let key = std::str::from_utf8(&key).map_err(|_| invalid("Ready canonical image key"))?;
    use_key(key, b)
}

#[cfg(test)]
mod seen_tests {
    use super::*;

    #[test]
    fn ready_seen_uses_only_completed_prior_epoch_and_reuses_actual_nodes() {
        let mut history = SeenHistory {
            epoch: 1,
            ..SeenHistory::default()
        };
        let first = BlobId::for_bytes(b"first Ready active Entry");
        let second = BlobId::for_bytes(b"second Ready active Entry");
        let mut budget = Budget::cold();
        assert!(history.mark(first, true, &mut budget).unwrap());
        assert!(!history.mark(first, true, &mut budget).unwrap());
        assert!(!history.accepted(first, true, &mut budget).unwrap());

        history.accepted = 1;
        history.epoch = 2;
        history.entries_seen = 0;
        let before = budget.remaining_allowance();
        assert!(history.mark(first, true, &mut budget).unwrap());
        assert!(history.accepted(first, true, &mut budget).unwrap());
        let after = budget.remaining_allowance();
        assert_eq!(
            (before.stage, before.resident),
            (after.stage, after.resident)
        );

        assert!(history.mark(second, true, &mut budget).unwrap());
        assert!(!history.accepted(second, true, &mut budget).unwrap());
        history.accepted = 2;
        history.epoch = 3;
        history.entries_seen = 0;
        assert!(history.mark(second, true, &mut budget).unwrap());
        history.accepted = 3;
        history.epoch = 4;
        history.entries_seen = 0;
        assert!(history.mark(first, true, &mut budget).unwrap());
        assert!(
            !history.accepted(first, true, &mut budget).unwrap(),
            "trimmed Entry is not the previous accepted member"
        );
    }
}
