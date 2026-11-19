//! 原冻结N、真实连续tail和当前M的独立保存证明；不借wire声明获得来源信用。
use super::*;
use crate::reference_format::closure::{RequiredCollector, VerifiedCoverage, VerifiedRefs};
fn record_ledger(ledger: &ObjectBatch, observed: &mut VerifiedRefs, b: &mut Budget) -> Result<()> {
    for (_, fact) in &ledger.ledger_facts {
        if let Some(reference) = &fact.reference {
            observed.record_verified(reference, b)?;
        }
    }
    Ok(())
}
fn admit_tail_declaration(
    current: &QuotaSet,
    project: db::ProjectId,
    declared: &VerifiedDeclared,
    frame: &ObjectRef,
    b: &mut Budget,
) -> Result<QuotaSet> {
    let mut next = current.clone();
    for chunk in declared.refs().chunks(1024) {
        next = admit_wal_refs(&next, project, chunk.iter().cloned(), b)?;
    }
    admit_wal_refs(&next, project, std::iter::once(frame.clone()), b)
}
async fn verify_body<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    after: &ValidatedState,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    source: &crate::ProjectWorkingCopy,
    target: &SavedOwner,
    observed: &mut VerifiedRefs,
    b: &mut Budget,
) -> Result<()> {
    let entry_reuse = entry_reuse::EntryReuse::for_saved_images(
        after,
        &after.state,
        publication,
        generation,
        domains,
        &after.images,
        b,
    )?;
    let mut images = Images {
        storage,
        project,
        state: &after.state,
        domains,
        index: Some(&after.images),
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
    let resolved = images.saved_content(target, b).await?;
    record_ledger(&images.ledger, observed, b)?;
    let adapter = runtime::adapter(&after.state, target.owner, domains)?;
    let canonical = crate::history::reference_resource_save::canonical_typed_body(
        adapter.as_ref(),
        target.owner,
        &source.bytes,
        b,
    )?;
    let maximum = adapter
        .persistence_descriptor()
        .ok_or_else(|| invalid("Save canonical codec missing"))?
        .max_body_bytes;
    let actual = resolved.body.materialize(maximum as usize)?;
    require(
        canonical.as_slice() == actual
            && canonical.len() as u64 == resolved.reference.length
            && BlobId::for_bytes(&canonical) == resolved.reference.digest,
        "Save canonical body exactly frozen N",
    )?;
    if let Some(reuse) = &images.entry_reuse {
        reuse.finish_reuse_validation(&after.state, domains, b)?;
    }
    Ok(())
}

pub(super) async fn verify<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    frame_ref: &ObjectRef,
    frame: &WalFrame,
    after: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    mut ready: Option<&mut ready_audit::ReadyAudit>,
    frozen_only: Option<&ready_audit::ReadyAudit>,
    b: &mut Budget,
) -> Result<VerifiedCoverage> {
    frame_ref.check(project, Role::WalFrame)?;
    let proof = frame
        .save
        .as_ref()
        .ok_or_else(|| invalid("Save completion missing"))?;
    require(
        matches!(frame.kind, WalKind::Save)
            && after.root.expired_result_snapshots_through == frame.sequence
            && proof.tail.len() <= 256
            && proof.selected.len() <= MAX_OWNER_SET_DIFFERENCES
            && proof.selected.windows(2).all(|w| w[0].owner < w[1].owner)
            && proof.records.len() <= MAX_ACTIVE_AUTHORS
            && frame.source == proof.through_state
            && frame.from == frame.to
            && frame.from == after.root.cursor
            && frame.epoch == frame.from.session
            && proof.frozen_cursor.session == frame.epoch
            && proof.frozen_cursor.seq <= frame.from.seq
            && proof
                .frozen_sequence
                .checked_add(proof.tail.len() as u64)
                .and_then(|n| n.checked_add(1))
                == Some(frame.sequence),
        "Save finite original source/range",
    )?;
    let mut observed = VerifiedRefs::new(project);
    let published: PublishedCommit = codec::read(
        storage,
        &proof.published_commit,
        project,
        Role::PublishedCommit,
        b,
    )
    .await?;
    observed.record_verified(&proof.published_commit, b)?;
    let parent = published
        .parent
        .as_ref()
        .ok_or_else(|| invalid("Save actual predecessor missing"))?;
    let previous: PublishedCommit =
        codec::read(storage, parent, project, Role::PublishedCommit, b).await?;
    observed.record_verified(parent, b)?;
    require(
        previous.publication_generation.checked_add(1) == Some(published.publication_generation),
        "Save actual publication generation",
    )?;
    let original: RequestData =
        codec::read(storage, &proof.original, project, Role::Request, b).await?;
    observed.record_verified(&proof.original, b)?;
    let RequestData::Save {
        value: request,
        expected,
        history: policy,
    } = original
    else {
        return Err(invalid("Save original request kind"));
    };
    require(
        request.command_id == frame.command_id
            && expected == proof.frozen_cursor
            && policy == proof.history
            && !request.dry_run
            && request.merge_key.is_none()
            && request.principal == published.principal
            && request.expected_revision.value() <= previous.publication_generation,
        "Save original input/producer",
    )?;
    let binding = save_binding(&request, expected, policy, b)?;
    require(binding == frame.binding, "Save original binding")?;
    let frozen_rules = match proof.history {
        SavePolicy::Preserve => ready.as_deref().or(frozen_only),
        SavePolicy::Checkpoint => frozen_only,
    };
    if let Some(audit) = frozen_rules {
        audit.check(storage, project, b)?;
    }
    let frozen_source = entry_reuse::FrozenSaveSource::new(
        after,
        frame,
        &published,
        parent,
        previous.publication_generation,
        frozen_rules,
        b,
    )?;
    let frozen = state_for_save_diff_loan(
        storage,
        project,
        &proof.frozen_state,
        parent,
        previous.publication_generation,
        domains,
        limits,
        after,
        frozen_source.as_ref(),
        b,
    )
    .await
    .map_err(|error| exact_context(error, "cold Save frozen state validation: "))?;
    validate_stack_endpoints(storage, project, &frozen, b).await?;
    require(
        frozen.root.cursor == expected,
        "Save actual frozen cursor N",
    )?;
    let mut coverage = VerifiedCoverage::baseline(
        project,
        proof.frozen_state.clone(),
        frame.epoch,
        proof.frozen_sequence,
        &frozen.required,
        b,
    )?;
    let mut declared_cache = ByteVerifiedCache::default();
    let mut tail_union = QuotaSet::default();
    let previous_catalog: db::ResourceCatalog =
        codec::read(storage, &previous.catalog, project, Role::Catalog, b).await?;
    observed.record_verified(&previous.catalog, b)?;
    let previous_settings: db::ProjectSettings =
        codec::read(storage, &previous.settings, project, Role::Settings, b).await?;
    observed.record_verified(&previous.settings, b)?;
    let previous_index = Index::load(storage, &previous.owners, project, b).await?;
    require(
        previous_index.len() == previous_catalog.assets.len() as u64
            && previous_index.len() <= MAX_ACTIVE_AUTHORS as u64,
        "Save physical complete small inventory",
    )?;
    let mut physical_before = BTreeMap::new();
    for (key, r) in previous_index.entries(b)? {
        let slot: SavedOwner = codec::read(storage, r, project, Role::SavedOwner, b).await?;
        require(
            key == slot.owner.to_string() && previous_catalog.assets.contains_key(&slot.owner),
            "Save physical slot identity",
        )?;
        observed.record_verified(r, b)?;
        physical_before.insert(slot.owner, slot);
    }
    let all = matches!(request.command, crate::ProjectCommand::SaveAll);
    let settings_scope = all || matches!(request.command, crate::ProjectCommand::SaveSettings);
    let settings_only = matches!(request.command, crate::ProjectCommand::SaveSettings);
    let scope = match request.command {
        crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings => None,
        crate::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(asset),
        _ => return Err(invalid("Save scope unsupported")),
    };
    if let Some(owner) = scope {
        require(
            frozen.owners.contains_key(&owner)
                && frozen
                    .selected_resource_catalog_value
                    .assets
                    .contains_key(&owner)
                && previous_catalog.assets.contains_key(&owner),
            "requires_SaveAll: frozen isolated target missing selected/physical inventory",
        )?;
    }
    if settings_scope {
        require(
            frozen
                .settings
                .main
                .is_none_or(|id| all || previous_catalog.assets.contains_key(&id)),
            "requires_SaveAll: frozen partial main absent physical inventory",
        )?;
    }
    crate::external_plan::authorize(&frozen.state, &request.principal, "project.view", None)?;
    let targeted: Vec<_> = frozen
        .owners
        .keys()
        .filter(|id| !settings_only && scope.is_none_or(|owner| owner == **id))
        .copied()
        .collect();
    require(
        frozen_save_binding(binding, &proof.frozen_state, &targeted, b)? == proof.frozen_binding,
        "Save exact frozen body target binding",
    )?;
    let namespace = cell_id::NamespacedIdGenerator::new(project.into_raw());
    let mut chosen = frozen.selections.clone();
    if all {
        chosen.retain(|id, _| frozen.owners.contains_key(id));
    }
    let mut new_records = Vec::new();
    let mut acted_owners = Vec::new();
    for owner in &targeted {
        for capability in ["asset.view", "project.domain.commit"] {
            crate::external_plan::authorize(
                &frozen.state,
                &request.principal,
                capability,
                Some(*owner),
            )?;
        }
        let author = &frozen.owners[owner];
        let logical = frozen.selections.get(owner);
        let target = if let Some(reuse) =
            crate::history::reference_resource_save::reusable_candidate(
                author,
                logical,
                physical_before.get(owner),
            ) {
            let old = frozen
                .state
                .catalog
                .revisions
                .get(&reuse.revision)
                .ok_or_else(|| invalid("Save reusable immutable source revision missing"))?;
            require(
                after.state.catalog.revisions.get(&reuse.revision) == Some(old),
                "Save reusable immutable record changed",
            )?;
            reuse
        } else {
            let revision = namespace.derive::<db::AssetRevisionId>(format!(
                "reference-saved-revision/1/{}/{}/{}/{}",
                request.command_id, proof.frozen_binding, owner, author.image
            ));
            let record = proof
                .records
                .iter()
                .find(|r| r.asset_id == *owner)
                .ok_or_else(|| invalid("Save required new record absent"))?;
            let message = match &request.command {
                crate::ProjectCommand::CommitWorkingCopy { message, .. } => message.as_str(),
                _ => request.label.as_str(),
            };
            require(
                record.id == revision
                    && record.parent == logical.map(|s| s.revision)
                    && record.author == request.principal.principal()
                    && record.created_at == proof.at
                    && record.message == message
                    && !frozen.catalog_value.revisions.contains_key(&record.id)
                    && crate::history::reference_dependencies::auxiliary(&record.blobs, b)?
                        == author.auxiliary
                    && after.state.catalog.revisions.get(&record.id) == Some(record),
                "Save exact new immutable revision",
            )?;
            new_records.push(record.clone());
            SavedOwner {
                owner: *owner,
                image: author.image,
                author_revision: author.revision,
                revision,
                updated_at: proof.at,
            }
        };
        let acted =
            !crate::history::reference_resource_save::same_optional_saved(logical, Some(&target))
                || !crate::history::reference_resource_save::same_optional_saved(
                    physical_before.get(owner),
                    Some(&target),
                );
        if acted {
            acted_owners.push(*owner);
            let row = proof
                .body_targets
                .iter()
                .find(|p| p.target.owner == *owner)
                .ok_or_else(|| invalid("Save acted body proof missing"))?;
            let original_ref = frozen
                .images
                .get(&author.image.to_string(), b)?
                .ok_or_else(|| invalid("Save original target image absent"))?;
            let entry_reuse = entry_reuse::EntryReuse::for_saved_images(
                after,
                &after.state,
                &proof.published_commit,
                published.publication_generation,
                domains,
                &after.images,
                b,
            )
            .map_err(|error| exact_context(error, "cold Save acted body proof: "))?;
            let mut resolver = Images {
                storage,
                project,
                state: &after.state,
                domains,
                index: Some(&after.images),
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
            resolver
                .verify_saved_body_proof(row, original_ref, author, &target, b)
                .await
                .map_err(|error| exact_context(error, "cold Save acted body proof: "))?;
            if let Some(reuse) = &resolver.entry_reuse {
                reuse
                    .finish_reuse_validation(&after.state, domains, b)
                    .map_err(|error| exact_context(error, "cold Save acted body proof: "))?;
            }
            record_ledger(&resolver.ledger, &mut observed, b)
                .map_err(|error| exact_context(error, "cold Save acted body proof: "))?;
            verify_body(
                storage,
                project,
                after,
                &proof.published_commit,
                published.publication_generation,
                domains,
                &frozen.state.working_copies[owner],
                &target,
                &mut observed,
                b,
            )
            .await
            .map_err(|error| exact_context(error, "cold Save frozen body comparison: "))?;
        }
        chosen.insert(*owner, target);
    }
    require(
        proof.body_targets.len() <= MAX_ACTIVE_AUTHORS
            && proof
                .body_targets
                .iter()
                .map(|p| p.target.owner)
                .collect::<Vec<_>>()
                == acted_owners,
        "Save exact acted body target set",
    )?;
    require(
        new_records == proof.records,
        "Save exact new-record inventory/order",
    )?;
    let keys: BTreeSet<_> = frozen
        .selections
        .keys()
        .chain(chosen.keys())
        .copied()
        .collect();
    let edges: Vec<_> = keys
        .into_iter()
        .filter_map(|owner| {
            let before = frozen.selections.get(&owner);
            let after = chosen.get(&owner);
            (!crate::history::reference_resource_save::same_optional_saved(before, after)).then(
                || SelectionChange {
                    owner,
                    before: before.cloned(),
                    after: after.cloned(),
                },
            )
        })
        .collect();
    require(
        codec::encode(&edges, CONTROL_BYTES, b)?
            == codec::encode(&proof.selected, CONTROL_BYTES, b)?,
        "Save exact sparse logical difference",
    )?;
    let resource_dirty = crate::history::reference_resources::resource_projection_token(
        frozen.catalog_value.as_ref(),
        b,
    )? != crate::history::reference_resources::resource_projection_token(
        frozen.selected_resource_catalog_value.as_ref(),
        b,
    )?;
    let metadata_dirty = resource_dirty
        || frozen.folders != frozen.selected_folders
        || frozen.root.archive != frozen.root.selected_archive;
    let settings_dirty = selected_settings(&frozen.root) != &frozen.root.settings;
    let saved_through = if crate::history::reference_resource_save::covers_frozen_author(
        &request.command,
        &frozen.owners,
        &frozen.selections,
        metadata_dirty,
        settings_dirty,
    ) {
        expected
    } else {
        frozen.root.saved_through
    };
    require(
        proof.resource_catalog.is_some() == (all && resource_dirty)
            && proof.folders.is_some() == (all && frozen.folders != frozen.selected_folders)
            && proof.archive.is_some()
                == (all && frozen.root.archive != frozen.root.selected_archive)
            && proof.settings.is_some() == (settings_scope && settings_dirty),
        "Save exact metadata selection scope",
    )?;
    if let Some(edge) = &proof.resource_catalog {
        require(
            edge.before == frozen.root.selected_resource_catalog
                && edge.after == frozen.root.catalog,
            "Save resource selection endpoints",
        )?;
    }
    if let Some(edge) = &proof.folders {
        require(
            edge.before == frozen.selected_folders && edge.after == frozen.folders,
            "Save Folders selection endpoints",
        )?;
    }
    if let Some(edge) = &proof.archive {
        require(
            edge.before == frozen.root.selected_archive && edge.after == frozen.root.archive,
            "Save Archive selection endpoints",
        )?;
    }
    if let Some(edge) = &proof.settings {
        require(
            edge.before == *selected_settings(&frozen.root) && edge.after == frozen.root.settings,
            "Save Settings selection endpoints",
        )?;
    }
    if all && (resource_dirty || proof.folders.is_some() || proof.archive.is_some()) {
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.domain.commit",
            None,
        )?;
    }
    if settings_scope && (settings_dirty || settings_only) {
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.settings.edit",
            None,
        )?;
        if let Some(id) = frozen.settings.main {
            crate::external_plan::authorize(
                &frozen.state,
                &request.principal,
                "asset.view",
                Some(id),
            )?;
        }
    }
    if all {
        for owner in frozen
            .selections
            .keys()
            .filter(|id| !frozen.owners.contains_key(id))
        {
            for capability in ["asset.view", "project.domain.commit"] {
                crate::external_plan::authorize(
                    &frozen.state,
                    &request.principal,
                    capability,
                    Some(*owner),
                )?;
            }
        }
    }
    if all
        && (!crate::history::reference_resource_save::same_resource_business(
            frozen.catalog_value.as_ref(),
            &previous_catalog,
        ) || frozen.root.folders != previous.folders
            || frozen.root.archive != previous.archive)
    {
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.domain.commit",
            None,
        )?;
    }
    if settings_scope && frozen.root.settings != previous.settings {
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.settings.edit",
            None,
        )?;
        if let Some(id) = frozen.settings.main {
            crate::external_plan::authorize(
                &frozen.state,
                &request.principal,
                "asset.view",
                Some(id),
            )?;
        }
    }
    for id in crate::history::reference_resource_save::physical_changed_owners(
        &request.command,
        &frozen.owners,
        &frozen.selections,
        &physical_before,
    ) {
        for capability in ["asset.view", "project.domain.commit"] {
            crate::external_plan::authorize(
                &frozen.state,
                &request.principal,
                capability,
                Some(id),
            )?;
        }
    }
    let logical_changed = !edges.is_empty()
        || proof.resource_catalog.is_some()
        || proof.folders.is_some()
        || proof.archive.is_some()
        || proof.settings.is_some();
    let mut physical_target = physical_before.clone();
    if all {
        physical_target.retain(|id, _| frozen.owners.contains_key(id));
    }
    for owner in &targeted {
        physical_target.insert(*owner, chosen[owner].clone());
    }
    let desired_business = if all {
        frozen.catalog_value.clone()
    } else {
        Arc::new(previous_catalog.clone())
    };
    let physical_changed = !crate::history::reference_resource_save::same_resource_business(
        desired_business.as_ref(),
        &previous_catalog,
    ) || (all
        && (frozen.root.folders != previous.folders || frozen.root.archive != previous.archive))
        || (settings_scope && frozen.settings != previous_settings)
        || physical_target.len() != physical_before.len()
        || physical_target.iter().any(|(id, s)| {
            physical_before
                .get(id)
                .is_none_or(|old| !same_saved(old, s))
        });
    require(
        logical_changed || physical_changed,
        "Save no-op cannot invent physical publication",
    )?;
    for (edge, at) in [
        (proof.settings.is_some(), proof.settings_at),
        (proof.folders.is_some(), proof.folders_at),
        (proof.resource_catalog.is_some(), proof.resource_catalog_at),
        (proof.archive.is_some(), proof.archive_at),
    ] {
        require(
            edge == at.is_some() && at.is_none_or(|at| at == proof.at),
            "Save frozen timestamp proof",
        )?;
    }
    crate::history::reference_settings::reserve_catalog_copy(&frozen.state.catalog, 2, b)?;
    let frozen_catalog = frozen.state.catalog.clone();
    let frozen_settings_ref = frozen.root.settings.clone();
    let frozen_settings = frozen.settings.clone();
    let frozen_folders = frozen.root.folders.clone();
    let frozen_archive = frozen.root.archive.clone();
    let mut paths = AssetPathsReplay::new(
        crate::history::reference_resources::resource_projection_token(
            frozen.catalog_value.as_ref(),
            b,
        )?,
        frozen.root.selected_resource_catalog.clone(),
        frozen.root.archive.clone(),
        frozen.root.selected_archive.clone(),
    );
    paths.register(&frozen.root.catalog, frozen.catalog_value.as_ref(), b)?;
    paths.register(
        &frozen.root.selected_resource_catalog,
        frozen.selected_resource_catalog_value.as_ref(),
        b,
    )?;
    let mut author_settings = frozen.root.settings.clone();
    let mut selected_settings_ref = selected_settings(&frozen.root).clone();
    let mut author_folders = frozen.folders.clone();
    let mut selected_folders = frozen.selected_folders.clone();
    let mut history = frozen.history.clone();
    let mut owners = frozen.owners.clone();
    let mut selections = frozen.selections.clone();
    let checkpoint = match (policy, &proof.checkpoint_entry) {
        (SavePolicy::Checkpoint, Some(reference)) if logical_changed => {
            let mut images = Images {
                storage,
                project,
                state: &after.state,
                domains,
                index: Some(&after.images),
                warm_images: None,
                catalogs: Some(cold_catalog::ColdCatalogs::default()),
                resolved: BTreeMap::new(),
                exact: BTreeMap::new(),
                saved: BTreeMap::new(),
                ledger: ObjectBatch::default(),
                retained_images: BTreeMap::new(),
                retained_canonical_bytes: 0,
                causes: Default::default(),
                entry_reuse: None,
                pin_capture: None,
                descriptor_roots: Default::default(),
                transition_scope: None,
                diff_source: None,
            };
            // 原Entry验证是父future最大variant；同预算先收容器费，再构造child。
            let entry = boxed_cold_state_future(b, |b| images.entry(reference, b))?.await?;
            record_ledger(&images.ledger, &mut observed, b)?;
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("Save checkpoint reference"))?
                .effect;
            let Effect::SavedSelection {
                owners: actual,
                settings,
                folders,
                resource_catalog,
                archive,
                witness,
                ..
            } = effect
            else {
                return Err(invalid("Save checkpoint kind"));
            };
            require(
                witness.source == proof.frozen_state
                    && codec::encode(&witness.body_targets, CONTROL_BYTES, b)?
                        == codec::encode(&proof.body_targets, CONTROL_BYTES, b)?
                    && codec::encode(actual, CONTROL_BYTES, b)?
                        == codec::encode(&proof.selected, CONTROL_BYTES, b)?
                    && settings == &proof.settings
                    && folders == &proof.folders
                    && resource_catalog == &proof.resource_catalog
                    && archive == &proof.archive,
                "Save checkpoint exact original selection",
            )?;
            paths
                .read_effect(storage, &ObjectBatch::default(), project, effect, b)
                .await?;
            interpret_save_effect(
                effect,
                false,
                &mut owners,
                &mut selections,
                &mut author_settings,
                &mut selected_settings_ref,
                &mut author_folders,
                &mut selected_folders,
                &mut paths,
            )?;
            let plan = history
                .prepare_record::<ProjectResourceState>(entry.clone())
                .map_err(io)?;
            history.commit_prepared::<ProjectResourceState>(plan);
            Some(entry)
        }
        (SavePolicy::Preserve, None) | (SavePolicy::Checkpoint, None)
            if policy == SavePolicy::Preserve || !logical_changed =>
        {
            selections = chosen.clone();
            if let Some(edge) = &proof.settings {
                selected_settings_ref = edge.after.clone();
            }
            if let Some(edge) = &proof.folders {
                selected_folders = edge.after.clone();
            }
            if let Some(edge) = &proof.resource_catalog {
                paths.selected = edge.after.clone();
            }
            if let Some(edge) = &proof.archive {
                paths.selected_archive = edge.after.clone();
            }
            None
        }
        _ => return Err(invalid("Save policy/checkpoint presence")),
    };
    if let Some(audit) = ready.as_deref_mut() {
        entry_reuse::record_ready_source_causes(audit, &frozen, domains, b)?;
    }
    let mut current = frozen;
    let mut current_ref = proof.frozen_state.clone();
    let mut sequence = proof.frozen_sequence;
    let mut previous_digest = proof.frozen_previous;
    for reference in &proof.tail {
        let accepted: WalFrame =
            codec::read(storage, reference, project, Role::WalFrame, b).await?;
        require(
            !matches!(accepted.kind, WalKind::Save)
                && accepted.save.is_none()
                && accepted.new_objects.len() <= 512
                && accepted.source == current_ref
                && accepted.previous == previous_digest
                && sequence.checked_add(1) == Some(accepted.sequence),
            "Save original contiguous tail",
        )?;
        let next = state(
            storage,
            project,
            &accepted.state,
            parent,
            previous.publication_generation,
            domains,
            limits,
            b,
        )
        .await?;
        validate_stack_endpoints(storage, project, &next, b).await?;
        require(
            super::verify_frame(
                storage, project, reference, &accepted, &current, &next, domains, false, b,
            )
            .await?
            .is_none(),
            "ordinary Save tail cannot install nested Save proof",
        )?;
        let actual = coverage.observed_for(&next.required, b)?;
        let declared = verify_declared(
            storage,
            project,
            &accepted.new_objects,
            &actual,
            &mut declared_cache,
            b,
        )
        .await?;
        tail_union = admit_tail_declaration(&tail_union, project, &declared, reference, b)?;
        coverage = coverage.audit_frame(reference, &accepted, &next.required, &declared, b)?;
        let (kind, target) = match accepted.kind {
            WalKind::Execute => (SaveReplayKind::Execute, next.history.next_undo_entry()),
            WalKind::Undo => (SaveReplayKind::Undo, current.history.next_undo_entry()),
            WalKind::Redo => (SaveReplayKind::Redo, current.history.next_redo_entry()),
            WalKind::ResultOnly => (SaveReplayKind::Noop, None),
            WalKind::Save => return Err(invalid("nested Save tail")),
        };
        if let Some(entry) = &target {
            paths
                .read_effect(
                    storage,
                    &ObjectBatch::default(),
                    project,
                    &entry
                        .operation()
                        .reference_entry()
                        .ok_or_else(|| invalid("tail original effect missing"))?
                        .effect,
                    b,
                )
                .await?;
        }
        replay_save_step(
            kind,
            target.as_ref(),
            checkpoint.as_ref(),
            &mut history,
            &mut owners,
            &mut selections,
            &mut author_settings,
            &mut selected_settings_ref,
            &mut author_folders,
            &mut selected_folders,
            &mut paths,
        )?;
        sequence = accepted.sequence;
        previous_digest = Some(reference.digest);
        current_ref = accepted.state;
        current = next;
    }
    require(
        current_ref == proof.through_state
            && current.root.cursor == frame.from
            && sequence.checked_add(1) == Some(frame.sequence)
            && previous_digest == frame.previous,
        "Save actual completion M",
    )?;
    require(
        author_settings == current.root.settings
            && after.root.settings == current.root.settings
            && author_folders == current.folders
            && after.root.folders == current.root.folders
            && paths.archive == current.root.archive
            && after.root.archive == current.root.archive
            && paths.selected_archive == after.root.selected_archive
            && paths.selected == after.root.selected_resource_catalog
            && selected_settings_ref == *selected_settings(&after.root)
            && selected_folders == after.selected_folders
            && paths.author
                == crate::history::reference_resources::resource_projection_token(
                    current.catalog_value.as_ref(),
                    b,
                )?
            && owners.len() == current.owners.len()
            && owners
                .iter()
                .all(|(id, o)| current.owners.get(id).is_some_and(|v| same_owner(o, v)))
            && current.owners.len() == after.owners.len()
            && current
                .owners
                .iter()
                .all(|(id, o)| after.owners.get(id).is_some_and(|v| same_owner(o, v)))
            && selections.len() == after.selections.len()
            && selections
                .iter()
                .all(|(id, s)| after.selections.get(id).is_some_and(|v| same_saved(s, v))),
        "Save contextual author/selection endpoints",
    )?;
    require(
        current.images.len() == after.images.len(),
        "Save semantic image set count",
    )?;
    let rewritten: BTreeSet<_> = new_records
        .iter()
        .filter_map(|record| chosen.get(&record.asset_id).map(|s| s.image.to_string()))
        .collect();
    for (key, r) in current.images.entries(b)? {
        if !rewritten.contains(key) {
            require(
                after.images.get(key, b)? == Some(r),
                "Save changed unrelated ImageRef",
            )?;
        } else {
            require(
                after.images.get(key, b)?.is_some(),
                "Save removed selected Image",
            )?;
        }
    }
    let mut expected_objects = ObjectBatch::default();
    let mut saved_index = Index::default();
    for (id, s) in &selections {
        let r = expected_objects.put(project, Role::SavedOwner, s, b)?;
        saved_index = saved_index.put(id.to_string(), r, b)?;
    }
    require(
        same_index(
            &saved_index.project(project, &mut expected_objects, b)?,
            &after.root.saved,
        ),
        "Save exact sparse Saved root",
    )?;
    let expected_history = HistoryProjection::default().project(
        &history,
        project,
        proof.published_commit.clone(),
        &mut ObjectBatch::default(),
        b,
    )?;
    require(
        expected_history == after.root.history && after.root.saved_through == saved_through,
        "Save exact contextual history/global prefix",
    )?;
    let terminal: TerminalResult =
        codec::read(storage, &frame.terminal, project, Role::TerminalResult, b).await?;
    observed.record_verified(&frame.terminal, b)?;
    require(
        terminal.request == proof.original
            && terminal.command_id == frame.command_id
            && terminal.binding == frame.binding
            && terminal.wal_sequence == frame.sequence
            && terminal.from == frame.from
            && terminal.to == frame.to
            && terminal.published_revision.value() == published.publication_generation
            && terminal.snapshot_catalog == after.root.catalog
            && terminal.snapshot_settings == after.root.settings
            && terminal.snapshot_folders == after.root.folders
            && terminal.snapshot_selected_folders == after.root.selected_folders
            && terminal.snapshot_selected_resource_catalog == after.root.selected_resource_catalog
            && terminal.snapshot_archive == after.root.archive
            && terminal.snapshot_selected_archive == after.root.selected_archive
            && terminal.snapshot_owners.is_empty()
            && terminal.snapshot_saved.is_empty()
            && terminal.changed_images.is_empty(),
        "Save exact original terminal snapshots",
    )?;
    require(
        matches!(terminal.outcome,TerminalOutcome::Publication{status:crate::ProjectCommandStatus::Applied,saved_through:at} if at==saved_through),
        "Save terminal exact saved-through",
    )?;
    require(
        terminal.history_summary.undo_len == history_entry_ids(&history, true)?.len()
            && terminal.history_summary.redo_len == history_entry_ids(&history, false)?.len(),
        "Save terminal contextual history summary",
    )?;
    let mut changes = Vec::new();
    for (id, author) in &current.owners {
        let old = current.state.catalog.assets[id].current_revision;
        let target = selections.get(id);
        let pin = target.map(|s| s.revision);
        let dirty = target.is_none_or(|s| s.image != author.image);
        if old != pin {
            changes.push(crate::ProjectChange::AssetRevisionChanged {
                asset: *id,
                before: old,
                after: pin,
            });
        }
        if current.state.working_copies[id].dirty != dirty {
            changes.push(crate::ProjectChange::WorkingCopyChanged { asset: *id, dirty });
        }
    }
    if selected_settings(&current.root) != &selected_settings_ref {
        changes.push(crate::ProjectChange::SettingsSavedSelectionChanged {
            before: selected_settings(&current.root).digest,
            after: selected_settings_ref.digest,
        });
    }
    if current.selected_folders != selected_folders {
        changes.push(crate::ProjectChange::FoldersSavedSelectionChanged {
            before: current.selected_folders.digest,
            after: selected_folders.digest,
        });
    }
    let old = crate::history::reference_resources::resource_projection_token(
        current.selected_resource_catalog_value.as_ref(),
        b,
    )?;
    let new = crate::history::reference_resources::resource_projection_token(
        after.selected_resource_catalog_value.as_ref(),
        b,
    )?;
    if old != new {
        changes.push(crate::ProjectChange::ResourceSavedSelectionChanged {
            before: old,
            after: new,
        });
    }
    if current.root.selected_archive != after.root.selected_archive {
        changes.push(crate::ProjectChange::ResourceArchiveSavedSelectionChanged {
            before: current.root.selected_archive.digest,
            after: after.root.selected_archive.digest,
        });
    }
    codec::expected_reference(project, Role::Diff, &changes, &terminal.actual_diff, b)
        .map_err(|error| exact_context(error, "cold load_save.rs original L941: "))?;
    require(
        published.at == proof.at.max(current.state.catalog.updated_at),
        "Save frozen/global publication time",
    )?;
    let mut library = frozen_catalog;
    for record in &new_records {
        library.revisions.insert(record.id, record.clone());
    }
    let mut physical_catalog = crate::history::reference_resources::project_resource_metadata(
        &library,
        desired_business.as_ref(),
        b,
    )?
    .as_ref()
    .clone();
    if settings_scope {
        physical_catalog.project_name = frozen_settings.name.clone();
        physical_catalog.project_metadata = Some(frozen_settings.metadata());
    } else {
        physical_catalog.project_name = previous_catalog.project_name.clone();
        physical_catalog.project_metadata = previous_catalog.project_metadata.clone();
    }
    physical_catalog.updated_at = published.at;
    for (id, slot) in &physical_target {
        let asset = physical_catalog
            .assets
            .get_mut(id)
            .ok_or_else(|| invalid("Save desired physical owner missing"))?;
        asset.current_revision = Some(slot.revision);
        asset.updated_at = asset.updated_at.max(slot.updated_at).max(
            previous_catalog
                .assets
                .get(id)
                .map_or(asset.updated_at, |a| a.updated_at),
        );
    }
    codec::expected_reference(
        project,
        Role::Catalog,
        &physical_catalog,
        &published.catalog,
        b,
    )
    .map_err(|error| exact_context(error, "cold load_save.rs original L979: "))?;
    require(
        published.settings
            == if settings_scope {
                frozen_settings_ref.clone()
            } else {
                previous.settings.clone()
            },
        "Save actual physical Settings target",
    )?;
    let target_folders = if all {
        frozen_folders.as_ref()
    } else {
        previous.folders.as_ref()
    };
    let target_archive = if all {
        &frozen_archive
    } else {
        &previous.archive
    };
    require(
        published.folders.as_ref() == target_folders && published.archive == *target_archive,
        "Save actual physical Folders/Archive targets",
    )?;
    let mut physical_index = Index::default();
    for (id, s) in &physical_target {
        let r = expected_objects.put(project, Role::SavedOwner, s, b)?;
        physical_index = physical_index.put(id.to_string(), r, b)?;
    }
    require(
        same_index(
            &physical_index.project(project, &mut expected_objects, b)?,
            &published.owners,
        ),
        "Save exact physical owner targets",
    )?;
    crate::history::reference_settings::reserve_catalog_copy(current.catalog_value.as_ref(), 1, b)?;
    let mut author_catalog = current.catalog_value.as_ref().clone();
    for (id, record) in &physical_catalog.revisions {
        if let Some(old) = author_catalog.revisions.get(id) {
            require(old == record, "Save immutable revision rewritten")?;
        } else {
            author_catalog.revisions.insert(*id, record.clone());
        }
    }
    author_catalog.updated_at = author_catalog.updated_at.max(physical_catalog.updated_at);
    for (id, asset) in &mut author_catalog.assets {
        let target = selections.get(id);
        asset.current_revision = target.map(|s| s.revision);
        if let Some(s) = target {
            asset.updated_at = asset.updated_at.max(s.updated_at);
        }
        if let Some(old) = physical_catalog
            .assets
            .get(id)
            .or_else(|| physical_catalog.retired_assets.get(id))
        {
            asset.updated_at = asset.updated_at.max(old.updated_at);
        }
    }
    crate::history::reference_resource_save::retain_publication_times(
        &mut author_catalog,
        &physical_catalog,
    )?;
    crate::history::reference_resources::normalize_known_pins_from_sparse(
        &mut author_catalog,
        &selections,
    )?;
    codec::expected_reference(
        project,
        Role::Catalog,
        &author_catalog,
        &after.root.catalog,
        b,
    )
    .map_err(|error| exact_context(error, "cold load_save.rs original L1053: "))?;
    let mut required = RequiredCollector::new(project, Some(coverage.refs()), b)?;
    required.include_verified(after.required.observed(), b)?;
    required.include_verified(&observed, b)?;
    let required = required.finish(b)?;
    let actual = coverage.observed_for(&required, b)?;
    let declared = verify_declared(
        storage,
        project,
        &frame.new_objects,
        &actual,
        &mut declared_cache,
        b,
    )
    .await?;
    let verified = coverage.audit_frame(frame_ref, frame, &required, &declared, b)?;
    if let Some(audit) = ready {
        entry_reuse::record_ready_source_causes(audit, after, domains, b)?;
    }
    Ok(verified)
}

