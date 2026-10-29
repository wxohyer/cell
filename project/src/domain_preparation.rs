//! 有界同步领域阶段：原 Budget escrow 保峰值，成功只消耗实际已验证输入投影。
use crate::reference_format::{Budget, BudgetAllowance};
use crate::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainPreparationBudget,
    ProjectDomainPreparationMetrics,
};

struct Sink<'a>(&'a mut Budget);
impl ProjectDomainPreparationBudget for Sink<'_> {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        self.0.work(work)?;
        self.0.stage(stage)?;
        self.0.resident(resident)
    }
}
pub(crate) fn checked_sum(values: &[u64]) -> Result<u64, ProjectCommandError> {
    values.iter().try_fold(0u64, |a, v| {
        a.checked_add(*v)
            .ok_or_else(|| crate::reference_format::budget("domain projection addition overflow"))
    })
}
pub(crate) fn checked_mul(a: u64, b: u64) -> Result<u64, ProjectCommandError> {
    a.checked_mul(b)
        .ok_or_else(|| crate::reference_format::budget("domain projection multiplication overflow"))
}
/// 失败时不归还已锁定阶段的剩余额度；成功 unused 只是从未消费的峰值预留。
pub(crate) fn burn_remaining(b: &mut Budget) -> Result<(), ProjectCommandError> {
    let left = b.remaining_allowance();
    b.work(left.work)?;
    b.stage(left.stage)?;
    b.resident(left.resident)?;
    b.io(left.logical_io)
}
pub(crate) fn charge(
    b: &mut Budget,
    work: u64,
    stage: u64,
    resident: u64,
) -> Result<(), ProjectCommandError> {
    b.work(work)?;
    b.stage(stage)?;
    b.resident(resident)
}
/// 唯一同步范围；不在 await 后回填预算，也不允许失败退款。
pub(crate) fn escrow<T>(
    b: &mut Budget,
    upper: BudgetAllowance,
    run: impl FnOnce(&mut Budget) -> Result<T, ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    b.with_escrow(upper, |scope| {
        let result = run(scope);
        if result.is_err() {
            burn_remaining(scope)?;
        }
        result
    })
}
/// 从 raw bytes 到首个领域 decode 之前调用；None 的 Adapter 保持原完整算法/费用。
pub(crate) fn with_open_budget<T>(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    bytes: Vec<u8>,
    b: &mut Budget,
    run: impl FnOnce(
        &mut Budget,
        Vec<u8>,
        bool,
    ) -> Result<(T, Option<ProjectDomainPreparationMetrics>), ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    let upper = adapter.working_state_open_upper_bound(asset, &bytes, &mut Sink(b))?;
    let Some(upper) = upper else {
        return run(b, bytes, false).map(|value| value.0);
    };
    let input = bytes.len() as u64;
    escrow(
        b,
        BudgetAllowance {
            visits: 0,
            logical_io: 0,
            work: upper.work_units,
            stage: upper.staged_bytes,
            resident: upper.resident_bytes,
        },
        |scope| {
            let (value, metrics) = run(scope, bytes, true)?;
            let metrics = metrics
                .ok_or_else(|| crate::reference_format::invalid("bounded root metrics missing"))?;
            crate::reference_format::require(
                metrics.canonical_bytes >= input && metrics.snapshot_rows > 0,
                "bounded root metrics/source mismatch",
            )?;
            let work = checked_sum(&[
                checked_mul(input, 8)?,
                checked_mul(metrics.snapshot_bytes, 8)?,
                checked_mul(metrics.static_schema_bytes, 4)?,
                checked_mul(metrics.style_work_units, 8)?,
            ])?;
            let stage = checked_sum(&[
                checked_mul(input, 16)?,
                checked_mul(metrics.snapshot_bytes, 4)?,
                checked_mul(metrics.static_schema_bytes, 4)?,
                checked_mul(metrics.style_staged_bytes, 8)?,
            ])?;
            charge(
                scope,
                work,
                stage,
                checked_sum(&[metrics.retained_bytes, metrics.style_projection_bytes])?,
            )?;
            Ok(value)
        },
    )
}
