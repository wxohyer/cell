//! 有界同步领域阶段：原 Budget escrow 保峰值，成功只消耗实际已验证输入投影。
use crate::reference_format::{Budget, BudgetAllowance};
use crate::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainFullImageOpenKind,
    ProjectDomainFullImageOpening, ProjectDomainPersistenceDescriptor,
    ProjectDomainPreparationBudget, ProjectDomainPreparationMetrics,
};

#[path = "transition_budget.rs"]
pub(crate) mod transition_budget;

pub(crate) struct Sink<'a>(pub(crate) &'a mut Budget);
impl ProjectDomainPreparationBudget for Sink<'_> {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        self.0.work(work)?;
        self.0.stage(stage)?;
        self.0.resident(resident)
    }
}
pub(crate) fn prepare_environment(
    adapter: &dyn ProjectDomainAdapter,
    budget: &mut Budget,
) -> Result<(), ProjectCommandError> {
    adapter.prepare_environment(&mut Sink(budget))
}
pub(crate) fn canonical_upper(
    adapter: &dyn ProjectDomainAdapter,
    source: &[u8],
    budget: &mut Budget,
) -> Result<Option<usize>, ProjectCommandError> {
    prepare_environment(adapter, budget)?;
    adapter.canonical_document_size_upper_bound(source, &mut Sink(budget))
}
/// Each numeric quote belongs to one operation on the original Hot profile,
/// including when it is replayed against the larger cumulative Cold pool.
pub(crate) fn with_quote<T>(
    b: &mut Budget,
    work: u64,
    scratch: u64,
    visit: impl FnOnce() -> Result<T, ProjectCommandError>,
) -> Result<Result<T, ProjectCommandError>, ProjectCommandError> {
    if work > Budget::HOT_WORK_UNITS
        || scratch > Budget::HOT_STAGED_BYTES
        || scratch > Budget::HOT_RESIDENT_BYTES
    {
        return Err(crate::reference_format::budget(
            "domain quote exceeds Hot profile",
        ));
    }
    if scratch == 0 {
        b.work(work)?;
        return Ok(visit());
    }
    // The outer Result preserves admission failures even in optional reuse
    // lanes which legitimately decline a domain quote. Only a number survives
    // the callback. A failed attempt burns the whole scratch reservation.
    b.with_escrow(
        BudgetAllowance {
            work,
            stage: scratch,
            resident: scratch,
            ..Default::default()
        },
        |scope| {
            let result = visit();
            charge(
                scope,
                work,
                scratch,
                if result.is_err() { scratch } else { 0 },
            )?;
            Ok(result)
        },
    )
}

struct QuoteSink<'a> {
    scope: &'a mut Budget,
    scratch: u64,
}

impl ProjectDomainPreparationBudget for QuoteSink<'_> {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        let scratch = checked_sum(&[self.scratch, resident])?;
        if scratch > self.scope.remaining_allowance().resident {
            return Err(crate::reference_format::budget(
                "domain quote resident scratch",
            ));
        }
        self.scope.work(work)?;
        self.scope.stage(stage)?;
        self.scratch = scratch;
        Ok(())
    }
}

