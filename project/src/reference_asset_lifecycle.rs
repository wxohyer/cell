//! Delete/Restore 的 reference 候选生产者。
//!
//! 复用原资源 reducer 的整批原子规则；这里只产出未经证明的 proposal。
//! Archive/Image 证明、Saved 归一、可逆投影、Entry 与发布均由共享 builder 拥有。
use chrono::{DateTime, Utc};
use db::ChangeSetId;

use crate::reference_format as refs;
use crate::{
    AuthorizationRequirement, ProjectChange, ProjectChangeSet, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectDependencyImpact, ProjectErrorCode, ProjectResourceState,
};

const ACTIVE_OWNERS: usize = refs::MAX_ACTIVE_AUTHORS;
const KNOWN_OWNERS: usize = refs::MAX_KNOWN_RESOURCE_IDENTITIES;

/// `at`/`change_id` 来自原 prepare 的冻结上下文；这里不读取时钟或生成新身份。
pub(crate) fn prepare_reference_lifecycle(
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    at: DateTime<Utc>,
    change_id: ChangeSetId,
    budget: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let capability = match &request.command {
        ProjectCommand::DeleteEntries { .. } => "project.resource.delete",
        ProjectCommand::RestoreEntries { .. } => "project.resource.restore",
        ProjectCommand::SetEntrypoint { role, .. } if role == "main" => {
            "project.resource.set_entrypoint"
        }
        _ => return Err(unsupported("reference lifecycle command unsupported")),
    };
    reserve_candidate(state, request, budget)?;
    require_profile(state, &request.command)?;
    require_deleted_bodies(state, &request.command)?;

    let (mut candidate, mut forward, mut reverse, affected) = match &request.command {
        ProjectCommand::DeleteEntries { .. } | ProjectCommand::RestoreEntries { .. } => {
            let result =
                crate::transaction::prepare_resource_lifecycle_candidate(state, &request.command)?;
            (
                result.state,
                result.forward,
                result.reverse,
                result.affected,
            )
        }
        ProjectCommand::SetEntrypoint { asset, .. } => {
            if let Some(asset) = asset
                && !state.catalog.assets.contains_key(asset)
            {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::TargetNotFound,
                    format!("asset {asset}"),
                ));
            }
            if state.entrypoints.get("main").copied() == *asset {
                return Err(refs::invalid("entrypoint is already set to that asset"));
            }
            let mut candidate = state.clone();
            match asset {
                Some(asset) => {
                    candidate.entrypoints.insert("main".into(), *asset);
                }
                None => {
                    candidate.entrypoints.remove("main");
                }
            }
            (
                candidate,
                Vec::new(),
                Vec::new(),
                asset.iter().copied().collect(),
            )
        }
        _ => unreachable!("command profile checked above"),
    };
    require_profile(&candidate, &request.command)?;
    // 原 reducer 的删除/恢复已携完整 main 与 dirty-at-delete 证据。
    // Diff 同时描述真实入口变化；历史 dirty 不能在这里冒充当前 Saved 归一结果。
    let before_main = state.entrypoints.get("main").copied();
    let after_main = candidate.entrypoints.get("main").copied();
    if before_main != after_main {
        forward.push(ProjectChange::EntrypointChanged {
            role: "main".into(),
            before: before_main,
            after: after_main,
        });
        reverse.push(ProjectChange::EntrypointChanged {
            role: "main".into(),
            before: after_main,
            after: before_main,
        });
    }
    candidate.catalog.updated_at = at;
    candidate
        .validate()
        .map_err(|error| refs::invalid(error.to_string()))?;
    let reads = affected
        .iter()
        .copied()
        .chain(before_main)
        .chain(after_main);
    let requirements = reads
        .map(|asset| AuthorizationRequirement::asset(&state.catalog, "asset.view", asset))
        .collect();
    Ok(ProjectChangeSet::from_states(
        change_id,
        &request.label,
        None,
        state,
        &candidate,
        forward,
        reverse,
        capability,
        ProjectDependencyImpact {
            affected_assets: affected.into_iter().collect(),
            blocking_dependents: Vec::new(),
        },
    )
    .with_project_view_requirement(&state.catalog)
    .with_additional_requirements(requirements))
}

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

