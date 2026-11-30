//! 原 owned resource prepare 中的完整领域候选；不持 Session 锁、不创建新预算或作者。
use super::*;
use crate::{ProjectResourceOperation, reference_format as refs};
#[path = "hot_typed_ownership.rs"]
pub(crate) mod hot_typed_ownership;
#[path = "domain_result_allocation.rs"]
mod result_allocation;
pub(crate) use result_allocation::Projection as DomainResultAllocation;

#[cfg(feature = "memory-first-authoring")]
pub(crate) enum PreparedDomainAction {
    Typed(crate::ProjectDomainDeltaResult),
    Full(refs::DomainStage),
    Noop,
}

pub(super) fn phase_error(phase: &str, mut error: ProjectCommandError) -> ProjectCommandError {
    error.message = format!("{phase}: {}", error.message);
    error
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

/// 独立 A 只依赖原 typed root/request。默认 None 保留既有未 opt-in 路线。
#[allow(clippy::too_many_arguments)]
pub(crate) fn reserve_typed_try(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    b: &mut refs::Budget,
) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
    let upper = typed_try_upper(adapter, asset, body, revision, action, request_bytes, b)?;
    if let Some(upper) = upper {
        typed_allowance(upper)?;
        crate::domain_preparation::charge(
            b,
            upper.work_units,
            upper.staged_bytes,
            upper.resident_bytes,
        )?;
    }
    adapter.validate_persistent_action(asset, body, revision, action)?;
    Ok(upper)
}

/// Charge once for the visitor on this root and request. Keep this separate
/// from optional reuse's handling of a domain quote error: insufficient Work
/// must propagate before the visitor can run.
pub(crate) fn scoped_typed_quote<T>(
    body: &dyn crate::ProjectDomainWorkingState,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    b: &mut refs::Budget,
    visit: impl FnOnce() -> Result<T, ProjectCommandError>,
) -> Result<Result<T, ProjectCommandError>, ProjectCommandError> {
    let work = body.prepare_quote_work_upper(action, request_bytes)?;
    let input = if body.requires_prepare_input_budget_for(action) {
        request_bytes
    } else {
        0
    };
    let scratch = body.prepare_quote_scratch_upper(action, request_bytes)?;
    crate::domain_preparation::with_quote(b, work.max(input), scratch, visit)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn typed_try_upper(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    b: &mut refs::Budget,
) -> Result<Option<crate::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
    let upper = if adapter.supports_incremental_action(action) {
        scoped_typed_quote(body, action, request_bytes, b, || {
            adapter.typed_action_upper_bound(asset, body, revision, action, request_bytes)
        })??
    } else {
        None
    };
    Ok(upper)
}

/// Phase A of one actual command; no transfer of credit across jobs or awaits.
/// The Domain consumer separately admits its Core-owned shell and receipt.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_hot_typed(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    context: &crate::ProjectDomainPrepareContext,
    upper: Option<crate::ProjectDomainTypedActionUpperBound>,
    b: &mut refs::Budget,
) -> Result<(Option<crate::ProjectDomainDeltaResult>, bool), ProjectCommandError> {
    let prepare = || {
        adapter.validate_persistent_action(asset, body, revision, action)?;
        if adapter.supports_incremental_action(action) {
            body.prepare_action_with_context(asset, revision, action, Some(context))
        } else {
            Ok(None)
        }
    };
    let Some(upper) = upper else {
        return Ok((prepare()?, false));
    };
    let allowance = typed_allowance(upper)?;
    if !body.supports_native_hot_typed_settlement_for(action) {
        crate::domain_preparation::charge(b, allowance.work, allowance.stage, allowance.resident)?;
        return Ok((prepare()?, false));
    }
    crate::domain_preparation::escrow(b, allowance, |scope| {
        let applied = prepare()?;
        let Some(value) = applied
            .as_ref()
            .filter(|v| !v.diff.changes.is_empty() && !v.reverse_diff.changes.is_empty())
        else {
            crate::domain_preparation::burn_remaining(scope)?;
            return Ok((applied, false));
        };
        let delta = result_allocation::delta(&value.delta)?;
        let forward = result_allocation::semantic_diff(&value.diff)?;
        let reverse = result_allocation::semantic_diff(&value.reverse_diff)?;
        let bytes = crate::domain_preparation::checked_sum(&[
            size_of::<crate::ProjectDomainDeltaResult>() as u64,
            delta.bytes,
            forward.bytes,
            reverse.bytes,
        ])?;
        // Includes the later forward-Diff sizing walk needed by the history
        // wrapper. Its work is prepaid before returning to an owned job.
        scope.work(crate::domain_preparation::checked_sum(&[
            delta.work,
            forward.work,
            reverse.work,
            forward.work,
        ])?)?;
        crate::domain_preparation::charge(
            scope,
            scope.remaining_allowance().work,
            allowance.stage,
            bytes,
        )?;
        Ok((applied, true))
    })
}
fn typed_allowance(
    upper: crate::ProjectDomainTypedActionUpperBound,
) -> Result<refs::BudgetAllowance, ProjectCommandError> {
    refs::require(
        upper.work_units <= refs::Budget::HOT_WORK_UNITS
            && upper.staged_bytes <= 64 << 20
            && upper.resident_bytes <= 64 << 20,
        "typed A exceeds original Hot profile",
    )?;
    Ok(refs::BudgetAllowance {
        visits: 0,
        logical_io: 0,
        work: upper.work_units,
        stage: upper.staged_bytes,
        resident: upper.resident_bytes,
    })
}

