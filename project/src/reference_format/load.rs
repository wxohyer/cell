//! Cold, bounded closure validation. Disk ImageIds are lookup keys, never proof
//! of semantic equality. Real registered domain reducers rebuild the endpoints.
use super::closure::{RequiredCollector, VerifiedCoverage, VerifiedRequired};
use super::*;
#[path = "cold_catalog.rs"]
pub(super) mod cold_catalog;
#[path = "load_diff_loan.rs"]
mod diff_loan;
#[path = "load_domain_full.rs"]
mod domain_full;
#[path = "load_entry_reuse.rs"]
mod entry_reuse;
#[path = "load_full_open.rs"]
mod full_open;
#[path = "load_image_record.rs"]
mod image_record;
#[path = "load_saved_baseline.rs"]
mod saved_baseline;
#[path = "load_transition_reuse.rs"]
mod transition_reuse;
#[cfg(test)]
pub(crate) fn cold_reuse_probe() -> (u64, u64, u64) {
    entry_reuse::probe()
}
#[cfg(test)]
pub(crate) fn reset_cold_reuse_probe() {
    entry_reuse::reset_probe();
}
#[cfg(test)]
pub(crate) fn saved_image_reuse_probe() -> u64 {
    entry_reuse::saved_image_probe()
}
#[cfg(test)]
pub(crate) fn reset_saved_image_reuse_probe() {
    entry_reuse::reset_saved_image_probe();
}
#[cfg(test)]
#[path = "load_future_budget_tests.rs"]
mod future_budget_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "load_image_inventory_tests.rs"]
mod image_inventory_tests;
mod results_delta;
#[path = "load_save.rs"]
mod save;
use crate::{ProjectDocumentBytes, ProjectDomainAdapter, ProjectResourceState};
use cell_storage::AsyncStorage;
use db::{AssetId, BlobId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

fn exact_context(
    mut error: crate::ProjectCommandError,
    context: &'static str,
) -> crate::ProjectCommandError {
    error.message.insert_str(0, context);
    error
}

#[derive(Clone)]
struct ResolvedImage {
    record: Arc<Image>,
    body: ProjectDocumentBytes,
    canonical_len: Option<u64>,
    opened_by: Option<Arc<dyn ProjectDomainAdapter>>,
    transition_proof: Option<Arc<transition_reuse::VerifiedDeltaTransition>>,
}
// 只留已完整验证exact表示的opening元数据；不延长独立typed payload生命周期。
struct ExactImageProfile {
    reference: ObjectRef,
    record: Arc<Image>,
    body_upper: u64,
    canonical_len: Option<u64>,
}
#[derive(Clone)]
struct ResolvedSaved {
    selection: SavedOwner,
    reference: ObjectRef,
    body: ProjectDocumentBytes,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ExactCanonicalUse {
    Discard,
    SavedActedProof,
}
struct ExactImageOutcome {
    image: ResolvedImage,
    canonical: Option<SavedCanonicalHandoff>,
}
// Move-only, local to one acted Saved proof. The already paid Vec is never
// cloned or installed in an Image/state cache. Arc clones retain only the exact
// immutable identities that produced these canonical bytes.
struct SavedCanonicalHandoff {
    original: ObjectRef,
    current: ObjectRef,
    body: ProjectDocumentBytes,
    record: Arc<Image>,
    adapter: Arc<dyn ProjectDomainAdapter>,
    bytes: Vec<u8>,
}
// Only the current owned resource-source witness opts into this local capture.
// Every ordinary/cold Images initializer leaves it None.
struct ResourcePinCapture {
    request: crate::history::reference_domain_resource::ResourcePinsRequest,
    value: Option<(
        Vec<crate::ProjectDomainAssetReference>,
        crate::history::reference_pin_closure::PinnedClosure,
    )>,
}
struct Images<'a, S> {
    storage: &'a S,
    project: db::ProjectId,
    state: &'a ProjectResourceState,
    domains: &'a [Arc<dyn ProjectDomainAdapter>],
    index: Option<&'a Index>,
    // 暖查找和Cold整Index/entry reuse互斥；pending仍是本次已捕获对象批。
    warm_images: Option<(
        Box<super::warm_image_lookup::WarmImageLookup>,
        &'a ObjectBatch,
    )>,
    catalogs: Option<cold_catalog::ColdCatalogs>,
    resolved: BTreeMap<ImageId, ResolvedImage>,
    exact: BTreeMap<BlobId, (ObjectRef, ResolvedImage)>,
    saved: BTreeMap<(AssetId, db::AssetRevisionId), ResolvedSaved>,
    ledger: ObjectBatch,
    retained_images: BTreeMap<ImageId, (ObjectRef, u64)>,
    retained_canonical_bytes: u64,
    causes: entry_reuse::RetainedCauses,
    entry_reuse: Option<entry_reuse::EntryReuse<'a>>,
    // 仅独立Save N借同job已验证M的Diff数据；不参与EntryReuse或作者准入。
    diff_source: Option<&'a ValidatedState>,
    pin_capture: Option<ResourcePinCapture>,
    descriptor_roots: crate::history::reference_pin_closure::DescriptorRoots,
    // Lazily prepaid, process-local scope; never borrowed from a prior state.
    transition_scope: Option<Arc<transition_reuse::TransitionScope>>,
}
impl<S: AsyncStorage> Images<'_, S> {
    fn cold_index(&self) -> Result<&Index> {
        require(
            self.warm_images.is_none(),
            "Cold image reuse excludes warm lookup",
        )?;
        self.index
            .ok_or_else(|| invalid("Cold image index missing"))
    }
    async fn image_reference(&self, id: ImageId, b: &mut Budget) -> Result<ObjectRef> {
        if let Some((lookup, pending)) = &self.warm_images {
            require(
                self.index.is_none() && self.entry_reuse.is_none(),
                "warm Images excludes Cold index/reuse",
            )?;
            let key = super::warm_image_lookup::image_key(id, b)?;
            return lookup.lookup_bounded(self.storage, pending, &key, b)?.await;
        }
        if let Some(reuse) = &self.entry_reuse {
            let reference = {
                let key = super::warm_image_lookup::image_key(id, b)?;
                reuse.current_image_reference(self.cold_index()?, &key, b)?
            };
            return reference.ok_or_else(|| invalid("missing image index entry"));
        }
        self.cold_index()?
            .get(&id.to_string(), b)?
            .cloned()
            .ok_or_else(|| invalid("missing image index entry"))
    }
    async fn verify_declared_image(
        &mut self,
        key: &str,
        reference: &ObjectRef,
        catalog: &db::ResourceCatalog,
        b: &mut Budget,
    ) -> Result<()> {
        let id: ImageId = key.parse().map_err(io)?;
        require(
            self.cold_index()?.get(key, b)? == Some(reference),
            "image inventory exact current Index binding",
        )?;
        let already_resolved = if let Some(found) = self.resolved.get(&id) {
            require(
                found.record.id == id
                    && (catalog.assets.contains_key(&found.record.owner)
                        || catalog.retired_assets.contains_key(&found.record.owner)),
                "image index identity/owner",
            )?;
            true
        } else {
            false
        };
        let exact_resolved = if already_resolved {
            // Typed IDs accept alternate UUID spellings. get(id) always uses
            // the canonical key, so the loop's own key alone cannot bind a
            // cached record to this complete Ref. Pay the existing bounded
            // key cost before formatting; other aliases keep the old path.
            let canonical = super::warm_image_lookup::image_key(id, b)?;
            self.cold_index()?.get(&canonical, b)? == Some(reference)
        } else {
            false
        };
        if exact_resolved {
            // This resolver keeps one immutable current Index. Every resolved
            // insertion came from get's exact current mapping, or from an
            // EntryReuse match of that complete Ref followed by fresh reads.
            // get_exact writes a separate map and cannot lend this authority.
            // Keep this scan's real read/length/hash check: only the repeated
            // envelope parse and temporary Image allocation are unnecessary.
            codec::read_raw(self.storage, reference, self.project, Role::Image, b).await?;
            return Ok(());
        }
        let retained_owner = match &self.entry_reuse {
            Some(reuse) => reuse.inventory_owner_hint(self.cold_index()?, key, id, reference, b)?,
            None => None,
        };
        if let Some(owner) = retained_owner {
            // Keep the old scan-before-get I/O order. A current rule changed
            // during this read must still be observed by get's validators.
            // Only the duplicate envelope parse and temporary DTO disappear.
            codec::read_raw(self.storage, reference, self.project, Role::Image, b).await?;
            require(
                catalog.assets.contains_key(&owner) || catalog.retired_assets.contains_key(&owner),
                "image index identity/owner",
            )?;
            // The hint only supplies the owner that the old temporary decode
            // would have returned. get still earns this resolver's current
            // root through its unchanged complete Ref/profile/fresh path.
            self.get(id, owner, b).await?;
            require(
                self.resolved
                    .get(&id)
                    .is_some_and(|found| found.record.id == id && found.record.owner == owner)
                    && self.cold_index()?.get(key, b)? == Some(reference),
                "image inventory resolved exact owner/current Ref",
            )?;
            return Ok(());
        }
        let owner = {
            let image: Image =
                codec::read(self.storage, reference, self.project, Role::Image, b).await?;
            require(
                image.id == id
                    && (catalog.assets.contains_key(&image.owner)
                        || catalog.retired_assets.contains_key(&image.owner)),
                "image index identity/owner",
            )?;
            image.owner
        };
        // Unresolved extra declarations still take the original complete
        // lineage, Domain, dependency and Pin validation path. Drop the scanned
        // temporary record before constructing that independent get future.
        self.get(id, owner, b).await?;
        Ok(())
    }
    async fn canonical_bytes(
        &self,
        owner: AssetId,
        body: &ProjectDocumentBytes,
        b: &mut Budget,
    ) -> Result<Vec<u8>> {
        let adapter = runtime::adapter(self.state, owner, self.domains)?;
        crate::history::reference_resource_save::canonical_typed_body(
            adapter.as_ref(),
            owner,
            body,
            b,
        )
    }
    /// 原ref独立解表示，决不把历史表示覆盖currentIndex的唯一virtual image。
    async fn get_exact(
        &mut self,
        reference: &ObjectRef,
        id: ImageId,
        owner: AssetId,
        b: &mut Budget,
    ) -> Result<ResolvedImage> {
        Ok(self
            .get_exact_outcome(reference, id, owner, ExactCanonicalUse::Discard, b)
            .await?
            .image)
    }

    async fn get_exact_outcome(
        &mut self,
        reference: &ObjectRef,
        id: ImageId,
        owner: AssetId,
        canonical_use: ExactCanonicalUse,
        b: &mut Budget,
    ) -> Result<ExactImageOutcome> {
        reference.check(self.project, Role::Image)?;
        let current_ref = self.image_reference(id, b).await?;
        let current = self.get(id, owner, b).await?;
        if current_ref == *reference {
            return Ok(ExactImageOutcome {
                image: current,
                canonical: None,
            });
        }
        if let Some((actual, found)) = self.exact.get(&reference.digest) {
            require(
                actual == reference
                    && found.record.id == id
                    && found.record.owner == owner
                    && found.record.author_revision == current.record.author_revision
                    && found.record.codec == current.record.codec
                    && found.record.auxiliary == current.record.auxiliary
                    && found.record.pinned_content == current.record.pinned_content,
                "exact image cached full identity",
            )?;
            return Ok(ExactImageOutcome {
                image: found.clone(),
                canonical: None,
            });
        }
        let record: Image =
            codec::read(self.storage, reference, self.project, Role::Image, b).await?;
        require(
            record.id == id
                && record.owner == owner
                && record.author_revision == current.record.author_revision
                && record.codec == current.record.codec
                && record.auxiliary == current.record.auxiliary
                && record.pinned_content == current.record.pinned_content,
            "exact historical representation identity",
        )?;
        let adapter = runtime::adapter(self.state, owner, self.domains)?;
        let maximum = adapter
            .persistence_descriptor()
            .ok_or_else(|| invalid("exact image domain missing"))?
            .max_body_bytes;
        let body = match &record.representation {
            Representation::Full {
                body,
                semantic_digest,
            } => {
                require(body.length <= maximum, "exact Full body bound")?;
                b.resident(body.length)?;
                let bytes =
                    codec::read_raw(self.storage, body, self.project, Role::RawBody, b).await?;
                crate::domain_preparation::with_open_budget(
                    adapter.as_ref(),
                    owner,
                    bytes,
                    b,
                    |b, bytes, bounded| {
                        adapter.validate_document(&bytes)?;
                        if !bounded {
                            let upper = (bytes.len() as u64)
                                .checked_mul(16)
                                .and_then(|n| n.checked_add(65536))
                                .ok_or_else(|| budget("exact Full typed upper"))?;
                            b.work(upper)?;
                            b.stage(upper)?;
                            b.resident(upper)?;
                        }
                        let typed = adapter
                            .open_working_state(owner, &bytes)?
                            .ok_or_else(|| invalid("exact Full typed root unavailable"))?;
                        require(
                            typed.schema() == record.codec.working_schema,
                            "exact Full codec/topology",
                        )?;
                        crate::history::reference_dependencies::validate_known(
                            &self.state.catalog,
                            typed.referenced_assets(),
                            b,
                        )?;
                        let metrics = typed.preparation_metrics();
                        let value = ProjectDocumentBytes::with_baseline(typed, bytes);
                        // 原 async canonical_bytes 是同一纯 helper 的薄委托；scope 内不 await。
                        let canonical =
                            crate::history::reference_resource_save::canonical_typed_body(
                                adapter.as_ref(),
                                owner,
                                &value,
                                b,
                            )?;
                        require(
                            BlobId::for_bytes(&canonical) == *semantic_digest,
                            "exact Full semantic digest",
                        )?;
                        Ok((value, metrics))
                    },
                )?
            }
            Representation::Delta {
                base,
                delta,
                reverse,
            } => {
                require(*base != id, "exact historical self lineage")?;
                let previous = self.get(*base, owner, b).await?;
                descriptor_matches(&previous.record.codec, &record.codec)?;
                let delta_limit = adapter
                    .persistence_descriptor()
                    .ok_or_else(|| invalid("exact delta descriptor absent"))?
                    .max_delta_bytes
                    .checked_add(1024)
                    .ok_or_else(|| budget("exact delta envelope upper"))?;
                require(
                    delta.length <= delta_limit,
                    "exact historical delta envelope bound",
                )?;
                let value: serde_json::Value =
                    codec::read(self.storage, delta, self.project, Role::Delta, b).await?;
                let root = previous
                    .body
                    .working_state()
                    .ok_or_else(|| invalid("exact delta typed base absent"))?;
                let next = crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                    root.as_ref(),
                    &value,
                    *reverse,
                    delta.length,
                    b,
                    || adapter.validate_persisted_delta(owner, &record.codec.working_schema, &value).map(|_| ()),
                )?;
                require(
                    next.schema() == record.codec.working_schema
                        && next.referenced_assets() == root.referenced_assets(),
                    "exact historical delta topology",
                )?;
                ProjectDocumentBytes::from_working_state(next)
            }
        };
        let old = self.canonical_bytes(owner, &body, b).await?;
        let now = self.canonical_bytes(owner, &current.body, b).await?;
        require(
            old == now,
            "exact historical/current image canonical equivalence",
        )?;
        self.ledger.ledger_explicit_image_object(reference, &record);
        let found = ResolvedImage {
            record: image_record::retain(record, b)?,
            body,
            canonical_len: Some(old.len() as u64),
            opened_by: None,
            transition_proof: None,
        };
        let metadata = (4 * std::mem::size_of::<(ObjectRef, ResolvedImage)>()) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        self.exact
            .insert(reference.digest, (reference.clone(), found.clone()));
        let qualified = if canonical_use == ExactCanonicalUse::SavedActedProof
            && self.warm_images.is_none()
            && matches!(&found.record.representation, Representation::Delta { .. })
            && matches!(&current.record.representation, Representation::Full { .. })
            && found.record.auxiliary.is_empty()
            && found.record.pinned_content.is_empty()
            && found
                .body
                .working_state()
                .is_some_and(|root| root.referenced_assets().is_empty())
        {
            match (&self.entry_reuse, self.index) {
                (Some(reuse), Some(index)) => reuse.saved_canonical_target_is_current(
                    index,
                    self.state,
                    self.domains,
                    &current_ref,
                    &current,
                    b,
                )?,
                _ => false,
            }
        } else {
            false
        };
        let canonical = if qualified {
            let metadata = (std::mem::size_of::<SavedCanonicalHandoff>() + 64) as u64;
            b.work(metadata)?;
            b.stage(metadata)?;
            b.resident(metadata)?;
            Some(SavedCanonicalHandoff {
                original: reference.clone(),
                current: current_ref,
                body: found.body.clone(),
                record: found.record.clone(),
                adapter: adapter.clone(),
                bytes: old,
            })
        } else {
            None
        };
        Ok(ExactImageOutcome {
            image: found,
            canonical,
        })
    }

    fn consume_saved_canonical(
        &self,
        handoff: SavedCanonicalHandoff,
        original: &ObjectRef,
        exact: &ResolvedImage,
        b: &mut Budget,
    ) -> Result<Vec<u8>> {
        b.work((std::mem::size_of::<SavedCanonicalHandoff>() + 128) as u64)?;
        let levels =
            u64::from(usize::BITS - self.resolved.len().max(1).leading_zeros()) + 2;
        b.work(
            levels
                * (std::mem::size_of::<ImageId>() + std::mem::size_of::<ResolvedImage>()) as u64,
        )?;
        let adapter = runtime::adapter(self.state, exact.record.owner, self.domains)?;
        require(
            self.warm_images.is_none()
                && handoff.original == *original
                && Arc::ptr_eq(&handoff.record, &exact.record)
                && handoff.body.ptr_eq(&exact.body)
                && handoff.body.root_identity() == exact.body.root_identity()
                && Arc::ptr_eq(&handoff.adapter, adapter),
            "Saved canonical handoff exact source/body/adapter",
        )?;
        let current = self
            .resolved
            .get(&exact.record.id)
            .ok_or_else(|| invalid("Saved canonical current Image missing"))?;
        let qualified = match (&self.entry_reuse, self.index) {
            (Some(reuse), Some(index)) => reuse.saved_canonical_target_is_current(
                index,
                self.state,
                self.domains,
                &handoff.current,
                current,
                b,
            )?,
            _ => false,
        };
        require(qualified, "Saved canonical current reuse rules changed")?;
        let descriptor = adapter
            .persistence_descriptor()
            .ok_or_else(|| invalid("Saved canonical descriptor missing"))?;
        let typed = exact
            .body
            .working_state()
            .ok_or_else(|| invalid("Saved canonical typed source missing"))?;
        let bound = exact
            .body
            .size_upper_bound()
            .max(typed.encoded_size_upper_bound()) as u64;
        let capacity = bound
            .checked_mul(2)
            .and_then(|n| n.checked_add(128))
            .ok_or_else(|| budget("Saved canonical capacity upper"))?;
        require(
            typed.schema() == descriptor.working_schema
                && exact.body.is_materialized()
                && typed.referenced_assets().is_empty()
                && bound <= descriptor.max_body_bytes
                && !handoff.bytes.is_empty()
                && handoff.bytes.len() as u64 <= bound
                && handoff.bytes.capacity() as u64 <= capacity,
            "Saved canonical current source/output profile",
        )?;
        let represented = match &exact.record.representation {
            Representation::Full { body, .. } => body.length <= descriptor.max_body_bytes,
            Representation::Delta { delta, .. } => descriptor
                .max_delta_bytes
                .checked_add(1024)
                .is_some_and(|limit| delta.length <= limit),
        };
        require(
            represented,
            "Saved canonical current exact representation bound",
        )?;
        // The following original source==fresh comparison still reads both
        // slices. Pay that real work without a second encoder/output allocation.
        b.work(
            (handoff.bytes.len() as u64)
                .checked_mul(2)
                .ok_or_else(|| budget("Saved canonical fresh comparison work"))?,
        )?;
        Ok(handoff.bytes)
    }

    async fn verify_saved_body_proof(
        &mut self,
        proof: &SavedBodyProof,
        original_ref: &ObjectRef,
        author: &AuthorOwner,
        selected: &SavedOwner,
        b: &mut Budget,
    ) -> Result<()> {
        require(
            proof.target.owner == author.owner
                && proof.target.image == author.image
                && proof.target.reference == *original_ref
                && same_saved(&proof.selection, selected)
                && proof.content.blob_role == "content"
                && proof.content.owner == author.owner
                && proof.content.revision == Some(selected.revision),
            "acted body proof exact original target/chooser",
        )?;
        let record = self
            .state
            .catalog
            .revisions
            .get(&selected.revision)
            .ok_or_else(|| invalid("acted body real immutable revision missing"))?;
        let raw = saved_content_reference(self.project, selected, record, b)?;
        require(
            raw == proof.content.content,
            "acted body exact content ownership",
        )?;
        let outcome = self
            .get_exact_outcome(
                original_ref,
                author.image,
                author.owner,
                ExactCanonicalUse::SavedActedProof,
                b,
            )
            .await?;
        let exact = outcome.image;
        require(
            exact.record.author_revision == author.revision,
            "acted body original author revision",
        )?;
        self.saved_content(selected, b).await?;
        let source = match outcome.canonical {
            Some(handoff) => self.consume_saved_canonical(handoff, original_ref, &exact, b)?,
            None => self.canonical_bytes(author.owner, &exact.body, b).await?,
        };
        let actual = super::resource_archive::read_mixed_raw(
            self.storage,
            &ObjectBatch::default(),
            &raw,
            self.project,
            b,
        )
        .await?;
        require(
            source == actual,
            "acted body original exact image/immutable content canonical bytes",
        )?;
        self.ledger
            .ledger_explicit_image_object(original_ref, &exact.record);
        self.ledger.ledger_leaf(&raw);
        Ok(())
    }

    async fn hydrate_archive(
        &mut self,
        reference: &ObjectRef,
        catalog: &db::ResourceCatalog,
        b: &mut Budget,
    ) -> Result<(Arc<ResourceArchive>, Vec<crate::ProjectResourceTombstone>)> {
        let archive = super::resource_archive::read_metadata(
            self.storage,
            self.project,
            reference,
            catalog,
            b,
        )
        .await?;
        let mut bodies = BTreeMap::new();
        for entry in &archive.entries {
            for archived in &entry.owners {
                let image = self
                    .get_exact(
                        &archived.image,
                        archived.author.image,
                        archived.author.owner,
                        b,
                    )
                    .await?;
                require(
                    image.record.id == archived.author.image
                        && image.record.owner == archived.author.owner
                        && image.record.author_revision == archived.author.revision
                        && image.record.codec == archived.codec,
                    "archive typed image owner/revision/codec",
                )?;
                if let Some((old, _)) = self.retained_images.get(&image.record.id) {
                    let _ = old; // complete different representation already independently verified equivalent by get_exact.
                } else {
                    let length = if let Some(length) = image.canonical_len {
                        length
                    } else {
                        self.canonical_bytes(archived.author.owner, &image.body, b)
                            .await?
                            .len() as u64
                    };
                    let total = self
                        .retained_canonical_bytes
                        .checked_add(length)
                        .ok_or_else(|| budget("retained canonical sum overflow"))?;
                    require(
                        total <= HISTORY_BYTES,
                        "retained canonical image byte sum limit",
                    )?;
                    let meta = (4 * std::mem::size_of::<(ImageId, ObjectRef, u64)>()) as u64;
                    b.work(meta)?;
                    b.stage(meta)?;
                    b.resident(meta)?;
                    self.retained_images
                        .insert(image.record.id, (archived.image.clone(), length));
                    self.retained_canonical_bytes = total;
                }
                bodies.insert((archived.author.owner, archived.author.image), image.body);
            }
        }
        let tombstones = super::resource_archive::hydrate_verified(&archive, &bodies, b)?;
        self.ledger.ledger_archive(reference, &archive)?;
        Ok((Arc::new(archive), tombstones))
    }
    async fn saved_content(
        &mut self,
        selection: &SavedOwner,
        b: &mut Budget,
    ) -> Result<ResolvedSaved> {
        let record = self
            .state
            .catalog
            .revisions
            .get(&selection.revision)
            .ok_or_else(|| invalid("Saved exact revision missing"))?;
        require(
            record.created_at == selection.updated_at,
            "Saved slot preserves immutable revision time",
        )?;
        let reference = saved_content_reference(self.project, selection, record, b)?;
        if let Some(found) = self.saved.get(&(selection.owner, selection.revision)) {
            require(
                same_saved(&found.selection, selection) && found.reference == reference,
                "Saved anchor cache exact identity",
            )?;
            return Ok(found.clone());
        }
        let auxiliary = crate::history::reference_dependencies::auxiliary(&record.blobs, b)?;
        // Image完整领域语义继续由原resolver验证；它不提供Saved字节地址。
        let image = self.get(selection.image, selection.owner, b).await?;
        let domain = runtime::adapter(self.state, selection.owner, self.domains)?;
        require(
            auxiliary == image.record.auxiliary,
            "Saved exact complete auxiliary roles",
        )?;
        verify_saved_image(
            self.project,
            selection,
            &reference,
            &image.record,
            domain.as_ref(),
            b,
        )?;
        // Keep only this allocation-free decision across the fresh read. The
        // synchronous helper rechecks the exact Full baseline before borrowing.
        let borrow_baseline = self.warm_images.is_none()
            && self.index.is_some()
            && saved_baseline::can_borrow(&image, &reference, b)?;
        let metadata = (12 * std::mem::size_of::<((AssetId, db::AssetRevisionId), ResolvedSaved)>()
            + 128) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        let retained = if borrow_baseline {
            metadata
        } else {
            reference
                .length
                .checked_add(metadata)
                .ok_or_else(|| budget("Saved anchor retained overflow"))?
        };
        b.resident(retained)?;
        let bytes =
            codec::read_raw(self.storage, &reference, self.project, Role::RawBody, b).await?;
        // 完整RawBody哈希与已验证canonical语义digest相同，复用同一typed语义root；
        // baseline确切采用此revision的实际content，不重编码或借当前表示取地址。
        let body = saved_baseline::finish(&image, &reference, bytes, borrow_baseline, b)?;
        let resolved = ResolvedSaved {
            selection: selection.clone(),
            reference: reference.clone(),
            body,
        };
        self.ledger.ledger_leaf(&reference);
        self.saved
            .insert((selection.owner, selection.revision), resolved.clone());
        Ok(resolved)
    }
    async fn verify_resolved_pins(&mut self, image: &ResolvedImage, b: &mut Budget) -> Result<()> {
        let root = image
            .body
            .working_state()
            .ok_or_else(|| invalid("pinned source typed root missing"))?;
        let cache = if self.warm_images.is_none() && self.index.is_some() {
            Some(&mut self.descriptor_roots)
        } else {
            None
        };
        let expected = crate::history::reference_pin_closure::resolve_with_roots(
            self.storage,
            &ObjectBatch::default(),
            self.state,
            self.domains,
            root.referenced_assets(),
            None,
            b,
            cache,
        )
        .await?;
        require(
            expected.blobs == image.record.pinned_content,
            "Image complete exact pinned content closure",
        )?;
        for blob in &expected.blobs {
            let reference = ObjectRef {
                role: Role::RawBody,
                version: VERSION,
                project: self.project,
                digest: blob.blob,
                length: blob.len,
            };
            let _ = super::resource_archive::read_mixed_raw(
                self.storage,
                &ObjectBatch::default(),
                &reference,
                self.project,
                b,
            )
            .await?;
        }
        if let Some(capture) = self
            .pin_capture
            .as_mut()
            .filter(|capture| capture.request.owner == image.record.owner)
        {
            let roots = root.referenced_assets();
            let native = roots
                .iter()
                .try_fold(
                    std::mem::size_of::<ResourcePinCapture>() as u64,
                    |sum, reference| {
                        let text = match &reference.expected_kind {
                            Some(db::AssetKind::Custom(kind)) => kind.len() as u64,
                            _ => 0,
                        };
                        sum.checked_add(
                            (4 * std::mem::size_of::<crate::ProjectDomainAssetReference>() + 128)
                                as u64,
                        )?
                        .checked_add(text.checked_mul(2)?)
                    },
                )
                .ok_or_else(|| budget("resource pin capture metadata"))?;
            b.work(native)?;
            b.stage(native)?;
            b.resident(native)?;
            capture.value = Some((roots.to_vec(), expected));
        }
        Ok(())
    }
    async fn get(&mut self, id: ImageId, owner: AssetId, b: &mut Budget) -> Result<ResolvedImage> {
        if let Some(found) = self.resolved.get(&id) {
            require(found.record.owner == owner, "image cache owner")?;
            return Ok(found.clone());
        }
        let mut at = id;
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        loop {
            require(
                seen.insert(at) && chain.len() < 4096,
                "image cycle/lineage budget",
            )?;
            if self.resolved.contains_key(&at) {
                break;
            }
            if let Some(retained) = self.try_reuse_image(at, owner, b).await? {
                self.resolved.insert(at, retained);
                break;
            }
            let reference = self.image_reference(at, b).await?;
            let image: Image =
                codec::read(self.storage, &reference, self.project, Role::Image, b).await?;
            self.ledger.ledger_image(&reference, &image);
            require(
                image.id == at && image.owner == owner,
                "image exact owner/key",
            )?;
            let adapter = runtime::adapter(self.state, owner, self.domains)?;
            descriptor_matches(&runtime::descriptor(adapter.as_ref())?, &image.codec)?;
            match &image.representation {
                Representation::Full {
                    body,
                    semantic_digest,
                } => {
                    let limits = adapter
                        .persistence_descriptor()
                        .ok_or_else(|| invalid("domain descriptor"))?;
                    require(
                        body.length <= limits.max_body_bytes,
                        "domain full body budget",
                    )?;
                    let bytes =
                        codec::read_raw(self.storage, body, self.project, Role::RawBody, b).await?;
                    let kind = &self
                        .state
                        .catalog
                        .assets
                        .get(&owner)
                        .or_else(|| self.state.catalog.retired_assets.get(&owner))
                        .ok_or_else(|| invalid("auxiliary image owner missing"))?
                        .kind;
                    super::saved_anchor::verify_auxiliary(
                        self.storage,
                        &ObjectBatch::default(),
                        self.project,
                        owner,
                        None,
                        kind,
                        &bytes,
                        &image.auxiliary,
                        adapter.as_ref(),
                        b,
                    )
                    .await?;
                    if let Some((body_value, canonical_len)) = self.retained_full_open(
                        owner,
                        &image.codec,
                        body,
                        *semantic_digest,
                        &bytes,
                        adapter,
                        b,
                    )? {
                        let found = ResolvedImage {
                            record: image_record::retain(image, b)?,
                            body: body_value,
                            canonical_len: Some(canonical_len),
                            opened_by: Some(adapter.clone()),
                            transition_proof: None,
                        };
                        self.verify_resolved_pins(&found, b).await?;
                        self.resolved.insert(at, found);
                        break;
                    }
                    let (body_value, canonical_len) = crate::domain_preparation::with_open_budget(
                        adapter.as_ref(),
                        owner,
                        bytes,
                        b,
                        |b, bytes, _bounded| {
                            adapter.validate_document(&bytes)?;
                            b.work(bytes.len() as u64)?;
                            let canonical = adapter.canonical_image_bytes(owner, &bytes)?;
                            require(
                                canonical.len() as u64 <= limits.max_body_bytes,
                                "canonical body budget",
                            )?;
                            b.work(canonical.len() as u64)?;
                            require(
                                BlobId::for_bytes(&canonical) == *semantic_digest,
                                "full semantic image digest",
                            )?;
                            let reducer = adapter
                                .open_working_state(owner, &bytes)?
                                .ok_or_else(|| invalid("persistent domain reducer missing"))?;
                            require(
                                reducer.schema() == image.codec.working_schema,
                                "unsupported typed source topology",
                            )?;
                            let metrics = reducer.preparation_metrics();
                            Ok((
                                (
                                    ProjectDocumentBytes::with_baseline(reducer, bytes),
                                    canonical.len() as u64,
                                ),
                                metrics,
                            ))
                        },
                    )?;
                    let opened_by = if self.index.is_some() && self.warm_images.is_none() {
                        let metadata =
                            (std::mem::size_of::<Arc<dyn ProjectDomainAdapter>>() + 32) as u64;
                        b.work(metadata)?;
                        b.stage(metadata)?;
                        b.resident(metadata)?;
                        Some(adapter.clone())
                    } else {
                        None
                    };
                    let found = ResolvedImage {
                        record: image_record::retain(image, b)?,
                        body: body_value,
                        canonical_len: Some(canonical_len),
                        opened_by,
                        transition_proof: None,
                    };
                    self.verify_resolved_pins(&found, b).await?;
                    self.resolved.insert(at, found);
                    break;
                }
                Representation::Delta { base, .. } => {
                    let next = *base;
                    chain.push((at, image));
                    at = next;
                }
            }
        }
        while let Some((id, image)) = chain.pop() {
            let Representation::Delta {
                base,
                delta,
                reverse,
            } = &image.representation
            else {
                return Err(invalid("image chain tag"));
            };
            let base = self
                .resolved
                .get(base)
                .ok_or_else(|| invalid("image base unresolved"))?;
            require(
                base.record.owner == owner
                    && base.record.auxiliary == image.auxiliary
                    && base.record.pinned_content == image.pinned_content,
                "delta base owner and complete auxiliary identity",
            )?;
            descriptor_matches(&base.record.codec, &image.codec)?;
            let adapter = runtime::adapter(self.state, owner, self.domains)?;
            let limits = adapter
                .persistence_descriptor()
                .ok_or_else(|| invalid("domain descriptor"))?;
            require(
                delta.length <= limits.max_delta_bytes + 1024,
                "delta envelope bound",
            )?;
            let value: serde_json::Value =
                codec::read(self.storage, delta, self.project, Role::Delta, b).await?;
            let reducer = base
                .body
                .working_state()
                .ok_or_else(|| invalid("image base reducer"))?;
            let next = crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                reducer.as_ref(),
                &value,
                *reverse,
                delta.length,
                b,
                || adapter.validate_persisted_delta(owner, &image.codec.working_schema, &value).map(|_| ()),
            )?;
            require(
                next.schema() == image.codec.working_schema
                    && next.referenced_assets() == reducer.referenced_assets(),
                "delta result codec/topology",
            )?;
            let transition_proof = transition_reuse::VerifiedDeltaTransition::capture(
                &mut self.transition_scope,
                self.warm_images.is_none() && self.entry_reuse.is_none(),
                adapter,
                &image,
                reducer,
                &next,
                b,
            )?;
            // No full-byte encoding for each delta. The actual deterministic
            // reducer's exact-old-value checks derive this endpoint from its
            // verified base; entry validation below independently re-prepares
            // the original action and checks its entire paired semantic Diff.
            self.resolved.insert(
                id,
                ResolvedImage {
                    record: image_record::retain(image, b)?,
                    body: ProjectDocumentBytes::from_working_state(next),
                    canonical_len: None,
                    opened_by: None,
                    transition_proof,
                },
            );
        }
        let result = self
            .resolved
            .get(&id)
            .ok_or_else(|| invalid("image resolution incomplete"))?;
        require(result.record.owner == owner, "resolved image owner")?;
        Ok(result.clone())
    }
}

