//! Folder root Rename/Move 的共同资源候选；目录与内部资产保持同一命令。
//!
//! 不封装持久 effect，不拥有 Saved 或 Archive；共享 builder 按原 root 映射
//! 生成带上下文的窄路径操作与完整来源证明。
use db::{AssetPath, ChangeSetId};

use crate::reference_format as refs;
use crate::{
    AuthorizationRequirement, ProjectChangeSet, ProjectCommand, ProjectCommandError,
    ProjectCommandRequest, ProjectDependencyImpact, ProjectEntryRef, ProjectErrorCode,
    ProjectResourceState,
};

pub(crate) fn prepare_reference_resource_paths(
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    change_id: ChangeSetId,
    budget: &mut refs::Budget,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let (targets, capability) = folder_targets(&request.command)?;
    reserve_candidate(state, request, targets.len(), budget)?;
    let requirements = resource_path_requirements(state, &request.command, budget)?;
    let _original_roots = folder_root_mappings(state, &request.command)?;
    let candidate = crate::transaction::prepare_resource_path_candidate(state, &request.command)?;
    refs::require(
        state.tombstones == candidate.state.tombstones,
        "folder path candidate changed resource archive",
    )?;
    // 不按 affected 是否为空降级：某个含资产的 root 可以 noop，同时另一个空 root 移动。
    // 原 reducer 的完整 root Diff（含 reverse 的 after-path）必须原样保留。
    Ok(ProjectChangeSet::from_states(
        change_id,
        &request.label,
        None,
        state,
        &candidate.state,
        candidate.forward,
        candidate.reverse,
        capability,
        ProjectDependencyImpact {
            affected_assets: candidate.affected.into_iter().collect(),
            blocking_dependents: Vec::new(),
        },
    )
    .with_project_view_requirement(&state.catalog)
    .with_additional_requirements(requirements))
}

/// 共享调用方必须在可泄漏 prefix/collision 等错误前，对这些要求完成授权。
/// 只读取原 root 与原资产的包含关系；不查询 root 存在性或目标占用。
/// noop root 中的资产也必须具有原命令的读写能力。
pub(crate) fn resource_path_requirements(
    state: &ProjectResourceState,
    command: &ProjectCommand,
    budget: &mut refs::Budget,
) -> Result<Vec<AuthorizationRequirement>, ProjectCommandError> {
    let (targets, capability) = folder_targets(command)?;
    let root_bytes = targets.iter().try_fold(0u64, |total, target| {
        let ProjectEntryRef::Folder { path } = target else {
            unreachable!("folder targets checked above")
        };
        total
            .checked_add(path.as_str().len() as u64)
            .ok_or_else(|| refs::budget("folder root authorization paths"))
    })?;
    let asset_bytes = state
        .catalog
        .assets
        .values()
        .try_fold(0u64, |total, asset| {
            total
                .checked_add(asset.path.as_str().len() as u64)
                .ok_or_else(|| refs::budget("folder root authorization asset paths"))
        })?;
    let work = root_bytes
        .checked_mul(state.catalog.assets.len() as u64)
        .and_then(|n| n.checked_add(asset_bytes.checked_mul(targets.len() as u64)?))
        .and_then(|n| n.checked_add((targets.len() as u64).checked_mul(256)?))
        .ok_or_else(|| refs::budget("folder root authorization scan"))?;
    budget.work(work)?;
    // project scope 与每个 owner 最多两个 asset scope；预留真实 ScopePath 容器峰值。
    let upper = (state.catalog.assets.len() as u64)
        .checked_mul(2)
        .and_then(|n| n.checked_add(2))
        .and_then(|n| n.checked_mul(2048))
        .ok_or_else(|| refs::budget("folder root authorization metadata"))?;
    budget.resident(upper)?;
    budget.stage(upper)?;
    let mut required = vec![
        AuthorizationRequirement::project(&state.catalog, "project.view"),
        AuthorizationRequirement::project(&state.catalog, capability),
    ];
    for (&id, asset) in &state.catalog.assets {
        if targets.iter().any(|target| {
            let ProjectEntryRef::Folder { path } = target else {
                unreachable!("folder targets checked above")
            };
            within(asset.path.as_str(), path.as_str())
        }) {
            required.push(AuthorizationRequirement::asset(
                &state.catalog,
                "asset.view",
                id,
            ));
            required.push(AuthorizationRequirement::asset(
                &state.catalog,
                capability,
                id,
            ));
        }
    }
    required.sort();
    required.dedup();
    Ok(required)
}

