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
    project_owned_resource_metadata(source.clone(), selected, b)
}

/// 已为 source 所有权付费的内部路径；不再次复制完整版本库、权限或已知身份表。
fn project_owned_resource_metadata(
    mut result: ResourceCatalog,
    selected: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
    refs::require(
        result.project_id == selected.project_id,
        "resource metadata project",
    )?;
    // active 仅复制 selected 的业务字段；不先 clone known 的旧 path/name/tags 再覆盖。
    reserve_active_business_records(selected, b)?;
    let mut active = BTreeMap::new();
    for (&id, business) in &selected.assets {
        let known = result
            .assets
            .get(&id)
            .or_else(|| result.retired_assets.get(&id))
            .ok_or_else(|| refs::invalid("selected resource identity unknown"))?;
        refs::require(
            known.id == id
                && known.kind == business.kind
                && known.created_at == business.created_at,
            "selected resource static identity",
        )?;
        active.insert(
            id,
            db::AssetRecord {
                id,
                kind: business.kind.clone(),
                path: business.path.clone(),
                display_name: business.display_name.clone(),
                tags: business.tags.clone(),
                current_revision: known.current_revision,
                created_at: known.created_at,
                updated_at: known.updated_at,
            },
        );
    }
    let dependency_bytes = refs::encode(&selected.dependencies, refs::DATA_BYTES, b)?;
    let dependency_upper = (dependency_bytes.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| refs::budget("selected dependency projection"))?;
    b.work(dependency_upper)?;
    b.stage(dependency_upper)?;
    b.resident(dependency_upper)?;
    result.dependencies = selected.dependencies.clone();
    let previous = std::mem::replace(&mut result.assets, active);
    for (id, old) in previous {
        if !result.assets.contains_key(&id) {
            // 原 source 中已自有的记录直接转移；不为退休复制同一串字段。
            result.retired_assets.entry(id).or_insert(old);
        }
    }
    result
        .retired_assets
        .retain(|id, _| !result.assets.contains_key(id));
    db::validate_catalog(&result).map_err(|e| refs::invalid(e.to_string()))?;
    Ok(Arc::new(result))
}

/// 这里只创建 active 表，不复制 selected 的版本库、策略或 retired 表。
/// 以闭合 AssetRecord 字段预留实际克隆；每项保守覆盖一个完整 BTree 节点的槽位，
/// 字符串字节单独计入。此受控 native 上界不是任意分配器的 RSS 沙箱。
fn reserve_active_business_records(
    selected: &ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    refs::require(
        selected.assets.len() <= refs::MAX_ACTIVE_AUTHORS,
        "active business projection owner bound",
    )?;
    let map_slot = (std::mem::size_of::<(AssetId, db::AssetRecord)>()
        + 4 * std::mem::size_of::<usize>()) as u64;
    let tag_slot = (std::mem::size_of::<String>() + 4 * std::mem::size_of::<usize>()) as u64;
    let mut upper = 512u64;
    for record in selected.assets.values() {
        b.work(1)?;
        let kind_bytes = match &record.kind {
            db::AssetKind::Custom(value) => value.len() as u64,
            _ => 0,
        };
        upper = upper
            .checked_add(
                map_slot
                    .checked_mul(16)
                    .and_then(|n| n.checked_add(record.path.as_str().len() as u64))
                    .and_then(|n| n.checked_add(record.display_name.len() as u64))
                    .and_then(|n| n.checked_add(kind_bytes))
                    .ok_or_else(|| refs::budget("active record clone upper"))?,
            )
            .ok_or_else(|| refs::budget("active table clone upper"))?;
        for tag in &record.tags {
            b.work(1)?;
            upper = upper
                .checked_add(
                    tag_slot
                        .checked_mul(16)
                        .and_then(|n| n.checked_add(tag.len() as u64))
                        .ok_or_else(|| refs::budget("active tag clone upper"))?,
                )
                .ok_or_else(|| refs::budget("active table tag upper"))?;
        }
    }
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)
}

/// 原生命周期 reducer/from_states 只复制受影响的闭合 AssetRecord／EntrySnapshot，
/// 不复制整份 immutable revision/policy 库。沿原 JSON×16 native 保守合同预留实际子集。
pub(super) fn reserve_asset_record_payload_copies<'a>(
    records: impl IntoIterator<Item = &'a db::AssetRecord>,
    copies: u64,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let slots = (refs::MAX_ACTIVE_AUTHORS * std::mem::size_of::<&db::AssetRecord>()) as u64;
    b.work(slots)?;
    b.stage(slots)?;
    b.resident(slots)?;
    let mut selected = Vec::with_capacity(refs::MAX_ACTIVE_AUTHORS);
    for record in records {
        b.work(1)?;
        if selected.len() == refs::MAX_ACTIVE_AUTHORS {
            return Err(refs::budget("resource record copy subset count"));
        }
        selected.push(record);
    }
    if selected.is_empty() {
        return Ok(());
    }
    let bytes = refs::encode(&selected, refs::DATA_BYTES, b)?;
    let upper = (bytes.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add(4096))
        .and_then(|n| n.checked_mul(copies))
        .ok_or_else(|| refs::budget("resource record payload clone upper"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)
}

