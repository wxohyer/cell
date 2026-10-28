//! 资源候选的唯一reference封装与当前SparseSaved解释；producer没有发布权。
use super::*;
use crate::reference_format as refs;
use db::{AssetId, ResourceCatalog};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn resource_image_id(
    project: db::ProjectId,
    cid: crate::ProjectCommandId,
    owner: AssetId,
    revision: u64,
    semantic: db::BlobId,
) -> refs::ImageId {
    cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
        "resource-image/1/{}/{}/{}/{}",
        cid, owner, revision, semantic
    ))
}

/// 原资源命令逻辑身份的纯复算；writer与cold均使用原request及确切before Catalog。
/// 不接受wire logical_id作为输入，也不分配作者/资产身份。Copy沿正式copier自己的ID合同。
pub(crate) fn resource_change_id(
    project: db::ProjectId,
    request: &ProjectSessionEditRequest,
    before_catalog: &refs::ObjectRef,
    b: &mut refs::Budget,
) -> Result<db::ChangeSetId, ProjectCommandError> {
    before_catalog.check(project, refs::Role::Catalog)?;
    let binding = refs::author_binding(request, b)?;
    Ok(
        cell_id::NamespacedIdGenerator::new(project.into_raw()).derive(format!(
            "resource-topology/1/{}/{}/{}",
            request.command.command_id, binding, before_catalog.digest
        )),
    )
}

pub(crate) fn reference_create_asset_id(cid: crate::ProjectCommandId) -> AssetId {
    cell_id::NamespacedIdGenerator::new(*cid.as_raw()).derive("reference/create/asset/0")
}

/// 只投影业务metadata/活动成员；保source的权限、版本库和发布时间。
pub(crate) fn project_resource_metadata(
    source: &ResourceCatalog,
    selected: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
    refs::require(
        source.project_id == selected.project_id,
        "resource metadata project",
    )?;
    super::reference_settings::reserve_catalog_copy(source, 1, b)?;
    super::reference_settings::reserve_catalog_copy(selected, 1, b)?;
    let mut result = source.clone();
    let mut active = BTreeMap::new();
    for (&id, business) in &selected.assets {
        let known = source
            .assets
            .get(&id)
            .or_else(|| source.retired_assets.get(&id))
            .ok_or_else(|| refs::invalid("selected resource identity unknown"))?;
        refs::require(
            known.id == id
                && known.kind == business.kind
                && known.created_at == business.created_at,
            "selected resource static identity",
        )?;
        let mut record = known.clone();
        record.path = business.path.clone();
        record.display_name = business.display_name.clone();
        record.tags = business.tags.clone();
        active.insert(id, record);
    }
    for (&id, old) in &result.assets {
        if !active.contains_key(&id) {
            result
                .retired_assets
                .entry(id)
                .or_insert_with(|| old.clone());
        }
    }
    result
        .retired_assets
        .retain(|id, _| !active.contains_key(id));
    result.assets = active;
    db::validate_catalog(&result).map_err(|e| refs::invalid(e.to_string()))?;
    Ok(Arc::new(result))
}

/// 仅在调用方以原request/frozen allocation验证candidate之后调用；不自行授新身份信用。
pub(crate) fn raw_resource_candidate(
    source: &ResourceCatalog,
    candidate: &ProjectResourceState,
    b: &mut refs::Budget,
) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
    super::reference_settings::reserve_catalog_copy(source, 1, b)?;
    super::reference_settings::reserve_catalog_copy(&candidate.catalog, 1, b)?;
    let mut known = source.clone();
    for (&id, record) in candidate
        .catalog
        .assets
        .iter()
        .chain(candidate.catalog.retired_assets.iter())
    {
        if let Some(old) = known
            .assets
            .get(&id)
            .or_else(|| known.retired_assets.get(&id))
        {
            refs::require(
                old.id == record.id
                    && old.kind == record.kind
                    && old.created_at == record.created_at,
                "frozen resource identity changed",
            )?;
        } else {
            let mut retained = record.clone();
            retained.current_revision = None;
            known.retired_assets.insert(id, retained);
        }
    }
    for (&id, record) in &candidate.catalog.revisions {
        if known.revisions.get(&id).is_some_and(|old| old != record) {
            return Err(refs::invalid("immutable resource library record changed"));
        }
        known.revisions.entry(id).or_insert_with(|| record.clone());
    }
    known.updated_at = known.updated_at.max(candidate.catalog.updated_at);
    project_resource_metadata(&known, &candidate.catalog, b)
}

