//! 参考资源的拷贝分配校验、状态迁移变更生成、阶段封装与归档构建。

use super::*;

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
            Some(refs::ResourceAllocation::Import { manifest: a }),
            Some(refs::ResourceAllocation::Import { manifest: b }),
        ) => a == b,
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
    super::super::reference_folders::reserve_state(source, 2, b)?;
    super::super::reference_settings::reserve_catalog_copy(&source.catalog, 2, b)?;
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
        before_owners.len() <= refs::MAX_ACTIVE_AUTHORS
            && after_owners.len() <= refs::MAX_ACTIVE_AUTHORS
            && saved.len() <= refs::MAX_ACTIVE_AUTHORS,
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
    finalize_resource_change_inner(
        source,
        proposal,
        None,
        before_owners,
        after_owners,
        source_saved,
        b,
    )
}

/// Cold 原 producer 已重建、规范化并核验完整 candidate；把原有 rebuild + finalizer
/// 连在同一所有权边界，不再 clone/apply 一次相同状态。不接收 wire after 作为事实。
pub(crate) fn rebuild_and_finalize_owned_candidate(
    source: &ProjectResourceState,
    proposal: ProjectChangeSet,
    candidate: ProjectResourceState,
    before_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    after_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    source_saved: &BTreeMap<AssetId, refs::SavedOwner>,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    require_partial_resource_proposal(&proposal)?;
    finalize_resource_change_inner(
        source,
        proposal,
        Some(candidate),
        before_owners,
        after_owners,
        source_saved,
        b,
    )
}

pub(super) fn require_partial_resource_proposal(
    proposal: &ProjectChangeSet,
) -> Result<(), ProjectCommandError> {
    refs::require(
        proposal.reference_entry().is_none(),
        "resource finalizer cannot rewrite an immutable Entry",
    )?;
    refs::require(
        !proposal.operations().iter().any(|operation| {
            matches!(
                operation,
                crate::ProjectResourceOperation::ApplyResourceTopology { .. }
            )
        }),
        "resource finalizer expects the original partial proposal",
    )
}

pub(super) fn finalize_resource_change_inner(
    source: &ProjectResourceState,
    proposal: ProjectChangeSet,
    owned_after: Option<ProjectResourceState>,
    before_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    after_owners: &BTreeMap<AssetId, refs::AuthorOwner>,
    source_saved: &BTreeMap<AssetId, refs::SavedOwner>,
    b: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    require_partial_resource_proposal(&proposal)?;
    let reused_after = u64::from(owned_after.is_some());
    let closed_records = proposal.operations().iter().all(|operation| {
        matches!(
            operation,
            crate::ProjectResourceOperation::SetAsset { .. }
                | crate::ProjectResourceOperation::SetRetiredAsset { .. }
                | crate::ProjectResourceOperation::SetWorkingCopy { .. }
                | crate::ProjectResourceOperation::SetTombstone { .. }
                | crate::ProjectResourceOperation::SetFolder { .. }
                | crate::ProjectResourceOperation::SetEntrypoint { .. }
                | crate::ProjectResourceOperation::SetCatalogUpdatedAt { .. }
        )
    });
    // after 的末端快照直接移入，取消原来第四份完整 metadata/Catalog clone。
    super::super::reference_folders::reserve_state(source, 3 - reused_after, b)?;
    if closed_records {
        // live 两份真实完整 Catalog：source.clone 形成 after、Before endpoint。
        // cold 已拥有 after，仅保留 Before endpoint；原 candidate 的两份费用仍由调用方支付。
        // partial proposal/COW/from_states/EntrySnapshot 的实际记录字段另外预付，
        // 不能把未复制的整个 immutable revision/policy 库重复计入。
        super::super::reference_settings::reserve_catalog_copy(&source.catalog, 2 - reused_after, b)?;
        // 四次借用比较/lookup 的 work 也在上方完整 source JSON×16 原生预留内；
        // 未变字段受 source 编码覆盖，changed 更长字段由下方 partial×4 另行覆盖。
        for (retired, after) in [(false, false), (false, true), (true, false), (true, true)] {
            if let Some(candidate) = &owned_after {
                // rebuild 尚未分配 operation payload。直接遍历同 from_states 的实际
                // before/after 差异，先为包括 sparse pin 规范化在内的全部改动记录付费。
                let (before, target) = if retired {
                    (
                        &source.catalog.retired_assets,
                        &candidate.catalog.retired_assets,
                    )
                } else {
                    (&source.catalog.assets, &candidate.catalog.assets)
                };
                if after {
                    reserve_asset_record_payload_copies(
                        target.iter().filter_map(|(id, value)| {
                            (before.get(id) != Some(value)).then_some(value)
                        }),
                        4,
                        b,
                    )?;
                } else {
                    reserve_asset_record_payload_copies(
                        before.iter().filter_map(|(id, value)| {
                            (target.get(id) != Some(value)).then_some(value)
                        }),
                        4,
                        b,
                    )?;
                }
                continue;
            }
            let records = proposal
                .operations()
                .iter()
                .filter_map(|operation| match operation {
                    crate::ProjectResourceOperation::SetAsset {
                        before,
                        after: target,
                        ..
                    } if !retired => {
                        if after {
                            target.as_deref()
                        } else {
                            before.as_deref()
                        }
                    }
                    crate::ProjectResourceOperation::SetRetiredAsset {
                        before,
                        after: target,
                        ..
                    } if retired => {
                        if after {
                            target.as_deref()
                        } else {
                            before.as_deref()
                        }
                    }
                    _ => None,
                });
            reserve_asset_record_payload_copies(records, 4, b)?;
        }
    } else {
        // 带其它完整记录的 Copier 仍保守保留旧费用，未用闭合记录假设降费。
        super::super::reference_settings::reserve_catalog_copy(&source.catalog, 3 - reused_after, b)?;
    }
    // 所有 operation/Diff payload 的预算均在本次 rebuild 分配之前完成。
    let proposal = if let Some(candidate) = &owned_after {
        let forward = proposal.forward_changes().to_vec();
        let reverse = proposal.reverse_changes().to_vec();
        proposal.rebuild_resource_proposal(source, candidate, forward, reverse)?
    } else {
        proposal
    };
    let mut after = match owned_after {
        Some(after) => after,
        None => {
            let mut after = source.clone();
            use db::ReversibleOperation;
            proposal
                .clone()
                .apply(&mut after)
                .map_err(operation_error)?;
            after
        }
    };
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
            after: Box::new(into_resource_topology_endpoint(after)),
            bodies,
        },
    )
}

/// 所有已确认 body transition 已在调用前捕获；endpoint 本身只拥有这四个 metadata 字段。
/// 已自有 after 不再用于后续处理，直接转移，保持原序列化值和独立 before 快照。
pub(super) fn into_resource_topology_endpoint(
    after: ProjectResourceState,
) -> crate::ProjectResourceTopologyState {
    crate::ProjectResourceTopologyState {
        catalog: after.catalog,
        folders: after.folders,
        tombstones: after.tombstones,
        entrypoints: after.entrypoints,
    }
}

#[cfg(feature = "memory-first-authoring")]
pub(in super::super) struct ResourceStage {
    pub change: ProjectChangeSet,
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
}

pub(crate) fn is_topology_command(command: &ProjectCommand) -> bool {
    matches!(
        command,
        ProjectCommand::CreateAsset { .. }
            | ProjectCommand::DuplicateAssets { .. }
            | ProjectCommand::ImportResourceGraph { .. }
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
    super::super::reference_folders::reserve_state(state, 2, b)?;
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