/// 仅在调用方以原request/frozen allocation验证candidate之后调用；不自行授新身份信用。
pub(crate) fn raw_resource_candidate(
    source: &ResourceCatalog,
    candidate: &ProjectResourceState,
    b: &mut refs::Budget,
) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
    super::reference_settings::reserve_catalog_copy(source, 1, b)?;
    // 保留原 candidate 完整输入 cap/审计/编码及原保守循环 work。
    // 它只有确实新增的记录会被复制，不能把不复制的 immutable 库算成整库 clone。
    let candidate_bytes = refs::encode(&candidate.catalog, refs::DATA_BYTES, b)?;
    let candidate_upper = (candidate_bytes.len() as u64)
        .checked_mul(16)
        .and_then(|n| n.checked_add(4096))
        .ok_or_else(|| refs::budget("resource candidate native bound"))?;
    b.work(candidate_upper)?;
    drop(candidate_bytes);
    let mut unknown = 0usize;
    for (retired, &id, record) in candidate
        .catalog
        .assets
        .iter()
        .map(|(id, r)| (false, id, r))
        .chain(
            candidate
                .catalog
                .retired_assets
                .iter()
                .map(|(id, r)| (true, id, r)),
        )
    {
        let known = source
            .assets
            .get(&id)
            .or_else(|| source.retired_assets.get(&id));
        // 与原逐项insert一致：active先出现，新身份的退役重复项也须校验同一静态身份。
        let prior = known.or_else(|| retired.then(|| candidate.catalog.assets.get(&id)).flatten());
        if let Some(old) = prior {
            refs::require(
                old.id == record.id
                    && old.kind == record.kind
                    && old.created_at == record.created_at,
                "frozen resource identity changed",
            )?;
        } else {
            unknown = unknown
                .checked_add(1)
                .ok_or_else(|| refs::budget("resource candidate identity count"))?;
        }
    }
    let mut missing_revisions = false;
    for (&id, record) in &candidate.catalog.revisions {
        if source.revisions.get(&id).is_some_and(|old| old != record) {
            return Err(refs::invalid("immutable resource library record changed"));
        }
        missing_revisions |= !source.revisions.contains_key(&id);
    }
    if unknown <= refs::MAX_ACTIVE_AUTHORS && !missing_revisions {
        reserve_asset_record_payload_copies(
            candidate
                .catalog
                .assets
                .iter()
                .chain(
                    candidate
                        .catalog
                        .retired_assets
                        .iter()
                        .filter(|(id, _)| !candidate.catalog.assets.contains_key(id)),
                )
                .filter_map(|(id, record)| {
                    (!source.assets.contains_key(id) && !source.retired_assets.contains_key(id))
                        .then_some(record)
                }),
            1,
            b,
        )?;
    } else {
        // Copy 精确版本闭包可到16384；历史端点也可携较大的 known 集合。
        // 未闭合的新版本／更多新身份继续原整库保守费用，不缩既有协议。
        b.stage(candidate_upper)?;
        b.resident(candidate_upper)?;
    }
    let mut known = source.clone();
    for (&id, record) in candidate
        .catalog
        .assets
        .iter()
        .chain(candidate.catalog.retired_assets.iter())
    {
        if !known.assets.contains_key(&id) && !known.retired_assets.contains_key(&id) {
            let mut retained = record.clone();
            retained.current_revision = None;
            known.retired_assets.insert(id, retained);
        }
    }
    for (&id, record) in &candidate.catalog.revisions {
        known.revisions.entry(id).or_insert_with(|| record.clone());
    }
    known.updated_at = known.updated_at.max(candidate.catalog.updated_at);
    project_owned_resource_metadata(known, &candidate.catalog, b)
}

