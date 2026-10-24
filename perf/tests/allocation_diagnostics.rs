#![cfg(feature = "allocation-diagnostics")]

use cell_perf::allocation::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

#[global_allocator]
static ALLOCATOR: ObservedAllocator<System> = ObservedAllocator::new(System);

fn config(stack: Option<StackSamplingConfig>) -> DiagnosticsConfig {
    DiagnosticsConfig {
        phases: true,
        observer_phase: 10,
        correlation: 73,
        stack,
    }
}
fn allocate(bytes: usize) -> *mut u8 {
    let pointer = unsafe { ALLOCATOR.alloc(Layout::from_size_align(bytes, 8).unwrap()) };
    assert!(!pointer.is_null());
    pointer
}
fn free(pointer: *mut u8, bytes: usize) {
    unsafe { ALLOCATOR.dealloc(pointer, Layout::from_size_align(bytes, 8).unwrap()) };
}
fn closed(snapshot: &AllocationSnapshot) {
    let diagnostics = snapshot.diagnostics.as_ref().unwrap();
    let total = serde_json::to_value(snapshot.counters).unwrap();
    let phases: Vec<_> = diagnostics
        .phases
        .iter()
        .map(|phase| serde_json::to_value(phase.exclusive).unwrap())
        .collect();
    for (key, value) in total.as_object().unwrap() {
        let sum: u64 = phases
            .iter()
            .map(|phase| phase[key].as_u64().unwrap())
            .sum();
        assert_eq!(
            value.as_u64().unwrap(),
            sum,
            "exclusive ledger failed for {key}"
        );
    }
}
static EPOCHS: [AtomicU64; 128] = [const { AtomicU64::new(0) }; 128];
static ELIGIBLE: [AtomicU64; 128] = [const { AtomicU64::new(0) }; 128];
static STRATA: [AtomicU64; 128] = [const { AtomicU64::new(0) }; 128];
static PROBABILITY: [AtomicU64; 128] = [const { AtomicU64::new(0) }; 128];
static FAIL_REQUESTS: AtomicBool = AtomicBool::new(false);
struct ControlledFailure;
// SAFETY: successful storage forwards to System; failures never touch the old block.
unsafe impl GlobalAlloc for ControlledFailure {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if FAIL_REQUESTS.load(Ordering::Relaxed) {
            std::ptr::null_mut()
        } else {
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, _: *mut u8, _: Layout, _: usize) -> *mut u8 {
        std::ptr::null_mut()
    }
}
fn retain(ticket: StackSampleTicket) -> StackSampleOutcome {
    let slot = ticket.ordinal as usize - 1;
    EPOCHS[slot].store(ticket.capture_id, Ordering::Relaxed);
    ELIGIBLE[slot].store(ticket.eligible_index, Ordering::Relaxed);
    STRATA[slot].store(ticket.stratum as u64, Ordering::Relaxed);
    PROBABILITY[slot].store(ticket.probability_denominator as u64, Ordering::Relaxed);
    StackSampleOutcome {
        retained: true,
        truncated: false,
    }
}
fn reentrant(ticket: StackSampleTicket) -> StackSampleOutcome {
    let _ = retain(ticket);
    let pointer = allocate(24);
    free(pointer, 24);
    StackSampleOutcome {
        retained: true,
        truncated: true,
    }
}
static CALLBACK_ENTERED: AtomicBool = AtomicBool::new(false);
static CALLBACK_RELEASE: AtomicBool = AtomicBool::new(false);
fn held_collector(_: StackSampleTicket) -> StackSampleOutcome {
    CALLBACK_ENTERED.store(true, Ordering::Release);
    while !CALLBACK_RELEASE.load(Ordering::Acquire) {
        std::hint::spin_loop();
    }
    StackSampleOutcome {
        retained: true,
        truncated: false,
    }
}

