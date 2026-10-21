use super::*;
use crate::scheduler::CompletedTaskQueue;

fn payload_program(
    ids: &mut SequenceIdGenerator,
) -> (Arc<CompiledProgram>, EntryKey, PortId, PortId) {
    let mut program = CompiledProgram::new(owner(ids));
    let input: PortId = ids.generate();
    let output: PortId = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: input.to_string(),
            ty: ValueType::Str,
        },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Str)]),
        },
    ));
    graph
        .connect("input", "out", "return", &output.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "return").unwrap();
    let key = entry(ids, &mut program, graph, "begin");
    let definition = program.entries.get_mut(&key).unwrap();
    definition.inputs = vec![EntryPort {
        id: input,
        name: "input".into(),
        ty: ValueType::Str,
    }];
    definition.outputs = vec![EntryPort {
        id: output,
        name: "output".into(),
        ty: ValueType::Str,
    }];
    (Arc::new(program), key, input, output)
}

fn prototype() -> (TaskCompletion, PortId) {
    let mut ids = SequenceIdGenerator::new(991_700_000);
    let (program, key, input, output) = payload_program(&mut ids);
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    let mut host = NullHost;
    let instance = instance(&mut run, &mut host, OwnerKind::Ui, program);
    run.start(
        instance,
        key,
        BTreeMap::from([(input, Value::Str("prototype".into()))]),
    )
    .unwrap();
    drain(&mut run, &mut host);
    let mut completed = run.take_completed();
    assert_eq!(completed.len(), 1);
    (completed.pop().unwrap(), output)
}

fn oracle(queue: &CompletedTaskQueue) -> usize {
    queue
        .iter()
        .map(|completion| crate::events::values_bytes(&completion.values).unwrap_or(usize::MAX))
        .fold(0usize, usize::saturating_add)
}

#[test]
fn completed_payload_cache_matches_values_through_bounded_history_mutations() {
    let (prototype, output) = prototype();
    let mut queue = CompletedTaskQueue::default();
    let mut expected = std::collections::VecDeque::new();
    for index in 0..4096 {
        let mut completion = prototype.clone();
        completion.values = BTreeMap::from([(output, Value::Str("x".repeat(index % 257)))]);
        let cost = crate::events::values_bytes(&completion.values).unwrap();
        expected.push_back(completion.values.clone());
        queue.push_back(completion, cost);
    }
    assert_eq!(queue.payload_bytes(), oracle(&queue));
    let bytes = queue.payload_bytes();
    // This bounded stress exercises repeated budget-style reads with a full
    // default-sized history. No timing threshold or production counter is used.
    for _ in 0..10_000 {
        assert_eq!(queue.payload_bytes(), bytes);
        assert_eq!(queue.len(), 4096);
    }
    for _ in 0..97 {
        assert_eq!(
            queue.pop_front().unwrap().values,
            expected.pop_front().unwrap()
        );
        assert_eq!(queue.payload_bytes(), oracle(&queue));
    }
    queue.retain(|completion| match &completion.values[&output] {
        Value::Str(text) => text.len() % 3 != 0,
        _ => unreachable!(),
    });
    expected.retain(|values| match &values[&output] {
        Value::Str(text) => text.len() % 3 != 0,
        _ => unreachable!(),
    });
    assert_eq!(queue.payload_bytes(), oracle(&queue));
    let taken = queue.take();
    assert_eq!(
        taken
            .into_iter()
            .map(|completion| completion.values)
            .collect::<Vec<_>>(),
        expected.into_iter().collect::<Vec<_>>()
    );
    assert_eq!(queue.payload_bytes(), 0);
    assert!(queue.is_empty());
    assert!(queue.pop_front().is_none());
    let cost = crate::events::values_bytes(&prototype.values).unwrap();
    queue.push_back(prototype, cost);
    assert_eq!(queue.payload_bytes(), oracle(&queue));
    queue.clear();
    assert_eq!(queue.payload_bytes(), 0);
    assert!(queue.take().is_empty());
}