pub(crate) fn same_resource_metadata(a: &ResourceCatalog, b: &ResourceCatalog) -> bool {
    a.project_id == b.project_id
        && a.dependencies == b.dependencies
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
    if catalog.assets.len() > refs::MAX_ACTIVE_AUTHORS {
        return Err(refs::budget("resource projection active owner count"));
    }
    // 保留原完整输入的 cap、lexical 审计及真实编码 work/stage；估计临时 Vec
    // 在这里释放。下面只借用业务字段，不复制 Catalog 或其中 immutable 库。
    drop(refs::encode(catalog, refs::DATA_BYTES, b)?);
    type Row<'a> = (
        &'a AssetId,
        &'a db::AssetKind,
        &'a db::AssetPath,
        &'a String,
        &'a BTreeSet<String>,
        &'a chrono::DateTime<chrono::Utc>,
    );
    let upper = (refs::MAX_ACTIVE_AUTHORS as u64)
        .checked_mul(std::mem::size_of::<Row<'_>>() as u64)
        .and_then(|n| n.checked_add(std::mem::size_of::<Vec<Row<'_>>>() as u64))
        .and_then(|n| n.checked_add(512))
        .ok_or_else(|| refs::budget("resource projection borrowed rows"))?;
    b.work(upper)?;
    b.stage(upper)?;
    b.resident(upper)?;
    let mut values = Vec::with_capacity(refs::MAX_ACTIVE_AUTHORS);
    for a in catalog.assets.values() {
        values.push((
            &a.id,
            &a.kind,
            &a.path,
            &a.display_name,
            &a.tags,
            &a.created_at,
        ));
    }
    let bytes = refs::encode(&(&values, &catalog.dependencies), refs::DATA_BYTES, b)?;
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
        saved.len() <= refs::MAX_ACTIVE_AUTHORS
            && catalog
                .assets
                .len()
                .checked_add(catalog.retired_assets.len())
                .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES),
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
        owners.len() == state.catalog.assets.len()
            && owners.len() <= refs::MAX_ACTIVE_AUTHORS
            && saved.len() <= refs::MAX_ACTIVE_AUTHORS,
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
    original: Option<&ProjectSessionEditRequest>,
    source_owners: Option<&BTreeMap<AssetId, refs::AuthorOwner>>,
    target_owners: Option<&BTreeMap<AssetId, refs::AuthorOwner>>,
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
        ProjectCommand::ImportResourceGraph { .. } => {
            let Some(refs::ResourceAllocation::Import { manifest }) = allocation else {
                return Err(refs::invalid("import source proof allocation missing"));
            };
            let original =
                original.ok_or_else(|| refs::invalid("import exact author request missing"))?;
            let proof: super::reference_import_proof::ImportProof = refs::read_mixed(
                storage,
                pending,
                manifest,
                source.catalog.project_id,
                refs::Role::ImportProof,
                b,
            )
            .await?;
            let material = proof.reconstruct(storage, pending, original, b).await?;
            let planned = super::import_prepare::import_graph_plan::plan_import_graph(
                storage,
                source,
                adapters,
                request,
                &material,
                &material.graph,
                &material.staged,
                at,
                Some(change_id),
                &cell_storage::OperationContext::default(),
                Some((pending, b)),
            )
            .await?;
            refs::require(
                planned.assets.iter().all(|(key, value)| {
                    proof.allocation.get(key).copied().map(Into::into) == Some(*value)
                }),
                "cold import exact deterministic allocation",
            )?;
            let validated = super::reference_import_plan::finish(
                storage, source, adapters, request, planned, pending, b,
            )
            .await?;
            let expected = target_owners
                .ok_or_else(|| refs::invalid("import complete target owner table missing"))?;
            for (owner, auxiliary) in &validated.author_auxiliary {
                refs::require(
                    expected
                        .get(owner)
                        .is_some_and(|slot| slot.owner == *owner && &slot.auxiliary == auxiliary),
                    "import cold target auxiliary must equal its original actual graph roles",
                )?;
            }
            Ok(validated.proposal)
        }
        ProjectCommand::ApplySemanticAction { .. } => {
            refs::require(
                allocation.is_none(),
                "existing owner action cannot allocate resources",
            )?;
            let original = original
                .ok_or_else(|| refs::invalid("resource action original request missing"))?;
            Ok(super::reference_domain_resource::prepare(
                storage,
                pending,
                source,
                original,
                adapters,
                source_owners
                    .ok_or_else(|| refs::invalid("resource action source owner table missing"))?,
                None,
                None,
                change_id,
                b,
            )
            .await?
            .proposal)
        }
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
                storage,
                source,
                request,
                adapters,
                pending,
                source_owners.ok_or_else(|| {
                    refs::invalid("copy original complete author owner table missing")
                })?,
                at,
                b,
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
                            && actual.content.role == expected.blob_role
                            && actual.content.blob == expected.content.digest
                            && actual.content.len == expected.content.length,
                        "copy raw proof exact actual row",
                    )?;
                }
            }
            let expected = target_owners
                .ok_or_else(|| refs::invalid("copy complete target owner table missing"))?;
            let targets: BTreeSet<_> = package.identity_map.assets.values().copied().collect();
            refs::require(
                package
                    .author_auxiliary
                    .keys()
                    .copied()
                    .eq(targets.iter().copied()),
                "copy complete target author auxiliary key set",
            )?;
            for (owner, auxiliary) in &package.author_auxiliary {
                refs::require(
                    expected
                        .get(owner)
                        .is_some_and(|slot| slot.owner == *owner && &slot.auxiliary == auxiliary),
                    "copy cold target auxiliary must equal original actual author roles",
                )?;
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

fn require_partial_resource_proposal(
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

fn finalize_resource_change_inner(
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
    super::reference_folders::reserve_state(source, 3 - reused_after, b)?;
    if closed_records {
        // live 两份真实完整 Catalog：source.clone 形成 after、Before endpoint。
        // cold 已拥有 after，仅保留 Before endpoint；原 candidate 的两份费用仍由调用方支付。
        // partial proposal/COW/from_states/EntrySnapshot 的实际记录字段另外预付，
        // 不能把未复制的整个 immutable revision/policy 库重复计入。
        super::reference_settings::reserve_catalog_copy(&source.catalog, 2 - reused_after, b)?;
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
        super::reference_settings::reserve_catalog_copy(&source.catalog, 3 - reused_after, b)?;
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
fn into_resource_topology_endpoint(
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
        if let Some(proof) = &input.clean_saved_entrypoint {
            let owner = proof.owner();
            let adapter = self.adapter_for(owner)?;
            refs::require(
                proof.matches_runtime(runtime)
                    && proof.matches_adapter(&adapter)
                    && self
                        .state
                        .working_copies
                        .get(&owner)
                        .is_some_and(|copy| proof.matches_copy(copy)),
                "Saved entrypoint original live source changed",
            )?;
        }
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
            candidate.catalog.assets.len() <= refs::MAX_ACTIVE_AUTHORS
                && candidate
                    .catalog
                    .assets
                    .len()
                    .checked_add(candidate.catalog.retired_assets.len())
                    .is_some_and(|n| n <= refs::MAX_KNOWN_RESOURCE_IDENTITIES),
            "resource lifecycle inventory/profile",
        )?;
        super::reference_dependencies::validate_catalog(&candidate.catalog, b)?;
        super::reference_dependencies::reserve_owner_metadata(&runtime.owners, 3, b)?;
        let mut objects = refs::ObjectBatch::default();
        objects.merge_charged(&output.verified_sources, b)?;
        let mut images = runtime.images.clone();
        let mut author = refs::Index::default();
        let mut owners = BTreeMap::new();
        let mut proofs = BTreeMap::<(AssetId, refs::ImageId), refs::ResourceImageProof>::new();
        let mut prepared_canonical_consumed = false;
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
                    // Only a real restoration can reuse an archived image. An active
                    // owner's changed body must receive its own original-command image.
                    if runtime.owners.contains_key(&owner) {
                        return None;
                    }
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
                let prepared = output
                    .prepared_canonical
                    .as_ref()
                    .filter(|proof| proof.owner() == owner);
                let prepared_bytes = if let Some(proof) = prepared {
                    let bytes = proof.validate(input, owner, copy, &codec)?;
                    prepared_canonical_consumed = true;
                    bytes.clone()
                } else {
                    let canonical_bound = match input.request.command.command {
                        ProjectCommand::CreateAsset { .. } => {
                            adapter.initial_document_size_upper_bound()
                        }
                        ProjectCommand::DuplicateAssets { .. } => {
                            adapter.duplicate_document_size_upper_bound(bound as usize)
                        }
                        ProjectCommand::ImportResourceGraph { .. } => {
                            crate::domain_preparation::canonical_upper(
                                adapter.as_ref(),
                                copy.bytes.materialize(d.max_body_bytes as usize)?,
                                b,
                            )?
                        }
                        ProjectCommand::ApplySemanticAction { .. } => {
                            output.resource_output_bound.map(|n| n as usize)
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
                    let (working, canonical) = crate::domain_preparation::with_open_budget(
                        adapter.as_ref(),
                        owner,
                        original,
                        b,
                        |_b, original, _bounded| {
                            let (working, canonical) =
                                crate::domain_preparation::open_canonical_root(
                                    adapter.as_ref(),
                                    owner,
                                    original,
                                    canonical_bound,
                                )?;
                            let metrics = working.preparation_metrics();
                            Ok(((working, canonical), metrics))
                        },
                    )?;
                    crate::ProjectDocumentBytes::with_baseline(working, canonical)
                };
                let working = prepared_bytes
                    .working_state()
                    .ok_or_else(|| refs::invalid("resource canonical owning root missing"))?;
                refs::require(
                    working.schema() == codec.working_schema,
                    "resource full codec",
                )?;
                let canonical = prepared_bytes.materialize(d.max_body_bytes as usize)?;
                let body = objects.raw(runtime.project, Arc::from(canonical), b)?;
                if let Some(proof) = prepared {
                    proof.validate_raw(&body)?;
                }
                let image_id = resource_image_id(
                    runtime.project,
                    input.request.command.command_id,
                    owner,
                    copy.revision,
                    body.digest,
                );
                super::reference_dependencies::validate_current_owner(
                    &candidate.catalog,
                    owner,
                    adapter.domain().as_str(),
                    working.referenced_assets(),
                    b,
                )?;
                let auxiliary = if let Some(import) = &output.import {
                    let identity = import
                        .proof
                        .allocation
                        .values()
                        .find(|identity| identity.asset == owner)
                        .ok_or_else(|| refs::invalid("import author allocation missing"))?;
                    let revision = identity
                        .revision
                        .ok_or_else(|| refs::invalid("import exact input revision missing"))?;
                    let record = candidate
                        .catalog
                        .revisions
                        .get(&revision)
                        .ok_or_else(|| refs::invalid("import exact input revision absent"))?;
                    super::reference_dependencies::auxiliary(&record.blobs, b)?
                } else if let Some(package) = &output.copy {
                    let rows = package.author_auxiliary.get(&owner).ok_or_else(|| {
                        refs::invalid("copy exact target author auxiliary metadata missing")
                    })?;
                    super::reference_dependencies::clone_blobs(rows, b)?
                } else if let Some(previous) = runtime.owners.get(&owner) {
                    super::reference_dependencies::clone_blobs(&previous.auxiliary, b)?
                } else {
                    Vec::new()
                };
                let pinned_content = if let Some(closure) = output.pinned_content.get(&owner) {
                    let upper =
                        refs::encode(closure, refs::CONTROL_BYTES, b)?.len() as u64 * 16 + 4096;
                    b.work(upper)?;
                    b.stage(upper)?;
                    b.resident(upper)?;
                    closure.clone()
                } else {
                    refs::require(
                        working
                            .referenced_assets()
                            .iter()
                            .all(|reference| reference.pinned_revision.is_none()),
                        "new resource requires its complete prepared pin closure",
                    )?;
                    Vec::new()
                };
                let image = refs::Image {
                    pinned_content: super::reference_dependencies::clone_blobs(&pinned_content, b)?,
                    auxiliary: super::reference_dependencies::clone_blobs(&auxiliary, b)?,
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
                copy.bytes = prepared_bytes;
                refs::AuthorOwner {
                    pinned_content,
                    auxiliary,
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
            output.prepared_canonical.is_none() || prepared_canonical_consumed,
            "prepared canonical must belong to the one changed active owner",
        )?;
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
        if matches!(
            input.request.command.command,
            ProjectCommand::ImportResourceGraph { .. }
        ) {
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
                    let content = objects.raw(runtime.project, bytes.clone(), b)?;
                    refs::require(
                        content.digest == row.content.blob && content.length == row.content.len,
                        "copy actual content proof",
                    )?;
                    target.push(refs::ResourceContentProof {
                        blob_role: row.content.role.clone(),
                        owner: row.owner,
                        revision: row.revision,
                        content,
                    });
                }
            }
        }
        if let Some(import) = &output.import {
            objects.ledger_import_proof(&import.manifest, &import.proof)?;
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

#[cfg(test)]
mod metadata_projection_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn raw_candidate_record_subset_matches_old_bytes_and_keeps_revision_and_identity_fallbacks() {
        fn old(
            source: &ResourceCatalog,
            candidate: &ProjectResourceState,
            b: &mut refs::Budget,
        ) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
            super::super::reference_settings::reserve_catalog_copy(source, 1, b)?;
            super::super::reference_settings::reserve_decoded_catalog_native(
                &candidate.catalog,
                b,
            )?;
            let mut known = source.clone();
            for (&id, record) in candidate
                .catalog
                .assets
                .iter()
                .chain(candidate.catalog.retired_assets.iter())
            {
                if let Some(before) = known
                    .assets
                    .get(&id)
                    .or_else(|| known.retired_assets.get(&id))
                {
                    refs::require(
                        before.id == record.id
                            && before.kind == record.kind
                            && before.created_at == record.created_at,
                        "frozen resource identity changed",
                    )?;
                } else {
                    let mut record = record.clone();
                    record.current_revision = None;
                    known.retired_assets.insert(id, record);
                }
            }
            for (&id, record) in &candidate.catalog.revisions {
                if known
                    .revisions
                    .get(&id)
                    .is_some_and(|before| before != record)
                {
                    return Err(refs::invalid("immutable resource library record changed"));
                }
                known.revisions.entry(id).or_insert_with(|| record.clone());
            }
            known.updated_at = known.updated_at.max(candidate.catalog.updated_at);
            project_owned_resource_metadata(known, &candidate.catalog, b)
        }
        let mut ids = SequenceIdGenerator::new(0x716de000);
        let mut source = ResourceCatalog::new(ids.generate(), "raw merge actual copies");
        let owner = ids.generate();
        let record = db::AssetRecord {
            id: owner,
            kind: db::AssetKind::Custom("自定义".repeat(14)),
            path: db::AssetPath::new("source.bin").unwrap(),
            display_name: "source".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: source.created_at,
            updated_at: source.updated_at,
        };
        source.assets.insert(owner, record.clone());
        for n in 0..100 {
            let id = ids.generate();
            source.revisions.insert(
                id,
                db::AssetRevision {
                    id,
                    asset_id: owner,
                    parent: None,
                    author: ids.generate(),
                    created_at: source.created_at,
                    message: format!("version-{n}-{}", "immutable".repeat(64)),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: db::BlobId::for_bytes(b"exact"),
                        len: 5,
                    }],
                },
            );
        }
        let original = source.clone();
        let mut normal = ProjectResourceState::new(source.clone(), Default::default()).unwrap();
        let new_id = ids.generate();
        let mut new_record = record.clone();
        new_record.id = new_id;
        new_record.path = db::AssetPath::new(format!("{}.bin", "x".repeat(1000))).unwrap();
        new_record.display_name = "长名称\"\n".repeat(64);
        new_record.tags = (0..64)
            .map(|i| format!("tag-{i}-{}", "长标签".repeat(64)))
            .collect();
        normal.catalog.assets.insert(new_id, new_record);
        let mut old_budget = refs::Budget::cold();
        let expected = old(&source, &normal, &mut old_budget).unwrap();
        let mut new_budget = refs::Budget::cold();
        let result = raw_resource_candidate(&source, &normal, &mut new_budget).unwrap();
        assert_eq!(
            serde_json::to_vec(expected.as_ref()).unwrap(),
            serde_json::to_vec(result.as_ref()).unwrap()
        );
        assert!(
            new_budget.remaining_allowance().resident > old_budget.remaining_allowance().resident
        );
        // 新版本仍走原完整保守费用，不能把Copy的16384精确版本闭包误缩到16。
        let mut with_revision = normal.clone();
        let revision = ids.generate();
        with_revision.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: new_id,
                parent: None,
                author: ids.generate(),
                created_at: source.created_at,
                message: "new exact revision".repeat(128),
                blobs: vec![db::BlobReference {
                    role: "content".repeat(64),
                    blob: db::BlobId::for_bytes(b"new"),
                    len: 3,
                }],
            },
        );
        // WAL历史端点可带超过16个新增known退役身份；同样保原fallback而非新拒绝。
        let mut many_known = normal.clone();
        for n in 0..17 {
            let id = ids.generate();
            let mut retired = record.clone();
            retired.id = id;
            retired.path = db::AssetPath::new(format!("retired-{n}.bin")).unwrap();
            many_known.catalog.retired_assets.insert(id, retired);
        }
        for candidate in [with_revision, many_known] {
            let mut old_budget = refs::Budget::cold();
            let expected = old(&source, &candidate, &mut old_budget).unwrap();
            let mut new_budget = refs::Budget::cold();
            let result = raw_resource_candidate(&source, &candidate, &mut new_budget).unwrap();
            assert_eq!(
                serde_json::to_vec(expected.as_ref()).unwrap(),
                serde_json::to_vec(result.as_ref()).unwrap()
            );
            assert_eq!(
                old_budget.remaining_allowance(),
                new_budget.remaining_allowance()
            );
        }
        let mut forged_identity = normal.clone();
        forged_identity.catalog.assets.get_mut(&owner).unwrap().kind = db::AssetKind::Binary;
        let mut forged_revision = normal.clone();
        forged_revision
            .catalog
            .revisions
            .values_mut()
            .next()
            .unwrap()
            .message
            .push_str(" forged");
        let mut forged_duplicate = normal.clone();
        let mut duplicate = forged_duplicate.catalog.assets[&new_id].clone();
        duplicate.kind = db::AssetKind::Binary;
        forged_duplicate
            .catalog
            .retired_assets
            .insert(new_id, duplicate);
        for candidate in [forged_identity, forged_revision, forged_duplicate] {
            let old_error = old(&source, &candidate, &mut refs::Budget::cold()).unwrap_err();
            let new_error =
                raw_resource_candidate(&source, &candidate, &mut refs::Budget::cold()).unwrap_err();
            assert_eq!(old_error.code, new_error.code);
            assert_eq!(old_error.message, new_error.message);
        }
        let mut total = refs::Budget::cold();
        let mut exhausted = total.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(raw_resource_candidate(&source, &normal, &mut exhausted).is_err());
        assert_eq!(source, original);
    }

    #[test]
    fn resource_projection_token_borrows_exact_rows_and_keeps_full_input_budget() {
        let mut ids = SequenceIdGenerator::new(0x716dd000);
        let mut source = ResourceCatalog::new(ids.generate(), "borrowed token");
        for n in 0..refs::MAX_ACTIVE_AUTHORS {
            let id = ids.generate();
            source.assets.insert(
                id,
                db::AssetRecord {
                    id,
                    kind: db::AssetKind::Custom("扩展".repeat(21)),
                    path: db::AssetPath::new(format!("{}-{n}.bin", "p".repeat(990))).unwrap(),
                    display_name: "带引号\"与换行\n的名称".repeat(64),
                    tags: (0..64)
                        .map(|i| format!("tag-{i}-{}", "长字段".repeat(16)))
                        .collect(),
                    current_revision: None,
                    created_at: source.created_at,
                    updated_at: source.updated_at,
                },
            );
        }
        let before = source.clone();
        let values: Vec<_> = source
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
        let exact_bytes = serde_json::to_vec(&values).unwrap();
        let expected = db::BlobId::for_bytes(&exact_bytes);
        let mut base_budget = refs::Budget::cold();
        assert_eq!(
            resource_projection_token(&source, &mut base_budget).unwrap(),
            expected
        );
        let owner = *source.assets.keys().next().unwrap();
        let mut with_library = source.clone();
        for n in 0..100 {
            let id = ids.generate();
            with_library.revisions.insert(
                id,
                db::AssetRevision {
                    id,
                    asset_id: owner,
                    parent: None,
                    author: ids.generate(),
                    created_at: source.created_at,
                    message: format!("immutable-{n}-{}", "不参与业务投影".repeat(64)),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: db::BlobId::for_bytes(b"exact"),
                        len: 5,
                    }],
                },
            );
        }
        let mut library_budget = refs::Budget::cold();
        assert_eq!(
            resource_projection_token(&with_library, &mut library_budget).unwrap(),
            expected
        );
        // 版本库只影响保留的完整输入编码，不影响固定16槽借用Vec的驻留占用。
        assert_eq!(
            base_budget.remaining_allowance().resident,
            library_budget.remaining_allowance().resident
        );
        assert!(
            library_budget.remaining_allowance().stage < base_budget.remaining_allowance().stage
        );
        assert!(library_budget.remaining_allowance().work < base_budget.remaining_allowance().work);
        assert_eq!(source, before);
        let mut total = refs::Budget::cold();
        let limits = total.remaining_allowance();
        let mut no_resident = total
            .take_allowance(
                limits.visits,
                limits.logical_io,
                limits.work,
                limits.stage,
                0,
            )
            .unwrap();
        assert!(resource_projection_token(&source, &mut no_resident).is_err());
        assert_eq!(source, before);
        // 即使投影只借用active，也不能跳过完整输入审计的工作额度。
        let mut total = refs::Budget::cold();
        let limits = total.remaining_allowance();
        let mut no_input_work = total
            .take_allowance(
                limits.visits,
                limits.logical_io,
                0,
                limits.stage,
                limits.resident,
            )
            .unwrap();
        assert!(resource_projection_token(&with_library, &mut no_input_work).is_err());
        let id = ids.generate();
        let mut extra = source.assets[&owner].clone();
        extra.id = id;
        extra.path = db::AssetPath::new("seventeenth.bin").unwrap();
        with_library.assets.insert(id, extra);
        let original = with_library.clone();
        let mut rejected_budget = refs::Budget::cold();
        let before_budget = rejected_budget.remaining_allowance();
        assert!(resource_projection_token(&with_library, &mut rejected_budget).is_err());
        assert_eq!(rejected_budget.remaining_allowance(), before_budget);
        assert_eq!(with_library, original);
    }

    #[test]
    fn owned_resource_projection_preserves_exact_business_and_static_library_contract() {
        let mut ids = SequenceIdGenerator::new(0x716bb000);
        let project = ids.generate();
        let mut source = ResourceCatalog::new(project, "owned metadata");
        let [a, b, c] = [ids.generate(), ids.generate(), ids.generate()];
        for (n, id) in [a, b, c].into_iter().enumerate() {
            let record = db::AssetRecord {
                id,
                kind: db::AssetKind::Binary,
                path: db::AssetPath::new(format!("asset-{n}.bin")).unwrap(),
                display_name: format!("name-{id}"),
                tags: ["original".into()].into(),
                current_revision: None,
                created_at: source.created_at,
                updated_at: source.updated_at,
            };
            if id == b {
                source.retired_assets.insert(id, record);
            } else {
                source.assets.insert(id, record);
            }
        }
        let revision = ids.generate();
        source.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: a,
                parent: None,
                author: ids.generate(),
                created_at: source.created_at,
                message: "immutable source version".into(),
                blobs: vec![db::BlobReference {
                    role: "document".into(),
                    blob: db::BlobId::for_bytes(b"source"),
                    len: 6,
                }],
            },
        );
        source.assets.get_mut(&a).unwrap().current_revision = Some(revision);
        let before = source.clone();
        let mut selected = source.clone();
        selected.assets.remove(&c);
        selected.assets.insert(b, source.retired_assets[&b].clone());
        selected.retired_assets.clear();
        selected.assets.get_mut(&a).unwrap().path = db::AssetPath::new("Renamed/A.bin").unwrap();
        selected.assets.get_mut(&a).unwrap().display_name = "renamed".into();
        selected.assets.get_mut(&a).unwrap().tags = ["selected".into()].into();
        selected.assets.get_mut(&a).unwrap().updated_at += chrono::Duration::days(1);
        selected.assets.get_mut(&a).unwrap().current_revision = None;
        let mut expected = source.clone();
        expected.assets = selected.assets.clone();
        expected.assets.get_mut(&a).unwrap().updated_at = source.assets[&a].updated_at;
        expected.assets.get_mut(&a).unwrap().current_revision = Some(revision);
        expected.retired_assets = BTreeMap::from([(c, source.assets[&c].clone())]);
        let mut borrowed_budget = refs::Budget::cold();
        let borrowed = project_resource_metadata(&source, &selected, &mut borrowed_budget).unwrap();
        let mut owned_budget = refs::Budget::cold();
        let owned =
            project_owned_resource_metadata(source.clone(), &selected, &mut owned_budget).unwrap();
        assert_eq!(source, before);
        assert_eq!(
            serde_json::to_vec(owned.as_ref()).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        assert_eq!(
            serde_json::to_vec(owned.as_ref()).unwrap(),
            serde_json::to_vec(borrowed.as_ref()).unwrap()
        );
        assert!(
            owned_budget.remaining_allowance().resident
                > borrowed_budget.remaining_allowance().resident
        );
        let mut large_selected = selected.clone();
        for n in 0..100 {
            let id = ids.generate();
            let mut record = source.revisions[&revision].clone();
            record.id = id;
            record.parent = Some(revision);
            record.message = format!("unselected version {n}");
            large_selected.revisions.insert(id, record);
        }
        db::validate_catalog(&large_selected).unwrap();
        let mut large_budget = refs::Budget::cold();
        let actual =
            project_owned_resource_metadata(source.clone(), &large_selected, &mut large_budget)
                .unwrap();
        assert_eq!(actual.as_ref(), owned.as_ref());
        assert_eq!(
            large_budget.remaining_allowance(),
            owned_budget.remaining_allowance(),
            "uncloned selected version library must not be billed as an actual catalog clone"
        );
        let mut forged = selected.clone();
        forged.assets.get_mut(&a).unwrap().kind = db::AssetKind::Scene;
        assert!(
            project_owned_resource_metadata(source.clone(), &forged, &mut refs::Budget::cold())
                .is_err()
        );
        forged = selected.clone();
        forged.assets.get_mut(&a).unwrap().created_at += chrono::Duration::seconds(1);
        assert!(
            project_owned_resource_metadata(source.clone(), &forged, &mut refs::Budget::cold())
                .is_err()
        );
        forged = selected.clone();
        forged.project_id = ids.generate();
        assert!(
            project_owned_resource_metadata(source, &forged, &mut refs::Budget::cold()).is_err()
        );
    }
}