pub(crate) fn same_resource_metadata(a: &ResourceCatalog, b: &ResourceCatalog) -> bool {
    a.project_id == b.project_id
        && a.assets.len() == b.assets.len()
        && a.assets.iter().all(|(id, a)| {
            b.assets.get(id).is_some_and(|b| {
                a.id == b.id
                    && a.kind == b.kind
                    && a.path == b.path
                    && a.display_name == b.display_name
                    && a.tags == b.tags
                    && a.created_at == b.created_at
            })
        })
}

pub(crate) fn resource_projection_token(
    catalog: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<db::BlobId, ProjectCommandError> {
    super::reference_settings::reserve_catalog_copy(catalog, 1, b)?;
    let values: Vec<_> = catalog
        .assets
        .values()
        .map(|a| {
            (
                &a.id,
                &a.kind,
                &a.path,
                &a.display_name,
                &a.tags,
                &a.created_at,
            )
        })
        .collect();
    let bytes = refs::encode(&values, refs::DATA_BYTES, b)?;
    b.work(bytes.len() as u64)?;
    Ok(db::BlobId::for_bytes(&bytes))
}

/// known库的pin只解释当前SparseSaved；退休记录不保留历史重放偶然带入的pin。
/// Archive仍是删除时的原事实，此处不访问墓碑、正文或working copy。
pub(crate) fn normalize_known_pins_from_sparse(
    catalog: &mut ResourceCatalog,
    saved: &BTreeMap<AssetId, refs::SavedOwner>,
) -> Result<(), ProjectCommandError> {
    refs::require(
        saved.len() <= 2
            && catalog
                .assets
                .len()
                .checked_add(catalog.retired_assets.len())
                .is_some_and(|n| n <= 2048),
        "known resource/sparse saved count",
    )?;
    // 先完整核对选择的真实版本库与owner，再改派生字段。
    for (&id, selection) in saved {
        let asset = catalog
            .assets
            .get(&id)
            .or_else(|| catalog.retired_assets.get(&id))
            .ok_or_else(|| refs::invalid("sparse Saved known owner missing"))?;
        let record = catalog
            .revisions
            .get(&selection.revision)
            .ok_or_else(|| refs::invalid("sparse Saved revision missing"))?;
        refs::require(
            asset.id == id
                && selection.owner == id
                && record.id == selection.revision
                && record.asset_id == id,
            "sparse Saved known revision/owner",
        )?;
    }
    for (id, asset) in catalog.assets.iter_mut().chain(&mut catalog.retired_assets) {
        let selection = saved.get(id);
        asset.current_revision = selection.map(|s| s.revision);
        if let Some(selection) = selection {
            asset.updated_at = asset.updated_at.max(selection.updated_at);
        }
    }
    Ok(())
}

pub(crate) fn normalize_active_from_sparse(
    state: &mut ProjectResourceState,
    owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    saved: &BTreeMap<AssetId, refs::SavedOwner>,
) -> Result<(), ProjectCommandError> {
    refs::require(
        owners.len() == state.catalog.assets.len() && owners.len() <= 2 && saved.len() <= 2,
        "active resource/sparse saved count",
    )?;
    normalize_known_pins_from_sparse(&mut state.catalog, saved)?;
    for &id in state.catalog.assets.keys() {
        let owner = owners
            .get(&id)
            .ok_or_else(|| refs::invalid("active resource author missing"))?;
        // 冷原source可省略无关active正文；仅实际present copy更新dirty，不造空正文。
        let copy = state.working_copies.get_mut(&id);
        if let Some(selection) = saved.get(&id) {
            if let Some(copy) = copy {
                refs::require(
                    copy.revision == owner.revision,
                    "active resource author revision",
                )?;
                copy.dirty = owner.image != selection.image;
            }
        } else {
            if let Some(copy) = copy {
                refs::require(
                    copy.revision == owner.revision,
                    "active resource author revision",
                )?;
                copy.dirty = true;
            }
        }
    }
    Ok(())
}

pub(crate) async fn rebuild_reference_topology<S: AsyncStorage>(
    storage: &S,
    pending: &refs::ObjectBatch,
    source: &ProjectResourceState,
    request: &ProjectCommandRequest,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    at: chrono::DateTime<chrono::Utc>,
    allocation: &Option<refs::ResourceAllocation>,
    change_id: db::ChangeSetId,
    expected_source_content: &[refs::ResourceContentProof],
    expected_output_content: &[refs::ResourceContentProof],
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    if !matches!(request.command, ProjectCommand::DuplicateAssets { .. }) {
        refs::require(
            expected_source_content.is_empty() && expected_output_content.is_empty(),
            "nonCopy cannot declare copy raw proofs",
        )?;
    }
    match &request.command {
        ProjectCommand::CreateAsset { .. } => {
            let expected = reference_create_asset_id(request.command_id);
            refs::require(
                matches!(allocation,Some(refs::ResourceAllocation::Create{asset}) if *asset==expected),
                "original Create allocation binding",
            )?;
            super::reference_asset_creation::prepare_reference_create(
                source, request, adapters, at, change_id, b,
            )
        }
        ProjectCommand::DeleteEntries { .. }
        | ProjectCommand::RestoreEntries { .. }
        | ProjectCommand::SetEntrypoint { .. } => {
            refs::require(allocation.is_none(), "lifecycle cannot allocate identities")?;
            super::reference_asset_lifecycle::prepare_reference_lifecycle(
                source, request, at, change_id, b,
            )
        }
        ProjectCommand::DuplicateAssets { .. } => {
            let package = super::reference_asset_copy::prepare_reference_copy(
                storage, source, request, adapters, pending, at, b,
            )
            .await?;
            for (actual, expected) in [
                (&package.source_contents, expected_source_content),
                (&package.output_contents, expected_output_content),
            ] {
                refs::require(
                    actual.len() == expected.len(),
                    "copy raw proof complete row count",
                )?;
                for (actual, expected) in actual.iter().zip(expected) {
                    expected
                        .content
                        .check(source.catalog.project_id, refs::Role::RawBody)?;
                    refs::require(
                        actual.owner == expected.owner
                            && actual.revision == expected.revision
                            && actual.content.blob == expected.content.digest
                            && actual.content.len == expected.content.length,
                        "copy raw proof exact actual row",
                    )?;
                }
            }
            let map = copy_allocation(&package.identity_map);
            refs::require(
                allocation_eq(allocation, &Some(map)),
                "original Copy complete identity map",
            )?;
            normalize_copy_proposal(source, package.proposal, b)
        }
        _ => Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "command has no resource topology producer",
        )),
    }
}

