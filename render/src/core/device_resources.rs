//! Explicit owner of one wgpu Device/Queue and its resource accounting domain.
use super::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, ConsumerLease, DeviceBudget, DeviceBudgetLimits, FramePins,
    FrameSubmission, ResourceBudgetError, WeakConsumerLease,
};
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
};

mod cpu_metadata;
use cpu_metadata::SharedRegistrationDirectLayout;
pub use cpu_metadata::{
    DeviceRegistryCpuMetadata, RegistryCpuMetadataCoverageGaps, ScopedRegistryCpuMetadata,
    SharedRegistryCpuMetadata,
};
#[cfg(test)]
pub(crate) use cpu_metadata::{StaticOneServiceRegistryLayout, static_one_service_registry_layout};

#[cfg(not(target_arch = "wasm32"))]
type PoolEntry = dyn Any + Send + Sync;
#[cfg(target_arch = "wasm32")]
type PoolEntry = dyn Any;
#[cfg(not(target_arch = "wasm32"))]
pub trait DeviceResourceValue: Any + Send + Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Any + Send + Sync> DeviceResourceValue for T {}
#[cfg(target_arch = "wasm32")]
pub trait DeviceResourceValue: Any {}
#[cfg(target_arch = "wasm32")]
impl<T: Any> DeviceResourceValue for T {}

struct SharedRegistry {
    entries: Mutex<BTreeMap<TypeId, SharedRegistration>>,
}
struct SharedRegistration {
    erased: Box<PoolEntry>,
    // Metadata failure must not change the existing shared service creation contract.
    direct_layout: Result<SharedRegistrationDirectLayout, ResourceBudgetError>,
    is_initialized: fn(&PoolEntry) -> bool,
}
fn shared_is_initialized<T: DeviceResourceValue>(entry: &PoolEntry) -> bool {
    entry
        .downcast_ref::<Arc<OnceLock<Arc<T>>>>()
        .expect("typed device pool identity")
        .get()
        .is_some()
}
impl SharedRegistry {
    fn new() -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
        }
    }
    fn cell<T: DeviceResourceValue>(&self) -> Arc<OnceLock<Arc<T>>> {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .entry(TypeId::of::<T>())
            .or_insert_with(|| SharedRegistration {
                erased: Box::new(Arc::new(OnceLock::<Arc<T>>::new())),
                direct_layout: cpu_metadata::registration_layout::<T>(),
                is_initialized: shared_is_initialized::<T>,
            })
            .erased
            .downcast_ref::<Arc<OnceLock<Arc<T>>>>()
            .expect("typed device pool identity")
            .clone()
    }
    fn shared<T: DeviceResourceValue>(&self, create: impl FnOnce() -> T) -> Arc<T> {
        let cell = self.cell::<T>();
        cell.get_or_init(|| Arc::new(create())).clone()
    }
}

pub struct DeviceResources {
    pools: SharedRegistry,
    allocation_gate: Mutex<()>,
    consumers: Mutex<BTreeMap<String, WeakConsumerLease>>,
    instance: Arc<wgpu::Instance>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    budget: Arc<DeviceBudget>,
}
// Keep the concrete capture type shared by registration and static layout calculation.
fn device_lost_callback(
    budget: Arc<DeviceBudget>,
) -> impl Fn(wgpu::DeviceLostReason, String) + Send + 'static {
    move |_, _| {
        // This is terminal device loss, not a surface resize/reconfiguration.
        budget.invalidate();
    }
}
fn frame_submission_completion(receipt: FrameSubmission) -> impl FnOnce() + Send + 'static {
    move || {
        receipt.complete();
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(test)]
pub(crate) enum FrameSubmissionMetadataMissingBound {
    CallbackCountAndHistoricalTails,
    NativeActors,
    WgpuCallbackStorage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(test)]
