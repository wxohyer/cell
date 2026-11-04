//! 保存目标的共同纯规则；候选pin尚须原Saved anchor/image实际读取证明。
use super::*;
use crate::reference_format as refs;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn same_saved(a: &refs::SavedOwner, b: &refs::SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
pub(crate) fn same_optional_saved(
    a: Option<&refs::SavedOwner>,
    b: Option<&refs::SavedOwner>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_saved(a, b),
        (None, None) => true,
        _ => false,
    }
}
/// 优先原逻辑exact pin，再原实际physical exact pin；不是仅按正文hash搜索版本。
pub(crate) fn reusable_candidate(
    author: &refs::AuthorOwner,
    logical: Option<&refs::SavedOwner>,
    physical: Option<&refs::SavedOwner>,
) -> Option<refs::SavedOwner> {
    logical
        .filter(|s| {
            s.owner == author.owner
                && s.image == author.image
                && s.author_revision == author.revision
        })
        .or_else(|| {
            physical.filter(|s| {
                s.owner == author.owner
                    && s.image == author.image
                    && s.author_revision == author.revision
            })
        })
        .cloned()
}
pub(crate) fn require_partial_target(
    command: &ProjectCommand,
    author: &ProjectResourceState,
    selected: &db::ResourceCatalog,
    physical: &ProjectResourceState,
) -> Result<(), ProjectCommandError> {
    let required = match command {
        ProjectCommand::CommitWorkingCopy { asset, .. } => {
            if !author.catalog.assets.contains_key(asset) {
                return Err(refs::invalid("document author owner missing"));
            }
            Some(*asset)
        }
        ProjectCommand::SaveSettings => author.entrypoints.get("main").copied(),
        _ => None,
    };
    if let Some(owner) = required {
        if !physical.catalog.assets.contains_key(&owner)
            || (matches!(command, ProjectCommand::CommitWorkingCopy { .. })
                && !selected.assets.contains_key(&owner))
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "requires_SaveAll: isolated save target is absent from selected/physical inventory",
            ));
        }
    }
    Ok(())
}
/// 每一维皆被原scope覆盖，才可把冻结expected解释为全项目已保存前缀。
pub(crate) fn covers_frozen_author(
    command: &ProjectCommand,
    owners: &BTreeMap<db::AssetId, refs::AuthorOwner>,
    saved: &BTreeMap<db::AssetId, refs::SavedOwner>,
    metadata_dirty: bool,
    settings_dirty: bool,
) -> bool {
    if matches!(command, ProjectCommand::SaveAll) {
        return true;
    }
    if metadata_dirty {
        return false;
    }
    if settings_dirty && !matches!(command, ProjectCommand::SaveSettings) {
        return false;
    }
    owners.iter().all(|(id, author)| {
        let already = saved
            .get(id)
            .is_some_and(|s| s.image == author.image && s.author_revision == author.revision);
        already || matches!(command,ProjectCommand::CommitWorkingCopy { asset, .. } if asset == id)
    })
}

pub(crate) fn same_resource_business(a: &db::ResourceCatalog, b: &db::ResourceCatalog) -> bool {
    a.project_id == b.project_id
        && a.dependencies == b.dependencies
        && a.assets.len() == b.assets.len()
        && a.assets.iter().all(|(id, value)| {
            b.assets.get(id).is_some_and(|other| {
                value.id == other.id
                    && value.kind == other.kind
                    && value.path == other.path
                    && value.display_name == other.display_name
                    && value.tags == other.tags
                    && value.created_at == other.created_at
            })
        })
}