/// A bounded quote may reserve its actual record visits as their shape becomes
/// known. Only the current original job's available allowance is borrowed.
/// Work and Stage are consumed immediately, and declared scratch is held until
/// the numeric result settles. Errors keep the already reserved scratch.
pub(crate) fn with_quote_budget<T>(
    b: &mut Budget,
    visit: impl FnOnce(&mut dyn ProjectDomainPreparationBudget) -> Result<T, ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    let remaining = b.remaining_allowance();
    b.with_escrow(
        BudgetAllowance {
            work: remaining.work.min(Budget::HOT_WORK_UNITS),
            stage: remaining.stage.min(Budget::HOT_STAGED_BYTES),
            resident: remaining.resident.min(Budget::HOT_RESIDENT_BYTES),
            ..Default::default()
        },
        |scope| {
            let mut sink = QuoteSink { scope, scratch: 0 };
            let result = visit(&mut sink);
            if result.is_err() {
                sink.scope.resident(sink.scratch)?;
            }
            result
        },
    )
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
#[cfg_attr(not(target_arch = "wasm32"), track_caller)]
pub(crate) fn burn_remaining(b: &mut Budget) -> Result<(), ProjectCommandError> {
    let left = b.remaining_allowance();
    b.work(left.work)?;
    b.stage(left.stage)?;
    b.resident(left.resident)?;
    b.io(left.logical_io)
}
#[cfg_attr(not(target_arch = "wasm32"), track_caller)]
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
#[cfg_attr(not(target_arch = "wasm32"), track_caller)]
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
pub(crate) fn with_open_budget<T, B: AsRef<[u8]>>(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    bytes: B,
    b: &mut Budget,
    run: impl FnOnce(
        &mut Budget,
        B,
        bool,
    ) -> Result<(T, Option<ProjectDomainPreparationMetrics>), ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    prepare_environment(adapter, b)?;
    with_prepared_open_budget(adapter, asset, bytes, b, run)
}

fn with_prepared_open_budget<T, B: AsRef<[u8]>>(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    bytes: B,
    b: &mut Budget,
    run: impl FnOnce(
        &mut Budget,
        B,
        bool,
    ) -> Result<(T, Option<ProjectDomainPreparationMetrics>), ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    let conservative = adapter.conservative_working_state_open_budget();
    let upper = adapter.working_state_open_upper_bound(asset, bytes.as_ref(), &mut Sink(b))?;
    let Some(upper) = upper else {
        if conservative {
            return Err(crate::reference_format::invalid(
                "conservative opener upper missing",
            ));
        }
        return run(b, bytes, false).map(|value| value.0);
    };
    if conservative {
        return escrow(
            b,
            BudgetAllowance {
                visits: 0,
                logical_io: 0,
                work: upper.work_units,
                stage: upper.staged_bytes,
                resident: upper.resident_bytes,
            },
            |scope| {
                let result = run(scope, bytes, true);
                // This opt-in carries no success discount and needs no root
                // metrics. Unused upper is consumed even if the opener fails.
                burn_remaining(scope)?;
                result.map(|value| value.0)
            },
        );
    }
    let input = bytes.as_ref().len() as u64;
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
                metrics.canonical_bytes > 0 && metrics.snapshot_rows > 0,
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

/// Fresh Full images may combine the domain passes. The legacy path uses the
/// same environment setup, quote, callbacks and settlement as before.
#[allow(clippy::too_many_arguments)]
pub(crate) fn with_full_image_open_budget<T>(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    bytes: Vec<u8>,
    kind: ProjectDomainFullImageOpenKind,
    profile: ProjectDomainPersistenceDescriptor,
    b: &mut Budget,
    finish: impl FnOnce(
        &mut Budget,
        Vec<u8>,
        ProjectDomainFullImageOpening,
    ) -> Result<T, ProjectCommandError>,
    legacy: impl FnOnce(
        &mut Budget,
        Vec<u8>,
        bool,
    )
        -> Result<(T, Option<ProjectDomainPreparationMetrics>), ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    use crate::reference_format as refs;
    prepare_environment(adapter, b)?;
    let Some(upper) = adapter.full_image_open_upper_bound(asset, &bytes, kind, &mut Sink(b))?
    else {
        return with_prepared_open_budget(adapter, asset, bytes, b, legacy);
    };
    let input = bytes.len() as u64;
    refs::require(
        adapter.persistence_descriptor() == Some(profile)
            && input > 0
            && input <= profile.max_body_bytes
            && profile.max_body_bytes <= refs::Role::RawBody.cap(),
        "combined Full input bound",
    )?;
    // Exact already reserved the raw logical length before reading. Current's
    // raw bytes were staged by the reader but have not been charged as retained.
    let raw_resident = match kind {
        ProjectDomainFullImageOpenKind::Current => bytes.capacity() as u64,
        ProjectDomainFullImageOpenKind::Exact => bytes.capacity() as u64 - input,
    };
    b.resident(raw_resident)?;
    let mut reservation = b
        .take_allowance(
            0,
            0,
            upper.work_units,
            upper.staged_bytes,
            upper.resident_bytes,
        )
        .map_err(|mut error| {
            error.message.insert_str(0, "synchronous domain escrow: ");
            error
        })?;
    let result = (|| {
        let opening = adapter.open_full_image(asset, &bytes, kind)?;
        let root = opening.working_state.as_ref();
        let root_upper = root.encoded_size_upper_bound() as u64;
        let canonical_upper = match kind {
            ProjectDomainFullImageOpenKind::Current => profile.max_body_bytes,
            ProjectDomainFullImageOpenKind::Exact => input.max(root_upper),
        };
        let len = opening.canonical.len() as u64;
        let capacity = opening.canonical.capacity() as u64;
        let capacity_upper = checked_sum(&[checked_mul(canonical_upper, 2)?, 128])?;
        refs::require(
            adapter.persistence_descriptor() == Some(profile)
                && root.schema() == profile.working_schema
                && canonical_upper <= profile.max_body_bytes
                && len > 0
                && len <= canonical_upper,
            "combined Full current codec/root/canonical bound",
        )?;
        if capacity > capacity_upper
            || capacity > upper.staged_bytes
            || capacity > upper.resident_bytes
        {
            return Err(refs::budget("combined Full canonical returned capacity"));
        }
        let retained = adapter
            .full_image_open_retained_root_upper_bound(asset, kind, root)
            .filter(|bytes| *bytes > 0)
            .and_then(|bytes| bytes.checked_add(capacity))
            .filter(|total| *total <= upper.resident_bytes)
            .unwrap_or(upper.resident_bytes);
        charge(
            &mut reservation,
            upper.work_units,
            upper.staged_bytes,
            retained,
        )?;
        let output = finish(b, bytes, opening)?;
        // Core's independent output checks use the same pre-existing allowance
        // while the opener's full peak remains locked. Move only unspent
        // resident allowance from that same job once those checks succeed.
        let unused = reservation.remaining_allowance().resident;
        if unused != 0 {
            let resident = checked_sum(&[b.remaining_allowance().resident, unused])?;
            b.fund_from(&mut reservation, 0, 0, 0, 0, resident)?;
        }
        Ok(output)
    })();
    if result.is_err() {
        burn_remaining(&mut reservation)?;
    }
    result
}

/// 同一Images/state内完整Full身份已匹配后，重核显式retained-opener合同。
/// 这里只省确实未再构造/保留的owning root；原scanner及临时峰值额度均保留。
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_retained_open(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    bytes: &[u8],
    retained: &dyn crate::ProjectDomainWorkingState,
    expected_semantic_digest: db::BlobId,
    b: &mut Budget,
) -> Result<bool, ProjectCommandError> {
    prepare_environment(adapter, b)?;
    if !adapter.supports_retained_working_state_open() {
        return Ok(false);
    }
    let conservative = adapter.uses_conservative_retained_open_settlement();
    if conservative && !adapter.conservative_working_state_open_budget() {
        return Err(crate::reference_format::invalid(
            "conservative retained settlement requires conservative opening",
        ));
    }
    let Some(metrics) = retained.preparation_metrics() else {
        return Ok(false);
    };
    let Some(profile) = adapter.persistence_descriptor() else {
        return Ok(false);
    };
    let Some(upper) = adapter.working_state_open_upper_bound(asset, bytes, &mut Sink(b))? else {
        return Ok(false);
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
            crate::reference_format::require(
                input > 0
                    && input <= profile.max_body_bytes
                    && retained.schema() == profile.working_schema
                    && retained.encoded_size_upper_bound() as u64 <= profile.max_body_bytes,
                "retained opening current input/schema/topology bound",
            )?;
            let Some(report) =
                adapter.validate_retained_working_state_open_with_usage(asset, bytes, retained)?
            else {
                // hook已执行；None既不是旧成功的信用，也不能把未知临时工作视作免费。
                burn_remaining(scope)?;
                return Ok(false);
            };
            crate::reference_format::require(
                adapter.persistence_descriptor() == Some(profile)
                    && retained.schema() == profile.working_schema
                    && input <= profile.max_body_bytes
                    && retained.encoded_size_upper_bound() as u64 <= profile.max_body_bytes
                    && retained.preparation_metrics() == Some(metrics)
                    && (!conservative
                        || (adapter.supports_retained_working_state_open()
                            && adapter.conservative_working_state_open_budget()
                            && adapter.uses_conservative_retained_open_settlement())),
                "retained opening current profile/root changed during validation",
            )?;
            crate::reference_format::require(
                report.canonical_digest == expected_semantic_digest
                    && report.canonical_bytes > 0
                    && report.canonical_bytes <= profile.max_body_bytes
                    && report.canonical_bytes == metrics.canonical_bytes
                    && metrics.snapshot_rows > 0,
                "retained opening complete current canonical report differs",
            )?;
            // A source-priced conservative opener may never construct a rich
            // query projection. Its complete prepaid peak, not the size of an
            // unconstructed projection, is its success fee. This choice only
            // applies to the explicit zero-new-retention contract above.
            let (original_work, original_stage) = if conservative {
                (upper.work_units, upper.staged_bytes)
            } else {
                (
                    checked_sum(&[
                        checked_mul(input, 8)?,
                        checked_mul(metrics.snapshot_bytes, 8)?,
                        checked_mul(metrics.static_schema_bytes, 4)?,
                        checked_mul(metrics.style_work_units, 8)?,
                    ])?,
                    checked_sum(&[
                        checked_mul(input, 16)?,
                        checked_mul(metrics.snapshot_bytes, 4)?,
                        checked_mul(metrics.static_schema_bytes, 4)?,
                        checked_mul(metrics.style_staged_bytes, 8)?,
                    ])?,
                )
            };
            let (work, stage) = if let Some(usage) = report.usage {
                crate::reference_format::require(
                    usage.work_units > 0
                        && usage.staged_bytes > 0
                        && usage.work_units <= upper.work_units
                        && usage.staged_bytes <= upper.staged_bytes,
                    "retained opening usage report is incomplete or exceeds original peak",
                )?;
                // 此片只允许Stage的闭合临时分配退款。字体全局retire_idle等
                // work仍沿原成功费用；报告不能为未证明的全局工作授予信用。
                let work = original_work.max(usage.work_units);
                crate::reference_format::require(
                    work <= upper.work_units,
                    "retained opening original work exceeds original peak",
                )?;
                (work, usage.staged_bytes)
            } else {
                (original_work, original_stage)
            };
            charge(scope, work, stage, 0)?;
            Ok(true)
        },
    )
}

/// 原 canonical codec 与 owning opener 的唯一组合；调用方须先用原预算准入。
/// 不分配作者身份、资源、Revision，也不替代领域完整校验。
pub(crate) fn open_canonical_root(
    adapter: &dyn ProjectDomainAdapter,
    asset: db::AssetId,
    source: &[u8],
    output_bound: u64,
) -> Result<
    (
        std::sync::Arc<dyn crate::ProjectDomainWorkingState>,
        Vec<u8>,
    ),
    ProjectCommandError,
> {
    let descriptor = adapter
        .persistence_descriptor()
        .ok_or_else(|| crate::reference_format::invalid("canonical root descriptor missing"))?;
    crate::reference_format::require(
        output_bound > 0 && output_bound <= descriptor.max_body_bytes,
        "canonical root output bound",
    )?;
    let bytes = crate::reference_format::canonical_author_content(adapter, asset, source)?;
    let capacity = output_bound
        .checked_mul(2)
        .and_then(|n| n.checked_add(128))
        .ok_or_else(|| crate::reference_format::budget("canonical root capacity bound"))?;
    crate::reference_format::require(
        bytes.len() as u64 <= output_bound && bytes.capacity() as u64 <= capacity,
        "canonical root controlled capacity",
    )?;
    let root = adapter
        .open_working_state(asset, &bytes)?
        .ok_or_else(|| crate::reference_format::invalid("canonical owning root unavailable"))?;
    crate::reference_format::require(
        root.schema() == descriptor.working_schema,
        "canonical root codec",
    )?;
    Ok((root, bytes))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "retained_open_budget_tests.rs"]
mod retained_open_budget_tests;

#[cfg(test)]
mod quote_budget_tests {
    use super::*;

    #[test]
    fn bounded_quote_charges_visits_and_keeps_only_failed_scratch() {
        for reject in [false, true] {
            let mut b = Budget::cold();
            let before = b.remaining_allowance();
            let result = with_quote_budget(&mut b, |budget| {
                budget.reserve(3, 5, 7)?;
                budget.reserve(11, 13, 17)?;
                if reject {
                    return Err(crate::reference_format::invalid("quote rejected"));
                }
                Ok(())
            });
            assert_eq!(result.is_err(), reject);
            let after = b.remaining_allowance();
            assert_eq!(before.work - after.work, 14);
            assert_eq!(before.stage - after.stage, 18);
            assert_eq!(
                before.resident - after.resident,
                if reject { 24 } else { 0 }
            );
        }
    }

    #[test]
    fn bounded_quote_cannot_use_cold_budget_above_the_original_hot_axes() {
        for [work, stage, resident] in [
            [Budget::HOT_WORK_UNITS + 1, 0, 0],
            [0, Budget::HOT_STAGED_BYTES + 1, 0],
            [0, 0, Budget::HOT_RESIDENT_BYTES + 1],
        ] {
            assert!(
                with_quote_budget(&mut Budget::cold(), |budget| {
                    budget.reserve(work, stage, resident)
                })
                .is_err()
            );
        }
    }
}

#[cfg(test)]
mod conservative_open_budget_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    struct Adapter {
        conservative: bool,
        upper: bool,
    }
    impl ProjectDomainAdapter for Adapter {
        fn domain(&self) -> cell_semantics::SemanticName {
            "qa.conservative-opening".parse().unwrap()
        }
        fn supports(&self, _: &db::AssetKind) -> bool {
            true
        }
        fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            unreachable!("opener accounting fixture")
        }
        fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
            unreachable!("opener accounting fixture")
        }
        fn apply_action(
            &self,
            _: db::AssetId,
            _: &[u8],
            _: u64,
            _: &cell_semantics::SemanticActionRequest,
        ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
            unreachable!("opener accounting fixture")
        }
        fn conservative_working_state_open_budget(&self) -> bool {
            self.conservative
        }
        fn working_state_open_upper_bound(
            &self,
            _: db::AssetId,
            _: &[u8],
            _: &mut dyn ProjectDomainPreparationBudget,
        ) -> Result<Option<crate::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>
        {
            Ok(self
                .upper
                .then_some(crate::ProjectDomainWorkingStateOpenUpperBound {
                    work_units: 71,
                    staged_bytes: 73,
                    resident_bytes: 79,
                }))
        }
    }
    fn asset() -> db::AssetId {
        SequenceIdGenerator::new(0x3dc900).generate()
    }

    #[test]
    fn conservative_success_consumes_complete_upper_without_metrics() {
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let result = with_open_budget(
            &Adapter {
                conservative: true,
                upper: true,
            },
            asset(),
            b"qa",
            &mut b,
            |scope, _, bounded| {
                assert!(bounded);
                charge(scope, 2, 3, 5)?;
                Ok((42, None))
            },
        )
        .unwrap();
        assert_eq!(result, 42);
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 71);
        assert_eq!(before.stage - after.stage, 73);
        assert_eq!(before.resident - after.resident, 79);
    }

    #[test]
    fn conservative_failure_consumes_complete_upper() {
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        let result: Result<(), _> = with_open_budget(
            &Adapter {
                conservative: true,
                upper: true,
            },
            asset(),
            b"qa",
            &mut b,
            |scope, _, bounded| {
                assert!(bounded);
                charge(scope, 2, 3, 5)?;
                Err(crate::reference_format::invalid("fixture opener failure"))
            },
        );
        assert!(result.is_err());
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 71);
        assert_eq!(before.stage - after.stage, 73);
        assert_eq!(before.resident - after.resident, 79);
    }

    #[test]
    fn conservative_missing_or_unaffordable_upper_does_not_invoke_opener() {
        for upper in [false, true] {
            let mut b = Budget::hot();
            if upper {
                b.resident(b.remaining_allowance().resident - 78).unwrap();
            }
            let result: Result<(), _> = with_open_budget(
                &Adapter {
                    conservative: true,
                    upper,
                },
                asset(),
                b"qa",
                &mut b,
                |_, _, _| panic!("must reject before opening"),
            );
            assert!(result.is_err());
        }
    }

    #[test]
    fn ordinary_unbounded_opener_keeps_existing_charges() {
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        with_open_budget(
            &Adapter {
                conservative: false,
                upper: false,
            },
            asset(),
            b"qa",
            &mut b,
            |scope, _, bounded| {
                assert!(!bounded);
                charge(scope, 2, 3, 5)?;
                Ok(((), None))
            },
        )
        .unwrap();
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 2);
        assert_eq!(before.stage - after.stage, 3);
        assert_eq!(before.resident - after.resident, 5);
    }

    #[test]
    fn ordinary_bounded_opener_keeps_original_metrics_settlement() {
        let mut b = Budget::hot();
        let before = b.remaining_allowance();
        with_open_budget(
            &Adapter {
                conservative: false,
                upper: true,
            },
            asset(),
            b"qa",
            &mut b,
            |_, _, bounded| {
                assert!(bounded);
                Ok((
                    (),
                    Some(ProjectDomainPreparationMetrics {
                        canonical_bytes: 2,
                        snapshot_bytes: 1,
                        snapshot_rows: 1,
                        retained_bytes: 10,
                        static_schema_bytes: 1,
                        style_projection_bytes: 0,
                        style_work_units: 0,
                        style_staged_bytes: 0,
                    }),
                ))
            },
        )
        .unwrap();
        let after = b.remaining_allowance();
        assert_eq!(before.work - after.work, 28);
        assert_eq!(before.stage - after.stage, 40);
        assert_eq!(before.resident - after.resident, 10);
    }
}
