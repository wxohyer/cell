//! 当前 StateRoot 的完整恢复：依次验证元数据、作者／Saved、历史和回执。
//! prior 只借用同一 cold open 内已验证的来源；当前规则和物料鲜读仍在原位置执行。
//! 本模块沿用父模块的受控 Future 容器，不增加异步包装或改变遍历顺序。
use super::*;

pub(super) async fn state<S: AsyncStorage>(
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
            None,
            b,
        )
    })?
    .await
}
// N retains prior=None and its own coverage/Saved/ledger. The private Save seam
// may additionally lend exact closed Images/Entries; all materials stay fresh.
pub(super) async fn state_for_save_diff_loan<S: AsyncStorage>(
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
            frozen_source.map(entry_reuse::SaveReuseSource::Frozen),
            None,
            b,
        )
    })?
    .await
}
pub(super) async fn state_for_checkpoint_save_proof<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    source: &entry_reuse::CheckpointSaveProofSource<'_>,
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
            None,
            Some(entry_reuse::SaveReuseSource::Checkpoint(source)),
            None,
            b,
        )
    })?
    .await
}
pub(super) async fn state_with_prior<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    prior: Option<(&ValidatedState, &WalFrame)>,
    diff_source: Option<&ValidatedState>,
    save_source: Option<entry_reuse::SaveReuseSource<'_>>,
    mut ready: Option<&mut ready_audit::ReadyAudit>,
    b: &mut Budget,
) -> Result<ValidatedState> {
    if let Some(audit) = &ready {
        audit.check(storage, project, b)?;
    }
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
        if let (Some(audit), Some((before, _))) = (ready.as_deref_mut(), prior)
            && before.selected_resource_catalog_ref == selected_resource_catalog_ref
            && before.root.catalog == root.catalog
            && before
                .coverage
                .as_ref()
                .ok_or_else(|| invalid("Ready selected catalog source missing"))?
                .refs()
                .contains_exact(&selected_resource_catalog_ref, b)?
        {
            verify_settings_catalog_source(
                before.selected_resource_catalog_value.as_ref(),
                &catalog,
            )?;
            audit.mark_used();
            before.selected_resource_catalog_value.clone()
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
        }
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
        Index::load_collect_ready(
            storage,
            &root.author,
            project,
            &mut required,
            ready.as_deref_mut().map(|audit| &mut audit.indexes),
            b,
        )
        .await?
    };
    let saved = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.saved, &root.saved))
    {
        before.saved.clone()
    } else {
        Index::load_collect_ready(
            storage,
            &root.saved,
            project,
            &mut required,
            ready.as_deref_mut().map(|audit| &mut audit.indexes),
            b,
        )
        .await?
    };
    let image_index = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.images, &root.images))
    {
        before.images.clone()
    } else {
        Index::load_collect_ready(
            storage,
            &root.images,
            project,
            &mut required,
            ready.as_deref_mut().map(|audit| &mut audit.indexes),
            b,
        )
        .await?
    };
    let results = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.results, &root.results))
    {
        before.results.clone()
    } else {
        Index::load_collect_ready(
            storage,
            &root.results,
            project,
            &mut required,
            ready.as_deref_mut().map(|audit| &mut audit.indexes),
            b,
        )
        .await?
    };
    if let Some((before, frame)) = prior {
        require(
            Some(before.result_facts.len()) == usize::try_from(before.results.len()).ok(),
            "verified receipt carrier coverage",
        )?;
        if ready.is_some() {
            results_delta::verify_ready_append(
                &before.results,
                &results,
                &frame.command_id.to_string(),
                &frame.terminal,
                Role::TerminalResult,
                b,
            )?;
        } else {
            results_delta::verify_result_append(
                &before.results,
                &results,
                &frame.command_id.to_string(),
                &frame.terminal,
                b,
            )?;
        }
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
        Some((before, frame)) => {
            let mut reuse = entry_reuse::EntryReuse::new_for_state(
                before,
                frame,
                &root,
                publication,
                generation,
                domains,
                &image_index,
                ready.is_some(),
                b,
            )?;
            if let (Some(reuse), Some(audit)) = (reuse.as_mut(), ready) {
                reuse.enable_ready(audit, frame, b)?;
            }
            reuse
        }
        None => match save_source {
            Some(entry_reuse::SaveReuseSource::Frozen(source)) => {
                entry_reuse::EntryReuse::for_frozen_save(
                    source,
                    reference,
                    &root,
                    &domain_catalog,
                    publication,
                    generation,
                    domains,
                    &image_index,
                    b,
                )?
            }
            Some(entry_reuse::SaveReuseSource::Checkpoint(source)) => {
                entry_reuse::EntryReuse::for_checkpoint_save_proof(
                    source,
                    reference,
                    &root,
                    &domain_catalog,
                    publication,
                    generation,
                    domains,
                    &image_index,
                    b,
                )?
            }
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
    let carry_inventory = if let Some(reuse) = images.entry_reuse.as_mut() {
        reuse.begin_ready_inventory(&root.catalog, &root.images, b)?
    } else {
        false
    };
    if !carry_inventory {
        for (key, reference) in image_index.entries(b)? {
            images
                .verify_declared_image(key, reference, &author_state.catalog, b)
                .await?;
        }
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
    // 历史 baseline 已保留完整 ObjectRef；这些临时目录与 Saved 正文不再参与读取。
    // entry_reuse 留到全部回执 I/O 后复核当前规则；ledger／exact／resolved 留给下方验收。
    drop(physical_slots);
    drop(physical_catalog);
    drop(selected_layer);
    drop(images.saved);
    drop(images.catalogs);
    drop(images.descriptor_roots);
    drop(images.retained_images);
    // 完整当前图与领域事实已在上方重新验证。普通相接WAL只复用前一份
    // 已验证账本的不可变map；相同fact不再path-copy，新的root闭包仍精确增减。
    let empty_history = HistoryLedger::default();
    let history_ledger = prior
        .map(|(before, _)| &before.history_ledger)
        .unwrap_or(&empty_history)
        .transition(
            project,
            images.ledger.borrowed_ledger_plan(b)?,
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
        let retained = if let Some(reuse) = images.entry_reuse.as_mut() {
            reuse.retained_terminal_fact(key, reference, b)?
        } else {
            None
        };
        let terminal = if let Some(terminal) = retained {
            codec::read_raw(storage, reference, project, Role::TerminalResult, b).await?;
            terminal
        } else {
            let terminal: TerminalResult =
                codec::read(storage, reference, project, Role::TerminalResult, b).await?;
            // The original owning decode moves into an Arc; only its exact
            // new header/layout is allocated in addition to that decode.
            let metadata = (std::mem::size_of::<TerminalResult>()
                + 2 * std::mem::size_of::<std::sync::atomic::AtomicUsize>()
                + std::mem::align_of::<TerminalResult>()
                - 1) as u64;
            b.work(metadata)?;
            b.stage(metadata)?;
            b.resident(metadata)?;
            Arc::new(terminal)
        };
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
        result_facts.push(terminal.clone());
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
        match (request, terminal.outcome.clone()) {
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
                            history: terminal.history_summary.clone(),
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
                                    history: terminal.history_summary.clone(),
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