/// 已核typed root给出的序列化小界；descriptor ceiling只是拒绝门，不是每次固定申请量。
pub(crate) fn canonical_typed_body(
    adapter: &dyn ProjectDomainAdapter,
    owner: db::AssetId,
    body: &crate::ProjectDocumentBytes,
    b: &mut refs::Budget,
) -> Result<Vec<u8>, ProjectCommandError> {
    crate::domain_preparation::prepare_environment(adapter, b)?;
    let descriptor = adapter
        .persistence_descriptor()
        .ok_or_else(|| refs::invalid("canonical typed descriptor missing"))?;
    let typed = body
        .working_state()
        .ok_or_else(|| refs::invalid("canonical typed root missing"))?;
    refs::require(
        typed.schema() == descriptor.working_schema,
        "canonical typed schema mismatch",
    )?;
    let bound = (body
        .size_upper_bound()
        .max(typed.encoded_size_upper_bound())) as u64;
    refs::require(
        bound <= descriptor.max_body_bytes,
        "canonical typed actual upper exceeds descriptor",
    )?;
    let capacity = bound
        .checked_mul(2)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| refs::budget("canonical typed capacity upper"))?;
    let upper = bound
        .checked_mul(16)
        .and_then(|n| n.checked_add(65536))
        .ok_or_else(|| refs::budget("canonical typed native upper"))?;
    // The decode/validation/encoding workspace still needs the original
    // Work/Stage upper. An existing immutable OnceLock buffer is only borrowed;
    // this call always owns a new returned Vec. Capture before admission: the
    // OnceLock cannot be cleared, and a concurrent false-to-true transition
    // can only conservatively overpay for input, never omit a new allocation.
    let may_materialize = !body.is_materialized();
    let input_resident = if may_materialize { bound } else { 0 };
    let resident = input_resident
        .checked_add(capacity)
        .ok_or_else(|| refs::budget("canonical typed resident upper"))?;
    b.with_escrow(
        refs::BudgetAllowance {
            visits: 0,
            logical_io: 0,
            work: upper
                .checked_mul(3)
                .ok_or_else(|| refs::budget("canonical typed work upper"))?,
            stage: upper,
            resident,
        },
        |scope| {
            scope.work(
                bound
                    .checked_mul(3)
                    .ok_or_else(|| refs::budget("canonical typed source passes"))?,
            )?;
            scope.stage(bound)?;
            let bytes = body.materialize(bound as usize)?;
            if may_materialize {
                scope.resident(bytes.len() as u64)?;
            }
            let result = refs::canonical_author_content(adapter, owner, bytes)?;
            #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
            if (result.len() as u64 > bound || result.capacity() as u64 > capacity)
                && std::env::var_os("CELL_REFERENCE_BUDGET_TRACE").as_deref()
                    == Some(std::ffi::OsStr::new("1"))
            {
                eprintln!(
                    "CANONICAL_TYPED_BOUND_FAIL owner={owner} body_upper={} typed_upper={} source_len={} result_len={} result_capacity={} length_bound={bound} capacity_bound={capacity}",
                    body.size_upper_bound(),
                    typed.encoded_size_upper_bound(),
                    bytes.len(),
                    result.len(),
                    result.capacity(),
                );
            }
            refs::require(
                result.len() as u64 <= bound && result.capacity() as u64 <= capacity,
                "canonical result violates actual typed length/capacity bound",
            )?;
            scope.work(result.len() as u64)?;
            scope.stage(
                (result.capacity() as u64)
                    .checked_mul(2)
                    .ok_or_else(|| refs::budget("canonical actual staged capacity"))?,
            )?;
            scope.resident(result.capacity() as u64)?;
            Ok(result)
        },
    )
}

/// 历史known lookup可跨active/retired；某一层的真正Archive必须只拥有该层retired。
pub(crate) fn validate_archive_layer(
    archive: &refs::ResourceArchive,
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    super::reference_resource_archive::validate_archive_metadata(archive, catalog, b)?;
    refs::require(
        archive
            .entries
            .iter()
            .flat_map(|entry| &entry.assets)
            .all(|record| {
                catalog.retired_assets.contains_key(&record.id)
                    && !catalog.assets.contains_key(&record.id)
            }),
        "Archive owner is active in the same metadata layer",
    )
}

/// 原scope的真实physical pin差异；新record必然不同，不能因尚未分配id而免权。
pub(crate) fn physical_changed_owners(
    command: &ProjectCommand,
    owners: &BTreeMap<db::AssetId, refs::AuthorOwner>,
    logical: &BTreeMap<db::AssetId, refs::SavedOwner>,
    physical: &BTreeMap<db::AssetId, refs::SavedOwner>,
) -> BTreeSet<db::AssetId> {
    let all = matches!(command, ProjectCommand::SaveAll);
    let mut changed = BTreeSet::new();
    if all {
        changed.extend(
            physical
                .keys()
                .filter(|id| !owners.contains_key(id))
                .copied(),
        );
    }
    for (id, author) in owners {
        let targeted =
            all || matches!(command,ProjectCommand::CommitWorkingCopy{asset,..}if asset==id);
        if !targeted {
            continue;
        }
        let desired = reusable_candidate(author, logical.get(id), physical.get(id));
        if desired
            .as_ref()
            .is_none_or(|s| !same_optional_saved(physical.get(id), Some(s)))
        {
            changed.insert(*id);
        }
    }
    changed
}

/// 发布时间是known identity的单调库事实；SparseAbsent只清逻辑pin，不回退时间。
pub(crate) fn retain_publication_times(
    catalog: &mut db::ResourceCatalog,
    published: &db::ResourceCatalog,
) -> Result<(), ProjectCommandError> {
    refs::require(
        catalog.project_id == published.project_id,
        "publication time project identity",
    )?;
    for (id, old) in published.assets.iter().chain(&published.retired_assets) {
        let current = if let Some(value) = catalog.assets.get_mut(id) {
            value
        } else {
            catalog
                .retired_assets
                .get_mut(id)
                .ok_or_else(|| refs::invalid("published time known identity missing"))?
        };
        refs::require(
            current.id == old.id
                && current.kind == old.kind
                && current.created_at == old.created_at,
            "publication time static known identity",
        )?;
        current.updated_at = current.updated_at.max(old.updated_at);
    }
    catalog.updated_at = catalog.updated_at.max(published.updated_at);
    Ok(())
}

#[cfg(test)]
#[path = "reference_resource_save_budget_tests.rs"]
mod canonical_budget_tests;