/// 仅既有尺寸回归使用；函数项推断真实child类型，绝不构造/轮询future或触碰存储。
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn actual_native_child_future_sizes() -> [(&'static str, usize); 4] {
    use std::{future::Future, mem::size_of, pin::Pin};
    type Native = crate::project_storage_host::ProjectStorageHost<cell_storage::DesktopFsStorage>;
    fn frame<'a, S: AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a S,
            db::ProjectId,
            &'a ObjectRef,
            &'a WalFrame,
            &'a ValidatedState,
            &'a ValidatedState,
            &'a [Arc<dyn ProjectDomainAdapter>],
            bool,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn entry<'a, S: AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(&'a mut Images<'a, S>, &'a ObjectRef, &'a mut Budget) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn acted<'a, S: AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a mut Images<'a, S>,
            &'a SavedBodyProof,
            &'a ObjectRef,
            &'a AuthorOwner,
            &'a SavedOwner,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn body<'a, S: AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a S,
            db::ProjectId,
            &'a ValidatedState,
            &'a ObjectRef,
            u64,
            &'a [Arc<dyn ProjectDomainAdapter>],
            &'a crate::ProjectWorkingCopy,
            &'a SavedOwner,
            &'a mut VerifiedRefs,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    [
        ("verify_frame", frame(super::verify_frame::<Native>)),
        ("checkpoint Images::entry", entry(Images::<Native>::entry)),
        (
            "acted exact body",
            acted(Images::<Native>::verify_saved_body_proof),
        ),
        ("frozen canonical body", body(verify_body::<Native>)),
    ]
}
