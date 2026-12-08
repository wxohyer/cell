//! 参考资源的元数据投影、预算预留、稀疏状态归一化与拓扑重建。

use super::*;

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
    super::super::reference_settings::reserve_catalog_copy(source, 1, b)?;
    project_owned_resource_metadata(source.clone(), selected, b)
}

/// 已为 source 所有权付费的内部路径；不再次复制完整版本库、权限或已知身份表。
pub(super) fn project_owned_resource_metadata(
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
pub(super) fn reserve_active_business_records(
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
pub(in super::super) fn reserve_asset_record_payload_copies<'a>(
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
    super::super::reference_settings::reserve_catalog_copy(source, 1, b)?;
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
            let proof: super::super::reference_import_proof::ImportProof = refs::read_mixed(
                storage,
                pending,
                manifest,
                source.catalog.project_id,
                refs::Role::ImportProof,
                b,
            )
            .await?;
            let material = proof.reconstruct(storage, pending, original, b).await?;
            let planned = super::super::import_prepare::import_graph_plan::plan_import_graph(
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
            let validated = super::super::reference_import_plan::finish(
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
            Ok(super::super::reference_domain_resource::prepare(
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
            super::super::reference_asset_creation::prepare_reference_create(
                source, request, adapters, at, change_id, b,
            )
        }
        ProjectCommand::DeleteEntries { .. }
        | ProjectCommand::RestoreEntries { .. }
        | ProjectCommand::SetEntrypoint { .. } => {
            refs::require(allocation.is_none(), "lifecycle cannot allocate identities")?;
            super::super::reference_asset_lifecycle::prepare_reference_lifecycle(
                source, request, at, change_id, b,
            )
        }
        ProjectCommand::DuplicateAssets { .. } => {
            let package = super::super::reference_asset_copy::prepare_reference_copy(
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
