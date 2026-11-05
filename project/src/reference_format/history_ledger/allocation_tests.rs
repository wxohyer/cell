//! Native allocation observations of the production ledger entry points.
//! These counters measure requested allocation bytes, not RSS or budget fees.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    hint::black_box,
    mem::size_of,
};

#[derive(Clone, Copy, Default)]
struct Counts {
    calls: usize,
    bytes: usize,
}
std::thread_local! {
    static ACTIVE: Cell<Option<Counts>> = const { Cell::new(None) };
}

struct ObservedSystem;

fn record(bytes: usize) {
    // A constant-initialized Cell neither allocates nor borrows during an
    // allocator callback. Ignore TLS teardown; never unwind from GlobalAlloc.
    let _ = ACTIVE.try_with(|active| {
        if let Some(mut counts) = active.get() {
            counts.calls = counts.calls.saturating_add(1);
            counts.bytes = counts.bytes.saturating_add(bytes);
            active.set(Some(counts));
        }
    });
}

unsafe impl GlobalAlloc for ObservedSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let result = unsafe { System.alloc(layout) };
        if !result.is_null() {
            record(layout.size());
        }
        result
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let result = unsafe { System.alloc_zeroed(layout) };
        if !result.is_null() {
            record(layout.size());
        }
        result
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = unsafe { System.realloc(ptr, layout, new_size) };
        if !result.is_null() {
            record(new_size);
        }
        result
    }
}

#[global_allocator]
static ALLOCATOR: ObservedSystem = ObservedSystem;

pub(super) fn measured<T>(run: impl FnOnce() -> T) -> (T, usize, usize) {
    struct Scope;
    impl Drop for Scope {
        fn drop(&mut self) {
            ACTIVE.with(|active| active.set(None));
        }
    }
    // Optional attribution maps allocate their own diagnostic nodes. Disable
    // that observer on this test thread before measuring the production work;
    // this guard does not consume, refund or reset any Budget allowance.
    drop(Budget::trace_resident_for_test());
    ACTIVE.with(|active| {
        assert!(active.get().is_none(), "nested allocation observation");
        active.set(Some(Counts::default()));
    });
    let scope = Scope;
    let result = run();
    let counts = ACTIVE.with(|active| active.replace(None)).unwrap();
    drop(scope);
    (result, counts.calls, counts.bytes)
}

fn reference(project: db::ProjectId, role: Role, label: &str, length: u64) -> ObjectRef {
    ObjectRef {
        project,
        role,
        version: VERSION,
        digest: db::BlobId::for_bytes(label.as_bytes()),
        length,
    }
}

#[test]
fn ledger_map_prepays_actual_unique_and_shared_path_allocations() {
    let mut ids = SequenceIdGenerator::new(0x63a000);
    let project = ids.generate();
    let mut map = Map::default();
    let mut keys = Vec::new();
    for number in 0..256 {
        let raw = reference(project, Role::RawBody, &number.to_string(), 1);
        let (key, fact) = Fact::object(raw, Vec::new());
        let upper = map.put_allocation_upper(&key);
        let value = Value::from_fact(fact, None);
        let (_, _, bytes) = measured(|| map.put(key, value));
        assert!(bytes as u64 <= upper, "insert {number}: {bytes} <= {upper}");
        keys.push(key);
    }
    assert_eq!(map.len(), keys.len());
    let old = map.clone();
    let mut shared_updates = 0;
    for key in keys {
        let mut value = map.get(&key).unwrap().clone();
        value.full = 1;
        let upper = map.put_allocation_upper(&key);
        let (_, calls, bytes) = measured(|| map.put(key, value));
        assert!(bytes as u64 <= upper);
        assert_eq!(calls > 0, upper > 0);
        shared_updates += usize::from(calls > 0);
        assert_eq!(old.get(&key).unwrap().full, 0);
        let mut value = map.get(&key).unwrap().clone();
        value.full = 0;
        assert_eq!(map.put_allocation_upper(&key), 0);
        let (_, calls, bytes) = measured(|| map.put(key, value));
        assert_eq!((calls, bytes), (0, 0));
    }
    assert!(shared_updates > 0);
    assert_eq!(map.charged(), old.charged());
    assert_eq!(map.retained_upper(), old.retained_upper());
}

