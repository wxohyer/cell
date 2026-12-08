//! 历史条目校验模块：逐条重放并验证 Domain、DomainFull、Folders、AssetPaths 与 Settings 语义变更。

use super::*;

impl<S: AsyncStorage> Images<'_, S> {
    pub(super) async fn entry(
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
                        save_witness::verify_resource_source_with_catalogs(
                            self.storage,
                            &pending,
                            self.project,
                            source,
                            self.catalogs.as_mut(),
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
                    // Cold完整来源校验已用当前确切投影验证Selected Archive。
                    let selected = match tables.selected_layer {
                        Some(selected) => selected,
                        None => crate::history::reference_resources::project_resource_metadata(
                            tables.catalog.as_ref(),
                            tables.selected_catalog.as_ref(),
                            b,
                        )?,
                    };
                    boxed_cold_state_future(b, |b| {
                        self.hydrate_archive(&source.header.selected_archive, selected.as_ref(), b)
                    })?
                    .await?;
                }
                let body = old
                    .body
                    .working_state()
                    .ok_or_else(|| invalid("entry before reducer"))?;
                let supports_verified = adapter.supports_verified_forward_cause_for(action);
                // This flag is derived only after the complete SavedAbsent
                // original source and both archives have been checked above.
                let frozen_forward_cause = supports_verified
                    && saved_image_at_creation.is_none()
                    && original_source.is_some();
                if frozen_forward_cause
                    && delta.length <= limits.max_delta_bytes
                    && forward_diff
                        .length
                        .checked_add(reverse_diff.length)
                        .is_some_and(|bytes| bytes <= limits.max_paired_diff_bytes)
                    && let Some(reuse) = &self.entry_reuse
                    && let Some(prior) = reuse.frozen_absent_result(
                        reference,
                        &entry,
                        &effect,
                        &old,
                        &original.command.principal,
                        b,
                    )?
                    && let Some(proof) = reuse.frozen_absent_delta_proof(
                        &prior,
                        &adapter,
                        &old,
                        &new,
                        *owner,
                        *before_revision,
                        *after_revision,
                        codec,
                        delta,
                        b,
                    )?
                    && proof.supports_cause_for(action, b)?
                {
                    let action_bytes = codec::encode(&original, DATA_BYTES, b)?.len() as u64;
                    if crate::history::reference_domain_full::validate_frozen_typed_cause(
                        adapter.as_ref(),
                        *owner,
                        body.as_ref(),
                        *before_revision,
                        action,
                        action_bytes,
                        b,
                    )? {
                        authorize_entry(
                            self.state,
                            &original.command.principal,
                            prior.change(),
                            false,
                        )?;
                        // The earlier validated Entry already bound these full
                        // refs to its canonical payload and complete paired
                        // Diff. This state must still freshly authenticate all
                        // three original physical objects before taking it.
                        for (object, role) in [
                            (delta, Role::Delta),
                            (forward_diff, Role::Diff),
                            (reverse_diff, Role::Diff),
                        ] {
                            codec::read_raw(self.storage, object, self.project, role, b).await?;
                        }
                        proof.require_cause_rules(b)?;
                        require(
                            prior.exact_selectors(delta, proof, b)?,
                            "frozen delta selectivity changed during cause validation",
                        )?;
                        let (change, retained) = prior.retain(b)?;
                        self.entry_reuse
                            .as_mut()
                            .ok_or_else(|| invalid("frozen result resolver missing"))?
                            .note_frozen_delta(*owner, &adapter, b)?;
                        // Retain N's original final-cause audit obligation.
                        // This private Frozen lane never creates a Ready
                        // carry entry or inherits material coverage from M.
                        self.causes.insert_new(reference.digest, retained, b)?;
                        return Ok(change);
                    }
                }
                let value: serde_json::Value =
                    codec::read(self.storage, delta, self.project, Role::Delta, b).await?;
                let transition_proof = self.entry_transition_proof(
                    &adapter,
                    &old,
                    &new,
                    *owner,
                    *before_revision,
                    *after_revision,
                    codec,
                    delta,
                    &value,
                    frozen_forward_cause,
                    b,
                )?;
                let exact_forward_proof = match &transition_proof {
                    Some(
                        EntryDeltaProof::Local(proof)
                        | EntryDeltaProof::Frozen(proof)
                        | EntryDeltaProof::Checkpoint(proof),
                    ) if supports_verified => Some(*proof),
                    _ => None,
                };
                let bounded_transition =
                    transition_proof.is_none() && body.requires_transition_budget_for(&value);
                if transition_proof.is_none() && !bounded_transition {
                    // Preserve the original validator order for legacy roots.
                    adapter.validate_persisted_delta(*owner, &codec.working_schema, &value)?;
                }
                let action_bytes = if adapter.supports_full_action(action)
                    || adapter.supports_incremental_action(action)
                {
                    codec::encode(&original, DATA_BYTES, b)?.len() as u64
                } else {
                    0
                };
                let context = crate::ProjectDomainPrepareContext::new(
                    self.project,
                    *owner,
                    original.command.command_id,
                    original.expected,
                );
                let assemble = |value, prepared| {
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
                    crate::ProjectChangeSet::from_domain_delta(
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
                    )
                };
                use crate::history::reference_domain_full as cause;
                let verified_forward_proof = match exact_forward_proof {
                    Some(proof) if proof.supports_cause_for(action, b)? => Some(proof),
                    _ => None,
                };
                let change = if let Some(proof) = verified_forward_proof {
                    // codec::read already compared the decoded value's
                    // canonical encoding to the fresh physical bytes in full.
                    // The proof binds that complete reference, and the domain
                    // must now prove bit-exact cause equivalence to its value.
                    let pair = cause::replay_verified_forward_cause(
                        adapter.as_ref(),
                        &crate::ProjectDomainVerifiedForwardCause {
                            request: action,
                            context,
                            before_revision: *before_revision,
                            after_revision: *after_revision,
                            source: body.as_ref(),
                            result: new
                                .body
                                .working_state()
                                .ok_or_else(|| invalid("verified forward cause successor missing"))?
                                .as_ref(),
                            delta: &value,
                            request_bytes: action_bytes,
                            delta_bytes: delta.length,
                        },
                        b,
                    )?;
                    proof.require_cause_rules(b)?;
                    cause::build_verified_forward_change(
                        codec,
                        &entry.label,
                        body.as_ref(),
                        b,
                        || {
                            assemble(
                                value,
                                crate::ProjectDomainDeltaResult {
                                    // Only the independently authenticated Delta above
                                    // goes into the Core operation.
                                    delta: serde_json::Value::Null,
                                    diff: pair.forward,
                                    reverse_diff: pair.reverse,
                                },
                            )
                        },
                    )?
                } else {
                    cause::replay_typed_cause(
                        adapter.as_ref(),
                        *owner,
                        body.as_ref(),
                        *before_revision,
                        action,
                        action_bytes,
                        b,
                        |b, bounded| {
                            let prepared = body
                                .prepare_action_with_context(
                                    *owner,
                                    *before_revision,
                                    action,
                                    Some(&context),
                                )?
                                .ok_or_else(|| invalid("entry original action unsupported"))?;
                            let temporary =
                                cause::temporary_delta_allocation(&prepared.delta, bounded)?;
                            codec::expected_reference(
                                self.project,
                                Role::Delta,
                                &prepared.delta,
                                delta,
                                b,
                            )
                            .map_err(|error| {
                                exact_context(error, "cold load.rs original L743: ")
                            })?;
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
                            Ok((assemble(value, prepared), temporary))
                        },
                    )?
                };
                // 原codec读入的delta已移入operation；不克隆第二份，也不在A结算
                // 中重复认其或已缓存old/new root为新留存。同一resolver的证明与
                // 已鲜读精确端点的冻结Save证明各自准入；其余transition独立执行。
                let [crate::ProjectResourceOperation::ApplyDomainDelta { delta: value, .. }] =
                    change.operations()
                else {
                    return Err(invalid("typed cause operation shape"));
                };
                let next = if transition_proof.is_some() {
                    // The original cause above is checked independently against
                    // the freshly read delta. Recheck the private transition
                    // proof, including its exact provenance for verified causes.
                    let current = self.entry_transition_proof(
                        &adapter,
                        &old,
                        &new,
                        *owner,
                        *before_revision,
                        *after_revision,
                        codec,
                        delta,
                        value,
                        frozen_forward_cause,
                        b,
                    )?;
                    require(
                        match verified_forward_proof {
                            Some(original) => {
                                matches!(
                                    current,
                                    Some(
                                        EntryDeltaProof::Local(proof)
                                        | EntryDeltaProof::Frozen(proof)
                                        | EntryDeltaProof::Checkpoint(proof),
                                    ) if std::ptr::eq(original, proof)
                                )
                            }
                            None => current.is_some(),
                        },
                        "same-resolver delta transition proof changed during cause validation",
                    )?;
                    new.body
                        .working_state()
                        .ok_or_else(|| invalid("verified delta successor root missing"))?
                        .clone()
                } else if bounded_transition {
                    crate::domain_preparation::transition_budget::transition_with_budget_and_validation(
                        body.as_ref(),
                        value,
                        false,
                        delta.length,
                        b,
                        || adapter.validate_persisted_delta(*owner, &codec.working_schema, value),
                    )?
                } else {
                    body.transition(value, false)?
                };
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
                let borrowed_proof = match transition_proof {
                    Some(EntryDeltaProof::Frozen(proof)) => Some(proof),
                    Some(EntryDeltaProof::Checkpoint(proof))
                        if verified_forward_proof.is_some() =>
                    {
                        Some(proof)
                    }
                    _ => None,
                };
                if let Some(proof) = borrowed_proof {
                    proof.require_cause_rules(b)?;
                    self.entry_reuse
                        .as_mut()
                        .ok_or_else(|| invalid("frozen delta resolver missing"))?
                        .note_frozen_delta(*owner, &adapter, b)?;
                }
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

