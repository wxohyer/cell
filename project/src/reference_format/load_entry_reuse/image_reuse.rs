//! `Images` 在热复用、就绪搬移与条目/镜像复用时的校验与借用实现。

use super::*;

impl<S: AsyncStorage> Images<'_, S> {
    pub(in super::super) fn remember_cause(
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
            || !super::super::ready_audit::has_source_fact(source, reference, None, b)?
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
            let Some(reference) = super::super::ready_audit::ready_image_key(id, b, |key, b| {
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
        let moved_reads = super::super::ready_audit::MovedReadProbe::start();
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

    pub(in super::super) async fn try_reuse_entry(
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

    pub(in super::super) async fn try_reuse_image(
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
            && super::super::ready_audit::has_source_fact(prior, &reference, Some((owner, id)), b)?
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