#[test]
fn history_define_allocates_one_fact_carrier_and_one_map_node() {
    let mut ids = SequenceIdGenerator::new(0x63a100);
    let project = ids.generate();
    let raw = reference(project, Role::RawBody, "allocation-fact", 512);
    let (key, fact) = Fact::object(raw, Vec::new());
    let expected = fact.clone();
    let legacy_fact = fact.clone();
    let mut ledger = HistoryLedger::default();
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    let work = ledger.map.rank_lookup_work_upper();
    let stage = (2 * size_of::<Fact>()) as u64 + ledger.map.put_allocation_upper(&key);

    let (result, calls, bytes) =
        measured(|| ledger.define(project, key, black_box(fact), &mut budget));
    result.unwrap();
    black_box(&ledger);
    assert_eq!(calls, 2, "one fact Arc and one persistent-map node");
    assert_eq!(ledger.map.get(&key).unwrap().fact.as_ref(), &expected);
    let mut expected_remaining = before;
    expected_remaining.visits -= 1;
    expected_remaining.work -= work;
    expected_remaining.stage -= stage;
    assert_eq!(budget.remaining_allowance(), expected_remaining);

    // Positive control for the removed allocation pattern only. The real
    // production define above performs all validation; this is not a second
    // implementation of the ledger algorithm. Both resulting maps stay live
    // past their observation window so their owning allocations cannot vanish.
    let (legacy, legacy_calls, legacy_bytes) = measured(|| {
        let mut value = black_box(None::<Value>).unwrap_or(black_box(Value {
            fact: Arc::new(legacy_fact.clone()),
            full: 0,
            shallow: 0,
            baseline: 0,
        }));
        value.fact = Arc::new(legacy_fact);
        let mut map = Map::default();
        map.put(key, black_box(value));
        map
    });
    black_box(&legacy);
    assert_eq!(legacy.get(&key).unwrap().fact.as_ref(), &expected);
    assert_eq!(legacy_calls, calls + 1);
    assert!(legacy_bytes > bytes);
    println!(
        "COLD_LEDGER_DEFINE_ALLOCATION current_calls={calls} current_bytes={bytes} legacy_calls={legacy_calls} legacy_bytes={legacy_bytes}"
    );
}

#[test]
fn history_define_upgrade_preserves_shallow_reachability_and_old_account() {
    let mut ids = SequenceIdGenerator::new(0x63a200);
    let project = ids.generate();
    let raw = reference(project, Role::RawBody, "shallow-allocation-fact", 4096);
    let root = reference(project, Role::HistoryRoot, "shallow-allocation-root", 123);
    let key = Key::Object(raw.role, raw.digest);
    let incomplete = Fact {
        reference: Some(raw.clone()),
        edges: Arc::from([]),
        complete: false,
    };
    let mut initial = HistoryLedger::default();
    let mut preparation = Budget::cold();
    initial
        .define(project, key, incomplete, &mut preparation)
        .unwrap();
    let (root_key, root_fact) = Fact::object(root.clone(), vec![Edge::shallow(&raw)]);
    initial
        .define(project, root_key, root_fact, &mut preparation)
        .unwrap();
    let mut ledger = initial
        .transition(project, Vec::new(), root.clone(), &[], &mut preparation)
        .unwrap();
    let old = ledger.clone();
    let prior = old.map.get(&key).unwrap();
    assert_eq!((prior.full, prior.shallow, prior.baseline), (0, 1, 0));
    assert!(!prior.fact.complete);
    let (_, complete) = Fact::object(raw.clone(), Vec::new());
    let same = complete.clone();
    let mut budget = Budget::cold();

    let (result, calls, _) =
        measured(|| ledger.define(project, key, black_box(complete), &mut budget));
    result.unwrap();
    black_box(&ledger);
    assert_eq!(
        calls, 2,
        "upgrading the existing root needs no discarded fact Arc"
    );
    let current = ledger.map.get(&key).unwrap();
    assert_eq!((current.full, current.shallow, current.baseline), (0, 1, 0));
    assert!(current.fact.complete);
    assert!(!old.map.get(&key).unwrap().fact.complete);
    assert_eq!(
        ledger.logical_bytes(),
        raw.length as u128 + root.length as u128
    );
    assert_eq!(ledger.logical_bytes(), old.logical_bytes());

    let retained_map = ledger.map.clone();
    let (result, noop_calls, noop_bytes) =
        measured(|| ledger.define(project, key, black_box(same), &mut budget));
    result.unwrap();
    assert_eq!((noop_calls, noop_bytes), (0, 0));
    assert!(ledger.map.shares_root(&retained_map));
}