pub(crate) fn temporary_delta_allocation(
    value: &serde_json::Value,
    bounded: bool,
) -> Result<DomainResultAllocation, ProjectCommandError> {
    if bounded {
        result_allocation::delta(value)
    } else {
        Ok(Default::default())
    }
}

/// 原已验证请求只移入同一Cold作业的Arc；调用方须在分配前向原预算预收。
pub(crate) fn measure_cached_action_request(
    action: &cell_semantics::SemanticActionRequest,
) -> Result<DomainResultAllocation, ProjectCommandError> {
    result_allocation::action_request(action)
}

/// Existing closed borrowed-validator work projection. This performs no
/// producer, body clone or encoding and grants no source authority.
pub(crate) fn measure_borrowed_action_validation_work(
    action: &cell_semantics::SemanticActionRequest,
    retained_root_upper: u64,
) -> Result<u64, ProjectCommandError> {
    result_allocation::action_validation_work(action, retained_root_upper)
}

/// 实际已存Full端点/双Diff的字节与codec；只借用，不是持久或授权证明。
pub(crate) struct RetainedFullBounds<'a> {
    pub(crate) codec: &'a refs::CodecIdentity,
    pub(crate) output_bytes: u64,
    pub(crate) paired_diff_bytes: u64,
}

/// Numeric eligibility only. The caller must already own the private same-job
/// fully validated cause and recheck its exact fresh material and authority.
pub(crate) fn native_retained_cause_root_upper(
    adapter: &dyn ProjectDomainAdapter,
    source: &dyn crate::ProjectDomainWorkingState,
    action: &cell_semantics::SemanticActionRequest,
    full: bool,
) -> Option<u64> {
    if full
        || !adapter.supports_retained_cause_validation()
        || !source.supports_native_typed_cause_settlement_for(action)
    {
        return None;
    }
    source.retained_root_upper_bound().filter(|bound| {
        *bound > 0
            && *bound <= crate::domain_preparation::transition_budget::TYPED_ROOT_RETAINED_MAX_BYTES
    })
}

/// 同一Cold内复用精确Entry的纯cause结果，仍重核当前Adapter的两个准入hook。
/// false要求调用方回到原完整cause算法；不运行reducer、不构造Diff或Root。
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_retained_cause(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    source: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    full: Option<RetainedFullBounds<'_>>,
    b: &mut refs::Budget,
) -> Result<bool, ProjectCommandError> {
    validate_retained_cause_inner(
        adapter,
        asset,
        source,
        revision,
        action,
        request_bytes,
        full,
        false,
        b,
    )
}

/// Recheck native admission for a frozen SavedAbsent result independently of
/// its earlier successful cause. The loan requires an actual original Hot A.
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_frozen_typed_cause(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    source: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    b: &mut refs::Budget,
) -> Result<bool, ProjectCommandError> {
    validate_retained_cause_inner(
        adapter,
        asset,
        source,
        revision,
        action,
        request_bytes,
        None,
        true,
        b,
    )
}

