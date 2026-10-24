//! Bounded, allocation-free execution-phase attribution and sampled stack tickets.
//! A phase describes where an allocator call executes, never who owns its pointer.
use super::{AllocationCounters, AllocationWindow, AllocationWindowBusy, Event, State};
use serde::Serialize;
use std::{
    cell::UnsafeCell,
    marker::PhantomData,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

pub const ALLOCATION_PHASE_CAPACITY: usize = 16;
pub const ALLOCATION_STAGE_DEPTH: usize = 32;

#[derive(Clone, Copy)]
pub struct DiagnosticsConfig {
    pub phases: bool,
    pub observer_phase: u16,
    /// Window/sample correlation only; this is not inferred worker command ownership.
    pub correlation: u64,
    pub stack: Option<StackSamplingConfig>,
}
#[derive(Clone, Copy)]
pub struct StackSamplingConfig {
    /// Small eligible requests use seeded hash-Bernoulli probability 1/denominator.
    pub probability_denominator: u32,
    /// Requests at or above this size are sampled with p=1.
    pub large_threshold_bytes: u64,
    pub seed: u64,
    pub max_selected: u32,
    /// Runs outside the bookkeeping lock. Must not await or retain the ticket;
    /// a panic aborts behind a zero-allocation barrier before GlobalAlloc unwinds.
    pub collector: fn(StackSampleTicket) -> StackSampleOutcome,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct StackSampleTicket {
    pub capture_id: u64,
    pub ordinal: u64,
    pub eligible_index: u64,
    pub correlation: u64,
    pub phase: u16,
    pub ancestor_mask: u32,
    /// 1=alloc, 2=alloc_zeroed, 3=realloc. Free is not stack-sample eligible.
    pub event_kind: u8,
    pub requested_bytes: u64,
    pub old_requested_bytes: u64,
    pub success: bool,
    /// 1=small-request Bernoulli; 2=large-request census.
    pub stratum: u8,
    /// Actual inclusion probability is 1/denominator, before bounded-cap loss.
    pub probability_denominator: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct StackSampleOutcome {
    pub retained: bool,
    pub truncated: bool,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct PhaseAllocationSnapshot {
    pub phase: u16,
    pub exclusive: AllocationCounters,
    pub inclusive: AllocationCounters,
    /// Actual guard entries during this window (not event counts).
    pub entries: u64,
    /// Active ancestors already entered before this window's first TLS observation.
    pub clipped_entries: u64,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct StackSamplingSnapshot {
    pub eligible_seen: u64,
    pub probability_denominator: u32,
    pub seed: u64,
    pub max_selected: u32,
    pub large_threshold_bytes: u64,
    pub small_eligible_seen: u64,
    pub large_eligible_seen: u64,
    pub small_selected: u64,
    pub large_selected: u64,
    pub small_cap_dropped: u64,
    pub large_cap_dropped: u64,
    pub selected: u64,
    pub cap_dropped: u64,
    pub retained: u64,
    pub collector_dropped: u64,
    pub truncated: u64,
    pub reentrant_events: u64,
    pub inflight: u64,
    pub detail_complete: bool,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct AllocationDiagnosticsSnapshot {
    pub scope: &'static str,
    pub phases: [PhaseAllocationSnapshot; ALLOCATION_PHASE_CAPACITY],
    pub unclassified_execution_events: u64,
    pub invalid_phase_entries: u64,
    pub stack_overflow_entries: u64,
    pub stack_order_errors: u64,
    pub tls_unavailable_events: u64,
    pub complete: bool,
    pub stack: Option<StackSamplingSnapshot>,
}
pub(super) struct Runtime {
    config: DiagnosticsConfig,
}

#[derive(Clone, Copy)]
struct Frame {
    phase: u16,
    token: u64,
    entered_epoch: u64,
}
const EMPTY_FRAME: Frame = Frame {
    phase: 0,
    token: 0,
    entered_epoch: 0,
};
struct ThreadStages {
    frames: [Frame; ALLOCATION_STAGE_DEPTH],
    depth: usize,
    overflow: u64,
    next_token: u64,
    observed_epoch: u64,
    callback: bool,
}
thread_local! {
    static STAGES: UnsafeCell<ThreadStages> = const { UnsafeCell::new(ThreadStages {
        frames: [EMPTY_FRAME; ALLOCATION_STAGE_DEPTH], depth: 0, overflow: 0,
        next_token: 0, observed_epoch: 0, callback: false,
    }) };
}
// `with_stages` never allocates/calls the platform collector while its exclusive
// TLS reference is borrowed. Collector invocation happens only after record returns.
fn with_stages<T>(operation: impl FnOnce(&mut ThreadStages) -> T) -> Result<T, ()> {
    STAGES
        .try_with(|stages| operation(unsafe { &mut *stages.get() }))
        .map_err(|_| ())
}

/// Execution-only lexical scope. It cannot move to another thread or cross await.
///
/// ```compile_fail
/// use cell_perf::allocation::StageGuard;
/// let guard = StageGuard::enter(1);
/// std::thread::spawn(move || drop(guard));
/// ```
pub struct StageGuard {
    token: u64,
    overflow: bool,
    _thread: PhantomData<Rc<()>>,
}
impl StageGuard {
    pub fn enter(phase: u16) -> Self {
        with_stages(|stages| {
            stages.next_token = stages.next_token.wrapping_add(1);
            let token = stages.next_token;
            let overflow = stages.depth == ALLOCATION_STAGE_DEPTH;
            if overflow {
                stages.overflow = stages.overflow.saturating_add(1);
            } else {
                stages.frames[stages.depth] = Frame {
                    phase,
                    token,
                    entered_epoch: 0,
                };
                stages.depth += 1;
            }
            super::state(|state| {
                let Some(active) = state.active.as_mut() else {
                    return;
                };
                let Some(runtime) = state.diagnostics.as_ref() else {
                    return;
                };
                let Some(snapshot) = active.diagnostics.as_mut() else {
                    return;
                };
                if !overflow {
                    stages.frames[stages.depth - 1].entered_epoch = active.capture_id;
                }
                sync_epoch(stages, active.capture_id, snapshot);
                if overflow {
                    snapshot.stack_overflow_entries =
                        snapshot.stack_overflow_entries.saturating_add(1);
                    snapshot.complete = false;
                } else {
                    let index = normalize(phase, snapshot);
                    snapshot.phases[index].entries =
                        snapshot.phases[index].entries.saturating_add(1);
                }
                if runtime.config.observer_phase as usize >= ALLOCATION_PHASE_CAPACITY {
                    snapshot.complete = false;
                }
            });
            Self {
                token,
                overflow,
                _thread: PhantomData,
            }
        })
        .unwrap_or(Self {
            token: 0,
            overflow: false,
            _thread: PhantomData,
        })
    }
}
impl Drop for StageGuard {
    fn drop(&mut self) {
        if self.token == 0 {
            return;
        }
        let _ = with_stages(|stages| {
            let mut bad_order = false;
            if self.overflow {
                stages.overflow = stages.overflow.saturating_sub(1);
            } else if let Some(index) = stages.frames[..stages.depth]
                .iter()
                .position(|frame| frame.token == self.token)
            {
                bad_order = index + 1 != stages.depth;
                for slot in index..stages.depth - 1 {
                    stages.frames[slot] = stages.frames[slot + 1];
                }
                stages.depth -= 1;
                stages.frames[stages.depth] = EMPTY_FRAME;
            } else {
                bad_order = true;
            }
            if bad_order {
                super::state(|state| {
                    if let Some(snapshot) = state
                        .active
                        .as_mut()
                        .and_then(|active| active.diagnostics.as_mut())
                    {
                        snapshot.stack_order_errors = snapshot.stack_order_errors.saturating_add(1);
                        snapshot.complete = false;
                    }
                });
            }
        });
    }
}

impl AllocationWindow {
    pub fn start_with_diagnostics(config: DiagnosticsConfig) -> Result<Self, AllocationWindowBusy> {
        super::state(|state| {
            if state.active.is_some() {
                return Err(AllocationWindowBusy);
            }
            let window = Self::begin(state);
            let Some(active) = state.active.as_mut() else {
                return Ok(window);
            };
            let stack = config.stack.map(|stack| StackSamplingSnapshot {
                eligible_seen: 0,
                probability_denominator: stack.probability_denominator,
                seed: stack.seed,
                max_selected: stack.max_selected,
                large_threshold_bytes: stack.large_threshold_bytes,
                small_eligible_seen: 0,
                large_eligible_seen: 0,
                small_selected: 0,
                large_selected: 0,
                small_cap_dropped: 0,
                large_cap_dropped: 0,
                selected: 0,
                cap_dropped: 0,
                retained: 0,
                collector_dropped: 0,
                truncated: 0,
                reentrant_events: 0,
                inflight: 0,
                detail_complete: true,
            });
            let mut snapshot = AllocationDiagnosticsSnapshot {
                scope: "execution_phase_leaf_exclusive_unique_ancestor_inclusive_no_pointer_ownership",
                phases: std::array::from_fn(|phase| PhaseAllocationSnapshot {
                    phase: phase as u16,
                    exclusive: AllocationCounters::default(),
                    inclusive: AllocationCounters::default(),
                    entries: 0,
                    clipped_entries: 0,
                }),
                unclassified_execution_events: 0,
                invalid_phase_entries: 0,
                stack_overflow_entries: 0,
                stack_order_errors: 0,
                tls_unavailable_events: 0,
                complete: config.phases
                    && config.observer_phase > 0
                    && (config.observer_phase as usize) < ALLOCATION_PHASE_CAPACITY
                    && config.stack.is_none_or(|stack| {
                        stack.probability_denominator > 0 && stack.large_threshold_bytes > 0
                    }),
                stack,
            };
            if with_stages(|stages| sync_epoch(stages, active.capture_id, &mut snapshot)).is_err() {
                snapshot.complete = false;
                snapshot.tls_unavailable_events += 1;
            }
            active.diagnostics = Some(snapshot);
            state.diagnostics = Some(Runtime { config });
            Ok(window)
        })
    }
}
fn normalize(phase: u16, snapshot: &mut AllocationDiagnosticsSnapshot) -> usize {
    if (phase as usize) < ALLOCATION_PHASE_CAPACITY {
        phase as usize
    } else {
        snapshot.invalid_phase_entries = snapshot.invalid_phase_entries.saturating_add(1);
        snapshot.complete = false;
        0
    }
}
fn sync_epoch(stages: &mut ThreadStages, epoch: u64, snapshot: &mut AllocationDiagnosticsSnapshot) {
    if stages.observed_epoch == epoch {
        return;
    }
    stages.observed_epoch = epoch;
    for frame in &stages.frames[..stages.depth] {
        if frame.entered_epoch != epoch {
            let index = normalize(frame.phase, snapshot);
            snapshot.phases[index].clipped_entries =
                snapshot.phases[index].clipped_entries.saturating_add(1);
        }
    }
    if stages.overflow != 0 {
        snapshot.stack_overflow_entries = snapshot
            .stack_overflow_entries
            .saturating_add(stages.overflow);
        snapshot.complete = false;
    }
}
fn context(stages: &ThreadStages, observer: u16) -> (u16, u32) {
    if stages.callback
        || stages.frames[..stages.depth]
            .iter()
            .any(|frame| frame.phase == observer)
    {
        let phase = if (observer as usize) < ALLOCATION_PHASE_CAPACITY {
            observer
        } else {
            0
        };
        return (phase, 1 << phase);
    }
    if stages.overflow != 0 {
        return (0, 1);
    }
    let mut mask = 0;
    for frame in &stages.frames[..stages.depth] {
        let phase = if (frame.phase as usize) < ALLOCATION_PHASE_CAPACITY {
            frame.phase
        } else {
            0
        };
        mask |= 1 << phase;
    }
    let phase = stages.frames[..stages.depth].last().map_or(0, |frame| {
        if (frame.phase as usize) < ALLOCATION_PHASE_CAPACITY {
            frame.phase
        } else {
            0
        }
    });
    (phase, mask | (1 << phase))
}

pub(super) struct Pending {
    ticket: StackSampleTicket,
    collector: fn(StackSampleTicket) -> StackSampleOutcome,
}
static INFLIGHT: AtomicU64 = AtomicU64::new(0);
pub fn stack_callbacks_inflight() -> u64 {
    INFLIGHT.load(Ordering::Acquire)
}

pub(super) fn record(state: &mut State, event: Event) -> Option<Pending> {
    let runtime = state.diagnostics.as_ref()?;
    let config = runtime.config;
    let active = state.active.as_mut()?;
    let snapshot = active.diagnostics.as_mut()?;
    with_stages(|stages| {
        sync_epoch(stages, active.capture_id, snapshot);
        let (phase, mask) = context(stages, config.observer_phase);
        if phase == 0 {
            snapshot.unclassified_execution_events =
                snapshot.unclassified_execution_events.saturating_add(1);
        }
        let mut complete = snapshot.complete;
        super::count_event(
            &mut snapshot.phases[phase as usize].exclusive,
            event,
            &mut complete,
        );
        for index in 0..ALLOCATION_PHASE_CAPACITY {
            if mask & (1 << index) != 0 {
                super::count_event(&mut snapshot.phases[index].inclusive, event, &mut complete);
            }
        }
        snapshot.complete = complete;
        let stack = snapshot.stack.as_mut()?;
        if stages.callback {
            stack.reentrant_events = stack.reentrant_events.saturating_add(1);
            return None;
        }
        let (event_kind, requested_bytes, old_requested_bytes, success) = match event {
            Event::Alloc {
                bytes,
                zeroed,
                success,
            } => (if zeroed { 2 } else { 1 }, bytes, 0, success),
            Event::Realloc { old, new, success } => (3, new, old, success),
            Event::Free { .. } => return None,
        };
        // Failures remain in exact ledgers but not successful-request sampling.
        if !success {
            return None;
        }
        stack.eligible_seen = stack.eligible_seen.saturating_add(1);
        let sampling = config.stack?;
        let large =
            sampling.large_threshold_bytes > 0 && requested_bytes >= sampling.large_threshold_bytes;
        if large {
            stack.large_eligible_seen = stack.large_eligible_seen.saturating_add(1);
        } else {
            stack.small_eligible_seen = stack.small_eligible_seen.saturating_add(1);
        }
        let denominator = if large {
            1
        } else {
            sampling.probability_denominator
        };
        if denominator == 0
            || (!large
                && mixed(sampling.seed.wrapping_add(stack.small_eligible_seen))
                    % denominator as u64
                    != 0)
        {
            return None;
        }
        if stack.selected >= sampling.max_selected as u64 {
            stack.cap_dropped = stack.cap_dropped.saturating_add(1);
            if large {
                stack.large_cap_dropped = stack.large_cap_dropped.saturating_add(1);
            } else {
                stack.small_cap_dropped = stack.small_cap_dropped.saturating_add(1);
            }
            stack.detail_complete = false;
            return None;
        }
        stack.selected += 1;
        if large {
            stack.large_selected += 1;
        } else {
            stack.small_selected += 1;
        }
        stack.inflight += 1;
        INFLIGHT.fetch_add(1, Ordering::AcqRel);
        Some(Pending {
            collector: sampling.collector,
            ticket: StackSampleTicket {
                capture_id: active.capture_id,
                ordinal: stack.selected,
                eligible_index: stack.eligible_seen,
                correlation: config.correlation,
                phase,
                ancestor_mask: mask,
                event_kind,
                requested_bytes,
                old_requested_bytes,
                success,
                stratum: if large { 2 } else { 1 },
                probability_denominator: denominator,
            },
        })
    })
    .unwrap_or_else(|_| {
        snapshot.tls_unavailable_events = snapshot.tls_unavailable_events.saturating_add(1);
        snapshot.unclassified_execution_events =
            snapshot.unclassified_execution_events.saturating_add(1);
        snapshot.complete = false;
        // Keep the exclusive ledger closed even when TLS is unavailable.
        let mut valid = false;
        super::count_event(&mut snapshot.phases[0].exclusive, event, &mut valid);
        super::count_event(&mut snapshot.phases[0].inclusive, event, &mut valid);
        None
    })
}
fn mixed(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}
struct CollectorGuard;
impl Drop for CollectorGuard {
    fn drop(&mut self) {
        let _ = with_stages(|stages| stages.callback = false);
        INFLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}
// Public safe collectors may panic. Abort during callback unwinding, before it
// can cross GlobalAlloc; forgetting this zero-sized guard is allocation-free.
struct AbortCollectorUnwind;
impl Drop for AbortCollectorUnwind {
    fn drop(&mut self) {
        std::process::abort();
    }
}
pub(super) fn collect(pending: Pending) {
    let Ok(()) = with_stages(|stages| stages.callback = true) else {
        INFLIGHT.fetch_sub(1, Ordering::AcqRel);
        complete(
            pending.ticket,
            StackSampleOutcome {
                retained: false,
                truncated: false,
            },
        );
        return;
    };
    let _guard = CollectorGuard;
    let abort_on_unwind = AbortCollectorUnwind;
    let result = (pending.collector)(pending.ticket);
    std::mem::forget(abort_on_unwind);
    complete(pending.ticket, result);
}
fn complete(ticket: StackSampleTicket, result: StackSampleOutcome) {
    super::state(|state| {
        let Some(active) = state
            .active
            .as_mut()
            .filter(|active| active.capture_id == ticket.capture_id)
        else {
            return;
        };
        let Some(snapshot) = active.diagnostics.as_mut() else {
            return;
        };
        let Some(stack) = snapshot.stack.as_mut() else {
            return;
        };
        stack.inflight = stack.inflight.saturating_sub(1);
        if result.retained {
            stack.retained = stack.retained.saturating_add(1);
        } else {
            stack.collector_dropped = stack.collector_dropped.saturating_add(1);
            stack.detail_complete = false;
        }
        if result.truncated {
            stack.truncated = stack.truncated.saturating_add(1);
            stack.detail_complete = false;
        }
    });
}
