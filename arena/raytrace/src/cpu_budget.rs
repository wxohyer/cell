//! Host managed-layout admission. Reservations precede allocations; a retained
//! lease must follow every owner and release only after the owned data is dropped.
use std::{
    any::TypeId,
    collections::BTreeMap,
    fmt,
    mem::ManuallyDrop,
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex, OnceLock},
};

/// One ledger for the process, shared by GUI, workers and headless loading. This
/// currently admits derived scenes and tracing preparation; it is not an RSS cap.
pub fn host_cpu_budget() -> &'static CpuBudget {
    static BUDGET: OnceLock<CpuBudget> = OnceLock::new();
    BUDGET.get_or_init(|| CpuBudget::new(2 * 1024 * 1024 * 1024))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuBudgetStats {
    pub used: usize,
    pub peak: usize,
    pub limit: usize,
    pub tracked_allocations: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuBudgetError {
    Insufficient {
        used: usize,
        requested: usize,
        limit: usize,
    },
    Overflow,
    ReservationTooSmall,
    AllocationChanged,
    DestructorPanicked,
    Poisoned,
}
impl fmt::Display for CpuBudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Insufficient {
                used,
                requested,
                limit,
            } => write!(
                f,
                "CPU预览预算不足：已有{used}字节，请求{requested}字节，上限{limit}字节"
            ),
            Self::Overflow => f.write_str("CPU预览预算计数溢出"),
            Self::ReservationTooSmall => f.write_str("CPU输出超过分配前的预留预算"),
            Self::AllocationChanged => f.write_str("已登记CPU快照的分配布局发生变化"),
            Self::DestructorPanicked => f.write_str("CPU预览释放失败；预算已停止接收新作业"),
            Self::Poisoned => f.write_str("CPU预览预算状态不可用"),
        }
    }
}
impl std::error::Error for CpuBudgetError {}
#[derive(Default)]
struct State {
    used: usize,
    peak: usize,
    allocations: BTreeMap<(TypeId, usize), Allocation>,
    destructor_failed: bool,
}
impl State {
    fn healthy(&self) -> Result<(), CpuBudgetError> {
        if self.destructor_failed {
            Err(CpuBudgetError::DestructorPanicked)
        } else {
            Ok(())
        }
    }
}
trait Keeper: Send + Sync {
    fn take_last(&mut self) -> Option<Box<dyn Send>>;
}
struct TypedKeeper<T>(Option<Arc<T>>);
impl<T: Send + Sync + 'static> Keeper for TypedKeeper<T> {
    fn take_last(&mut self) -> Option<Box<dyn Send>> {
        // This count is only a cheap hint. Atomic try_unwrap determines whether
        // the last ownership can really be claimed, including racing Weak upgrades.
        if Arc::strong_count(self.0.as_ref()?) != 1 {
            return None;
        }
        match Arc::try_unwrap(self.0.take().unwrap()) {
            Ok(value) => Some(Box::new(value)),
            Err(owner) => {
                self.0 = Some(owner);
                None
            }
        }
    }
}
struct Allocation {
    keeper: Box<dyn Keeper>,
    bytes: usize,
}
struct Inner {
    limit: usize,
    state: Mutex<State>,
}
#[derive(Clone)]
pub struct CpuBudget(Arc<Inner>);
impl CpuBudget {
    pub fn new(limit: usize) -> Self {
        Self(Arc::new(Inner {
            limit,
            state: Mutex::new(State::default()),
        }))
    }
    pub fn stats(&self) -> Result<CpuBudgetStats, CpuBudgetError> {
        self.collect()?;
        let state = self.0.state.lock().map_err(|_| CpuBudgetError::Poisoned)?;
        state.healthy()?;
        Ok(CpuBudgetStats {
            used: state.used,
            peak: state.peak,
            limit: self.0.limit,
            tracked_allocations: state.allocations.len(),
        })
    }
    pub fn reserve(&self, bytes: usize) -> Result<CpuReservation, CpuBudgetError> {
        self.collect()?;
        let mut state = self.0.state.lock().map_err(|_| CpuBudgetError::Poisoned)?;
        state.healthy()?;
        let next = state
            .used
            .checked_add(bytes)
            .ok_or(CpuBudgetError::Overflow)?;
        if next > self.0.limit {
            return Err(CpuBudgetError::Insufficient {
                used: state.used,
                requested: bytes,
                limit: self.0.limit,
            });
        }
        state.used = next;
        state.peak = state.peak.max(next);
        Ok(CpuReservation {
            budget: self.clone(),
            remaining: bytes,
        })
    }
    fn release(&self, bytes: usize) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        state.used -= bytes;
    }
    /// Reclaim only allocations atomically proven to have no external strong owner.
    /// Parent reclamation can release child Arcs, so repeat to a fixed point.
    /// Payload Drop runs outside the ledger lock; its charge stays live until Drop
    /// completes, including another thread reserving while a destructor is blocked.
    pub fn collect(&self) -> Result<(), CpuBudgetError> {
        loop {
            let retired = {
                let mut state = self.0.state.lock().map_err(|_| CpuBudgetError::Poisoned)?;
                if state.destructor_failed {
                    return Err(CpuBudgetError::DestructorPanicked);
                }
                let mut retired = Vec::new();
                state.allocations.retain(|_, allocation| {
                    if let Some(value) = allocation.keeper.take_last() {
                        retired.push((value, allocation.bytes));
                        false
                    } else {
                        true
                    }
                });
                retired
            };
            if retired.is_empty() {
                return Ok(());
            }
            let mut failed = false;
            for (value, bytes) in retired {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(value))).is_err() {
                    // Unknown cleanup outcome: retain this charge and refuse future
                    // admission. Finish catching each already claimed payload so
                    // a second destructor panic cannot escape during iterator Drop.
                    self.0
                        .state
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .destructor_failed = true;
                    failed = true;
                } else {
                    self.release(bytes);
                }
            }
            if failed {
                return Err(CpuBudgetError::DestructorPanicked);
            }
        }
    }
}
fn key<T: 'static>(value: &Arc<T>) -> (TypeId, usize) {
    (TypeId::of::<T>(), Arc::as_ptr(value) as usize)
}

