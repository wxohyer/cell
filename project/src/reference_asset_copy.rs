//! 正式Copy的reference纯候选入口；统一builder拥有归一、根、proof、历史和发布。
use std::sync::Arc;

use cell_storage::AsyncStorage;
use chrono::{DateTime, Utc};

use crate::{
    ProjectCommand, ProjectCommandError, ProjectCommandRequest, ProjectDomainAdapter,
    ProjectErrorCode, ProjectResourceState, copy, reference_format as refs,
};

/// 时刻与CID来自原prepare，pending及budget均是该source原作业，不能另建预算或重分配ID。
pub(crate) async fn prepare_reference_copy<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    request: &ProjectCommandRequest,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    pending: &refs::ObjectBatch,
    owners: &std::collections::BTreeMap<db::AssetId, refs::AuthorOwner>,
    at: DateTime<Utc>,
    budget: &mut refs::Budget,
) -> Result<copy::PreparedReferenceCopy, ProjectCommandError> {
    let ProjectCommand::DuplicateAssets { assets, .. } = &request.command else {
        return Err(refs::invalid("reference Copy requires DuplicateAssets"));
    };
    refs::require(
        !assets.is_empty() && assets.len() <= refs::MAX_ACTIVE_AUTHORS,
        "reference Copy selection count",
    )?;
    let active = state
        .catalog
        .assets
        .len()
        .checked_add(assets.len())
        .ok_or_else(|| refs::budget("copy active owner count"))?;
    if active > refs::MAX_ACTIVE_AUTHORS {
        return Err(refs::budget("reference active author owner limit"));
    }
    let known = state
        .catalog
        .assets
        .len()
        .checked_add(state.catalog.retired_assets.len())
        .and_then(|n| n.checked_add(assets.len()))
        .ok_or_else(|| refs::budget("copy known owner count"))?;
    if known > refs::MAX_KNOWN_RESOURCE_IDENTITIES {
        return Err(refs::budget("reference known identity limit"));
    }
    // 目录依赖也属于原来源；不悄悄抹去外部、Library、Shared边来让validator通过。
    for edge in &state.catalog.dependencies {
        if assets.contains(&edge.source) && !assets.contains(&edge.target) {
            return Err(unsupported(
                "copy external dependencies are outside the reference profile",
            ));
        }
    }
    // clone、路径、闭包表、Diff/from_states的实际metadata都先占原预算。
    super::reference_settings::reserve_catalog_copy(&state.catalog, 4, budget)?;
    super::reference_folders::reserve_state(state, 4, budget)?;
    let metadata = (request.label.len() as u64)
        .checked_add(request.merge_key.as_ref().map_or(0, |value| value.len()) as u64)
        .and_then(|n| n.checked_mul(16))
        .and_then(|n| n.checked_add(64 * 1024))
        .ok_or_else(|| refs::budget("copy proposal metadata"))?;
    budget.work(metadata)?;
    budget.stage(metadata)?;
    budget.resident(metadata)?;
    for owner in assets {
        let record = state
            .catalog
            .assets
            .get(owner)
            .ok_or_else(|| refs::invalid("copy source is not active"))?;
        crate::external_plan::authorize(state, &request.principal, "asset.view", Some(*owner))?;
        let mut matching = adapters
            .iter()
            .filter(|adapter| adapter.supports(&record.kind));
        let adapter = matching
            .next()
            .ok_or_else(|| unsupported("copy source domain not registered"))?;
        if matching.next().is_some() {
            return Err(unsupported("copy source domain is ambiguous"));
        }
        refs::descriptor(adapter.as_ref())?;
        let descriptor = adapter
            .persistence_descriptor()
            .ok_or_else(|| unsupported("copy source canonical profile missing"))?;
        let body = state
            .working_copies
            .get(owner)
            .ok_or_else(|| refs::invalid("copy source author image missing"))?;
        let bound = body.bytes.size_upper_bound() as u64;
        refs::require(
            bound > 0 && bound <= descriptor.max_body_bytes,
            "copy author input bound",
        )?;
        if adapter
            .duplicate_document_size_upper_bound(bound as usize)
            .is_none()
        {
            return Err(unsupported("copy source has no bounded duplicate codec"));
        }
        let capacity = bound
            .checked_mul(2)
            .and_then(|n| n.checked_add(128))
            .ok_or_else(|| refs::budget("copy source materialization capacity"))?;
        // materialize之前消费；typed encoder/native临时堆受可信codec合同而非RSS沙箱限制。
        budget.work(
            capacity
                .checked_mul(8)
                .ok_or_else(|| refs::budget("copy source passes"))?,
        )?;
        budget.stage(capacity)?;
        budget.resident(capacity)?;
        let bytes = body.bytes.materialize(descriptor.max_body_bytes as usize)?;
        if body.bytes.capacity() as u64 > capacity {
            return Err(refs::budget(
                "copy source materialization returned excess capacity",
            ));
        }
        refs::require(
            body.domain == adapter.domain().as_str(),
            "copy source domain identity",
        )?;
        adapter.validate_document(bytes)?;
    }
    // 原copier保留remapped版本库；新目标的pinNone/SavedAbsent/dirty由共同builder归一。
    copy::prepare_copy_recorded(
        storage,
        state,
        request,
        adapters,
        at,
        Some(copy::ReferenceCopyContext {
            pending,
            owners,
            budget,
        }),
    )
    .await
}

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}