/// 领域/codec 由共享 builder 验证；资源 reducer 保持领域无关。
fn require_profile(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<(), ProjectCommandError> {
    if state.catalog.assets.len() > ACTIVE_OWNERS
        || state
            .catalog
            .assets
            .len()
            .checked_add(state.catalog.retired_assets.len())
            .is_none_or(|count| count > KNOWN_OWNERS)
    {
        return Err(refs::budget("reference lifecycle owner count"));
    }
    // SetEntrypoint只更换入口，保留实际完整资源图；引用仍由共享builder与冷回放验证。
    // Delete/Restore的有依赖资源变更尚未在此profile开放。
    if (!matches!(command, ProjectCommand::SetEntrypoint { .. })
        && (!state.catalog.dependencies.is_empty()
            || state.tombstones.iter().any(|t| !t.dependencies.is_empty())))
        || state.entrypoints.keys().any(|role| role != "main")
        || state
            .tombstones
            .iter()
            .flat_map(|t| t.entrypoints.keys())
            .any(|role| role != "main")
    {
        return Err(unsupported(
            "reference lifecycle relation/entrypoint profile",
        ));
    }
    refs::require(
        state.tombstones.iter().all(|t| {
            t.assets
                .iter()
                .all(|owner| t.working_copies.contains_key(owner))
        }),
        "reference lifecycle requires complete actual archive bodies",
    )
}

/// 未参与修改的 active owner 可以只有 metadata。实际删除的 owner 必须携真实正文；
/// 隐藏引用阻断仍由共享 builder 从实际 relation source 验证，不能以此省掉引用检查。
fn require_deleted_bodies(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<(), ProjectCommandError> {
    let ProjectCommand::DeleteEntries { targets } = command else {
        return Ok(());
    };
    for (&owner, asset) in &state.catalog.assets {
        let selected = targets.iter().any(|target| match target {
            crate::ProjectEntryRef::Asset { id } => *id == owner,
            crate::ProjectEntryRef::Folder { path } => asset
                .path
                .as_str()
                .strip_prefix(path.as_str())
                .is_some_and(|suffix| suffix.starts_with('/')),
            crate::ProjectEntryRef::Project { .. } => false,
        });
        refs::require(
            !selected || state.working_copies.contains_key(&owner),
            "reference delete requires actual selected author bodies",
        )?;
    }
    Ok(())
}

/// 先为纯 reducer/from_states 的容器与路径克隆付费，正文只克隆原 Arc。
/// 原 validate 会哈希 clean 正文；该真实扫描和可能的惰性编码也必须先付费。
fn reserve_candidate(
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    let targets = match &request.command {
        ProjectCommand::DeleteEntries { targets } | ProjectCommand::RestoreEntries { targets } => {
            if targets.len() > crate::PROJECT_FOLDERS_MAX_COUNT {
                return Err(refs::budget("reference lifecycle target count"));
            }
            for target in targets {
                if let crate::ProjectEntryRef::Folder { path } = target {
                    if path.as_str().len() > crate::PROJECT_FOLDERS_MAX_PATH_BYTES {
                        return Err(refs::budget("reference lifecycle target path"));
                    }
                    budget.work(path.as_str().len() as u64)?;
                }
            }
            targets.len() as u64
        }
        _ => 1,
    };
    super::reference_folders::reserve_state(state, 6, budget)?;
    // transaction::prepare_resource_lifecycle_candidate 只 clone 一次完整 state；
    // from_states 的 before/after 操作与 EntrySnapshot 只复制被影响的记录。
    super::reference_settings::reserve_catalog_copy(&state.catalog, 1, budget)?;
    match &request.command {
        ProjectCommand::DeleteEntries { .. } => {
            super::reference_resources::reserve_asset_record_payload_copies(
                state.catalog.assets.values(),
                4,
                budget,
            )?;
        }
        ProjectCommand::RestoreEntries { targets } => {
            let records = state
                .tombstones
                .iter()
                .filter(|tomb| targets.contains(&tomb.target))
                .flat_map(|tomb| &tomb.assets)
                .filter_map(|id| state.catalog.retired_assets.get(id));
            super::reference_resources::reserve_asset_record_payload_copies(records, 4, budget)?;
        }
        _ => {}
    }
    let rows = (state.folders.len() as u64)
        .checked_add(state.catalog.assets.len() as u64)
        .and_then(|count| count.checked_add(state.catalog.retired_assets.len() as u64))
        .and_then(|count| count.checked_add(state.tombstones.len() as u64))
        .and_then(|count| count.checked_add(targets))
        .ok_or_else(|| refs::budget("reference lifecycle scan rows"))?;
    let scan = rows
        .checked_mul(
            targets
                .checked_add(4)
                .ok_or_else(|| refs::budget("lifecycle passes"))?,
        )
        .and_then(|count| count.checked_mul(crate::PROJECT_FOLDERS_MAX_PATH_BYTES as u64 + 512))
        .ok_or_else(|| refs::budget("reference lifecycle path/source scan"))?;
    budget.work(scan)?;
    let label = (request.label.len() as u64)
        .checked_mul(4)
        .ok_or_else(|| refs::budget("reference lifecycle label"))?;
    budget.work(label)?;
    budget.stage(label)?;
    budget.resident(label)?;
    // 相同 Arc 只编码一次；不建立第二份正文或 archive 身份权威。
    let mut copies: Vec<&crate::ProjectWorkingCopy> = Vec::new();
    let count =
        state
            .tombstones
            .iter()
            .try_fold(state.working_copies.len(), |count, tombstone| {
                count
                    .checked_add(tombstone.working_copies.len())
                    .ok_or_else(|| refs::budget("reference lifecycle body count"))
            })?;
    let slots = (count as u64)
        .checked_mul(std::mem::size_of::<&crate::ProjectWorkingCopy>() as u64)
        .ok_or_else(|| refs::budget("reference lifecycle body metadata"))?;
    budget.resident(slots)?;
    copies.reserve_exact(count);
    for copy in state.working_copies.values().chain(
        state
            .tombstones
            .iter()
            .flat_map(|t| t.working_copies.values()),
    ) {
        if copies.iter().any(|old| old.bytes.ptr_eq(&copy.bytes)) {
            continue;
        }
        let bound = copy.bytes.size_upper_bound() as u64;
        budget.work(
            bound
                .checked_mul(4)
                .ok_or_else(|| refs::budget("lifecycle body passes"))?,
        )?;
        if !copy.bytes.is_materialized() {
            let encoding = bound
                .checked_mul(2)
                .ok_or_else(|| refs::budget("lifecycle body encoding"))?;
            budget.stage(encoding)?;
            budget.resident(encoding)?;
            copy.bytes.materialize(bound as usize)?;
            refs::require(
                copy.bytes.capacity() as u64 <= encoding,
                "lifecycle body encoder exceeded reserved capacity",
            )?;
        }
        copies.push(copy);
    }
    Ok(())
}