#[allow(clippy::too_many_arguments)]
fn validate_retained_cause_inner(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    source: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    full: Option<RetainedFullBounds<'_>>,
    require_frozen_native: bool,
    b: &mut refs::Budget,
) -> Result<bool, ProjectCommandError> {
    let upper = typed_try_upper(adapter, asset, source, revision, action, request_bytes, b)?;
    let Some(upper) = upper else {
        // 未opt-in的typed原路径没有新的A/metrics信用；其原generic hook仍运行。
        // Full则保持原完整cause的A/F费用，不能借Full metrics单独变便宜。
        if full.is_some() || require_frozen_native {
            return Ok(false);
        }
        adapter.validate_persistent_action(asset, source, revision, action)?;
        return Ok(true);
    };
    if (source.preparation_metrics().is_none()
        || source.prefers_native_typed_cause_settlement_for(action))
        && let Some(retained_upper) =
            native_retained_cause_root_upper(adapter, source, action, full.is_some())
    {
        let allowance = typed_allowance(upper)?;
        if adapter.supports_ready_cold_material_reuse()
            && adapter.cold_ready_rules_epoch().is_some()
        {
            refs::require(
                request_bytes > 0,
                "retained native cause request length missing",
            )?;
            // No producer runs in this closed admission. Retain its original
            // Hot eligibility, prepay the actual borrowed validator's whole
            // work upper, and do not escrow space for a nonexistent DTO/root.
            use crate::domain_preparation::{checked_mul as mul, checked_sum as sum};
            if require_frozen_native {
                b.work(mul(request_bytes, 2)?)?;
            }
            let request_work = result_allocation::action_validation_work(action, retained_upper)?;
            let work = sum(&[mul(request_bytes, 4)?, mul(request_work, 4)?])?;
            refs::require(
                work <= allowance.work,
                "retained native work exceeds producer upper",
            )?;
            b.work(work)?;
            adapter.validate_persistent_action(asset, source, revision, action)?;
            return Ok(true);
        }
        if require_frozen_native {
            return Ok(false);
        }
        return crate::domain_preparation::escrow(b, allowance, |scope| {
            refs::require(
                request_bytes > 0,
                "retained native cause request length missing",
            )?;
            // Explicit native opt-in promises a successful borrowed validator:
            // no heap allocation, JSON, candidate/root/Diff or retained effects.
            adapter.validate_persistent_action(asset, source, revision, action)?;
            // Retained bytes conservatively bound searchable reference count;
            // this only widens lookup work, never grants semantic/root credit.
            let request_work = result_allocation::action_validation_work(action, retained_upper)?;
            use crate::domain_preparation::{checked_mul as mul, checked_sum as sum};
            let work = sum(&[mul(request_bytes, 4)?, mul(request_work, 4)?])?;
            crate::domain_preparation::charge(scope, work, 0, 0)?;
            Ok(true)
        })
        .map_err(|mut error| {
            error.message.insert_str(
                0,
                &format!(
                    "cold retained native cause: operation={} revision={revision} request_bytes={request_bytes}: ",
                    action.operation.as_str(),
                ),
            );
            error
        });
    }
    if require_frozen_native {
        return Ok(false);
    }
    let Some(metrics) = source.preparation_metrics() else {
        return Ok(false);
    };
    if !adapter.supports_retained_cause_validation() {
        return Ok(false);
    }
    let mut allowance = typed_allowance(upper)?;
    if let Some(stored) = &full {
        let Some(current) = upper_plan(adapter, asset, source, revision, action, request_bytes)?
        else {
            return Ok(false);
        };
        // 只执行validator也不能绕过当前Full完整producer的原Hot可行性。
        let current = with_typed_admission(current, Some(upper));
        combined_upper(current)?;
        refs::require(
            stored.output_bytes > 0
                && stored.output_bytes <= current.output_bytes
                && stored.paired_diff_bytes > 0
                && stored.paired_diff_bytes <= current.paired_diff_bytes,
            "retained Full actual output/Diff exceeds current producer upper",
        )?;
        allowance.work = current.admission_work_units;
        allowance.stage = current.admission_staged_bytes;
        allowance.resident = current.admission_resident_bytes;
    }
    crate::domain_preparation::escrow(b, allowance, |scope| {
        refs::require(
            request_bytes > 0 && metrics.canonical_bytes > 0 && metrics.snapshot_rows > 0,
            "retained cause bounded request/root metrics missing",
        )?;
        let mut codec_bytes = 0;
        if let Some(stored) = &full {
            let profile = adapter
                .persistence_descriptor()
                .ok_or_else(|| refs::invalid("retained Full descriptor missing"))?;
            refs::require(
                profile.operations.contains(&action.operation.as_str())
                    && stored.output_bytes <= profile.max_body_bytes
                    && stored.paired_diff_bytes <= profile.max_paired_diff_bytes
                    && source.encoded_size_upper_bound() as u64 <= profile.max_body_bytes
                    && source.schema() == profile.working_schema,
                "retained Full current operation/codec/stored bounds",
            )?;
            let current = refs::descriptor(adapter)?;
            refs::require(
                &current == stored.codec,
                "retained Full current codec identity differs",
            )?;
            codec_bytes = crate::domain_preparation::checked_sum(&[
                current.domain.len() as u64,
                current.canonical_codec.len() as u64,
                current.working_schema.len() as u64,
            ])?;
        }
        adapter.validate_persistent_action(asset, source, revision, action)?;
        if full.is_some() {
            adapter.validate_full_action(asset, source, revision, action)?;
        }
        // 借用遍历必须在原A峰值准入以后。wire长度覆盖校验器的request编码，
        // 闭合walk覆盖所有嵌套值与完整引用查找；schema/CSS沿受控根的分项。
        let request_work =
            result_allocation::action_validation_work(action, metrics.snapshot_rows)?;
        use crate::domain_preparation::{checked_mul as mul, checked_sum as sum};
        let work = sum(&[
            mul(request_bytes, 4)?,
            mul(request_work, 4)?,
            mul(metrics.static_schema_bytes, 4)?,
            mul(metrics.style_work_units, 8)?,
            mul(codec_bytes, 4)?,
        ])?;
        let stage = sum(&[
            mul(request_bytes, 4)?,
            mul(metrics.static_schema_bytes, 4)?,
            mul(metrics.style_staged_bytes, 8)?,
            mul(codec_bytes, 4)?,
        ])?;
        // 请求Arc由首次缓存独立付费；这里没有新增留存或CAS/授权信用。
        crate::domain_preparation::charge(scope, work, stage, 0)?;
        Ok(true)
    })
    .map_err(|mut error| {
        error.message.insert_str(
            0,
            &format!(
                "cold retained projected cause (full={}): operation={} revision={revision} request_bytes={request_bytes}: ",
                full.is_some(),
                action.operation.as_str(),
            ),
        );
        error
    })
}

