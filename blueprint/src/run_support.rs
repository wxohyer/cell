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

/// Clones and nested graphs share cancellation and resource accounting in a single allocation.
#[derive(Debug)]
struct RunBudgetInner {
    steps: AtomicUsize,
    retained: AtomicUsize,
    logical: AtomicUsize,
    initialization: AtomicUsize,
    cancelled: AtomicBool,
}

#[derive(Clone, Debug)]
pub struct RunBudget {
    inner: Arc<RunBudgetInner>,
}
impl Default for RunBudget {
    fn default() -> Self {
        Self {
            inner: Arc::new(RunBudgetInner {
                steps: AtomicUsize::new(MAX_RUN_STEPS),
                retained: AtomicUsize::new(MAX_RETAINED_BYTES),
                logical: AtomicUsize::new(MAX_BYTES_PROCESSING),
                initialization: AtomicUsize::new(MAX_SYNC_INITIALIZATION_WORK),
                cancelled: AtomicBool::new(false),
            }),
        }
    }
}
impl RunBudget {
    pub(crate) fn control_allocation_bytes() -> usize {
        std::mem::size_of::<RunBudgetInner>() + 64
    }

    pub fn with_limits(limits: crate::ExecutionLimits) -> Self {
        Self {
            inner: Arc::new(RunBudgetInner {
                steps: AtomicUsize::new(limits.steps.min(usize::MAX as u64) as usize),
                retained: AtomicUsize::new(limits.retained_bytes),
                logical: AtomicUsize::new(MAX_BYTES_PROCESSING),
                initialization: AtomicUsize::new(
                    (limits.steps.min(usize::MAX as u64) as usize)
                        .saturating_mul(MAX_SYNC_INITIALIZATION_PER_CALL)
                        .min(MAX_SYNC_INITIALIZATION_WORK),
                ),
                cancelled: AtomicBool::new(false),
            }),
        }
    }
    pub fn remaining_steps(&self) -> usize {
        self.inner.steps.load(Ordering::Relaxed)
    }
    pub fn remaining_bytes(&self) -> usize {
        self.inner.retained.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub fn remaining_bytes_processing(&self) -> usize {
        self.inner.logical.load(Ordering::Relaxed)
    }
    pub(crate) fn process_value(&self, value: &Value) -> Result<(), String> {
        let logical = check_bytes_lengths(value)?;
        self.inner
            .logical
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(logical)
            })
            .map(|_| ())
            .map_err(|_| "execution Bytes processing budget exhausted".into())
    }
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Relaxed);
    }
    #[cfg(test)]
    pub fn remaining_sync_initialization(&self) -> usize {
        self.inner.initialization.load(Ordering::Relaxed)
    }
    pub(crate) fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Relaxed)
    }
    pub(crate) fn spend_sync_initialization(&self, units: usize) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("execution cancelled".into());
        }
        self.inner
            .initialization
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(units)
            })
            .map(|_| ())
            .map_err(|_| "execution synchronous initialization inventory exhausted".into())
    }
    pub(crate) fn spend_steps(&self, units: usize) -> Result<(), String> {
        if self.inner.cancelled.load(Ordering::Relaxed) {
            return Err("execution cancelled".into());
        }
        self.inner
            .steps
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(units)
            })
            .map(|_| ())
            .map_err(|_| "execution step budget exhausted".into())
    }
    pub(crate) fn step(&self) -> Result<(), String> {
        if self.inner.cancelled.load(Ordering::Relaxed) {
            return Err("execution cancelled".into());
        }
        self.inner
            .steps
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .map(|_| ())
            .map_err(|_| "execution step budget exhausted".into())
    }
    /// 从全局步数预算中一次性租借最多 `max` 步供热循环本地扣减，消灭每步原子 CAS。
    /// 若已取消则返回取消错误；若 `max > 0` 且剩余步数为 0 则返回步数耗尽错误。
    #[allow(dead_code)]
    pub(crate) fn lease_steps(&self, max: u32) -> Result<u32, String> {
        if self.inner.cancelled.load(Ordering::Relaxed) {
            return Err("execution cancelled".into());
        }
        if max == 0 {
            return Ok(0);
        }
        let max_usize = max as usize;
        let mut leased = 0usize;
        self.inner
            .steps
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |avail| {
                if avail == 0 {
                    return None;
                }
                let take = avail.min(max_usize);
                leased = take;
                Some(avail - take)
            })
            .map_err(|_| "execution step budget exhausted".to_owned())?;
        Ok(leased as u32)
    }
    /// 将热循环退出/挂起时未消耗完的本地步数归还给全局步数预算。
    #[allow(dead_code)]
    pub(crate) fn refund_steps(&self, unused: u32) {
        if unused > 0 {
            self.inner
                .steps
                .fetch_add(unused as usize, Ordering::Relaxed);
        }
    }
    /// 在终态（Faulted/Cancelled/Completed）强制结算已执行动态操作的超额欠款，不受取消标志阻断。
    #[allow(dead_code)]
    pub(crate) fn consume_steps_best_effort(&self, steps: u32) -> u32 {
        if steps == 0 {
            return 0;
        }
        let want = steps as usize;
        let mut taken = 0usize;
        let _ = self
            .inner
            .steps
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |avail| {
                let take = avail.min(want);
                taken = take;
                Some(avail - take)
            });
        taken as u32
    }
    pub(crate) fn retain(&self, bytes: usize) -> Result<(), String> {
        self.inner
            .retained
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(bytes)
            })
            .map(|_| ())
            .map_err(|_| "execution retained data budget exhausted".into())
    }
    /// 仅用于在尚未步进前由快速字节码 VM 切换回旧帧时退还重复预留的帧控制字节。
    pub(crate) fn refund_retained(&self, bytes: usize) {
        if bytes > 0 {
            self.inner.retained.fetch_add(bytes, Ordering::Relaxed);
        }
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
