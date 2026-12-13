use super::*;
use std::alloc::{GlobalAlloc, System};
use std::cell::Cell;

struct CountingAllocator;
thread_local! {
    static TRACK:Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS:Cell<usize> = const { Cell::new(0) };
}
fn record_allocation() {
    if TRACK.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
    }
}
// Test-only forwarding allocator; thread-local counting does not observe other
// parallel tests, allocate storage itself, or change production allocation.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record_allocation();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;
fn count_allocations<T>(operation: impl FnOnce() -> T) -> (T, usize) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TRACK.with(|flag| flag.set(false));
        }
    }
    ALLOCATIONS.with(|n| n.set(0));
    TRACK.with(|flag| assert!(!flag.replace(true)));
    let reset = Reset;
    let result = operation();
    drop(reset);
    (result, ALLOCATIONS.with(Cell::get))
}
fn budget() -> DeviceBudget {
    DeviceBudget::new(
        71,
        DeviceBudgetLimits {
            max_physical_bytes: 1_000_000,
            max_resources: 8,
            max_consumers: 4,
            max_inflight_frames: 4,
            max_frame_pins: 16,
        },
    )
}
fn consumer(budget: &DeviceBudget) -> ConsumerLease {
    budget
        .register_consumer(
            ConsumerKind::Other,
            ConsumerBudgetLimits {
                max_working_set_bytes: 1_000_000,
                max_resources: 8,
            },
        )
        .unwrap()
}
fn resource(budget: &DeviceBudget, consumer: &ConsumerLease, id: u8) -> ResourceLease {
    let key = PhysicalKey {
        digest: [id; 32],
        representation: [0; 32],
    };
    let mut reservation = budget
        .reserve(
            consumer,
            key,
            ResourceInfo {
                class: ResourceClass::Geometry,
                bytes: 64,
            },
        )
        .unwrap();
    reservation.try_commit().unwrap()
}
fn workload() -> CpuMetadataWorkloadLimits {
    CpuMetadataWorkloadLimits {
        max_physical_records: 8,
        max_consumers: 4,
        max_members_per_consumer: 8,
        max_submitted_frames: 4,
        max_resource_pins_per_frame: 8,
        max_physical_pins_per_frame: 8,
        max_unsubmitted_frames: Some(2),
        max_external_weak_consumer_owners: Some(4),
        max_ordinary_owner_drop_chains: Some(2),
        max_retiring_frames: Some(4),
        max_retiring_batches: Some(4),
    }
}
#[test]
fn warmed_queries_allocate_no_containers_or_payloads_and_do_not_upgrade_owners() {
    let b = budget();
    let c = consumer(&b);
    let r = resource(&b, &c, 1);
    let mut pins = FramePins::new(&b).unwrap();
    pins.retain_resource(&r).unwrap();
    let strong = (
        Arc::strong_count(&c.owner),
        Arc::strong_count(&r.binding),
        Arc::strong_count(&r.binding.allocation),
    );
    let (_, allocations) = count_allocations(|| {
        for _ in 0..100 {
            let ledger = b.cpu_metadata().unwrap();
            let frame = pins.cpu_metadata().unwrap();
            std::hint::black_box((ledger, frame));
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(
        strong,
        (
            Arc::strong_count(&c.owner),
            Arc::strong_count(&r.binding),
            Arc::strong_count(&r.binding.allocation)
        )
    );
    let (stats, scratch) = count_allocations(|| b.stats());
    drop(stats);
    assert!(
        scratch > 0,
        "legacy stats builds a temporary by-class tree; the new query must not call it"
    );
}
#[test]
fn empty_roots_and_high_alignment_have_conservative_layouts() {
    #[repr(align(64))]
    struct Aligned([u8; 3]);
    assert_eq!(Aligned([1, 2, 3]).0, [1, 2, 3]);
    let (arc, offset) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<Aligned>())
        .unwrap();
    assert_eq!(offset, 64);
    assert_eq!(
        arc_layout::<Aligned>().unwrap(),
        arc.pad_to_align().size() as u64
    );
    assert_eq!(arc_layout::<Aligned>().unwrap(), 128);
    assert!(tree_node::<Aligned, Aligned>().unwrap() >= 11 * 2 * size_of::<Aligned>() as u64);
    assert!(tree::<u64, u64>(0).unwrap() > 0);
    assert!(tree::<u64, u64>(usize::MAX).is_err());
    assert!(FramePins::forecast_cpu_metadata(usize::MAX, 1).is_err());
    let b = budget();
    let baseline = b.cpu_metadata().unwrap();
    let c = consumer(&b);
    let r = resource(&b, &c, 1);
    drop(r);
    drop(c);
    let empty = b.cpu_metadata().unwrap();
    assert_eq!(empty.physical_records, 0);
    assert_eq!(empty.consumers, 0);
    assert_eq!(
        empty.footprint, baseline.footprint,
        "formerly used empty roots retain the same conservative floor"
    );
    assert!(
        FramePins::new(&b)
            .unwrap()
            .cpu_metadata()
            .unwrap()
            .footprint
            .owned_heap_upper_bytes
            > 0
    );
}
#[test]
fn distinct_consumer_bindings_count_once_and_duplicate_pins_do_not_grow() {
    let b = budget();
    let a = consumer(&b);
    let c = consumer(&b);
    let ra = resource(&b, &a, 1);
    let rc = resource(&b, &c, 1);
    let state = b.cpu_metadata().unwrap();
    assert_eq!(state.physical_records, 1);
    assert_eq!(state.consumers, 2);
    assert_eq!(state.consumer_members, 2);
    let mut pins = FramePins::new(&b).unwrap();
    pins.retain_resource(&ra).unwrap();
    let one = pins.cpu_metadata().unwrap();
    pins.retain_resource(&ra).unwrap();
    assert_eq!(pins.cpu_metadata().unwrap(), one);
    pins.retain_resource(&rc).unwrap();
    let two = pins.cpu_metadata().unwrap();
    assert_eq!(two.resource_pins, 2);
    let receipt = pins.submit().unwrap();
    let current = b.cpu_metadata().unwrap();
    assert_eq!(current.submitted_frames, 1);
    assert_eq!(current.submitted_resource_pins, 2);
    assert_eq!(current.physical_records, 1);
    assert_eq!(current.consumer_members, 2);
    assert!(receipt.complete());
}
#[test]
fn real_retired_pin_owner_outlives_active_entry_and_releases_only_after_payload() {
    let b = budget();
    let c = consumer(&b);
    let weak = c.downgrade();
    let r = resource(&b, &c, 1);
    let mut pins = FramePins::new(&b).unwrap();
    pins.retain_resource(&r).unwrap();
    let receipt = pins.submit().unwrap();
    let duplicate = receipt.clone();
    drop(r);
    drop(c);
    assert!(weak.upgrade().is_some());
    let retired = receipt.take_retired().unwrap(); // exact production complete() transfer path
    let during = b.cpu_metadata().unwrap();
    assert_eq!(during.submitted_frames, 0);
    assert_eq!(during.retiring.frames, 1);
    assert_eq!(during.retiring.batches, 1);
    assert!(during.footprint.transient_upper_bytes > 0);
    assert_eq!(during.physical_records, 1);
    assert_eq!(during.consumers, 1);
    assert!(
        weak.upgrade().is_some(),
        "real strong pin owner, not only a recorded byte count"
    );
    assert!(!duplicate.complete());
    // A second thread can query during the held retirement: no ledger lock is held.
    let copy = b.clone();
    let observed = std::thread::spawn(move || copy.cpu_metadata().unwrap())
        .join()
        .unwrap();
    assert_eq!(observed.retiring, during.retiring);
    drop(retired);
    let after = b.cpu_metadata().unwrap();
    assert_eq!(after.retiring, RetiringFrameCpuMetadata::default());
    assert_eq!(after.physical_records, 0);
    assert_eq!(after.consumers, 0);
    assert!(weak.upgrade().is_none());
    assert!(
        after.coverage_gaps.external_weak_consumer_owners,
        "the retained dead Weak control block is explicitly outside current ledger query"
    );
}
#[test]
fn dropped_receipt_keeps_pins_and_batch_invalidation_drops_outside_lock() {
    let b = budget();
    let c = consumer(&b);
    let weak = c.downgrade();
    let r = resource(&b, &c, 1);
    for _ in 0..2 {
        let mut pins = FramePins::new(&b).unwrap();
        pins.retain_resource(&r).unwrap();
        drop(pins.submit().unwrap());
    }
    drop(r);
    drop(c);
    let before = b.cpu_metadata().unwrap();
    assert_eq!(before.submitted_frames, 2);
    assert!(weak.upgrade().is_some());
    // Inspect the same batch payload construction used by terminal invalidate.
    let retired = {
        let mut state = lock(&b.inner.state);
        state.valid = false;
        let frames = std::mem::take(&mut state.frames);
        RetiredFramePins::new(
            b.inner.clone(),
            &mut state,
            RetiredFramePayload::Many(frames),
        )
    };
    let during = b.cpu_metadata().unwrap();
    assert!(!during.valid);
    assert_eq!(during.retiring.frames, 2);
    assert_eq!(during.retiring.batches, 1);
    assert!(during.footprint.transient_upper_bytes > before.footprint.inline_bytes);
    assert!(weak.upgrade().is_some());
    drop(retired);
    assert!(weak.upgrade().is_none());
    assert_eq!(b.cpu_metadata().unwrap().retiring.frames, 0);
    b.invalidate();
    assert_eq!(
        b.cpu_metadata().unwrap().retiring,
        RetiringFrameCpuMetadata::default()
    );
}
#[test]
fn physical_gpu_bytes_do_not_become_cpu_metadata_and_default_admission_is_unchanged() {
    let a = budget();
    let ca = consumer(&a);
    let ra = resource(&a, &ca, 1);
    let b = budget();
    let cb = consumer(&b);
    let mut reservation = b
        .reserve(
            &cb,
            PhysicalKey {
                digest: [1; 32],
                representation: [0; 32],
            },
            ResourceInfo {
                class: ResourceClass::Geometry,
                bytes: 500_000,
            },
        )
        .unwrap();
    let rb = reservation.try_commit().unwrap();
    assert_eq!(
        a.cpu_metadata().unwrap().footprint,
        b.cpu_metadata().unwrap().footprint
    );
    assert_ne!(a.stats().physical_bytes, b.stats().physical_bytes);
    // Opening more local pins than submitted slots remains existing behavior;
    // the new forecast must expose the missing caller lifetime bound instead.
    let pins = (0..8)
        .map(|_| FramePins::new(&a).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(a.cpu_metadata().unwrap().submitted_frames, 0);
    drop(pins);
    drop((ra, rb));
}
#[test]
fn forecast_requires_explicit_lifetime_bounds_and_is_not_current_allowance() {
    let b = budget();
    let w = workload();
    let complete = DeviceBudget::forecast_cpu_metadata(b.limits(), w).unwrap();
    assert_eq!(
        complete.coverage,
        CpuMetadataForecastCoverage::CallerBounded
    );
    assert!(
        complete.footprint.unwrap().total_upper_bytes().unwrap()
            > b.cpu_metadata()
                .unwrap()
                .footprint
                .total_upper_bytes()
                .unwrap()
    );
    for missing in 0..5 {
        let mut w = w;
        match missing {
            0 => w.max_unsubmitted_frames = None,
            1 => w.max_external_weak_consumer_owners = None,
            2 => w.max_retiring_frames = None,
            3 => w.max_retiring_batches = None,
            _ => w.max_ordinary_owner_drop_chains = None,
        };
        let partial = DeviceBudget::forecast_cpu_metadata(b.limits(), w).unwrap();
        assert!(partial.footprint.is_none());
        assert!(
            matches!(partial.coverage,CpuMetadataForecastCoverage::MissingBounds(gaps) if gaps.any())
        );
    }
    let mut too_large = w;
    too_large.max_physical_records += 1;
    assert!(DeviceBudget::forecast_cpu_metadata(b.limits(), too_large).is_err());
    let mut overflow = w;
    overflow.max_unsubmitted_frames = Some(usize::MAX);
    assert_eq!(
        DeviceBudget::forecast_cpu_metadata(b.limits(), overflow).unwrap_err(),
        ResourceBudgetError::Overflow
    );
    let mut no_tails = w;
    no_tails.max_ordinary_owner_drop_chains = Some(0);
    let without_tails = DeviceBudget::forecast_cpu_metadata(b.limits(), no_tails)
        .unwrap()
        .footprint
        .unwrap();
    assert_eq!(
        complete.footprint.unwrap().transient_upper_bytes - without_tails.transient_upper_bytes,
        2 * retired_referents(1, 0).unwrap()
    );
    let mut tail_overflow = w;
    tail_overflow.max_ordinary_owner_drop_chains = Some(usize::MAX);
    assert_eq!(
        DeviceBudget::forecast_cpu_metadata(b.limits(), tail_overflow).unwrap_err(),
        ResourceBudgetError::Overflow
    );
    let mut no_owner = w;
    no_owner.max_retiring_batches = Some(0);
    assert!(DeviceBudget::forecast_cpu_metadata(b.limits(), no_owner).is_err());
    let zero = CpuMetadataWorkloadLimits {
        max_physical_records: 0,
        max_consumers: 0,
        max_members_per_consumer: 0,
        max_submitted_frames: 0,
        max_resource_pins_per_frame: 0,
        max_physical_pins_per_frame: 0,
        max_unsubmitted_frames: Some(0),
        max_external_weak_consumer_owners: Some(0),
        max_ordinary_owner_drop_chains: Some(0),
        max_retiring_frames: Some(0),
        max_retiring_batches: Some(0),
    };
    assert!(
        DeviceBudget::forecast_cpu_metadata(b.limits(), zero)
            .unwrap()
            .footprint
            .unwrap()
            .owned_heap_upper_bytes
            > 0
    );
}
#[test]
fn metadata_overflow_fails_query_but_does_not_interrupt_original_cleanup() {
    let b = budget();
    let c = consumer(&b);
    let weak = c.downgrade();
    let r = resource(&b, &c, 1);
    let mut pins = FramePins::new(&b).unwrap();
    pins.retain_resource(&r).unwrap();
    let receipt = pins.submit().unwrap();
    drop(r);
    drop(c);
    lock(&b.inner.state).cpu_retiring.upper_bytes = u64::MAX;
    assert!(receipt.complete());
    assert!(weak.upgrade().is_none());
    assert_eq!(b.cpu_metadata().unwrap_err(), ResourceBudgetError::Overflow);
    assert_eq!(b.stats().physical_resources, 0);
}

#[test]
fn cold_platform_mutex_initialization_is_separate_from_steady_query_allocations() {
    let b = budget();
    let (_, cold) = count_allocations(|| b.cpu_metadata().unwrap());
    let (_, steady) = count_allocations(|| b.cpu_metadata().unwrap());
    eprintln!(
        "metadata query allocation observations: cold platform lock={cold}, steady containers/payload={steady}; platform runtime excluded"
    );
    assert_eq!(steady, 0);
    #[cfg(target_os = "macos")]
    assert!(
        cold > 0,
        "locked Rust 1.100.1 macOS pthread mutex initializes private storage on first lock"
    );
}
#[test]
fn empty_batch_retirement_keeps_its_outer_root_upper_until_real_owner_drop() {
    let b = budget();
    let retired = {
        let mut state = lock(&b.inner.state);
        RetiredFramePins::new(
            b.inner.clone(),
            &mut state,
            RetiredFramePayload::Many(BTreeMap::new()),
        )
    };
    let during = b.cpu_metadata().unwrap();
    assert_eq!(during.retiring.frames, 0);
    assert_eq!(during.retiring.batches, 1);
    assert_eq!(
        during.retiring.upper_bytes,
        direct::<RetiredFramePins>() + tree::<SubmissionId, FrameRecord>(0).unwrap()
    );
    drop(retired);
    assert_eq!(
        b.cpu_metadata().unwrap().retiring,
        RetiringFrameCpuMetadata::default()
    );
}