#[test]
fn completed_payload_cache_recovers_exact_cost_after_saturation_and_eviction() {
    let (prototype, _) = prototype();
    let mut queue = CompletedTaskQueue::default();
    // Synthetic admitted costs isolate saturating-accounting arithmetic without
    // allocating impossible payloads or weakening real value validation.
    queue.push_back(prototype.clone(), usize::MAX - 3);
    queue.push_back(prototype.clone(), 10);
    queue.push_back(prototype.clone(), 12);
    for _ in 0..1000 {
        assert_eq!(queue.payload_bytes(), usize::MAX);
        assert_eq!(queue.len(), 3);
    }
    queue.pop_front();
    assert_eq!(
        queue.payload_bytes(),
        22,
        "subtracting from MAX would undercharge"
    );
    queue.pop_front();
    assert_eq!(queue.payload_bytes(), 12);
    let mut overflowing = prototype.clone();
    overflowing.values.clear();
    queue.push_back(overflowing, usize::MAX);
    queue.retain(|completion| !completion.values.is_empty());
    assert_eq!(queue.payload_bytes(), 12);
    queue.push_back(prototype.clone(), usize::MAX);
    assert_eq!(queue.payload_bytes(), usize::MAX);
    queue.pop_front();
    assert_eq!(queue.payload_bytes(), usize::MAX);
    queue.pop_front();
    assert_eq!(queue.payload_bytes(), 0);
    queue.push_back(prototype, usize::MAX);
    queue.clear();
    assert_eq!(queue.payload_bytes(), 0);
}

#[test]
fn completed_payload_pressure_eviction_and_invalid_cost_remain_conservative() {
    let (prototype, output) = prototype();
    let mut queue = CompletedTaskQueue::default();
    let mut costs = Vec::new();
    for length in [32, 64, 128] {
        let mut completion = prototype.clone();
        completion.values = BTreeMap::from([(output, Value::Str("x".repeat(length)))]);
        let bytes = crate::events::values_bytes(&completion.values).unwrap();
        costs.push(bytes);
        queue.push_back(completion, bytes);
    }
    let budget = costs[2];
    let candidate_bytes = crate::events::values_bytes(&prototype.values).unwrap();
    // Exercise the existing admission arithmetic with multiple oldest-result
    // evictions. The queue must report the exact remaining charge each time.
    let mut evicted = 0;
    while queue.payload_bytes().saturating_add(candidate_bytes) > budget && !queue.is_empty() {
        queue.pop_front();
        evicted += 1;
        assert_eq!(queue.payload_bytes(), oracle(&queue));
    }
    assert_eq!(evicted, 3);
    assert!(candidate_bytes <= budget);
    queue.push_back(prototype.clone(), candidate_bytes);
    assert_eq!(queue.payload_bytes(), oracle(&queue));
    let mut invalid = prototype;
    invalid.values = BTreeMap::from([(output, Value::Str("x".repeat(1024 * 1024)))]);
    let invalid_cost = crate::events::values_bytes(&invalid.values).unwrap_or(usize::MAX);
    assert_eq!(invalid_cost, usize::MAX);
    queue.push_back(invalid, invalid_cost);
    assert_eq!(queue.payload_bytes(), usize::MAX);
    assert_eq!(queue.payload_bytes(), oracle(&queue));
    queue.pop_front();
    assert_eq!(queue.payload_bytes(), usize::MAX);
    queue.pop_front();
    assert_eq!(queue.payload_bytes(), 0);
}

