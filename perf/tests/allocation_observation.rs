#![cfg(feature = "allocation-observation")]

use cell_perf::allocation::{AllocationCounters, AllocationWindow, ObservedAllocator};
use std::alloc::{GlobalAlloc, Layout, System};

#[global_allocator]
static ALLOCATOR: ObservedAllocator<System> = ObservedAllocator::new(System);

struct FailRealloc;
// SAFETY: allocations use System unchanged; failed realloc leaves the old block valid.
unsafe impl GlobalAlloc for FailRealloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, _: *mut u8, _: Layout, _: usize) -> *mut u8 {
        std::ptr::null_mut()
    }
}

// One test owns the process window, so the test runner cannot overlap windows.
#[test]
fn forwards_storage_and_tracks_process_lifetime_without_observer_allocations() {
    // Empty begin/end proves bookkeeping itself does not recurse through GlobalAlloc.
    let empty = AllocationWindow::start().unwrap().finish().unwrap();
    assert_eq!(empty.counters, AllocationCounters::default());
    assert!(empty.accounting_complete);
    assert_eq!(
        empty.requested_live_start_bytes,
        empty.requested_live_end_bytes
    );

    let layout = Layout::from_size_align(128, 256).unwrap();
    let window = AllocationWindow::start().unwrap();
    // SAFETY: valid nonzero layouts; every successful pointer is freed with its latest layout.
    unsafe {
        let pointer = ALLOCATOR.alloc_zeroed(layout);
        assert!(!pointer.is_null());
        assert_eq!(pointer as usize % 256, 0);
        assert!(
            std::slice::from_raw_parts(pointer, 128)
                .iter()
                .all(|v| *v == 0)
        );
        pointer.write_bytes(0x5a, 128);
        let grown = ALLOCATOR.realloc(pointer, layout, 512);
        assert!(!grown.is_null());
        assert_eq!(grown as usize % 256, 0);
        assert!(
            std::slice::from_raw_parts(grown, 128)
                .iter()
                .all(|v| *v == 0x5a)
        );
        let shrunk = ALLOCATOR.realloc(grown, Layout::from_size_align(512, 256).unwrap(), 64);
        assert!(!shrunk.is_null());
        assert_eq!(shrunk as usize % 256, 0);
        assert!(
            std::slice::from_raw_parts(shrunk, 64)
                .iter()
                .all(|v| *v == 0x5a)
        );
        ALLOCATOR.dealloc(shrunk, Layout::from_size_align(64, 256).unwrap());
    }
    let snapshot = window.finish().unwrap();
    assert_eq!(snapshot.counters.zeroed_calls, 1);
    assert_eq!(snapshot.counters.zeroed_successful_requested_bytes, 128);
    assert_eq!(snapshot.counters.realloc_successes, 2);
    assert_eq!(snapshot.counters.realloc_old_requested_bytes, 640);
    assert_eq!(snapshot.counters.realloc_new_requested_bytes, 576);
    assert_eq!(snapshot.counters.dealloc_requested_bytes, 64);
    assert_eq!(
        snapshot.requested_live_start_bytes,
        snapshot.requested_live_end_bytes
    );
    assert_eq!(snapshot.requested_live_peak_above_start_bytes, 512);

    let failing = ObservedAllocator::new(FailRealloc);
    let layout = Layout::from_size_align(80, 16).unwrap();
    let pointer = unsafe { failing.alloc(layout) };
    assert!(!pointer.is_null());
    unsafe { pointer.write_bytes(0x27, 80) };
    let window = AllocationWindow::start().unwrap();
    let result = unsafe { failing.realloc(pointer, layout, 160) };
    let failed = window.finish().unwrap();
    assert!(result.is_null());
    assert_eq!(failed.counters.realloc_failures, 1);
    assert_eq!(failed.counters.realloc_successes, 0);
    assert_eq!(
        failed.requested_live_start_bytes,
        failed.requested_live_end_bytes
    );
    assert!(
        unsafe { std::slice::from_raw_parts(pointer, 80) }
            .iter()
            .all(|v| *v == 0x27)
    );
    // A pre-window object released inside the window must reduce a real baseline,
    // rather than underflow a counter incorrectly initialized to zero at begin.
    let window = AllocationWindow::start().unwrap();
    unsafe { failing.dealloc(pointer, layout) };
    let released = window.finish().unwrap();
    assert_eq!(
        released.requested_live_start_bytes - released.requested_live_end_bytes,
        80
    );
    assert!(released.accounting_complete);

    let previous = AllocationWindow::start().unwrap();
    assert!(AllocationWindow::start().is_err());
    let replacement = AllocationWindow::start_replacing();
    assert!(previous.finish().is_none());
    assert!(AllocationWindow::start().is_err());
    assert!(replacement.finish().is_some());
    drop(AllocationWindow::start().unwrap());
    assert!(AllocationWindow::start().unwrap().finish().is_some());

    // The object is allocated on the main thread, then freed on an existing worker.
    // Barriers keep thread creation/teardown outside the measured window.
    let layout = Layout::from_size_align(96, 32).unwrap();
    let pointer = unsafe { ALLOCATOR.alloc(layout) } as usize;
    assert_ne!(pointer, 0);
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            barrier.wait();
            barrier.wait();
            unsafe { ALLOCATOR.dealloc(pointer as *mut u8, layout) };
            barrier.wait();
            barrier.wait();
        });
        barrier.wait();
        let window = AllocationWindow::start().unwrap();
        barrier.wait();
        barrier.wait();
        let observed = window.finish().unwrap();
        barrier.wait();
        assert!(observed.counters.dealloc_requested_bytes >= 96);
        assert!(observed.accounting_complete);
        assert!(observed.requested_live_end_bytes <= observed.requested_live_start_bytes - 96);
    });
}
