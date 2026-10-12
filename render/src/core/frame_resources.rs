//! One host frame's shared CPU packing and three-dimensional upload allowance.
//! These counters cover cooperating producers only. UI atlas/mesh uploads are reported by the
//! UI renderer separately; driver allocations and unported upload paths are not rate limited here.

use super::resource_budget::ResourceBudgetError;
use std::sync::{Arc, Mutex};

/// An offscreen UI producer may consume its CPU paint while GPU preparation is
/// rejected by existing submissions. Preserve that demand independently of animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RendererPreparationOutcome {
    #[default]
    Ready,
    /// Only transient admission pressure backed by actual pending submissions.
    Deferred(ResourceBudgetError),
}
#[cfg(not(target_arch = "wasm32"))]
type ReadbackWake = dyn FnOnce() + Send + 'static;
#[cfg(target_arch = "wasm32")]
type ReadbackWake = dyn FnOnce() + 'static;
#[derive(Default)]
struct ReadbackSignalState {
    completed: bool,
    subscribed: bool,
    wake: Option<Box<ReadbackWake>>,
}
/// Portable completion notification; never contains a GPU handle. The mapping callback completes
/// it after storing its outcome, and the host subscribes only after successful submission.
#[derive(Default)]
pub struct GpuReadbackSignal {
    state: Mutex<ReadbackSignalState>,
}
impl GpuReadbackSignal {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn complete(&self) {
        let wake = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.completed {
                return;
            }
            state.completed = true;
            state.wake.take()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
    pub fn is_complete(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .completed
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn on_complete(&self, wake: impl FnOnce() + Send + 'static) -> bool {
        self.subscribe(Box::new(wake))
    }
    #[cfg(target_arch = "wasm32")]
    pub fn on_complete(&self, wake: impl FnOnce() + 'static) -> bool {
        self.subscribe(Box::new(wake))
    }
    fn subscribe(&self, wake: Box<ReadbackWake>) -> bool {
        let wake = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.subscribed {
                return false;
            }
            state.subscribed = true;
            if state.completed {
                Some(wake)
            } else {
                state.wake = Some(wake);
                None
            }
        };
        if let Some(wake) = wake {
            wake();
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameResourceLimits {
    pub cpu_prepare_bytes: u64,
    /// Dynamic uploads reserved by producers plus scheduler staging bytes (including row padding).
    pub upload_bytes: u64,
}
impl Default for FrameResourceLimits {
    fn default() -> Self {
        Self {
            cpu_prepare_bytes: 16 * 1024 * 1024,
            upload_bytes: 16 * 1024 * 1024,
        }
    }
}

/// Resource work is independent of animation/execution and UI dirtiness. Pending alone does
/// not authorize an endless redraw loop; the host also checks actual progress and GPU completion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameDemand {
    pub cpu_preparation_pending: bool,
    /// A known operation fits the configured whole-frame limit but was deferred by the remaining
    /// allowance. Oversized operations must return an error instead of setting this retry hint.
    pub budget_deferred: bool,
    /// Only a map encoded for submission or an already submitted readback, never queued work.
    pub gpu_readback_pending: bool,
    /// Process-unique nonzero ticket for each new encoded readback; zero means no ticket.
    pub gpu_readback_generation: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameResourceStats {
    pub cpu_prepared_bytes: u64,
    /// Reserved before a producer starts its own upload; may conservatively exceed actual writes
    /// if that producer subsequently fails. It excludes the scheduler's reported uploads.
    pub dynamic_upload_reserved_bytes: u64,
    pub scheduled_upload_bytes: u64,
    pub scheduled_payload_bytes: u64,
    pub upload_pump_calls: u32,
    pub upload_blocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FrameResourceError {
    #[error("shared frame CPU preparation budget exceeded")]
    CpuBudgetExceeded,
    #[error("shared frame upload budget exceeded")]
    UploadBudgetExceeded,
    #[error("the host already pumped uploads for this frame")]
    AlreadyPumped,
    #[error("upload result must follow the host's single pump")]
    NotPumped,
    #[error("invalid upload payload/staging accounting")]
    InvalidUploadAccounting,
    #[error("too many GPU readbacks registered in one host frame")]
    ReadbackLimit,
}

/// All views receive the same mutable value. Query the remaining CPU allowance, pass that cap
/// to incremental preparation, then report the returned packed byte count before another view.
/// Reserve dynamic upload bytes *before* allocating/writing. Unused reservations are conservative
/// for this frame; the next frame starts fresh and never rolls over unused credit.
pub struct FrameResourceBudget {
    limits: FrameResourceLimits,
    stats: FrameResourceStats,
    pump_recorded: bool,
    scheduler_upload_reserve: u64,
    readbacks: Vec<Arc<GpuReadbackSignal>>,
    renderer_preparation: RendererPreparationOutcome,
}
impl FrameResourceBudget {
    pub fn new(limits: FrameResourceLimits) -> Self {
        Self {
            limits,
            stats: FrameResourceStats::default(),
            pump_recorded: false,
            scheduler_upload_reserve: 0,
            readbacks: Vec::new(),
            renderer_preparation: RendererPreparationOutcome::Ready,
        }
    }
    pub fn limits(&self) -> FrameResourceLimits {
        self.limits
    }
    pub fn stats(&self) -> FrameResourceStats {
        self.stats
    }
    pub fn report_renderer_preparation(&mut self, outcome: RendererPreparationOutcome) {
        // A later successful producer cannot erase another producer's rejection.
        if matches!(outcome, RendererPreparationOutcome::Deferred(_)) {
            self.renderer_preparation = outcome;
        }
    }
    pub fn renderer_preparation_outcome(&self) -> RendererPreparationOutcome {
        self.renderer_preparation
    }
    /// Register only a map encoded in this frame; a failed command-buffer submission must let
    /// the producer's callback guard mark it abandoned. No subscription is made before success.
    pub fn register_readback(
        &mut self,
        signal: Arc<GpuReadbackSignal>,
    ) -> Result<(), FrameResourceError> {
        if self.stats.upload_pump_calls != 0 {
            return Err(FrameResourceError::AlreadyPumped);
        }
        if self
            .readbacks
            .iter()
            .any(|existing| Arc::ptr_eq(existing, &signal))
        {
            return Ok(());
        }
        if self.readbacks.len() >= 256 {
            return Err(FrameResourceError::ReadbackLimit);
        }
        self.readbacks.push(signal);
        Ok(())
    }
    /// Host only, after successful submission. Each signal accepts its completion wake once.
    pub fn take_readback_signals(&mut self) -> Vec<Arc<GpuReadbackSignal>> {
        std::mem::take(&mut self.readbacks)
    }
    pub fn cpu_prepare_remaining(&self) -> u64 {
        self.limits.cpu_prepare_bytes - self.stats.cpu_prepared_bytes
    }
    pub fn report_cpu_prepared(&mut self, bytes: u64) -> Result<(), FrameResourceError> {
        if self.stats.upload_pump_calls != 0 {
            return Err(FrameResourceError::AlreadyPumped);
        }
        if bytes > self.cpu_prepare_remaining() {
            return Err(FrameResourceError::CpuBudgetExceeded);
        }
        self.stats.cpu_prepared_bytes += bytes;
        Ok(())
    }
    fn unspent_upload_bytes(&self) -> u64 {
        self.limits.upload_bytes
            - self.stats.dynamic_upload_reserved_bytes
            - self.stats.scheduled_upload_bytes
    }
    /// Effective dynamic/commit allowance, excluding the scheduler's protected share. A request
    /// larger than this but no larger than limits().upload_bytes is temporarily deferred.
    pub fn upload_remaining(&self) -> u64 {
        self.unspent_upload_bytes()
            .saturating_sub(self.scheduler_upload_reserve)
    }
    /// Host fairness reservation before producers run. Unused protected bytes remain available
    /// to the single scheduler pump; producers cannot consume them first every frame.
    pub fn protect_scheduler_upload(&mut self, bytes: u64) -> Result<(), FrameResourceError> {
        if self.stats.upload_pump_calls != 0 {
            return Err(FrameResourceError::AlreadyPumped);
        }
        if bytes > self.unspent_upload_bytes() {
            return Err(FrameResourceError::UploadBudgetExceeded);
        }
        self.scheduler_upload_reserve = self.scheduler_upload_reserve.max(bytes);
        Ok(())
    }
    pub fn protected_scheduler_upload(&self) -> u64 {
        self.scheduler_upload_reserve
    }
    pub fn reserve_dynamic_upload(&mut self, bytes: u64) -> Result<(), FrameResourceError> {
        if self.stats.upload_pump_calls != 0 {
            return Err(FrameResourceError::AlreadyPumped);
        }
        if bytes > self.upload_remaining() {
            return Err(FrameResourceError::UploadBudgetExceeded);
        }
        self.stats.dynamic_upload_reserved_bytes += bytes;
        Ok(())
    }
    /// Host only, after all view producers encoded. Zero is a valid disabled/exhausted allowance;
    /// scheduler copies have four-byte granularity, so a smaller residual cannot make progress.
    pub fn begin_upload_pump(&mut self) -> Result<u64, FrameResourceError> {
        if self.stats.upload_pump_calls != 0 {
            return Err(FrameResourceError::AlreadyPumped);
        }
        self.stats.upload_pump_calls = 1;
        let remaining = self.unspent_upload_bytes();
        Ok(if remaining < 4 { 0 } else { remaining })
    }
    pub fn finish_upload_pump(
        &mut self,
        staging_bytes: u64,
        payload_bytes: u64,
        blocked: bool,
    ) -> Result<(), FrameResourceError> {
        if self.stats.upload_pump_calls != 1 {
            return Err(FrameResourceError::NotPumped);
        }
        if self.pump_recorded {
            return Err(FrameResourceError::AlreadyPumped);
        }
        if staging_bytes > self.unspent_upload_bytes() {
            return Err(FrameResourceError::UploadBudgetExceeded);
        }
        if payload_bytes > staging_bytes {
            return Err(FrameResourceError::InvalidUploadAccounting);
        }
        self.stats.scheduled_upload_bytes = staging_bytes;
        self.stats.scheduled_payload_bytes = payload_bytes;
        self.stats.upload_blocked = blocked;
        self.pump_recorded = true;
        Ok(())
    }
    /// Gate paced continuation on work performed, not the existence of a pending/failed request.
    /// A blocked GPU queue is retried by its completion wake or later external state change.
    pub fn should_continue(&self, demand: FrameDemand, queued_uploads: bool) -> bool {
        (demand.cpu_preparation_pending && self.stats.cpu_prepared_bytes > 0)
            || (demand.budget_deferred
                && !self.stats.upload_blocked
                && (self.stats.cpu_prepared_bytes > 0
                    || self.stats.dynamic_upload_reserved_bytes > 0
                    || self.stats.scheduled_upload_bytes > 0))
            || (queued_uploads
                && self.stats.scheduled_upload_bytes > 0
                && !self.stats.upload_blocked)
    }
}
impl Default for FrameResourceBudget {
    fn default() -> Self {
        Self::new(FrameResourceLimits::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renderer_deferred_demand_survives_later_ready_producer() {
        let mut frame = FrameResourceBudget::default();
        let deferred = RendererPreparationOutcome::Deferred(ResourceBudgetError::Busy);
        frame.report_renderer_preparation(deferred);
        frame.report_renderer_preparation(RendererPreparationOutcome::Ready);
        assert_eq!(frame.renderer_preparation_outcome(), deferred);
        assert_eq!(
            FrameResourceBudget::default().renderer_preparation_outcome(),
            RendererPreparationOutcome::Ready
        );
        assert!(!frame.should_continue(FrameDemand::default(), false));
    }
    #[test]
    fn readback_signal_wakes_once_before_or_after_subscription() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for early in [false, true] {
            let signal = GpuReadbackSignal::new();
            let count = Arc::new(AtomicUsize::new(0));
            if early {
                signal.complete();
            }
            let seen = count.clone();
            assert!(signal.on_complete(move || {
                seen.fetch_add(1, Ordering::Relaxed);
            }));
            signal.complete();
            signal.complete();
            assert!(!signal.on_complete(|| panic!("a ticket cannot subscribe twice")));
            assert_eq!(count.load(Ordering::Relaxed), 1);
        }
    }
    #[test]
    fn readbacks_are_per_frame_and_unsubmitted_signals_have_no_host_wake() {
        let signal = GpuReadbackSignal::new();
        let mut frame = FrameResourceBudget::default();
        frame.register_readback(signal.clone()).unwrap();
        frame.register_readback(signal.clone()).unwrap();
        assert_eq!(frame.take_readback_signals().len(), 1);
        let abandoned = GpuReadbackSignal::new();
        frame.register_readback(abandoned.clone()).unwrap();
        drop(frame); // Failed/unsubmitted frame: no host callback is installed.
        abandoned.complete();
        assert!(abandoned.is_complete());
        let mut next = FrameResourceBudget::default();
        next.begin_upload_pump().unwrap();
        assert_eq!(
            next.register_readback(signal),
            Err(FrameResourceError::AlreadyPumped)
        );
    }
    #[test]
    fn protected_upload_share_prevents_dynamic_producers_from_starving_the_queue() {
        let mut frame = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 100,
            upload_bytes: 1000,
        });
        frame.protect_scheduler_upload(500).unwrap();
        assert_eq!(frame.upload_remaining(), 500);
        assert_eq!(
            frame.limits().upload_bytes,
            1000,
            "configured maximum remains distinct from temporary effective allowance"
        );
        assert!(frame.reserve_dynamic_upload(501).is_err());
        frame.reserve_dynamic_upload(500).unwrap();
        assert_eq!(frame.upload_remaining(), 0);
        assert_eq!(
            frame.begin_upload_pump().unwrap(),
            500,
            "the queue receives its protected half"
        );
        frame.finish_upload_pump(500, 300, false).unwrap();
        assert_eq!(
            frame.stats().dynamic_upload_reserved_bytes + frame.stats().scheduled_upload_bytes,
            1000
        );
    }
    #[test]
    fn commit_deferral_retries_only_after_real_frame_work_and_not_a_blocked_queue() {
        let demand = FrameDemand {
            budget_deferred: true,
            ..Default::default()
        };
        let mut frame = FrameResourceBudget::default();
        assert!(!frame.should_continue(demand, false));
        frame.reserve_dynamic_upload(1800).unwrap();
        assert!(frame.should_continue(demand, false));
        frame.begin_upload_pump().unwrap();
        frame.finish_upload_pump(0, 0, true).unwrap();
        assert!(!frame.should_continue(demand, true));
    }
    #[test]
    fn views_share_cpu_and_dynamic_plus_padded_upload_allowances() {
        let mut frame = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 100,
            upload_bytes: 1000,
        });
        frame.report_cpu_prepared(60).unwrap();
        assert_eq!(frame.cpu_prepare_remaining(), 40);
        assert_eq!(
            frame.report_cpu_prepared(41),
            Err(FrameResourceError::CpuBudgetExceeded)
        );
        frame.report_cpu_prepared(40).unwrap();
        frame.reserve_dynamic_upload(180).unwrap();
        frame.reserve_dynamic_upload(200).unwrap();
        assert_eq!(frame.begin_upload_pump().unwrap(), 620);
        frame.finish_upload_pump(512, 300, false).unwrap();
        assert_eq!(frame.upload_remaining(), 108);
        assert_eq!(frame.stats().scheduled_payload_bytes, 300);
        assert_eq!(frame.stats().cpu_prepared_bytes, 100);
    }
    #[test]
    fn pump_is_once_and_refused_operations_leave_all_counters_intact() {
        let mut frame = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: 0,
            upload_bytes: 4,
        });
        assert_eq!(
            frame.finish_upload_pump(0, 0, false),
            Err(FrameResourceError::NotPumped)
        );
        assert_eq!(
            frame.reserve_dynamic_upload(5),
            Err(FrameResourceError::UploadBudgetExceeded)
        );
        assert_eq!(frame.stats(), FrameResourceStats::default());
        assert_eq!(frame.begin_upload_pump().unwrap(), 4);
        assert_eq!(
            frame.begin_upload_pump(),
            Err(FrameResourceError::AlreadyPumped)
        );
        assert_eq!(
            frame.reserve_dynamic_upload(0),
            Err(FrameResourceError::AlreadyPumped)
        );
        assert_eq!(
            frame.report_cpu_prepared(0),
            Err(FrameResourceError::AlreadyPumped)
        );
        assert_eq!(
            frame.finish_upload_pump(5, 4, false),
            Err(FrameResourceError::UploadBudgetExceeded)
        );
        assert_eq!(
            frame.finish_upload_pump(4, 5, false),
            Err(FrameResourceError::InvalidUploadAccounting)
        );
        frame.finish_upload_pump(4, 4, false).unwrap();
        assert_eq!(
            frame.finish_upload_pump(0, 0, false),
            Err(FrameResourceError::AlreadyPumped)
        );
        assert_eq!(frame.stats().scheduled_upload_bytes, 4);
    }
    #[test]
    fn zero_small_and_maximum_limits_do_not_wrap_or_make_disabled_work_spin() {
        for bytes in 0..4 {
            let mut frame = FrameResourceBudget::new(FrameResourceLimits {
                cpu_prepare_bytes: 0,
                upload_bytes: bytes,
            });
            assert_eq!(frame.begin_upload_pump().unwrap(), 0);
            frame.finish_upload_pump(0, 0, false).unwrap();
            assert!(!frame.should_continue(
                FrameDemand {
                    cpu_preparation_pending: true,
                    ..Default::default()
                },
                true
            ));
        }
        let mut frame = FrameResourceBudget::new(FrameResourceLimits {
            cpu_prepare_bytes: u64::MAX,
            upload_bytes: u64::MAX,
        });
        frame.report_cpu_prepared(u64::MAX).unwrap();
        frame.reserve_dynamic_upload(u64::MAX).unwrap();
        assert_eq!(frame.cpu_prepare_remaining(), 0);
        assert_eq!(frame.upload_remaining(), 0);
        assert!(frame.report_cpu_prepared(1).is_err());
        assert!(frame.reserve_dynamic_upload(1).is_err());
    }
    #[test]
    fn continuation_requires_progress_and_blocked_upload_waits_for_completion() {
        let demand = FrameDemand {
            cpu_preparation_pending: true,
            ..Default::default()
        };
        let mut frame = FrameResourceBudget::default();
        assert!(!frame.should_continue(demand, true));
        frame.report_cpu_prepared(88).unwrap();
        assert!(frame.should_continue(demand, false));
        assert!(!frame.should_continue(FrameDemand::default(), false));
        frame.begin_upload_pump().unwrap();
        frame.finish_upload_pump(256, 128, true).unwrap();
        assert!(!frame.should_continue(FrameDemand::default(), true));
        let mut next = FrameResourceBudget::default();
        next.begin_upload_pump().unwrap();
        next.finish_upload_pump(256, 128, false).unwrap();
        assert!(next.should_continue(FrameDemand::default(), true));
        assert!(!next.should_continue(FrameDemand::default(), false));
    }
}