pub(crate) async fn verify_resource_archive_context<S: AsyncStorage>(
    storage: &S,
    pending: &ObjectBatch,
    project: db::ProjectId,
    source: &ObjectRef,
    header: &StateRoot,
    catalog: &db::ResourceCatalog,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    related_images: &[IndexMembership],
    warm_images: Box<super::warm_image_lookup::WarmImageLookup>,
    capture: Option<crate::history::reference_domain_resource::ResourcePinsRequest>,
    b: &mut Budget,
) -> Result<(
    ObjectBatch,
    Option<crate::history::reference_domain_resource::VerifiedResourcePins>,
)> {
    codec::expected_reference(project, Role::Catalog, catalog, &header.catalog, b)
        .map_err(|error| exact_context(error, "cold load.rs original L520: "))?;
    warm_images.matches_source(project, source, &header.images)?;
    let view = super::resource_archive::PendingObjects { storage, pending };
    let (folders, _) = read_folders(&view, project, header.folders.as_ref(), catalog, b).await?;
    crate::history::reference_settings::reserve_catalog_copy(catalog, 1, b)?;
    let context = ProjectResourceState {
        catalog: catalog.clone(),
        folders: folders.folders,
        tombstones: Vec::new(),
        entrypoints: BTreeMap::new(),
        working_copies: BTreeMap::new(),
    };
    // context仅作已核known owner的域lookup；完整source档案由下面真hydrate，不将它冒充作者state。
    let mut images = Images {
        storage: &view,
        project,
        state: &context,
        domains,
        index: None,
        warm_images: Some((warm_images, pending)),
        catalogs: None,
        resolved: BTreeMap::new(),
        exact: BTreeMap::new(),
        saved: BTreeMap::new(),
        ledger: ObjectBatch::default(),
        retained_images: BTreeMap::new(),
        retained_canonical_bytes: 0,
        causes: Default::default(),
        entry_reuse: None,
        pin_capture: capture.map(|request| ResourcePinCapture {
            request,
            value: None,
        }),
        descriptor_roots: Default::default(),
        transition_scope: None,
        diff_source: None,
    };
    let related = save_witness::verify_related_metadata(
        storage,
        pending,
        project,
        header,
        catalog,
        related_images,
        b,
    )
    .await?;
    let mut verified_pins = None;
    for (id, (reference, image)) in related {
        let found = images.get_exact(&reference, id, image.owner, b).await?;
        if let Some(capture) = images
            .pin_capture
            .as_mut()
            .filter(|capture| capture.request.image == id)
        {
            require(
                found.record.owner == capture.request.owner
                    && found.record.author_revision == capture.request.revision,
                "resource pin capture exact owner image revision",
            )?;
            if let Some((roots, closure)) = capture.value.take() {
                require(
                    found
                        .body
                        .working_state()
                        .is_some_and(|root| root.referenced_assets() == roots.as_slice())
                        && closure.blobs == found.record.pinned_content,
                    "resource pin capture exact resolved roots/content",
                )?;
                let metadata = std::mem::size_of::<
                    crate::history::reference_domain_resource::VerifiedResourcePins,
                >() as u64;
                b.work(metadata)?;
                b.stage(metadata)?;
                b.resident(metadata)?;
                verified_pins = Some(
                    crate::history::reference_domain_resource::VerifiedResourcePins::new(
                        capture.request,
                        source.clone(),
                        header.catalog.clone(),
                        image_record::clone_owned(found.record.as_ref(), b)?,
                        roots,
                        closure,
                    ),
                );
            }
        }
    }
    images.pin_capture = None;
    images.hydrate_archive(&header.archive, catalog, b).await?;
    let selected: db::ResourceCatalog = codec::read(
        &view,
        &header.selected_resource_catalog,
        project,
        Role::Catalog,
        b,
    )
    .await?;
    let layer =
        crate::history::reference_resources::project_resource_metadata(catalog, &selected, b)?;
    images
        .hydrate_archive(&header.selected_archive, layer.as_ref(), b)
        .await?;
    Ok((images.ledger, verified_pins))
}

pub(crate) struct Loaded {
    pub state: ProjectResourceState,
    pub published: ProjectResourceState,
    pub revision: crate::ProjectRevision,
    pub settings: db::ProjectSettings,
    pub cursor: crate::ProjectEditCursor,
    pub saved_through: crate::ProjectEditCursor,
    pub history: db::OperationHistory<crate::ProjectChangeSet>,
    pub runtime: Runtime,
    pub receipts: Vec<(
        crate::ProjectSessionEditRequest,
        crate::ProjectSessionEditResult,
    )>,
}

