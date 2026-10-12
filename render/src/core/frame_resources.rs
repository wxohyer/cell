//! One host frame's shared CPU packing and three-dimensional upload allowance.
//! These counters cover cooperating producers only. UI atlas/mesh uploads are reported by the
//! UI renderer separately; driver allocations and unported upload paths are not rate limited here.

use super::resource_budget::ResourceBudgetError;
#[cfg(any(feature = "pathtrace", test))]
use std::{
    alloc::Layout,
    sync::{
        Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use std::{
    mem::size_of,
    sync::{Arc, Mutex},
};

/// An offscreen UI producer may consume its CPU paint while GPU preparation is
/// rejected by existing submissions. Preserve that demand independently of animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RendererPreparationOutcome {
    #[default]
    Ready,
    /// Only transient admission pressure backed by actual pending submissions.
    Deferred(ResourceBudgetError),
}

const MAX_FRAME_READBACKS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(feature = "pathtrace", test))]
pub(crate) enum FrameMetadataMissingBound {
    NoWakeQualification,
    ExternalSignalOwners,
    HistoricalCallbackTails,
    NativeActors,
    WgpuWrappers,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(feature = "pathtrace", test))]
pub(crate) struct StaticFrameReadbackCpuLayout {
    pub frame_inline_bytes: u64,
    pub readback_capacity: usize,
    /// One heap survives a move from the frame into the host's signals Vec.
    pub readback_vec_heap_bytes: u64,
    /// Unique registered signals only, no external history or subscribed wake Box.
    pub registered_signal_arc_bytes: u64,
    pub missing_bounds: [FrameMetadataMissingBound; 5],
}
#[cfg(any(feature = "pathtrace", test))]
fn arc_layout_bytes<T>() -> Result<u64, ResourceBudgetError> {
    let (layout, _) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| ResourceBudgetError::Overflow)?;
    u64::try_from(layout.pad_to_align().size()).map_err(|_| ResourceBudgetError::Overflow)
}
#[cfg(not(target_arch = "wasm32"))]
type ReadbackWake = dyn FnOnce() + Send + 'static;
#[cfg(target_arch = "wasm32")]
type ReadbackWake = dyn FnOnce() + 'static;
/// Only a trusted in-crate owner constructs this policy. Public limits or a
/// boolean cannot turn an existing FrameResourceBudget or signal into it.
/// The Job owns one allocation; frame serials and signal aliases add no owner heap.
#[cfg(any(feature = "pathtrace", test))]
pub(crate) struct FixedNoWakeFrameQualification {
    limits: FrameResourceLimits,
    next_frame: AtomicU64,
}
#[cfg(any(feature = "pathtrace", test))]
impl FixedNoWakeFrameQualification {
    pub(crate) fn new(limits: FrameResourceLimits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            next_frame: AtomicU64::new(0),
        })
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn limits(&self) -> FrameResourceLimits {
        self.limits
    }
    #[cfg(feature = "pathtrace")]
    pub(crate) fn static_arc_layout_bytes() -> Result<u64, ResourceBudgetError> {
        arc_layout_bytes::<Self>()
    }
    pub(crate) fn create_frame(
        self: &Arc<Self>,
    ) -> Result<FrameResourceBudget, FrameResourceError> {
        // Burn failed construction identities rather than ever reuse one.
        let serial = self
            .next_frame
            .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                value.checked_add(1)
            })
            .map_err(|_| FrameResourceError::ReadbackIdentityExhausted)?;
        let mut frame = FrameResourceBudget::try_with_readback_capacity(self.limits, 1)?;
        frame.fixed_no_wake = Some(FixedNoWakeFrame {
            identity: ReadbackFrameIdentity {
                owner: self.clone(),
                serial,
            },
            signal_issued: false,
        });
        Ok(frame)
    }
    pub(crate) fn matches_frame(self: &Arc<Self>, frame: &FrameResourceBudget) -> bool {
        frame.limits == self.limits
            && matches!(
                frame.readback_policy,
                ReadbackPolicy::Fixed {
                    limit: 1,
                    taken: false
                }
            )
            && frame.readbacks.capacity() == 1
            && frame
                .fixed_no_wake
                .as_ref()
                .is_some_and(|bound| Arc::ptr_eq(&bound.identity.owner, self))
    }
}
#[derive(Clone)]
#[cfg(any(feature = "pathtrace", test))]
struct ReadbackFrameIdentity {
    owner: Arc<FixedNoWakeFrameQualification>,
    serial: u64,
}
#[cfg(any(feature = "pathtrace", test))]
impl ReadbackFrameIdentity {
    fn matches(&self, other: &Self) -> bool {
        self.serial == other.serial && Arc::ptr_eq(&self.owner, &other.owner)
    }
}
#[cfg(any(feature = "pathtrace", test))]
struct FixedNoWakeFrame {
    identity: ReadbackFrameIdentity,
    signal_issued: bool,
}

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
    // Immutable origin also prevents installing a wake after take/drop/frame reuse.
    #[cfg(any(feature = "pathtrace", test))]
    fixed_no_wake: Option<ReadbackFrameIdentity>,
    // Keep this allocation immutable through safe Arc::get_mut, even after the
    // last Frame/Ticket alias is gone. This Weak adds no separate allocation.
    #[cfg(any(feature = "pathtrace", test))]
    immutable_arc: Option<Weak<GpuReadbackSignal>>,
}
impl GpuReadbackSignal {
    /// Direct Arc only. A subscriber can still allocate an arbitrary wake Box;
    /// this does not qualify NoWake or any external/callback lifetime bound.
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn static_arc_layout_bytes() -> Result<u64, ResourceBudgetError> {
        arc_layout_bytes::<Self>()
    }
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    #[cfg(any(feature = "pathtrace", test))]
    fn new_fixed_no_wake(identity: ReadbackFrameIdentity) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            state: Mutex::new(ReadbackSignalState::default()),
            fixed_no_wake: Some(identity),
            immutable_arc: Some(this.clone()),
        })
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
        // Do not allocate a wake Box even when subscription is rejected.
        #[cfg(any(feature = "pathtrace", test))]
        if self.fixed_no_wake.is_some() || self.immutable_arc.is_some() {
            return false;
        }
        self.subscribe(Box::new(wake))
    }
    #[cfg(target_arch = "wasm32")]
    pub fn on_complete(&self, wake: impl FnOnce() + 'static) -> bool {
        // Do not allocate a wake Box even when subscription is rejected.
        #[cfg(any(feature = "pathtrace", test))]
        if self.fixed_no_wake.is_some() || self.immutable_arc.is_some() {
            return false;
        }
        self.subscribe(Box::new(wake))
    }
    fn subscribe(&self, wake: Box<ReadbackWake>) -> bool {
        #[cfg(any(feature = "pathtrace", test))]
        if self.fixed_no_wake.is_some() || self.immutable_arc.is_some() {
            return false;
        }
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

impl FrameDemand {
    /// Combine Host consumers without dropping a late map. The newest active
    /// ticket arms a submission wake; pending remains true until every map drains.
    pub fn merge(&mut self, other: Self) {
        self.cpu_preparation_pending |= other.cpu_preparation_pending;
        self.budget_deferred |= other.budget_deferred;
        self.gpu_readback_pending |= other.gpu_readback_pending;
        if other.gpu_readback_pending {
            self.gpu_readback_generation = self
                .gpu_readback_generation
                .max(other.gpu_readback_generation);
        }
    }
    /// Host polling identity for an actual encoded map. Shared across producers;
    /// allocating this ticket installs no callback on a restricted NoWake signal.
    pub fn allocate_readback_generation() -> Result<u64, FrameResourceError> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        NEXT.try_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |value| value.checked_add(1),
        )
        .map_err(|_| FrameResourceError::ReadbackIdentityExhausted)
    }
}

