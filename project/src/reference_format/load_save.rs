//! Latest Save proof: finite verified N -> original accepted tail -> M -> K.
//! Old entries use path witnesses, so this never follows previous Save proofs.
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
    frame_ref: &ObjectRef,
    b: &mut Budget,
) -> Result<QuotaSet> {
    let mut next = current.clone();
    for chunk in declared.refs().chunks(1024) {
        next = admit_wal_refs(&next, project, chunk.iter().cloned(), b)?;
    }
    admit_wal_refs(&next, project, std::iter::once(frame_ref.clone()), b)
}

pub(super) async fn verify<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    frame_ref: &ObjectRef,
    frame: &WalFrame,
    after: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    b: &mut Budget,
) -> Result<VerifiedCoverage> {
    frame_ref.check(project, Role::WalFrame)?;
    let mut proof_observed = VerifiedRefs::new(project);
    let proof = frame
        .save
        .as_ref()
        .ok_or_else(|| invalid("Save completion proof missing"))?;
    require(
        matches!(frame.kind, WalKind::Save)
            && after.root.expired_result_snapshots_through == frame.sequence
            && proof.tail.len() <= 256
            && proof.selected.len() <= 2
            && (!proof.selected.is_empty()
                || proof.settings.is_some()
                || proof.folders.is_some()
                || proof.asset_paths.is_some())
            && proof.selected.windows(2).all(|w| w[0].owner < w[1].owner)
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
        "Save finite exact source/range",
    )?;
    let published: PublishedCommit = codec::read(
        storage,
        &proof.published_commit,
        project,
        Role::PublishedCommit,
        b,
    )
    .await?;
    proof_observed.record_verified(&proof.published_commit, b)?;
    let parent = published
        .parent
        .as_ref()
        .ok_or_else(|| invalid("Save physical predecessor missing"))?;
    let previous: PublishedCommit =
        codec::read(storage, parent, project, Role::PublishedCommit, b).await?;
    proof_observed.record_verified(parent, b)?;
    require(
        previous.publication_generation.checked_add(1) == Some(published.publication_generation)
            && (previous.folders.is_none() || published.folders.is_some()),
        "Save physical generation",
    )?;
    let original: RequestData =
        codec::read(storage, &proof.original, project, Role::Request, b).await?;
    proof_observed.record_verified(&proof.original, b)?;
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
        "Save original input/physical producer",
    )?;
    let input_binding = save_binding(&request, expected, policy, b)?;
    require(
        input_binding == frame.binding,
        "Save original request digest",
    )?;
    let frozen = state(
        storage,
        project,
        &proof.frozen_state,
        parent,
        previous.publication_generation,
        domains,
        limits,
        b,
    )
    .await?;
    validate_stack_endpoints(storage, project, &frozen, b).await?;
    require(
        frozen.root.cursor == expected,
        "Save verified frozen cursor N",
    )?;
    // N只由完整实际读取建立来源；after的A和wire D不能倒灌为旧覆盖。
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
    let settings_only = matches!(request.command, crate::ProjectCommand::SaveSettings);
    // Scope source N is independent of the whole-project saved prefix. Saving
    // only Settings cannot cover an owner that was still dirty in frozen N.
    let unsaved_paths_outside_scope = !matches!(request.command, crate::ProjectCommand::SaveAll)
        && !crate::history::reference_asset_paths::same_paths(
            frozen.catalog_value.as_ref(),
            frozen.selected_asset_catalog_value.as_ref(),
        );
    let expected_saved_through = if unsaved_paths_outside_scope
        || settings_only
            && (!crate::history::reference_asset_paths::same_paths(
                frozen.catalog_value.as_ref(),
                frozen.selected_asset_catalog_value.as_ref(),
            ) || frozen.folders != frozen.selected_folders
                || frozen.owners.iter().any(|(owner, author)| {
                    frozen
                        .selections
                        .get(owner)
                        .is_none_or(|saved| saved.image != author.image)
                })) {
        frozen.root.saved_through
    } else {
        expected
    };
    let settings_scope = matches!(
        request.command,
        crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings
    );
    let scope = match &request.command {
        crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings => None,
        crate::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(*asset),
        _ => return Err(invalid("Save scope profile")),
    };
    if let Some(owner) = scope {
        require(frozen.owners.contains_key(&owner), "Save scope owner")?;
    }
    crate::external_plan::authorize(&frozen.state, &request.principal, "project.view", None)?;
    let mut selected = Vec::new();
    for (id, author) in &frozen.owners {
        if settings_only || scope.is_some_and(|target| target != *id) {
            continue;
        }
        for capability in ["asset.view", "project.domain.commit"] {
            crate::external_plan::authorize(
                &frozen.state,
                &request.principal,
                capability,
                Some(*id),
            )?;
        }
        if author.image != frozen.selections[id].image {
            selected.push(*id);
        }
    }
    require(
        selected == proof.selected.iter().map(|v| v.owner).collect::<Vec<_>>()
            && frozen_save_binding(input_binding, &proof.frozen_state, &selected, b)?
                == proof.frozen_binding,
        "Save exact original K/source binding",
    )?;
    let expected_settings =
        settings_scope && selected_settings(&frozen.root) != &frozen.root.settings;
    require(
        proof.settings.is_some() == expected_settings,
        "Save exact Settings scope and dirty selection",
    )?;
    if let Some(edge) = &proof.settings {
        require(
            edge.before == *selected_settings(&frozen.root)
                && edge.after == frozen.root.settings
                && edge.before != edge.after
                && frozen.root.selected_settings.is_some(),
            "Save frozen Settings exact N endpoints",
        )?;
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.settings.edit",
            None,
        )?;
        if let Some(asset) = frozen.settings.main {
            crate::external_plan::authorize(
                &frozen.state,
                &request.principal,
                "asset.view",
                Some(asset),
            )?;
        }
    }
    let expected_folders = matches!(request.command, crate::ProjectCommand::SaveAll)
        && frozen.folders != frozen.selected_folders;
    require(
        proof.folders.is_some() == expected_folders,
        "Save exact Folders scope and dirty selection",
    )?;
    if let Some(edge) = &proof.folders {
        require(
            edge.before == frozen.selected_folders
                && edge.after == frozen.folders
                && edge.before != edge.after
                && frozen.root.folders.is_some()
                && frozen.root.selected_folders.is_some(),
            "Save frozen Folders exact N endpoints",
        )?;
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.domain.commit",
            None,
        )?;
    }
    let expected_paths = matches!(request.command, crate::ProjectCommand::SaveAll)
        && !crate::history::reference_asset_paths::same_paths(
            frozen.catalog_value.as_ref(),
            frozen.selected_asset_catalog_value.as_ref(),
        );
    require(
        proof.asset_paths.is_some() == expected_paths,
        "Save exact paths scope and dirty selection",
    )?;
    if let Some(edge) = &proof.asset_paths {
        require(
            edge.before == frozen.selected_asset_catalog_ref
                && edge.after == frozen.root.catalog
                && frozen.root.selected_asset_catalog.is_some(),
            "Save frozen paths exact N endpoints",
        )?;
        crate::external_plan::authorize(
            &frozen.state,
            &request.principal,
            "project.domain.commit",
            None,
        )?;
        proof_observed.record_verified(&edge.before, b)?;
        proof_observed.record_verified(&edge.after, b)?;
    }
    let mut paths = AssetPathsReplay::new(
        crate::history::reference_asset_paths::path_token(frozen.catalog_value.as_ref(), b)?,
        frozen.selected_asset_catalog_ref.clone(),
    );
    paths.register(&frozen.root.catalog, frozen.catalog_value.as_ref(), b)?;
    paths.register(
        &frozen.selected_asset_catalog_ref,
        frozen.selected_asset_catalog_value.as_ref(),
        b,
    )?;
    let frozen_path_catalog = frozen.catalog_value.clone();
    let frozen_settings = frozen.settings.clone();
    let mut author_settings_ref = frozen.root.settings.clone();
    let mut selected_settings_ref = selected_settings(&frozen.root).clone();
    let mut author_folders_ref = frozen.folders.clone();
    let mut selected_folders_ref = frozen.selected_folders.clone();
    let mut history = frozen.history.clone();
    let mut owners = frozen.owners.clone();
    let mut selections = frozen.selections.clone();
    let checkpoint = match (policy, &proof.checkpoint_entry) {
        (SavePolicy::Checkpoint, Some(reference)) => {
            let mut images = Images {
                storage,
                project,
                state: &after.state,
                domains,
                index: &after.images,
                resolved: BTreeMap::new(),
                saved: BTreeMap::new(),
                ledger: ObjectBatch::default(),
            };
            let entry = images.entry(reference, b).await?;
            // 此entry可能被真实tail trim，不保证留在after.history中；保留实际
            // 读过的强/浅强字节需求，虚拟Image事实不伪造ObjectRef。
            record_ledger(&images.ledger, &mut proof_observed, b)?;
            let Effect::SavedSelection {
                owners: edges,
                settings: settings_edge,
                folders: folders_edge,
                asset_paths: paths_edge,
                witness,
                ..
            } = &entry
                .reference_entry()
                .ok_or_else(|| invalid("Save checkpoint immutable proof"))?
                .effect
            else {
                return Err(invalid("Save checkpoint effect kind"));
            };
            require(
                witness.source == proof.frozen_state,
                "Save checkpoint exact frozen source",
            )?;
            // An exact typed comparison retains every pin/time/owner field.
            let a = codec::encode(edges, CONTROL_BYTES, b)?;
            let c = codec::encode(&proof.selected, CONTROL_BYTES, b)?;
            require(
                a == c
                    && settings_edge == &proof.settings
                    && folders_edge == &proof.folders
                    && paths_edge == &proof.asset_paths,
                "Save checkpoint exact selected edges",
            )?;
            interpret_save_effect(
                &entry
                    .reference_entry()
                    .ok_or_else(|| invalid("Save checkpoint effect"))?
                    .effect,
                false,
                &mut owners,
                &mut selections,
                &mut author_settings_ref,
                &mut selected_settings_ref,
                &mut author_folders_ref,
                &mut selected_folders_ref,
                &mut paths,
            )?;
            let plan = history
                .prepare_record::<ProjectResourceState>(entry.clone())
                .map_err(io)?;
            history.commit_prepared::<ProjectResourceState>(plan);
            Some(entry)
        }
        (SavePolicy::Preserve, None) => {
            for edge in &proof.selected {
                selections.insert(edge.owner, edge.after.clone());
            }
            if let Some(edge) = &proof.settings {
                selected_settings_ref = edge.after.clone();
            }
            if let Some(edge) = &proof.asset_paths {
                paths.selected = edge.after.clone();
            }
            if let Some(edge) = &proof.folders {
                selected_folders_ref = edge.after.clone();
            }
            None
        }
        _ => return Err(invalid("Save policy/checkpoint evidence")),
    };
    let frozen_owners = frozen.owners.clone();
    let frozen_saved = frozen.selections.clone();
    let frozen_copies = frozen.state.working_copies.clone();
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
            "Save original continuous accepted tail",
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
        let nested = super::verify_frame(
            storage, project, reference, &accepted, &current, &next, domains, b,
        )
        .await?;
        require(
            nested.is_none(),
            "ordinary Save tail cannot install Save coverage",
        )?;
        let observed = coverage.observed_for(&next.required, b)?;
        let declared = verify_declared(
            storage,
            project,
            &accepted.new_objects,
            &observed,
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
            WalKind::Save => return Err(invalid("Save inside accepted author tail")),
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
                        .ok_or_else(|| invalid("path tail missing entry"))?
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
            &mut author_settings_ref,
            &mut selected_settings_ref,
            &mut author_folders_ref,
            &mut selected_folders_ref,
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
        "Save through M exact original tail endpoint",
    )?;
    require(
        (after.root.selected_settings.is_some()
            || (current.root.selected_settings.is_none()
                && proof.settings.is_none()
                && selected_settings_ref == current.root.settings))
            && author_settings_ref == current.root.settings
            && after.root.settings == current.root.settings
            && selected_settings_ref == *selected_settings(&after.root)
            && paths.author
                == crate::history::reference_asset_paths::path_token(
                    current.catalog_value.as_ref(),
                    b,
                )?
            && (paths.selected == after.selected_asset_catalog_ref
                || (after.root.selected_asset_catalog.is_none()
                    && current.root.selected_asset_catalog.is_none()
                    && proof.asset_paths.is_none()
                    && crate::history::reference_asset_paths::same_paths(
                        current.selected_asset_catalog_value.as_ref(),
                        after.selected_asset_catalog_value.as_ref(),
                    )))
            && (current.root.selected_asset_catalog.is_none()
                || after.root.selected_asset_catalog.is_some())
            && after.root.folders == current.root.folders
            && after.root.selected_folders.is_some() == current.root.selected_folders.is_some()
            && author_folders_ref == current.folders
            && after.folders == current.folders
            && after.state.folders == current.state.folders
            && after.state.tombstones == current.state.tombstones
            && selected_folders_ref == after.selected_folders
            && same_index(&current.root.author, &after.root.author)
            && current.owners.len() == after.owners.len()
            && owners.len() == current.owners.len()
            && owners
                .iter()
                .all(|(id, value)| current.owners.get(id).is_some_and(|v| same_owner(value, v)))
            && current
                .owners
                .iter()
                .all(|(id, value)| after.owners.get(id).is_some_and(|v| same_owner(value, v)))
            && selections.len() == after.selections.len()
            && selections.iter().all(|(id, value)| {
                after
                    .selections
                    .get(id)
                    .is_some_and(|v| same_saved(value, v))
            }),
        "Save replay exact author/Saved interpretation",
    )?;
    // Logical image identity alone never licenses rewriting its body. Save
    // may replace only K's existing representation, whose actual semantics
    // are compared against verified frozen N below.
    require(
        current.images.len() == after.images.len(),
        "Save image index exact count",
    )?;
    let rewritten: BTreeSet<_> = proof
        .selected
        .iter()
        .map(|edge| edge.after.image.to_string())
        .collect();
    for (key, reference) in current.images.entries(b)? {
        if !rewritten.contains(key) {
            require(
                after.images.get(key, b)? == Some(reference),
                "Save changed non-K ImageRef",
            )?;
        } else {
            require(
                after.images.get(key, b)?.is_some(),
                "Save removed selected image",
            )?;
        }
    }
    let mut normalized_saved = current.saved.clone();
    let mut expected_objects = ObjectBatch::default();
    for (owner, selection) in &selections {
        let reference = expected_objects.put(project, Role::SavedOwner, selection, b)?;
        normalized_saved = normalized_saved.put(owner.to_string(), reference, b)?;
    }
    let expected_saved = normalized_saved.project(project, &mut expected_objects, b)?;
    require(
        same_index(&expected_saved, &after.root.saved),
        "Save exact normalized Saved root",
    )?;
    let expected_history = HistoryProjection::default().project(
        &history,
        project,
        proof.published_commit.clone(),
        &mut ObjectBatch::default(),
        b,
    )?;
    require(
        expected_history == after.root.history,
        "Save contextual history exact immutable order/entries",
    )?;
    require(
        after.root.saved_through == expected_saved_through
            && after.root.settings == current.root.settings,
        "Save independently derived global saved-through/settings",
    )?;
    let terminal: TerminalResult =
        codec::read(storage, &frame.terminal, project, Role::TerminalResult, b).await?;
    proof_observed.record_verified(&frame.terminal, b)?;
    require(
        terminal.request == proof.original
            && terminal.command_id == frame.command_id
            && terminal.binding == frame.binding
            && terminal.wal_sequence == frame.sequence
            && terminal.from == frame.from
            && terminal.to == frame.to
            && terminal.published_revision.value() == published.publication_generation,
        "Save terminal exact producer/source",
    )?;
    require(
        terminal.snapshot_owners.is_empty()
            && terminal.snapshot_saved.is_empty()
            && terminal.snapshot_catalog == after.root.catalog
            && terminal.snapshot_settings == after.root.settings
            && terminal.snapshot_folders == after.root.folders
            && terminal.snapshot_selected_folders == after.root.selected_folders
            && terminal.snapshot_selected_asset_catalog == after.root.selected_asset_catalog
            && terminal.changed_images.is_empty()
            && terminal.history_summary
                == crate::ProjectHistoryState {
                    can_undo: history.can_undo(),
                    can_redo: history.can_redo(),
                    undo_len: history.undo_len(),
                    redo_len: history.redo_len(),
                },
        "Save exact result metadata/history",
    )?;
    match terminal.outcome {
        TerminalOutcome::Publication {
            status: crate::ProjectCommandStatus::Applied,
            saved_through,
        } => require(
            saved_through == expected_saved_through,
            "Save terminal independently derived global saved-through",
        )?,
        _ => return Err(invalid("Save terminal outcome")),
    }
    require(
        after.results.get(&frame.command_id.to_string(), b)? == Some(&frame.terminal)
            && after.results.len() == current.results.len() + 1,
        "Save exact terminal index append",
    )?;
    for (key, value) in current.results.entries(b)? {
        require(
            after.results.get(key, b)? == Some(value),
            "Save changed earlier CID result",
        )?;
    }
    let mut changes = Vec::new();
    for (id, target) in &selections {
        let before = &current.state.catalog.assets[id];
        if before.current_revision != Some(target.revision) {
            changes.push(crate::ProjectChange::AssetRevisionChanged {
                asset: *id,
                before: before.current_revision,
                after: Some(target.revision),
            });
        }
        let dirty = current.owners[id].image != target.image;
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
    if current.selected_folders != selected_folders_ref {
        changes.push(crate::ProjectChange::FoldersSavedSelectionChanged {
            before: current.selected_folders.digest,
            after: selected_folders_ref.digest,
        });
    }
    let before_path_token = crate::history::reference_asset_paths::path_token(
        current.selected_asset_catalog_value.as_ref(),
        b,
    )?;
    let after_path_token = crate::history::reference_asset_paths::path_token(
        after.selected_asset_catalog_value.as_ref(),
        b,
    )?;
    if before_path_token != after_path_token {
        changes.push(crate::ProjectChange::AssetPathsSavedSelectionChanged {
            before: before_path_token,
            after: after_path_token,
        });
    }
    codec::expected_reference(project, Role::Diff, &changes, &terminal.actual_diff, b)?;
    require(
        proof.settings.is_some() == proof.settings_at.is_some(),
        "Save Settings exact frozen timestamp presence",
    )?;
    require(
        proof.folders.is_some() == proof.folders_at.is_some(),
        "Save Folders exact frozen timestamp presence",
    )?;
    require(
        proof.asset_paths.is_some() == proof.asset_paths_at.is_some(),
        "Save paths exact frozen timestamp presence",
    )?;
    let frozen_at = proof
        .asset_paths_at
        .or(proof.settings_at)
        .or(proof.folders_at)
        .or_else(|| proof.records.first().map(|record| record.created_at))
        .ok_or_else(|| invalid("Save frozen timestamp missing"))?;
    require(
        proof
            .records
            .iter()
            .all(|record| record.created_at == frozen_at)
            && proof.settings_at.is_none_or(|at| at == frozen_at)
            && proof.folders_at.is_none_or(|at| at == frozen_at)
            && proof.asset_paths_at.is_none_or(|at| at == frozen_at)
            && published.at == frozen_at.max(current.state.catalog.updated_at),
        "Save frozen timestamp/current global metadata",
    )?;
    let mut catalog: db::ResourceCatalog =
        codec::read(storage, &previous.catalog, project, Role::Catalog, b).await?;
    proof_observed.record_verified(&previous.catalog, b)?;
    let mut physical = Index::load(storage, &previous.owners, project, b).await?;
    require(
        proof.records.len() == proof.selected.len(),
        "Save exact new revision count",
    )?;
    for (edge, record) in proof.selected.iter().zip(&proof.records) {
        require(
            frozen_saved
                .get(&edge.owner)
                .is_some_and(|v| same_saved(v, &edge.before))
                && frozen_owners.get(&edge.owner).is_some_and(|v| {
                    edge.after.image == v.image && edge.after.author_revision == v.revision
                })
                && edge.owner == edge.after.owner,
            "Save selected exact frozen semantic endpoint/before",
        )?;
        let adapter = runtime::adapter(&after.state, edge.owner, domains)?;
        let descriptor = adapter
            .persistence_descriptor()
            .ok_or_else(|| invalid("Save domain profile"))?;
        let source_copy = &frozen_copies[&edge.owner];
        let actual_record = after
            .state
            .catalog
            .revisions
            .get(&edge.after.revision)
            .ok_or_else(|| invalid("Save actual revision content anchor missing"))?;
        require(
            actual_record == record,
            "Save proof record differs from actual Catalog revision",
        )?;
        let mut images = Images {
            storage,
            project,
            state: &after.state,
            domains,
            index: &after.images,
            resolved: BTreeMap::new(),
            saved: BTreeMap::new(),
            ledger: ObjectBatch::default(),
        };
        let selected_content = images.saved_content(&edge.after, b).await?;
        record_ledger(&images.ledger, &mut proof_observed, b)?;
        let target_bytes = selected_content
            .body
            .materialize(descriptor.max_body_bytes as usize)?;
        let bound = source_copy.bytes.size_upper_bound() as u64;
        require(
            bound <= descriptor.max_body_bytes,
            "Save frozen source comparison before allocation",
        )?;
        let maximum = descriptor.max_body_bytes;
        let upper = BudgetAllowance {
            visits: 0,
            logical_io: 0,
            work: bound
                .checked_mul(3)
                .and_then(|n| n.checked_add(maximum.checked_mul(5)?))
                .and_then(|n| n.checked_add(512))
                .ok_or_else(|| budget("Save source canonical work upper"))?,
            stage: bound
                .checked_add(
                    maximum
                        .checked_mul(4)
                        .ok_or_else(|| budget("Save source canonical stage upper"))?,
                )
                .and_then(|n| n.checked_add(512))
                .ok_or_else(|| budget("Save source canonical stage upper"))?,
            resident: bound
                .checked_add(
                    maximum
                        .checked_mul(3)
                        .ok_or_else(|| budget("Save source canonical resident upper"))?,
                )
                .and_then(|n| n.checked_add(512))
                .ok_or_else(|| budget("Save source canonical resident upper"))?,
        };
        b.with_escrow(upper, |scope| {
            scope.stage(bound)?;
            scope.work(
                bound
                    .checked_mul(3)
                    .and_then(|n| n.checked_add(maximum.checked_mul(4)?))
                    .ok_or_else(|| budget("Save canonical validation passes"))?,
            )?;
            let source_bytes = source_copy.bytes.materialize(maximum as usize)?;
            scope.resident(source_bytes.len() as u64)?;
            let canonical =
                match canonical_author_content(adapter.as_ref(), edge.owner, source_bytes) {
                    Ok(value) => value,
                    Err(error) => {
                        scope.stage(
                            maximum
                                .checked_mul(2)
                                .ok_or_else(|| budget("failed Save canonical staging"))?,
                        )?;
                        scope.resident(maximum)?;
                        return Err(error);
                    }
                };
            scope.stage(
                (canonical.capacity() as u64)
                    .checked_mul(2)
                    .ok_or_else(|| budget("Save canonical vector staging"))?,
            )?;
            scope.resident(canonical.capacity() as u64)?;
            scope.work(canonical.len() as u64)?;
            require(
                canonical.as_slice() == target_bytes
                    && canonical.len() as u64 == selected_content.reference.length
                    && BlobId::for_bytes(&canonical) == selected_content.reference.digest,
                "Save exact canonical frozen-N revision content",
            )
        })?;
        let namespace = cell_id::NamespacedIdGenerator::new(project.into_raw());
        require(
            edge.after.revision
                == namespace.derive::<db::AssetRevisionId>(format!(
                    "reference-saved-revision/1/{}/{}/{}/{}",
                    request.command_id, proof.frozen_binding, edge.owner, edge.after.image
                )),
            "Save derived pin",
        )?;
        let expected_message = match &request.command {
            crate::ProjectCommand::CommitWorkingCopy { message, .. } => message.as_str(),
            _ => request.label.as_str(),
        };
        require(
            record.id == edge.after.revision
                && record.asset_id == edge.owner
                && record.parent == Some(edge.before.revision)
                && record.author == request.principal.principal()
                && record.created_at == edge.after.updated_at
                && record.created_at <= published.at
                && record.message == expected_message
                && record.blobs.len() == 1
                && record.blobs[0].role == "content"
                && !catalog.revisions.contains_key(&record.id),
            "Save literal revision producer fields",
        )?;
        let ref_slot = physical
            .get(&edge.owner.to_string(), b)?
            .ok_or_else(|| invalid("Save physical owner"))?;
        let _: SavedOwner = codec::read(storage, ref_slot, project, Role::SavedOwner, b).await?;
        proof_observed.record_verified(ref_slot, b)?;
        let mut batch = ObjectBatch::default();
        let slot = batch.put(project, Role::SavedOwner, &edge.after, b)?;
        physical = physical.put(edge.owner.to_string(), slot, b)?;
        catalog.revisions.insert(record.id, record.clone());
        let asset = catalog
            .assets
            .get_mut(&edge.owner)
            .ok_or_else(|| invalid("Save catalog selected owner"))?;
        asset.current_revision = Some(record.id);
        asset.updated_at = record.created_at;
    }
    if proof.settings.is_some() {
        catalog.project_name = frozen_settings.name.clone();
        catalog.project_metadata = Some(frozen_settings.metadata());
    }
    if proof.asset_paths.is_some() {
        catalog = (*crate::history::reference_asset_paths::project_catalog_paths(
            &catalog,
            frozen_path_catalog.as_ref(),
            b,
        )?)
        .clone();
    }
    catalog.updated_at = published.at;
    codec::expected_reference(project, Role::Catalog, &catalog, &published.catalog, b)?;
    let expected_physical_settings = proof
        .settings
        .as_ref()
        .map_or(&previous.settings, |edge| &edge.after);
    require(
        &published.settings == expected_physical_settings,
        "Save physical Settings frozen N or predecessor",
    )?;
    let expected_physical_folders = proof
        .folders
        .as_ref()
        .map(|edge| Some(&edge.after))
        .unwrap_or(previous.folders.as_ref());
    require(
        published.folders.as_ref() == expected_physical_folders,
        "Save physical active/trash Folders frozen N or predecessor",
    )?;
    // Logical selected pins and active author metadata can differ from physical N.
    // Rebuild the exact author Catalog, retaining every published revision record.
    if after.root.selected_settings.is_some() {
        catalog.project_name = current.settings.name.clone();
        catalog.project_metadata = Some(current.settings.metadata());
        for (owner, selection) in &selections {
            let asset = catalog
                .assets
                .get_mut(owner)
                .ok_or_else(|| invalid("Save author selected owner"))?;
            asset.current_revision = Some(selection.revision);
            asset.updated_at = selection.updated_at;
        }
    }
    catalog = (*crate::history::reference_asset_paths::project_catalog_paths(
        &catalog,
        current.catalog_value.as_ref(),
        b,
    )?)
    .clone();
    codec::expected_reference(project, Role::Catalog, &catalog, &after.root.catalog, b)?;
    let expected_physical = physical.project(project, &mut ObjectBatch::default(), b)?;
    require(
        same_index(&expected_physical, &published.owners),
        "Save K-only physical selection",
    )?;
    // C是已经逐tail审计到M的真实来源；完整after A只加入本段required，
    // 必须经Save D证明新增覆盖，不能直接拿after.observed作为C。
    let mut required = RequiredCollector::new(project, Some(coverage.refs()), b)?;
    required.include_verified(after.required.observed(), b)?;
    required.include_verified(&proof_observed, b)?;
    let required = required.finish(b)?;
    let observed = coverage.observed_for(&required, b)?;
    let declared = verify_declared(
        storage,
        project,
        &frame.new_objects,
        &observed,
        &mut declared_cache,
        b,
    )
    .await?;
    // audit_frame统一核完整D+actual frame的临时typed union并付metadata；
    // Save自段随同一次CP覆盖，不机械套ordinary64MiB/513或另开logical池。
    coverage.audit_frame(frame_ref, frame, &required, &declared, b)
}