impl<S: AsyncStorage> Images<'_, S> {
    async fn entry(
        &mut self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let entry: Entry =
            codec::read(self.storage, reference, self.project, Role::HistoryEntry, b).await?;
        require(
            entry.label.len() <= 4096 && entry.charge > 0 && entry.charge <= HISTORY_BYTES,
            "history entry bounds",
        )?;
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid(
                "unproven composite origin is outside scalar profile",
            ));
        };
        let request_data: RequestData =
            codec::read(self.storage, request, self.project, Role::Request, b).await?;
        let effect: Effect =
            codec::read(self.storage, &entry.effect, self.project, Role::Effect, b).await?;
        self.ledger.ledger_entry(reference, &entry, &effect);
        if matches!(effect, Effect::ResourceTopology { .. }) {
            return boxed_cold_state_future(b, |b| {
                self.topology_entry(reference, entry, effect, request_data, b)
            })?
            .await;
        }
        if matches!(effect, Effect::SavedSelection { .. }) {
            // SavedSelection owns a complete source/physical/archive proof.
            // Only actual Saved entries create and prepay its separate future;
            // ordinary Domain entries no longer embed this unused child state.
            return boxed_cold_state_future(b, |b| {
                self.saved_entry(reference, entry, effect, request_data, b)
            })?
            .await;
        }
        let RequestData::Author { value: original } = request_data else {
            return Err(invalid("expected original author request"));
        };
        require(
            !original.command.dry_run && original.command.merge_key.is_none(),
            "entry original command flags",
        )?;
        let mut path_catalogs = None;
        let mut change = match &effect {
            Effect::Domain {
                owner,
                before,
                after,
                before_revision,
                after_revision,
                saved_image_at_creation,
                source: original_source,
                codec,
                delta,
                forward_diff,
                reverse_diff,
            } => {
                let crate::ProjectCommand::ApplySemanticAction {
                    asset,
                    request: action,
                } = &original.command.command
                else {
                    return Err(invalid("effect original command kind"));
                };
                require(
                    asset == owner
                        && before != after
                        && after_revision.checked_sub(1) == Some(*before_revision),
                    "entry endpoints/revision/owner",
                )?;
                let adapter = runtime::adapter(self.state, *owner, self.domains)?.clone();
                let limits = adapter
                    .persistence_descriptor()
                    .ok_or_else(|| invalid("domain descriptor"))?;
                require(
                    limits.operations.contains(&action.operation.as_str())
                        && action.expected_revision == Some(*before_revision)
                        && !action.dry_run,
                    "entry action profile/source revision",
                )?;
                descriptor_matches(&runtime::descriptor(adapter.as_ref())?, codec)?;
                crate::external_plan::authorize(
                    self.state,
                    &original.command.principal,
                    "project.domain.edit",
                    Some(*owner),
                )?;
                let binding = author_binding(&original, b)?;
                require(
                    *after
                        == derive_image(self.project, &original.command, binding, *owner, *before)
                        && entry.logical_id
                            == derive_change(
                                self.project,
                                &original.command,
                                binding,
                                *owner,
                                *before,
                            ),
                    "entry deterministic original binding/image identity",
                )?;
                let old = self.get(*before, *owner, b).await?;
                let new = self.get(*after, *owner, b).await?;
                if let Some(saved) = saved_image_at_creation {
                    require(
                        original_source.is_none(),
                        "Present domain source must use original fast path",
                    )?;
                    self.get(*saved, *owner, b).await?;
                } else {
                    let source = original_source
                        .as_ref()
                        .ok_or_else(|| invalid("Absent domain needs complete original source"))?;
                    let pending = ObjectBatch::default();
                    let tables = boxed_cold_state_future(b, |b| {
                        save_witness::verify_resource_source(
                            self.storage,
                            &pending,
                            self.project,
                            source,
                            b,
                        )
                    })?
                    .await?;
                    require(
                        source.header.cursor == original.expected
                            && tables.owners.get(owner).is_some_and(|o| {
                                o.image == *before && o.revision == *before_revision
                            })
                            && !tables.saved.contains_key(owner)
                            && tables.related.len() == 1
                            && tables.related.get(before).is_some_and(|(_, image)| {
                                image.owner == *owner && image.author_revision == *before_revision
                            }),
                        "domain original complete SavedAbsent proof",
                    )?;
                    boxed_cold_state_future(b, |b| {
                        self.hydrate_archive(&source.header.archive, tables.catalog.as_ref(), b)
                    })?
                    .await?;
                    let selected = crate::history::reference_resources::project_resource_metadata(
                        tables.catalog.as_ref(),
                        tables.selected_catalog.as_ref(),
                        b,
                    )?;
                    boxed_cold_state_future(b, |b| {
                        self.hydrate_archive(&source.header.selected_archive, selected.as_ref(), b)
                    })?
                    .await?;
                }
                let value: serde_json::Value =
                    codec::read(self.storage, delta, self.project, Role::Delta, b).await?;
                let body = old
                    .body
                    .working_state()
                    .ok_or_else(|| invalid("entry before reducer"))?;
                let reuse_transition = transition_reuse::reusable(
                    self.transition_scope.as_ref(),
                    self.warm_images.is_none() && self.entry_reuse.is_none(),
                    &adapter,
                    &old,
                    &new,
                    *owner,
                    *before_revision,
                    *after_revision,
                    codec,
                    delta,
                    b,
                )?;
                let transition_reservation = if reuse_transition {
                    None
                } else {
                    let reservation =
                        crate::domain_preparation::transition_budget::reserve_transition(
                            body.as_ref(),
                            &value,
                            false,
                            delta.length,
                            b,
                        )?;
                    adapter.validate_persisted_delta(*owner, &codec.working_schema, &value)?;
                    reservation
                };
                let action_bytes = if adapter.supports_full_action(action)
                    || adapter.supports_incremental_action(action)
                {
                    codec::encode(&original, DATA_BYTES, b)?.len() as u64
                } else {
                    0
                };
                let change = crate::history::reference_domain_full::replay_typed_cause(
                    adapter.as_ref(),
                    *owner,
                    body.as_ref(),
                    *before_revision,
                    action,
                    action_bytes,
                    b,
                    |b, bounded| {
                        let context = crate::ProjectDomainPrepareContext::new(
                            self.project,
                            *owner,
                            original.command.command_id,
                            original.expected,
                        );
                        let prepared = body
                            .prepare_action_with_context(
                                *owner,
                                *before_revision,
                                action,
                                Some(&context),
                            )?
                            .ok_or_else(|| invalid("entry original action unsupported"))?;
                        let temporary =
                            crate::history::reference_domain_full::temporary_delta_allocation(
                                &prepared.delta,
                                bounded,
                            )?;
                        codec::expected_reference(
                            self.project,
                            Role::Delta,
                            &prepared.delta,
                            delta,
                            b,
                        )
                        .map_err(|error| exact_context(error, "cold load.rs original L743: "))?;
                        require(
                            !crate::domain::verified_noop_action(
                                body.as_ref(),
                                *owner,
                                *before_revision,
                                action,
                                &prepared,
                            )?,
                            "no-op cannot mint history entry",
                        )?;
                        let old_meta = crate::session_recovery::RecoveryCopyMeta {
                            domain: codec.domain.clone(),
                            revision: *before_revision,
                            dirty: saved_image_at_creation.is_none_or(|saved| *before != saved),
                        };
                        let new_meta = crate::session_recovery::RecoveryCopyMeta {
                            domain: codec.domain.clone(),
                            revision: *after_revision,
                            dirty: saved_image_at_creation.is_none_or(|saved| *after != saved),
                        };
                        let change = crate::ProjectChangeSet::from_domain_delta(
                            entry.logical_id,
                            &entry.label,
                            &self.state.catalog,
                            crate::ProjectResourceOperation::ApplyDomainDelta {
                                asset: *owner,
                                schema: codec.working_schema.clone(),
                                before: old_meta,
                                after: new_meta,
                                delta: value,
                                reversed: false,
                            },
                            *owner,
                            prepared,
                        )
                        .with_source_reads(
                            &self.state.catalog,
                            body.referenced_assets()
                                .iter()
                                .map(|reference| reference.asset),
                        );
                        Ok((change, temporary))
                    },
                )?;
                // 原codec读入的delta已移入operation；不克隆第二份，也不在A结算
                // 中重复认其或已缓存old/new root为新留存。只复用本resolver已完整
                // 验证的同源Delta；其它transition仍走原独立验证。
                let [crate::ProjectResourceOperation::ApplyDomainDelta { delta: value, .. }] =
                    change.operations()
                else {
                    return Err(invalid("typed cause operation shape"));
                };
                let next = if reuse_transition {
                    // The original cause above is still independently prepared
                    // and checked against the freshly read delta. Recheck the
                    // private proof at consumption; a changed adapter contract
                    // must fail closed, never silently inherit earlier credit.
                    require(
                        transition_reuse::reusable(
                            self.transition_scope.as_ref(),
                            self.warm_images.is_none() && self.entry_reuse.is_none(),
                            &adapter,
                            &old,
                            &new,
                            *owner,
                            *before_revision,
                            *after_revision,
                            codec,
                            delta,
                            b,
                        )?,
                        "same-resolver delta transition proof changed during cause validation",
                    )?;
                    new.body
                        .working_state()
                        .ok_or_else(|| invalid("verified delta successor root missing"))?
                        .clone()
                } else {
                    body.transition(value, false)?
                };
                if let Some(reservation) = transition_reservation {
                    reservation.validate_candidate(next.as_ref())?;
                }
                match &new.record.representation {
                    Representation::Delta {
                        base,
                        delta: actual,
                        reverse,
                    } => require(
                        *base == *before && actual == delta && !*reverse,
                        "entry derived endpoint representation",
                    )?,
                    Representation::Full {
                        semantic_digest, ..
                    } => {
                        let encoded = next.encode();
                        b.work(encoded.len() as u64)?;
                        require(
                            encoded.len() as u64 <= limits.max_body_bytes,
                            "reanchored endpoint body budget",
                        )?;
                        let canonical = adapter.canonical_image_bytes(*owner, &encoded)?;
                        b.work(canonical.len() as u64)?;
                        require(
                            BlobId::for_bytes(&canonical) == *semantic_digest,
                            "verified reanchored semantic endpoint",
                        )?;
                    }
                }
                // Original bytes are authenticated before expected re-encoding.
                // PartialEq on Value/f64 would incorrectly equate +0 and -0.
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L810: "))?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L817: "))?;
                change
            }
            Effect::DomainFull { .. } => {
                // 与普通 entry 分开储存 Full 的完整局部状态；只有真实 Full
                // 才创建此额外容器，并先用原 32 KiB 门与同一预算收费。
                boxed_cold_state_future(b, |b| {
                    self.domain_full_entry(reference, &entry, &effect, &original, b)
                })?
                .await?
            }
            Effect::Folders {
                before_archive,
                before_settings,
                before_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                require(
                    crate::history::reference_folders::capability(&original.command.command)
                        .is_some()
                        && before != after
                        && entry.label == original.command.label,
                    "Folders effect original command/endpoints/label",
                )?;
                let original_catalog: db::ResourceCatalog =
                    codec::read(self.storage, before_catalog, self.project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&original_catalog).map_err(io)?;
                verify_settings_catalog_source(&original_catalog, &self.state.catalog)?;
                let (old, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(before),
                    &original_catalog,
                    b,
                )
                .await?;
                let (new, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(after),
                    &original_catalog,
                    b,
                )
                .await?;
                crate::history::reference_settings::reserve_decoded_catalog_native(
                    &original_catalog,
                    b,
                )?;
                let (_, tombstones) = boxed_cold_state_future(b, |b| {
                    self.hydrate_archive(before_archive, &original_catalog, b)
                })?
                .await?;
                let original_settings: db::ProjectSettings = codec::read(
                    self.storage,
                    before_settings,
                    self.project,
                    Role::Settings,
                    b,
                )
                .await?;
                let source = ProjectResourceState {
                    catalog: original_catalog,
                    folders: old.folders,
                    tombstones,
                    entrypoints: original_settings
                        .main
                        .map(|id| ("main".into(), id))
                        .into_iter()
                        .collect(),
                    working_copies: BTreeMap::new(),
                };
                source.validate().map_err(io)?;
                let id = crate::history::reference_folders::logical_id(
                    self.project,
                    &original,
                    before,
                    b,
                )?;
                require(entry.logical_id == id, "Folders original identity")?;
                let mut change = crate::history::reference_folders::change(
                    &source,
                    &original.command.command,
                    id,
                    &entry.label,
                    b,
                )?;
                // 原 reducer 必须解释完整目标集合；单个 leaf Diff 正确不能授权隐藏目录变更。
                crate::history::reference_folders::reserve_state(&source, 1, b)?;
                crate::history::reference_settings::reserve_catalog_copy(&source.catalog, 1, b)?;
                let mut candidate = source.clone();
                change.apply(&mut candidate).map_err(io)?;
                require(
                    candidate.folders == new.folders && candidate.tombstones == source.tombstones,
                    "Folders exact original active/trash candidate",
                )?;
                authorize_entry(&candidate, &original.command.principal, &change, false)?;
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L913: "))?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L920: "))?;
                change
            }
            Effect::AssetPaths {
                before_archive,
                before_settings,
                after_folders,
                before_catalog,
                after_catalog,
                before_folders,
                forward_diff,
                reverse_diff,
            } => {
                require(
                    matches!(
                        original.command.command,
                        crate::ProjectCommand::RenameEntry { .. }
                            | crate::ProjectCommand::MoveEntries { .. }
                    ),
                    "AssetPaths original command kind",
                )?;
                let old_catalog: db::ResourceCatalog =
                    codec::read(self.storage, before_catalog, self.project, Role::Catalog, b)
                        .await?;
                let new_catalog: db::ResourceCatalog =
                    codec::read(self.storage, after_catalog, self.project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&old_catalog).map_err(io)?;
                db::validate_catalog(&new_catalog).map_err(io)?;
                verify_settings_catalog_source(&old_catalog, &self.state.catalog)?;
                require(
                    !crate::history::reference_asset_paths::same_paths(&old_catalog, &new_catalog)
                        || before_folders != after_folders,
                    "joint resource path nonempty effect",
                )?;
                let (directories, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(before_folders),
                    &old_catalog,
                    b,
                )
                .await?;
                crate::history::reference_settings::reserve_decoded_catalog_native(
                    &old_catalog,
                    b,
                )?;
                let old_value = Arc::new(old_catalog.clone());
                let (_, tombstones) = boxed_cold_state_future(b, |b| {
                    self.hydrate_archive(before_archive, &old_catalog, b)
                })?
                .await?;
                let original_settings: db::ProjectSettings = codec::read(
                    self.storage,
                    before_settings,
                    self.project,
                    Role::Settings,
                    b,
                )
                .await?;
                let (target_directories, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(after_folders),
                    &new_catalog,
                    b,
                )
                .await?;
                let source = ProjectResourceState {
                    catalog: old_catalog,
                    folders: directories.folders,
                    tombstones,
                    entrypoints: original_settings
                        .main
                        .map(|id| ("main".into(), id))
                        .into_iter()
                        .collect(),
                    working_copies: BTreeMap::new(),
                };
                source.validate().map_err(io)?;
                let id = crate::history::reference_asset_paths::logical_id(
                    self.project,
                    &original,
                    before_catalog,
                    b,
                )?;
                require(
                    entry.logical_id == id && entry.label == original.command.label,
                    "AssetPaths original identity/label",
                )?;
                let mut change = crate::history::reference_asset_paths::change_with_request(
                    &source, &original, id, b,
                )?;
                let mut candidate = source;
                change.apply(&mut candidate).map_err(io)?;
                require(
                    candidate.catalog == new_catalog
                        && candidate.folders == target_directories.folders,
                    "AssetPaths exact original full candidate",
                )?;
                path_catalogs = Some((
                    (before_catalog.clone(), old_value),
                    (after_catalog.clone(), Arc::new(new_catalog)),
                ));
                authorize_entry(&candidate, &original.command.principal, &change, false)?;
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L1029: "))?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L1036: "))?;
                change
            }
            Effect::Settings {
                before_archive,
                before_catalog,
                before_folders,
                after_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                let crate::ProjectCommand::UpdateProjectSettings {
                    settings,
                    expected_manifest,
                } = &original.command.command
                else {
                    return Err(invalid("Settings effect original command kind"));
                };
                let old_catalog: db::ResourceCatalog =
                    codec::read(self.storage, before_catalog, self.project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&old_catalog).map_err(io)?;
                let old: db::ProjectSettings =
                    codec::read(self.storage, before, self.project, Role::Settings, b).await?;
                old.validate().map_err(io)?;
                let new: db::ProjectSettings =
                    codec::read(self.storage, after, self.project, Role::Settings, b).await?;
                new.validate().map_err(io)?;
                let actual_catalog: db::ResourceCatalog =
                    codec::read(self.storage, after_catalog, self.project, Role::Catalog, b)
                        .await?;
                require(
                    old_catalog.project_id == self.project
                        && old_catalog.assets.len() <= MAX_ACTIVE_AUTHORS
                        && old_catalog
                            .assets
                            .len()
                            .checked_add(old_catalog.retired_assets.len())
                            .is_some_and(|n| n <= MAX_KNOWN_RESOURCE_IDENTITIES)
                        && old.name == old_catalog.project_name
                        && old_catalog.project_metadata.as_ref() == Some(&old.metadata())
                        && *expected_manifest == before.digest
                        && settings == &new
                        && old != new,
                    "Settings exact original source/candidate",
                )?;
                charge_settings_candidate(before_catalog, b)?;
                verify_settings_catalog_source(&old_catalog, &self.state.catalog)?;
                crate::history::reference_settings::require_fields(&old, &new)?;
                // 历史source目录由原effect证明，不能使用后来的当前目录猜测。
                let (original_directories, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(before_folders),
                    &old_catalog,
                    b,
                )
                .await?;
                let (_, tombstones) = boxed_cold_state_future(b, |b| {
                    self.hydrate_archive(before_archive, &old_catalog, b)
                })?
                .await?;
                let source = ProjectResourceState {
                    catalog: old_catalog,
                    folders: original_directories.folders,
                    tombstones,
                    entrypoints: old.main.map(|id| ("main".into(), id)).into_iter().collect(),
                    working_copies: BTreeMap::new(),
                };
                source.validate().map_err(io)?;
                // 两次完整候选分别复制目录与墓碑；读取费用不能抵扣后续clone。
                crate::history::reference_folders::reserve_state(&source, 2, b)?;
                let candidate = crate::settings::settings_candidate(&source, &new)?;
                require(
                    candidate.catalog == actual_catalog
                        && candidate.folders == source.folders
                        && candidate.tombstones == source.tombstones,
                    "Settings effect changes only project metadata",
                )?;
                let id = crate::history::reference_settings::logical_id(
                    self.project,
                    &original,
                    before,
                    b,
                )?;
                require(
                    entry.logical_id == id && entry.label == original.command.label,
                    "Settings original identity/label",
                )?;
                let change = crate::settings::settings_change(&source, &new, id, &entry.label)?;
                authorize_entry(&source, &original.command.principal, &change, false)?;
                // 正反Diff必须真实存在且通过原CAS读取校验；期望重编码不提供存储字节证明。
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L1138: "))?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L1145: "))?;
                // Actual reads above prove every endpoint; ledger supplies closure edges, never byte proof.
                change
            }
            Effect::SavedSelection { .. } | Effect::ResourceTopology { .. } => {
                return Err(invalid("original effect dispatch mismatch"));
            }
        };
        require(
            change.authorization_requirements(false) == entry.forward_requirements
                && change.authorization_requirements(true) == entry.reverse_requirements,
            "entry exact typed authorization requirements",
        )?;
        require(
            change.estimated_bytes() as u64 == entry.charge,
            "entry verified charge",
        )?;
        let producer = crate::entry_origin::EntryProducer::from_validated_request(
            self.project,
            &original.command,
            crate::entry_origin::ProducerKind::SessionCommand,
            Some(original.expected.into()),
        );
        change = change.with_fresh_entry_producer(producer)?;
        let change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        if let Some((before, after)) = path_catalogs {
            change.with_asset_path_catalogs(before, after, b)
        } else {
            // 只有此处完整原因、双Diff、授权、CID和原字节验证全部完成后
            // 才能保留原Action；只是当前cold job的可选派生引用。
            self.remember_cause(original, &change, b)?;
            Ok(change)
        }
    }
}

async fn load_history<S: AsyncStorage>(
    images: &mut Images<'_, S>,
    reference: &ObjectRef,
    publication: &ObjectRef,
    limits: db::HistoryLimits,
    b: &mut Budget,
) -> Result<db::OperationHistory<crate::ProjectChangeSet>> {
    use std::{future::Future, pin::Pin};
    let root: HistoryRoot = codec::read(
        images.storage,
        reference,
        images.project,
        Role::HistoryRoot,
        b,
    )
    .await?;
    require(
        root.publication_context == *publication,
        "history current physical publication context",
    )?;
    images.ledger.ledger_history_root(reference, &root);
    let count = root
        .undo_count
        .checked_add(root.redo_count)
        .ok_or_else(|| budget("history count overflow"))?;
    require(
        count <= HISTORY_COUNT && root.charged_bytes <= HISTORY_BYTES,
        "history combined budget",
    )?;
    require(
        root.undo.is_some() == (root.undo_count > 0)
            && root.redo.is_some() == (root.redo_count > 0),
        "history exact empty heads",
    )?;
    let mut seen_nodes = BTreeSet::new();
    let mut seen_entries = BTreeSet::new();
    fn walk<'a, 's, S: AsyncStorage + 'a>(
        images: &'a mut Images<'s, S>,
        r: ObjectRef,
        depth: u32,
        b: &'a mut Budget,
        nodes: &'a mut BTreeSet<BlobId>,
        entries: &'a mut BTreeSet<BlobId>,
        out: &'a mut Vec<crate::ProjectChangeSet>,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<(
                        u64,
                        u64,
                        u32,
                        Option<db::operation_history::HistoryTree<crate::ProjectChangeSet>>,
                    )>,
                > + 'a,
        >,
    >
    where
        's: 'a,
    {
        Box::pin(async move {
            require(
                depth <= 32 && nodes.insert(r.digest),
                "history node cycle/repeated child/depth",
            )?;
            let node: HistoryNode =
                codec::read(images.storage, &r, images.project, Role::HistoryNode, b).await?;
            images.ledger.ledger_history_node(&r, &node);
            match node {
                HistoryNode::Leaf { entry } => {
                    require(
                        entries.insert(entry.digest) && entries.len() <= HISTORY_COUNT as usize,
                        "duplicate active immutable entry",
                    )?;
                    // 叶任务不内嵌到每层递归walk，避免Web恢复时累计撑满线性栈。
                    // 仍由原预算在构造前预留，并沿用32KiB容器上限。
                    // 先结束持有images/b借用的Future临时值，再进入原fallback。
                    // 返回值是owned ChangeSet，不把任何borrow带出此scope。
                    let reused = {
                        match retained_entry_future(images, &entry, b)? {
                            Some(future) => future.await?,
                            None => None,
                        }
                    };
                    let operation = match reused {
                        Some(retained) => retained,
                        None => boxed_cold_state_future(b, |b| images.entry(&entry, b))?.await?,
                    };
                    let charge = db::ReversibleOperation::<ProjectResourceState>::estimated_bytes(
                        &operation,
                    ) as u64;
                    let tree =
                        db::operation_history::HistoryTree::leaf::<ProjectResourceState>(operation);
                    Ok((1, charge, 1, Some(tree)))
                }
                HistoryNode::Branch {
                    left,
                    right,
                    count,
                    charge,
                    height,
                } => {
                    let a = walk(images, left, depth + 1, b, nodes, entries, out).await?;
                    let c = walk(images, right, depth + 1, b, nodes, entries, out).await?;
                    require(
                        a.2.abs_diff(c.2) <= 1 && height == 1 + a.2.max(c.2) && height <= 32,
                        "history AVL heights",
                    )?;
                    require(
                        a.0.checked_add(c.0) == Some(count)
                            && count <= HISTORY_COUNT
                            && a.1.checked_add(c.1) == Some(charge)
                            && charge <= HISTORY_BYTES,
                        "history subtree count/charge",
                    )?;
                    let tree = db::operation_history::HistoryTree::branch(
                        a.3.ok_or_else(|| invalid("empty left history child"))?,
                        c.3.ok_or_else(|| invalid("empty right history child"))?,
                    )
                    .map_err(io)?;
                    Ok((count, charge, height, Some(tree)))
                }
            }
        })
    }
    let mut undo = Vec::new();
    let mut redo = Vec::new();
    let a = if let Some(r) = root.undo {
        walk(
            images,
            r,
            0,
            b,
            &mut seen_nodes,
            &mut seen_entries,
            &mut undo,
        )
        .await?
    } else {
        (0, 0, 0, None)
    };
    let c = if let Some(r) = root.redo {
        walk(
            images,
            r,
            0,
            b,
            &mut seen_nodes,
            &mut seen_entries,
            &mut redo,
        )
        .await?
    } else {
        (0, 0, 0, None)
    };
    require(
        a.0 == root.undo_count
            && c.0 == root.redo_count
            && a.1.checked_add(c.1) == Some(root.charged_bytes),
        "history exact root totals",
    )?;
    require(
        count <= limits.max_operations() as u64 && root.charged_bytes <= limits.max_bytes() as u64,
        "caller history limits cannot silently trim recovered root",
    )?;
    db::OperationHistory::from_trees::<ProjectResourceState>(a.3, c.3, limits).map_err(io)
}

type AuthorReceipt = (
    crate::ProjectSessionEditRequest,
    crate::ProjectSessionEditResult,
);
type SavedReceipts = BTreeMap<crate::ProjectCommandId, (BlobId, SavedReceipt)>;
struct ValidatedState {
    required: VerifiedRequired,
    coverage: Option<VerifiedCoverage>,
    // 同一次cold open内的验证来源；不是新的作者revision或持久事实。
    reference: ObjectRef,
    publication: ObjectRef,
    generation: u64,
    root: StateRoot,
    // Exact decoded raw Catalog bound to root.catalog, before logical Saved pin
    // interpretation. This cache is never an independent author source.
    catalog_value: Arc<db::ResourceCatalog>,
    selected_resource_catalog_ref: ObjectRef,
    selected_resource_catalog_value: Arc<db::ResourceCatalog>,
    archive_value: Arc<ResourceArchive>,
    selected_archive_value: Arc<ResourceArchive>,
    folders_value: Arc<Folders>,
    selected_folders_value: Arc<Folders>,
    selected_settings_value: Arc<db::ProjectSettings>,
    state: ProjectResourceState,
    settings: db::ProjectSettings,
    // effective 地址包含旧 seed 的计算身份；只有原始 Some ref 可记为 CAS 已验证叶子。
    folders: ObjectRef,
    selected_folders: ObjectRef,
    author: Index,
    saved: Index,
    images: Index,
    results: Index,
    result_ledger: QuotaSet,
    result_fact_ledger: QuotaSet,
    result_facts: Vec<Arc<TerminalResult>>,
    history_ledger: HistoryLedger,
    history_baseline: BTreeMap<AssetId, ObjectRef>,
    owners: BTreeMap<AssetId, AuthorOwner>,
    selections: BTreeMap<AssetId, SavedOwner>,
    history: db::OperationHistory<crate::ProjectChangeSet>,
    causes: entry_reuse::RetainedCauses,
    resolved_images: Arc<BTreeMap<ImageId, ResolvedImage>>,
    /// exact历史替代表示未并入resolved；未知其当前profile资格时不得借整state。
    exact_profiles: Vec<ExactImageProfile>,
    domain_registry: Vec<Arc<dyn ProjectDomainAdapter>>,
    save_receipts: Arc<SavedReceipts>,
    receipts: Vec<Arc<AuthorReceipt>>,
}
/// Construct a retained-entry future only when a verified prior state exists.
fn retained_entry_future<'a, 's: 'a, S: AsyncStorage + 'a>(
    images: &'a mut Images<'s, S>,
    reference: &'a ObjectRef,
    b: &'a mut Budget,
) -> Result<
    Option<
        std::pin::Pin<
            Box<impl std::future::Future<Output = Result<Option<crate::ProjectChangeSet>>> + 'a>,
        >,
    >,
> {
    if images.entry_reuse.is_none() {
        // These are exactly the original async function's first checks. With
        // no verified prior state, it can only return None: no reuse future or
        // Box needs to be created. The real entry fallback remains unchanged.
        reference.check(images.project, Role::HistoryEntry)?;
        return Ok(None);
    }
    boxed_cold_state_future(b, move |b| images.try_reuse_entry(reference, b)).map(Some)
}

/// 冷验证 future 的受控容器；先核固定上限并从原预算收费，再构造/分配一次。
/// 容器只改变持有位置，不改变 validator、实际读取、来源或错误语义。
fn boxed_cold_state_future<'a, F: std::future::Future>(
    b: &'a mut Budget,
    create: impl FnOnce(&'a mut Budget) -> F,
) -> Result<std::pin::Pin<Box<F>>> {
    const MAX_BYTES: u64 = 32 * 1024;
    let bytes = (std::mem::size_of::<F>() as u64)
        .checked_add(std::mem::size_of::<std::pin::Pin<Box<F>>>() as u64)
        .ok_or_else(|| budget("cold state future container size"))?;
    if bytes > MAX_BYTES {
        return Err(budget("cold state future container limit"));
    }
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    Ok(Box::pin(create(b)))
}

