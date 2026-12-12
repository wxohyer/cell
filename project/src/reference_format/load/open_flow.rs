//! 冷打开主流程模块：读取 Bootstrap/HEAD/Checkpoint、重放未覆盖 WAL 帧并组装最终 Loaded 运行态。

use super::*;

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
    b.bind_pack(&observed)?;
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
    let mut ready_audit =
        if restart.is_none() && head.root_view.last_sequence > checkpoint.covered_sequence {
            ready_audit::ReadyAudit::new(storage, project, &original_head, domains, b)?
        } else {
            None
        };
    // Only this closed, no-tail open can issue a warm Saved entrypoint proof.
    // Its stamp is taken before any Full opener and never enters Ready reuse.
    let saved_entrypoint_audit = if access == crate::ProjectAccessMode::Writable
        && restart.is_none()
        && head.root_view.last_sequence == checkpoint.covered_sequence
        && published.owners.count == 1
        && domains.len() <= MAX_ACTIVE_AUTHORS
        && domains
            .iter()
            .any(|adapter| adapter.supports_same_job_saved_image_reuse())
    {
        ready_audit::ReadyAudit::new(storage, project, &original_head, domains, b)?
    } else {
        None
    };
    // Capture rules before validating the Checkpoint Save's after-state.
    // ReadyAudit prepares the adapter environment before taking its stamp.
    // The exact-state and frozen adapter opt-in checks follow that preparation.
    let checkpoint_frozen_audit = if restart.is_none()
        && head.phase == Phase::Ready
        && head.root_view.last_sequence == checkpoint.covered_sequence
        && checkpoint
            .save_proof
            .as_ref()
            .is_some_and(|reference| checkpoint.covered_frame_id == Some(reference.digest))
    {
        ready_audit::ReadyAudit::new(storage, project, &original_head, domains, b)?
    } else {
        None
    };
    let mut frozen_only_audit = None;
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
        if frame.save.as_ref().is_none_or(|proof| {
            proof.history != SavePolicy::Preserve
                || !proof.tail.is_empty()
                || proof.checkpoint_entry.is_some()
        }) {
            // The narrow audit retains the independently validated N and
            // after-state proofs of a Preserve Save. Other Save shapes keep
            // the original separate physical-validation lifetime.
            ready_audit = None;
        }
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
            let source = entry_reuse::CheckpointSaveProofSource::new(
                &current,
                &checkpoint,
                reference,
                &frame,
                ready_audit.as_ref(),
                &mut b,
            )?;
            let proof_state = if let Some(source) = &source {
                state_for_checkpoint_save_proof(
                    storage,
                    project,
                    &frame.state,
                    &head.root_view.published_commit,
                    published.publication_generation,
                    domains,
                    limits,
                    source,
                    &mut b,
                )
                .await
            } else {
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
            };
            Some(
                proof_state
                    .map_err(|error| exact_context(error, "cold checkpoint Save proof state: "))?,
            )
        };
        #[cfg(debug_assertions)]
        if refreshed && std::env::var("CELL_REFERENCE_BUDGET_TRACE").as_deref() == Ok("1") {
            eprintln!("COLD_EXACT_STATE_BORROWED");
        }
        let proof_state = separate_proof_state.as_ref().unwrap_or(&current);
        if refreshed
            && restart.is_none()
            && head.phase == Phase::Ready
            && head.root_view.last_sequence == checkpoint.covered_sequence
            && frame.sequence == checkpoint.covered_sequence
            && domains
                .iter()
                .any(|adapter| adapter.supports_same_job_frozen_save_reuse())
            && let Some(proof) = frame.save.as_ref().filter(|proof| proof.tail.is_empty())
        {
            // A real zero-tail Ready HEAD can supply just the Frozen rule
            // fence. This audit is never offered to ordinary WAL/saved reuse.
            frozen_only_audit = match (proof.history, &proof.checkpoint_entry) {
                (SavePolicy::Preserve, None)
                    if entry_reuse::has_frozen_forward_cause(&current, domains, b)? =>
                {
                    ready_audit::ReadyAudit::new(storage, project, &original_head, domains, b)?
                }
                (SavePolicy::Checkpoint, Some(_)) => checkpoint_frozen_audit,
                _ => None,
            };
        }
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
                ready_audit.as_mut(),
                frozen_only_audit.as_ref(),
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
    if let Some(audit) = ready_audit.as_mut() {
        entry_reuse::record_ready_source_causes(audit, &current, domains, b)?;
    }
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
            let length = codec::object_length(storage, project, Role::WalFrame, digest, b).await?;
            next = Some(ObjectRef {
                role: Role::WalFrame,
                version: VERSION,
                project,
                digest,
                length,
            });
        }
        frames.push((reference, frame));
        sequence -= 1;
    }
    if frames
        .iter()
        .any(|(_, frame)| matches!(frame.kind, WalKind::Save))
    {
        // This Ready path uses the monotonic ordinary-WAL coverage union.
        // A Save frame in the tail retains its original independent path.
        ready_audit = None;
    }
    drop(seen);
    let mut state_ref = checkpoint.state.clone();
    let mut declared_cache = ByteVerifiedCache::default();
    // 反向链已完整检查，Vec 尾部是最旧帧；借用验收后 pop，仍严格从旧到新回放。
    // 不把拥有正文的 WalFrame 移进跨 await 的局部变量，避免放大 Future。
    while let Some((frame_ref, frame)) = frames.last() {
        require(frame.source == state_ref, "WAL exact source StateRoot")?;
        let prior = match frame.kind {
            WalKind::Execute | WalKind::Undo | WalKind::Redo | WalKind::ResultOnly => {
                Some((&current, frame))
            }
            WalKind::Save => None,
        };
        #[cfg(not(target_arch = "wasm32"))]
        let ready_before = ready_audit
            .as_ref()
            .map(|audit| (audit.counters(), b.remaining_allowance()));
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
            ready_audit.as_mut().filter(|audit| audit.active()),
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
            storage,
            project,
            frame_ref,
            frame,
            &current,
            &after,
            domains,
            ready_audit.is_some(),
            &mut b,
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
        #[cfg(not(target_arch = "wasm32"))]
        if std::env::var_os("CELL_REFERENCE_BUDGET_TRACE").as_deref()
            == Some(std::ffi::OsStr::new("1"))
            && let Some((counts, allowance)) = ready_before
            && let Some(audit) = &ready_audit
        {
            let hits = audit.counters();
            let delta = std::array::from_fn::<_, 6, _>(|index| hits[index] - counts[index]);
            let left = b.remaining_allowance();
            eprintln!(
                "READY_WAL sequence={} hits[entry,image,inventory,history_shape,history_tree,index]={delta:?} visits={} stage={} resident={} left={left:?}",
                frame.sequence,
                allowance.visits - left.visits,
                allowance.stage - left.stage,
                allowance.resident - left.resident
            );
        }
        if let Some(audit) = ready_audit.as_mut() {
            audit.finish_frame();
        }
        current = after;
        drop(frames.pop());
    }
    drop(frames);
    drop(declared_cache);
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
    let sealed_ready = if let Some(audit) = ready_audit.as_ref().filter(|audit| audit.used()) {
        let source = current
            .coverage
            .as_ref()
            .ok_or_else(|| invalid("Ready final coverage missing"))?
            .refs();
        let mut physical_refs = RequiredCollector::new(project, Some(source), b)?;
        // Checkpoint coverage includes the actual frozen N and Save after-state
        // obligations. Each ordinary audit_frame only adds to it; a tail Save
        // was excluded before carrying material.
        for reference in [
            &head.root_view.checkpoint,
            &head.root_view.published_commit,
            &published.catalog,
            &published.settings,
            &published.archive,
        ]
        .into_iter()
        .chain(published.folders.iter())
        {
            physical_refs.record_verified(reference, b)?;
        }
        physical_owners.collect_verified_refs(&mut physical_refs, b)?;
        for (_, fact) in &images.ledger.ledger_facts {
            if let Some(reference) = &fact.reference {
                physical_refs.record_verified(reference, b)?;
            }
        }
        let obligations = physical_refs.finish(b)?;
        audit
            .seal(
                storage,
                obligations.observed(),
                &original_head,
                domains,
                fence.as_ref(),
                b,
            )
            .await?;
        audit.verify_working_profiles(&current.state, domains, b)?;
        audit.verify_working_profiles(&physical, domains, b)?;
        if let Some(reuse) = &images.entry_reuse {
            reuse.finish_reuse_validation(&image_catalog, domains, b)?;
        }
        true
    } else {
        false
    };
    drop(images);
    // Do not lend a history-dependent root to the raw Full opener cache.
    reanchored_identities::restore(&mut current, ready_audit.as_ref(), domains, b)?;
    let clean_saved_entrypoint = if let Some(audit) = &saved_entrypoint_audit {
        CleanSavedEntrypointSource::capture(
            &current,
            &physical_selections,
            &physical,
            &published,
            &head.root_view.published_commit,
            &original_head,
            audit,
            b,
        )?
    } else {
        None
    };
    // Saved 已拥有自己的不可变 Arc，且最后一次当前规则复核已完成。
    // 验证期载体到此结束，避免与下方历史投影／运行态组装同时占用峰值。
    drop(image_catalog);
    drop(physical_owners);
    drop(current.resolved_images);
    drop(current.exact_profiles);
    drop(current.causes);
    drop(current.coverage);
    drop(current.required);
    drop(current.domain_registry);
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
        if !sealed_ready {
            require(
                codec::head_bytes(storage).await?.as_deref() == Some(original_head.as_slice()),
                "HEAD changed during cold validation",
            )?;
        }
        if let Some(audit) = &frozen_only_audit {
            audit.recheck_state_rules(b)?;
        }
        publication::ConfirmedHead {
            head: head.clone(),
            bytes: Arc::from(original_head),
        }
    };
    let projection = history::HistoryProjection::default();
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
    drop(projection_objects);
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
        clean_saved_entrypoint: clean_saved_entrypoint.filter(|proof| proof.rules_current()),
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
    #[cfg(not(target_arch = "wasm32"))]
    b.report_cold_open_success();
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

