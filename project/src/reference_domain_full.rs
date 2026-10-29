//! 原 owned resource prepare 中的完整领域候选；不持 Session 锁、不创建新预算或作者。
use super::*;
use crate::reference_format as refs;

pub(crate) enum PreparedDomainAction {
    Typed(crate::ProjectDomainDeltaResult),
    Full(refs::DomainStage),
    Noop,
}

/// 上界只读取已有 owning root 的缓存计数；准入 work 在真实检查前扣。
pub(crate) fn upper_plan(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
) -> Result<Option<crate::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
    let upper = if adapter.supports_full_action(action) {
        let upper = adapter
            .full_action_upper_bound(asset, body, revision, action, request_bytes)?
            .ok_or_else(|| refs::invalid("Full producer has no bounded preparation profile"))?;
        let profile = adapter
            .persistence_descriptor()
            .ok_or_else(|| refs::invalid("Full descriptor missing"))?;
        refs::require(
            upper.output_bytes > 0
                && upper.output_bytes <= profile.max_body_bytes
                && upper.paired_diff_bytes > 0
                && upper.paired_diff_bytes <= profile.max_paired_diff_bytes,
            "Full output/Diff upper exceeds registered profile",
        )?;
        Some(upper)
    } else {
        None
    };
    Ok(upper)
}

pub(crate) fn admit(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    b: &mut refs::Budget,
) -> Result<Option<crate::ProjectDomainFullActionUpperBound>, ProjectCommandError> {
    let upper = upper_plan(adapter, asset, body, revision, action, request_bytes)?;
    if let Some(upper) = upper {
        b.work(upper.admission_work_units)?;
        b.stage(upper.admission_staged_bytes)?;
        b.resident(upper.admission_resident_bytes)?;
    }
    adapter.validate_persistent_action(asset, body, revision, action)?;
    Ok(upper)
}
pub(crate) fn combined_upper(
    upper: crate::ProjectDomainFullActionUpperBound,
) -> Result<refs::BudgetAllowance, ProjectCommandError> {
    // Cold 原因重算也不能接受 A/F 合计本就超过原 Hot 的上界；不重复扣 A。
    let work = upper
        .admission_work_units
        .checked_add(upper.work_units)
        .ok_or_else(|| refs::budget("Full combined work upper"))?;
    let stage = upper
        .admission_staged_bytes
        .checked_add(upper.staged_bytes)
        .ok_or_else(|| refs::budget("Full combined stage upper"))?;
    let resident = upper
        .admission_resident_bytes
        .checked_add(upper.resident_bytes)
        .ok_or_else(|| refs::budget("Full combined resident upper"))?;
    refs::require(
        work <= 256 << 20 && stage <= 64 << 20 && resident <= 64 << 20,
        "Full phases exceed original Hot profile",
    )?;
    Ok(refs::BudgetAllowance {
        visits: 0,
        logical_io: 0,
        work,
        stage,
        resident,
    })
}

pub(crate) fn reserve(
    upper: crate::ProjectDomainFullActionUpperBound,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    combined_upper(upper)?;
    b.work(upper.work_units)?;
    b.stage(upper.staged_bytes)?;
    b.resident(upper.resident_bytes)
}