/// Temporary phase admission. Failure/cancellation returns its uncommitted bytes.
pub struct CpuReservation {
    budget: CpuBudget,
    remaining: usize,
}
impl CpuReservation {
    /// Join two already admitted phases without releasing either charge. Only
    /// reservations from the same ledger may be joined.
    pub fn merge(&mut self, mut other: Self) -> Result<(), CpuBudgetError> {
        if !Arc::ptr_eq(&self.budget.0, &other.budget.0) {
            return Err(CpuBudgetError::AllocationChanged);
        }
        self.remaining = self
            .remaining
            .checked_add(other.remaining)
            .ok_or(CpuBudgetError::Overflow)?;
        other.remaining = 0;
        Ok(())
    }
    pub fn remaining(&self) -> usize {
        self.remaining
    }
    /// Atomic transfer: no release/reacquire gap and no double charge. Cloned
    /// leases share one allocation charge; independent derived copies need new leases.
    pub fn retain(&mut self, bytes: usize) -> Result<CpuLease, CpuBudgetError> {
        self.budget
            .0
            .state
            .lock()
            .map_err(|_| CpuBudgetError::Poisoned)?
            .healthy()?;
        if bytes > self.remaining {
            return Err(CpuBudgetError::ReservationTooSmall);
        }
        self.remaining -= bytes;
        Ok(CpuLease(Arc::new(LeaseInner {
            budget: self.budget.clone(),
            bytes,
        })))
    }
    pub fn own<T>(&mut self, value: T, bytes: usize) -> Result<CpuOwned<T>, CpuBudgetError> {
        let lease = self.retain(bytes)?;
        Ok(CpuOwned {
            value: ManuallyDrop::new(value),
            lease: ManuallyDrop::new(lease),
        })
    }
    /// Transfer to an immutable Arc allocation. Aliases charge once and need no new
    /// reservation. Bytes include this allocation's managed layout; shared child
    /// Arcs must be registered separately. Unsized Arcs require a sized Host owner.
    /// Registered T must not hold this budget strongly (which would create a cycle),
    /// mutate its layout, or be registered in another independent budget.
    pub fn bind_arc<T: Send + Sync + 'static>(
        &mut self,
        value: &Arc<T>,
        bytes: usize,
    ) -> Result<(), CpuBudgetError> {
        let mut state = self
            .budget
            .0
            .state
            .lock()
            .map_err(|_| CpuBudgetError::Poisoned)?;
        state.healthy()?;
        if let Some(existing) = state.allocations.get(&key(value)) {
            return if existing.bytes == bytes {
                Ok(())
            } else {
                Err(CpuBudgetError::AllocationChanged)
            };
        }
        if bytes > self.remaining {
            return Err(CpuBudgetError::ReservationTooSmall);
        }
        state.allocations.insert(
            key(value),
            Allocation {
                keeper: Box::new(TypedKeeper(Some(value.clone()))),
                bytes,
            },
        );
        self.remaining -= bytes;
        Ok(())
    }
}
impl Drop for CpuReservation {
    fn drop(&mut self) {
        self.budget.release(self.remaining);
    }
}
struct LeaseInner {
    budget: CpuBudget,
    bytes: usize,
}
impl Drop for LeaseInner {
    fn drop(&mut self) {
        self.budget.release(self.bytes);
    }
}
/// Retain with every escaped payload owner, including formal tracer/cache ownership.
/// This token alone is not proof of accounted allocation or a valid source snapshot.
#[derive(Clone)]
pub struct CpuLease(Arc<LeaseInner>);
impl CpuLease {
    pub fn bytes(&self) -> usize {
        self.0.bytes
    }
}
/// Drop destroys value and all its fields before releasing the lease. A panicking
/// destructor keeps the charge and stops future admission conservatively.
/// Arc<CpuOwned<T>> aliases share one charge. Never clone a payload Arc into a
/// longer-lived consumer without also retaining this owner or its lease there.
pub struct CpuOwned<T> {
    value: ManuallyDrop<T>,
    lease: ManuallyDrop<CpuLease>,
}
impl<T> CpuOwned<T> {
    pub fn belongs_to(&self, budget: &CpuBudget) -> bool {
        Arc::ptr_eq(&self.lease.0.budget.0, &budget.0)
    }
    pub fn lease(&self) -> CpuLease {
        (*self.lease).clone()
    }
    /// Replace a mutable owner's charge after admitted growth has completed.
    /// Retain the new charge before releasing the old one. On failure, destroy
    /// changed data before refunding its growth reservation.
    pub fn recharge(
        &mut self,
        phase: &mut CpuReservation,
        bytes: usize,
    ) -> Result<(), CpuBudgetError> {
        if !Arc::ptr_eq(&self.lease.0.budget.0, &phase.budget.0) {
            return Err(CpuBudgetError::AllocationChanged);
        }
        let lease = phase.retain(bytes)?;
        let mut old = std::mem::replace(&mut self.lease, ManuallyDrop::new(lease));
        // SAFETY: old was moved out once; the new lease is already installed.
        unsafe { ManuallyDrop::drop(&mut old) };
        Ok(())
    }
}
impl<T> Drop for CpuOwned<T> {
    fn drop(&mut self) {
        // SAFETY: neither field is dropped by Rust automatically. Value is dropped
        // once here, including its fields; the lease is released only afterwards.
        let destroyed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            ManuallyDrop::drop(&mut self.value);
        }));
        if destroyed.is_ok() {
            unsafe { ManuallyDrop::drop(&mut self.lease) };
        } else {
            // Unknown destructor outcome: keep the charge, stop future admission.
            self.lease
                .0
                .budget
                .0
                .state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .destructor_failed = true;
        }
    }
}
impl<T> Deref for CpuOwned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T> DerefMut for CpuOwned<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mutable_owner_recharges_after_growth_without_a_refund_gap() {
        let budget = CpuBudget::new(160);
        let mut initial = budget.reserve(64).unwrap();
        let mut data = initial.own(vec![0u8; 64], 64).unwrap();
        drop(initial);
        let mut growth = budget.reserve(96).unwrap();
        assert!(budget.reserve(1).is_err());
        *data = vec![0u8; 96];
        data.recharge(&mut growth, 96).unwrap();
        assert_eq!(budget.stats().unwrap().used, 96);
        assert_eq!(growth.remaining(), 0);
        let other = CpuBudget::new(96);
        assert!(data.recharge(&mut other.reserve(96).unwrap(), 96).is_err());
        assert_eq!(budget.stats().unwrap().used, 96);
        drop(data);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn owned_panicking_destructor_stops_admission_and_failed_own_drops_value() {
        struct Panicking;
        impl Drop for Panicking {
            fn drop(&mut self) {
                panic!("controlled owned Drop failure");
            }
        }
        let budget = CpuBudget::new(64);
        let mut phase = budget.reserve(64).unwrap();
        let data = phase.own(Panicking, 64).unwrap();
        drop(phase);
        drop(data);
        assert_eq!(budget.stats(), Err(CpuBudgetError::DestructorPanicked));
        assert!(matches!(
            budget.reserve(1),
            Err(CpuBudgetError::DestructorPanicked)
        ));
        assert_eq!(budget.0.state.lock().unwrap().used, 64);
        struct Marker(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Marker {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let healthy = CpuBudget::new(64);
        let mut phase = healthy.reserve(64).unwrap();
        assert!(phase.own(Marker(dropped.clone()), 65).is_err());
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(healthy.stats().unwrap().used, 64);
        drop(phase);
        assert_eq!(healthy.stats().unwrap().used, 0);
    }
    #[test]
    fn merging_admitted_phases_keeps_charge_and_rejects_another_ledger() {
        let budget = CpuBudget::new(100);
        let mut output = budget.reserve(40).unwrap();
        let phase = budget.reserve(60).unwrap();
        output.merge(phase).unwrap();
        assert_eq!(output.remaining(), 100);
        assert_eq!(budget.stats().unwrap().used, 100);
        let other = CpuBudget::new(100);
        assert!(output.merge(other.reserve(25).unwrap()).is_err());
        assert_eq!(other.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().used, 100);
        let owned = output.own(vec![1u8; 100], 100).unwrap();
        drop(output);
        assert_eq!(budget.stats().unwrap().used, 100);
        drop(owned);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn tracked_arc_aliases_and_queued_results_charge_once_without_lease_changes() {
        let budget = CpuBudget::new(64);
        let snapshot = Arc::new(vec![1u8; 64]);
        {
            let mut phase = budget.reserve(64).unwrap();
            phase.bind_arc(&snapshot, 64).unwrap();
        }
        let mut alias_phase = budget.reserve(0).unwrap();
        alias_phase.bind_arc(&snapshot.clone(), 64).unwrap();
        assert_eq!(alias_phase.remaining(), 0);
        assert_eq!(
            alias_phase.bind_arc(&snapshot, 63),
            Err(CpuBudgetError::AllocationChanged)
        );
        let (send, receive) = std::sync::mpsc::channel();
        send.send(snapshot).unwrap();
        assert_eq!(budget.stats().unwrap().used, 64);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 1);
        assert!(budget.reserve(1).is_err());
        drop(receive.recv().unwrap());
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn tracked_parent_and_child_reclaim_to_a_fixed_point() {
        struct Parent {
            _child: Arc<Vec<u8>>,
        }
        let budget = CpuBudget::new(64);
        let child = Arc::new(vec![0u8; 32]);
        let mut phase = budget.reserve(64).unwrap();
        phase.bind_arc(&child, 32).unwrap();
        let parent = Arc::new(Parent { _child: child });
        phase.bind_arc(&parent, 32).unwrap();
        drop(phase);
        assert_eq!(budget.stats().unwrap().used, 64);
        drop(parent);
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 0);
    }
    #[test]
    fn tracked_reclamation_keeps_charge_during_a_blocked_destructor() {
        struct SlowDrop {
            entered: std::sync::mpsc::Sender<()>,
            finish: std::sync::mpsc::Receiver<()>,
        }
        impl Drop for SlowDrop {
            fn drop(&mut self) {
                self.entered.send(()).unwrap();
                self.finish.recv().unwrap();
            }
        }
        let budget = CpuBudget::new(64);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (finish_tx, finish_rx) = std::sync::mpsc::channel();
        let data = Arc::new(Mutex::new(SlowDrop {
            entered: entered_tx,
            finish: finish_rx,
        }));
        let weak = Arc::downgrade(&data);
        let mut phase = budget.reserve(64).unwrap();
        phase.bind_arc(&data, 64).unwrap();
        drop(phase);
        drop(data);
        let collector = budget.clone();
        let worker = std::thread::spawn(move || collector.collect().unwrap());
        entered_rx.recv().unwrap();
        assert_eq!(weak.strong_count(), 0);
        assert_eq!(budget.stats().unwrap().used, 64);
        assert!(budget.reserve(1).is_err());
        finish_tx.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn tracked_destructor_can_reenter_without_deadlock_and_panics_stop_admission() {
        struct Reentrant {
            budget: std::sync::Weak<Inner>,
            reported: std::sync::mpsc::Sender<usize>,
        }
        impl Drop for Reentrant {
            fn drop(&mut self) {
                let budget = CpuBudget(self.budget.upgrade().unwrap());
                self.reported.send(budget.stats().unwrap().used).unwrap();
                assert!(budget.reserve(1).is_err());
            }
        }
        let budget = CpuBudget::new(64);
        let (reported, received) = std::sync::mpsc::channel();
        let data = Arc::new(Reentrant {
            budget: Arc::downgrade(&budget.0),
            reported,
        });
        let mut phase = budget.reserve(64).unwrap();
        phase.bind_arc(&data, 64).unwrap();
        drop(phase);
        drop(data);
        budget.collect().unwrap();
        assert_eq!(received.recv().unwrap(), 64);
        assert_eq!(budget.stats().unwrap().used, 0);

        struct Panicking;
        impl Drop for Panicking {
            fn drop(&mut self) {
                panic!("controlled destructor failure");
            }
        }
        let data = Arc::new(Panicking);
        let second = Arc::new(Panicking);
        let mut phase = budget.reserve(64).unwrap();
        phase.bind_arc(&data, 32).unwrap();
        phase.bind_arc(&second, 32).unwrap();
        drop(phase);
        drop(data);
        drop(second);
        assert_eq!(budget.collect(), Err(CpuBudgetError::DestructorPanicked));
        assert!(matches!(
            budget.reserve(0),
            Err(CpuBudgetError::DestructorPanicked)
        ));
        assert_eq!(budget.0.state.lock().unwrap().used, 64);
    }
    #[test]
    fn late_result_and_job_aliases_keep_one_charge_until_last_owner_drops() {
        let budget = CpuBudget::new(100);
        let scene = {
            let mut worker = budget.reserve(80).unwrap();
            Arc::new(worker.own([0u8; 64], 64).unwrap())
        };
        let job = scene.clone();
        assert_eq!(budget.stats().unwrap().used, 64);
        let (send, recv) = std::sync::mpsc::channel();
        send.send(scene).unwrap();
        drop(job);
        assert_eq!(budget.stats().unwrap().used, 64);
        assert!(budget.reserve(37).is_err());
        let accepted = recv.recv().unwrap();
        let alias = accepted.clone();
        drop(accepted);
        assert_eq!(budget.stats().unwrap().used, 64);
        drop(alias);
        assert_eq!(budget.stats().unwrap().used, 0);
        assert_eq!(budget.stats().unwrap().peak, 80);
    }
    #[test]
    fn failed_admission_and_cancel_return_only_temporary_space() {
        let budget = CpuBudget::new(120);
        let old = {
            let mut worker = budget.reserve(60).unwrap();
            worker.own(vec![1u8; 40], 40).unwrap()
        };
        let candidate = budget.reserve(80).unwrap();
        assert!(budget.reserve(1).is_err());
        drop(candidate);
        assert_eq!(budget.stats().unwrap().used, 40);
        assert_eq!(old[0], 1);
        let mut phase = budget.reserve(40).unwrap();
        assert!(matches!(
            phase.retain(41),
            Err(CpuBudgetError::ReservationTooSmall)
        ));
        assert_eq!(phase.remaining(), 40);
        drop(phase);
        drop(old);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn concurrent_phases_cannot_overbook() {
        let budget = CpuBudget::new(64);
        let first = budget.reserve(64).unwrap();
        let other = budget.clone();
        assert!(
            std::thread::spawn(move || other.reserve(1).is_err())
                .join()
                .unwrap()
        );
        drop(first);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn dropping_last_arc_refunds_only_after_payload_destructor_finishes() {
        struct SlowDrop {
            entered: std::sync::mpsc::Sender<()>,
            finish: std::sync::mpsc::Receiver<()>,
        }
        impl Drop for SlowDrop {
            fn drop(&mut self) {
                self.entered.send(()).unwrap();
                self.finish.recv().unwrap();
            }
        }
        let budget = CpuBudget::new(64);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (finish_tx, finish_rx) = std::sync::mpsc::channel();
        let owner = {
            let mut phase = budget.reserve(64).unwrap();
            Arc::new(
                phase
                    .own(
                        Mutex::new(SlowDrop {
                            entered: entered_tx,
                            finish: finish_rx,
                        }),
                        64,
                    )
                    .unwrap(),
            )
        };
        let weak = Arc::downgrade(&owner);
        let worker = std::thread::spawn(move || drop(owner));
        entered_rx.recv().unwrap();
        assert_eq!(weak.strong_count(), 0);
        assert_eq!(budget.stats().unwrap().used, 64);
        assert!(budget.reserve(1).is_err());
        finish_tx.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