async fn state<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    b: &mut Budget,
) -> Result<ValidatedState> {
    // 初始checkpoint及独立Save证明没有可继承的已验证来源账本。
    boxed_cold_state_future(b, |b| {
        state_with_prior(
            storage,
            project,
            reference,
            publication,
            generation,
            domains,
            limits,
            None,
            None,
            None,
            b,
        )
    })?
    .await
}
// N retains prior=None and its own coverage/Saved/ledger. The private Save seam
// may additionally lend exact closed Images/Entries; all materials stay fresh.
async fn state_for_save_diff_loan<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    verified_m: &ValidatedState,
    frozen_source: Option<&entry_reuse::FrozenSaveSource<'_>>,
    b: &mut Budget,
) -> Result<ValidatedState> {
    boxed_cold_state_future(b, |b| {
        state_with_prior(
            storage,
            project,
            reference,
            publication,
            generation,
            domains,
            limits,
            None,
            Some(verified_m),
            frozen_source,
            b,
        )
    })?
    .await
}
async fn state_with_prior<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    prior: Option<(&ValidatedState, &WalFrame)>,
    diff_source: Option<&ValidatedState>,
    frozen_source: Option<&entry_reuse::FrozenSaveSource<'_>>,
    b: &mut Budget,
) -> Result<ValidatedState> {
    let root: StateRoot = codec::read(storage, reference, project, Role::StateRoot, b).await?;
    require(
        root.cursor.session == root.saved_through.session
            && root.saved_through.seq <= root.cursor.seq,
        "state cursor/saved-through",
    )?;
    let catalog: db::ResourceCatalog =
        codec::read(storage, &root.catalog, project, Role::Catalog, b).await?;
    require(
        catalog.project_id == project
            && catalog.assets.len() <= MAX_ACTIVE_AUTHORS
            && catalog
                .assets
                .len()
                .checked_add(catalog.retired_assets.len())
                .is_some_and(|n| n <= MAX_KNOWN_RESOURCE_IDENTITIES),
        "unsupported catalog topology/project",
    )?;
    crate::history::reference_dependencies::validate_catalog(&catalog, b)?;
    let settings: db::ProjectSettings =
        codec::read(storage, &root.settings, project, Role::Settings, b).await?;
    settings.validate().map_err(io)?;
    require(
        settings.name == catalog.project_name
            && catalog.project_metadata.as_ref() == Some(&settings.metadata()),
        "settings/catalog complete metadata",
    )?;
    let entrypoints = settings
        .main
        .map(|owner| ("main".to_string(), owner))
        .into_iter()
        .collect();
    let catalog_value = if let Some((before, _)) =
        prior.filter(|(before, _)| before.root.catalog == root.catalog)
    {
        let bytes = std::mem::size_of::<Arc<db::ResourceCatalog>>() as u64;
        b.work(bytes)?;
        b.stage(bytes)?;
        b.resident(bytes)?;
        before.catalog_value.clone()
    } else {
        let upper = root
            .catalog
            .length
            .checked_mul(16)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(|| budget("cold raw Catalog cache size"))?;
        b.work(upper)?;
        b.stage(upper)?;
        b.resident(upper)?;
        Arc::new(catalog.clone())
    };
    let selected_resource_catalog_ref = selected_resource_catalog(&root).clone();
    let selected_resource_catalog_value = if selected_resource_catalog_ref == root.catalog {
        catalog_value.clone()
    } else {
        let selected: db::ResourceCatalog = codec::read(
            storage,
            &selected_resource_catalog_ref,
            project,
            Role::Catalog,
            b,
        )
        .await?;
        db::validate_catalog(&selected).map_err(io)?;
        verify_settings_catalog_source(&selected, &catalog)?;
        crate::history::reference_settings::reserve_decoded_catalog_native(&selected, b)?;
        Arc::new(selected)
    };
    require(
        root.folders.is_some() == root.selected_folders.is_some(),
        "Folders author/selected explicit shape",
    )?;
    let (author_folders, folders) =
        read_folders(storage, project, root.folders.as_ref(), &catalog, b).await?;
    let (_, selected_folders) = read_folders(
        storage,
        project,
        root.selected_folders.as_ref(),
        selected_resource_catalog_value.as_ref(),
        b,
    )
    .await?;
    let folders_value: Folders = codec::read(
        storage,
        root.folders
            .as_ref()
            .ok_or_else(|| invalid("new Folders root required"))?,
        project,
        Role::Folders,
        b,
    )
    .await?;
    let selected_folders_value: Folders = codec::read(
        storage,
        root.selected_folders
            .as_ref()
            .ok_or_else(|| invalid("selected Folders root required"))?,
        project,
        Role::Folders,
        b,
    )
    .await?;
    let selected_settings_value: db::ProjectSettings = codec::read(
        storage,
        selected_settings(&root),
        project,
        Role::Settings,
        b,
    )
    .await?;
    let mut author_state = ProjectResourceState {
        catalog,
        folders: author_folders.folders,
        tombstones: Vec::new(),
        entrypoints,
        working_copies: BTreeMap::new(),
    };
    // Archive尚待真实hydrate；此时不把partial image lookup context当完整作者状态验收。
    // 先验证原source/context；不能用D的浅层byte库存给索引复用资格。
    if let Some((before, frame)) = prior {
        b.work(128)?;
        b.stage(128)?;
        b.resident(128)?;
        require(
            before.reference == frame.source
                && *reference == frame.state
                && before.reference.project == project
                && before.publication == *publication
                && before.generation == generation
                && !matches!(frame.kind, WalKind::Save)
                && frame.save.is_none()
                && frame.from == before.root.cursor
                && frame.to == root.cursor
                && frame.epoch == root.cursor.session
                && before.root.cursor.session == root.cursor.session
                && before.root.cursor.seq <= root.cursor.seq
                && before.root.expired_result_snapshots_through
                    == root.expired_result_snapshots_through,
            "ordinary validation cache exact source/context",
        )?;
    }
    let source_inventory = if let Some((before, _)) = prior {
        Some(
            before
                .coverage
                .as_ref()
                .ok_or_else(|| invalid("ordinary verified source inventory missing"))?
                .refs(),
        )
    } else {
        None
    };
    let mut required = RequiredCollector::new(project, source_inventory, b)?;
    required.record_verified(reference, b)?;
    required.record_verified(&root.catalog, b)?;
    required.record_verified(&root.settings, b)?;
    required.record_verified(&selected_resource_catalog_ref, b)?;
    required.record_verified(&root.archive, b)?;
    required.record_verified(&root.selected_archive, b)?;
    // Settings ref相同也可能搭配不同inventory；每层都校自己的main，不重复读取。
    selected_settings_value.validate().map_err(io)?;
    require(
        selected_settings_value
            .main
            .is_none_or(|id| selected_resource_catalog_value.assets.contains_key(&id)),
        "logical Selected Settings main inventory",
    )?;
    required.record_verified(selected_settings(&root), b)?;
    for reference in [&root.folders, &root.selected_folders]
        .into_iter()
        .flatten()
    {
        required.record_verified(reference, b)?;
    }
    // 同列完整tree ObjectRef和count都相同，才共享本次已验证的不可变索引。
    let author = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.author, &root.author))
    {
        before.author.clone()
    } else {
        Index::load_collect(storage, &root.author, project, &mut required, b).await?
    };
    let saved = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.saved, &root.saved))
    {
        before.saved.clone()
    } else {
        Index::load_collect(storage, &root.saved, project, &mut required, b).await?
    };
    let image_index = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.images, &root.images))
    {
        before.images.clone()
    } else {
        Index::load_collect(storage, &root.images, project, &mut required, b).await?
    };
    let results = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.results, &root.results))
    {
        before.results.clone()
    } else {
        Index::load_collect(storage, &root.results, project, &mut required, b).await?
    };
    if let Some((before, frame)) = prior {
        require(
            Some(before.result_facts.len()) == usize::try_from(before.results.len()).ok(),
            "verified receipt carrier coverage",
        )?;
        results_delta::verify_result_append(
            &before.results,
            &results,
            &frame.command_id.to_string(),
            &frame.terminal,
            b,
        )?;
    }
    require(
        author.len() == author_state.catalog.assets.len() as u64
            && author.len() <= MAX_ACTIVE_AUTHORS as u64
            && saved.len() == selected_resource_catalog_value.assets.len() as u64
            && saved.len() <= MAX_ACTIVE_AUTHORS as u64,
        "exact author/saved owner sets",
    )?;
    let mut owners = BTreeMap::new();
    let mut selections = BTreeMap::new();
    for (key, r) in author.entries(b)? {
        let owner: AuthorOwner = codec::read(storage, r, project, Role::AuthorOwner, b).await?;
        require(
            key == owner.owner.to_string()
                && author_state.catalog.assets.contains_key(&owner.owner),
            "author index owner",
        )?;
        require(
            owners.insert(owner.owner, owner).is_none(),
            "duplicate author owner",
        )?;
    }
    for (key, r) in saved.entries(b)? {
        let selection: SavedOwner = codec::read(storage, r, project, Role::SavedOwner, b).await?;
        require(
            key == selection.owner.to_string()
                && selected_resource_catalog_value
                    .assets
                    .contains_key(&selection.owner),
            "saved index owner",
        )?;
        require(
            selections.insert(selection.owner, selection).is_none(),
            "duplicate saved owner",
        )?;
    }
    crate::history::reference_folders::reserve_state(&author_state, 1, b)?;
    let domain_catalog = author_state.clone();
    let entry_reuse = match prior {
        Some((before, frame)) => entry_reuse::EntryReuse::new(
            before,
            frame,
            &root,
            publication,
            generation,
            domains,
            &image_index,
            b,
        )?,
        None => match frozen_source {
            Some(source) => entry_reuse::EntryReuse::for_frozen_save(
                source,
                reference,
                &root,
                &domain_catalog,
                publication,
                generation,
                domains,
                &image_index,
                b,
            )?,
            None => None,
        },
    };
    let mut images = Images {
        storage,
        project,
        state: &domain_catalog,
        domains,
        index: Some(&image_index),
        warm_images: None,
        catalogs: Some(cold_catalog::ColdCatalogs::default()),
        resolved: BTreeMap::new(),
        exact: BTreeMap::new(),
        saved: BTreeMap::new(),
        ledger: ObjectBatch::default(),
        retained_images: BTreeMap::new(),
        retained_canonical_bytes: 0,
        causes: Default::default(),
        entry_reuse,
        pin_capture: None,
        descriptor_roots: Default::default(),
        transition_scope: None,
        diff_source,
    };
    for (&owner, slot) in &owners {
        let image = images.get(slot.image, owner, b).await?;
        require(
            image.record.author_revision == slot.revision,
            "author image revision binding",
        )?;
        author_state.working_copies.insert(
            owner,
            crate::ProjectWorkingCopy {
                domain: image_record::copy_domain(image.record.as_ref(), b)?,
                revision: slot.revision,
                bytes: image.body,
                dirty: selections
                    .get(&owner)
                    .is_none_or(|selected| slot.image != selected.image),
            },
        );
    }
    for selected in selections.values() {
        images.saved_content(selected, b).await?;
    }
    let (archive_value, tombstones) = images
        .hydrate_archive(&root.archive, &author_state.catalog, b)
        .await?;
    let selected_layer = crate::history::reference_resources::project_resource_metadata(
        &author_state.catalog,
        selected_resource_catalog_value.as_ref(),
        b,
    )?;
    let (selected_archive_value, _) = images
        .hydrate_archive(&root.selected_archive, selected_layer.as_ref(), b)
        .await?;
    author_state.tombstones = tombstones;
    crate::history::reference_resources::normalize_active_from_sparse(
        &mut author_state,
        &owners,
        &selections,
    )?;
    for (owner, copy) in &author_state.working_copies {
        let root = copy
            .bytes
            .working_state()
            .ok_or_else(|| invalid("current Reference root missing"))?;
        crate::history::reference_dependencies::validate_current_owner(
            &author_state.catalog,
            *owner,
            &copy.domain,
            root.referenced_assets(),
            b,
        )?;
        require(
            owners.get(owner).is_some_and(|slot| {
                images.resolved.get(&slot.image).is_some_and(|image| {
                    slot.auxiliary == image.record.auxiliary
                        && slot.pinned_content == image.record.pinned_content
                })
            }),
            "current AuthorOwner exact Image content closure metadata",
        )?;
    }
    author_state.validate().map_err(io)?;
    let history = load_history(&mut images, &root.history, publication, limits, b).await?;
    // Every declared image is part of this bounded, verified closure; extra
    // unresolved declarations cannot hide malformed ownership or over-budget IO.
    for (key, reference) in image_index.entries(b)? {
        images
            .verify_declared_image(key, reference, &author_state.catalog, b)
            .await?;
    }
    let publication_record: PublishedCommit =
        codec::read(storage, publication, project, Role::PublishedCommit, b).await?;
    required.record_verified(publication, b)?;
    // 新 baseline 的 Full writer 始终产生显式 Settings selection；该旧缺省形状
    // 不给 DomainFull 放宽名单，避免以 fallback 丢失独立选择。
    if root.selected_settings.is_none() {
        require(
            root.settings == publication_record.settings
                && history.iter_undo().chain(history.iter_redo()).all(|entry| {
                    entry.reference_entry().is_some_and(|stored| {
                        matches!(
                            &stored.effect,
                            Effect::Domain { .. }
                                | Effect::AssetPaths { .. }
                                | Effect::Folders { .. }
                                | Effect::SavedSelection { settings: None, .. }
                        )
                    })
                }),
            "legacy Settings fallback cannot erase independent selection",
        )?;
    }
    if root.folders.is_none() {
        require(
            publication_record.folders.is_none()
                && history.iter_undo().chain(history.iter_redo()).all(|entry| {
                    entry.reference_entry().is_some_and(|stored| {
                        !matches!(&stored.effect, Effect::Folders { .. })
                            && !matches!(
                                &stored.effect,
                                Effect::SavedSelection {
                                    folders: Some(_),
                                    ..
                                }
                            )
                    })
                }),
            "legacy Folders fallback cannot erase explicit directory history/publication",
        )?;
    }
    // 物理publication元数据是明确验证依赖，不递归parent或Catalog所有revision正文。
    let physical_catalog = if publication_record.catalog != root.catalog {
        let physical_catalog: db::ResourceCatalog = codec::read(
            storage,
            &publication_record.catalog,
            project,
            Role::Catalog,
            b,
        )
        .await?;
        db::validate_catalog(&physical_catalog).map_err(io)?;
        require(
            physical_catalog.project_id == project,
            "physical closure catalog project",
        )?;
        required.record_verified(&publication_record.catalog, b)?;
        Some(physical_catalog)
    } else {
        None
    };
    // 解释层保真实Published的单调时间；raw cache/ref继续绑定原持久字节。
    crate::history::reference_resource_save::retain_publication_times(
        &mut author_state.catalog,
        physical_catalog.as_ref().unwrap_or(catalog_value.as_ref()),
    )?;
    read_folders(
        storage,
        project,
        publication_record.folders.as_ref(),
        physical_catalog.as_ref().unwrap_or(catalog_value.as_ref()),
        b,
    )
    .await?;
    images
        .hydrate_archive(
            &publication_record.archive,
            physical_catalog.as_ref().unwrap_or(catalog_value.as_ref()),
            b,
        )
        .await?;
    required.record_verified(&publication_record.archive, b)?;
    if let Some(reference) = &publication_record.folders {
        required.record_verified(reference, b)?;
    }
    if publication_record.settings != root.settings {
        let physical_settings: db::ProjectSettings = codec::read(
            storage,
            &publication_record.settings,
            project,
            Role::Settings,
            b,
        )
        .await?;
        physical_settings.validate().map_err(io)?;
        required.record_verified(&publication_record.settings, b)?;
    }
    let physical_slots = Index::load_collect(
        storage,
        &publication_record.owners,
        project,
        &mut required,
        b,
    )
    .await?;
    require(
        physical_slots.len() <= MAX_ACTIVE_AUTHORS as u64
            && physical_slots.len()
                == physical_catalog
                    .as_ref()
                    .unwrap_or(catalog_value.as_ref())
                    .assets
                    .len() as u64,
        "history baseline actual physical owner set",
    )?;
    let mut history_baseline = BTreeMap::new();
    for (key, reference) in physical_slots.entries(b)? {
        let slot: SavedOwner =
            codec::read(storage, reference, project, Role::SavedOwner, b).await?;
        require(
            key == slot.owner.to_string()
                && physical_catalog
                    .as_ref()
                    .unwrap_or(catalog_value.as_ref())
                    .assets
                    .get(&slot.owner)
                    .is_some_and(|asset| {
                        asset.current_revision == Some(slot.revision)
                            && asset.updated_at >= slot.updated_at
                    })
                && author_state
                    .catalog
                    .assets
                    .get(&slot.owner)
                    .or_else(|| author_state.catalog.retired_assets.get(&slot.owner))
                    .is_some()
                && physical_catalog
                    .as_ref()
                    .unwrap_or(catalog_value.as_ref())
                    .revisions
                    .get(&slot.revision)
                    == author_state.catalog.revisions.get(&slot.revision),
            "history baseline actual physical pin/library/known owner",
        )?;
        let saved_content = images.saved_content(&slot, b).await?;
        history_baseline.insert(slot.owner, saved_content.reference);
    }
    // 完整当前图与领域事实已在上方重新验证。普通相接WAL只复用前一份
    // 已验证账本的不可变map；相同fact不再path-copy，新的root闭包仍精确增减。
    let empty_history = HistoryLedger::default();
    let history_ledger = prior
        .map(|(before, _)| &before.history_ledger)
        .unwrap_or(&empty_history)
        .transition(
            project,
            images.ledger.ledger_plan(b)?,
            root.history.clone(),
            &history_baseline.values().cloned().collect::<Vec<_>>(),
            b,
        )?;
    require(results.len() <= 4096, "terminal detail retention budget")?;
    // 旧payload通过Arc共享；每一state只复制有界指针容器，不重解码旧正文。
    let count = usize::try_from(results.len()).map_err(|_| budget("receipt carrier count"))?;
    let metadata = (count as u64)
        .checked_mul(std::mem::size_of::<Arc<AuthorReceipt>>() as u64)
        .and_then(|n| {
            n.checked_add(
                (std::mem::size_of::<Vec<Arc<AuthorReceipt>>>()
                    + std::mem::size_of::<SavedReceipts>()
                    + 8 * std::mem::size_of::<usize>()
                    + 128) as u64,
            )
        })
        .ok_or_else(|| budget("receipt carrier overflow"))?;
    b.work(
        metadata
            .checked_mul(2)
            .ok_or_else(|| budget("receipt carrier work"))?,
    )?;
    b.stage(metadata)?;
    b.resident(metadata)?;
    let mut receipts = Vec::with_capacity(count);
    let mut save_receipts = if let Some((before, _)) = prior {
        receipts.extend(before.receipts.iter().cloned());
        before.save_receipts.clone()
    } else {
        Arc::new(BTreeMap::new())
    };
    let mut result_ledger = prior.map_or_else(QuotaSet::default, |(before, _)| {
        before.result_ledger.clone()
    });
    let mut result_fact_ledger = prior.map_or_else(QuotaSet::default, |(before, _)| {
        before.result_fact_ledger.clone()
    });
    let fact_count = prior.map_or(0, |(before, _)| before.result_facts.len());
    let fact_metadata = (fact_count as u64)
        .checked_mul(std::mem::size_of::<Arc<TerminalResult>>() as u64)
        .ok_or_else(|| budget("result fact cache metadata"))?;
    b.work(fact_metadata)?;
    b.stage(fact_metadata)?;
    b.resident(fact_metadata)?;
    let mut result_facts = prior.map_or_else(Vec::new, |(before, _)| before.result_facts.clone());
    require(results.len() <= 4096, "retained result fact count")?;
    let new_key = prior.map(|(_, frame)| frame.command_id.to_string());
    let entries = if let Some((_, frame)) = prior {
        b.stage(32)?;
        vec![(
            new_key
                .as_deref()
                .ok_or_else(|| invalid("ordinary result key missing"))?,
            &frame.terminal,
        )]
    } else {
        results.entries(b)?
    };
    for (key, reference) in entries {
        let terminal: TerminalResult =
            codec::read(storage, reference, project, Role::TerminalResult, b).await?;
        require(
            key == terminal.command_id.to_string()
                && terminal.from.session == root.cursor.session
                && terminal.to.session == root.cursor.session
                && terminal.to.seq <= root.cursor.seq
                && terminal.published_revision.value() <= generation,
            "terminal exact identity/cursors",
        )?;
        require(
            terminal.wal_sequence > 0 && terminal.from.seq <= terminal.to.seq,
            "settled fact ordinal/cursor bounds",
        )?;
        terminal.request.check(project, Role::Request)?;
        terminal.actual_diff.check(project, Role::Diff)?;
        terminal.snapshot_catalog.check(project, Role::Catalog)?;
        terminal.snapshot_settings.check(project, Role::Settings)?;
        terminal
            .snapshot_selected_resource_catalog
            .check(project, Role::Catalog)?;
        terminal
            .snapshot_archive
            .check(project, Role::ResourceArchive)?;
        terminal
            .snapshot_selected_archive
            .check(project, Role::ResourceArchive)?;

        require(
            terminal.snapshot_folders.is_some() == terminal.snapshot_selected_folders.is_some()
                && (terminal.snapshot_folders.is_none() || root.folders.is_some()),
            "settled fact Folders explicit shape/continuity",
        )?;
        for reference in [
            &terminal.snapshot_folders,
            &terminal.snapshot_selected_folders,
        ]
        .into_iter()
        .flatten()
        {
            reference.check(project, Role::Folders)?;
        }
        require(
            terminal.snapshot_owners.len() <= MAX_ACTIVE_AUTHORS
                && terminal.snapshot_saved.len() <= MAX_ACTIVE_AUTHORS
                && terminal.changed_images.len() <= MAX_ACTIVE_AUTHORS,
            "settled fact metadata bounds",
        )?;
        match terminal.outcome {
            TerminalOutcome::Author {
                status: crate::ProjectSessionEditStatus::AcceptedInSession,
            } => {}
            TerminalOutcome::Publication {
                status: crate::ProjectCommandStatus::Applied,
                saved_through,
            } => {
                require(
                    saved_through.session == terminal.from.session
                        && saved_through.seq <= terminal.from.seq
                        && terminal.from == terminal.to,
                    "publication settled fact cursors",
                )?;
            }
            _ => return Err(invalid("settled fact outcome")),
        }
        required.record_verified(reference, b)?;
        result_fact_ledger =
            admit_result_facts(&result_fact_ledger, project, &[reference.clone()], b)?;
        let metadata = reference
            .length
            .checked_add(128)
            .ok_or_else(|| budget("fact cache metadata"))?;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        result_facts.push(Arc::new(terminal.clone()));
        // The exact Terminal remains in ResultIndex. Its Request/Diff fields now
        // act only as commitments for retired result details. Other history,
        // uncovered WAL and latest Save proof readers keep their own dependencies.
        if terminal.wal_sequence < root.expired_result_snapshots_through {
            continue;
        }
        let request: RequestData =
            codec::read(storage, &terminal.request, project, Role::Request, b).await?;
        let changes: Vec<crate::ProjectChange> =
            codec::read(storage, &terminal.actual_diff, project, Role::Diff, b).await?;
        required.record_verified(&terminal.request, b)?;
        required.record_verified(&terminal.actual_diff, b)?;
        result_ledger = admit_result_details(
            &result_ledger,
            project,
            &[terminal.actual_diff.clone(), terminal.request.clone()],
            b,
        )?;
        match (request, terminal.outcome) {
            (
                RequestData::Author { value: original },
                TerminalOutcome::Author {
                    status: crate::ProjectSessionEditStatus::AcceptedInSession,
                },
            ) => {
                require(
                    original.command.command_id == terminal.command_id
                        && !original.command.dry_run
                        && original.expected == terminal.from
                        && author_binding(&original, b)? == terminal.binding,
                    "author terminal full original binding",
                )?;
                let row_bytes = (std::mem::size_of::<AuthorReceipt>()
                    + 4 * std::mem::size_of::<usize>()) as u64;
                b.work(row_bytes)?;
                b.stage(row_bytes)?;
                b.resident(row_bytes)?;
                let key = original.command.command_id;
                let position = receipts
                    .binary_search_by_key(&key, |row: &Arc<AuthorReceipt>| row.0.command.command_id)
                    .map_or_else(
                        |position| Ok(position),
                        |_| Err(invalid("duplicate verified author receipt")),
                    )?;
                receipts.insert(
                    position,
                    Arc::new((
                        original,
                        crate::ProjectSessionEditResult {
                            command_id: terminal.command_id,
                            status: crate::ProjectSessionEditStatus::AcceptedInSession,
                            published_revision: terminal.published_revision,
                            from: terminal.from,
                            to: terminal.to,
                            changes,
                            history: terminal.history_summary,
                            diagnostics: Vec::new(),
                        },
                    )),
                );
            }
            (
                RequestData::Save {
                    value: original,
                    expected,
                    history,
                },
                TerminalOutcome::Publication {
                    status: crate::ProjectCommandStatus::Applied,
                    saved_through,
                },
            ) => {
                require(prior.is_none(), "ordinary result must be author outcome")?;
                require(
                    original.command_id == terminal.command_id
                        && !original.dry_run
                        && original.merge_key.is_none()
                        && (expected == saved_through
                            || (matches!(
                                original.command,
                                crate::ProjectCommand::SaveSettings
                                    | crate::ProjectCommand::CommitWorkingCopy { .. }
                            ) && saved_through.session == expected.session
                                && saved_through.seq <= expected.seq))
                        && expected.session == terminal.from.session
                        && expected.seq <= terminal.from.seq
                        && terminal.from == terminal.to
                        && save_binding(&original, expected, history, b)? == terminal.binding,
                    "publication terminal frozen original/completion source",
                )?;
                let map_bytes = (12
                    * std::mem::size_of::<(crate::ProjectCommandId, (BlobId, SavedReceipt))>()
                    + 128) as u64;
                b.work(map_bytes)?;
                b.stage(map_bytes)?;
                b.resident(map_bytes)?;
                let principal_bytes =
                    encode(&original.principal, Role::Request.cap(), b)?.len() as u64;
                b.work(principal_bytes)?;
                b.stage(principal_bytes)?;
                b.resident(principal_bytes)?;
                let principal = Arc::new(original.principal);
                Arc::get_mut(&mut save_receipts)
                    .ok_or_else(|| invalid("fresh Save receipts unexpectedly shared"))?
                    .insert(
                        terminal.command_id,
                        (
                            terminal.binding,
                            SavedReceipt {
                                saved_through,
                                principal: Some(principal),
                                command: crate::ProjectCommandResult {
                                    command_id: terminal.command_id,
                                    status: crate::ProjectCommandStatus::Applied,
                                    revision: terminal.published_revision,
                                    diff: crate::ProjectDiff {
                                        from_revision: original.expected_revision,
                                        to_revision: terminal.published_revision,
                                        changes,
                                        history: terminal.history_summary.clone(),
                                    },
                                    history: terminal.history_summary,
                                    diagnostics: Vec::new(),
                                },
                            },
                        ),
                    );
            }
            _ => return Err(invalid("terminal request/outcome kind mismatch")),
        }
    }
    // This is after the last state I/O, including original-path entries and
    // receipts. Previously borrowed N roots cannot outlive a current rule loss.
    if let Some(reuse) = &images.entry_reuse {
        reuse.finish_reuse_validation(&domain_catalog, domains, b)?;
    }
    // Changed列在原load pass登记全部node/value；不变列从同列完整prior闭包继承。
    for (_, fact) in &images.ledger.ledger_facts {
        if let Some(reference) = &fact.reference {
            required.record_verified(reference, b)?;
        }
    }
    let required = required.finish(b)?;
    let binding_bytes = (2 * std::mem::size_of::<ObjectRef>() + std::mem::size_of::<u64>()) as u64;
    b.work(binding_bytes)?;
    b.stage(binding_bytes)?;
    b.resident(binding_bytes)?;
    let registry_bytes = (domains.len() as u64)
        .checked_mul(std::mem::size_of::<Arc<dyn ProjectDomainAdapter>>() as u64)
        .and_then(|n| {
            n.checked_add(
                (std::mem::size_of::<Vec<Arc<dyn ProjectDomainAdapter>>>()
                    + std::mem::size_of::<BTreeMap<ImageId, ResolvedImage>>()
                    + std::mem::size_of::<Vec<ExactImageProfile>>()
                    + 4 * std::mem::size_of::<usize>()
                    + 128) as u64,
            )
        })
        .ok_or_else(|| budget("validated replay carrier metadata"))?;
    b.work(registry_bytes)?;
    b.stage(registry_bytes)?;
    b.resident(registry_bytes)?;
    let domain_registry = domains.to_vec();
    let exact_profiles = entry_reuse::retain_exact_profiles(images.exact, b)?;
    let resolved_images = Arc::new(images.resolved);
    let causes = images.causes;
    Ok(ValidatedState {
        required,
        coverage: None,
        reference: reference.clone(),
        publication: publication.clone(),
        generation,
        root,
        catalog_value,
        selected_resource_catalog_ref,
        selected_resource_catalog_value,
        archive_value,
        selected_archive_value,
        folders_value: Arc::new(folders_value),
        selected_folders_value: Arc::new(selected_folders_value),
        selected_settings_value: Arc::new(selected_settings_value),
        state: author_state,
        settings,
        folders,
        selected_folders,
        author,
        saved,
        images: image_index,
        results,
        result_ledger,
        result_fact_ledger,
        result_facts,
        history_ledger,
        history_baseline,
        owners,
        selections,
        history,
        causes,
        resolved_images,
        exact_profiles,
        domain_registry,
        save_receipts,
        receipts,
    })
}

