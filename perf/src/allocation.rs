//! Opt-in Rust global-allocation observations. Install `ObservedAllocator<System>`
//! at the application root. The backing allocator, pointer and layouts are unchanged.
//!
//! Accounting is allocation-free and linearized by a short bookkeeping spin lock;
//! the backing allocator is never called under that lock. Live means successful
//! requested Layout bytes, not allocator usable size, RSS, or physical heap bytes.
//! Realloc records the final logical size, not an internal old/new overlap.
use serde::Serialize;
#[cfg(feature = "allocation-diagnostics")]
mod diagnostics;
#[cfg(feature = "allocation-diagnostics")]
pub use diagnostics::*;
use std::{
    alloc::{GlobalAlloc, Layout},
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AllocationCounters {
    pub alloc_calls: u64,
    pub alloc_requested_bytes: u64,
    pub alloc_successes: u64,
    pub alloc_successful_requested_bytes: u64,
    pub alloc_failures: u64,
    pub zeroed_calls: u64,
    pub zeroed_requested_bytes: u64,
    pub zeroed_successes: u64,
    pub zeroed_successful_requested_bytes: u64,
    pub zeroed_failures: u64,
    pub realloc_calls: u64,
    pub realloc_old_requested_bytes: u64,
    pub realloc_new_requested_bytes: u64,
    pub realloc_successes: u64,
    pub realloc_successful_old_requested_bytes: u64,
    pub realloc_successful_new_requested_bytes: u64,
    pub realloc_failures: u64,
    pub dealloc_calls: u64,
    pub dealloc_requested_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AllocationSnapshot {
    pub capture_id: u64,
    pub scope: &'static str,
    pub boundary: &'static str,
    pub observer: &'static str,
    pub counters: AllocationCounters,
    pub requested_live_start_bytes: u64,
    pub requested_live_end_bytes: u64,
    pub requested_live_peak_bytes: u64,
    pub requested_live_peak_above_start_bytes: u64,
    /// False on any lifetime accounting underflow/overflow; never silently trusted.
    pub accounting_complete: bool,
    #[cfg(feature = "allocation-diagnostics")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<AllocationDiagnosticsSnapshot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocationWindowBusy;

/// A process-wide measurement window. Dropping closes only this exact epoch.
/// Report generation belongs after `finish`; a replaced handle cannot stop its successor.
pub struct AllocationWindow {
    id: u64,
}

struct State {
    next: u64,
    active: Option<AllocationSnapshot>,
    live: u64,
    complete: bool,
    #[cfg(feature = "allocation-diagnostics")]
    diagnostics: Option<diagnostics::Runtime>,
}
struct Shared {
    locked: AtomicBool,
    state: UnsafeCell<State>,
}
// SAFETY: all state access is serialized by `locked`; no callback runs under it.
unsafe impl Sync for Shared {}
static SHARED: Shared = Shared {
    locked: AtomicBool::new(false),
    state: UnsafeCell::new(State {
        next: 0,
        active: None,
        live: 0,
        complete: true,
        #[cfg(feature = "allocation-diagnostics")]
        diagnostics: None,
    }),
};
struct Unlock;
impl Drop for Unlock {
    fn drop(&mut self) {
        SHARED.locked.store(false, Ordering::Release);
    }
}
fn state<T>(operation: impl FnOnce(&mut State) -> T) -> T {
    while SHARED
        .locked
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        std::hint::spin_loop();
    }
    let _unlock = Unlock;
    // SAFETY: exclusive access established above, released by the guard.
    operation(unsafe { &mut *SHARED.state.get() })
}
impl AllocationWindow {
    pub fn start() -> Result<Self, AllocationWindowBusy> {
        state(|state| {
            if state.active.is_some() {
                Err(AllocationWindowBusy)
            } else {
                Ok(Self::begin(state))
            }
        })
    }
    pub fn start_replacing() -> Self {
        state(Self::begin)
    }
    fn begin(state: &mut State) -> Self {
        // Exhaustion is practically unreachable. Retire observation instead of
        // reusing an epoch and letting an ancient handle stop a new window.
        if state.next == u64::MAX {
            state.complete = false;
            state.active = None;
            return Self { id: 0 };
        }
        state.next += 1;
        #[cfg(feature = "allocation-diagnostics")]
        {
            state.diagnostics = None;
        }
        state.active = Some(AllocationSnapshot {
            capture_id: state.next,
            scope: "process_all_threads",
            boundary: "rust_global_alloc_requested_layout_bytes",
            observer: "bookkeeping_zero_alloc_existing_core_gui_diagnostics_included",
            counters: AllocationCounters::default(),
            requested_live_start_bytes: state.live,
            requested_live_end_bytes: state.live,
            requested_live_peak_bytes: state.live,
            requested_live_peak_above_start_bytes: 0,
            accounting_complete: state.complete,
            #[cfg(feature = "allocation-diagnostics")]
            diagnostics: None,
        });
        Self { id: state.next }
    }
    pub fn finish(self) -> Option<AllocationSnapshot> {
        self.close()
    }
    fn close(&self) -> Option<AllocationSnapshot> {
        state(|state| {
            if state
                .active
                .as_ref()
                .is_none_or(|active| active.capture_id != self.id)
            {
                return None;
            }
            let mut result = state.active.take()?;
            #[cfg(feature = "allocation-diagnostics")]
            {
                state.diagnostics = None;
                if let Some(diagnostics) = result.diagnostics.as_mut() {
                    if let Some(stack) = diagnostics.stack.as_mut() {
                        if stack.inflight != 0 {
                            stack.detail_complete = false;
                        }
                    }
                    if diagnostics
                        .stack
                        .as_ref()
                        .is_some_and(|stack| stack.inflight != 0)
                    {
                        diagnostics.complete = false;
                    }
                    diagnostics.complete &= state.complete;
                }
            }
            result.requested_live_end_bytes = state.live;
            result.accounting_complete = state.complete;
            result.requested_live_peak_above_start_bytes = result
                .requested_live_peak_bytes
                .saturating_sub(result.requested_live_start_bytes);
            Some(result)
        })
    }
}
impl Drop for AllocationWindow {
    fn drop(&mut self) {
        self.close();
    }
}

/// Forwards directly to the original allocator. No extra headers or pointer maps.
pub struct ObservedAllocator<A> {
    inner: A,
}
impl<A> ObservedAllocator<A> {
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}
#[derive(Clone, Copy)]
enum Event {
    Alloc {
        bytes: u64,
        zeroed: bool,
        success: bool,
    },
    Realloc {
        old: u64,
        new: u64,
        success: bool,
    },
    Free {
        bytes: u64,
    },
}
fn add(value: &mut u64, amount: u64, complete: &mut bool) {
    match value.checked_add(amount) {
        Some(sum) => *value = sum,
        None => {
            *value = u64::MAX;
            *complete = false;
        }
    }
}
fn record(event: Event) {
    #[cfg(feature = "allocation-diagnostics")]
    let mut pending = None;
    state(|state| {
        let (increase, decrease) = match event {
            Event::Alloc {
                bytes,
                success: true,
                ..
            } => (bytes, 0),
            Event::Realloc {
                old,
                new,
                success: true,
            } => (new.saturating_sub(old), old.saturating_sub(new)),
            Event::Free { bytes } => (0, bytes),
            _ => (0, 0),
        };
        add(&mut state.live, increase, &mut state.complete);
        if let Some(live) = state.live.checked_sub(decrease) {
            state.live = live;
        } else {
            state.live = 0;
            state.complete = false;
        }
        let Some(active) = &mut state.active else {
            return;
        };
        active.requested_live_peak_bytes = active.requested_live_peak_bytes.max(state.live);
        let c = &mut active.counters;
        let valid = &mut state.complete;
        count_event(c, event, valid);
        #[cfg(feature = "allocation-diagnostics")]
        {
            pending = diagnostics::record(state, event);
        }
    });
    #[cfg(feature = "allocation-diagnostics")]
    if let Some(pending) = pending {
        diagnostics::collect(pending);
    }
}
fn count_event(c: &mut AllocationCounters, event: Event, valid: &mut bool) {
    match event {
        Event::Alloc {
            bytes,
            zeroed,
            success,
        } => {
            if zeroed {
                add(&mut c.zeroed_calls, 1, valid);
                add(&mut c.zeroed_requested_bytes, bytes, valid);
                if success {
                    add(&mut c.zeroed_successes, 1, valid);
                    add(&mut c.zeroed_successful_requested_bytes, bytes, valid);
                } else {
                    add(&mut c.zeroed_failures, 1, valid);
                }
            } else {
                add(&mut c.alloc_calls, 1, valid);
                add(&mut c.alloc_requested_bytes, bytes, valid);
                if success {
                    add(&mut c.alloc_successes, 1, valid);
                    add(&mut c.alloc_successful_requested_bytes, bytes, valid);
                } else {
                    add(&mut c.alloc_failures, 1, valid);
                }
            }
        }
        Event::Realloc { old, new, success } => {
            add(&mut c.realloc_calls, 1, valid);
            add(&mut c.realloc_old_requested_bytes, old, valid);
            add(&mut c.realloc_new_requested_bytes, new, valid);
            if success {
                add(&mut c.realloc_successes, 1, valid);
                add(&mut c.realloc_successful_old_requested_bytes, old, valid);
                add(&mut c.realloc_successful_new_requested_bytes, new, valid);
            } else {
                add(&mut c.realloc_failures, 1, valid);
            }
        }
        Event::Free { bytes } => {
            add(&mut c.dealloc_calls, 1, valid);
            add(&mut c.dealloc_requested_bytes, bytes, valid);
        }
    }
}
// SAFETY: every pointer/layout is forwarded unchanged to A. Bookkeeping never
// allocates or unwinds. Optional user collectors run outside the lock behind an
// abort-on-unwind guard; no collector panic can unwind through GlobalAlloc.
// Realloc failure leaves requested-live unchanged.
unsafe impl<A: GlobalAlloc> GlobalAlloc for ObservedAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { self.inner.alloc(layout) };
        record(Event::Alloc {
            bytes: layout.size() as u64,
            zeroed: false,
            success: !pointer.is_null(),
        });
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { self.inner.alloc_zeroed(layout) };
        record(Event::Alloc {
            bytes: layout.size() as u64,
            zeroed: true,
            success: !pointer.is_null(),
        });
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let result = unsafe { self.inner.realloc(pointer, layout, new_size) };
        record(Event::Realloc {
            old: layout.size() as u64,
            new: new_size as u64,
            success: !result.is_null(),
        });
        result
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        record(Event::Free {
            bytes: layout.size() as u64,
        });
        unsafe { self.inner.dealloc(pointer, layout) };
    }
}