/// Cold typed A也是原作业中的临时峰值。构造后的双Diff/局部shell才是新留存；
/// 原codec已读的value、Images持有的根与随后独立的transition验证不借此获得信用。
#[allow(clippy::too_many_arguments)]
pub(crate) fn replay_typed_cause(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    b: &mut refs::Budget,
    run: impl FnOnce(
        &mut refs::Budget,
        bool,
    ) -> Result<(ProjectChangeSet, DomainResultAllocation), ProjectCommandError>,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    let upper = typed_try_upper(adapter, asset, body, revision, action, request_bytes, b)?;
    let Some(upper) = upper else {
        adapter.validate_persistent_action(asset, body, revision, action)?;
        return run(b, false).map(|value| value.0);
    };
    crate::domain_preparation::escrow(b, typed_allowance(upper)?, |scope| {
        adapter.validate_persistent_action(asset, body, revision, action)?;
        let (change, temporary) = run(scope, true)?;
        let metrics = body.preparation_metrics();
        if (metrics.is_none() || body.prefers_native_typed_cause_settlement_for(action))
            && native_retained_cause_root_upper(adapter, body, action, false).is_some()
        {
                // Closed typed replay returns only this one DomainDelta shell
                // and its paired Diff. The original decoded delta was already
                // charged by the outer codec and moved into the operation;
                // prepared.delta is temporary and dropped by the sole caller.
                // Native prepare must retain nothing outside its returned data.
                refs::require(
                    matches!(
                        change.operations(),
                        [ProjectResourceOperation::ApplyDomainDelta { .. }]
                    ),
                    "native typed replay must return one domain delta",
                )?;
                let retained = result_allocation::diffs(&change)?;
                scope.resident(retained.bytes)?;
                // Keep all work/stage costs and every resident charge already
                // made by run. Only never-consumed resident peak is released.
                let left = scope.remaining_allowance();
                scope.work(left.work)?;
                scope.stage(left.stage)?;
                return Ok(change);
        }
        let Some(metrics) = metrics else {
            crate::domain_preparation::burn_remaining(scope)?;
            return Ok(change);
        };
        let retained = result_allocation::diffs(&change)?;
        use crate::domain_preparation::{checked_mul as mul, checked_sum as sum};
        let work = sum(&[
            mul(metrics.canonical_bytes, 8)?,
            mul(metrics.snapshot_bytes, 8)?,
            mul(metrics.static_schema_bytes, 4)?,
            mul(request_bytes, 4)?,
            mul(temporary.work, 4)?,
            mul(retained.work, 4)?,
            mul(metrics.style_work_units, 8)?,
        ])?;
        let stage = sum(&[
            mul(metrics.canonical_bytes, 4)?,
            mul(metrics.snapshot_bytes, 4)?,
            mul(metrics.static_schema_bytes, 4)?,
            temporary.bytes,
            mul(retained.bytes, 2)?,
            mul(metrics.style_staged_bytes, 8)?,
        ])?;
        crate::domain_preparation::charge(scope, work, stage, retained.bytes)?;
        Ok(change)
    })
    .map_err(|mut error| {
        error.message.insert_str(
            0,
            &format!(
                "cold typed cause replay: operation={} revision={revision} request_bytes={request_bytes}: ",
                action.operation.as_str(),
            ),
        );
        error
    })
}