pub(crate) fn copy_allocation(map: &crate::ProjectDocumentIdentityMap) -> refs::ResourceAllocation {
    refs::ResourceAllocation::Copy {
        assets: map.assets.iter().map(|(a, b)| (*a, *b)).collect(),
        revisions: map.revisions.iter().map(|(a, b)| (*a, *b)).collect(),
    }
}
pub(crate) fn allocation_eq(
    a: &Option<refs::ResourceAllocation>,
    b: &Option<refs::ResourceAllocation>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (
            Some(refs::ResourceAllocation::Create { asset: a }),
            Some(refs::ResourceAllocation::Create { asset: b }),
        ) => a == b,
        (
            Some(refs::ResourceAllocation::Copy {
                assets: a,
                revisions: ar,
            }),
            Some(refs::ResourceAllocation::Copy {
                assets: b,
                revisions: br,
            }),
        ) => a == b && ar == br,
        _ => false,
    }
}

pub(crate) fn normalize_copy_proposal(
    source: &ProjectResourceState,
    proposal: ProjectChangeSet,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    super::reference_folders::reserve_state(source, 2, b)?;
    super::reference_settings::reserve_catalog_copy(&source.catalog, 2, b)?;
    let mut candidate = source.clone();
    use db::ReversibleOperation;
    proposal
        .clone()
        .apply(&mut candidate)
        .map_err(operation_error)?;
    let added: Vec<_> = candidate
        .catalog
        .assets
        .keys()
        .filter(|id| !source.catalog.assets.contains_key(id))
        .copied()
        .collect();
    let mut forward = Vec::new();
    let mut reverse = Vec::new();
    for owner in added {
        let record = candidate
            .catalog
            .assets
            .get_mut(&owner)
            .ok_or_else(|| refs::invalid("copied owner missing"))?;
        record.current_revision = None;
        let copy = candidate
            .working_copies
            .get_mut(&owner)
            .ok_or_else(|| refs::invalid("copied body missing"))?;
        copy.dirty = true;
        let mut entry = crate::transaction::asset_snapshot(candidate.catalog.project_id, record);
        entry.state = crate::ProjectEntryState::Dirty;
        reverse.push(ProjectChange::EntryRemoved {
            target: entry.key.clone(),
        });
        forward.push(ProjectChange::EntryCreated {
            entry: Box::new(entry),
        });
        forward.push(ProjectChange::WorkingCopyChanged {
            asset: owner,
            dirty: true,
        });
    }
    proposal.rebuild_resource_proposal(source, &candidate, forward, reverse)
}

