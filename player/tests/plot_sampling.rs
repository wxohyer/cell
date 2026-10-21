#![cfg(all(feature = "ui", feature = "functions"))]
use blueprint::{InstanceHandle, NamedValues, Value};
use cell_player::plot_sampling::*;
use cell_runtime::*;
use math::plot::{SampledCurve, SamplingConfig};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
#[path = "../../blueprint/tests/support/numeric_program.rs"]
mod numeric;
#[path = "../examples/numeric_plot_probe.rs"]
mod probe;

fn tag(instance: InstanceHandle) -> CurveGeneration {
    CurveGeneration {
        instance,
        generation: 11,
        parameters: 7,
        view: 3,
        pixels: [640, 400],
    }
}
fn config() -> SamplingConfig {
    SamplingConfig {
        x: [-10., 10.],
        y: [-2., 2.],
        ..Default::default()
    }
}
fn finish(
    run: &mut RunSession,
    job: &mut BlueprintCurveJob,
    host: &mut dyn HostDispatcher,
) -> RuntimeResult<Arc<SampledCurve>> {
    for _ in 0..10000 {
        job.poll(run);
        if let Some(result) = job.result() {
            return result.clone();
        }
        job.try_start_wave(run)?;
        run.tick(Duration::ZERO, host)?;
    }
    panic!("whole-curve sampling failed its bounded progress deadline")
}
#[test]
fn real_compiled_sine_completes_multiple_waves_with_finite_accurate_geometry_and_measured_cost() {
    let (mut run, instance, plan, _) = probe::session("sin").unwrap();
    let mut job = BlueprintCurveJob::new(
        tag(instance),
        plan,
        Default::default(),
        config(),
        Default::default(),
    )
    .unwrap();
    let curve = finish(&mut run, &mut job, &mut probe::BuiltinHost).unwrap();
    let stats = job.stats();
    println!(
        "P4 sine full-curve: {stats:?}; limited={}; segments={}",
        curve.limited,
        curve.segments.len()
    );
    assert!(stats.waves > 1);
    assert_eq!(curve.evaluations, stats.evaluations);
    assert!(!curve.limited);
    assert_eq!(curve.gaps, 0);
    assert!(stats.steps > 0 && stats.retained_bytes > 0);
    assert_eq!(job.generation(), tag(instance));
    let points: Vec<_> = curve.segments.iter().flatten().collect();
    assert!(points.len() > 20);
    for point in points {
        assert!(point.x.is_finite() && point.y.is_finite());
        assert!((point.y - point.x.sin()).abs() < 1e-12);
    }
    assert!(!job.is_pending());
    assert!(!job.try_start_wave(&mut run).unwrap());
}
#[test]
fn whole_curve_step_and_retained_budgets_are_cumulative_across_waves() {
    let (mut run, instance, plan, _) = probe::session("sin").unwrap();
    let mut baseline = BlueprintCurveJob::new(
        tag(instance),
        plan.clone(),
        Default::default(),
        config(),
        Default::default(),
    )
    .unwrap();
    finish(&mut run, &mut baseline, &mut probe::BuiltinHost).unwrap();
    let measured = baseline.stats();
    assert!(measured.waves > 1);
    for budget in [
        CurveBudget {
            steps: measured.steps - 1,
            ..Default::default()
        },
        CurveBudget {
            retained_bytes: measured.retained_bytes - 1,
            ..Default::default()
        },
    ] {
        let mut limited = BlueprintCurveJob::new(
            tag(instance),
            plan.clone(),
            Default::default(),
            config(),
            budget,
        )
        .unwrap();
        let error = finish(&mut run, &mut limited, &mut probe::BuiltinHost).unwrap_err();
        assert_eq!(error.kind, RuntimeErrorKind::Budget);
        assert!(
            limited.stats().waves > 1,
            "budget must survive a wave boundary before exhausting"
        );
    }
}
fn slope_session() -> (
    RunSession,
    InstanceHandle,
    NumericFunctionHandle,
    NamedValues,
    Arc<blueprint::CompiledProgram>,
) {
    let fixture = numeric::fixture();
    let program = Arc::new(fixture.program);
    let mut run = RunSession::new(
        RunLimits {
            diagnostics: 1,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    let owner = run.create_owner(OwnerKind::Application, None).unwrap();
    let instance = run
        .register_instance(owner, program.clone(), Default::default(), &NullHost)
        .unwrap();
    run.mount_owner(owner, &mut NullHost).unwrap();
    let plan = run.numeric_function(instance, fixture.selector).unwrap();
    (
        run,
        instance,
        plan,
        BTreeMap::from([(fixture.parameter, Value::Float(2.))]),
        program,
    )
}
#[test]
fn parameter_snapshot_and_reliable_wave_results_survive_ordinary_completion_diagnostics_eviction() {
    let (mut run, instance, plan, mut parameters, _program) = slope_session();
    let mut job = BlueprintCurveJob::new(
        tag(instance),
        plan.clone(),
        parameters.clone(),
        config(),
        Default::default(),
    )
    .unwrap();
    job.try_start_wave(&mut run).unwrap();
    parameters.insert(plan.parameters()[0], Value::Float(99.));
    let mut ordinary = parameters;
    ordinary.insert(plan.selector().x, Value::Float(1.));
    for _ in 0..16 {
        run.start(
            instance,
            blueprint::EntryKey::Function(plan.selector().function),
            ordinary.clone(),
        )
        .unwrap();
    }
    let mut evicted = false;
    for _ in 0..1000 {
        let report = run.tick(Duration::ZERO, &mut NullHost).unwrap();
        let diagnostics = run.take_completed();
        evicted |= report.completed > 1 && diagnostics.len() == 1;
        if run.observe().ready_items == 0 {
            break;
        }
    }
    assert!(evicted);
    let curve = finish(&mut run, &mut job, &mut NullHost).unwrap();
    for point in curve.segments.iter().flatten() {
        assert!((point.y - 2. * point.x).abs() < 1e-12);
    }
}
#[test]
fn four_concurrent_curve_reservations_fit_the_default_run_and_all_finish() {
    let (mut run, instance, plan, _) = probe::session("sin").unwrap();
    let mut jobs: Vec<_> = (0..4)
        .map(|generation| {
            let mut key = tag(instance);
            key.generation = generation;
            BlueprintCurveJob::new(
                key,
                plan.clone(),
                Default::default(),
                config(),
                Default::default(),
            )
            .unwrap()
        })
        .collect();
    for job in &mut jobs {
        assert!(job.try_start_wave(&mut run).unwrap());
    }
    for _ in 0..10000 {
        run.tick(Duration::ZERO, &mut probe::BuiltinHost).unwrap();
        for job in &mut jobs {
            job.poll(&mut run);
            job.try_start_wave(&mut run).unwrap();
        }
        if jobs.iter().all(BlueprintCurveJob::is_finished) {
            break;
        }
    }
    for job in &jobs {
        assert!(job.is_finished());
        assert!(job.result().unwrap().is_ok());
    }
}
#[test]
fn cancellation_and_owner_close_retire_pending_work_without_retaining_prepared_code() {
    for stop in [false, true] {
        let (mut run, instance, plan, parameters, program) = slope_session();
        let mut not_started = BlueprintCurveJob::new(
            tag(instance),
            plan.clone(),
            parameters.clone(),
            config(),
            Default::default(),
        )
        .unwrap();
        let mut job = BlueprintCurveJob::new(
            tag(instance),
            plan,
            parameters,
            config(),
            Default::default(),
        )
        .unwrap();
        job.try_start_wave(&mut run).unwrap();
        if stop {
            run.stop(&mut NullHost);
        } else {
            run.close_owner(instance.owner, &mut NullHost).unwrap();
        }
        assert!(not_started.try_start_wave(&mut run).is_err());
        assert!(
            not_started.is_finished(),
            "intrinsic owner/Run retirement errors must become terminal instead of leaving an endlessly retryable curve"
        );
        assert!(not_started.result().unwrap().is_err());
        assert!(!not_started.is_pending());
        assert!(!not_started.try_start_wave(&mut run).unwrap());
        job.poll(&mut run);
        assert!(job.is_finished());
        assert!(job.result().unwrap().is_err());
        assert!(!job.is_pending());
        assert_eq!(Arc::strong_count(&program), 1);
    }
    let (mut run, instance, plan, parameters, _program) = slope_session();
    let mut cancelled = BlueprintCurveJob::new(
        tag(instance),
        plan.clone(),
        parameters.clone(),
        config(),
        Default::default(),
    )
    .unwrap();
    let mut survivor = BlueprintCurveJob::new(
        tag(instance),
        plan,
        parameters,
        config(),
        Default::default(),
    )
    .unwrap();
    cancelled.try_start_wave(&mut run).unwrap();
    cancelled.cancel(&mut run, &mut NullHost).unwrap();
    assert_eq!(
        cancelled.result().unwrap().as_ref().unwrap_err().kind,
        RuntimeErrorKind::Stopped
    );
    assert!(!cancelled.is_pending());
    assert!(finish(&mut run, &mut survivor, &mut NullHost).is_ok());
}

#[test]
fn real_compiled_safe_reciprocal_turns_valid_false_into_a_gap_without_crossing_the_pole() {
    let (mut run, instance, plan, _) = probe::session("reciprocal").unwrap();
    let config = SamplingConfig {
        x: [-2., 2.],
        y: [-5., 5.],
        max_evaluations: 256,
        max_depth: 8,
        ..Default::default()
    };
    let mut job = BlueprintCurveJob::new(
        tag(instance),
        plan,
        Default::default(),
        config,
        Default::default(),
    )
    .unwrap();
    let curve = finish(&mut run, &mut job, &mut probe::BuiltinHost).unwrap();
    println!(
        "P4 reciprocal full-curve: {:?}; limited={}; gaps={}",
        job.stats(),
        curve.limited,
        curve.gaps
    );
    assert!(curve.gaps > 0);
    assert!(curve.segments.len() >= 2);
    for segment in &curve.segments {
        assert!(
            !segment.iter().any(|point| point.x < 0.) || !segment.iter().any(|point| point.x > 0.)
        );
        for point in segment {
            assert_ne!(point.x, 0.);
            assert!(point.y.is_finite());
            assert!((point.y - 1. / point.x).abs() < 1e-12);
        }
    }
}

#[test]
fn superseded_completed_waves_are_cancelled_before_poll_and_release_admission_for_latest_jobs() {
    let (mut run, instance, plan, _) = probe::session("sin").unwrap();
    let mut stale: Vec<_> = (0..4)
        .map(|generation| {
            let mut generation_tag = tag(instance);
            generation_tag.generation = generation;
            BlueprintCurveJob::new(
                generation_tag,
                plan.clone(),
                Default::default(),
                config(),
                Default::default(),
            )
            .unwrap()
        })
        .collect();
    for job in &mut stale {
        assert!(job.try_start_wave(&mut run).unwrap());
    }
    // Let the VM complete, but intentionally leave reliable results unconsumed.
    // A navigation/parameter revision can supersede this exact boundary.
    for _ in 0..1000 {
        run.tick(Duration::ZERO, &mut probe::BuiltinHost).unwrap();
        if run.observe().ready_items == 0 {
            break;
        }
    }
    for job in &mut stale {
        job.cancel(&mut run, &mut probe::BuiltinHost).unwrap();
        job.poll(&mut run);
        assert_eq!(
            job.result().unwrap().as_ref().unwrap_err().kind,
            RuntimeErrorKind::Stopped
        );
        assert!(!job.is_pending());
        assert!(!job.try_start_wave(&mut run).unwrap());
    }
    let mut latest: Vec<_> = (100..104)
        .map(|generation| {
            let mut generation_tag = tag(instance);
            generation_tag.generation = generation;
            BlueprintCurveJob::new(
                generation_tag,
                plan.clone(),
                Default::default(),
                config(),
                Default::default(),
            )
            .unwrap()
        })
        .collect();
    for job in &mut latest {
        assert!(
            job.try_start_wave(&mut run).unwrap(),
            "cancelled completed waves must release their reliable reservation"
        );
    }
    for _ in 0..10000 {
        run.tick(Duration::ZERO, &mut probe::BuiltinHost).unwrap();
        for job in &mut latest {
            job.poll(&mut run);
            job.try_start_wave(&mut run).unwrap();
        }
        if latest.iter().all(BlueprintCurveJob::is_finished) {
            break;
        }
    }
    for job in latest {
        assert!(job.generation().generation >= 100);
        assert!(!job.result().unwrap().as_ref().unwrap().segments.is_empty());
    }
}