fn planned_batch() -> (db::ProjectId, ObjectBatch, ObjectRef) {
    let mut ids = SequenceIdGenerator::new(0x63a300);
    let project = ids.generate();
    let first = reference(project, Role::RawBody, "first-plan-body", 700);
    let second = reference(project, Role::RawBody, "second-plan-body", 900);
    let root = reference(project, Role::HistoryRoot, "plan-root", 111);
    let mut batch = ObjectBatch::default();
    batch.ledger_facts = vec![
        Fact::object(first.clone(), Vec::new()),
        Fact::object(second.clone(), Vec::new()),
        Fact::object(
            root.clone(),
            vec![
                Edge::object(&first),
                Edge::object(&second),
                Edge::object(&first),
            ],
        ),
    ];
    (project, batch, root)
}

#[test]
fn history_stepper_allocates_one_fact_carrier_with_original_admission() {
    let (project, batch, root) = planned_batch();
    let source = HistoryLedger::default();
    let first = &batch.ledger_facts[0];
    let work = source.map.rank_lookup_work_upper();
    let stage = (2 * size_of::<Fact>()) as u64 + source.map.put_allocation_upper(&first.0);
    let resident = u64::try_from(Map::fact_retained_upper(&first.1) * 3).unwrap();
    let mut budget = Budget::cold();
    let mut task = HistoryLedgerStepper::new(
        &source,
        project,
        batch.ledger_plan(&mut budget).unwrap(),
        root.clone(),
        &[],
        &mut budget,
    )
    .unwrap();
    let before = budget.remaining_allowance();
    let (result, calls, bytes) = measured(|| task.step(&mut budget));
    assert_eq!(result.unwrap(), ProjectionStep::More);
    black_box(&task);
    assert_eq!(calls, 2, "one actual fact Arc and one persistent-map node");
    let mut expected_remaining = before;
    expected_remaining.visits -= 1;
    expected_remaining.work -= work;
    expected_remaining.stage -= stage;
    expected_remaining.resident -= resident;
    assert_eq!(budget.remaining_allowance(), expected_remaining);
    assert!(task.result().is_err());
    while task.step(&mut budget).unwrap() != ProjectionStep::Ready {}
    let completed = task.result().unwrap();
    let mut synchronous_budget = Budget::cold();
    let synchronous = source
        .transition(
            project,
            batch.borrowed_ledger_plan(&mut synchronous_budget).unwrap(),
            root,
            &[],
            &mut synchronous_budget,
        )
        .unwrap();
    assert_eq!(completed.logical_bytes(), 1711);
    assert_eq!(completed.logical_bytes(), synchronous.logical_bytes());
    assert_eq!(source.logical_bytes(), 0);
    for (key, fact) in &batch.ledger_facts {
        assert_eq!(completed.map.get(key).unwrap().fact.as_ref(), fact);
    }
    println!("COLD_LEDGER_STEPPER_ALLOCATION first_step_calls={calls} first_step_bytes={bytes}");
}

