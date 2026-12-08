//! `EntryReuse` 的冻结保存增量证明、缺席结果判定与刷新逻辑。

use super::*;

impl<'a> EntryReuse<'a> {
    pub(super) fn frozen_image_reference(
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
        let key = super::super::super::warm_image_lookup::image_key(id, b)?;
        self.image_mappings.old_reference_copy(&key, b)
    }

    pub(super) fn frozen_entry_inputs(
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
    pub(in super::super) fn checkpoint_delta_proof(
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
    ) -> Result<Option<&'a super::super::transition_reuse::VerifiedDeltaTransition>> {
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
    pub(in super::super) fn frozen_delta_proof(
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
    ) -> Result<Option<&'a super::super::transition_reuse::VerifiedDeltaTransition>> {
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
    pub(in super::super) fn frozen_absent_delta_proof(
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
    ) -> Result<Option<&'a super::super::transition_reuse::VerifiedDeltaTransition>> {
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
    pub(in super::super) fn frozen_absent_result(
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
    ) -> Result<Option<&'a super::super::transition_reuse::VerifiedDeltaTransition>> {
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
        Ok(super::super::transition_reuse::matches_exact_proof(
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

    pub(in super::super) fn note_frozen_delta(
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

    pub(in super::super) fn finish_reuse_validation(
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
    pub(in super::super) fn saved_canonical_target_is_current(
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

    pub(super) async fn refresh<S: AsyncStorage>(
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

pub(super) fn current_codec(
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

