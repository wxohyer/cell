//! Test-thread, scope-owned allocation oracle. Tracker HashMap allocation runs
//! with observation disabled; production libraries never install this allocator.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    collections::HashMap,
};
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sample {
    pub allocated: u64,
    pub live: u64,
    pub peak: u64,
}
#[derive(Default)]
struct Tracker {
    sample: Sample,
    owned: HashMap<usize, usize>,
}
thread_local! {static ACTIVE:Cell<bool>=const{Cell::new(false)};static TRACKER:RefCell<Tracker>=RefCell::new(Tracker::default());}
struct Meter;
fn tracked(run: impl FnOnce(&mut Tracker)) {
    if !ACTIVE.try_with(|a| a.replace(false)).unwrap_or(false) {
        return;
    }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = ACTIVE.try_with(|a| a.set(true));
        }
    }
    let guard = Restore;
    let _ = TRACKER.try_with(|state| run(&mut state.borrow_mut()));
    drop(guard);
}
fn allocated(pointer: *mut u8, bytes: usize) {
    if pointer.is_null() {
        return;
    }
    tracked(|t| {
        if let Some(old) = t.owned.insert(pointer as usize, bytes) {
            t.sample.live -= old as u64;
        }
        t.sample.allocated += bytes as u64;
        t.sample.live += bytes as u64;
        t.sample.peak = t.sample.peak.max(t.sample.live);
    });
}
fn released(pointer: *mut u8) {
    tracked(|t| {
        if let Some(bytes) = t.owned.remove(&(pointer as usize)) {
            t.sample.live -= bytes as u64;
        }
    });
}
fn reallocated(old: *mut u8, new: *mut u8, bytes: usize) {
    // A failed realloc retains the original pointer, allocation and ownership.
    if new.is_null() {
        return;
    }
    released(old);
    allocated(new, bytes);
}
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        allocated(p, l.size());
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        allocated(p, l.size());
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        released(p);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let next = unsafe { System.realloc(p, l, n) };
        reallocated(p, next, n);
        next
    }
}
#[global_allocator]
static ALLOCATOR: Meter = Meter;
pub(crate) fn measure<T>(run: impl FnOnce() -> T) -> (T, Sample) {
    // Nested capture refuses before touching the outer scope's ownership map.
    assert!(!ACTIVE.with(Cell::get), "no nested allocation capture");
    TRACKER.with(|t| {
        let mut t = t.borrow_mut();
        t.owned.clear();
        t.sample = Sample::default();
    });
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE.with(|a| a.set(false));
        }
    }
    ACTIVE.with(|a| a.set(true));
    let guard = Guard;
    let result = run();
    drop(guard);
    let sample = TRACKER.with(|t| t.borrow().sample);
    (result, sample)
}
#[test]
fn freeing_an_old_large_block_cannot_offset_this_scope_allocations() {
    let old = Vec::<u8>::with_capacity(1 << 20);
    let ((one, two), s) = measure(|| {
        let one = Vec::<u8>::with_capacity(4096);
        drop(old);
        let two = Vec::<u8>::with_capacity(8192);
        (one, two)
    });
    assert_eq!(s.allocated, (one.capacity() + two.capacity()) as u64);
    assert_eq!(s.live, s.allocated);
    assert_eq!(s.peak, s.live);
}
#[test]
fn realloc_success_tracks_both_old_and_new_scope_ownership() {
    let mut old = Vec::<u8>::with_capacity(8);
    old.push(1);
    let (old, s) = measure(|| {
        old.reserve_exact(8192);
        old
    });
    assert_eq!(s.allocated, old.capacity() as u64);
    assert_eq!(s.live, s.allocated);
    let (fresh, s) = measure(|| {
        let mut v = Vec::<u8>::with_capacity(8);
        v.push(1);
        v.reserve_exact(8192);
        v
    });
    assert_eq!(s.allocated, 8 + fresh.capacity() as u64);
    assert_eq!(s.live, fresh.capacity() as u64);
    assert_eq!(s.peak, s.live);
}
#[test]
fn null_realloc_result_keeps_the_existing_pointer_record() {
    // Feed the allocator's raw failure event without inducing an OS OOM.
    let (value, s) = measure(|| {
        let mut value = Vec::<u8>::with_capacity(4096);
        reallocated(value.as_mut_ptr(), std::ptr::null_mut(), 8192);
        value
    });
    assert_eq!(s.allocated, value.capacity() as u64);
    assert_eq!(s.live, s.allocated);
    assert_eq!(s.peak, s.live);
}
#[test]
fn nested_capture_and_panic_restore_the_outer_epoch_and_active_flag() {
    let (value, s) = measure(|| {
        assert!(std::panic::catch_unwind(|| measure(|| ())).is_err());
        assert!(ACTIVE.with(Cell::get));
        Vec::<u8>::with_capacity(4096)
    });
    assert!(s.live >= value.capacity() as u64);
    assert!(!ACTIVE.with(Cell::get));
    assert!(std::panic::catch_unwind(|| measure(|| panic!("capture unwind probe"))).is_err());
    assert!(!ACTIVE.with(Cell::get));
    let (value, s) = measure(|| Vec::<u8>::with_capacity(32));
    assert_eq!(s.live, value.capacity() as u64);
}