/// 把同一不可变资源Diff解释成当前SparseSaved下的实际回执；不改Entry或原source证明。
/// 只读完整owner元数据表即可，冷来源不必为无关active B补造正文。
pub(crate) fn resource_transition_changes(
    changes: &[ProjectChange],
    before_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    after_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    saved: &BTreeMap<AssetId, refs::SavedOwner>,
    b: &mut refs::Budget,
) -> Result<Vec<ProjectChange>, ProjectCommandError> {
    refs::require(
        before_owners.len() <= 2 && after_owners.len() <= 2 && saved.len() <= 2,
        "resource Diff sparse context bound",
    )?;
    let bytes = refs::encode(changes, refs::DATA_BYTES, b)?;
    let upper = (bytes.len() as u64)
        .checked_mul(16)
        .and_then(|n| {
            n.checked_add(
                (changes.len() as u64).checked_mul(std::mem::size_of::<ProjectChange>() as u64)?,
            )
        })
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| refs::budget("resource Diff contextual clone"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)?;
    let dirty = |slot: &refs::AuthorOwner| {
        saved
            .get(&slot.owner)
            .is_none_or(|selection| selection.image != slot.image)
    };
    let mut result = Vec::with_capacity(changes.len() + after_owners.len());
    let mut reported = BTreeSet::new();
    for original in changes {
        let mut change = original.clone();
        match &mut change {
            ProjectChange::EntryCreated { entry } => {
                if let crate::ProjectEntryRef::Asset { id } = &entry.key {
                    let owner = after_owners.get(id).ok_or_else(|| {
                        refs::invalid("created entry is absent from contextual owner set")
                    })?;
                    entry.state = if dirty(owner) {
                        crate::ProjectEntryState::Dirty
                    } else {
                        crate::ProjectEntryState::Clean
                    };
                }
            }
            ProjectChange::WorkingCopyChanged { asset, dirty: flag } => {
                let Some(owner) = after_owners.get(asset) else {
                    continue;
                };
                *flag = dirty(owner);
                refs::require(
                    reported.insert(*asset),
                    "resource Diff repeats working-copy status",
                )?;
            }
            _ => {}
        }
        result.push(change);
    }
    for (id, owner) in after_owners {
        if before_owners.get(id) != Some(owner) && reported.insert(*id) {
            result.push(ProjectChange::WorkingCopyChanged {
                asset: *id,
                dirty: dirty(owner),
            });
        }
    }
    Ok(result)
}

pub(crate) fn finalize_reference_resource_change(
    source: &ProjectResourceState,
    proposal: ProjectChangeSet,
    before_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    after_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    source_saved: &BTreeMap<AssetId, refs::SavedOwner>,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    refs::require(
        proposal.reference_entry().is_none(),
        "resource finalizer cannot rewrite an immutable Entry",
    )?;
    super::reference_folders::reserve_state(source, 4, b)?;
    super::reference_settings::reserve_catalog_copy(&source.catalog, 4, b)?;
    let mut after = source.clone();
    use db::ReversibleOperation;
    proposal
        .clone()
        .apply(&mut after)
        .map_err(operation_error)?;
    normalize_active_from_sparse(&mut after, after_owners, source_saved)?;
    refs::require(
        before_owners.keys().eq(source.catalog.assets.keys())
            && after_owners.keys().eq(after.catalog.assets.keys()),
        "resource topology complete owner metadata",
    )?;
    let forward = resource_transition_changes(
        proposal.forward_changes(),
        before_owners,
        after_owners,
        source_saved,
        b,
    )?;
    let reverse = resource_transition_changes(
        proposal.reverse_changes(),
        after_owners,
        before_owners,
        source_saved,
        b,
    )?;
    let proposal = proposal.rebuild_resource_proposal(source, &after, forward, reverse)?;
    let mut bodies = Vec::new();
    let ids: BTreeSet<_> = before_owners
        .keys()
        .chain(after_owners.keys())
        .copied()
        .collect();
    for owner in ids {
        if before_owners.get(&owner) == after_owners.get(&owner) {
            continue;
        }
        bodies.push(crate::ProjectResourceBodyTransition {
            owner,
            before: source.working_copies.get(&owner).cloned(),
            after: after.working_copies.get(&owner).cloned(),
        });
    }
    let endpoint = |s: &ProjectResourceState| crate::ProjectResourceTopologyState {
        catalog: s.catalog.clone(),
        folders: s.folders.clone(),
        tombstones: s.tombstones.clone(),
        entrypoints: s.entrypoints.clone(),
    };
    proposal.with_resource_topology_operation(
        &source.catalog,
        crate::ProjectResourceOperation::ApplyResourceTopology {
            before: Box::new(endpoint(source)),
            after: Box::new(endpoint(&after)),
            bodies,
        },
    )
}