// All scenarios run in one test: global capture windows never overlap test-runner peers.
#[test]
fn phase_ledger_and_bounded_stack_tickets_preserve_execution_and_epoch_contracts() {
    // Starting inside an already active guard must attribute the first event,
    // rather than losing the prefix because the guard predates this epoch.
    let outer = StageGuard::enter(1);
    let empty = AllocationWindow::start_with_diagnostics(config(None))
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(
        empty.counters,
        AllocationCounters::default(),
        "observation must allocate nothing"
    );
    assert_eq!(empty.diagnostics.unwrap().phases[1].clipped_entries, 1);
    let window = AllocationWindow::start_with_diagnostics(config(None)).unwrap();
    let first = {
        let _same_ancestor = StageGuard::enter(1);
        let _inner = StageGuard::enter(3);
        allocate(16)
    };
    let second = allocate(32);
    let zeroed = {
        let _phase = StageGuard::enter(4);
        let pointer = unsafe { ALLOCATOR.alloc_zeroed(Layout::from_size_align(8, 8).unwrap()) };
        assert!(!pointer.is_null());
        let pointer =
            unsafe { ALLOCATOR.realloc(pointer, Layout::from_size_align(8, 8).unwrap(), 16) };
        assert!(!pointer.is_null());
        pointer
    };
    {
        let _observer = StageGuard::enter(10);
        let _nested_helper = StageGuard::enter(7);
        let own = allocate(48);
        free(own, 48);
    }
    // The free executes in phase 1 even though phase 3 allocated this pointer.
    free(first, 16);
    free(second, 32);
    free(zeroed, 16);
    let snapshot = window.finish().unwrap();
    let phases = snapshot.diagnostics.unwrap();
    assert!(phases.complete && snapshot.accounting_complete);
    assert_eq!(phases.phases[3].exclusive.alloc_requested_bytes, 16);
    assert_eq!(phases.phases[3].exclusive.dealloc_calls, 0);
    assert_eq!(phases.phases[1].exclusive.dealloc_requested_bytes, 64);
    assert_eq!(phases.phases[4].exclusive.zeroed_calls, 1);
    assert_eq!(phases.phases[4].exclusive.realloc_successes, 1);
    assert_eq!(
        phases.phases[1].inclusive.alloc_calls, 2,
        "duplicate ancestors count once"
    );
    assert_eq!(phases.phases[10].exclusive.alloc_requested_bytes, 48);
    assert_eq!(
        phases.phases[7].inclusive.alloc_calls, 0,
        "observer helpers stay isolated"
    );
    closed(&snapshot);

    // Old guards remain valid execution context across replacement; dropping
    // one only changes TLS, and cannot close or reset an allocation epoch.
    let previous = AllocationWindow::start_with_diagnostics(config(None)).unwrap();
    let replacement = AllocationWindow::start_replacing();
    assert!(previous.finish().is_none());
    drop(outer);
    assert!(replacement.finish().is_some());
    let window = AllocationWindow::start_with_diagnostics(config(None)).unwrap();
    let pointer = allocate(8);
    free(pointer, 8);
    let after_drop = window.finish().unwrap();
    assert_eq!(
        after_drop.diagnostics.unwrap().phases[0]
            .exclusive
            .alloc_calls,
        1
    );
    closed(&after_drop);

    // Bounded TLS overflow and out-of-order guards are visible invalid evidence;
    // even then every process counter belongs to exactly one exclusive bucket.
    let window = AllocationWindow::start_with_diagnostics(config(None)).unwrap();
    let mut guards: [Option<StageGuard>; ALLOCATION_STAGE_DEPTH + 1] =
        std::array::from_fn(|_| None);
    for guard in &mut guards {
        *guard = Some(StageGuard::enter(2));
    }
    let pointer = allocate(8);
    free(pointer, 8);
    while let Some(guard) = guards.iter_mut().rev().find(|guard| guard.is_some()) {
        drop(guard.take());
    }
    let overflow = window.finish().unwrap();
    assert!(!overflow.diagnostics.unwrap().complete);
    assert!(overflow.diagnostics.unwrap().stack_overflow_entries > 0);
    closed(&overflow);
    let window = AllocationWindow::start_with_diagnostics(config(None)).unwrap();
    let parent = StageGuard::enter(4);
    let child = StageGuard::enter(5);
    drop(parent);
    let pointer = allocate(8);
    free(pointer, 8);
    drop(child);
    let reordered = window.finish().unwrap();
    assert_eq!(reordered.diagnostics.unwrap().stack_order_errors, 1);
    assert!(!reordered.diagnostics.unwrap().complete);
    closed(&reordered);

    let window = AllocationWindow::start_with_diagnostics(config(None)).unwrap();
    std::thread::spawn(|| {
        let _worker = StageGuard::enter(6);
        let pointer = allocate(40);
        free(pointer, 40);
    })
    .join()
    .unwrap();
    let threaded = window.finish().unwrap();
    assert_eq!(
        threaded.diagnostics.unwrap().phases[6]
            .exclusive
            .alloc_requested_bytes,
        40
    );
    closed(&threaded);

    let window = AllocationWindow::start_with_diagnostics(config(Some(StackSamplingConfig {
        probability_denominator: 1,
        large_threshold_bytes: 4096,
        seed: 99,
        max_selected: 2,
        collector: reentrant,
    })))
    .unwrap();
    {
        let _phase = StageGuard::enter(3);
        for _ in 0..4 {
            let pointer = allocate(16);
            free(pointer, 16);
        }
    }
    let sampled = window.finish().unwrap();
    let stack = sampled.diagnostics.unwrap().stack.unwrap();
    assert_eq!(
        (stack.eligible_seen, stack.selected, stack.cap_dropped),
        (4, 2, 2)
    );
    assert_eq!(
        (
            stack.retained,
            stack.truncated,
            stack.reentrant_events,
            stack.inflight
        ),
        (2, 2, 4, 0)
    );
    assert_eq!(
        sampled.diagnostics.unwrap().phases[10]
            .exclusive
            .alloc_calls,
        2
    );
    assert_eq!(EPOCHS[0].load(Ordering::Relaxed), sampled.capture_id);
    assert_eq!(stack_callbacks_inflight(), 0);
    assert!(!stack.detail_complete);
    closed(&sampled);

    // Large alloc/zeroed/realloc requests are a census even when small-request
    // probability is tiny. Bounds and each ticket's actual inclusion p remain explicit.
    let initial = allocate(16);
    let window = AllocationWindow::start_with_diagnostics(config(Some(StackSamplingConfig {
        probability_denominator: u32::MAX,
        large_threshold_bytes: 4096,
        seed: 18,
        max_selected: 2,
        collector: retain,
    })))
    .unwrap();
    let first = allocate(8192);
    let second = unsafe { ALLOCATOR.alloc_zeroed(Layout::from_size_align(8192, 8).unwrap()) };
    assert!(!second.is_null());
    let grown =
        unsafe { ALLOCATOR.realloc(initial, Layout::from_size_align(16, 8).unwrap(), 8192) };
    assert!(!grown.is_null());
    free(first, 8192);
    free(second, 8192);
    free(grown, 8192);
    let large = window.finish().unwrap();
    let stack = large.diagnostics.unwrap().stack.unwrap();
    assert_eq!(
        (stack.small_eligible_seen, stack.large_eligible_seen),
        (0, 3)
    );
    assert_eq!(
        (
            stack.small_selected,
            stack.large_selected,
            stack.large_cap_dropped
        ),
        (0, 2, 1)
    );
    assert!(!stack.detail_complete);
    for slot in 0..2 {
        assert_eq!(STRATA[slot].load(Ordering::Relaxed), 2);
        assert_eq!(PROBABILITY[slot].load(Ordering::Relaxed), 1);
    }
    closed(&large);

    let failing = ObservedAllocator::new(ControlledFailure);
    let layout = Layout::from_size_align(4096, 8).unwrap();
    let preserved = unsafe { failing.alloc(layout) };
    assert!(!preserved.is_null());
    let window = AllocationWindow::start_with_diagnostics(config(Some(StackSamplingConfig {
        probability_denominator: 1,
        large_threshold_bytes: 4096,
        seed: 18,
        max_selected: 128,
        collector: retain,
    })))
    .unwrap();
    FAIL_REQUESTS.store(true, Ordering::Relaxed);
    assert!(unsafe { failing.alloc(layout) }.is_null());
    assert!(unsafe { failing.alloc_zeroed(layout) }.is_null());
    assert!(unsafe { failing.realloc(preserved, layout, 8192) }.is_null());
    let failed = window.finish().unwrap();
    FAIL_REQUESTS.store(false, Ordering::Relaxed);
    unsafe { failing.dealloc(preserved, layout) };
    assert_eq!(
        (
            failed.counters.alloc_failures,
            failed.counters.zeroed_failures,
            failed.counters.realloc_failures
        ),
        (1, 1, 1)
    );
    let stack = failed.diagnostics.unwrap().stack.unwrap();
    assert_eq!(
        (
            stack.eligible_seen,
            stack.small_eligible_seen,
            stack.large_eligible_seen,
            stack.selected
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        failed.requested_live_start_bytes,
        failed.requested_live_end_bytes
    );
    closed(&failed);

    let mut selections = Vec::new();
    for _ in 0..2 {
        let window = AllocationWindow::start_with_diagnostics(config(Some(StackSamplingConfig {
            probability_denominator: 4,
            large_threshold_bytes: 4096,
            seed: 1234,
            max_selected: 128,
            collector: retain,
        })))
        .unwrap();
        for _ in 0..64 {
            let pointer = allocate(8);
            free(pointer, 8);
        }
        let snapshot = window.finish().unwrap();
        let stack = snapshot.diagnostics.unwrap().stack.unwrap();
        assert_eq!(stack.eligible_seen, 64);
        selections.push(
            (0..stack.selected as usize)
                .map(|i| ELIGIBLE[i].load(Ordering::Relaxed))
                .collect::<Vec<_>>(),
        );
        closed(&snapshot);
    }
    assert_eq!(
        selections[0], selections[1],
        "same seed and eligible sequence reproduce selection"
    );
    assert!(!selections[0].is_empty() && selections[0].len() < 64);

    // Finish while a worker's platform collector is in flight. Its old ticket
    // must drain without updating the new epoch's selected/retained counters.
    let begin = std::sync::Arc::new(AtomicBool::new(false));
    let worker_begin = begin.clone();
    let worker = std::thread::spawn(move || {
        while !worker_begin.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        let pointer = allocate(32);
        free(pointer, 32);
    });
    let window = AllocationWindow::start_with_diagnostics(config(Some(StackSamplingConfig {
        probability_denominator: 1,
        large_threshold_bytes: 4096,
        seed: 4,
        max_selected: 1,
        collector: held_collector,
    })))
    .unwrap();
    begin.store(true, Ordering::Release);
    while !CALLBACK_ENTERED.load(Ordering::Acquire) {
        std::hint::spin_loop();
    }
    let old = window.finish().unwrap();
    assert_eq!(old.diagnostics.unwrap().stack.unwrap().inflight, 1);
    assert!(!old.diagnostics.unwrap().complete);
    let fresh = AllocationWindow::start_with_diagnostics(config(Some(StackSamplingConfig {
        probability_denominator: 1,
        large_threshold_bytes: 4096,
        seed: 4,
        max_selected: 0,
        collector: retain,
    })))
    .unwrap();
    CALLBACK_RELEASE.store(true, Ordering::Release);
    worker.join().unwrap();
    let fresh = fresh.finish().unwrap();
    let stack = fresh.diagnostics.unwrap().stack.unwrap();
    assert_eq!((stack.selected, stack.retained, stack.inflight), (0, 0, 0));
    assert_eq!(stack_callbacks_inflight(), 0);
    closed(&fresh);
}