pub(crate) struct FrameSubmissionCallbackCpuLayout {
    pub callback_box_bytes: u64,
    /// This value is inside the callback capture, never an additional charge.
    pub receipt_inline_bytes_included: u64,
    pub missing_bounds: [FrameSubmissionMetadataMissingBound; 3],
}
#[cfg(test)]
fn submission_callback_layout<F>(
    _: fn(FrameSubmission) -> F,
) -> Result<FrameSubmissionCallbackCpuLayout, ResourceBudgetError>
where
    F: FnOnce() + Send + 'static,
{
    Ok(FrameSubmissionCallbackCpuLayout {
        callback_box_bytes: u64::try_from(std::alloc::Layout::new::<F>().size())
            .map_err(|_| ResourceBudgetError::Overflow)?,
        receipt_inline_bytes_included: u64::try_from(std::mem::size_of::<FrameSubmission>())
            .map_err(|_| ResourceBudgetError::Overflow)?,
        missing_bounds: [
            FrameSubmissionMetadataMissingBound::CallbackCountAndHistoricalTails,
            FrameSubmissionMetadataMissingBound::NativeActors,
            FrameSubmissionMetadataMissingBound::WgpuCallbackStorage,
        ],
    })
}
impl DeviceResources {
    /// One concrete callback allocation only; no factory invocation. Its Ledger
    /// Arc referent remains owned by the existing Core ledger forecast.
    #[cfg(test)]
    pub(crate) fn static_frame_submission_callback_layout()
    -> Result<FrameSubmissionCallbackCpuLayout, ResourceBudgetError> {
        submission_callback_layout(frame_submission_completion)
    }
    /// Use a newly requested device here. Share this Arc for additional contexts/views; do not
    /// clone raw wgpu handles into a second owner and thereby manufacture a second budget.
    pub fn new(
        instance: Arc<wgpu::Instance>,
        device: wgpu::Device,
        queue: wgpu::Queue,
        limits: DeviceBudgetLimits,
    ) -> Arc<Self> {
        static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
        let generation = NEXT_GENERATION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .expect("device generation exhausted");
        let budget = Arc::new(DeviceBudget::new(generation, limits));
        let lost_budget = budget.clone();
        device.set_device_lost_callback(device_lost_callback(lost_budget));
        Arc::new(Self {
            pools: SharedRegistry::new(),
            allocation_gate: Mutex::new(()),
            consumers: Mutex::new(BTreeMap::new()),
            instance,
            device: Arc::new(device),
            queue: Arc::new(queue),
            budget,
        })
    }
    /// One typed service per device. Initializers run outside the registry lock and must not
    /// capture this domain in their returned value (that would create an ownership cycle).
    pub fn shared<T: DeviceResourceValue>(&self, create: impl FnOnce() -> T) -> Arc<T> {
        self.pools.shared(create)
    }
    /// Serialize cross-pool admission/eviction transactions after CPU validation. Never hold this
    /// during storage/asset decoding, polling the queue, or recursively starting a transaction.
    pub fn allocation_transaction(&self) -> AllocationTransaction<'_> {
        AllocationTransaction {
            owner: self,
            _guard: self
                .allocation_gate
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        }
    }
    /// Reopen/split views of a Scene reuse its live consumer, including work still pinned by
    /// submitted frames. The weak registry cannot keep closed scopes alive indefinitely.
    pub fn scoped_consumer(
        &self,
        scope: &str,
        kind: ConsumerKind,
        limits: ConsumerBudgetLimits,
    ) -> Result<ConsumerLease, ResourceBudgetError> {
        if !self.budget.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        if scope.is_empty() || scope.len() > 256 {
            return Err(ResourceBudgetError::LimitExceeded("consumer scope key"));
        }
        let mut consumers = self.consumers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(consumer) = consumers.get(scope).and_then(WeakConsumerLease::upgrade) {
            if consumer.stats().kind != kind
                || consumer.limits().max_working_set_bytes != limits.max_working_set_bytes
                || consumer.limits().max_resources != limits.max_resources
            {
                return Err(ResourceBudgetError::KeyConflict);
            }
            return Ok(consumer);
        }
        consumers.retain(|_, value| value.upgrade().is_some());
        let consumer = self.budget.register_consumer(kind, limits)?;
        consumers.insert(scope.to_owned(), consumer.downgrade());
        Ok(consumer)
    }
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }
    pub fn shared_device(&self) -> Arc<wgpu::Device> {
        self.device.clone()
    }
    pub fn budget(&self) -> &DeviceBudget {
        &self.budget
    }
    pub fn new_frame(&self) -> Result<FramePins, ResourceBudgetError> {
        FramePins::new(&self.budget)
    }
    /// Bind the pins to this submission, never to a process/device-global "next frame" list.
    /// The runtime must continue normal queue/device polling while completion callbacks remain.
    pub fn submit_tracked(
        &self,
        command: wgpu::CommandBuffer,
        pins: FramePins,
    ) -> Result<wgpu::SubmissionIndex, ResourceBudgetError> {
        self.allocation_transaction().submit_tracked(command, pins)
    }
    /// Bounded offscreen producers need one free tracked slot, not a globally idle device.
    pub fn has_submission_capacity(&self) -> bool {
        self.budget.is_valid()
            && self.budget.submitted_frame_count() < self.budget.limits().max_inflight_frames
    }
    pub fn has_pending_frames(&self) -> bool {
        self.budget.has_pending_frames()
    }
}