#[test]
fn completed_payload_budget_queries_keep_fifo_and_owner_retirement_exact() {
    let mut ids = SequenceIdGenerator::new(991_800_000);
    let (program, key, input, output) = payload_program(&mut ids);
    let limits = RunLimits {
        diagnostics: 3,
        ..Default::default()
    };
    let mut run = RunSession::new(limits, Default::default()).unwrap();
    let mut host = NullHost;
    let first = instance(&mut run, &mut host, OwnerKind::Ui, program.clone());
    let second = instance(&mut run, &mut host, OwnerKind::Ui, program);
    for index in 0..5 {
        let target = if index % 2 == 0 { first } else { second };
        run.start(
            target,
            key,
            BTreeMap::from([(input, Value::Str(format!("result {index}")))]),
        )
        .unwrap();
        drain(&mut run, &mut host);
        assert_eq!(
            run.scheduler.completed.payload_bytes(),
            oracle(&run.scheduler.completed)
        );
    }
    let expected = ["result 2", "result 3", "result 4"];
    let values = |run: &RunSession| {
        run.scheduler
            .completed
            .iter()
            .map(|completion| completion.values[&output].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(values(&run), expected.map(|text| Value::Str(text.into())));
    let bytes = run.live_bytes();
    for _ in 0..1000 {
        assert_eq!(run.live_bytes(), bytes);
        assert_eq!(values(&run), expected.map(|text| Value::Str(text.into())));
    }
    // Real allocation admission still charges the retained completion history.
    // Rejecting a new invocation must neither consume nor edit those results.
    run.limits.live_bytes = bytes;
    let error = run
        .start(
            first,
            key,
            BTreeMap::from([(input, Value::Str("blocked".into()))]),
        )
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(run.live_bytes(), bytes);
    assert_eq!(values(&run), expected.map(|text| Value::Str(text.into())));
    run.limits.live_bytes = RunLimits::default().live_bytes;
    run.close_owner(first.owner, &mut host).unwrap();
    assert_eq!(run.scheduler.completed.len(), 1);
    assert_eq!(
        run.scheduler.completed.payload_bytes(),
        oracle(&run.scheduler.completed)
    );
    let remaining_bytes = run.scheduler.completed.payload_bytes();
    let before_take = run.live_bytes();
    let remaining = run.take_completed();
    assert_eq!(remaining[0].scope.owner, second.owner);
    assert_eq!(remaining[0].values[&output], Value::Str("result 3".into()));
    assert_eq!(run.live_bytes(), before_take - remaining_bytes);
    assert_eq!(run.scheduler.completed.payload_bytes(), 0);
    assert!(run.take_completed().is_empty());
    run.start(
        second,
        key,
        BTreeMap::from([(input, Value::Str("after take".into()))]),
    )
    .unwrap();
    drain(&mut run, &mut host);
    assert!(run.scheduler.completed.payload_bytes() > 0);
    run.stop(&mut host);
    assert_eq!(run.scheduler.completed.payload_bytes(), 0);
    assert!(run.take_completed().is_empty());
}

/// Explicit diagnostic only: this measures the completed-history accounting
/// branch, not the whole RunSession tick, renderer, startup, or GUI FPS.
#[test]
#[ignore = "bounded completed-history CPU comparison; run explicitly with --ignored --nocapture"]
fn completed_payload_accounting_cpu_comparison() {
    use std::{hint::black_box, time::Instant};

    const HISTORY: usize = 4096;
    const GROUPS: usize = 5;
    const QUERIES: usize = 200;
    let (prototype, output) = prototype();
    let mut queue = CompletedTaskQueue::default();
    for index in 0..HISTORY {
        let mut completion = prototype.clone();
        completion.values = BTreeMap::from([(output, Value::Str("x".repeat(index % 257)))]);
        let bytes = crate::events::values_bytes(&completion.values).unwrap();
        queue.push_back(completion, bytes);
    }
    let expected = oracle(&queue);
    assert_eq!(queue.payload_bytes(), expected);
    for _ in 0..5 {
        assert_eq!(black_box(oracle(black_box(&queue))), expected);
        assert_eq!(black_box(black_box(&queue).payload_bytes()), expected);
    }
    fn measure(
        queue: &CompletedTaskQueue,
        query: impl Fn(&CompletedTaskQueue) -> usize,
    ) -> (u128, [usize; QUERIES]) {
        let mut results = [0; QUERIES];
        let started = Instant::now();
        for result in &mut results {
            *result = black_box(query(black_box(queue)));
        }
        (started.elapsed().as_nanos(), results)
    }
    let mut groups = Vec::with_capacity(GROUPS);
    for group in 0..GROUPS {
        // Alternate order to avoid assigning every cold/hot position to the
        // same implementation. Both query exactly the same immutable objects.
        let ((old_ns, old_values), (cached_ns, cached_values)) = if group % 2 == 0 {
            (
                measure(&queue, oracle),
                measure(&queue, |queue| queue.payload_bytes()),
            )
        } else {
            let cached = measure(&queue, |queue| queue.payload_bytes());
            let old = measure(&queue, oracle);
            (old, cached)
        };
        assert_eq!(old_values, [expected; QUERIES]);
        assert_eq!(cached_values, old_values);
        assert_eq!(queue.len(), HISTORY);
        assert_eq!(queue.payload_bytes(), oracle(&queue));
        groups.push(format!(
            "{{\"group\":{group},\"old_first\":{},\"old_total_ns\":{old_ns},\"cached_total_ns\":{cached_ns},\"old_ns_per_query\":{},\"cached_ns_per_query\":{},\"all_values_equal\":true}}",
            group % 2 == 0,
            old_ns as f64 / QUERIES as f64,
            cached_ns as f64 / QUERIES as f64,
        ));
    }
    println!(
        "{{\"schema\":\"cell.completed_payload_cpu_comparison.v1\",\"scope\":\"completed-history accounting branch only; not whole tick or FPS\",\"debug_assertions\":{},\"history\":{HISTORY},\"queries_per_group\":{QUERIES},\"payload_shape\":\"one String per result, lengths 0 through 256\",\"expected_payload_bytes\":{expected},\"groups\":[{}]}}",
        cfg!(debug_assertions),
        groups.join(","),
    );
}
