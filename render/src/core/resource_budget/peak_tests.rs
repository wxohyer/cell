use super::*;

fn key(id: u8) -> PhysicalKey {
    PhysicalKey {
        digest: [id; 32],
        representation: [0; 32],
    }
}
fn info(bytes: u64) -> ResourceInfo {
    ResourceInfo {
        class: ResourceClass::Texture,
        bytes,
    }
}
fn budget(bytes: u64) -> DeviceBudget {
    DeviceBudget::new(
        103,
        DeviceBudgetLimits {
            max_physical_bytes: bytes,
            max_resources: 8,
            max_consumers: 8,
            max_inflight_frames: 2,
            max_frame_pins: 8,
        },
    )
}
fn consumer(budget: &DeviceBudget, bytes: u64) -> ConsumerLease {
    budget
        .register_consumer(
            ConsumerKind::Other,
            ConsumerBudgetLimits {
                max_working_set_bytes: bytes,
                max_resources: 8,
            },
        )
        .unwrap()
}
fn resource(budget: &DeviceBudget, owner: &ConsumerLease, id: u8, bytes: u64) -> ResourceLease {
    budget
        .reserve(owner, key(id), info(bytes))
        .unwrap()
        .commit()
        .unwrap()
}
fn expected(physical: u64, reserved: u64, resident: u64, resources: usize) -> DeviceBudgetPeaks {
    DeviceBudgetPeaks {
        physical_bytes: physical,
        reserved_bytes: reserved,
        resident_bytes: resident,
        physical_resources: resources,
        submitted_frames: 0,
    }
}

#[test]
fn short_lived_reservations_and_residents_are_not_missed_between_queries() {
    let b = budget(64);
    let c = consumer(&b, 64);
    // No query while either short-lived owner is alive.
    drop(b.reserve(&c, key(1), info(24)).unwrap());
    drop(resource(&b, &c, 2, 16));
    assert_eq!(b.stats().physical_bytes, 0);
    assert_eq!(b.peaks(), expected(24, 24, 16, 1));
}

#[test]
fn shared_aliases_and_waiting_reader_commit_never_double_count_a_key() {
    let b = budget(64);
    let first = consumer(&b, 64);
    let second = consumer(&b, 64);
    let creator = b.reserve(&first, key(1), info(12)).unwrap();
    let same_consumer = b.reserve(&first, key(1), info(12)).unwrap();
    let mut waiting = b.reserve(&second, key(1), info(12)).unwrap();
    assert_eq!(b.peaks(), expected(12, 12, 0, 1));
    assert_eq!(waiting.try_commit().unwrap_err(), ResourceBudgetError::Busy);
    assert_eq!(b.peaks(), expected(12, 12, 0, 1));
    let live = creator.commit().unwrap();
    let same_live = same_consumer.commit().unwrap();
    let other_live = waiting.try_commit().unwrap();
    assert_eq!(
        waiting.try_commit().unwrap_err(),
        ResourceBudgetError::AlreadyCommitted
    );
    let physical = live.physical();
    let clone = other_live.clone();
    assert_eq!(b.peaks(), expected(12, 12, 12, 1));
    drop((live, same_live, other_live, clone, waiting));
    assert_eq!(b.stats().physical_bytes, 12);
    drop(physical);
    assert_eq!(b.stats().physical_bytes, 0);
    assert_eq!(b.peaks(), expected(12, 12, 12, 1));
}

#[test]
fn overlapping_old_resident_new_reservation_and_commit_keep_independent_maxima() {
    let b = budget(64);
    let c = consumer(&b, 64);
    let old = resource(&b, &c, 1, 8);
    let new = b.reserve(&c, key(2), info(12)).unwrap();
    assert_eq!(b.peaks(), expected(20, 12, 8, 2));
    let new = new.commit().unwrap();
    assert_eq!(b.peaks(), expected(20, 12, 20, 2));
    drop(old);
    // This reservation is rolled back without a host sampling it.
    drop(b.reserve(&c, key(3), info(16)).unwrap());
    drop(new);
    assert_eq!(b.stats().physical_bytes, 0);
    assert_eq!(b.peaks(), expected(28, 16, 20, 2));
    // Summing independent reserved/resident maxima would be incorrect.
    assert_ne!(
        b.peaks().physical_bytes,
        b.peaks().reserved_bytes + b.peaks().resident_bytes
    );
}

#[test]
fn failed_admission_key_conflict_wrong_domain_and_frame_limit_leave_peaks_unchanged() {
    let b = DeviceBudget::new(
        104,
        DeviceBudgetLimits {
            max_physical_bytes: 8,
            max_resources: 1,
            max_inflight_frames: 1,
            ..DeviceBudgetLimits::default()
        },
    );
    let c = consumer(&b, 8);
    let r = resource(&b, &c, 1, 4);
    let before = b.peaks();
    assert_eq!(
        b.reserve(&c, key(2), info(8)).unwrap_err(),
        ResourceBudgetError::DeviceBudgetExceeded
    );
    assert!(matches!(
        b.reserve(&c, key(2), info(0)),
        Err(ResourceBudgetError::LimitExceeded(_))
    ));
    assert_eq!(
        b.reserve(&c, key(1), info(3)).unwrap_err(),
        ResourceBudgetError::KeyConflict
    );
    let small = consumer(&b, 3);
    assert_eq!(
        b.reserve(&small, key(1), info(4)).unwrap_err(),
        ResourceBudgetError::ConsumerBudgetExceeded
    );
    let foreign = budget(8);
    let foreign_owner = consumer(&foreign, 8);
    assert_eq!(
        b.reserve(&foreign_owner, key(1), info(4)).unwrap_err(),
        ResourceBudgetError::WrongDomain
    );
    assert_eq!(b.peaks(), before);
    let frame = FramePins::new(&b).unwrap().submit().unwrap();
    let after_submit = b.peaks();
    assert_eq!(after_submit.submitted_frames, 1);
    assert!(matches!(
        FramePins::new(&b).unwrap().submit(),
        Err(ResourceBudgetError::LimitExceeded(_))
    ));
    assert_eq!(b.peaks(), after_submit);
    assert!(frame.complete());
    drop(r);
    assert_eq!(b.peaks(), after_submit);
}