/// The caller matched the freshly read Delta to an exact forward proof.
/// Quote original Hot A eligibility without taking its former producer peak,
/// then reserve only the work and scratch of this independent cause proof.
pub(crate) fn replay_verified_forward_cause(
    adapter: &dyn ProjectDomainAdapter,
    cause: &crate::ProjectDomainVerifiedForwardCause<'_>,
    b: &mut refs::Budget,
) -> Result<crate::ProjectDomainVerifiedForwardDiffs, ProjectCommandError> {
    let owner = cause.context.asset();
    let original = typed_try_upper(
        adapter,
        owner,
        cause.source,
        cause.before_revision,
        cause.request,
        cause.request_bytes,
        b,
    )?
    .ok_or_else(|| refs::invalid("verified forward cause requires original typed A"))?;
    typed_allowance(original)?;

    use crate::domain_preparation::{charge, checked_sum as sum, escrow, with_quote_budget};
    let allowance = with_quote_budget(b, |budget| {
        let upper = adapter.verified_forward_cause_upper_bound(cause, budget)?;
        let allowance = typed_allowance(upper)?;
        refs::require(
            allowance.work >= sum(&[cause.request_bytes, cause.delta_bytes])?,
            "verified forward cause input work upper",
        )?;
        Ok(allowance)
    })?;
    escrow(b, allowance, |scope| {
        adapter.validate_persistent_action(
            owner,
            cause.source,
            cause.before_revision,
            cause.request,
        )?;
        let pair = adapter.verify_forward_cause(cause)?;
        refs::require(
            !pair.forward.changes.is_empty() && !pair.reverse.changes.is_empty(),
            "verified forward cause requires nonempty paired diffs",
        )?;
        let forward = result_allocation::semantic_diff(&pair.forward)?;
        let reverse = result_allocation::semantic_diff(&pair.reverse)?;
        let retained = sum(&[forward.bytes, reverse.bytes])?;
        refs::require(
            sum(&[forward.work, reverse.work])? <= allowance.work && retained <= allowance.stage,
            "verified forward cause returned diffs exceed declared upper",
        )?;
        charge(scope, allowance.work, allowance.stage, retained)?;
        Ok(pair)
    })
    .map_err(|error| phase_error("cold verified forward cause", error))
}

