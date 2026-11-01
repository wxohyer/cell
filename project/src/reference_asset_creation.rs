//! 普通 CreateAsset 的纯候选；正式根、授权、Image 与历史由共享 topology builder 接管。
use std::{collections::BTreeSet, sync::Arc};

use chrono::{DateTime, Utc};
use db::{AssetRecord, ChangeSetId};

use crate::{
    ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError, ProjectCommandRequest,
    ProjectDependencyImpact, ProjectDomainAdapter, ProjectEntryState, ProjectErrorCode,
    ProjectResourceState, ProjectWorkingCopy, reference_format as refs,
};

/// 这里只产生未经 reference 来源证明的 proposal，不能直接安装或发布。
/// AssetId 与时刻均来自原 prepare；冷核验不得重新分配身份或读取时钟。
pub(crate) fn prepare_reference_create(
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    at: DateTime<Utc>,
    change_id: ChangeSetId,
    budget: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let ProjectCommand::CreateAsset { parent, name, kind } = &request.command else {
        return Err(unsupported("ordinary creation requires CreateAsset"));
    };
    // child_path 本身会分配路径；先为其原参数中的确切上界付费。
    let parent_bytes = match parent {
        crate::ProjectEntryRef::Folder { path } => path.as_str().len() as u64,
        _ => 0,
    };
    let path_bound = parent_bytes
        .checked_add(name.len() as u64)
        .and_then(|n| n.checked_add(64))
        .ok_or_else(|| refs::budget("CreateAsset path bound"))?;
    budget.work(path_bound)?;
    budget.stage(path_bound)?;
    budget.resident(path_bound)?;
    // 复用原 parent/name/path 规则，不根据扩展名猜测领域或悄悄换名。
    let path = crate::transaction::child_path(state, parent, name)?;
    if !state.path_is_available(&path) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::PathConflict,
            format!("path {} already exists", path.as_str()),
        ));
    }
    if state.catalog.assets.len() >= refs::MAX_ACTIVE_AUTHORS {
        return Err(refs::budget("reference active author owner limit"));
    }
    let known = state
        .catalog
        .assets
        .len()
        .checked_add(state.catalog.retired_assets.len())
        .ok_or_else(|| refs::budget("reference known identity count"))?;
    if known >= refs::MAX_KNOWN_RESOURCE_IDENTITIES {
        return Err(refs::budget("reference known identity limit"));
    }
    let owner = super::reference_resources::reference_create_asset_id(request.command_id);
    if state.catalog.assets.contains_key(&owner)
        || state.catalog.retired_assets.contains_key(&owner)
    {
        return Err(refs::invalid("CreateAsset identity was already accepted"));
    }
    let mut matching = adapters.iter().filter(|adapter| adapter.supports(kind));
    let adapter = matching
        .next()
        .ok_or_else(|| unsupported("CreateAsset domain adapter is not registered"))?;
    if matching.next().is_some() {
        return Err(unsupported("CreateAsset domain adapter is ambiguous"));
    }
    // descriptor 只承认注册过的 canonical profile；没有小初始文档合同的领域明确拒绝。
    refs::descriptor(adapter.as_ref())?;
    let descriptor = adapter
        .persistence_descriptor()
        .ok_or_else(|| unsupported("CreateAsset canonical profile is missing"))?;
    let initial_bound = adapter
        .initial_document_size_upper_bound()
        .ok_or_else(|| unsupported("CreateAsset deterministic factory bound is missing"))?
        as u64;
    refs::require(
        initial_bound > 0 && initial_bound <= descriptor.max_body_bytes,
        "CreateAsset initial body bound",
    )?;
    let capacity_bound = initial_bound
        .checked_mul(2)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| refs::budget("CreateAsset initial capacity bound"))?;

    // 在工厂、规范编码和整 state 克隆前消费同一个原预算。初始文档使用已登记的小上界，
    // 不把 32MiB 全文最大值当作固定空文档的分配量。解析/校验和两个 Vec 同时驻留均计入。
    // 下方只 clone 一次完整 state Catalog；from_states 只复制新增记录／EntrySnapshot，
    // 其字段、路径和容器已由 metadata_bound 预留，不复制未变化的版本库／策略。
    super::reference_settings::reserve_catalog_copy(&state.catalog, 1, budget)?;
    super::reference_folders::reserve_state(state, 4, budget)?;
    let metadata_bound = (path.as_str().len() as u64)
        .checked_add(name.len() as u64)
        .and_then(|n| n.checked_add(request.label.len() as u64))
        .and_then(|n| n.checked_add(request.merge_key.as_ref().map_or(0, |key| key.len()) as u64))
        .and_then(|n| n.checked_add(adapter.domain().as_str().len() as u64))
        .and_then(|n| n.checked_mul(16))
        .and_then(|n| n.checked_add(8192))
        .ok_or_else(|| refs::budget("CreateAsset metadata bound"))?;
    let body_bound = capacity_bound
        .checked_mul(16)
        .and_then(|n| n.checked_add(metadata_bound))
        .ok_or_else(|| refs::budget("CreateAsset factory/canonical bound"))?;
    budget.work(body_bound)?;
    budget.stage(body_bound)?;
    budget.resident(body_bound)?;

    crate::domain_preparation::prepare_environment(adapter.as_ref(), budget)?;
    let source = adapter.create_document(owner)?;
    require_initial_buffer(&source, initial_bound, capacity_bound)?;
    let (working, canonical) = crate::domain_preparation::with_open_budget(
        adapter.as_ref(),
        owner,
        source.as_slice(),
        budget,
        |_budget, source, _bounded| {
            let (working, canonical) = crate::domain_preparation::open_canonical_root(
                adapter.as_ref(),
                owner,
                source,
                initial_bound,
            )?;
            let metrics = working.preparation_metrics();
            Ok(((working, canonical), metrics))
        },
    )?;
    require_initial_buffer(&canonical, initial_bound, capacity_bound)?;
    drop(source);

    let mut candidate = state.clone();
    let record = AssetRecord {
        id: owner,
        kind: kind.clone(),
        path,
        display_name: name.clone(),
        tags: BTreeSet::new(),
        current_revision: None,
        created_at: at,
        updated_at: at,
    };
    let mut entry = crate::transaction::asset_snapshot(state.catalog.project_id, &record);
    entry.state = ProjectEntryState::Dirty;
    candidate.catalog.assets.insert(owner, record);
    candidate.catalog.updated_at = at;
    candidate.working_copies.insert(
        owner,
        ProjectWorkingCopy {
            domain: adapter.domain().to_string(),
            revision: 0,
            bytes: crate::ProjectDocumentBytes::with_baseline(working, canonical),
            dirty: true,
        },
    );
    candidate
        .validate()
        .map_err(|error| refs::invalid(error.to_string()))?;
    Ok(ProjectChangeSet::from_states(
        change_id,
        &request.label,
        request.merge_key.clone(),
        state,
        &candidate,
        vec![ProjectChange::EntryCreated {
            entry: Box::new(entry.clone()),
        }],
        vec![ProjectChange::EntryRemoved { target: entry.key }],
        "project.resource.create",
        ProjectDependencyImpact {
            affected_assets: vec![owner],
            blocking_dependents: Vec::new(),
        },
    ))
}

fn require_initial_buffer(
    bytes: &Vec<u8>,
    length_bound: u64,
    capacity_bound: u64,
) -> Result<(), ProjectCommandError> {
    if bytes.is_empty()
        || bytes.len() as u64 > length_bound
        || bytes.capacity() as u64 > capacity_bound
    {
        return Err(refs::budget(
            "CreateAsset factory/canonical returned buffer exceeds initial contract",
        ));
    }
    Ok(())
}

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}