#[test]
fn history_borrowed_plan_keeps_order_and_fees_without_vector_allocation() {
    let (project, batch, root) = planned_batch();
    let original_ptr = batch.ledger_facts.as_ptr();
    let mut borrowed_budget = Budget::cold();
    let mut owned_budget = Budget::cold();
    let (count, borrowed_calls, borrowed_bytes) = measured(|| {
        let mut plan = batch.borrowed_ledger_plan(&mut borrowed_budget).unwrap();
        assert_eq!(plan.len(), batch.ledger_facts.len());
        let mut count = 0;
        for expected in &batch.ledger_facts {
            let actual = black_box(plan.next()).unwrap();
            assert_eq!(&actual, expected);
            assert!(Arc::ptr_eq(&actual.1.edges, &expected.1.edges));
            count += 1;
        }
        assert!(plan.next().is_none());
        count
    });
    let (owned, owned_calls, owned_bytes) =
        measured(|| batch.ledger_plan(&mut owned_budget).unwrap());
    black_box(&owned);
    assert_eq!(count, batch.ledger_facts.len());
    assert_eq!(owned, batch.ledger_facts);
    assert_eq!(batch.ledger_facts.as_ptr(), original_ptr);
    assert_eq!((borrowed_calls, borrowed_bytes), (0, 0));
    assert_eq!(owned_calls, 1);
    assert_eq!(owned_bytes, count * size_of::<(Key, Fact)>());
    assert_eq!(
        borrowed_budget.remaining_allowance(),
        owned_budget.remaining_allowance()
    );

    // Feed both actual APIs into the same production transition. Duplicate
    // reachability edges must still charge each immutable body only once.
    let from_borrow = HistoryLedger::default()
        .transition(
            project,
            batch.borrowed_ledger_plan(&mut borrowed_budget).unwrap(),
            root.clone(),
            &[],
            &mut borrowed_budget,
        )
        .unwrap();
    let from_owned = HistoryLedger::default()
        .transition(
            project,
            batch.ledger_plan(&mut owned_budget).unwrap(),
            root,
            &[],
            &mut owned_budget,
        )
        .unwrap();
    assert_eq!(from_borrow.logical_bytes(), 1711);
    assert_eq!(from_borrow.logical_bytes(), from_owned.logical_bytes());
    assert_eq!(
        borrowed_budget.remaining_allowance(),
        owned_budget.remaining_allowance()
    );
    assert_eq!(batch.ledger_facts.as_ptr(), original_ptr);
    println!(
        "COLD_LEDGER_PLAN_ALLOCATION facts={count} borrowed_calls={borrowed_calls} borrowed_bytes={borrowed_bytes} owned_calls={owned_calls} owned_bytes={owned_bytes}"
    );
}

#[test]
fn history_borrowed_plan_refusal_preserves_source_and_original_fees() {
    let (_, batch, _) = planned_batch();
    let original = batch.ledger_facts.clone();
    let original_ptr = batch.ledger_facts.as_ptr();
    let count = batch.ledger_facts.len() as u64;
    let stage = count * size_of::<(Key, Fact)>() as u64;
    for (work, staging) in [(count - 1, stage), (count, stage - 1)] {
        let mut funding = Budget::cold();
        let mut borrowed = funding.take_allowance(0, 0, work, staging, 0).unwrap();
        let mut owned = funding.take_allowance(0, 0, work, staging, 0).unwrap();
        let borrowed_error = batch.borrowed_ledger_plan(&mut borrowed).unwrap_err();
        let owned_error = batch.ledger_plan(&mut owned).unwrap_err();
        assert_eq!(borrowed_error, owned_error);
        assert_eq!(borrowed.remaining_allowance(), owned.remaining_allowance());
        assert_eq!(batch.ledger_facts, original);
        assert_eq!(batch.ledger_facts.as_ptr(), original_ptr);
    }
    let mut funding = Budget::cold();
    let mut exact = funding.take_allowance(0, 0, count, stage, 0).unwrap();
    let plan = batch.borrowed_ledger_plan(&mut exact).unwrap();
    assert_eq!(plan.len(), count as usize);
    assert_eq!(exact.remaining_allowance(), BudgetAllowance::default());
    assert_eq!(batch.ledger_facts, original);
}