/// Separate the change shell and authorization requirement allocations from
/// the domain's quote. The operation moves the already metered raw delta and
/// verified diffs without allocating a second body, delta or Diff owner.
pub(crate) fn build_verified_forward_change(
    codec: &refs::CodecIdentity,
    label: &str,
    source: &dyn crate::ProjectDomainWorkingState,
    b: &mut refs::Budget,
    build: impl FnOnce() -> ProjectChangeSet,
) -> Result<ProjectChangeSet, ProjectCommandError> {
    use crate::domain_preparation::{charge, checked_mul as mul, checked_sum as sum, escrow};
    let shell = crate::project_domain_delta_shell_upper_bound(
        &codec.domain,
        &codec.working_schema,
        label.len(),
    )?;
    let requirements = source
        .referenced_assets()
        .len()
        .checked_add(2)
        .ok_or_else(|| refs::budget("verified forward change requirements"))?;
    let auth = hot_typed_ownership::requirements(requirements)?;
    let bytes = sum(&[shell, auth])?;
    let sort = mul(
        mul(
            requirements as u64,
            u64::from(usize::BITS - requirements.leading_zeros()),
        )?,
        256,
    )?;
    let work = sum(&[bytes, sort])?;
    escrow(
        b,
        refs::BudgetAllowance {
            work,
            stage: bytes,
            resident: bytes,
            ..Default::default()
        },
        |scope| {
            let change = build();
            let retained = change
                .domain_replay_shell_allocation()
                .ok_or_else(|| refs::invalid("verified forward change has unrelated ownership"))?;
            charge(scope, work, bytes, retained)?;
            Ok(change)
        },
    )
}

/// Full 资格与 F 上界只能在 typed 合法 None 后检查；只补 A 的各轴差额。
#[allow(clippy::too_many_arguments)]
pub(crate) fn admit_full_after_typed(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    body: &dyn crate::ProjectDomainWorkingState,
    revision: u64,
    action: &cell_semantics::SemanticActionRequest,
    request_bytes: u64,
    typed: Option<crate::ProjectDomainTypedActionUpperBound>,
    b: &mut refs::Budget,
) -> Result<crate::ProjectDomainFullActionUpperBound, ProjectCommandError> {
    let upper = upper_plan(adapter, asset, body, revision, action, request_bytes)?
        .ok_or_else(|| refs::invalid("Full bounds missing"))?;
    let upper = with_typed_admission(upper, typed);
    combined_upper(upper)?;
    let paid = typed.unwrap_or_default();
    crate::domain_preparation::charge(
        b,
        upper.admission_work_units.saturating_sub(paid.work_units),
        upper
            .admission_staged_bytes
            .saturating_sub(paid.staged_bytes),
        upper
            .admission_resident_bytes
            .saturating_sub(paid.resident_bytes),
    )?;
    adapter.validate_full_action(asset, body, revision, action)?;
    Ok(upper)
}

