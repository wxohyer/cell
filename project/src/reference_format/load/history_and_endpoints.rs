//! 历史树加载、目录读取与栈端点一致性校验模块：维护冷加载 Future 预算包装、权限校验与端点重放。

use super::*;

pub(super) async fn load_history<S: AsyncStorage>(
    images: &mut Images<'_, S>,
    reference: &ObjectRef,
    publication: &ObjectRef,
    limits: db::HistoryLimits,
    b: &mut Budget,
) -> Result<db::OperationHistory<crate::ProjectChangeSet>> {
    let root: HistoryRoot = codec::read(
        images.storage,
        reference,
        images.project,
        Role::HistoryRoot,
        b,
    )
    .await?;
    require(
        root.publication_context == *publication,
        "history current physical publication context",
    )?;
    images.ledger.ledger_history_root(reference, &root);
    let count = root
        .undo_count
        .checked_add(root.redo_count)
        .ok_or_else(|| budget("history count overflow"))?;
    require(
        count <= HISTORY_COUNT && root.charged_bytes <= HISTORY_BYTES,
        "history combined budget",
    )?;
    require(
        root.undo.is_some() == (root.undo_count > 0)
            && root.redo.is_some() == (root.redo_count > 0),
        "history exact empty heads",
    )?;
    if let Some(reuse) = images.entry_reuse.as_mut() {
        reuse.begin_ready_history(b)?;
    }
    let mut seen_nodes = BTreeSet::new();
    let mut seen_entries = BTreeSet::new();
    let a = if let Some(r) = root.undo {
        boxed_cold_state_future(b, |b| {
            history_walk::walk(images, r, b, &mut seen_nodes, &mut seen_entries)
        })?
        .await?
    } else {
        (0, 0, 0, None)
    };
    let c = if let Some(r) = root.redo {
        boxed_cold_state_future(b, |b| {
            history_walk::walk(images, r, b, &mut seen_nodes, &mut seen_entries)
        })?
        .await?
    } else {
        (0, 0, 0, None)
    };
    require(
        a.0 == root.undo_count
            && c.0 == root.redo_count
            && a.1.checked_add(c.1) == Some(root.charged_bytes),
        "history exact root totals",
    )?;
    require(
        count <= limits.max_operations() as u64 && root.charged_bytes <= limits.max_bytes() as u64,
        "caller history limits cannot silently trim recovered root",
    )?;
    db::OperationHistory::from_trees::<ProjectResourceState>(a.3, c.3, limits).map_err(io)
}


/// 容器只改变持有位置，不改变 validator、实际读取、来源或错误语义。
pub(super) fn boxed_cold_state_future<'a, F: std::future::Future>(
    b: &'a mut Budget,
    create: impl FnOnce(&'a mut Budget) -> F,
) -> Result<std::pin::Pin<Box<F>>> {
    const MAX_BYTES: u64 = 32 * 1024;
    let bytes = (std::mem::size_of::<F>() as u64)
        .checked_add(std::mem::size_of::<std::pin::Pin<Box<F>>>() as u64)
        .ok_or_else(|| budget("cold state future container size"))?;
    if bytes > MAX_BYTES {
        return Err(budget("cold state future container limit"));
    }
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    Ok(Box::pin(create(b)))
}

// Some 经实际 CAS 读取，None 仅产生规范的旧 seed 地址。
// 调用方只能将 Some 分支加入已验证字节库存。
pub(in super::super) async fn read_folders<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: Option<&ObjectRef>,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<(
    crate::history::reference_folders::DecodedFolderState,
    ObjectRef,
)> {
    read_folders_with_pending(storage, None, project, reference, catalog, b).await
}

