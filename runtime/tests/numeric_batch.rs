use blueprint::*;
use cell_runtime::*;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
#[path = "../../blueprint/tests/support/numeric_program.rs"]
mod support;
fn mounted(
    limits: RunLimits,
) -> (
    RunSession,
    InstanceHandle,
    Arc<CompiledProgram>,
    NumericFunctionHandle,
    NamedValues,
) {
    let f = support::fixture();
    let program = Arc::new(f.program);
    let mut run = RunSession::new(limits, Default::default()).unwrap();
    let owner = run.create_owner(OwnerKind::Application, None).unwrap();
    let instance = run
        .register_instance(owner, program.clone(), Default::default(), &NullHost)
        .unwrap();
    run.mount_owner(owner, &mut NullHost).unwrap();
    let plan = run.numeric_function(instance, f.selector).unwrap();
    (
        run,
        instance,
        program,
        plan,
        BTreeMap::from([(f.parameter, Value::Float(2.))]),
    )
}
fn finish(run: &mut RunSession, handle: NumericBatchHandle) -> RuntimeResult<NumericBatchResult> {
    for _ in 0..10000 {
        if let Some(result) = run.take_numeric_batch_result(handle)? {
            return Ok(result);
        }
        run.tick(Duration::ZERO, &mut NullHost)?;
    }
    panic!("bounded batch failed to finish")
}
#[test]
fn results_are_exact_reliable_consumed_once_and_parameters_are_snapshots() {
    let (mut run, instance, _program, plan, mut args) = mounted(RunLimits {
        diagnostics: 1,
        ..Default::default()
    });
    let handle = run
        .begin_numeric_batch(
            instance,
            plan.clone(),
            args.clone(),
            vec![-2., 0., 3.],
            Default::default(),
        )
        .unwrap();
    args.insert(plan.parameters()[0], Value::Float(99.));
    let mut queued_args = args.clone();
    queued_args.insert(plan.selector().x, Value::Float(1.));
    for _ in 0..16 {
        run.start(
            instance,
            EntryKey::Function(plan.selector().function),
            queued_args.clone(),
        )
        .unwrap();
    }
    let mut evicted_completion_window = false;
    for _ in 0..100 {
        let report = run.tick(Duration::ZERO, &mut NullHost).unwrap();
        let completed = run.take_completed();
        if report.completed > 1 && completed.len() == 1 {
            evicted_completion_window = true;
        }
        if run.observe().ready_items == 0 {
            break;
        }
    }
    assert!(
        evicted_completion_window,
        "ordinary completion diagnostics must actually overflow their one-item window"
    );
    let result = run.take_numeric_batch_result(handle).unwrap().unwrap();
    assert_eq!(
        result
            .samples
            .iter()
            .map(|s| (s.x, s.y, s.valid))
            .collect::<Vec<_>>(),
        vec![(-2., -4., true), (0., 0., true), (3., 6., true)]
    );
    assert!(run.take_numeric_batch_result(handle).is_err());
}
#[test]
fn steps_are_cumulative_across_samples_and_cancellation_does_not_affect_other_jobs() {
    let (mut run, i, _p, plan, args) = mounted(Default::default());
    let first = run
        .begin_numeric_batch(i, plan.clone(), args.clone(), vec![1.], Default::default())
        .unwrap();
    let cost = finish(&mut run, first).unwrap().steps;
    let limited = run
        .begin_numeric_batch(
            i,
            plan.clone(),
            args.clone(),
            vec![1.; 8],
            NumericBatchLimits {
                steps: cost + 1,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        finish(&mut run, limited).unwrap_err().kind,
        RuntimeErrorKind::Budget
    );
    let cancelled = run
        .begin_numeric_batch(
            i,
            plan.clone(),
            args.clone(),
            vec![1.; 64],
            Default::default(),
        )
        .unwrap();
    let survivor = run
        .begin_numeric_batch(i, plan, args, vec![3.], Default::default())
        .unwrap();
    run.cancel_numeric_batch(cancelled, &mut NullHost).unwrap();
    assert!(run.take_numeric_batch_result(cancelled).is_err());
    assert_eq!(finish(&mut run, survivor).unwrap().samples[0].y, 6.);
}
#[test]
fn tiny_frame_slices_are_fair_and_do_not_allow_batch_steps_to_escape_frame_budget() {
    let limits = RunLimits {
        frame_steps: 8,
        owner_slice_steps: 2,
        ..Default::default()
    };
    let (mut run, i, _p, plan, args) = mounted(limits);
    let long = run
        .begin_numeric_batch(
            i,
            plan.clone(),
            args.clone(),
            vec![1.; 4096],
            Default::default(),
        )
        .unwrap();
    let short = run
        .begin_numeric_batch(i, plan, args, vec![7.], Default::default())
        .unwrap();
    let mut completed = None;
    for _ in 0..100 {
        let report = run.tick(Duration::ZERO, &mut NullHost).unwrap();
        assert!(report.steps <= 8);
        if let Some(result) = run.take_numeric_batch_result(short).unwrap() {
            completed = Some(result);
            break;
        }
    }
    assert_eq!(
        completed
            .expect("short job must not wait for the long job")
            .samples[0]
            .y,
        14.
    );
    assert!(run.take_numeric_batch_result(long).unwrap().is_none());
    run.cancel_numeric_batch(long, &mut NullHost).unwrap();
}
#[test]
fn one_tick_must_not_allocate_more_than_the_shared_runtime_window() {
    let limits = RunLimits {
        allocation_bytes_per_tick: 4096,
        frame_steps: 100_000,
        owner_slice_steps: 100_000,
        ..Default::default()
    };
    let (mut run, i, _p, plan, args) = mounted(limits);
    let job = run
        .begin_numeric_batch(i, plan, args, vec![1.; 32], Default::default())
        .unwrap();
    run.tick(Duration::ZERO, &mut NullHost).unwrap();
    match run.take_numeric_batch_result(job) {
        Ok(Some(result)) => assert!(
            result.retained_bytes <= limits.allocation_bytes_per_tick,
            "a newly-created batch completed {} logical allocated bytes in one {}-byte tick",
            result.retained_bytes,
            limits.allocation_bytes_per_tick
        ),
        Ok(None) => {}
        Err(error) => assert_eq!(error.kind, RuntimeErrorKind::Budget),
    }
}
#[test]
fn retained_external_function_handle_does_not_keep_code_alive_after_close_or_stop() {
    for stop in [false, true] {
        let (mut run, i, program, plan, args) = mounted(Default::default());
        assert!(Arc::strong_count(&program) > 1);
        if stop {
            run.stop(&mut NullHost);
        } else {
            run.close_owner(i.owner, &mut NullHost).unwrap();
        }
        assert_eq!(
            Arc::strong_count(&program),
            1,
            "external numeric function handle must retain only Weak prepared code"
        );
        assert!(
            run.begin_numeric_batch(i, plan, args, vec![1.], Default::default())
                .is_err()
        );
    }
}

#[test]
fn oversized_backing_capacity_is_rejected_even_for_a_single_visible_sample() {
    let (mut run, i, _program, plan, args) = mounted(Default::default());
    let mut xs = Vec::with_capacity(8192);
    xs.push(1.);
    assert!(
        run.begin_numeric_batch(i, plan.clone(), args.clone(), xs, Default::default())
            .is_err()
    );
    assert_eq!(run.observe().tasks, 0);
    let valid = run
        .begin_numeric_batch(i, plan, args, vec![2.], Default::default())
        .unwrap();
    assert_eq!(finish(&mut run, valid).unwrap().samples[0].y, 4.);
}

#[test]
fn division_by_zero_on_exact_last_budget_step_is_not_masked_as_budget() {
    use blueprint::{CompiledEntry, CompiledProgram, EntryKey, EntryPort, Graph, Node, NodeKind};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    let mut ids = SystemIdGenerator;
    let gid = ids.generate();
    let func = ids.generate();
    let x_port: blueprint_definition::PortId = ids.generate();
    let y_port: blueprint_definition::PortId = ids.generate();

    let mut g = Graph::new();
    g.add_node(Node::new("begin", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "in_x",
        NodeKind::Input {
            name: x_port.to_string(),
            ty: ValueType::Float,
        },
    ));
    g.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Float(1.0),
        },
    ));
    g.add_node(Node::new("div", NodeKind::Divide));
    g.add_node(Node::new(
        "ret",
        NodeKind::Return {
            outputs: BTreeMap::from([(y_port.to_string(), ValueType::Float)]),
        },
    ));
    g.connect("one", "out", "div", "lhs").unwrap();
    g.connect("in_x", "out", "div", "rhs").unwrap();
    g.connect("div", "out", "ret", &y_port.to_string()).unwrap();
    g.connect_execution("begin", "then", "ret").unwrap();

    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = run.create_owner(OwnerKind::Application, None).unwrap();
    let src_owner = blueprint::SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    };
    let mut program = CompiledProgram::new(src_owner);
    program.graphs.insert(gid, Arc::new(g));
    program.entries.insert(
        EntryKey::Function(func),
        CompiledEntry {
            graph: gid,
            node: "begin".into(),
            inputs: vec![EntryPort {
                id: x_port,
                name: "x".into(),
                ty: ValueType::Float,
            }],
            outputs: vec![EntryPort {
                id: y_port,
                name: "y".into(),
                ty: ValueType::Float,
            }],
        },
    );
    program
        .function_purities
        .insert(func, blueprint_definition::FunctionPurity::Pure);

    let i = run
        .register_instance(owner, Arc::new(program), Default::default(), &NullHost)
        .unwrap();
    run.mount_owner(owner, &mut NullHost).unwrap();
    let plan = run
        .numeric_function(
            i,
            NumericFunctionSelector {
                function: func,
                x: x_port,
                y: y_port,
                valid: None,
            },
        )
        .unwrap();
    // 先跑一次正常单样本测出精确步数，再将 limits.steps 设为恰好等于该步数并传入 x=0.0 触发除零。
    let probe = run
        .begin_numeric_batch(i, plan.clone(), BTreeMap::new(), vec![2.0], Default::default())
        .unwrap();
    let exact_steps = finish(&mut run, probe).unwrap().steps;

    let job = run
        .begin_numeric_batch(
            i,
            plan,
            BTreeMap::new(),
            vec![0.0],
            NumericBatchLimits {
                steps: exact_steps,
                ..Default::default()
            },
        )
        .unwrap();
    let err = finish(&mut run, job).expect_err("x=0.0 必须触发除零错误");
    assert_eq!(
        err.kind,
        RuntimeErrorKind::Host,
        "最后一步发生的除零真实故障不得被误归类为 Budget: {err:?}"
    );
    assert!(
        err.message.contains("division by zero"),
        "unexpected error message: {}",
        err.message
    );
}