/// A 与 F 同一原 Hot。typed A 已预收时只补 Full 精确准入所需的差额，
/// max(Atyped,Afull) 固定到该候选，不退款、不重复获取预算。
pub(crate) fn with_typed_admission(
    mut upper: crate::ProjectDomainFullActionUpperBound,
    typed: Option<crate::ProjectDomainTypedActionUpperBound>,
) -> crate::ProjectDomainFullActionUpperBound {
    if let Some(typed) = typed {
        upper.admission_work_units = upper.admission_work_units.max(typed.work_units);
        upper.admission_staged_bytes = upper.admission_staged_bytes.max(typed.staged_bytes);
        upper.admission_resident_bytes = upper.admission_resident_bytes.max(typed.resident_bytes);
    }
    upper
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
        work <= refs::Budget::HOT_WORK_UNITS && stage <= 64 << 20 && resident <= 64 << 20,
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

/// 单个原owned任务中的尝试结果；不是可序列化证明/权限/新预算。
#[cfg(feature = "memory-first-authoring")]
pub(super) enum DomainTypedAttempt {
    DeferredLegacy,
    Typed {
        applied: crate::ProjectDomainDeltaResult,
        paid_typed: Option<crate::ProjectDomainTypedActionUpperBound>,
    },
    FullNeeded {
        paid_typed: Option<crate::ProjectDomainTypedActionUpperBound>,
    },
}
#[cfg(feature = "memory-first-authoring")]
pub(super) fn try_typed_before_witness(
    input: &mut super::reference_resource_prepare::ResourcePreparationInput,
) -> Result<DomainTypedAttempt, ProjectCommandError> {
    let ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &input.request.command.command
    else {
        return Ok(DomainTypedAttempt::DeferredLegacy);
    };
    let adapter = refs::adapter(&input.source, *asset, &input.domains)?.clone();
    let full_supported = adapter.supports_full_action(action);
    let resource_supported = adapter.supports_resource_action(action);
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
    let typed_upper = typed_try_upper(
        adapter.as_ref(),
        *asset,
        body.as_ref(),
        copy.revision,
        action,
        input.request_bytes,
        &mut input.budget,
    )?;
    if !full_supported && typed_upper.is_none() {
        // Resource-only adapters without a typed A keep their original lane.
        // A resource capability alone never opts into ordinary DomainFull or
        // calls a reducer that was not declared by its bounded typed plan.
        return Ok(DomainTypedAttempt::DeferredLegacy);
    }
    let context = crate::ProjectDomainPrepareContext::new(
        input.source.catalog.project_id,
        *asset,
        input.request.command.command_id,
        input.request.expected,
    );
    let (applied, settled) = prepare_hot_typed(
        adapter.as_ref(),
        *asset,
        body.as_ref(),
        copy.revision,
        action,
        &context,
        typed_upper,
        &mut input.budget,
    )?;
    input.hot_typed_settled = settled;
    if let Some(applied) = applied {
        return Ok(DomainTypedAttempt::Typed {
            applied,
            paid_typed: typed_upper,
        });
    }
    if !full_supported && !resource_supported {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "unsupported typed action without explicit complete producer",
        ));
    }
    Ok(DomainTypedAttempt::FullNeeded {
        paid_typed: typed_upper,
    })
}

