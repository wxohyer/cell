//! 原 DomainFull 冷因果校验的独立有界 future。普通 typed entry 不携带这些局部状态。
//! 算法、完整 source/nonce/权限/双 Diff 验证与费用沿原入口，未增加缓存或预算。
use super::*;

impl<S: AsyncStorage> Images<'_, S> {
    pub(super) async fn domain_full_entry(
        &mut self,
        reference: &ObjectRef,
        entry: &Entry,
        effect: &Effect,
        original: &crate::ProjectSessionEditRequest,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        let Effect::DomainFull {
            owner,
            before,
            after,
            before_revision,
            after_revision,
            saved_image_at_creation,
            source,
            codec,
            allocation,
            forward_diff,
            reverse_diff,
        } = effect
        else {
            return Err(invalid("Full entry helper requires DomainFull effect"));
        };
        Ok({
            let crate::ProjectCommand::ApplySemanticAction {
                asset,
                request: action,
            } = &original.command.command
            else {
                return Err(invalid("Full original command kind"));
            };
            require(
                entry.label == original.command.label,
                "Full original command label",
            )?;
            require(
                asset == owner
                    && before != after
                    && after_revision.checked_sub(1) == Some(*before_revision)
                    && action.expected_revision == Some(*before_revision)
                    && !action.dry_run,
                "Full original owning endpoint/revision",
            )?;
            let adapter = runtime::adapter(self.state, *owner, self.domains)?.clone();
            let profile = adapter
                .persistence_descriptor()
                .ok_or_else(|| invalid("Full descriptor missing"))?;
            require(
                profile.operations.contains(&action.operation.as_str())
                    && adapter.supports_full_action(action),
                "Full original producer profile",
            )?;
            descriptor_matches(&runtime::descriptor(adapter.as_ref())?, codec)?;
            let tables = save_witness::verify_resource_source_with_catalogs(
                self.storage,
                &ObjectBatch::default(),
                self.project,
                source,
                self.catalogs.as_mut(),
                b,
            )
            .await?;
            let publication = save_witness::verify_full_source_publication(
                self.storage,
                &ObjectBatch::default(),
                self.project,
                source,
                original.command.expected_revision,
                b,
            )
            .await?;
            self.ledger.merge_charged(&publication, b)?;
            require(
                source.header.cursor == original.expected
                    && tables
                        .owners
                        .get(owner)
                        .is_some_and(|o| o.image == *before && o.revision == *before_revision)
                    && tables.saved.get(owner).map(|s| s.image) == *saved_image_at_creation
                    && tables.related.len() == 1,
                "Full complete original source and Saved interpretation",
            )?;
            let (exact_ref, exact_image) = tables
                .related
                .get(before)
                .ok_or_else(|| invalid("Full original before witness missing"))?;
            require(
                exact_image.owner == *owner && exact_image.author_revision == *before_revision,
                "Full exact before witness identity",
            )?;
            let old = self.get_exact(exact_ref, *before, *owner, b).await?;
            let new = self.get(*after, *owner, b).await?;
            require(
                old.record.author_revision == *before_revision
                    && new.record.author_revision == *after_revision,
                "Full resolved endpoint author revisions",
            )?;
            let Representation::Full {
                body: after_body,
                semantic_digest,
            } = &new.record.representation
            else {
                return Err(invalid("Full after must be canonical Full representation"));
            };
            require(
                after_body.digest == *semantic_digest,
                "Full after raw/canonical identity",
            )?;
            if let Some(saved) = saved_image_at_creation {
                self.get(*saved, *owner, b).await?;
            }
            let (_, tombstones) = self
                .hydrate_archive(&source.header.archive, tables.catalog.as_ref(), b)
                .await?;
            // complete_tables已用此精确投影校验selectedArchive；同调用借用原Arc。
            // 未启用Cold来源carrier时仍保原完整构造，不从近似metadata猜投影。
            let selected_fallback = if tables.selected_layer.is_none() {
                Some(
                    crate::history::reference_resources::project_resource_metadata(
                        tables.catalog.as_ref(),
                        tables.selected_catalog.as_ref(),
                        b,
                    )?,
                )
            } else {
                None
            };
            let selected = tables
                .selected_layer
                .as_ref()
                .or(selected_fallback.as_ref())
                .ok_or_else(|| invalid("Full selected source projection missing"))?;
            self.hydrate_archive(&source.header.selected_archive, selected.as_ref(), b)
                .await?;
            crate::history::reference_settings::reserve_catalog_copy(
                tables.catalog.as_ref(),
                1,
                b,
            )?;
            let mut original_state = ProjectResourceState {
                catalog: tables.catalog.as_ref().clone(),
                folders: tables.folders.paths.iter().cloned().collect(),
                tombstones,
                entrypoints: tables
                    .settings
                    .main
                    .map(|asset| ("main".to_owned(), asset))
                    .into_iter()
                    .collect(),
                working_copies: Default::default(),
            };
            let original_copy = crate::ProjectWorkingCopy {
                domain: codec.domain.clone(),
                revision: *before_revision,
                bytes: old.body.clone(),
                dirty: saved_image_at_creation.is_none_or(|id| id != *before),
            };
            original_state
                .working_copies
                .insert(*owner, original_copy.clone());
            for (capability, target) in [
                ("project.view", None),
                ("asset.view", Some(*owner)),
                ("project.domain.edit", Some(*owner)),
            ] {
                crate::external_plan::authorize(
                    &original_state,
                    &original.command.principal,
                    capability,
                    target,
                )?;
            }
            let root = original_copy
                .bytes
                .working_state()
                .ok_or_else(|| invalid("Full original owning root unavailable"))?;
            let request_bytes = codec::encode(&original, DATA_BYTES, b)?.len() as u64;
            let upper = crate::history::reference_domain_full::upper_plan(
                adapter.as_ref(),
                *owner,
                root.as_ref(),
                *before_revision,
                action,
                request_bytes,
            )?
            .ok_or_else(|| invalid("Full cause upper missing"))?;
            let typed_upper = if adapter.supports_incremental_action(action) {
                if root.requires_transition_budget() {
                    b.work(request_bytes)?;
                }
                adapter.typed_action_upper_bound(
                    *owner,
                    root.as_ref(),
                    *before_revision,
                    action,
                    request_bytes,
                )?
            } else {
                None
            };
            let upper =
                crate::history::reference_domain_full::with_typed_admission(upper, typed_upper);
            let allowance = crate::history::reference_domain_full::combined_upper(upper)?;
            let pair_bytes = forward_diff
                .length
                .checked_add(reverse_diff.length)
                .filter(|n| *n <= profile.max_paired_diff_bytes && *n <= upper.paired_diff_bytes)
                .ok_or_else(|| budget("Full stored complete paired Diff bound"))?;
            // 同一 profile 准入在两次实际读取之前；认证仍是原 read_raw/hash 算法。
            codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
            codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
            crate::domain_preparation::escrow(b, allowance, |b| {
                // warm owned/preview 的通用准入也属于同一个冻结 cause。
                // 先锁定 max(Atyped,Afull)+F，再执行相同 generic/Full 验证。
                adapter.validate_persistent_action(
                    *owner,
                    root.as_ref(),
                    *before_revision,
                    action,
                )?;
                adapter.validate_full_action(*owner, root.as_ref(), *before_revision, action)?;
                if adapter.supports_incremental_action(action) {
                    let context = crate::ProjectDomainPrepareContext::new(
                        self.project,
                        *owner,
                        original.command.command_id,
                        original.expected,
                    );
                    require(
                        root.prepare_action_with_context(
                            *owner,
                            *before_revision,
                            action,
                            Some(&context),
                        )?
                        .is_none(),
                        "Full cause cannot replace available typed producer",
                    )?;
                }
                crate::history::reference_dependencies::validate_known(
                    &self.state.catalog,
                    root.referenced_assets(),
                    b,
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
                    "Full original deterministic image/change",
                )?;
                let expected_allocation =
                    adapter.requires_local_identity_allocation(action).then(|| {
                        super::derive_domain_allocation(
                            self.project,
                            &original.command,
                            binding,
                            *owner,
                            *before,
                        )
                    });
                require(
                    *allocation == expected_allocation,
                    "Full original deterministic allocation",
                )?;
                let kind = &original_state
                    .catalog
                    .assets
                    .get(owner)
                    .ok_or_else(|| invalid("Full original active owner missing"))?
                    .kind;
                let mut context = crate::ProjectDomainActionContext::new(
                    self.project,
                    *owner,
                    kind,
                    original.command.expected_revision,
                )?;
                if let Some(nonce) = allocation {
                    context = context.with_allocated_identity(*nonce);
                }
                original_copy
                    .bytes
                    .materialize(profile.max_body_bytes as usize)?;
                let mut change = crate::transaction::prepare_reference_full_change_set(
                    &original_state,
                    *owner,
                    action,
                    &entry.label,
                    adapter.as_ref(),
                    &original.command.principal,
                    &Default::default(),
                    &context,
                    entry.logical_id,
                    upper,
                    Some(&new.body),
                )?;
                require(
                    !change.is_verified_domain_noop(),
                    "Full no-op cannot mint history",
                )?;
                let [
                    crate::ProjectResourceOperation::SetWorkingCopy {
                        after: Some(candidate),
                        ..
                    },
                ] = change.operations()
                else {
                    return Err(invalid("Full reconstructed owning operation"));
                };
                let expected = candidate
                    .bytes
                    .materialize(profile.max_body_bytes as usize)?;
                let actual = new.body.materialize(profile.max_body_bytes as usize)?;
                require(
                    expected == actual && db::BlobId::for_bytes(expected) == after_body.digest,
                    "Full original reducer exact canonical after bytes",
                )?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )?;
                crate::history::reference_domain_full::settle_cold_replay(
                    b,
                    &original_copy.bytes,
                    &new.body,
                    request_bytes,
                    pair_bytes,
                    &mut change,
                    |optional| {
                        diff_loan::candidate(
                            self.diff_source,
                            self.project,
                            reference,
                            entry,
                            effect,
                            optional,
                        )
                    },
                )?;
                Ok(change)
            })?
        })
    }
}