#[cfg(feature = "memory-first-authoring")]
pub(super) struct ResourceStage {
    pub change: ProjectChangeSet,
    pub candidate: ProjectResourceState,
    pub catalog: refs::ObjectRef,
    pub catalog_value: Arc<ResourceCatalog>,
    pub settings: refs::ObjectRef,
    pub settings_value: Arc<db::ProjectSettings>,
    pub folders: refs::ObjectRef,
    pub folders_value: Arc<refs::Folders>,
    pub archive: refs::ObjectRef,
    pub archive_value: Arc<refs::ResourceArchive>,
    pub author: refs::Index,
    pub images: refs::Index,
    pub owners: BTreeMap<AssetId, refs::AuthorOwner>,
    pub objects: refs::ObjectBatch,
    pub noop: bool,
}

pub(crate) fn is_topology_command(command: &ProjectCommand) -> bool {
    matches!(
        command,
        ProjectCommand::CreateAsset { .. }
            | ProjectCommand::DuplicateAssets { .. }
            | ProjectCommand::DeleteEntries { .. }
            | ProjectCommand::RestoreEntries { .. }
            | ProjectCommand::SetEntrypoint { .. }
    )
}

pub(crate) fn archive_from_state(
    state: &ProjectResourceState,
    owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    images: &refs::Index,
    previous: &refs::ResourceArchive,
    source_state: &ProjectResourceState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut refs::Budget,
) -> Result<refs::ResourceArchive, ProjectCommandError> {
    super::reference_folders::reserve_state(state, 2, b)?;
    let mut entries = Vec::new();
    for tomb in &state.tombstones {
        if let Some(old) = previous.entries.iter().find(|e| e.target == tomb.target) {
            let ids: BTreeSet<_> = tomb.assets.iter().copied().collect();
            let same = old.folders == tomb.folders
                && old.dependencies == tomb.dependencies
                && old.entrypoints == tomb.entrypoints
                && old.assets.iter().map(|a| a.id).collect::<BTreeSet<_>>() == ids
                && old.assets.iter().all(|record| {
                    state
                        .catalog
                        .retired_assets
                        .get(&record.id)
                        .is_some_and(|current| {
                            record.id == current.id
                                && record.kind == current.kind
                                && record.created_at == current.created_at
                                && record.path == current.path
                                && record.display_name == current.display_name
                                && record.tags == current.tags
                        })
                })
                && old.owners.len() == tomb.working_copies.len()
                && old.owners.iter().all(|owner| {
                    tomb.working_copies
                        .get(&owner.author.owner)
                        .is_some_and(|copy| {
                            copy.domain == owner.codec.domain
                                && copy.revision == owner.author.revision
                                && copy.dirty == owner.dirty_at_delete
                        })
                });
            refs::require(
                same,
                "unchanged archive semantic source differs from its verified exact-root cache",
            )?;
            let source_tomb = source_state
                .tombstone(&tomb.target)
                .ok_or_else(|| refs::invalid("existing archive lacks original source tombstone"))?;
            refs::require(
                tomb.working_copies.iter().all(|(id, copy)| {
                    source_tomb.working_copies.get(id).is_some_and(|source| {
                        copy.bytes.root_identity() == source.bytes.root_identity()
                            && copy.domain == source.domain
                            && copy.revision == source.revision
                    })
                }),
                "proposal changed existing archived body under unchanged metadata",
            )?;

            // 此缓存由原Archive完整typed/ref/codec/body核验绑定；不要把历史Delta对象换成index重锚Full。
            // SourceTask已重新核其真实旧谱系。这里只共享相同冻结metadata和原exact ImageRef。
            entries.push(old.clone());
            continue;
        }
        let mut records = Vec::new();
        for id in &tomb.assets {
            records.push(
                state
                    .catalog
                    .retired_assets
                    .get(id)
                    .ok_or_else(|| refs::invalid("archive record missing"))?
                    .clone(),
            );
        }
        records.sort_by_key(|a| a.id);
        let mut archived = Vec::new();
        for (&owner, copy) in &tomb.working_copies {
            let slot = owners
                .get(&owner)
                .cloned()
                .or_else(|| {
                    previous
                        .entries
                        .iter()
                        .flat_map(|e| &e.owners)
                        .find(|v| v.author.owner == owner && v.author.revision == copy.revision)
                        .map(|v| v.author.clone())
                })
                .ok_or_else(|| refs::invalid("archive image owner provenance missing"))?;
            refs::require(slot.revision == copy.revision, "archive author revision")?;
            let image = images
                .get(&slot.image.to_string(), b)?
                .ok_or_else(|| refs::invalid("archive exact image absent from index"))?
                .clone();
            let codec = refs::descriptor(refs::adapter(state, owner, domains)?.as_ref())?;
            archived.push(refs::ArchivedResourceOwner {
                author: slot,
                codec,
                image,
                dirty_at_delete: copy.dirty,
            });
        }
        archived.sort_by_key(|a| a.author.owner);
        entries.push(refs::ResourceArchiveEntry {
            target: tomb.target.clone(),
            folders: tomb.folders.clone(),
            assets: records,
            dependencies: tomb.dependencies.clone(),
            entrypoints: tomb.entrypoints.clone(),
            owners: archived,
        });
    }
    entries.sort_by(|a, b| a.target.cmp(&b.target));
    Ok(refs::ResourceArchive { entries })
}

