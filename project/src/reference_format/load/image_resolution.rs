//! 冷加载镜像解析与资源归档验证模块：负责 Image/Exact/Saved 内容解包、基线共享与 Pin 闭包校验。

use super::*;

impl<S: AsyncStorage> Images<'_, S> {
    pub(super) fn pending(&self) -> Option<&ObjectBatch> {
        self.warm_images.as_ref().map(|(_, pending)| *pending)
    }
    pub(super) fn cold_index(&self) -> Result<&Index> {
        require(
            self.warm_images.is_none(),
            "Cold image reuse excludes warm lookup",
        )?;
        self.index
            .ok_or_else(|| invalid("Cold image index missing"))
    }
    pub(super) async fn image_reference(&self, id: ImageId, b: &mut Budget) -> Result<ObjectRef> {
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn entry_transition_proof<'a>(
        &'a self,
        adapter: &Arc<dyn ProjectDomainAdapter>,
        before: &ResolvedImage,
        after: &'a ResolvedImage,
        owner: AssetId,
        before_revision: u64,
        after_revision: u64,
        codec: &CodecIdentity,
        delta: &ObjectRef,
        payload: &serde_json::Value,
        frozen_forward_cause: bool,
        b: &mut Budget,
    ) -> Result<Option<EntryDeltaProof<'a>>> {
        if let Some(proof) = transition_reuse::exact_local_proof(
            self.transition_scope.as_ref(),
            self.warm_images.is_none(),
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
        )? {
            return Ok(Some(EntryDeltaProof::Local(proof)));
        }
        let Some(reuse) = &self.entry_reuse else {
            return Ok(None);
        };
        if frozen_forward_cause
            && let Some(proof) = reuse.frozen_delta_proof(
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
        {
            return Ok(Some(EntryDeltaProof::Frozen(proof)));
        }
        Ok(reuse
            .checkpoint_delta_proof(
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
            .map(EntryDeltaProof::Checkpoint))
    }

    pub(super) async fn verify_declared_image(
        &mut self,
        key: &str,
        reference: &ObjectRef,
        catalog: &db::ResourceCatalog,
        b: &mut Budget,
    ) -> Result<()> {
        let id: ImageId = key.parse().map_err(io)?;
        if let (Some(index), Some(reuse)) = (self.index, self.entry_reuse.as_mut())
            && reuse.carry_inventory_image(
                index,
                self.state,
                self.domains,
                key,
                id,
                reference,
                b,
            )?
        {
            return Ok(());
        }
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
            codec::read_raw_with_pending(
                self.storage,
                self.pending(),
                reference,
                self.project,
                Role::Image,
                b,
            )
            .await?;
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
            codec::read_raw_with_pending(
                self.storage,
                self.pending(),
                reference,
                self.project,
                Role::Image,
                b,
            )
            .await?;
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
            let image: Image = codec::read_with_pending(
                self.storage,
                self.pending(),
                reference,
                self.project,
                Role::Image,
                b,
            )
            .await?;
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
    pub(super) async fn canonical_bytes(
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
    pub(super) async fn get_exact(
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

    pub(super) async fn get_exact_outcome(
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
        let record: Image = codec::read_with_pending(
            self.storage,
            self.pending(),
            reference,
            self.project,
            Role::Image,
            b,
        )
        .await?;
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
        let profile = adapter
            .persistence_descriptor()
            .ok_or_else(|| invalid("exact image domain missing"))?;
        let (body, verified_canonical) = match &record.representation {
            Representation::Full {
                body,
                semantic_digest,
            } => {
                require(
                    body.length <= profile.max_body_bytes,
                    "exact Full body bound",
                )?;
                b.resident(body.length)?;
                let bytes = codec::read_raw_with_pending(
                    self.storage,
                    self.pending(),
                    body,
                    self.project,
                    Role::RawBody,
                    b,
                )
                .await?;
                let kind = ProjectDomainFullImageOpenKind::Exact;
                crate::domain_preparation::with_full_image_open_budget(
                    adapter.as_ref(),
                    owner,
                    bytes,
                    kind,
                    profile,
                    b,
                    |b, bytes, opened| {
                        let references = opened.working_state.referenced_assets();
                        crate::history::reference_dependencies::validate_known(
                            &self.state.catalog,
                            references,
                            b,
                        )?;
                        let current_root = current
                            .body
                            .working_state()
                            .ok_or_else(|| invalid("exact Full current root missing"))?;
                        let compare = (references.len() as u64)
                            .checked_mul(512)
                            .ok_or_else(|| budget("exact Full reference comparison"))?;
                        b.work(compare)?;
                        require(
                            references == current_root.referenced_assets(),
                            "exact Full current root references differ",
                        )?;
                        let (opened_body, canonical) = finish_combined_full_image(
                            adapter.as_ref(),
                            &record.codec,
                            *semantic_digest,
                            kind,
                            bytes,
                            opened,
                            b,
                        )?;
                        Ok((opened_body, Some(canonical)))
                    },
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
                        Ok(((value, None), metrics))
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
                let value: serde_json::Value = codec::read_with_pending(
                    self.storage,
                    self.pending(),
                    delta,
                    self.project,
                    Role::Delta,
                    b,
                )
                .await?;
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
                    || adapter.validate_persisted_delta(owner, &record.codec.working_schema, &value),
                )?;
                require(
                    next.schema() == record.codec.working_schema
                        && next.referenced_assets() == root.referenced_assets(),
                    "exact historical delta topology",
                )?;
                (ProjectDocumentBytes::from_working_state(next), None)
            }
        };
        let old = match verified_canonical {
            Some(canonical) => {
                b.work(canonical.len() as u64)?;
                canonical
            }
            None => self.canonical_bytes(owner, &body, b).await?,
        };
        let now = self.canonical_bytes(owner, &current.body, b).await?;
        require(
            old == now,
            "exact historical/current image canonical equivalence",
        )?;
        // 当前正文只用于这次完整比较；旧正文仍可能移交给 Saved acted proof。
        drop(now);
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

    pub(super) fn consume_saved_canonical(
        &self,
        handoff: SavedCanonicalHandoff,
        original: &ObjectRef,
        exact: &ResolvedImage,
        b: &mut Budget,
    ) -> Result<Vec<u8>> {
        b.work((std::mem::size_of::<SavedCanonicalHandoff>() + 128) as u64)?;
        let levels = u64::from(usize::BITS - self.resolved.len().max(1).leading_zeros()) + 2;
        b.work(
            levels * (std::mem::size_of::<ImageId>() + std::mem::size_of::<ResolvedImage>()) as u64,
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

    pub(super) async fn verify_saved_body_proof(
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
            self.pending().unwrap_or(&ObjectBatch::default()),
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

    pub(super) async fn hydrate_archive(
        &mut self,
        reference: &ObjectRef,
        catalog: &db::ResourceCatalog,
        b: &mut Budget,
    ) -> Result<(Arc<ResourceArchive>, Vec<crate::ProjectResourceTombstone>)> {
        let archive = super::resource_archive::read_metadata_with_pending(
            self.storage,
            self.pending(),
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
                b.record_retention_archive_image(&archived.image)?;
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
    pub(super) async fn saved_content(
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
        let ready_saved = if let Some(reuse) = self.entry_reuse.as_mut() {
            match reuse.ready_saved_image(&domain, &image, selection, &reference, b)? {
                Some((_, Some(saved))) => return Ok(saved),
                Some((image, None)) => Some(image),
                None => None,
            }
        } else {
            None
        };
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
        let bytes = codec::read_raw_with_pending(
            self.storage,
            self.pending(),
            &reference,
            self.project,
            Role::RawBody,
            b,
        )
        .await?;
        // 完整RawBody哈希与已验证canonical语义digest相同，复用同一typed语义root；
        // baseline确切采用此revision的实际content，不重编码或借当前表示取地址。
        let body = saved_baseline::finish(&image, &reference, bytes, borrow_baseline, b)?;
        let resolved = ResolvedSaved {
            selection: selection.clone(),
            reference: reference.clone(),
            body,
        };
        if let (Some(reuse), Some(image)) = (self.entry_reuse.as_mut(), ready_saved) {
            reuse.remember_ready_saved(image, &resolved, b)?;
        }
        self.ledger.ledger_leaf(&reference);
        self.saved
            .insert((selection.owner, selection.revision), resolved.clone());
        Ok(resolved)
    }
    pub(super) async fn verify_resolved_pins(&mut self, image: &ResolvedImage, b: &mut Budget) -> Result<()> {
        let root = image
            .body
            .working_state()
            .ok_or_else(|| invalid("pinned source typed root missing"))?;
        let pending = self.warm_images.as_ref().map(|(_, pending)| *pending);
        let cache = if self.warm_images.is_none() && self.index.is_some() {
            Some(&mut self.descriptor_roots)
        } else {
            None
        };
        let expected = crate::history::reference_pin_closure::resolve_with_roots(
            self.storage,
            pending.unwrap_or(&ObjectBatch::default()),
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
                self.pending().unwrap_or(&ObjectBatch::default()),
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
    pub(super) async fn get(&mut self, id: ImageId, owner: AssetId, b: &mut Budget) -> Result<ResolvedImage> {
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
            let image: Image = codec::read_with_pending(
                self.storage,
                self.pending(),
                &reference,
                self.project,
                Role::Image,
                b,
            )
            .await?;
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
                    let bytes = codec::read_raw_with_pending(
                        self.storage,
                        self.pending(),
                        body,
                        self.project,
                        Role::RawBody,
                        b,
                    )
                    .await?;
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
                        self.pending().unwrap_or(&ObjectBatch::default()),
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
                    // 只共享紧容量原文；额外容量的输入继续沿原拥有式路径。
                    // 新 Arc 和完整 Body 壳在原作业中先付费，不借释放旧副本退费。
                    reserve_shared_baseline(&bytes, b)?;
                    let kind = ProjectDomainFullImageOpenKind::Current;
                    let (body_value, canonical_len) =
                        crate::domain_preparation::with_full_image_open_budget(
                            adapter.as_ref(),
                            owner,
                            bytes,
                            kind,
                            limits,
                            b,
                            |b, bytes, opened| {
                                let (body, canonical) = finish_combined_full_image(
                                    adapter.as_ref(),
                                    &image.codec,
                                    *semantic_digest,
                                    kind,
                                    bytes,
                                    opened,
                                    b,
                                )?;
                                Ok((body, canonical.len() as u64))
                            },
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
                                let canonical_len = canonical.len() as u64;
                                // 完整 canonical 校验已经结束，先释放临时正文再分配 typed root。
                                // 原 Work／Stage／Resident 收费保留，不能把释放当作预算返还。
                                drop(canonical);
                                let (body, metrics) = open_verified_baseline(
                                    adapter.as_ref(),
                                    owner,
                                    bytes,
                                    &image.codec.working_schema,
                                )?;
                                Ok(((body, canonical_len), metrics))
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
            let value: serde_json::Value = codec::read_with_pending(
                self.storage,
                self.pending(),
                delta,
                self.project,
                Role::Delta,
                b,
            )
            .await?;
            let reducer = base
                .body
                .working_state()
                .ok_or_else(|| invalid("image base reducer"))?;
            let cause_rules = if self.warm_images.is_none()
                && !*reverse
                && adapter.supports_same_job_delta_transition_reuse()
                && reducer.requires_transition_budget_for(&value)
            {
                transition_reuse::sample_cause_rules(adapter.as_ref(), b)?
            } else {
                None
            };
            let next = crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                reducer.as_ref(),
                &value,
                *reverse,
                delta.length,
                b,
                || adapter.validate_persisted_delta(owner, &image.codec.working_schema, &value),
            )?;
            require(
                next.schema() == image.codec.working_schema
                    && next.referenced_assets() == reducer.referenced_assets(),
                "delta result codec/topology",
            )?;
            let transition_proof = transition_reuse::VerifiedDeltaTransition::capture(
                &mut self.transition_scope,
                self.warm_images.is_none(),
                adapter,
                &image,
                reducer,
                &next,
                &value,
                cause_rules,
                b,
            )?;
            // No full-byte encoding for each delta. The actual deterministic
            // reducer's exact-old-value checks derive this endpoint from its
            // verified base; entry validation below independently verifies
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

pub(super) fn reserve_shared_baseline(bytes: &Vec<u8>, b: &mut Budget) -> Result<()> {
    if bytes.capacity() == bytes.len() {
        let metadata = ProjectDocumentBytes::shared_baseline_allocation_upper();
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finish_combined_full_image(
    adapter: &dyn ProjectDomainAdapter,
    codec: &CodecIdentity,
    semantic_digest: BlobId,
    kind: ProjectDomainFullImageOpenKind,
    bytes: Vec<u8>,
    opened: ProjectDomainFullImageOpening,
    b: &mut Budget,
) -> Result<(ProjectDocumentBytes, Vec<u8>)> {
    let descriptor = [&codec.domain, &codec.canonical_codec, &codec.working_schema]
        .into_iter()
        .try_fold(
            std::mem::size_of::<CodecIdentity>() as u64 + 128,
            |total, text| {
                (text.len() as u64)
                    .checked_mul(2)
                    .and_then(|len| total.checked_add(len))
            },
        )
        .ok_or_else(|| budget("combined Full codec metadata"))?;
    b.work(descriptor)?;
    b.stage(descriptor)?;
    descriptor_matches(&runtime::descriptor(adapter)?, codec)?;
    let ProjectDomainFullImageOpening {
        working_state,
        canonical,
    } = opened;
    b.work(canonical.len() as u64)?;
    require(
        BlobId::for_bytes(&canonical) == semantic_digest,
        "combined Full semantic image digest",
    )?;
    // Current with a tight buffer already reserved this baseline shell before
    // admission. Exact and loose buffers have no earlier shell reservation.
    if kind == ProjectDomainFullImageOpenKind::Exact || bytes.len() != bytes.capacity() {
        let shell = ProjectDocumentBytes::shared_baseline_allocation_upper();
        b.work(shell)?;
        b.stage(shell)?;
        b.resident(shell)?;
    }
    Ok((
        ProjectDocumentBytes::with_baseline(working_state, bytes),
        canonical,
    ))
}

/// 调用方已完成原文、完整 canonical digest 与 opening 准入；此处仅决定字节所有权。
pub(super) fn open_verified_baseline(
    adapter: &dyn ProjectDomainAdapter,
    owner: AssetId,
    bytes: Vec<u8>,
    schema: &str,
) -> Result<(
    ProjectDocumentBytes,
    Option<crate::ProjectDomainPreparationMetrics>,
)> {
    let checked = |reducer: Option<Arc<dyn crate::ProjectDomainWorkingState>>| {
        let reducer = reducer.ok_or_else(|| invalid("persistent domain reducer missing"))?;
        require(
            reducer.schema() == schema,
            "unsupported typed source topology",
        )?;
        Ok::<_, crate::ProjectCommandError>(reducer)
    };
    if bytes.capacity() == bytes.len() {
        let bytes = Arc::new(bytes);
        let reducer = checked(adapter.open_working_state_shared(owner, bytes.clone())?)?;
        let metrics = reducer.preparation_metrics();
        Ok((
            ProjectDocumentBytes::with_shared_baseline(reducer, bytes),
            metrics,
        ))
    } else {
        let reducer = checked(adapter.open_working_state(owner, &bytes)?)?;
        let metrics = reducer.preparation_metrics();
        Ok((ProjectDocumentBytes::with_baseline(reducer, bytes), metrics))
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
    clean_saved: Option<(
        &CleanSavedEntrypointSource,
        &crate::ProjectWorkingCopy,
        &VerifiedResourceSource,
    )>,
    b: &mut Budget,
) -> Result<(
    ObjectBatch,
    Option<crate::history::reference_domain_resource::VerifiedResourcePins>,
    bool,
)> {
    codec::expected_reference(project, Role::Catalog, catalog, &header.catalog, b)
        .map_err(|error| exact_context(error, "cold load.rs original L520: "))?;
    warm_images.matches_source(project, source, &header.images)?;
    let folders = read_folders_with_pending(
        storage,
        Some(pending),
        project,
        header
            .folders
            .as_ref()
            .ok_or_else(|| invalid("author Folders root required"))?,
        catalog,
        b,
    )
    .await?;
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
        storage,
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
    let mut reused_saved = false;
    for (id, (reference, image)) in related {
        if let Some((proof, copy, tables)) = clean_saved
            && proof.qualifies(source, copy, tables, &reference, &image)
        {
            let adapter = runtime::adapter(&context, image.owner, domains)?;
            boxed_cold_state_future(b, |b| proof.refresh(storage, adapter, &context, copy, b))?
                .await?;
            let facts = (3
                * (std::mem::size_of::<history_ledger::Key>()
                    + std::mem::size_of::<history_ledger::Fact>())
                + 1024) as u64;
            b.work(facts)?;
            b.stage(facts)?;
            b.resident(facts)?;
            images.ledger.ledger_image(&reference, &image);
            reused_saved = true;
            continue;
        }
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
    let selected: db::ResourceCatalog = codec::read_with_pending(
        storage,
        Some(pending),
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
    if let Some((proof, _, _)) = clean_saved.filter(|_| reused_saved) {
        proof.recheck_head(storage, b).await?;
    }
    Ok((images.ledger, verified_pins, reused_saved))
}
