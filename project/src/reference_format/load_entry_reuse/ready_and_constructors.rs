//! `EntryReuse` 的就绪态历史/清单追踪与各类复用上下文构造器。

use super::*;

impl<'a> EntryReuse<'a> {
    pub(in super::super) fn enable_ready(
        &mut self,
        audit: &'a mut super::super::ready_audit::ReadyAudit,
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

    pub(in super::super) fn carry_inventory_image(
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
        if !super::super::ready_audit::ready_image_key(id, b, |canonical, _| Ok(canonical == key))?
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
            || !super::super::ready_audit::has_source_fact(self.prior, reference, Some((owner, id)), b)?
        {
            return Ok(false);
        }
        // No new Image carrier or fresh marker. The validated exact alias and
        // closed root remain in the original job map until the final seal.
        ready.audit.note_hit(2);
        Ok(true)
    }

    pub(in super::super) fn ready_saved_image(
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
        let Some(image_ref) = super::super::ready_audit::ready_image_key(selection.image, b, |key, b| {
            self.image_mappings.old_reference_copy(key, b)
        })?
        else {
            return Ok(None);
        };
        if !super::super::ready_audit::has_source_fact(
            self.prior,
            &image_ref,
            Some((selection.owner, selection.image)),
            b,
        )? || !super::super::ready_audit::has_source_fact(self.prior, reference, None, b)?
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

    pub(in super::super) fn remember_ready_saved(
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
    pub(in super::super) fn retained_terminal_fact(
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

    pub(in super::super) fn begin_ready_history(&mut self, b: &mut Budget) -> Result<()> {
        if let Some(ready) = self.ready.as_mut() {
            ready.audit.recheck_state_rules(b)?;
            ready.audit.begin_history()?;
        }
        Ok(())
    }

    pub(in super::super) fn mark_ready_history_seen(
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

    pub(in super::super) fn begin_ready_inventory(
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

    pub(in super::super) fn ready_history_node(
        &mut self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<Option<HistoryNode>> {
        let Some(ready) = self.ready.as_mut() else {
            return Ok(None);
        };
        ready.audit.history_node(reference, self.prior, b)
    }

    pub(in super::super) fn ready_history_leaf(
        &mut self,
        reference: &ObjectRef,
        operation: crate::ProjectChangeSet,
        b: &mut Budget,
    ) -> Result<super::super::ready_audit::RuntimeHistoryTree> {
        use super::super::ready_audit::RuntimeHistoryTree as Tree;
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

    pub(in super::super) fn ready_history_branch(
        &mut self,
        reference: &ObjectRef,
        left: super::super::ready_audit::RuntimeHistoryTree,
        right: super::super::ready_audit::RuntimeHistoryTree,
        b: &mut Budget,
    ) -> Result<super::super::ready_audit::RuntimeHistoryTree> {
        use super::super::ready_audit::RuntimeHistoryTree as Tree;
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

    pub(in super::super) fn remember_ready_history_node(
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

    pub(in super::super) fn current_image_reference(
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
    pub(in super::super) fn inventory_owner_hint(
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
    pub(in super::super) fn new(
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
    pub(in super::super) fn new_for_state(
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

    pub(in super::super) fn for_frozen_save(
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

    pub(in super::super) fn for_checkpoint_save_proof(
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
        save_delta_audit: Option<&'a super::super::ready_audit::ReadyAudit>,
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
    pub(in super::super) fn for_saved_images(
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

}