pub(crate) fn prepare(
    input: &mut super::reference_resource_prepare::ResourcePreparationInput,
    witness: &refs::FrozenResourceSource,
    verified: &refs::ObjectBatch,
) -> Result<Option<PreparedDomainAction>, ProjectCommandError> {
    let ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &input.request.command.command
    else {
        return Ok(None);
    };
    let adapter = refs::adapter(&input.source, *asset, &input.domains)?.clone();
    if !adapter.supports_full_action(action) {
        return Ok(None);
    }
    let profile = adapter
        .persistence_descriptor()
        .ok_or_else(|| refs::invalid("Full descriptor missing"))?;
    refs::require(
        profile.operations.contains(&action.operation.as_str()),
        "Full action outside registered operations",
    )?;
    let copy = input
        .source
        .working_copies
        .get(asset)
        .ok_or_else(|| refs::invalid("Full source author root missing"))?;
    let body = copy
        .bytes
        .working_state()
        .filter(|s| s.schema() == profile.working_schema)
        .ok_or_else(|| refs::invalid("Full source owning schema unavailable"))?;
    let upper = admit(
        adapter.as_ref(),
        *asset,
        body.as_ref(),
        copy.revision,
        action,
        input.request_bytes,
        &mut input.budget,
    )?
    .ok_or_else(|| refs::invalid("Full bounds missing"))?;
    if adapter.supports_incremental_action(action) {
        // 唯一 typed prepare；任何 Err 原样返回，只有合法 None 可走 Full。
        if let Some(applied) = body.prepare_action(*asset, copy.revision, action)? {
            return Ok(Some(PreparedDomainAction::Typed(applied)));
        }
    }
    reserve(upper, &mut input.budget)?;
    refs::require(
        body.referenced_assets().is_empty(),
        "Full first profile rejects source dependencies",
    )?;
    let before = input
        .owners
        .get(asset)
        .ok_or_else(|| refs::invalid("Full source Image missing"))?;
    let binding = refs::author_binding(&input.request, &mut input.budget)?;
    let allocation = adapter.requires_local_identity_allocation(action).then(|| {
        refs::derive_domain_allocation(
            input.source.catalog.project_id,
            &input.request.command,
            binding,
            *asset,
            before.image,
        )
    });
    let kind = &input
        .source
        .catalog
        .assets
        .get(asset)
        .ok_or_else(|| refs::invalid("Full owner missing"))?
        .kind;
    let mut context = crate::ProjectDomainActionContext::new(
        input.source.catalog.project_id,
        *asset,
        kind,
        input.request.command.expected_revision,
    )?;
    if let Some(nonce) = allocation {
        context = context.with_allocated_identity(nonce);
    }
    // 先受原声明上界准入，再按当前完整根物化；不会退回旧 canonical baseline。
    refs::require(
        copy.bytes.size_upper_bound() as u64 <= profile.max_body_bytes,
        "Full input bound",
    )?;
    copy.bytes.materialize(profile.max_body_bytes as usize)?;
    let id = refs::derive_change(
        input.source.catalog.project_id,
        &input.request.command,
        binding,
        *asset,
        before.image,
    );
    let change = crate::transaction::prepare_reference_full_change_set(
        &input.source,
        *asset,
        action,
        &input.request.command.label,
        adapter.as_ref(),
        &input.request.command.principal,
        &Default::default(),
        &context,
        id,
        upper,
        None,
    )?;
    if change.is_verified_domain_noop() {
        return Ok(Some(PreparedDomainAction::Noop));
    }
    let producer = crate::entry_origin::EntryProducer::from_validated_request(
        input.source.catalog.project_id,
        &input.request.command,
        crate::entry_origin::ProducerKind::SessionCommand,
        Some(input.request.expected.into()),
    );
    let change = change.with_fresh_entry_producer(producer)?;
    let stage = refs::stage_domain_full(
        refs::DomainFullSource {
            project: input.source.catalog.project_id,
            author: &input.author,
            images: &input.images,
            owners: &input.owners,
            selections: &input.selections,
            witness,
            verified,
        },
        &input.source,
        &input.request,
        change,
        adapter.as_ref(),
        allocation,
        upper,
        &mut input.budget,
    )?;
    Ok(Some(PreparedDomainAction::Full(stage)))
}

/// Cold cause 的成功费用只归属实际已验证输入与新留存 Diff/元数据；不永久收临时峰值。
/// 两个 root 已由 owning Images cache 保留，constructor 复用它们，不再留第二份 after root。
pub(crate) fn settle_cold_replay(
    b: &mut refs::Budget,
    before: &crate::ProjectDocumentBytes,
    after: &crate::ProjectDocumentBytes,
    request_bytes: u64,
    paired_diff_bytes: u64,
) -> Result<(), ProjectCommandError> {
    let metrics = |body: &crate::ProjectDocumentBytes| {
        body.working_state()
            .and_then(|root| root.preparation_metrics())
    };
    let (Some(old), Some(new)) = (metrics(before), metrics(after)) else {
        // 未登记实际根投影的测试/其它 opt-in producer 不获得免费信用，仍消费全部原 upper。
        return crate::domain_preparation::burn_remaining(b);
    };
    use crate::domain_preparation::{checked_mul as mul, checked_sum as sum};
    let bodies = sum(&[old.canonical_bytes, new.canonical_bytes])?;
    let snapshots = sum(&[old.snapshot_bytes, new.snapshot_bytes])?;
    let schemas = sum(&[old.static_schema_bytes, new.static_schema_bytes])?;
    let style_work = sum(&[old.style_work_units, new.style_work_units])?;
    let style_stage = sum(&[old.style_staged_bytes, new.style_staged_bytes])?;
    let work = sum(&[
        mul(bodies, 8)?,
        mul(snapshots, 4)?,
        mul(request_bytes, 4)?,
        mul(paired_diff_bytes, 8)?,
        mul(schemas, 4)?,
        mul(style_work, 8)?,
    ])?;
    let stage = sum(&[
        mul(bodies, 4)?,
        mul(snapshots, 2)?,
        mul(request_bytes, 4)?,
        mul(paired_diff_bytes, 4)?,
        mul(schemas, 2)?,
        mul(style_stage, 8)?,
    ])?;
    // Root/canonical/snapshot/CSS临时值在同步scope结束释放；只有原完整Diff、操作与Ref/标签保留。
    let rows = sum(&[old.snapshot_rows, new.snapshot_rows])?;
    let retained = sum(&[
        mul(paired_diff_bytes, 8)?,
        mul(rows, 256)?,
        mul(request_bytes, 4)?,
        4096,
    ])?;
    crate::domain_preparation::charge(b, work, stage, retained)
}