pub(super) async fn read_folders_with_pending<S: AsyncStorage>(
    storage: &S,
    pending: Option<&ObjectBatch>,
    project: db::ProjectId,
    reference: Option<&ObjectRef>,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<(
    crate::history::reference_folders::DecodedFolderState,
    ObjectRef,
)> {
    let value = match reference {
        Some(reference) => {
            codec::read_with_pending(storage, pending, reference, project, Role::Folders, b).await?
        }
        None => crate::history::reference_folders::seed(catalog, b)?,
    };
    let state = crate::history::reference_folders::validate_state(&value, catalog, b)?;
    let effective = match reference {
        Some(reference) => reference.clone(),
        None => crate::history::reference_folders::computed_ref(project, &value, b)?,
    };
    Ok((state, effective))
}

// Legacy roots had a single immutable Settings identity. New roots always carry
// an explicit logical selection; callers additionally enforce chain continuity.
pub(super) fn selected_resource_catalog(root: &StateRoot) -> &ObjectRef {
    &root.selected_resource_catalog
}
pub(super) fn selected_settings(root: &StateRoot) -> &ObjectRef {
    root.selected_settings.as_ref().unwrap_or(&root.settings)
}
// Historical Settings sources retain all immutable project structure. Save can
// only append revisions and change selected pins/times; it cannot license an old
// effect to invent permissions, owners, paths, or rewrite existing revision data.
pub(super) fn verify_settings_catalog_source(
    old: &db::ResourceCatalog,
    current: &db::ResourceCatalog,
) -> Result<()> {
    require(
        old.schema_version == current.schema_version
            && old.project_id == current.project_id
            && old.project_manifest_hash == current.project_manifest_hash
            && old.created_at == current.created_at
            && old.updated_at <= current.updated_at
            && old.checkpoints == current.checkpoints
            && old.policies == current.policies
            && old.assets.len() <= MAX_ACTIVE_AUTHORS
            && current.assets.len() <= MAX_ACTIVE_AUTHORS
            && current
                .assets
                .len()
                .checked_add(current.retired_assets.len())
                .is_some_and(|n| n <= MAX_KNOWN_RESOURCE_IDENTITIES)
            && old
                .revisions
                .iter()
                .all(|(id, value)| current.revisions.get(id) == Some(value)),
        "original Catalog immutable known identity/revision lineage",
    )?;
    for (id, value) in old.assets.iter().chain(&old.retired_assets) {
        let actual = current
            .assets
            .get(id)
            .or_else(|| current.retired_assets.get(id))
            .ok_or_else(|| invalid("original known owner identity removed"))?;
        require(
            value.id == *id
                && actual.id == *id
                && value.kind == actual.kind
                && value.created_at == actual.created_at,
            "original static owner identity changed",
        )?;
    }
    Ok(())
}
pub(super) fn charge_settings_candidate(catalog: &ObjectRef, b: &mut Budget) -> Result<()> {
    let bytes = catalog
        .length
        .checked_mul(4)
        .ok_or_else(|| budget("Settings candidate size"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}
pub(super) fn authorize_entry(
    state: &ProjectResourceState,
    principal: &cell_permission::PrincipalContext,
    entry: &crate::ProjectChangeSet,
    undo: bool,
) -> Result<()> {
    authorize_entry_catalog(&state.catalog, principal, entry, undo)
}
pub(super) fn authorize_entry_catalog(
    catalog: &db::ResourceCatalog,
    principal: &cell_permission::PrincipalContext,
    entry: &crate::ProjectChangeSet,
    undo: bool,
) -> Result<()> {
    for required in entry.authorization_requirements(undo) {
        require(
            catalog
                .policies
                .authorize(cell_permission::AuthorizationRequest::new(
                    principal,
                    &required.capability,
                    &required.scope,
                ))
                .is_allowed(),
            "Settings/history authorization",
        )?;
    }
    Ok(())
}

pub(super) async fn validate_stack_endpoints<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    value: &ValidatedState,
    b: &mut Budget,
) -> Result<()> {
    let token = crate::history::reference_resources::resource_projection_token(
        value.catalog_value.as_ref(),
        b,
    )?;
    let mut paths = AssetPathsReplay::new(
        token,
        value.selected_resource_catalog_ref.clone(),
        value.root.archive.clone(),
        value.root.selected_archive.clone(),
    );
    paths.register(&value.root.catalog, value.catalog_value.as_ref(), b)?;
    paths.register(
        &value.selected_resource_catalog_ref,
        value.selected_resource_catalog_value.as_ref(),
        b,
    )?;
    for entry in value.history.iter_undo().chain(value.history.iter_redo()) {
        paths
            .read_effect(
                storage,
                &ObjectBatch::default(),
                project,
                &entry
                    .reference_entry()
                    .ok_or_else(|| invalid("history path effect missing"))?
                    .effect,
                b,
            )
            .await?;
    }
    fn walk<'a>(
        mut owners: BTreeMap<AssetId, AuthorOwner>,
        mut settings: ObjectRef,
        mut folders: ObjectRef,
        mut archive: ObjectRef,
        paths: &AssetPathsReplay,
        mut path_token: BlobId,
        entries: impl Iterator<Item = &'a crate::ProjectChangeSet>,
        undo: bool,
    ) -> Result<()> {
        for entry in entries {
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("history semantic evidence missing"))?
                .effect;
            match effect {
                Effect::ResourceTopology {
                    before,
                    after,
                    before_owners,
                    after_owners,
                    ..
                } => {
                    let (source, target, old, new) = if undo {
                        (after, before, after_owners, before_owners)
                    } else {
                        (before, after, before_owners, after_owners)
                    };
                    require(
                        path_token == paths.token(&source.catalog)?
                            && folders == source.folders
                            && archive == source.archive
                            && settings == source.settings
                            && owners.len() == old.len()
                            && old
                                .iter()
                                .all(|o| owners.get(&o.owner).is_some_and(|a| same_owner(o, a))),
                        "topology history complete semantic source",
                    )?;
                    owners = new.iter().map(|o| (o.owner, o.clone())).collect();
                    path_token = paths.token(&target.catalog)?;
                    folders = target.folders.clone();
                    archive = target.archive.clone();
                    settings = target.settings.clone();
                }
                Effect::AssetPaths {
                    before_catalog,
                    after_catalog,
                    before_folders,
                    after_folders,
                    before_archive,
                    before_settings,
                    ..
                } => {
                    let (old_folders, new_folders) = if undo {
                        (after_folders, before_folders)
                    } else {
                        (before_folders, after_folders)
                    };
                    require(
                        folders == *old_folders
                            && archive == *before_archive
                            && settings == *before_settings,
                        "joint path history full source context",
                    )?;
                    folders = new_folders.clone();
                    let (source, target) = if undo {
                        (after_catalog, before_catalog)
                    } else {
                        (before_catalog, after_catalog)
                    };
                    require(
                        path_token == paths.token(source)?,
                        "AssetPaths history semantic source",
                    )?;
                    path_token = paths.token(target)?;
                }
                Effect::Folders {
                    before,
                    after,
                    before_catalog,
                    before_archive,
                    before_settings,
                    ..
                } => {
                    require(
                        archive == *before_archive && settings == *before_settings,
                        "Folders history original Archive/Settings",
                    )?;
                    require(
                        path_token == paths.token(before_catalog)?,
                        "Folders history original asset path context",
                    )?;
                    let (source, target) = if undo {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    require(
                        folders == *source,
                        "Folders history exact semantic endpoint",
                    )?;
                    folders = target.clone();
                }
                Effect::Settings {
                    before,
                    after,
                    before_catalog,
                    before_folders,
                    before_archive,
                    ..
                } => {
                    require(
                        archive == *before_archive,
                        "Settings history original Archive",
                    )?;
                    require(
                        folders == *before_folders && path_token == paths.token(before_catalog)?,
                        "Settings history original folder/path context",
                    )?;
                    let (source, target) = if undo {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    require(
                        settings == *source,
                        "Settings history exact semantic endpoint",
                    )?;
                    settings = target.clone();
                }
                Effect::Domain {
                    owner,
                    before,
                    after,
                    before_revision,
                    after_revision,
                    ..
                }
                | Effect::DomainFull {
                    owner,
                    before,
                    after,
                    before_revision,
                    after_revision,
                    ..
                } => {
                    let (source, target, source_revision, target_revision) = if undo {
                        (after, before, after_revision, before_revision)
                    } else {
                        (before, after, before_revision, after_revision)
                    };
                    let slot = owners
                        .get_mut(owner)
                        .ok_or_else(|| invalid("history endpoint owner"))?;
                    require(
                        slot.image == *source && slot.revision == *source_revision,
                        "history path does not reach current semantic endpoint",
                    )?;
                    slot.image = *target;
                    slot.revision = *target_revision;
                }
                Effect::SavedSelection {
                    owners: selected,
                    settings: settings_edge,
                    folders: folders_edge,
                    resource_catalog: paths_edge,
                    archive: archive_edge,
                    ..
                } => {
                    if let Some(edge) = archive_edge {
                        require(
                            archive == edge.after,
                            "Saved history Archive author endpoint",
                        )?;
                    }
                    if let Some(edge) = paths_edge {
                        require(
                            path_token == paths.token(&edge.after)?,
                            "Saved history path endpoint",
                        )?;
                    }
                    if let Some(edge) = folders_edge {
                        require(
                            folders == edge.after,
                            "Folders Saved history semantic endpoint",
                        )?;
                    }
                    if let Some(edge) = settings_edge {
                        require(
                            settings == edge.after,
                            "Settings Saved history semantic endpoint",
                        )?;
                    }
                    for edge in selected {
                        if let Some(after) = &edge.after {
                            if let Some(owner) = owners.get(&edge.owner) {
                                require(
                                    owner.image == after.image
                                        && owner.revision == after.author_revision,
                                    "Saved history active body endpoint",
                                )?;
                            } else {
                                require(
                                    paths_edge.is_some(),
                                    "Saved history nonactive body needs inventory context",
                                )?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    walk(
        value.owners.clone(),
        value.root.settings.clone(),
        value.folders.clone(),
        value.root.archive.clone(),
        &paths,
        token,
        value.history.iter_undo().rev(),
        true,
    )?;
    walk(
        value.owners.clone(),
        value.root.settings.clone(),
        value.folders.clone(),
        value.root.archive.clone(),
        &paths,
        token,
        value.history.iter_redo().rev(),
        false,
    )
}
pub(super) fn history_entry_ids(
    history: &db::OperationHistory<crate::ProjectChangeSet>,
    undo: bool,
) -> Result<Vec<BlobId>> {
    let entries = if undo {
        history.iter_undo()
    } else {
        history.iter_redo()
    };
    entries
        .map(|e| {
            e.reference_entry()
                .map(|r| r.reference.digest)
                .ok_or_else(|| invalid("history projection source missing"))
        })
        .collect()
}
pub(super) fn same_owner(a: &AuthorOwner, b: &AuthorOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.revision == b.revision
        && a.auxiliary == b.auxiliary
        && a.pinned_content == b.pinned_content
}
pub(super) fn same_index(a: &IndexRoot, b: &IndexRoot) -> bool {
    a.tree == b.tree && a.count == b.count
}
pub(super) fn same_saved(a: &SavedOwner, b: &SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
