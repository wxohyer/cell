//! Controller-independent cancellation, cumulative budgets and value/message limits.
use crate::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
/// Shared author/runtime duration validation; finite values can still overflow Duration.
pub fn checked_duration(seconds: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(seconds)
        .map_err(|_| "duration must be non-negative, finite and representable".to_owned())
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScreenMessage {
    pub text: String,
    pub color: [f32; 4],
    pub duration: Duration,
    pub key: Option<String>,
}

#[cfg(test)]
std::thread_local! { static BUDGET_ARCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
pub(crate) fn reset_budget_allocations() {
    BUDGET_ARCS.with(|count| count.set(0));
}
#[cfg(test)]
pub(crate) fn budget_allocations() -> usize {
    BUDGET_ARCS.with(std::cell::Cell::get)
}
#[cfg(test)]
fn record_budget_allocations() {
    BUDGET_ARCS.with(|count| count.set(count.get() + 3));
}

/// Cumulative logical reservation with capacity/allocator slack, not exact RSS.
pub(crate) fn private_rows_bytes<T>(count: usize, text: usize) -> Result<usize, String> {
    std::mem::size_of::<T>()
        .checked_add(64)
        .and_then(|width| width.checked_mul(count))
        .and_then(|bytes| bytes.checked_mul(4))
        .and_then(|bytes| text.checked_mul(4).and_then(|text| bytes.checked_add(text)))
        .ok_or_else(|| "execution retained data budget exhausted".into())
}

pub(crate) const MAX_RUN_STEPS: usize = 100_000;
pub(crate) const MAX_RETAINED_BYTES: usize = 16 * 1024 * 1024;
/// Cumulative Bytes work across invocation ingress, library and return boundaries.
/// Distinct from the 16 MiB per-collection ceiling and retained control budget.
pub const MAX_BYTES_PROCESSING: usize = 128 * 1024 * 1024;
/// Logical initialization inventory, distinct from instructions and retained bytes.
/// 1024 maximum 500k-unit scalar calls; tighter instruction limits also tighten it.
pub const MAX_SYNC_INITIALIZATION_WORK: usize = 512_000_000;
const MAX_SYNC_INITIALIZATION_PER_CALL: usize = 500_000;
pub(crate) const MAX_VALUE_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_RECORDS: usize = 4096;

/// Clones and nested graphs share cancellation and resource accounting.
#[derive(Debug)]
struct ByteBudget {
    retained: AtomicUsize,
    logical: AtomicUsize,
    initialization: AtomicUsize,
}

#[derive(Clone, Debug)]
pub struct RunBudget {
    steps: Arc<AtomicUsize>,
    bytes: Arc<ByteBudget>,
    cancelled: Arc<AtomicBool>,
    pub(crate) depth: usize,
}
impl Default for RunBudget {
    fn default() -> Self {
        #[cfg(test)]
        record_budget_allocations();
        Self {
            steps: Arc::new(AtomicUsize::new(MAX_RUN_STEPS)),
            bytes: Arc::new(ByteBudget {
                retained: AtomicUsize::new(MAX_RETAINED_BYTES),
                logical: AtomicUsize::new(MAX_BYTES_PROCESSING),
                initialization: AtomicUsize::new(MAX_SYNC_INITIALIZATION_WORK),
            }),
            cancelled: Arc::new(AtomicBool::new(false)),
            depth: 0,
        }
    }
}
impl RunBudget {
    pub(crate) fn control_allocation_bytes() -> usize {
        2 * (std::mem::size_of::<AtomicUsize>() + 64) + std::mem::size_of::<ByteBudget>() + 64
    }

    pub fn with_limits(limits: crate::ExecutionLimits) -> Self {
        #[cfg(test)]
        record_budget_allocations();
        Self {
            steps: Arc::new(AtomicUsize::new(
                limits.steps.min(usize::MAX as u64) as usize
            )),
            bytes: Arc::new(ByteBudget {
                retained: AtomicUsize::new(limits.retained_bytes),
                logical: AtomicUsize::new(MAX_BYTES_PROCESSING),
                initialization: AtomicUsize::new(
                    (limits.steps.min(usize::MAX as u64) as usize)
                        .saturating_mul(MAX_SYNC_INITIALIZATION_PER_CALL)
                        .min(MAX_SYNC_INITIALIZATION_WORK),
                ),
            }),
            cancelled: Arc::new(AtomicBool::new(false)),
            depth: 0,
        }
    }
    pub fn remaining_steps(&self) -> usize {
        self.steps.load(Ordering::Relaxed)
    }
    pub fn remaining_bytes(&self) -> usize {
        self.bytes.retained.load(Ordering::Relaxed)
    }

    pub fn remaining_bytes_processing(&self) -> usize {
        self.bytes.logical.load(Ordering::Relaxed)
    }
    pub(crate) fn process_value(&self, value: &Value) -> Result<(), String> {
        let logical = check_bytes_lengths(value)?;
        self.bytes
            .logical
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(logical)
            })
            .map(|_| ())
            .map_err(|_| "execution Bytes processing budget exhausted".into())
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn remaining_sync_initialization(&self) -> usize {
        self.bytes.initialization.load(Ordering::Relaxed)
    }
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
    pub(crate) fn spend_sync_initialization(&self, units: usize) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("execution cancelled".into());
        }
        self.bytes
            .initialization
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(units)
            })
            .map(|_| ())
            .map_err(|_| "execution synchronous initialization inventory exhausted".into())
    }
    pub(crate) fn spend_steps(&self, units: usize) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("execution cancelled".into());
        }
        self.steps
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(units)
            })
            .map(|_| ())
            .map_err(|_| "execution step budget exhausted".into())
    }
    pub(crate) fn step(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("execution cancelled".into());
        }
        self.steps
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .map(|_| ())
            .map_err(|_| "execution step budget exhausted".into())
    }
    pub(crate) fn retain(&self, bytes: usize) -> Result<(), String> {
        self.bytes
            .retained
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(bytes)
            })
            .map(|_| ())
            .map_err(|_| "execution retained data budget exhausted".into())
    }
}
pub(crate) fn value_bytes(value: &Value) -> usize {
    match value {
        Value::Str(s) | Value::Text(s) | Value::Name(s) | Value::Object(s) => s.len(),
        Value::Array(value) => value.cost().bytes,
        Value::Struct(value) => value.cost().bytes,
        Value::Enum(value) => value.cost().bytes,
        _ => std::mem::size_of::<Value>(),
    }
}
pub(crate) fn check_value_size(bytes: usize) -> Result<(), String> {
    if bytes > MAX_VALUE_BYTES {
        Err("execution value size budget exhausted".into())
    } else {
        Ok(())
    }
}

/// Separate payload work validation; ordinary retained-value limits remain 1 MiB.
pub(crate) fn check_bytes_lengths(value: &Value) -> Result<usize, String> {
    crate::visit_value(
        value,
        crate::ValueVisitLimits {
            bytes: usize::MAX,
            ..Default::default()
        },
        |value| {
            if let Value::Bytes(bytes) = value
                && bytes.len() > 8 * 1024 * 1024
            {
                return Err("execution Bytes block budget exhausted".into());
            }
            Ok(())
        },
    )
    .map(|cost| cost.logical_bytes)
}