impl std::fmt::Debug for DeviceResources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceResources")
            .field("generation", &self.budget.generation())
            .field("budget", &self.budget.stats())
            .finish()
    }
}

/// A device-wide allocation/submission admission transaction. GPU completion may retire prior
/// frames concurrently, but other formal submissions cannot steal an already checked frame slot.
pub struct AllocationTransaction<'a> {
    owner: &'a DeviceResources,
    _guard: MutexGuard<'a, ()>,
}
impl AllocationTransaction<'_> {
    pub fn new_upload_frame(&self) -> Result<FramePins, ResourceBudgetError> {
        if self.owner.budget.submitted_frame_count()
            >= self.owner.budget.limits().max_inflight_frames
        {
            return Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded",
            ));
        }
        self.owner.new_frame()
    }
    pub fn submit_tracked(
        &self,
        command: wgpu::CommandBuffer,
        pins: FramePins,
    ) -> Result<wgpu::SubmissionIndex, ResourceBudgetError> {
        if !pins.belongs_to(&self.owner.budget) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if !self.owner.budget.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        let queued = pins.queued.clone();
        let receipt = pins.submit()?;
        let index = self.owner.queue.submit([command]);
        if let Some(queued) = queued {
            queued.store(true, std::sync::atomic::Ordering::Release);
        }
        self.owner
            .queue
            .on_submitted_work_done(frame_submission_completion(receipt));
        Ok(index)
    }
}

#[cfg(test)]
mod frame_completion_layout_tests {
    use super::*;
    #[test]
    fn actual_submission_factory_layout_and_completion_do_not_duplicate_the_ledger() {
        let budget = DeviceBudget::new(131, DeviceBudgetLimits::default());
        let receipt = FramePins::new(&budget).unwrap().submit().unwrap();
        let duplicate = receipt.clone();
        let callback = frame_submission_completion(receipt);
        let layout = DeviceResources::static_frame_submission_callback_layout().unwrap();
        assert_eq!(
            layout.callback_box_bytes,
            std::mem::size_of_val(&callback) as u64
        );
        assert_eq!(
            layout.receipt_inline_bytes_included,
            std::mem::size_of::<FrameSubmission>() as u64
        );
        assert_eq!(budget.submitted_frame_count(), 1);
        callback();
        assert_eq!(budget.submitted_frame_count(), 0);
        assert!(!duplicate.complete());
        assert_eq!(
            layout.missing_bounds,
            [
                FrameSubmissionMetadataMissingBound::CallbackCountAndHistoricalTails,
                FrameSubmissionMetadataMissingBound::NativeActors,
                FrameSubmissionMetadataMissingBound::WgpuCallbackStorage
            ]
        );
    }
    #[test]
    fn dropping_submission_callback_does_not_claim_gpu_completion() {
        let budget = DeviceBudget::new(137, DeviceBudgetLimits::default());
        let receipt = FramePins::new(&budget).unwrap().submit().unwrap();
        let duplicate = receipt.clone();
        drop(frame_submission_completion(receipt));
        assert_eq!(budget.submitted_frame_count(), 1);
        assert!(duplicate.complete());
        assert_eq!(budget.submitted_frame_count(), 0);
    }
}