#[cfg(feature = "memory-first-authoring")]
pub(super) async fn prepare_after_witness<S: AsyncStorage>(
    storage: &S,
    input: &mut super::reference_resource_prepare::ResourcePreparationInput,
    witness: &refs::FrozenResourceSource,
    verified: &mut refs::ObjectBatch,
    attempt: DomainTypedAttempt,
) -> Result<Option<PreparedDomainAction>, ProjectCommandError> {
    let paid_typed = match attempt {
        DomainTypedAttempt::DeferredLegacy => return Ok(None),
        DomainTypedAttempt::Typed { applied, .. } => {
            return Ok(Some(PreparedDomainAction::Typed(applied)));
        }
        DomainTypedAttempt::FullNeeded { paid_typed } => paid_typed,
    };
    let ProjectCommand::ApplySemanticAction {
        asset,
        request: action,
    } = &input.request.command.command
    else {
        return Err(refs::invalid("Full continuation original action missing"));
    };
    let adapter = refs::adapter(&input.source, *asset, &input.domains)?.clone();
    let profile = adapter
        .persistence_descriptor()
        .ok_or_else(|| refs::invalid("Full continuation descriptor missing"))?;
    let copy = input
        .source
        .working_copies
        .get(asset)
        .ok_or_else(|| refs::invalid("Full continuation owner missing"))?;
    let body = copy
        .bytes
        .working_state()
        .filter(|s| s.schema() == profile.working_schema)
        .ok_or_else(|| refs::invalid("Full continuation root missing"))?;
    let upper = admit_full_after_typed(
        adapter.as_ref(),
        *asset,
        body.as_ref(),
        copy.revision,
        action,
        input.request_bytes,
        paid_typed,
        &mut input.budget,
    )?;
    // Full 的原 Published PR 证明仅由真实 Full fallback 消费。可用的 typed
    // producer 已在上面返回，不能因同名 Full 声明而多读 CAS 或消耗其额度。
    let publication = refs::verify_full_source_publication(
        storage,
        &input.pending,
        input.source.catalog.project_id,
        witness,
        input.request.command.expected_revision,
        &mut input.budget,
    )
    .await?;
    verified.merge_charged(&publication, &mut input.budget)?;
    reserve(upper, &mut input.budget)?;
    super::reference_dependencies::validate_current_owner(
        &input.source.catalog,
        *asset,
        adapter.domain().as_str(),
        body.referenced_assets(),
        &mut input.budget,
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
pub(crate) fn settle_cold_replay<'m>(
    b: &mut refs::Budget,
    before: &crate::ProjectDocumentBytes,
    after: &crate::ProjectDocumentBytes,
    request_bytes: u64,
    _paired_diff_bytes: u64,
    change: &mut ProjectChangeSet,
    lookup: impl FnOnce(&mut refs::Budget) -> Option<&'m ProjectChangeSet>,
) -> Result<(), ProjectCommandError> {
    let metrics = |body: &crate::ProjectDocumentBytes| {
        body.working_state()
            .and_then(|root| root.preparation_metrics())
    };
    let [
        ProjectResourceOperation::SetWorkingCopy {
            before: Some(old_copy),
            after: Some(new_copy),
            ..
        },
    ] = change.operations()
    else {
        return Err(refs::invalid("Full replay local operation shape"));
    };
    refs::require(
        old_copy.bytes.ptr_eq(before) && new_copy.bytes.ptr_eq(after),
        "Full replay must reuse verified image root ownership",
    )?;
    let (Some(old), Some(new)) = (metrics(before), metrics(after)) else {
        // 未登记实际根投影的测试/其它 opt-in producer 不获得免费信用，仍消费全部原 upper。
        return crate::domain_preparation::burn_remaining(b);
    };
    // alias前保存原N实际Vec capacity/深Diff/两个新Arc owner与shell，后面的
    // 全work/stage永远消费此投影，不以M容量或共享后的payload重估原N构造。
    let retained = result_allocation::diffs(change)?;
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
        mul(retained.work, 4)?,
        mul(schemas, 4)?,
        mul(style_work, 8)?,
    ])?;
    let stage = sum(&[
        mul(bodies, 4)?,
        mul(snapshots, 2)?,
        mul(retained.bytes, 2)?,
        mul(schemas, 2)?,
        mul(style_stage, 8)?,
    ])?;
    // 原request已由codec解码，EntryProducer只有固定身份元数据；不把原请求
    // 或两个ptr_eq的缓存root当成新留存。局部包装/双label/双Diff已闭合计数。
    // 可选查找绝不借用原成功费用。work-only scope只给floor以上余额；扫描、
    // Eq和drop已花的work不退，只由既有escrow归还未消费余额。无新池/峰值。
    let extra = b.remaining_allowance().work.saturating_sub(work);
    let shared = if extra == 0 {
        false
    } else {
        b.with_escrow(
            refs::BudgetAllowance {
                visits: 0,
                logical_io: 0,
                work: extra,
                stage: 0,
                resident: 0,
            },
            |optional| {
                let Some(prior) = lookup(optional) else {
                    return Ok(false);
                };
                // 四份原闭合投影分别保守覆盖shape/nativeEq、释放N原deepDiff/Vec、
                // new-shell计量、两Arc refcount及固定簿记。不足/溢出只跳过别名。
                // work不枚举每个inline ID/enum字段；bytes同时包含changes容量×
                // sizeof<SemanticChange>、boxed struct及BTree节点，覆盖Persistent ID
                // 与最短NodeRemoved等固定字段。不能只用string-oriented work。
                let Some(cost) = retained.work.max(retained.bytes).checked_mul(4) else {
                    return Ok(false);
                };
                if optional.remaining_allowance().work < cost {
                    return Ok(false);
                }
                optional.work(cost)?;
                Ok(change.share_domain_diff_payloads(prior))
            },
        )?
    };
    let resident = if shared {
        result_allocation::shared_diff_shell(change)?.bytes
    } else {
        retained.bytes
    };
    crate::domain_preparation::charge(b, work, stage, resident)
}

#[cfg(test)]
pub(crate) fn cold_diff_projection_for_test(
    change: &ProjectChangeSet,
    shared: bool,
) -> Result<DomainResultAllocation, ProjectCommandError> {
    if shared {
        result_allocation::shared_diff_shell(change)
    } else {
        result_allocation::diffs(change)
    }
}

#[cfg(test)]
#[path = "native_retained_cause_tests.rs"]
mod native_retained_cause_tests;

#[cfg(test)]
#[path = "native_hot_typed_tests.rs"]
mod native_hot_typed_tests;