#[cfg(test)]
mod record_subset_budget_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn affected_record_subset_pays_long_paths_custom_names_and_tags_before_clone() {
        let mut ids = SequenceIdGenerator::new(0x716cb000);
        let now = chrono::Utc::now();
        let record = db::AssetRecord {
            id: ids.generate(),
            kind: db::AssetKind::Custom("x".repeat(128)),
            path: db::AssetPath::new(format!("{}.bin", "p".repeat(1000))).unwrap(),
            display_name: "n".repeat(255),
            tags: (0..64)
                .map(|n| format!("tag-{n}-{}", "中".repeat(100)))
                .collect(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        };
        let mut b = refs::Budget::hot();
        let before = b.remaining_allowance();
        reserve_asset_record_payload_copies(std::iter::once(&record), 4, &mut b).unwrap();
        let strings = record.path.as_str().len()
            + record.display_name.len()
            + 128
            + record
                .tags
                .iter()
                .map(|s| s.len() + std::mem::size_of::<String>())
                .sum::<usize>();
        let floor = 4 * (std::mem::size_of::<db::AssetRecord>() + strings) as u64;
        assert!(before.resident - b.remaining_allowance().resident >= floor);
        let mut original = refs::Budget::hot();
        let mut tiny = original
            .take_allowance(0, 0, 1 << 22, 1 << 22, 128)
            .unwrap();
        let error = reserve_asset_record_payload_copies(std::iter::once(&record), 4, &mut tiny)
            .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        let detail = error
            .message
            .strip_prefix("decoded resident; requested=")
            .expect("payload prepayment must retain its original resident error prefix");
        let (requested, detail) = detail.split_once("; remaining=").unwrap();
        let (remaining, caller) = detail.split_once("; caller=").unwrap();
        let requested = requested.parse::<u64>().unwrap();
        let remaining = remaining.parse::<u64>().unwrap();
        assert!(requested >= floor && requested > remaining);
        let slots = (refs::MAX_ACTIVE_AUTHORS * std::mem::size_of::<&db::AssetRecord>()) as u64;
        assert_eq!(remaining, 128 - slots);
        assert_eq!(remaining, tiny.remaining_allowance().resident);
        let (file_and_line, column) = caller.rsplit_once(':').unwrap();
        let (file, line) = file_and_line.rsplit_once(':').unwrap();
        assert!(!file.is_empty());
        assert!(line.parse::<u32>().unwrap() > 0);
        assert!(column.parse::<u32>().unwrap() > 0);
        assert!(
            reserve_asset_record_payload_copies(
                std::iter::repeat_n(&record, 17),
                4,
                &mut refs::Budget::hot()
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod endpoint_move_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn owned_rebuilt_candidate_matches_recomputed_finalizer_and_preserves_before() {
        use db::ReversibleOperation;
        let mut ids = SequenceIdGenerator::new(0x716dc000);
        let mut source = ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "owned cold candidate"),
            Default::default(),
        )
        .unwrap();
        let owner = ids.generate();
        source.catalog.assets.insert(
            owner,
            db::AssetRecord {
                id: owner,
                kind: db::AssetKind::Custom("custom \" 资源".repeat(8)),
                path: db::AssetPath::new("Before/item.bin").unwrap(),
                display_name: "原名".repeat(64),
                tags: ["标签".repeat(64)].into(),
                current_revision: None,
                created_at: source.catalog.created_at,
                updated_at: source.catalog.updated_at,
            },
        );
        source.folders.insert(db::AssetPath::new("Before").unwrap());
        source.working_copies.insert(
            owner,
            crate::ProjectWorkingCopy {
                domain: "qa.owned-candidate".into(),
                revision: 1,
                bytes: b"source body".to_vec().into(),
                dirty: true,
            },
        );
        let before = source.clone();
        let mut candidate = source.clone();
        candidate
            .folders
            .insert(db::AssetPath::new("After").unwrap());
        let record = candidate.catalog.assets.get_mut(&owner).unwrap();
        record.path = db::AssetPath::new("After/item.bin").unwrap();
        record.display_name = "新名".repeat(64);
        record.tags.insert("new-tag".into());
        let copy = candidate.working_copies.get_mut(&owner).unwrap();
        copy.revision = 2;
        copy.bytes = b"canonical target body".to_vec().into();
        let proposal = ProjectChangeSet::from_states(
            ids.generate(),
            "owned candidate equality",
            None,
            &source,
            &candidate,
            Vec::new(),
            Vec::new(),
            "project.resource.create",
            Default::default(),
        );
        let before_owners = BTreeMap::from([(
            owner,
            refs::AuthorOwner {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                owner,
                image: ids.generate(),
                revision: 1,
            },
        )]);
        let after_owners = BTreeMap::from([(
            owner,
            refs::AuthorOwner {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                owner,
                image: ids.generate(),
                revision: 2,
            },
        )]);
        let saved = BTreeMap::new();
        let mut old_budget = refs::Budget::cold();
        let mut old = finalize_reference_resource_change(
            &source,
            proposal.clone(),
            &before_owners,
            &after_owners,
            &saved,
            &mut old_budget,
        )
        .unwrap();
        let mut new_budget = refs::Budget::cold();
        let mut moved = rebuild_and_finalize_owned_candidate(
            &source,
            proposal.clone(),
            candidate.clone(),
            &before_owners,
            &after_owners,
            &saved,
            &mut new_budget,
        )
        .unwrap();
        // 固定 encode/scan 仍发生一次，只比较 copies3/2 与2/1的实际预留差，
        // 不能把一整个 reserve(copy1) 调用（包含固定扫描费）误当作被省掉的费用。
        let mut two_copy_shape = refs::Budget::cold();
        super::super::reference_folders::reserve_state(&source, 3, &mut two_copy_shape).unwrap();
        super::super::reference_settings::reserve_catalog_copy(
            &source.catalog,
            2,
            &mut two_copy_shape,
        )
        .unwrap();
        let mut one_copy_shape = refs::Budget::cold();
        super::super::reference_folders::reserve_state(&source, 2, &mut one_copy_shape).unwrap();
        super::super::reference_settings::reserve_catalog_copy(
            &source.catalog,
            1,
            &mut one_copy_shape,
        )
        .unwrap();
        let two = two_copy_shape.remaining_allowance();
        let one = one_copy_shape.remaining_allowance();
        let old_left = old_budget.remaining_allowance();
        let new_left = new_budget.remaining_allowance();
        assert_eq!(new_left.visits, old_left.visits + one.visits - two.visits);
        assert_eq!(
            new_left.logical_io,
            old_left.logical_io + one.logical_io - two.logical_io
        );
        assert_eq!(new_left.work, old_left.work + one.work - two.work);
        assert_eq!(new_left.stage, old_left.stage + one.stage - two.stage);
        assert_eq!(
            new_left.resident,
            old_left.resident + one.resident - two.resident
        );
        assert_eq!(old.operations(), moved.operations());
        assert_eq!(old.forward_changes(), moved.forward_changes());
        assert_eq!(old.reverse_changes(), moved.reverse_changes());
        assert_eq!(
            old.authorization_requirements(false),
            moved.authorization_requirements(false)
        );
        assert_eq!(
            old.authorization_requirements(true),
            moved.authorization_requirements(true)
        );
        assert_eq!(old.estimated_bytes(), moved.estimated_bytes());
        assert_eq!(
            serde_json::to_vec(old.operations()).unwrap(),
            serde_json::to_vec(moved.operations()).unwrap()
        );
        let mut old_state = source.clone();
        old.apply(&mut old_state).unwrap();
        let mut moved_state = source.clone();
        moved.apply(&mut moved_state).unwrap();
        assert_eq!(old_state, candidate);
        assert_eq!(moved_state, candidate);
        assert_eq!(source, before);
        let mut original = refs::Budget::cold();
        let mut exhausted = original.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(
            rebuild_and_finalize_owned_candidate(
                &source,
                proposal,
                candidate,
                &before_owners,
                &after_owners,
                &saved,
                &mut exhausted,
            )
            .is_err()
        );
        assert_eq!(source, before);
    }

    #[test]
    fn owned_after_endpoint_keeps_all_metadata_and_does_not_mutate_before() {
        let mut ids = SequenceIdGenerator::new(0x716db000);
        let mut state = ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "endpoint move"),
            Default::default(),
        )
        .unwrap();
        let owner = ids.generate();
        let copy = crate::ProjectWorkingCopy {
            domain: "qa.endpoint".into(),
            revision: 7,
            bytes: b"preserved body".to_vec().into(),
            dirty: true,
        };
        state
            .folders
            .insert(db::AssetPath::new("Extra/Child").unwrap());
        state.entrypoints.insert("qa-role".into(), owner);
        state.working_copies.insert(owner, copy.clone());
        state.tombstones.push(crate::ProjectResourceTombstone {
            target: crate::ProjectEntryRef::Folder {
                path: db::AssetPath::new("Trash").unwrap(),
            },
            folders: vec![db::AssetPath::new("Trash").unwrap()],
            assets: vec![owner],
            dependencies: Vec::new(),
            entrypoints: BTreeMap::from([("retained-role".into(), owner)]),
            working_copies: BTreeMap::from([(owner, copy)]),
        });
        let before = state.clone();
        let borrowed = crate::ProjectResourceTopologyState {
            catalog: state.catalog.clone(),
            folders: state.folders.clone(),
            tombstones: state.tombstones.clone(),
            entrypoints: state.entrypoints.clone(),
        };
        let owned = into_resource_topology_endpoint(state.clone());
        assert_eq!(
            serde_json::to_vec(&owned).unwrap(),
            serde_json::to_vec(&borrowed).unwrap()
        );
        assert_eq!(state, before);
        let empty = ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "budget before clone"),
            Default::default(),
        )
        .unwrap();
        let original = empty.clone();
        let proposal = ProjectChangeSet::from_states(
            ids.generate(),
            "empty metadata candidate",
            None,
            &empty,
            &empty,
            Vec::new(),
            Vec::new(),
            "project.resource.create",
            Default::default(),
        );
        let mut original_budget = refs::Budget::hot();
        let mut exhausted = original_budget.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(
            finalize_reference_resource_change(
                &empty,
                proposal,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut exhausted
            )
            .is_err()
        );
        assert_eq!(empty, original);
        let endpoint = crate::ProjectResourceTopologyState {
            catalog: empty.catalog.clone(),
            folders: empty.folders.clone(),
            tombstones: empty.tombstones.clone(),
            entrypoints: empty.entrypoints.clone(),
        };
        let nested = ProjectChangeSet::from_states(
            ids.generate(),
            "nested candidate",
            None,
            &empty,
            &empty,
            Vec::new(),
            Vec::new(),
            "project.resource.create",
            Default::default(),
        )
        .with_resource_topology_operation(
            &empty.catalog,
            crate::ProjectResourceOperation::ApplyResourceTopology {
                before: Box::new(endpoint.clone()),
                after: Box::new(endpoint),
                bodies: Vec::new(),
            },
        )
        .unwrap();
        assert!(
            finalize_reference_resource_change(
                &empty,
                nested,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut refs::Budget::cold()
            )
            .is_err(),
            "closed partial proposal accounting must not accept nested whole topology payload"
        );
        assert_eq!(empty, original);
        state.folders.clear(); // prove moved endpoint is independent of the original mutable fixture.
        assert_eq!(owned.folders, before.folders);
    }
}