#[cfg(test)]
mod demand_tests {
    use super::*;
    #[test]
    fn merged_readbacks_survive_other_consumers_and_adjacent_tickets() {
        let first = FrameDemand::allocate_readback_generation().unwrap();
        let next = FrameDemand::allocate_readback_generation().unwrap();
        assert!(next > first && first != 0);
        let older = FrameDemand {
            gpu_readback_pending: true,
            gpu_readback_generation: first,
            ..Default::default()
        };
        let newer = FrameDemand {
            gpu_readback_pending: true,
            gpu_readback_generation: next,
            ..Default::default()
        };
        let mut demand = older;
        demand.merge(newer);
        demand.merge(FrameDemand {
            cpu_preparation_pending: true,
            ..Default::default()
        });
        assert!(demand.gpu_readback_pending && demand.cpu_preparation_pending);
        assert_eq!(demand.gpu_readback_generation, next);
        // Once the newer consumer is gone, the older map still requests polling.
        let mut demand = FrameDemand::default();
        demand.merge(older);
        assert!(demand.gpu_readback_pending);
        assert_eq!(demand.gpu_readback_generation, first);
    }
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
    #[error("cannot allocate declared readback metadata capacity")]
    ReadbackMetadataAllocation,
    #[error("readback metadata capacity differs from declared layout")]
    ReadbackMetadataCapacity,
    #[error("readback signal does not originate from this restricted frame")]
    ReadbackQualification,
    #[error("restricted readback frame identities exhausted")]
    ReadbackIdentityExhausted,
}