/// 返回全部原 Folder roots 的 before/after，包括 same-parent noop。
/// 调用方先为集合复制和路径构造预收费，并先完成 resource_path_requirements 授权。
/// 所有存在性、包含关系和目标父目录都从原 state 读取，不解释候选产物。
pub(crate) fn folder_root_mappings(
    state: &ProjectResourceState,
    command: &ProjectCommand,
) -> Result<Vec<(AssetPath, AssetPath)>, ProjectCommandError> {
    let (targets, _) = folder_targets(command)?;
    crate::transaction::validate_target_batch(targets)?;
    for target in targets {
        let ProjectEntryRef::Folder { path } = target else {
            unreachable!("folder targets checked above")
        };
        require_path_bound(path)?;
        if !state.folder_exists(path) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::TargetNotFound,
                format!("folder {}", path.as_str()),
            ));
        }
    }
    if let ProjectCommand::MoveEntries { destination, .. } = command {
        if let ProjectEntryRef::Folder { path } = destination {
            require_path_bound(path)?;
            if targets.iter().any(|target| {
                let ProjectEntryRef::Folder { path: root } = target else {
                    unreachable!("folder targets checked above")
                };
                within(path.as_str(), root.as_str())
            }) {
                return Err(refs::invalid("folder cannot be moved into itself"));
            }
        }
        // 同时核跨项目 root、Asset 目标与缺失目标；仍只读原 state。
        crate::transaction::destination_folder(state, destination)?;
    }
    let mut mappings = Vec::with_capacity(targets.len());
    for target in targets {
        let ProjectEntryRef::Folder { path } = target else {
            unreachable!("folder targets checked above")
        };
        let next = match command {
            ProjectCommand::RenameEntry { name, .. } => {
                let parent = match path.as_str().rsplit_once('/') {
                    Some((parent, _)) => ProjectEntryRef::Folder {
                        path: AssetPath::new(parent).map_err(|e| refs::invalid(e.to_string()))?,
                    },
                    None => ProjectEntryRef::Project {
                        id: state.catalog.project_id,
                    },
                };
                crate::transaction::child_path(state, &parent, name)?
            }
            ProjectCommand::MoveEntries { destination, .. } => {
                let leaf = path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .expect("validated path leaf");
                // Move 不把既有合法路径 leaf 当新名称再校验；与原 reducer 的 join 规则一致。
                let parent = crate::transaction::destination_folder(state, destination)?;
                let value =
                    parent.map_or_else(|| leaf.to_owned(), |parent| format!("{parent}/{leaf}"));
                AssetPath::new(value).map_err(|error| refs::invalid(error.to_string()))?
            }
            _ => unreachable!("folder path command checked above"),
        };
        require_path_bound(&next)?;
        mappings.push((path.clone(), next));
    }
    Ok(mappings)
}

fn folder_targets(
    command: &ProjectCommand,
) -> Result<(&[ProjectEntryRef], &'static str), ProjectCommandError> {
    let (targets, capability) = match command {
        ProjectCommand::RenameEntry { target, .. } => {
            (std::slice::from_ref(target), "project.resource.rename")
        }
        ProjectCommand::MoveEntries { targets, .. } => {
            (targets.as_slice(), "project.resource.move")
        }
        _ => return Err(unsupported()),
    };
    if targets.is_empty() {
        return Err(refs::invalid("at least one target is required"));
    }
    if targets.len() > crate::PROJECT_FOLDERS_MAX_COUNT {
        return Err(refs::budget("folder path root count"));
    }
    if !targets
        .iter()
        .all(|target| matches!(target, ProjectEntryRef::Folder { .. }))
    {
        return Err(unsupported());
    }
    Ok((targets, capability))
}

fn unsupported() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::Unsupported,
        "reference folder paths require only Folder roots; Asset roots use the asset path producer",
    )
}

fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn require_path_bound(path: &AssetPath) -> Result<(), ProjectCommandError> {
    if path.as_str().len() > crate::PROJECT_FOLDERS_MAX_PATH_BYTES {
        Err(refs::budget("folder path byte bound"))
    } else {
        Ok(())
    }
}

fn reserve_candidate(
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    targets: usize,
    budget: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    // 原 rewrite 会为每个 root 构造/复制完整目录集合及新 prefix。
    let copies = (targets as u64)
        .checked_mul(8)
        .and_then(|n| n.checked_add(4))
        .ok_or_else(|| refs::budget("folder path candidate copies"))?;
    super::reference_folders::reserve_state(state, copies, budget)?;
    super::reference_settings::reserve_catalog_copy(&state.catalog, 4, budget)?;
    let added_prefix = match &request.command {
        ProjectCommand::RenameEntry { name, .. } => name.len() as u64,
        ProjectCommand::MoveEntries {
            destination: ProjectEntryRef::Folder { path },
            ..
        } => path.as_str().len() as u64,
        _ => 0,
    };
    let path_upper = (crate::PROJECT_FOLDERS_MAX_PATH_BYTES as u64)
        .checked_add(added_prefix)
        .and_then(|n| n.checked_add(512))
        .ok_or_else(|| refs::budget("folder path constructed prefix bound"))?;
    let upper = (state.folders.len() as u64)
        .checked_add(state.catalog.assets.len() as u64)
        .and_then(|n| n.checked_add(targets as u64))
        .and_then(|n| n.checked_mul(path_upper))
        .and_then(|n| n.checked_mul(copies))
        .and_then(|n| n.checked_add((request.label.len() as u64).checked_mul(4)?))
        .ok_or_else(|| refs::budget("folder path rewritten prefix/batch upper"))?;
    budget.work(upper)?;
    budget.stage(upper)?;
    budget.resident(upper)?;
    for copy in state.working_copies.values() {
        let bound = copy.bytes.size_upper_bound() as u64;
        budget.work(
            bound
                .checked_mul(2)
                .ok_or_else(|| refs::budget("folder path validation bodies"))?,
        )?;
        if !copy.bytes.is_materialized() {
            let allocation = bound
                .checked_mul(2)
                .ok_or_else(|| refs::budget("folder path body materialization"))?;
            budget.resident(allocation)?;
            budget.stage(allocation)?;
            copy.bytes.materialize(bound as usize)?;
            refs::require(
                copy.bytes.capacity() as u64 <= allocation,
                "folder path body encoder capacity",
            )?;
        }
    }
    Ok(())
}