#[test]
fn frame_only_owners_and_retiring_pins_keep_peak_after_real_refund() {
    let b = budget(64);
    let c = consumer(&b, 64);
    let r = resource(&b, &c, 1, 16);
    let mut first = FramePins::new(&b).unwrap();
    first.retain_resource(&r).unwrap();
    first.retain_resource(&r).unwrap();
    let first = first.submit().unwrap();
    let mut second = FramePins::new(&b).unwrap();
    second.retain_physical(&r.physical()).unwrap();
    let second = second.submit().unwrap();
    drop((r, c));
    let historical = DeviceBudgetPeaks {
        submitted_frames: 2,
        ..expected(16, 16, 16, 1)
    };
    assert_eq!(b.peaks(), historical);
    // Removing a frame record does not drop its moved owners under the mutex.
    let retiring = first.take_retired().unwrap();
    assert_eq!(b.submitted_frame_count(), 1);
    assert_eq!(b.peaks(), historical);
    assert!(second.complete());
    assert_eq!(b.stats().physical_bytes, 16);
    drop(retiring);
    assert_eq!(b.stats().physical_bytes, 0);
    assert_eq!(b.peaks(), historical);
}

#[test]
fn dropped_receipt_and_terminal_invalidation_preserve_history_and_live_business_charge() {
    let b = budget(64);
    let c = consumer(&b, 64);
    let frame_only = resource(&b, &c, 1, 8);
    let business = resource(&b, &c, 2, 12);
    let mut pins = FramePins::new(&b).unwrap();
    pins.retain_resource(&frame_only).unwrap();
    let receipt = pins.submit().unwrap();
    let retained_receipt = receipt.clone();
    drop((receipt, frame_only));
    let historical = DeviceBudgetPeaks {
        submitted_frames: 1,
        ..expected(20, 12, 20, 2)
    };
    assert_eq!(b.stats().physical_bytes, 20);
    assert_eq!(b.peaks(), historical);
    b.invalidate();
    assert!(!b.is_valid());
    assert_eq!(b.stats().physical_bytes, 12);
    assert_eq!(b.submitted_frame_count(), 0);
    assert!(!retained_receipt.complete());
    assert_eq!(
        b.reserve(&c, key(3), info(1)).unwrap_err(),
        ResourceBudgetError::DeviceLost
    );
    drop(business);
    assert_eq!(b.stats().physical_bytes, 0);
    assert_eq!(b.peaks(), historical);
}

#[test]
fn zero_byte_opaque_records_still_raise_resource_peak_without_claiming_driver_bytes() {
    let b = budget(0);
    let c = consumer(&b, 0);
    drop(resource(&b, &c, 1, 0));
    assert_eq!(b.stats().physical_resources, 0);
    assert_eq!(b.peaks(), expected(0, 0, 0, 1));
}

#[test]
fn arithmetic_overflow_does_not_raise_or_wrap_accepted_peaks() {
    let b = budget(u64::MAX);
    let c = consumer(&b, u64::MAX);
    let accepted = resource(&b, &c, 1, u64::MAX);
    let historical = expected(u64::MAX, u64::MAX, u64::MAX, 1);
    assert_eq!(b.peaks(), historical);
    assert_eq!(
        b.reserve(&c, key(2), info(1)).unwrap_err(),
        ResourceBudgetError::Overflow
    );
    assert_eq!(b.peaks(), historical);
    drop(accepted);
    assert_eq!(b.stats().physical_bytes, 0);
    assert_eq!(b.peaks(), historical);
}

#[test]
fn peaks_are_copy_only_reads_without_owner_retention_or_metadata_growth() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<DeviceBudgetPeaks>();
    assert!(!std::mem::needs_drop::<DeviceBudgetPeaks>());
    let b = budget(64);
    let c = consumer(&b, 64);
    let r = resource(&b, &c, 1, 16);
    let before = b.cpu_metadata().unwrap();
    let strong = (
        Arc::strong_count(&b.inner),
        Arc::strong_count(&c.owner),
        Arc::strong_count(&r.binding),
        Arc::strong_count(&r.binding.allocation),
    );
    for _ in 0..100 {
        assert_eq!(b.peaks(), expected(16, 16, 16, 1));
    }
    assert_eq!(b.cpu_metadata().unwrap(), before);
    assert_eq!(
        strong,
        (
            Arc::strong_count(&b.inner),
            Arc::strong_count(&c.owner),
            Arc::strong_count(&r.binding),
            Arc::strong_count(&r.binding.allocation),
        )
    );
    // Existing metadata uses arc_layout::<Ledger>(), so the fixed State peaks
    // automatically belong to the same real owner instead of a host-side charge.
    assert!(before.footprint.owned_heap_upper_bytes >= std::mem::size_of::<Ledger>() as u64);
}