// Some 经实际 CAS 读取，None 仅产生规范的旧 seed 地址。
// 调用方只能将 Some 分支加入已验证字节库存。
pub(super) async fn read_folders<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: Option<&ObjectRef>,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<(
    crate::history::reference_folders::DecodedFolderState,
    ObjectRef,
)> {
    let value = match reference {
        Some(reference) => codec::read(storage, reference, project, Role::Folders, b).await?,
        None => crate::history::reference_folders::seed(catalog, b)?,
    };
    let state = crate::history::reference_folders::validate_state(&value, catalog, b)?;
    let effective = match reference {
        Some(reference) => reference.clone(),
        None => crate::history::reference_folders::computed_ref(project, &value, b)?,
    };
    Ok((state, effective))
}

// Legacy roots had a single immutable Settings identity. New roots always carry
// an explicit logical selection; callers additionally enforce chain continuity.
fn selected_resource_catalog(root: &StateRoot) -> &ObjectRef {
    &root.selected_resource_catalog
}
fn selected_settings(root: &StateRoot) -> &ObjectRef {
    root.selected_settings.as_ref().unwrap_or(&root.settings)
}
// Historical Settings sources retain all immutable project structure. Save can
// only append revisions and change selected pins/times; it cannot license an old
// effect to invent permissions, owners, paths, or rewrite existing revision data.
fn verify_settings_catalog_source(
    old: &db::ResourceCatalog,
    current: &db::ResourceCatalog,
) -> Result<()> {
    require(
        old.schema_version == current.schema_version
            && old.project_id == current.project_id
            && old.project_manifest_hash == current.project_manifest_hash
            && old.created_at == current.created_at
            && old.updated_at <= current.updated_at
            && old.checkpoints == current.checkpoints
            && old.policies == current.policies
            && old.assets.len() <= MAX_ACTIVE_AUTHORS
            && current.assets.len() <= MAX_ACTIVE_AUTHORS
            && current
                .assets
                .len()
                .checked_add(current.retired_assets.len())
                .is_some_and(|n| n <= MAX_KNOWN_RESOURCE_IDENTITIES)
            && old
                .revisions
                .iter()
                .all(|(id, value)| current.revisions.get(id) == Some(value)),
        "original Catalog immutable known identity/revision lineage",
    )?;
    for (id, value) in old.assets.iter().chain(&old.retired_assets) {
        let actual = current
            .assets
            .get(id)
            .or_else(|| current.retired_assets.get(id))
            .ok_or_else(|| invalid("original known owner identity removed"))?;
        require(
            value.id == *id
                && actual.id == *id
                && value.kind == actual.kind
                && value.created_at == actual.created_at,
            "original static owner identity changed",
        )?;
    }
    Ok(())
}
fn charge_settings_candidate(catalog: &ObjectRef, b: &mut Budget) -> Result<()> {
    let bytes = catalog
        .length
        .checked_mul(4)
        .ok_or_else(|| budget("Settings candidate size"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}
fn authorize_entry(
    state: &ProjectResourceState,
    principal: &cell_permission::PrincipalContext,
    entry: &crate::ProjectChangeSet,
    undo: bool,
) -> Result<()> {
    for required in entry.authorization_requirements(undo) {
        require(
            state
                .catalog
                .policies
                .authorize(cell_permission::AuthorizationRequest::new(
                    principal,
                    &required.capability,
                    &required.scope,
                ))
                .is_allowed(),
            "Settings/history authorization",
        )?;
    }
    Ok(())
}

async fn validate_stack_endpoints<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    value: &ValidatedState,
    b: &mut Budget,
) -> Result<()> {
    let token = crate::history::reference_resources::resource_projection_token(
        value.catalog_value.as_ref(),
        b,
    )?;
    let mut paths = AssetPathsReplay::new(
        token,
        value.selected_resource_catalog_ref.clone(),
        value.root.archive.clone(),
        value.root.selected_archive.clone(),
    );
    paths.register(&value.root.catalog, value.catalog_value.as_ref(), b)?;
    paths.register(
        &value.selected_resource_catalog_ref,
        value.selected_resource_catalog_value.as_ref(),
        b,
    )?;
    for entry in value.history.iter_undo().chain(value.history.iter_redo()) {
        paths
            .read_effect(
                storage,
                &ObjectBatch::default(),
                project,
                &entry
                    .reference_entry()
                    .ok_or_else(|| invalid("history path effect missing"))?
                    .effect,
                b,
            )
            .await?;
    }
    fn walk<'a>(
        mut owners: BTreeMap<AssetId, AuthorOwner>,
        mut settings: ObjectRef,
        mut folders: ObjectRef,
        mut archive: ObjectRef,
        paths: &AssetPathsReplay,
        mut path_token: BlobId,
        entries: impl Iterator<Item = &'a crate::ProjectChangeSet>,
        undo: bool,
    ) -> Result<()> {
        for entry in entries {
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("history semantic evidence missing"))?
                .effect;
            match effect {
                Effect::ResourceTopology {
                    before,
                    after,
                    before_owners,
                    after_owners,
                    ..
                } => {
                    let (source, target, old, new) = if undo {
                        (after, before, after_owners, before_owners)
                    } else {
                        (before, after, before_owners, after_owners)
                    };
                    require(
                        path_token == paths.token(&source.catalog)?
                            && folders == source.folders
                            && archive == source.archive
                            && settings == source.settings
                            && owners.len() == old.len()
                            && old
                                .iter()
                                .all(|o| owners.get(&o.owner).is_some_and(|a| same_owner(o, a))),
                        "topology history complete semantic source",
                    )?;
                    owners = new.iter().map(|o| (o.owner, o.clone())).collect();
                    path_token = paths.token(&target.catalog)?;
                    folders = target.folders.clone();
                    archive = target.archive.clone();
                    settings = target.settings.clone();
                }
                Effect::AssetPaths {
                    before_catalog,
                    after_catalog,
                    before_folders,
                    after_folders,
                    before_archive,
                    before_settings,
                    ..
                } => {
                    let (old_folders, new_folders) = if undo {
                        (after_folders, before_folders)
                    } else {
                        (before_folders, after_folders)
                    };
                    require(
                        folders == *old_folders
                            && archive == *before_archive
                            && settings == *before_settings,
                        "joint path history full source context",
                    )?;
                    folders = new_folders.clone();
                    let (source, target) = if undo {
                        (after_catalog, before_catalog)
                    } else {
                        (before_catalog, after_catalog)
                    };
                    require(
                        path_token == paths.token(source)?,
                        "AssetPaths history semantic source",
                    )?;
                    path_token = paths.token(target)?;
                }
                Effect::Folders {
                    before,
                    after,
                    before_catalog,
                    before_archive,
                    before_settings,
                    ..
                } => {
                    require(
                        archive == *before_archive && settings == *before_settings,
                        "Folders history original Archive/Settings",
                    )?;
                    require(
                        path_token == paths.token(before_catalog)?,
                        "Folders history original asset path context",
                    )?;
                    let (source, target) = if undo {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    require(
                        folders == *source,
                        "Folders history exact semantic endpoint",
                    )?;
                    folders = target.clone();
                }
                Effect::Settings {
                    before,
                    after,
                    before_catalog,
                    before_folders,
                    before_archive,
                    ..
                } => {
                    require(
                        archive == *before_archive,
                        "Settings history original Archive",
                    )?;
                    require(
                        folders == *before_folders && path_token == paths.token(before_catalog)?,
                        "Settings history original folder/path context",
                    )?;
                    let (source, target) = if undo {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    require(
                        settings == *source,
                        "Settings history exact semantic endpoint",
                    )?;
                    settings = target.clone();
                }
                Effect::Domain {
                    owner,
                    before,
                    after,
                    before_revision,
                    after_revision,
                    ..
                }
                | Effect::DomainFull {
                    owner,
                    before,
                    after,
                    before_revision,
                    after_revision,
                    ..
                } => {
                    let (source, target, source_revision, target_revision) = if undo {
                        (after, before, after_revision, before_revision)
                    } else {
                        (before, after, before_revision, after_revision)
                    };
                    let slot = owners
                        .get_mut(owner)
                        .ok_or_else(|| invalid("history endpoint owner"))?;
                    require(
                        slot.image == *source && slot.revision == *source_revision,
                        "history path does not reach current semantic endpoint",
                    )?;
                    slot.image = *target;
                    slot.revision = *target_revision;
                }
                Effect::SavedSelection {
                    owners: selected,
                    settings: settings_edge,
                    folders: folders_edge,
                    resource_catalog: paths_edge,
                    archive: archive_edge,
                    ..
                } => {
                    if let Some(edge) = archive_edge {
                        require(
                            archive == edge.after,
                            "Saved history Archive author endpoint",
                        )?;
                    }
                    if let Some(edge) = paths_edge {
                        require(
                            path_token == paths.token(&edge.after)?,
                            "Saved history path endpoint",
                        )?;
                    }
                    if let Some(edge) = folders_edge {
                        require(
                            folders == edge.after,
                            "Folders Saved history semantic endpoint",
                        )?;
                    }
                    if let Some(edge) = settings_edge {
                        require(
                            settings == edge.after,
                            "Settings Saved history semantic endpoint",
                        )?;
                    }
                    for edge in selected {
                        if let Some(after) = &edge.after {
                            if let Some(owner) = owners.get(&edge.owner) {
                                require(
                                    owner.image == after.image
                                        && owner.revision == after.author_revision,
                                    "Saved history active body endpoint",
                                )?;
                            } else {
                                require(
                                    paths_edge.is_some(),
                                    "Saved history nonactive body needs inventory context",
                                )?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    walk(
        value.owners.clone(),
        value.root.settings.clone(),
        value.folders.clone(),
        value.root.archive.clone(),
        &paths,
        token,
        value.history.iter_undo().rev(),
        true,
    )?;
    walk(
        value.owners.clone(),
        value.root.settings.clone(),
        value.folders.clone(),
        value.root.archive.clone(),
        &paths,
        token,
        value.history.iter_redo().rev(),
        false,
    )
}
fn history_entry_ids(
    history: &db::OperationHistory<crate::ProjectChangeSet>,
    undo: bool,
) -> Result<Vec<BlobId>> {
    let entries = if undo {
        history.iter_undo()
    } else {
        history.iter_redo()
    };
    entries
        .map(|e| {
            e.reference_entry()
                .map(|r| r.reference.digest)
                .ok_or_else(|| invalid("history projection source missing"))
        })
        .collect()
}
fn same_owner(a: &AuthorOwner, b: &AuthorOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.revision == b.revision
        && a.auxiliary == b.auxiliary
        && a.pinned_content == b.pinned_content
}
fn same_index(a: &IndexRoot, b: &IndexRoot) -> bool {
    a.tree == b.tree && a.count == b.count
}
fn same_saved(a: &SavedOwner, b: &SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
async fn verify_frame<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    frame_ref: &ObjectRef,
    frame: &WalFrame,
    before: &ValidatedState,
    after: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<Option<VerifiedCoverage>> {
    if matches!(frame.kind, WalKind::Save) {
        require(
            frame.from == before.root.cursor && frame.to == after.root.cursor,
            "Save WAL current cursor",
        )?;
        return Box::pin(save::verify(
            storage,
            project,
            frame_ref,
            frame,
            after,
            domains,
            before.history.limits(),
            b,
        ))
        .await
        .map(Some);
    }
    require(frame.save.is_none(), "ordinary WAL carries Save proof")?;
    require(
        frame.from == before.root.cursor && frame.to == after.root.cursor,
        "WAL author cursor continuity",
    )?;
    require(
        frame.from.session == frame.epoch && frame.to.session == frame.epoch,
        "WAL author session",
    )?;
    require(
        before.root.selected_settings.is_none() || after.root.selected_settings.is_some(),
        "ordinary WAL cannot remove explicit Settings selection",
    )?;
    require(
        (before.root.folders.is_none() || after.root.folders.is_some())
            && (before.root.selected_folders.is_none() || after.root.selected_folders.is_some()),
        "ordinary WAL cannot remove explicit Folders roots",
    )?;

    let terminal: TerminalResult =
        codec::read(storage, &frame.terminal, project, Role::TerminalResult, b).await?;
    require(
        terminal.command_id == frame.command_id
            && terminal.binding == frame.binding
            && terminal.from == frame.from
            && terminal.to == frame.to
            && terminal.snapshot_catalog == after.root.catalog
            && terminal.snapshot_settings == after.root.settings
            && terminal.snapshot_folders == after.root.folders
            && terminal.snapshot_selected_folders == after.root.selected_folders
            && terminal.snapshot_selected_resource_catalog == after.root.selected_resource_catalog
            && terminal.snapshot_archive == after.root.archive
            && terminal.snapshot_selected_archive == after.root.selected_archive
            && terminal.snapshot_owners.len() == after.owners.len()
            && terminal.snapshot_saved.len() == after.selections.len()
            && terminal.snapshot_owners.iter().all(|value| {
                after
                    .owners
                    .get(&value.owner)
                    .is_some_and(|actual| same_owner(value, actual))
            })
            && terminal.snapshot_saved.iter().all(|value| {
                after
                    .selections
                    .get(&value.owner)
                    .is_some_and(|actual| same_saved(value, actual))
            })
            && terminal
                .snapshot_owners
                .windows(2)
                .all(|w| w[0].owner < w[1].owner)
            && terminal
                .snapshot_saved
                .windows(2)
                .all(|w| w[0].owner < w[1].owner),
        "WAL terminal binding/cursors/actual snapshots",
    )?;
    let request_data: RequestData =
        codec::read(storage, &terminal.request, project, Role::Request, b).await?;
    let RequestData::Author { value: original } = request_data else {
        return Err(invalid("expected original author request"));
    };
    require(
        original.command.command_id == frame.command_id && original.expected == frame.from,
        "WAL original request",
    )?;
    b.work(128)?;
    b.stage(128)?;
    b.resident(128)?;
    results_delta::verify_result_append(
        &before.results,
        &after.results,
        &frame.command_id.to_string(),
        &frame.terminal,
        b,
    )?;
    let changes: Vec<crate::ProjectChange> =
        codec::read(storage, &terminal.actual_diff, project, Role::Diff, b).await?;
    let old_undo = history_entry_ids(&before.history, true)?;
    let old_redo = history_entry_ids(&before.history, false)?;
    let new_undo = history_entry_ids(&after.history, true)?;
    let new_redo = history_entry_ids(&after.history, false)?;
    match frame.kind {
        WalKind::ResultOnly => {
            require(
                frame.from == frame.to
                    && before.root.catalog == after.root.catalog
                    && before.root.settings == after.root.settings
                    && selected_settings(&before.root) == selected_settings(&after.root)
                    && before.root.selected_resource_catalog
                        == after.root.selected_resource_catalog
                    && before.root.folders == after.root.folders
                    && before.root.selected_folders == after.root.selected_folders
                    && before.state.folders == after.state.folders
                    && before.state.tombstones == after.state.tombstones
                    && same_index(&before.root.saved, &after.root.saved)
                    && same_index(&before.root.author, &after.root.author)
                    && same_index(&before.root.images, &after.root.images)
                    && before.root.history == after.root.history
                    && changes.is_empty(),
                "no-op changed author/history",
            )?;
            if let crate::ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest,
            } = &original.command.command
            {
                require(
                    *expected_manifest == before.root.settings.digest
                        && settings == &before.settings
                        && !original.command.dry_run
                        && original.command.merge_key.is_none(),
                    "Settings exact no-op source",
                )?;
                charge_settings_candidate(&before.root.catalog, b)?;
                crate::history::reference_folders::reserve_state(&before.state, 1, b)?;
                let change = crate::settings::settings_change(
                    &before.state,
                    settings,
                    crate::history::reference_settings::logical_id(
                        project,
                        &original,
                        &before.root.settings,
                        b,
                    )?,
                    &original.command.label,
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            if crate::history::reference_asset_paths::is_joint_path_command(
                &before.state,
                &original.command.command,
            ) {
                let change = crate::history::reference_asset_paths::change_with_request(
                    &before.state,
                    &original,
                    crate::history::reference_asset_paths::logical_id(
                        project,
                        &original,
                        &before.root.catalog,
                        b,
                    )?,
                    b,
                )?;
                require(
                    change.operations().is_empty()
                        && change.forward_changes().is_empty()
                        && change.reverse_changes().is_empty(),
                    "asset paths exact no-op candidate",
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            if crate::history::reference_folders::capability(&original.command.command).is_some() {
                require(
                    !original.command.dry_run && original.command.merge_key.is_none(),
                    "Folders no-op original input",
                )?;
                let change = crate::history::reference_folders::change(
                    &before.state,
                    &original.command.command,
                    crate::history::reference_folders::logical_id(
                        project,
                        &original,
                        &before.folders,
                        b,
                    )?,
                    &original.command.label,
                    b,
                )?;
                require(
                    change.operations().is_empty()
                        && change.forward_changes().is_empty()
                        && change.reverse_changes().is_empty(),
                    "Folders exact no-op candidate",
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            let crate::ProjectCommand::ApplySemanticAction { asset, request } =
                &original.command.command
            else {
                return Err(invalid("result-only command profile"));
            };
            let adapter = runtime::adapter(&before.state, *asset, domains)?;
            crate::external_plan::authorize(
                &before.state,
                &original.command.principal,
                "project.domain.edit",
                Some(*asset),
            )?;
            let copy = before
                .state
                .working_copies
                .get(asset)
                .ok_or_else(|| invalid("no-op owner"))?;
            let reducer = copy
                .bytes
                .working_state()
                .ok_or_else(|| invalid("no-op reducer"))?;
            require(
                adapter.supports_noop_action(request),
                "domain did not opt in to no-op proof",
            )?;
            let prepare_context = crate::ProjectDomainPrepareContext::new(
                project,
                *asset,
                original.command.command_id,
                original.expected,
            );
            let prepared = reducer
                .prepare_action_with_context(
                    *asset,
                    copy.revision,
                    request,
                    Some(&prepare_context),
                )?
                .ok_or_else(|| invalid("no-op action unsupported"))?;
            require(
                crate::domain::verified_noop_action(
                    reducer.as_ref(),
                    *asset,
                    copy.revision,
                    request,
                    &prepared,
                )?,
                "disk no-op proof failed",
            )?;
        }
        WalKind::Execute | WalKind::Undo | WalKind::Redo => {
            require(
                frame.from.seq.checked_add(1) == Some(frame.to.seq),
                "mutation cursor step",
            )?;
            let (entry, undo) = match frame.kind {
                WalKind::Execute => {
                    let step = after
                        .history
                        .next_undo()
                        .ok_or_else(|| invalid("execute has no new entry"))?;
                    let stored = step
                        .reference_entry()
                        .ok_or_else(|| invalid("execute immutable entry"))?;
                    require(
                        stored.request == terminal.request,
                        "execute creator original request",
                    )?;
                    require(
                        new_redo.is_empty() && !new_undo.is_empty(),
                        "execute stack transition",
                    )?;
                    let retained = &new_undo[..new_undo.len() - 1];
                    require(
                        retained.len() <= old_undo.len()
                            && retained == &old_undo[old_undo.len() - retained.len()..],
                        "execute may only trim oldest undo prefix",
                    )?;
                    (step, false)
                }
                WalKind::Undo => {
                    require(
                        matches!(original.command.command, crate::ProjectCommand::Undo),
                        "undo request kind",
                    )?;
                    let step = before
                        .history
                        .next_undo()
                        .ok_or_else(|| invalid("undo source top"))?;
                    require(
                        !old_undo.is_empty()
                            && new_undo == old_undo[..old_undo.len() - 1]
                            && new_redo.len() == old_redo.len() + 1
                            && new_redo[..old_redo.len()] == old_redo
                            && new_redo.last() == old_undo.last(),
                        "undo moves exact original immutable entry",
                    )?;
                    (step, true)
                }
                WalKind::Redo => {
                    require(
                        matches!(original.command.command, crate::ProjectCommand::Redo),
                        "redo request kind",
                    )?;
                    let step = before
                        .history
                        .next_redo()
                        .ok_or_else(|| invalid("redo source top"))?;
                    require(
                        !old_redo.is_empty()
                            && new_redo == old_redo[..old_redo.len() - 1]
                            && new_undo.len() == old_undo.len() + 1
                            && new_undo[..old_undo.len()] == old_undo
                            && new_undo.last() == old_redo.last(),
                        "redo moves exact original immutable entry",
                    )?;
                    (step, false)
                }
                _ => return Err(invalid("WAL dispatch")),
            };
            require(
                frame.entry.as_ref() == entry.reference_entry().map(|e| &e.reference),
                "WAL exact entry/move reference",
            )?;
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("entry source proof"))?
                .effect;
            authorize_entry(&before.state, &original.command.principal, entry, undo)?;
            if let Effect::Folders {
                before_archive,
                before_settings,
                before_catalog,
                before: old,
                after: new,
                ..
            } = effect
            {
                let original_paths: db::ResourceCatalog =
                    codec::read(storage, before_catalog, project, Role::Catalog, b).await?;
                require(
                    crate::history::reference_asset_paths::same_paths(
                        before.catalog_value.as_ref(),
                        &original_paths,
                    ) && (!matches!(frame.kind, WalKind::Execute)
                        || *before_catalog == before.root.catalog),
                    "Folders WAL original raw source and path context",
                )?;
                let (source, target) = if undo { (new, old) } else { (old, new) };
                require(
                    before.root.archive == *before_archive
                        && after.root.archive == *before_archive
                        && before.root.settings == *before_settings
                        && after.root.settings == *before_settings
                        && before.folders == *source
                        && after.root.folders.as_ref() == Some(target)
                        && after.root.selected_folders.is_some()
                        && before.selected_folders == after.selected_folders
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.root.catalog == after.root.catalog
                        && before.root.settings == after.root.settings
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "Folders WAL exact endpoints and unchanged metadata/owner selections",
                )?;
                // 只有首个目录命令可以把旧 seed 物化为显式根。
                require(
                    before.root.selected_folders == after.root.selected_folders
                        || (before.root.folders.is_none()
                            && before.root.selected_folders.is_none()
                            && matches!(frame.kind, WalKind::Execute)
                            && after.root.selected_folders.as_ref()
                                == Some(&before.selected_folders)),
                    "Folders WAL exact selected root shape",
                )?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3016: "))?;
                return Ok(None);
            }
            if let Effect::AssetPaths {
                before_catalog,
                after_catalog,
                before_folders,
                after_folders,
                before_archive,
                before_settings,
                ..
            } = effect
            {
                let (source_catalog, target_catalog, source_folders, target_folders) = if undo {
                    (after_catalog, before_catalog, after_folders, before_folders)
                } else {
                    (before_catalog, after_catalog, before_folders, after_folders)
                };
                let old: db::ResourceCatalog =
                    codec::read(storage, source_catalog, project, Role::Catalog, b).await?;
                let new: db::ResourceCatalog =
                    codec::read(storage, target_catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == *source_folders
                        && after.folders == *target_folders
                        && before.root.archive == *before_archive
                        && after.root.archive == *before_archive
                        && before.root.settings == *before_settings
                        && after.root.settings == *before_settings
                        && crate::history::reference_asset_paths::same_paths(
                            before.catalog_value.as_ref(),
                            &old,
                        )
                        && crate::history::reference_asset_paths::same_paths(
                            after.catalog_value.as_ref(),
                            &new,
                        )
                        && (!matches!(frame.kind, WalKind::Execute)
                            || before.root.catalog == *before_catalog)
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.root.selected_archive == after.root.selected_archive
                        && before.root.selected_folders == after.root.selected_folders
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "joint path WAL exact original source/owned endpoints",
                )?;
                let candidate = crate::history::reference_asset_paths::project_catalog_paths(
                    before.catalog_value.as_ref(),
                    &new,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    candidate.as_ref(),
                    &after.root.catalog,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L3076: "))?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3088: "))?;
                return Ok(None);
            }
            if let Effect::ResourceTopology {
                before: old,
                after: new,
                before_owners,
                after_owners,
                source,
                ..
            } = effect
            {
                let (start, target, old_owners, new_owners) = if undo {
                    (new, old, after_owners, before_owners)
                } else {
                    (old, new, before_owners, after_owners)
                };
                let old_catalog: db::ResourceCatalog =
                    codec::read(storage, &start.catalog, project, Role::Catalog, b).await?;
                let target_catalog: db::ResourceCatalog =
                    codec::read(storage, &target.catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == start.folders
                        && after.folders == target.folders
                        && before.root.archive == start.archive
                        && after.root.archive == target.archive
                        && before.root.settings == start.settings
                        && after.root.settings == target.settings
                        && crate::history::reference_resources::resource_projection_token(
                            before.catalog_value.as_ref(),
                            b,
                        )? == crate::history::reference_resources::resource_projection_token(
                            &old_catalog,
                            b,
                        )?
                        && crate::history::reference_resources::resource_projection_token(
                            after.catalog_value.as_ref(),
                            b,
                        )? == crate::history::reference_resources::resource_projection_token(
                            &target_catalog,
                            b,
                        )?
                        && before.owners.len() == old_owners.len()
                        && old_owners.iter().all(|o| {
                            before
                                .owners
                                .get(&o.owner)
                                .is_some_and(|a| same_owner(o, a))
                        })
                        && after.owners.len() == new_owners.len()
                        && new_owners
                            .iter()
                            .all(|o| after.owners.get(&o.owner).is_some_and(|a| same_owner(o, a)))
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.root.selected_archive == after.root.selected_archive
                        && before.root.selected_folders == after.root.selected_folders
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.saved, &after.root.saved),
                    "topology WAL exact semantic endpoints/selections",
                )?;
                if matches!(frame.kind, WalKind::Execute) {
                    require(
                        source.source == before.reference
                            && old.catalog == before.root.catalog
                            && source.header.cursor == before.root.cursor,
                        "topology Execute exact original raw source",
                    )?;
                }
                crate::history::reference_folders::reserve_state(&before.state, 1, b)?;
                crate::history::reference_settings::reserve_catalog_copy(
                    &before.state.catalog,
                    1,
                    b,
                )?;
                let mut candidate = before.state.clone();
                let mut replay = entry.clone();
                use db::ReversibleOperation;
                if undo {
                    replay.revert(&mut candidate).map_err(io)?;
                } else {
                    replay.apply(&mut candidate).map_err(io)?;
                }
                crate::history::reference_resources::normalize_active_from_sparse(
                    &mut candidate,
                    &after.owners,
                    &before.selections,
                )?;
                require(
                    candidate.folders == after.state.folders
                        && candidate.tombstones == after.state.tombstones
                        && candidate.entrypoints == after.state.entrypoints,
                    "topology WAL actual narrow state transition",
                )?;
                let raw = crate::history::reference_resources::raw_resource_candidate(
                    before.catalog_value.as_ref(),
                    &candidate,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    raw.as_ref(),
                    &after.root.catalog,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L3193: "))?;
                // 原Entry Diff属于original SourceSaved；终态回执视图属于当前重排后的SparseSaved。
                let original_changes = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                let expected = crate::history::reference_resources::resource_transition_changes(
                    original_changes,
                    &before.owners,
                    &after.owners,
                    &before.selections,
                    b,
                )?;
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3213: "))?;
                return Ok(None);
            }
            if let Effect::Settings {
                before_archive,
                before_catalog,
                before_folders,
                before: old,
                after: new,
                ..
            } = effect
            {
                let original_paths: db::ResourceCatalog =
                    codec::read(storage, before_catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == *before_folders
                        && crate::history::reference_asset_paths::same_paths(
                            before.catalog_value.as_ref(),
                            &original_paths,
                        )
                        && (!matches!(frame.kind, WalKind::Execute)
                            || *before_catalog == before.root.catalog),
                    "Settings WAL original raw source/folder/path context",
                )?;
                let (source, target) = if undo { (new, old) } else { (old, new) };
                require(
                    before.root.archive == *before_archive
                        && after.root.archive == *before_archive
                        && before.root.settings == *source
                        && after.root.settings == *target
                        && after.root.selected_settings.is_some()
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && before.root.folders == after.root.folders
                        && before.root.selected_folders == after.root.selected_folders
                        && before.root.selected_resource_catalog
                            == after.root.selected_resource_catalog
                        && before.state.folders == after.state.folders
                        && before.state.tombstones == after.state.tombstones
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "Settings WAL exact endpoints and unchanged owner selections",
                )?;
                // UndoSave reifies logical pins only in state. The immutable
                // Settings effect and WAL Catalog retain the exact raw pins;
                // apply metadata over the verified raw source, never over the
                // interpreted logical Catalog or an older effect endpoint.
                let candidate = crate::history::reference_settings::project_catalog_metadata(
                    before.catalog_value.as_ref(),
                    &after.state,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    candidate.as_ref(),
                    &after.root.catalog,
                    b,
                )
                .map_err(|error| exact_context(error, "cold load.rs original L3271: "))?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3283: "))?;
                return Ok(None);
            }
            require(
                before.root.archive == after.root.archive
                    && before.root.catalog == after.root.catalog
                    && before.root.settings == after.root.settings,
                "non-Settings ordinary WAL cannot change project metadata",
            )?;
            require(
                before.root.folders == after.root.folders
                    && before.state.folders == after.state.folders
                    && before.state.tombstones == after.state.tombstones,
                "non-Folders ordinary WAL changed author active/trash directories",
            )?;
            if let Effect::SavedSelection {
                owners: selected,
                settings: settings_edge,
                folders: folders_edge,
                resource_catalog: resource_edge,
                archive: archive_edge,
                ..
            } = effect
            {
                require(
                    !matches!(frame.kind, WalKind::Execute),
                    "Saved checkpoint created only by Save",
                )?;
                require(
                    same_index(&before.root.images, &after.root.images)
                        && same_index(&before.root.author, &after.root.author),
                    "Saved replay changed Author images",
                )?;
                let mut desired = before.selections.clone();
                for edge in selected {
                    let target = if undo { &edge.before } else { &edge.after };
                    if let Some(target) = target {
                        desired.insert(edge.owner, target.clone());
                    } else {
                        desired.remove(&edge.owner);
                    }
                }
                require(
                    desired.len() == after.selections.len()
                        && desired.iter().all(|(id, s)| {
                            after.selections.get(id).is_some_and(|a| same_saved(s, a))
                        }),
                    "Saved replay exact complete sparse interpretation",
                )?;
                let target_resource = resource_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(&before.root.selected_resource_catalog);
                let target_archive = archive_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(&before.root.selected_archive);
                let target_settings = settings_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(selected_settings(&before.root));
                let target_folders = folders_edge
                    .as_ref()
                    .map(|e| if undo { &e.before } else { &e.after })
                    .unwrap_or(&before.selected_folders);
                require(
                    after.root.selected_resource_catalog == *target_resource
                        && after.root.selected_archive == *target_archive
                        && selected_settings(&after.root) == target_settings
                        && after.selected_folders == *target_folders,
                    "Saved replay all selection target roots",
                )?;
                if let Some(edge) = resource_edge {
                    let actual: db::ResourceCatalog =
                        codec::read(storage, &edge.after, project, Role::Catalog, b).await?;
                    require(
                        crate::history::reference_resources::resource_projection_token(
                            before.catalog_value.as_ref(),
                            b,
                        )? == crate::history::reference_resources::resource_projection_token(
                            &actual, b,
                        )?,
                        "Saved replay resource semantic endpoint",
                    )?;
                }
                if let Some(edge) = archive_edge {
                    require(
                        before.root.archive == edge.after,
                        "Saved replay Archive semantic endpoint",
                    )?;
                }
                if let Some(edge) = settings_edge {
                    require(
                        before.root.settings == edge.after,
                        "Saved replay Settings semantic endpoint",
                    )?;
                }
                if let Some(edge) = folders_edge {
                    require(
                        before.folders == edge.after,
                        "Saved replay Folders semantic endpoint",
                    )?;
                }
                let mut expected = Vec::new();
                for (id, owner) in &before.owners {
                    let old = &before.state.catalog.assets[id];
                    let target = desired.get(id);
                    let pin = target.map(|s| s.revision);
                    let dirty = target.is_none_or(|s| s.image != owner.image);
                    require(
                        after.state.catalog.assets[id].current_revision == pin
                            && after.state.working_copies[id].dirty == dirty,
                        "Saved replay normalized active pin/dirty",
                    )?;
                    if old.current_revision != pin {
                        expected.push(crate::ProjectChange::AssetRevisionChanged {
                            asset: *id,
                            before: old.current_revision,
                            after: pin,
                        });
                    }
                    if before.state.working_copies[id].dirty != dirty {
                        expected
                            .push(crate::ProjectChange::WorkingCopyChanged { asset: *id, dirty });
                    }
                }
                if selected_settings(&before.root) != target_settings {
                    expected.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                        before: selected_settings(&before.root).digest,
                        after: target_settings.digest,
                    });
                }
                if before.selected_folders != *target_folders {
                    expected.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                        before: before.selected_folders.digest,
                        after: target_folders.digest,
                    });
                }
                let old = crate::history::reference_resources::resource_projection_token(
                    before.selected_resource_catalog_value.as_ref(),
                    b,
                )?;
                let new = crate::history::reference_resources::resource_projection_token(
                    after.selected_resource_catalog_value.as_ref(),
                    b,
                )?;
                if old != new {
                    expected.push(crate::ProjectChange::ResourceSavedSelectionChanged {
                        before: old,
                        after: new,
                    });
                }
                if before.root.selected_archive != *target_archive {
                    expected.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
                        before: before.root.selected_archive.digest,
                        after: target_archive.digest,
                    });
                }
                codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                    .map_err(|error| exact_context(error, "cold load.rs original L3447: "))?;
                return Ok(None);
            }
            require(
                same_index(&before.root.saved, &after.root.saved)
                    && selected_settings(&before.root) == selected_settings(&after.root)
                    && before.root.selected_folders == after.root.selected_folders
                    && before.root.selected_resource_catalog
                        == after.root.selected_resource_catalog,
                "domain replay changed Saved interpretation",
            )?;
            let (Effect::Domain {
                owner,
                before: old_image,
                after: new_image,
                before_revision,
                after_revision,
                ..
            }
            | Effect::DomainFull {
                owner,
                before: old_image,
                after: new_image,
                before_revision,
                after_revision,
                ..
            }) = effect
            else {
                return Err(invalid("selection replay verifier not installed"));
            };
            if matches!(frame.kind, WalKind::Execute) {
                if let Effect::Domain {
                    source: Some(source),
                    ..
                } = effect
                {
                    require(
                        source.source == before.reference
                            && source.header.cursor == before.root.cursor,
                        "domain Execute actual original Absent source",
                    )?;
                }
            }
            if matches!(frame.kind, WalKind::Execute) {
                if let Effect::DomainFull { source, .. } = effect {
                    require(
                        source.source == before.reference
                            && source.header.cursor == before.root.cursor,
                        "Full Execute actual original source",
                    )?;
                }
            }
            let (source, target, source_rev, target_rev) = if undo {
                (new_image, old_image, after_revision, before_revision)
            } else {
                (old_image, new_image, before_revision, after_revision)
            };
            require(
                before
                    .owners
                    .get(owner)
                    .is_some_and(|o| o.image == *source && o.revision == *source_rev)
                    && after
                        .owners
                        .get(owner)
                        .is_some_and(|o| o.image == *target && o.revision == *target_rev),
                "WAL exact semantic endpoints",
            )?;
            for (id, slot) in &before.owners {
                if id != owner {
                    require(
                        after.owners.get(id).is_some_and(|v| same_owner(slot, v)),
                        "WAL changed unrelated owner",
                    )?;
                }
            }
            for required in entry.authorization_requirements(undo) {
                require(
                    before
                        .state
                        .catalog
                        .policies
                        .authorize(cell_permission::AuthorizationRequest::new(
                            &original.command.principal,
                            &required.capability,
                            &required.scope,
                        ))
                        .is_allowed(),
                    "WAL mover authorization",
                )?;
            }
            let mut expected = if undo {
                entry.reverse_changes().to_vec()
            } else {
                entry.forward_changes().to_vec()
            };
            let dirty = after
                .selections
                .get(owner)
                .is_none_or(|saved| *target != saved.image);
            for c in &mut expected {
                if let crate::ProjectChange::WorkingCopyChanged { asset, dirty: flag } = c {
                    if asset == owner {
                        *flag = dirty;
                    }
                }
            }
            codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)
                .map_err(|error| exact_context(error, "cold load.rs original L3543: "))?;
            if matches!(frame.kind, WalKind::Execute) {
                b.work(128)?;
                b.stage(128)?;
                b.resident(128)?;
                let key = new_image.to_string();
                let added = after
                    .images
                    .get(&key, b)?
                    .ok_or_else(|| invalid("execute new image missing"))?;
                added.check(project, Role::Image)?;
                results_delta::verify_image_append(&before.images, &after.images, &key, added, b)?;
            } else {
                require(
                    same_index(&before.root.images, &after.root.images),
                    "move changed image representations",
                )?;
            }
        }
        WalKind::Save => return Err(invalid("Save dispatched before ordinary WAL decoder")),
    }
    Ok(None)
}

pub(crate) async fn open<S: AsyncStorage>(
    storage: &S,
    access: crate::ProjectAccessMode,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    fence: Option<PublicationFence>,
) -> Result<Loaded> {
    let mut budget = Budget::cold();
    open_with_budget(storage, access, domains, limits, fence, None, &mut budget).await
}
pub(crate) async fn open_with_budget<S: AsyncStorage>(
    storage: &S,
    access: crate::ProjectAccessMode,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    fence: Option<PublicationFence>,
    expected_head: Option<BlobId>,
    mut b: &mut Budget,
) -> Result<Loaded> {
    use cell_storage::{OperationContext, StorageScheme, VirtualPath};
    let bootstrap_path = VirtualPath::new(StorageScheme::Project, "project.json").map_err(io)?;
    let meta = storage.metadata_async(&bootstrap_path).await.map_err(io)?;
    require(
        !meta.is_directory && meta.len <= CONTROL_BYTES,
        "project bootstrap bytes",
    )?;
    let bytes = storage
        .read_async(
            &bootstrap_path,
            &OperationContext::default().with_budget(CONTROL_BYTES),
        )
        .await
        .map_err(io)?;
    let bootstrap: Bootstrap = decode(&bytes, Role::PublicationPlan, &mut b)?;
    require(
        bootstrap.format == FORMAT && bootstrap.version == VERSION,
        "unsupported project format; no legacy fallback",
    )?;
    let project = bootstrap.project;
    if access == crate::ProjectAccessMode::Writable {
        fence
            .as_ref()
            .ok_or_else(|| invalid("writable open requires owning guard"))?
            .check(project)?;
    }
    let original_head = codec::head_bytes(storage)
        .await?
        .ok_or_else(|| invalid("missing project HEAD"))?;
    if expected_head.is_some_and(|expected| BlobId::for_bytes(&original_head) != expected) {
        return Err(crate::ProjectCommandError::new(
            crate::ProjectErrorCode::RevisionConflict,
            "confirmed creation HEAD changed; no other publication is recovered",
        ));
    }
    let observed: Head = decode(&original_head, Role::PublicationPlan, &mut b)?;
    observed.validate()?;
    require(
        observed.project == project,
        "bootstrap/HEAD project identity",
    )?;
    let restart = if observed.phase == Phase::Intent {
        require(
            access == crate::ProjectAccessMode::Writable,
            "pending publication requires original writer reconciliation",
        )?;
        Some(
            publication::RestartIntent::read(storage, &observed, original_head.clone(), &mut b)
                .await?,
        )
    } else {
        None
    };
    let head = restart
        .as_ref()
        .map_or_else(|| observed.clone(), |r| r.candidate.clone());
    let published: PublishedCommit = codec::read(
        storage,
        &head.root_view.published_commit,
        project,
        Role::PublishedCommit,
        &mut b,
    )
    .await?;
    require(published.publication_generation > 0, "published generation")?;
    let checkpoint: Checkpoint = codec::read(
        storage,
        &head.root_view.checkpoint,
        project,
        Role::Checkpoint,
        &mut b,
    )
    .await?;
    require(
        checkpoint.epoch == head.root_view.wal_epoch
            && checkpoint.covered_sequence == head.root_view.covered_sequence
            && checkpoint.covered_frame_id == head.root_view.covered_frame_id,
        "checkpoint exact HEAD boundary",
    )?;
    let mut current = state(
        storage,
        project,
        &checkpoint.state,
        &head.root_view.published_commit,
        published.publication_generation,
        domains,
        limits,
        &mut b,
    )
    .await
    .map_err(|error| exact_context(error, "cold checkpoint state validation: "))?;
    require(
        current.root.expired_result_snapshots_through <= checkpoint.covered_sequence,
        "checkpoint result expiry beyond covered ordinal",
    )?;
    require(
        current
            .result_facts
            .iter()
            .all(|fact| fact.wal_sequence <= checkpoint.covered_sequence),
        "checkpoint result fact beyond covered ordinal",
    )?;
    validate_stack_endpoints(storage, project, &current, &mut b).await?;
    current.coverage = Some(VerifiedCoverage::baseline(
        project,
        checkpoint.state.clone(),
        checkpoint.epoch,
        checkpoint.covered_sequence,
        &current.required,
        &mut b,
    )?);
    if let Some(reference) = &checkpoint.save_proof {
        let frame: WalFrame =
            codec::read(storage, reference, project, Role::WalFrame, &mut b).await?;
        require(
            current.root.expired_result_snapshots_through == frame.sequence
                && frame.sequence <= checkpoint.covered_sequence
                && frame.epoch == checkpoint.epoch
                && frame
                    .save
                    .as_ref()
                    .is_some_and(|v| v.published_commit == head.root_view.published_commit),
            "checkpoint exact latest physical Save proof",
        )?;
        let reuse_exact = entry_reuse::exact_state_reuse_qualified(
            &current,
            &frame.state,
            &head.root_view.published_commit,
            published.publication_generation,
            domains,
            &mut b,
        )?;
        let refreshed = if reuse_exact {
            entry_reuse::refresh_exact_state(storage, &current, domains, &mut b)
                .await
                .map_err(|error| exact_context(error, "cold checkpoint exact state refresh: "))?
        } else {
            false
        };
        let separate_proof_state = if refreshed {
            None
        } else {
            Some(
                state(
                    storage,
                    project,
                    &frame.state,
                    &head.root_view.published_commit,
                    published.publication_generation,
                    domains,
                    limits,
                    &mut b,
                )
                .await
                .map_err(|error| exact_context(error, "cold checkpoint Save proof state: "))?,
            )
        };
        #[cfg(debug_assertions)]
        if refreshed && std::env::var("CELL_REFERENCE_BUDGET_TRACE").as_deref() == Ok("1") {
            eprintln!("COLD_EXACT_STATE_BORROWED");
        }
        let proof_state = separate_proof_state.as_ref().unwrap_or(&current);
        // Save proof future 的union布局也会抬高初始冷开的调用栈；
        // 沿原固定容器上限，先在同预算付费，再构造和轮询该验证器。
        let verified_save = boxed_cold_state_future(&mut b, |b| {
            save::verify(
                storage,
                project,
                reference,
                &frame,
                proof_state,
                domains,
                limits,
                b,
            )
        })?
        .await?;

        require(
            proof_state.root.selected_settings.is_none()
                || current.root.selected_settings.is_some(),
            "checkpoint cannot erase explicit Settings selection established by Save",
        )?;
        require(
            (proof_state.root.folders.is_none() || current.root.folders.is_some())
                && (proof_state.root.selected_folders.is_none()
                    || current.root.selected_folders.is_some()),
            "checkpoint cannot erase explicit Folders roots established by Save",
        )?;
        // Ordinary checkpointing changes representation, never an already
        // accepted operation fact. Snapshot expiry does not retire this CID /
        // terminal commitment; a future detail-retirement relation must prove
        // it explicitly instead of trusting an expiry label.
        require(
            current.results.get(&frame.command_id.to_string(), &mut b)? == Some(&frame.terminal),
            "checkpoint changed verified Save terminal commitment",
        )?;
        for (key, original) in proof_state.results.entries(&mut b)? {
            require(
                current.results.get(key, &mut b)? == Some(original),
                "checkpoint changed verified result prefix",
            )?;
        }
        if frame.sequence == checkpoint.covered_sequence {
            require(
                reference.digest
                    == checkpoint
                        .covered_frame_id
                        .ok_or_else(|| invalid("Save covered digest missing"))?
                    && frame.state == checkpoint.state,
                "checkpoint cannot bypass covered Save proof",
            )?;
        }
        current
            .coverage
            .as_mut()
            .ok_or_else(|| invalid("checkpoint coverage missing"))?
            .include_verified(verified_save.refs(), &mut b)?;
    } else {
        require(
            published.parent.is_none() && current.root.expired_result_snapshots_through == 0,
            "noninitial publication missing Save proof or unproven result expiry",
        )?;
    }
    require(
        current.root.cursor.session == checkpoint.epoch,
        "checkpoint author epoch",
    )?;
    let mut frames = Vec::new();
    let mut sequence = head.root_view.last_sequence;
    let mut next = head.root_view.wal_tip.clone();
    let mut seen = BTreeSet::new();
    let mut wal_bytes = 0u64;
    let mut wal_ledger = QuotaSet::default();
    while sequence > checkpoint.covered_sequence {
        require(frames.len() < 256, "uncovered WAL frame budget")?;
        let reference = next.take().ok_or_else(|| invalid("WAL prefix truncated"))?;
        require(seen.insert(reference.digest), "WAL digest cycle")?;
        wal_bytes = wal_bytes
            .checked_add(reference.length)
            .ok_or_else(|| budget("WAL bytes overflow"))?;
        require(wal_bytes <= 64 << 20, "uncovered WAL byte budget")?;
        let frame: WalFrame =
            codec::read(storage, &reference, project, Role::WalFrame, &mut b).await?;
        if !matches!(frame.kind, WalKind::Save) {
            require(frame.new_objects.len() <= 512, "WAL new-object fanout")?;
        }
        require(
            frame.sequence == sequence && frame.epoch == checkpoint.epoch,
            "WAL contiguous sequence/epoch",
        )?;
        if sequence == checkpoint.covered_sequence + 1 {
            require(
                frame.previous == checkpoint.covered_frame_id,
                "WAL exact checkpoint digest boundary",
            )?;
        } else {
            let digest = frame
                .previous
                .ok_or_else(|| invalid("WAL previous digest missing"))?;
            let path = crate::publication::resource_object_path(digest).map_err(io)?;
            let meta = storage.metadata_async(&path).await.map_err(io)?;
            require(
                !meta.is_directory && meta.len > 0 && meta.len <= CONTROL_BYTES,
                "previous WAL frame length",
            )?;
            next = Some(ObjectRef {
                role: Role::WalFrame,
                version: VERSION,
                project,
                digest,
                length: meta.len,
            });
        }
        frames.push((reference, frame));
        sequence -= 1;
    }
    frames.reverse();
    let mut state_ref = checkpoint.state.clone();
    let mut declared_cache = ByteVerifiedCache::default();
    for (frame_ref, frame) in &frames {
        require(frame.source == state_ref, "WAL exact source StateRoot")?;
        let prior = match frame.kind {
            WalKind::Execute | WalKind::Undo | WalKind::Redo | WalKind::ResultOnly => {
                Some((&current, frame))
            }
            WalKind::Save => None,
        };
        let state_resident = b.remaining_allowance().resident;
        let mut after = state_with_prior(
            storage,
            project,
            &frame.state,
            &head.root_view.published_commit,
            published.publication_generation,
            domains,
            limits,
            prior,
            None,
            None,
            &mut b,
        )
        .await
        .map_err(|mut error| {
            error.message.insert_str(
                0,
                &format!(
                    "cold WAL state validation: sequence={} from={} to={} state={} resident_before={state_resident}: ",
                    frame.sequence, frame.from.seq, frame.to.seq, frame.state.digest,
                ),
            );
            error
        })?;
        require(
            after.root.expired_result_snapshots_through <= frame.sequence
                && after
                    .result_facts
                    .iter()
                    .all(|fact| fact.wal_sequence <= frame.sequence),
            "WAL result expiry/fact ordinal",
        )?;
        validate_stack_endpoints(storage, project, &after, &mut b).await?;
        let saved_coverage = verify_frame(
            storage, project, frame_ref, frame, &current, &after, domains, &mut b,
        )
        .await?;
        let source = current
            .coverage
            .as_ref()
            .ok_or_else(|| invalid("WAL source coverage missing"))?;
        let observed = match &saved_coverage {
            Some(value) => value.refs().clone(),
            None => source.observed_for(&after.required, &mut b)?,
        };
        let declared = verify_declared(
            storage,
            project,
            &frame.new_objects,
            &observed,
            &mut declared_cache,
            &mut b,
        )
        .await?;
        let coverage = match saved_coverage {
            Some(value) => value,
            None => source.audit_frame(frame_ref, frame, &after.required, &declared, &mut b)?,
        };
        for refs in declared.refs().chunks(1024) {
            wal_ledger = admit_wal_refs(&wal_ledger, project, refs.iter().cloned(), &mut b)?;
        }
        wal_ledger = admit_wal_refs(&wal_ledger, project, [frame_ref.clone()], &mut b)?;
        after.coverage = Some(coverage);
        state_ref = frame.state.clone();
        current = after;
    }
    let physical_catalog: db::ResourceCatalog =
        codec::read(storage, &published.catalog, project, Role::Catalog, &mut b).await?;
    let physical_settings: db::ProjectSettings = codec::read(
        storage,
        &published.settings,
        project,
        Role::Settings,
        &mut b,
    )
    .await?;
    require(
        physical_catalog.project_id == project
            && physical_settings.name == physical_catalog.project_name,
        "published content identity",
    )?;
    let physical_owners = Index::load(storage, &published.owners, project, &mut b).await?;
    require(
        physical_owners.len() == physical_catalog.assets.len() as u64,
        "published owner count",
    )?;
    let physical_entrypoints = physical_settings
        .main
        .map(|id| ("main".into(), id))
        .into_iter()
        .collect();
    let (physical_folders, _) = read_folders(
        storage,
        project,
        published.folders.as_ref(),
        &physical_catalog,
        &mut b,
    )
    .await?;
    let mut physical = ProjectResourceState {
        catalog: physical_catalog,
        folders: physical_folders.folders,
        tombstones: Vec::new(),
        entrypoints: physical_entrypoints,
        working_copies: BTreeMap::new(),
    };
    // 物理Archive会在同一resolver中完整还原后再校完整state。
    crate::history::reference_folders::reserve_state(&physical, 1, &mut b)?;
    let image_catalog = physical.clone();
    b.work((8 * std::mem::size_of::<ObjectRef>()) as u64)
        .map_err(|error| exact_context(error, "cold physical Saved content: "))?;
    let entry_reuse = if current.root.catalog == published.catalog
        && current.root.settings == published.settings
        && current.root.folders == published.folders
        && current.root.archive == published.archive
    {
        entry_reuse::EntryReuse::for_saved_images(
            &current,
            &image_catalog,
            &head.root_view.published_commit,
            published.publication_generation,
            domains,
            &current.images,
            &mut b,
        )
        .map_err(|error| exact_context(error, "cold physical Saved content: "))?
    } else {
        None
    };
    let mut images = Images {
        storage,
        project,
        state: &image_catalog,
        domains,
        index: Some(&current.images),
        warm_images: None,
        catalogs: Some(cold_catalog::ColdCatalogs::default()),
        resolved: BTreeMap::new(),
        exact: BTreeMap::new(),
        saved: BTreeMap::new(),
        ledger: ObjectBatch::default(),
        retained_images: BTreeMap::new(),
        retained_canonical_bytes: 0,
        causes: Default::default(),
        entry_reuse,
        pin_capture: None,
        descriptor_roots: Default::default(),
        transition_scope: None,
        diff_source: None,
    };
    let mut physical_selections = BTreeMap::new();
    for (key, reference) in physical_owners.entries(&mut b)? {
        let slot: SavedOwner =
            codec::read(storage, reference, project, Role::SavedOwner, &mut b).await?;
        physical_selections.insert(slot.owner, slot.clone());
        require(
            key == slot.owner.to_string()
                && physical.catalog.assets.get(&slot.owner).is_some_and(|a| {
                    a.current_revision == Some(slot.revision) && a.updated_at >= slot.updated_at
                }),
            "published saved owner metadata",
        )?;
        let saved_content = images
            .saved_content(&slot, &mut b)
            .await
            .map_err(|error| exact_context(error, "cold physical Saved content: "))?;
        let domain = runtime::adapter(&image_catalog, slot.owner, domains)?;
        physical.working_copies.insert(
            slot.owner,
            crate::ProjectWorkingCopy {
                domain: domain.domain().to_string(),
                revision: slot.author_revision,
                bytes: saved_content.body,
                dirty: false,
            },
        );
    }
    let (_, actual_tombstones) = images
        .hydrate_archive(&published.archive, &physical.catalog, &mut b)
        .await
        .map_err(|error| exact_context(error, "cold physical archive: "))?;
    if let Some(reuse) = &images.entry_reuse {
        reuse
            .finish_reuse_validation(&image_catalog, domains, &mut b)
            .map_err(|error| exact_context(error, "cold physical Saved content: "))?;
    }
    // The physical copies now own their Arc loans. End the validated-state
    // borrow before moving its receipt/index/history fields into the session.
    drop(images);
    physical.tombstones = actual_tombstones;
    physical.validate().map_err(io)?;
    let receipt_bytes = (current.receipts.len() as u64)
        .checked_mul(std::mem::size_of::<AuthorReceipt>() as u64)
        .ok_or_else(|| budget("final receipt vector overflow"))?;
    b.work(receipt_bytes)?;
    b.stage(receipt_bytes)?;
    b.resident(receipt_bytes)?;
    let mut receipts = Vec::with_capacity(current.receipts.len());
    // 每轮previous State已经释放，最终按原CID字典序唯一move，不隐式深clone。
    for row in current.receipts {
        receipts.push(
            Arc::try_unwrap(row).map_err(|_| invalid("verified author receipt still shared"))?,
        );
    }
    let saved_results = Arc::try_unwrap(current.save_receipts)
        .map_err(|_| invalid("verified Save receipts still shared"))?;
    let confirmed = if let Some(intent) = restart {
        intent
            .finish_restart(
                storage,
                fence
                    .as_ref()
                    .ok_or_else(|| invalid("restart writer guard"))?,
                &state_ref,
            )
            .await?
    } else {
        require(
            codec::head_bytes(storage).await?.as_deref() == Some(original_head.as_slice()),
            "HEAD changed during cold validation",
        )?;
        publication::ConfirmedHead {
            head: head.clone(),
            bytes: Arc::from(original_head),
        }
    };
    let mut projection = history::HistoryProjection::default();
    let mut projection_objects = ObjectBatch::default();
    // Explicit cold projection warms exact process-local node keys. Native and
    // Web use this same bounded walk; subsequent edits reuse unchanged paths.
    let projected_history = projection.project(
        &current.history,
        project,
        head.root_view.published_commit.clone(),
        &mut projection_objects,
        &mut b,
    )?;
    require(
        projected_history == current.root.history,
        "cold history must preserve exact stored sequence shape",
    )?;
    projection.confirm_verified_graph(&projection_objects)?;
    let control_reservation = ControlReservation::for_head(&confirmed, &state_ref, &mut b)?;
    let fact_map_bytes = (current.result_facts.len() as u64)
        .checked_mul(128)
        .ok_or_else(|| budget("final fact map metadata"))?;
    b.work(fact_map_bytes)?;
    b.stage(fact_map_bytes)?;
    b.resident(fact_map_bytes)?;
    let result_facts = current
        .result_facts
        .into_iter()
        .map(|fact| (fact.command_id, fact))
        .collect();
    let runtime = Runtime {
        control_reservation,
        maintenance_requested: false,
        creation_publication: None,
        project,
        head: confirmed,
        fence,
        author: current.author,
        saved: current.saved,
        images: current.images,
        results: current.results,
        result_ledger: current.result_ledger,
        result_fact_ledger: current.result_fact_ledger,
        result_facts,
        history_ledger: current.history_ledger,
        wal_ledger,
        pending_reservations: PendingReservations::default(),
        history_baseline: current.history_baseline,
        saved_results,
        owners: current.owners,
        selections: current.selections,
        physical_selections,
        expired_result_snapshots_through: current.root.expired_result_snapshots_through,
        lane: Arc::new(std::sync::Mutex::new(super::flush::Lane::default())),
        catalog: current.root.catalog.clone(),
        catalog_value: current.catalog_value,
        settings: current.root.settings.clone(),
        selected_settings: selected_settings(&current.root).clone(),
        selected_resource_catalog: current.root.selected_resource_catalog.clone(),
        selected_resource_catalog_value: current.selected_resource_catalog_value,
        archive: current.root.archive.clone(),
        selected_archive: current.root.selected_archive.clone(),
        archive_value: current.archive_value,
        selected_archive_value: current.selected_archive_value,
        folders_value: current.folders_value,
        selected_folders_value: current.selected_folders_value,
        settings_value: Arc::new(current.settings.clone()),
        selected_settings_value: current.selected_settings_value,
        physical_archive: published.archive.clone(),
        physical_folders: published
            .folders
            .clone()
            .ok_or_else(|| invalid("Published Folders missing"))?,
        physical_settings: published.settings.clone(),
        folders: current.root.folders.clone(),
        selected_folders: current.root.selected_folders.clone(),
        folders_ref: current.folders,
        selected_folders_ref: current.selected_folders,
        sequence: head.root_view.last_sequence,
        saved_through: current.root.saved_through,
        latest_frame: head.root_view.wal_tip.clone(),
        pending: ObjectBatch::default(),
        pending_count: 0,
        pending_bytes: 0,
        source_history: projection,
        state_root: state_ref,
        unknown: None,
    };
    Ok(Loaded {
        state: current.state,
        published: physical,
        revision: crate::ProjectRevision::new(published.publication_generation),
        settings: current.settings,
        cursor: current.root.cursor,
        saved_through: current.root.saved_through,
        history: current.history,
        runtime,
        receipts,
    })
}

impl<S: AsyncStorage> Images<'_, S> {
    async fn topology_entry(
        &mut self,
        reference: &ObjectRef,
        entry: Entry,
        effect: Effect,
        request: RequestData,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let RequestData::Author { value: original } = request else {
            return Err(invalid("topology original author request missing"));
        };
        let Effect::ResourceTopology {
            before,
            after,
            before_owners,
            after_owners,
            source,
            images: proofs,
            source_content,
            output_content,
            at,
            allocation,
            forward_diff,
            reverse_diff,
        } = &effect
        else {
            return Err(invalid("topology effect kind"));
        };
        require(
            !original.command.dry_run
                && original.command.merge_key.is_none()
                && entry.label == original.command.label,
            "topology original request flags/label",
        )?;
        let tables = save_witness::verify_resource_source(
            self.storage,
            &ObjectBatch::default(),
            self.project,
            source,
            b,
        )
        .await?;
        require(
            source.header.cursor == original.expected
                && before.catalog == source.header.catalog
                && source.header.folders.as_ref() == Some(&before.folders)
                && before.archive == source.header.archive
                && before.settings == source.header.settings
                && before_owners.len() == tables.owners.len()
                && before_owners.iter().all(|o| {
                    tables
                        .owners
                        .get(&o.owner)
                        .is_some_and(|a| same_owner(o, a))
                }),
            "topology exact frozen original source",
        )?;
        let after_catalog: db::ResourceCatalog =
            codec::read(self.storage, &after.catalog, self.project, Role::Catalog, b).await?;
        let after_settings: db::ProjectSettings = codec::read(
            self.storage,
            &after.settings,
            self.project,
            Role::Settings,
            b,
        )
        .await?;
        verify_settings_catalog_source(tables.catalog.as_ref(), &self.state.catalog)?;
        verify_settings_catalog_source(&after_catalog, &self.state.catalog)?;
        require(
            after_owners.len() <= MAX_ACTIVE_AUTHORS
                && after_owners.windows(2).all(|w| w[0].owner < w[1].owner),
            "topology after owner table bound",
        )?;
        let target_owners: BTreeMap<_, _> =
            after_owners.iter().map(|o| (o.owner, o.clone())).collect();
        require(
            target_owners.keys().eq(after_catalog.assets.keys()),
            "topology after complete inventory",
        )?;
        if let crate::ProjectCommand::ApplySemanticAction { asset, .. } = &original.command.command
        {
            require(
                allocation.is_none()
                    && target_owners.keys().eq(tables.owners.keys())
                    && tables.owners.iter().all(|(owner, slot)| {
                        owner == asset || target_owners.get(owner) == Some(slot)
                    })
                    && tables
                        .owners
                        .get(asset)
                        .zip(target_owners.get(asset))
                        .is_some_and(|(before, after)| {
                            before.revision.checked_add(1) == Some(after.revision)
                                && before.auxiliary == after.auxiliary
                        }),
                "resource action exact existing owner transition",
            )?;
        }
        let mut changed: BTreeSet<_> = tables
            .owners
            .keys()
            .chain(target_owners.keys())
            .filter(|id| tables.owners.get(id) != target_owners.get(id))
            .copied()
            .collect();
        if matches!(
            original.command.command,
            crate::ProjectCommand::DeleteEntries { .. }
        ) && tables
            .owners
            .keys()
            .any(|id| !target_owners.contains_key(id))
        {
            changed.extend(tables.owners.keys().copied());
        }
        if let crate::ProjectCommand::SetEntrypoint {
            asset: Some(owner), ..
        } = &original.command.command
        {
            changed.insert(*owner);
        }
        if matches!(allocation, Some(ResourceAllocation::Import { .. })) {
            changed.extend(tables.owners.keys().copied());
        }
        if let Some(ResourceAllocation::Copy { assets, .. }) = allocation {
            changed.extend(assets.iter().map(|(owner, _)| *owner));
        }
        let mut required = BTreeSet::new();
        for owner in changed {
            for slot in tables
                .owners
                .get(&owner)
                .into_iter()
                .chain(target_owners.get(&owner))
            {
                required.insert((owner, slot.image));
            }
        }
        require(
            proofs
                .windows(2)
                .all(|w| (w[0].owner, w[0].image) < (w[1].owner, w[1].image))
                && proofs
                    .iter()
                    .map(|p| (p.owner, p.image))
                    .collect::<BTreeSet<_>>()
                    == required,
            "topology exact related image footprint",
        )?;
        let mut related = BTreeMap::new();
        let expected_original: BTreeSet<_> = required
            .iter()
            .filter_map(|(_, id)| tables.related.contains_key(id).then_some(*id))
            .collect();
        require(
            expected_original.len() == tables.related.len(),
            "topology related source membership exact footprint",
        )?;
        for proof in proofs {
            if let Some((source_ref, original_image)) = tables.related.get(&proof.image) {
                require(
                    original_image.owner == proof.owner,
                    "topology original member owner",
                )?;
                if *source_ref != proof.reference {
                    require(
                        tables
                            .archive
                            .entries
                            .iter()
                            .flat_map(|e| &e.owners)
                            .any(|a| {
                                a.author.owner == proof.owner
                                    && a.author.image == proof.image
                                    && a.image == proof.reference
                            }),
                        "only real Archive member may use a different explicit source representation",
                    )?;
                    self.get_exact(source_ref, proof.image, proof.owner, b)
                        .await?;
                }
            } else {
                require(
                    (!tables.catalog.assets.contains_key(&proof.owner)
                        && !tables.catalog.retired_assets.contains_key(&proof.owner))
                        || matches!(&original.command.command,
                            crate::ProjectCommand::ApplySemanticAction { asset, .. }
                                if *asset == proof.owner
                                    && allocation.is_none()
                                    && tables.owners.contains_key(asset)
                                    && target_owners.get(asset).is_some_and(|slot| slot.image == proof.image)
                                    && tables.owners.get(asset).is_some_and(|slot| slot.image != proof.image)),
                    "existing related image lacks original source membership",
                )?;
            }
            let image = self
                .get_exact(&proof.reference, proof.image, proof.owner, b)
                .await?;
            require(
                image.record.id == proof.image && image.record.owner == proof.owner,
                "topology related typed image",
            )?;
            related.insert((proof.owner, proof.image), image);
        }
        let (_, tombstones) = self
            .hydrate_archive(&before.archive, tables.catalog.as_ref(), b)
            .await?;
        let (after_archive, target_tombstones) = self
            .hydrate_archive(&after.archive, &after_catalog, b)
            .await?;
        let selected_layer = crate::history::reference_resources::project_resource_metadata(
            tables.catalog.as_ref(),
            tables.selected_catalog.as_ref(),
            b,
        )?;
        self.hydrate_archive(&source.header.selected_archive, selected_layer.as_ref(), b)
            .await?;
        let mut source_state = ProjectResourceState {
            catalog: tables.catalog.as_ref().clone(),
            folders: tables.folders.paths.iter().cloned().collect(),
            tombstones,
            entrypoints: tables
                .settings
                .main
                .map(|id| ("main".into(), id))
                .into_iter()
                .collect(),
            working_copies: BTreeMap::new(),
        };
        for (owner, slot) in &tables.owners {
            if let Some(image) = related.get(&(*owner, slot.image)) {
                source_state.working_copies.insert(
                    *owner,
                    crate::ProjectWorkingCopy {
                        domain: image_record::copy_domain(image.record.as_ref(), b)?,
                        revision: slot.revision,
                        bytes: image.body.clone(),
                        dirty: tables
                            .saved
                            .get(owner)
                            .is_none_or(|s| s.image != slot.image),
                    },
                );
            }
        }
        crate::history::reference_resources::normalize_active_from_sparse(
            &mut source_state,
            &tables.owners,
            &tables.saved,
        )?;
        source_state.validate().map_err(io)?;
        for row in source_content.iter().chain(output_content) {
            row.content.check(self.project, Role::RawBody)?;
            let _ = super::resource_archive::read_mixed_raw(
                self.storage,
                &ObjectBatch::default(),
                &row.content,
                self.project,
                b,
            )
            .await?;
            self.ledger.ledger_leaf(&row.content);
        }
        let computed_id = if matches!(
            original.command.command,
            crate::ProjectCommand::DuplicateAssets { .. }
        ) {
            entry.logical_id
        } else {
            let actual = crate::history::reference_resources::resource_change_id(
                self.project,
                &original,
                &before.catalog,
                b,
            )?;
            require(
                actual == entry.logical_id,
                "topology independently derived original logical id",
            )?;
            actual
        };
        if let Some(ResourceAllocation::Import { manifest }) = allocation {
            let proof: crate::history::reference_import_proof::ImportProof =
                codec::read(self.storage, manifest, self.project, Role::ImportProof, b).await?;
            proof.validate(self.project, &original, b)?;
            // 所有子引用在同一planner重建时实际读取/校验；此处登记完整强邻接而非leaf。
            self.ledger.ledger_import_proof(manifest, &proof)?;
        }
        let proposal = crate::history::reference_resources::rebuild_reference_topology(
            self.storage,
            &ObjectBatch::default(),
            &source_state,
            &original.command,
            self.domains,
            *at,
            allocation,
            computed_id,
            Some(&original),
            Some(&tables.owners),
            Some(&target_owners),
            source_content,
            output_content,
            b,
        )
        .await?;
        require(
            proposal.id == entry.logical_id && proposal.label == entry.label,
            "topology original producer identity",
        )?;
        crate::history::reference_folders::reserve_state(&source_state, 2, b)?;
        crate::history::reference_settings::reserve_catalog_copy(&source_state.catalog, 2, b)?;
        let mut candidate = source_state.clone();
        proposal.clone().apply(&mut candidate).map_err(io)?;
        for (owner, slot) in &target_owners {
            if let Some(actual) = candidate.working_copies.get_mut(owner) {
                if let Some(image) = related.get(&(*owner, slot.image)) {
                    require(
                        actual.revision == slot.revision
                            && image.record.author_revision == slot.revision
                            && image.record.auxiliary == slot.auxiliary
                            && image.record.pinned_content == slot.pinned_content,
                        "topology target author revision",
                    )?;
                    let adapter = runtime::adapter(self.state, *owner, self.domains)?;
                    let max = adapter
                        .persistence_descriptor()
                        .ok_or_else(|| invalid("topology target codec missing"))?
                        .max_body_bytes;
                    let bound = actual.bytes.size_upper_bound() as u64;
                    require(bound <= max, "topology target byte bound")?;
                    let upper = bound
                        .checked_mul(16)
                        .and_then(|n| n.checked_add(65536))
                        .ok_or_else(|| budget("topology canonical bound"))?;
                    b.work(upper)?;
                    b.stage(upper)?;
                    b.resident(upper)?;
                    let canonical = canonical_author_content(
                        adapter.as_ref(),
                        *owner,
                        actual.bytes.materialize(max as usize)?,
                    )?;
                    let expected = image.body.materialize(max as usize)?;
                    require(
                        canonical.as_slice() == expected,
                        "topology exact canonical candidate image",
                    )?;
                    if !tables.owners.contains_key(owner)
                        || matches!(&original.command.command,
                            crate::ProjectCommand::ApplySemanticAction { asset, .. } if asset == owner)
                    {
                        let restored =
                            (!tables.owners.contains_key(owner))
                                .then(|| {
                                    tables.archive.entries.iter().flat_map(|e| &e.owners).find(
                                        |a| {
                                            a.author.owner == *owner
                                                && a.author.revision == slot.revision
                                        },
                                    )
                                })
                                .flatten();
                        if let Some(archived) = restored {
                            require(
                                slot.image == archived.author.image,
                                "topology Restore original image identity",
                            )?;
                        } else {
                            b.work(canonical.len() as u64)?;
                            let digest = BlobId::for_bytes(&canonical);
                            let expected =
                                cell_id::NamespacedIdGenerator::new(self.project.into_raw())
                                    .derive::<ImageId>(format!(
                                        "resource-image/1/{}/{}/{}/{}",
                                        original.command.command_id, owner, slot.revision, digest
                                    ));
                            require(
                                slot.image == expected,
                                "topology new canonical image allocation",
                            )?;
                        }
                    }
                    actual.bytes = image.body.clone();
                }
            }
        }
        crate::history::reference_resources::normalize_active_from_sparse(
            &mut candidate,
            &target_owners,
            &tables.saved,
        )?;
        let (target_directories, _) = read_folders(
            self.storage,
            self.project,
            Some(&after.folders),
            &after_catalog,
            b,
        )
        .await?;
        require(
            candidate.folders == target_directories.folders
                && candidate.tombstones == target_tombstones
                && crate::settings::current_settings(&candidate) == after_settings,
            "topology full original metadata candidate",
        )?;
        let raw = crate::history::reference_resources::raw_resource_candidate(
            tables.catalog.as_ref(),
            &candidate,
            b,
        )?;
        codec::expected_reference(self.project, Role::Catalog, raw.as_ref(), &after.catalog, b)
            .map_err(|error| exact_context(error, "cold load.rs original L4484: "))?;
        let mut change = crate::history::reference_resources::rebuild_and_finalize_owned_candidate(
            &source_state,
            proposal,
            candidate,
            &tables.owners,
            &target_owners,
            &tables.saved,
            b,
        )?;
        require(
            change.authorization_requirements(false) == entry.forward_requirements
                && change.authorization_requirements(true) == entry.reverse_requirements
                && change.estimated_bytes() as u64 == entry.charge,
            "topology exact requirements/charge",
        )?;
        authorize_entry(&source_state, &original.command.principal, &change, false)?;
        codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
        codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
        codec::expected_reference(
            self.project,
            Role::Diff,
            &change.forward_changes(),
            forward_diff,
            b,
        )
        .map_err(|error| exact_context(error, "cold load.rs original L4506: "))?;
        codec::expected_reference(
            self.project,
            Role::Diff,
            &change.reverse_changes(),
            reverse_diff,
            b,
        )
        .map_err(|error| exact_context(error, "cold load.rs original L4513: "))?;
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                self.project,
                &original.command,
                crate::entry_origin::ProducerKind::SessionCommand,
                Some(original.expected.into()),
            ),
        )?;
        let before_catalog_cache = (before.catalog.clone(), tables.catalog.clone());
        let after_catalog_cache = (after.catalog.clone(), Arc::new(after_catalog));
        let before_archive_cache = (before.archive.clone(), Arc::new(tables.archive));
        let after_archive_cache = (after.archive.clone(), after_archive);
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid("topology original Request missing"));
        };
        change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        change = change.with_asset_path_catalogs(before_catalog_cache, after_catalog_cache, b)?;
        change = change.with_resource_archives(before_archive_cache, after_archive_cache, b)?;
        Ok(change)
    }

    async fn saved_entry(
        &mut self,
        reference: &ObjectRef,
        entry: Entry,
        effect: Effect,
        request: RequestData,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let RequestData::Save {
            value: original,
            expected,
            history: SavePolicy::Checkpoint,
        } = request
        else {
            return Err(invalid(
                "Saved checkpoint requires original Checkpoint request",
            ));
        };
        require(
            !original.dry_run && original.merge_key.is_none() && entry.label == original.label,
            "Saved checkpoint original flags/label",
        )?;
        let Effect::SavedSelection {
            owners: edges,
            settings,
            folders,
            resource_catalog,
            archive,
            frozen_owners,
            frozen_saved,
            witness,
        } = &effect
        else {
            return Err(invalid("Saved checkpoint kind"));
        };
        let tables =
            save_witness::complete_save_source(self.storage, self.project, witness, b).await?;
        require(
            witness.header.cursor == expected
                && frozen_owners.len() == tables.owners.len()
                && frozen_saved.len() == tables.saved.len()
                && frozen_owners.iter().all(|o| {
                    tables
                        .owners
                        .get(&o.owner)
                        .is_some_and(|v| same_owner(o, v))
                })
                && frozen_saved
                    .iter()
                    .all(|o| tables.saved.get(&o.owner).is_some_and(|v| same_saved(o, v)))
                && edges.len() <= MAX_OWNER_SET_DIFFERENCES
                && edges.windows(2).all(|w| w[0].owner < w[1].owner),
            "Saved checkpoint complete sparse source",
        )?;
        let all = matches!(original.command, crate::ProjectCommand::SaveAll);
        let settings_scope = all || matches!(original.command, crate::ProjectCommand::SaveSettings);
        let scope = match original.command {
            crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings => None,
            crate::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(asset),
            _ => return Err(invalid("Saved checkpoint scope")),
        };
        let physical = tables
            .physical
            .as_ref()
            .ok_or_else(|| invalid("Saved actual physical witness missing"))?;
        require(
            original.expected_revision.value() == physical.publication.publication_generation,
            "Saved original expected PR is actual frozen physical generation",
        )?;
        let physical_catalog = physical.catalog.as_ref();
        let physical_saved = &physical.saved;
        if let Some(owner) = scope {
            require(
                tables.owners.contains_key(&owner)
                    && tables.selected_catalog.assets.contains_key(&owner)
                    && physical_catalog.assets.contains_key(&owner),
                "requires_SaveAll: historical isolated owner missing inventory",
            )?;
        }
        if settings_scope {
            require(
                tables
                    .settings
                    .main
                    .is_none_or(|id| all || physical_catalog.assets.contains_key(&id)),
                "requires_SaveAll: historical Settings main absent physical inventory",
            )?;
        }
        let targeted: Vec<_> = tables
            .owners
            .keys()
            .filter(|id| {
                !matches!(original.command, crate::ProjectCommand::SaveSettings)
                    && scope.is_none_or(|owner| owner == **id)
            })
            .copied()
            .collect();
        let input_binding = save_binding(&original, expected, SavePolicy::Checkpoint, b)?;
        let binding = frozen_save_binding(input_binding, &witness.source, &targeted, b)?;
        let namespace = cell_id::NamespacedIdGenerator::new(self.project.into_raw());
        require(
            entry.logical_id
                == namespace.derive::<db::ChangeSetId>(format!(
                    "reference-save-checkpoint/1/{}/{binding}",
                    original.command_id
                )),
            "Saved checkpoint original identity",
        )?;
        let mut acted_owners = Vec::new();
        let mut desired = tables.saved.clone();
        if all {
            desired.retain(|id, _| tables.owners.contains_key(id));
        }
        let mut requirements = BTreeSet::new();
        crate::external_plan::authorize(self.state, &original.principal, "project.view", None)?;
        for id in &targeted {
            for capability in ["asset.view", "project.domain.commit"] {
                crate::external_plan::authorize(
                    self.state,
                    &original.principal,
                    capability,
                    Some(*id),
                )?;
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    capability,
                    *id,
                ));
            }
            let author = &tables.owners[id];
            let before = tables.saved.get(id);
            let reusable = crate::history::reference_resource_save::reusable_candidate(
                author,
                before,
                physical_saved.get(id),
            );
            let after = if let Some(reused) = reusable {
                reused
            } else {
                let id_revision = namespace.derive::<db::AssetRevisionId>(format!(
                    "reference-saved-revision/1/{}/{binding}/{id}/{}",
                    original.command_id, author.image
                ));
                let edge = edges
                    .iter()
                    .find(|e| e.owner == *id)
                    .ok_or_else(|| invalid("Saved new selection edge missing"))?;
                let after = edge
                    .after
                    .as_ref()
                    .ok_or_else(|| invalid("Saved active target is Absent"))?;
                let record = self
                    .state
                    .catalog
                    .revisions
                    .get(&id_revision)
                    .ok_or_else(|| invalid("Saved new immutable record missing"))?;
                let message = match &original.command {
                    crate::ProjectCommand::CommitWorkingCopy { message, .. } => message.as_str(),
                    _ => original.label.as_str(),
                };
                require(
                    after.owner == *id
                        && after.image == author.image
                        && after.author_revision == author.revision
                        && after.revision == id_revision
                        && record.id == id_revision
                        && record.asset_id == *id
                        && record.parent == before.map(|s| s.revision)
                        && record.author == original.principal.principal()
                        && record.created_at == after.updated_at
                        && record.message == message
                        && !tables.catalog.revisions.contains_key(&record.id),
                    "Saved new exact revision producer",
                )?;
                after.clone()
            };
            let acted =
                !crate::history::reference_resource_save::same_optional_saved(before, Some(&after))
                    || !crate::history::reference_resource_save::same_optional_saved(
                        physical_saved.get(id),
                        Some(&after),
                    );
            if acted {
                acted_owners.push(*id);
                let proof = witness
                    .body_targets
                    .iter()
                    .find(|p| p.target.owner == *id)
                    .ok_or_else(|| invalid("Saved acted body proof missing"))?;
                let member = witness
                    .images
                    .iter()
                    .find(|p| p.key == author.image.to_string())
                    .ok_or_else(|| invalid("Saved original target image membership missing"))?;
                self.verify_saved_body_proof(proof, &member.value, author, &after, b)
                    .await?;
            }
            desired.insert(*id, after);
        }
        require(
            witness.body_targets.len() <= MAX_ACTIVE_AUTHORS
                && witness
                    .body_targets
                    .iter()
                    .map(|p| p.target.owner)
                    .collect::<Vec<_>>()
                    == acted_owners,
            "Saved exact acted target set, no header body credit",
        )?;
        let keys: BTreeSet<_> = tables.saved.keys().chain(desired.keys()).copied().collect();
        let expected_edges: Vec<_> =
            keys.into_iter()
                .filter_map(|owner| {
                    let before = tables.saved.get(&owner);
                    let after = desired.get(&owner);
                    (!crate::history::reference_resource_save::same_optional_saved(before, after))
                        .then(|| SelectionChange {
                            owner,
                            before: before.cloned(),
                            after: after.cloned(),
                        })
                })
                .collect();
        require(
            codec::encode(&expected_edges, CONTROL_BYTES, b)?
                == codec::encode(edges, CONTROL_BYTES, b)?,
            "Saved exact sparse difference",
        )?;
        let resource_dirty = crate::history::reference_resources::resource_projection_token(
            tables.catalog.as_ref(),
            b,
        )? != crate::history::reference_resources::resource_projection_token(
            tables.selected_catalog.as_ref(),
            b,
        )?;
        require(
            resource_catalog.is_some() == (all && resource_dirty),
            "Saved resource selection scope",
        )?;
        if let Some(edge) = resource_catalog {
            require(
                edge.before == witness.header.selected_resource_catalog
                    && edge.after == witness.header.catalog,
                "Saved resource frozen endpoints",
            )?;
        }
        let folder_dirty = witness.header.folders != witness.header.selected_folders;
        require(
            folders.is_some() == (all && folder_dirty),
            "Saved Folders selection scope",
        )?;
        if let Some(edge) = folders {
            require(
                witness.header.selected_folders.as_ref() == Some(&edge.before)
                    && witness.header.folders.as_ref() == Some(&edge.after),
                "Saved Folders frozen endpoints",
            )?;
        }
        require(
            archive.is_some() == (all && witness.header.archive != witness.header.selected_archive),
            "Saved Archive selection scope",
        )?;
        if let Some(edge) = archive {
            require(
                edge.before == witness.header.selected_archive
                    && edge.after == witness.header.archive,
                "Saved Archive frozen endpoints",
            )?;
        }
        require(
            settings.is_some()
                == (settings_scope
                    && selected_settings(&witness.header) != &witness.header.settings),
            "Saved Settings selection scope",
        )?;
        if let Some(edge) = settings {
            require(
                edge.before == *selected_settings(&witness.header)
                    && edge.after == witness.header.settings,
                "Saved Settings frozen endpoints",
            )?;
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            ));
            if let Some(id) = tables.settings.main {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    id,
                ));
            }
        }
        if folders.is_some() || resource_catalog.is_some() || archive.is_some() {
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            ));
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        if all {
            for id in tables
                .saved
                .keys()
                .filter(|id| !tables.owners.contains_key(id))
            {
                for capability in ["asset.view", "project.domain.commit"] {
                    requirements.insert(crate::AuthorizationRequirement::asset(
                        &self.state.catalog,
                        capability,
                        *id,
                    ));
                }
            }
        }
        require(
            !edges.is_empty()
                || settings.is_some()
                || folders.is_some()
                || resource_catalog.is_some()
                || archive.is_some(),
            "empty logical Saved checkpoint forbidden",
        )?;
        let mut forward = Vec::new();
        let mut reverse = Vec::new();
        for edge in edges {
            if let Some(author) = tables.owners.get(&edge.owner) {
                forward.push(crate::ProjectChange::AssetRevisionChanged {
                    asset: edge.owner,
                    before: edge.before.as_ref().map(|s| s.revision),
                    after: edge.after.as_ref().map(|s| s.revision),
                });
                forward.push(crate::ProjectChange::WorkingCopyChanged {
                    asset: edge.owner,
                    dirty: edge.after.as_ref().is_none_or(|s| s.image != author.image),
                });
            }
        }
        for edge in edges.iter().rev() {
            if let Some(author) = tables.owners.get(&edge.owner) {
                reverse.push(crate::ProjectChange::AssetRevisionChanged {
                    asset: edge.owner,
                    before: edge.after.as_ref().map(|s| s.revision),
                    after: edge.before.as_ref().map(|s| s.revision),
                });
                reverse.push(crate::ProjectChange::WorkingCopyChanged {
                    asset: edge.owner,
                    dirty: edge.before.as_ref().is_none_or(|s| s.image != author.image),
                });
            }
        }
        if let Some(edge) = settings {
            forward.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if let Some(edge) = folders {
            forward.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if resource_catalog.is_some() {
            let before = crate::history::reference_resources::resource_projection_token(
                tables.selected_catalog.as_ref(),
                b,
            )?;
            let after = crate::history::reference_resources::resource_projection_token(
                tables.catalog.as_ref(),
                b,
            )?;
            forward.push(crate::ProjectChange::ResourceSavedSelectionChanged { before, after });
            reverse.push(crate::ProjectChange::ResourceSavedSelectionChanged {
                before: after,
                after: before,
            });
        }
        if let Some(edge) = archive {
            forward.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if all
            && (!crate::history::reference_resource_save::same_resource_business(
                tables.catalog.as_ref(),
                physical_catalog,
            ) || witness.header.folders != physical.publication.folders
                || witness.header.archive != physical.publication.archive)
        {
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            ));
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        if settings_scope && witness.header.settings != physical.publication.settings {
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            ));
            if let Some(id) = tables.settings.main {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    id,
                ));
            }
        }
        for id in crate::history::reference_resource_save::physical_changed_owners(
            &original.command,
            &tables.owners,
            &tables.saved,
            physical_saved,
        ) {
            for capability in ["asset.view", "project.domain.commit"] {
                requirements.insert(crate::AuthorizationRequirement::asset(
                    physical_catalog,
                    capability,
                    id,
                ));
            }
        }
        let requirements: Vec<_> = requirements.into_iter().collect();
        require(
            entry.forward_requirements == requirements
                && entry.reverse_requirements == requirements,
            "Saved exact current capability requirements",
        )?;
        let mut change = crate::ProjectChangeSet::from_reference_selection(
            entry.logical_id,
            &entry.label,
            edges.iter().map(|e| e.owner).collect(),
            forward,
            reverse,
            requirements,
        );
        require(
            change.estimated_bytes() as u64 == entry.charge,
            "Saved verified charge",
        )?;
        authorize_entry(self.state, &original.principal, &change, false)?;
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                self.project,
                &original,
                crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
                Some(expected.into()),
            ),
        )?;
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid("Saved original request missing"));
        };
        let resource_cache = resource_catalog.as_ref().map(|edge| {
            (
                (edge.before.clone(), tables.selected_catalog.clone()),
                (edge.after.clone(), tables.catalog.clone()),
            )
        });
        let mut folder_cache = None;
        if let Some(edge) = folders {
            let before: Folders =
                codec::read(self.storage, &edge.before, self.project, Role::Folders, b).await?;
            let after: Folders =
                codec::read(self.storage, &edge.after, self.project, Role::Folders, b).await?;
            folder_cache = Some((
                (edge.before.clone(), Arc::new(before)),
                (edge.after.clone(), Arc::new(after)),
            ));
        }
        let mut settings_cache = None;
        if let Some(edge) = settings {
            let before: db::ProjectSettings =
                codec::read(self.storage, &edge.before, self.project, Role::Settings, b).await?;
            let after: db::ProjectSettings =
                codec::read(self.storage, &edge.after, self.project, Role::Settings, b).await?;
            settings_cache = Some((
                (edge.before.clone(), Arc::new(before)),
                (edge.after.clone(), Arc::new(after)),
            ));
        }
        let mut archive_cache = None;
        if let Some(edge) = archive {
            let (before, _) = self
                .hydrate_archive(&edge.before, tables.selected_catalog.as_ref(), b)
                .await?;
            let (after, _) = self
                .hydrate_archive(&edge.after, tables.catalog.as_ref(), b)
                .await?;
            archive_cache = Some(((edge.before.clone(), before), (edge.after.clone(), after)));
        }
        // 两份context Archive无论是否有选择边都是真FULL owning proof。
        self.hydrate_archive(&witness.header.archive, tables.catalog.as_ref(), b)
            .await?;
        self.hydrate_archive(
            &witness.header.selected_archive,
            tables.selected_catalog.as_ref(),
            b,
        )
        .await?;
        change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        if let Some((before, after)) = resource_cache {
            change = change.with_asset_path_catalogs(before, after, b)?;
        }
        if let Some((before, after)) = folder_cache {
            change = change.with_resource_folders(before, after, b)?;
        }
        if let Some((before, after)) = settings_cache {
            change = change.with_resource_settings(before, after, b)?;
        }
        if let Some((before, after)) = archive_cache {
            change = change.with_resource_archives(before, after, b)?;
        }
        Ok(change)
    }
}