#[cfg(feature = "memory-first-authoring")]
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) fn stage_reference_resource(
        &self,
        input: &super::reference_resource_prepare::ResourcePreparationInput,
        output: super::reference_resource_prepare::ResourceProposalOutput,
        b: &mut refs::Budget,
    ) -> Result<ResourceStage, ProjectCommandError> {
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("resource authority missing"))?;
        let original_proposal = output
            .proposal
            .ok_or_else(|| refs::invalid("topology materialization has no proposal"))?;
        self.authorize_change_set(&input.request.command.principal, &original_proposal, false)?;
        super::reference_folders::reserve_state(&input.source, 4, b)?;
        super::reference_settings::reserve_catalog_copy(&input.source.catalog, 4, b)?;
        let mut candidate = input.source.clone();
        use db::ReversibleOperation;
        original_proposal
            .clone()
            .apply(&mut candidate)
            .map_err(operation_error)?;
        refs::require(
            candidate.catalog.assets.len() <= 2
                && candidate
                    .catalog
                    .assets
                    .len()
                    .checked_add(candidate.catalog.retired_assets.len())
                    .is_some_and(|n| n <= 2048)
                && candidate.catalog.dependencies.is_empty(),
            "resource lifecycle inventory/profile",
        )?;
        let mut objects = refs::ObjectBatch::default();
        objects.merge_charged(&output.verified_sources, b)?;
        let mut images = runtime.images.clone();
        let mut author = refs::Index::default();
        let mut owners = BTreeMap::new();
        let mut proofs = BTreeMap::<(AssetId, refs::ImageId), refs::ResourceImageProof>::new();
        for (&owner, copy) in &mut candidate.working_copies {
            if !candidate.catalog.assets.contains_key(&owner) {
                return Err(refs::invalid("nonactive resource working copy"));
            }
            let reused = runtime
                .owners
                .get(&owner)
                .filter(|slot| {
                    input.source.working_copies.get(&owner).is_some_and(|old| {
                        old.bytes.root_identity() == copy.bytes.root_identity()
                            && old.revision == copy.revision
                    })
                })
                .cloned()
                .or_else(|| {
                    runtime
                        .archive_value
                        .entries
                        .iter()
                        .flat_map(|e| &e.owners)
                        .find(|old| {
                            old.author.owner == owner && old.author.revision == copy.revision
                        })
                        .map(|old| old.author.clone())
                });
            let slot = if let Some(slot) = reused {
                slot
            } else {
                let record = candidate
                    .catalog
                    .assets
                    .get(&owner)
                    .ok_or_else(|| refs::invalid("resource image record missing"))?;
                let adapter = self
                    .domain_adapters
                    .iter()
                    .find(|a| a.supports(&record.kind))
                    .ok_or_else(|| refs::invalid("resource adapter missing"))?;
                let codec = refs::descriptor(adapter.as_ref())?;
                let d = adapter
                    .persistence_descriptor()
                    .ok_or_else(|| refs::invalid("resource codec absent"))?;
                let bound = copy.bytes.size_upper_bound() as u64;
                refs::require(bound <= d.max_body_bytes, "resource full image input")?;
                let canonical_bound = match input.request.command.command {
                    ProjectCommand::CreateAsset { .. } => {
                        adapter.initial_document_size_upper_bound()
                    }
                    ProjectCommand::DuplicateAssets { .. } => {
                        adapter.duplicate_document_size_upper_bound(bound as usize)
                    }
                    _ => None,
                }
                .ok_or_else(|| {
                    refs::invalid("new Full image lacks bounded original factory/remap")
                })? as u64;
                refs::require(
                    canonical_bound > 0 && canonical_bound <= d.max_body_bytes,
                    "resource canonical controlled output bound",
                )?;
                let upper = canonical_bound
                    .checked_mul(16)
                    .and_then(|n| n.checked_add(bound.checked_mul(4)?))
                    .and_then(|n| n.checked_add(65536))
                    .ok_or_else(|| refs::budget("resource canonical admission"))?;
                b.work(upper)?;
                b.stage(upper)?;
                b.resident(upper)?;
                let original = copy.bytes.materialize(d.max_body_bytes as usize)?;
                let canonical = refs::canonical_author_content(adapter.as_ref(), owner, original)?;
                refs::require(
                    canonical.len() as u64 <= canonical_bound
                        && (canonical.capacity() as u64)
                            <= canonical_bound
                                .checked_mul(2)
                                .and_then(|n| n.checked_add(128))
                                .ok_or_else(|| {
                                    refs::budget("resource canonical vector capacity")
                                })?,
                    "resource canonical capacity",
                )?;
                let working = adapter
                    .open_working_state(owner, &canonical)?
                    .ok_or_else(|| refs::invalid("resource full typed state missing"))?;
                refs::require(
                    working.schema() == codec.working_schema
                        && working.referenced_assets().is_empty(),
                    "resource full codec/no-dependencies",
                )?;
                let body = objects.raw(runtime.project, Arc::from(canonical.as_slice()), b)?;
                let image_id = resource_image_id(
                    runtime.project,
                    input.request.command.command_id,
                    owner,
                    copy.revision,
                    body.digest,
                );
                let image = refs::Image {
                    author_revision: copy.revision,
                    id: image_id,
                    owner,
                    codec,
                    representation: refs::Representation::Full {
                        semantic_digest: body.digest,
                        body,
                    },
                };
                let reference = objects.put(runtime.project, refs::Role::Image, &image, b)?;
                objects.ledger_image(&reference, &image);
                images = images.put(image_id.to_string(), reference, b)?;
                copy.bytes = crate::ProjectDocumentBytes::with_baseline(working, canonical);
                refs::AuthorOwner {
                    owner,
                    image: image_id,
                    revision: copy.revision,
                }
            };
            let slot_ref = objects.put(runtime.project, refs::Role::AuthorOwner, &slot, b)?;
            author = author.put(owner.to_string(), slot_ref, b)?;
            owners.insert(owner, slot);
        }
        refs::require(
            owners.keys().eq(candidate.catalog.assets.keys()),
            "resource active resident owner set",
        )?;
        normalize_active_from_sparse(&mut candidate, &owners, &runtime.selections)?;
        let mut changed: BTreeSet<_> = runtime
            .owners
            .keys()
            .chain(owners.keys())
            .filter(|id| runtime.owners.get(id) != owners.get(id))
            .copied()
            .collect();
        if matches!(
            input.request.command.command,
            ProjectCommand::DeleteEntries { .. }
        ) && input
            .source
            .catalog
            .assets
            .keys()
            .any(|id| !candidate.catalog.assets.contains_key(id))
        {
            changed.extend(runtime.owners.keys().copied());
        }
        if let ProjectCommand::DuplicateAssets { assets, .. } = &input.request.command.command {
            changed.extend(assets.iter().copied());
        }
        if let ProjectCommand::SetEntrypoint {
            asset: Some(asset), ..
        } = &input.request.command.command
        {
            changed.insert(*asset);
        }
        for owner in changed {
            for slot in runtime
                .owners
                .get(&owner)
                .into_iter()
                .chain(owners.get(&owner))
            {
                let reference = images
                    .get(&slot.image.to_string(), b)?
                    .ok_or_else(|| refs::invalid("topology related image missing"))?
                    .clone();
                proofs.insert(
                    (owner, slot.image),
                    refs::ResourceImageProof {
                        owner,
                        image: slot.image,
                        reference,
                    },
                );
            }
        }
        // Canonical image installation is part of the SAME proposal; preserve every original copier/evidence field.
        let forward = original_proposal.forward_changes().to_vec();
        let reverse = original_proposal.reverse_changes().to_vec();
        let proposal = original_proposal.rebuild_resource_proposal(
            &input.source,
            &candidate,
            forward,
            reverse,
        )?;
        let mut change = finalize_reference_resource_change(
            &input.source,
            proposal,
            &runtime.owners,
            &owners,
            &runtime.selections,
            b,
        )?;
        let catalog_value = raw_resource_candidate(runtime.catalog_value.as_ref(), &candidate, b)?;
        let catalog = objects.put(
            runtime.project,
            refs::Role::Catalog,
            catalog_value.as_ref(),
            b,
        )?;
        let folder_value = super::reference_folders::from_state(&candidate, b)?;
        let folders = objects.put(runtime.project, refs::Role::Folders, &folder_value, b)?;
        let folders_value = Arc::new(folder_value);
        let mut archive_value = archive_from_state(
            &candidate,
            &runtime.owners,
            &images,
            runtime.archive_value.as_ref(),
            &input.source,
            &self.domain_adapters,
            b,
        )?;
        super::reference_resource_archive::validate_archive_metadata(
            &archive_value,
            &candidate.catalog,
            b,
        )?;
        let archive = objects.put(
            runtime.project,
            refs::Role::ResourceArchive,
            &archive_value,
            b,
        )?;
        objects.ledger_archive(&archive, &archive_value)?;
        let archive_value = Arc::new(archive_value);
        let settings_value = Arc::new(crate::settings::current_settings(&candidate));
        let settings = objects.put(
            runtime.project,
            refs::Role::Settings,
            settings_value.as_ref(),
            b,
        )?;
        let mut source_content = Vec::new();
        let mut output_content = Vec::new();
        if let Some(package) = &output.copy {
            for (rows, target) in [
                (&package.source_contents, &mut source_content),
                (&package.output_contents, &mut output_content),
            ] {
                for row in rows {
                    let bytes = output
                        .content_bytes
                        .get(&row.content.blob)
                        .ok_or_else(|| refs::invalid("copy exact materialized content missing"))?;
                    b.work(row.content.len)?;
                    b.stage(row.content.len)?;
                    b.resident(row.content.len)?;
                    let content = objects.raw(runtime.project, Arc::from(bytes.as_slice()), b)?;
                    refs::require(
                        content.digest == row.content.blob && content.length == row.content.len,
                        "copy actual content proof",
                    )?;
                    target.push(refs::ResourceContentProof {
                        owner: row.owner,
                        revision: row.revision,
                        content,
                    });
                }
            }
        }
        let effect = refs::Effect::ResourceTopology {
            before: input.roots.clone(),
            after: refs::ResourceMetadataRoots {
                catalog: catalog.clone(),
                folders: folders.clone(),
                archive: archive.clone(),
                settings: settings.clone(),
            },
            before_owners: runtime.owners.values().cloned().collect(),
            after_owners: owners.values().cloned().collect(),
            source: output.witness,
            images: proofs.into_values().collect(),
            source_content,
            output_content,
            at: input.at,
            allocation: output.allocation,
            forward_diff: objects.put(
                runtime.project,
                refs::Role::Diff,
                &change.forward_changes(),
                b,
            )?,
            reverse_diff: objects.put(
                runtime.project,
                refs::Role::Diff,
                &change.reverse_changes(),
                b,
            )?,
        };
        change = change.with_fresh_entry_producer(
            crate::entry_origin::EntryProducer::from_validated_request(
                runtime.project,
                &input.request.command,
                crate::entry_origin::ProducerKind::SessionCommand,
                Some(input.request.expected.into()),
            ),
        )?;
        let original = objects.put(
            runtime.project,
            refs::Role::Request,
            &refs::RequestDataBorrowed::Author {
                value: &input.request,
            },
            b,
        )?;
        let effect_ref = objects.put(runtime.project, refs::Role::Effect, &effect, b)?;
        let wire = refs::Entry {
            logical_id: change.id,
            label: change.label.clone(),
            origin: refs::Origin::Single {
                request: original.clone(),
            },
            effect: effect_ref,
            forward_requirements: change.authorization_requirements(false).to_vec(),
            reverse_requirements: change.authorization_requirements(true).to_vec(),
            charge: change.estimated_bytes() as u64,
        };
        let stored = objects.put(runtime.project, refs::Role::HistoryEntry, &wire, b)?;
        objects.ledger_entry(&stored, &wire, &effect);
        change = change
            .with_reference_entry(refs::StoredEntry {
                reference: stored,
                effect,
                request: original,
            })
            .with_asset_path_catalogs(
                (runtime.catalog.clone(), runtime.catalog_value.clone()),
                (catalog.clone(), catalog_value.clone()),
                b,
            )?
            .with_resource_archives(
                (runtime.archive.clone(), runtime.archive_value.clone()),
                (archive.clone(), archive_value.clone()),
                b,
            )?
            .with_resource_folders(
                (runtime.folders_ref.clone(), runtime.folders_value.clone()),
                (folders.clone(), folders_value.clone()),
                b,
            )?
            .with_resource_settings(
                (runtime.settings.clone(), runtime.settings_value.clone()),
                (settings.clone(), settings_value.clone()),
                b,
            )?;
        Ok(ResourceStage {
            change,
            candidate,
            catalog,
            catalog_value,
            settings,
            settings_value,
            folders,
            folders_value,
            archive,
            archive_value,
            author,
            images,
            owners,
            objects,
            noop: false,
        })
    }
}