#[derive(Clone, Copy)]
enum ReadbackPolicy {
    Dynamic,
    Fixed { limit: usize, taken: bool },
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
    readback_policy: ReadbackPolicy,
    #[cfg(any(feature = "pathtrace", test))]
    fixed_no_wake: Option<FixedNoWakeFrame>,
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
            readback_policy: ReadbackPolicy::Dynamic,
            #[cfg(any(feature = "pathtrace", test))]
            fixed_no_wake: None,
        }
    }
    /// A single registration phase with exact managed Vec capacity. First take
    /// seals this frame, even if empty; moved signals retain their original heap.
    /// This does not prohibit subscribers on the signals or qualify NoWake.
    pub fn try_with_readback_capacity(
        limits: FrameResourceLimits,
        max_readbacks: usize,
    ) -> Result<Self, FrameResourceError> {
        if max_readbacks > MAX_FRAME_READBACKS {
            return Err(FrameResourceError::ReadbackLimit);
        }
        max_readbacks
            .checked_mul(size_of::<Arc<GpuReadbackSignal>>())
            .ok_or(FrameResourceError::ReadbackMetadataCapacity)?;
        let mut readbacks = Vec::new();
        readbacks
            .try_reserve_exact(max_readbacks)
            .map_err(|_| FrameResourceError::ReadbackMetadataAllocation)?;
        if readbacks.capacity() != max_readbacks {
            return Err(FrameResourceError::ReadbackMetadataCapacity);
        }
        let mut frame = Self::new(limits);
        frame.readbacks = readbacks;
        frame.readback_policy = ReadbackPolicy::Fixed {
            limit: max_readbacks,
            taken: false,
        };
        Ok(frame)
    }
    /// Known ingredients for the finite constructor only, never the Dynamic
    /// constructor. Platform mutex/runtime/allocator storage remains excluded.
    /// No result here is a full CPU allowance or wake/lifetime qualification.
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn static_readback_cpu_layout(
        max_readbacks: usize,
    ) -> Result<StaticFrameReadbackCpuLayout, ResourceBudgetError> {
        if max_readbacks > MAX_FRAME_READBACKS {
            return Err(ResourceBudgetError::LimitExceeded("frame readback count"));
        }
        let count = u64::try_from(max_readbacks).map_err(|_| ResourceBudgetError::Overflow)?;
        let frame_inline_bytes =
            u64::try_from(size_of::<Self>()).map_err(|_| ResourceBudgetError::Overflow)?;
        let readback_vec_heap_bytes = count
            .checked_mul(size_of::<Arc<GpuReadbackSignal>>() as u64)
            .ok_or(ResourceBudgetError::Overflow)?;
        let registered_signal_arc_bytes = count
            .checked_mul(GpuReadbackSignal::static_arc_layout_bytes()?)
            .ok_or(ResourceBudgetError::Overflow)?;
        frame_inline_bytes
            .checked_add(readback_vec_heap_bytes)
            .and_then(|n| n.checked_add(registered_signal_arc_bytes))
            .ok_or(ResourceBudgetError::Overflow)?;
        Ok(StaticFrameReadbackCpuLayout {
            frame_inline_bytes,
            readback_capacity: max_readbacks,
            readback_vec_heap_bytes,
            registered_signal_arc_bytes,
            missing_bounds: [
                FrameMetadataMissingBound::NoWakeQualification,
                FrameMetadataMissingBound::ExternalSignalOwners,
                FrameMetadataMissingBound::HistoricalCallbackTails,
                FrameMetadataMissingBound::NativeActors,
                FrameMetadataMissingBound::WgpuWrappers,
            ],
        })
    }
    /// Production readbacks obtain their signal from the actual frame. A
    /// restricted frame issues at most one signal, checked before Arc allocation.
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn create_readback_signal(
        &mut self,
    ) -> Result<Arc<GpuReadbackSignal>, FrameResourceError> {
        if let Some(bound) = &mut self.fixed_no_wake {
            if !matches!(
                self.readback_policy,
                ReadbackPolicy::Fixed {
                    limit: 1,
                    taken: false
                }
            ) || self.readbacks.capacity() != 1
                || bound.signal_issued
            {
                return Err(FrameResourceError::ReadbackLimit);
            }
            bound.signal_issued = true;
            return Ok(GpuReadbackSignal::new_fixed_no_wake(bound.identity.clone()));
        }
        Ok(GpuReadbackSignal::new())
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
        #[cfg(any(feature = "pathtrace", test))]
        if let Some(bound) = &self.fixed_no_wake
            && (!bound.signal_issued
                || !signal
                    .fixed_no_wake
                    .as_ref()
                    .is_some_and(|identity| bound.identity.matches(identity)))
        {
            return Err(FrameResourceError::ReadbackQualification);
        }
        let limit = match self.readback_policy {
            ReadbackPolicy::Fixed { taken: true, .. } => {
                return Err(FrameResourceError::ReadbackLimit);
            }
            ReadbackPolicy::Fixed { limit, .. } => limit,
            ReadbackPolicy::Dynamic => MAX_FRAME_READBACKS,
        };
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
        if self.readbacks.len() >= limit {
            return Err(FrameResourceError::ReadbackLimit);
        }
        self.readbacks.push(signal);
        Ok(())
    }
    /// Host only, after successful submission. Each signal accepts its completion wake once.
    pub fn take_readback_signals(&mut self) -> Vec<Arc<GpuReadbackSignal>> {
        if let ReadbackPolicy::Fixed { taken, .. } = &mut self.readback_policy {
            *taken = true;
        }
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
    fn fixed_readback_capacity_deduplicates_and_rejects_growth_before_push() {
        for cap in [0, 1, 256] {
            let mut frame = FrameResourceBudget::try_with_readback_capacity(
                FrameResourceLimits::default(),
                cap,
            )
            .unwrap();
            assert_eq!(frame.readbacks.capacity(), cap);
            for _ in 0..cap {
                frame.register_readback(GpuReadbackSignal::new()).unwrap();
            }
            assert_eq!(frame.readbacks.capacity(), cap);
            if cap > 0 {
                frame.register_readback(frame.readbacks[0].clone()).unwrap();
            }
            assert_eq!(frame.readbacks.len(), cap);
            assert_eq!(
                frame.register_readback(GpuReadbackSignal::new()),
                Err(FrameResourceError::ReadbackLimit)
            );
            assert_eq!(frame.readbacks.len(), cap);
            assert_eq!(frame.readbacks.capacity(), cap);
        }
        for invalid in [257, usize::MAX] {
            assert_eq!(
                FrameResourceBudget::try_with_readback_capacity(
                    FrameResourceLimits::default(),
                    invalid
                )
                .err(),
                Some(FrameResourceError::ReadbackLimit)
            );
            assert!(FrameResourceBudget::static_readback_cpu_layout(invalid).is_err());
        }
    }
    #[test]
    fn fixed_first_take_moves_real_capacity_and_seals_registration_even_when_empty() {
        let mut frame =
            FrameResourceBudget::try_with_readback_capacity(FrameResourceLimits::default(), 1)
                .unwrap();
        let signal = GpuReadbackSignal::new();
        let weak = Arc::downgrade(&signal);
        frame.register_readback(signal).unwrap();
        let moved = frame.take_readback_signals();
        assert_eq!(moved.capacity(), 1);
        assert_eq!(frame.readbacks.capacity(), 0);
        assert!(weak.upgrade().is_some());
        assert_eq!(
            frame.register_readback(moved[0].clone()),
            Err(FrameResourceError::ReadbackLimit)
        );
        assert!(frame.take_readback_signals().is_empty());
        assert_eq!(frame.readbacks.capacity(), 0);
        drop(moved);
        assert!(weak.upgrade().is_none());
        let mut empty =
            FrameResourceBudget::try_with_readback_capacity(FrameResourceLimits::default(), 1)
                .unwrap();
        let moved_empty = empty.take_readback_signals();
        assert!(moved_empty.is_empty());
        assert_eq!(moved_empty.capacity(), 1);
        assert_eq!(
            empty.register_readback(GpuReadbackSignal::new()),
            Err(FrameResourceError::ReadbackLimit)
        );
        assert_eq!(empty.readbacks.capacity(), 0);
    }
    #[test]
    fn dynamic_readbacks_keep_the_original_limit_and_can_register_after_take() {
        let mut frame = FrameResourceBudget::default();
        for _ in 0..256 {
            frame.register_readback(GpuReadbackSignal::new()).unwrap();
        }
        assert_eq!(
            frame.register_readback(GpuReadbackSignal::new()),
            Err(FrameResourceError::ReadbackLimit)
        );
        let moved = frame.take_readback_signals();
        assert_eq!(moved.len(), 256);
        frame.register_readback(GpuReadbackSignal::new()).unwrap();
        assert_eq!(frame.readbacks.len(), 1);
        assert!(frame.readbacks.capacity() > 0);
    }
    #[test]
    fn finite_static_layout_counts_real_types_but_does_not_qualify_no_wake() {
        use std::sync::atomic::Ordering;
        let layout = FrameResourceBudget::static_readback_cpu_layout(1).unwrap();
        assert_eq!(
            layout.frame_inline_bytes,
            size_of::<FrameResourceBudget>() as u64
        );
        assert_eq!(
            layout.readback_vec_heap_bytes,
            size_of::<Arc<GpuReadbackSignal>>() as u64
        );
        assert_eq!(
            layout.registered_signal_arc_bytes,
            GpuReadbackSignal::static_arc_layout_bytes().unwrap()
        );
        assert!(
            layout
                .missing_bounds
                .contains(&FrameMetadataMissingBound::NoWakeQualification)
        );
        let mut frame =
            FrameResourceBudget::try_with_readback_capacity(FrameResourceLimits::default(), 1)
                .unwrap();
        let signal = GpuReadbackSignal::new();
        frame.register_readback(signal.clone()).unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let seen = wakes.clone();
        assert!(signal.on_complete(move || {
            seen.fetch_add(1, Ordering::Relaxed);
        }));
        signal.complete();
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        let zero = FrameResourceBudget::static_readback_cpu_layout(0).unwrap();
        assert_eq!(zero.readback_vec_heap_bytes, 0);
        assert_eq!(zero.registered_signal_arc_bytes, 0);
        assert_eq!(zero.missing_bounds, layout.missing_bounds);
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

#[cfg(test)]
mod fixed_no_wake_tests {
    use super::*;
    #[test]
    fn qualification_checks_actual_owner_limits_capacity_and_taken_state() {
        let limits = FrameResourceLimits::default();
        let owner = FixedNoWakeFrameQualification::new(limits);
        let other = FixedNoWakeFrameQualification::new(limits);
        let mut frame = owner.create_frame().unwrap();
        assert!(owner.matches_frame(&frame));
        assert!(!other.matches_frame(&frame));
        assert!(!owner.matches_frame(&FrameResourceBudget::new(limits)));
        assert!(
            !owner.matches_frame(
                &FrameResourceBudget::try_with_readback_capacity(limits, 1).unwrap()
            )
        );
        frame.limits.cpu_prepare_bytes += 1;
        assert!(!owner.matches_frame(&frame));
        frame.limits = limits;
        drop(frame.take_readback_signals());
        assert!(!owner.matches_frame(&frame));
        assert!(frame.create_readback_signal().is_err());
    }
    #[test]
    fn signal_is_from_same_frame_and_only_one_is_issued_before_allocation() {
        let owner = FixedNoWakeFrameQualification::new(FrameResourceLimits::default());
        let mut first = owner.create_frame().unwrap();
        let mut second = owner.create_frame().unwrap();
        let first_signal = first.create_readback_signal().unwrap();
        let second_signal = second.create_readback_signal().unwrap();
        assert!(first.create_readback_signal().is_err());
        assert!(matches!(
            first.register_readback(second_signal),
            Err(FrameResourceError::ReadbackQualification)
        ));
        assert!(matches!(
            first.register_readback(GpuReadbackSignal::new()),
            Err(FrameResourceError::ReadbackQualification)
        ));
        first.register_readback(first_signal.clone()).unwrap();
        first.register_readback(first_signal).unwrap(); // same owner is not charged twice
        assert_eq!(first.take_readback_signals().len(), 1);
    }
    #[test]
    fn restricted_signals_never_install_wakes_even_after_frame_or_owner_drop() {
        let owner = FixedNoWakeFrameQualification::new(FrameResourceLimits::default());
        let mut frame = owner.create_frame().unwrap();
        let mut signal = frame.create_readback_signal().unwrap();
        frame.register_readback(signal.clone()).unwrap();
        assert!(!signal.on_complete(|| panic!("restricted wake must not run")));
        drop(frame.take_readback_signals());
        drop(frame);
        drop(owner);
        assert_eq!(Arc::strong_count(&signal), 1);
        assert!(Arc::get_mut(&mut signal).is_none());
        signal.complete();
        assert!(!signal.on_complete(|| panic!("completed restricted wake must not run")));
        let state = signal.state.lock().unwrap();
        assert!(state.completed);
        assert!(!state.subscribed && state.wake.is_none());
    }
    #[test]
    fn try_unwrap_and_rewrap_cannot_reuse_a_sealed_or_foreign_frame_identity() {
        let owner = FixedNoWakeFrameQualification::new(FrameResourceLimits::default());
        let mut first = owner.create_frame().unwrap();
        let signal = first.create_readback_signal().unwrap();
        first.register_readback(signal.clone()).unwrap();
        // Public Host access comes from take: the original frame is sealed.
        drop(first.take_readback_signals());
        assert_eq!(Arc::strong_count(&signal), 1);
        let value = match Arc::try_unwrap(signal) {
            Ok(value) => value,
            Err(_) => panic!("the moved signal must have one strong owner"),
        };
        let mut rewrapped = Arc::new(value);
        assert!(!rewrapped.on_complete(|| panic!("rewrapping must not enable wake")));
        assert!(matches!(
            first.register_readback(rewrapped.clone()),
            Err(FrameResourceError::ReadbackLimit)
        ));
        let mut second = owner.create_frame().unwrap();
        let second_signal = second.create_readback_signal().unwrap();
        assert!(matches!(
            second.register_readback(rewrapped.clone()),
            Err(FrameResourceError::ReadbackQualification)
        ));
        // A new Arc allocation can be replaced with an ordinary value, but that
        // removes the qualifier; it cannot acquire this new frame's identity.
        *Arc::get_mut(&mut rewrapped).expect("new allocation has no self Weak") =
            GpuReadbackSignal::default();
        assert!(matches!(
            second.register_readback(rewrapped),
            Err(FrameResourceError::ReadbackQualification)
        ));
        second.register_readback(second_signal).unwrap();
        assert_eq!(second.take_readback_signals().len(), 1);
    }
    #[test]
    fn frame_identity_exhaustion_rejects_without_wrap_or_new_frame() {
        let owner = FixedNoWakeFrameQualification::new(FrameResourceLimits::default());
        owner.next_frame.store(u64::MAX, Ordering::Release);
        assert!(matches!(
            owner.create_frame(),
            Err(FrameResourceError::ReadbackIdentityExhausted)
        ));
        assert_eq!(owner.next_frame.load(Ordering::Acquire), u64::MAX);
    }
}
