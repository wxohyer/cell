//! Logical device/consumer admission and explicit submission lifetimes. No GPU is allocated here.
//!
//! Hosts supply compatible content/representation keys and keep leases beside their allocations.
//! Physical bytes count each live key once; each consumer independently pays its full unique
//! working set, including preparations and submitted frames. Allocator/driver overhead is not
//! measured by this ledger. Actual allocation paths must opt in before claiming budget coverage.
//!
//! Submitted frame records intentionally retain their leases even if the completion handle is
//! dropped. `FrameSubmission::complete` or confirmed terminal device `invalidate` breaks that
//! retention. Never invalidate for ordinary surface resize/loss or use it as cache eviction.

use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard, Weak},
};

mod cpu_metadata;
#[cfg(test)]
mod peak_tests;
pub use cpu_metadata::{
    CpuMetadataCoverageGaps, CpuMetadataFootprint, CpuMetadataForecast,
    CpuMetadataForecastCoverage, CpuMetadataWorkloadLimits, DeviceBudgetCpuMetadata,
    FramePinsCpuMetadata, RetiringFrameCpuMetadata,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PhysicalKey {
    pub digest: [u8; 32],
    pub representation: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceClass {
    Geometry,
    Texture,
    Material,
    Instance,
    Effect,
    Gaussian,
    ViewTarget,
    Upload,
    Readback,
    PipelineAuxiliary,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceInfo {
    pub class: ResourceClass,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsumerKind {
    Scene,
    Asset,
    Thumbnail,
    Workbench,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConsumerId(u64);
impl ConsumerId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SubmissionId(u64);
impl SubmissionId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DeviceBudgetLimits {
    pub max_physical_bytes: u64,
    pub max_resources: usize,
    pub max_consumers: usize,
    pub max_inflight_frames: usize,
    pub max_frame_pins: usize,
}
impl Default for DeviceBudgetLimits {
    fn default() -> Self {
        Self {
            max_physical_bytes: 2 * 1024 * 1024 * 1024,
            max_resources: 65_536,
            max_consumers: 256,
            max_inflight_frames: 8,
            max_frame_pins: 65_536,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ConsumerBudgetLimits {
    pub max_working_set_bytes: u64,
    pub max_resources: usize,
}
impl Default for ConsumerBudgetLimits {
    fn default() -> Self {
        Self {
            max_working_set_bytes: 1024 * 1024 * 1024,
            max_resources: 32_768,
        }
    }
}

/// Coherent scalar observation from one ledger lock; no trees or retained owner.
/// This is not an admission permit and does not include pending/open CPU owners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceBudgetUsageSummary {
    pub physical_bytes: u64,
    pub submitted_frames: usize,
}

/// Lifetime high-water marks for this device ledger, updated at admitted mutations.
/// Each field has an independent maximum; the maxima need not occur together.
/// Physical bytes include reservations and all live keyed leases, counted once
/// per physical key. These are declared managed bytes, not driver/VRAM readings;
/// an opaque resource charged as zero has unknown backend bytes, not zero cost.
/// Rollback, completion, owner drops and invalidation never clear this history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceBudgetPeaks {
    pub physical_bytes: u64,
    pub reserved_bytes: u64,
    pub resident_bytes: u64,
    pub physical_resources: usize,
    pub submitted_frames: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceBudgetStats {
    pub generation: u64,
    pub valid: bool,
    pub physical_bytes: u64,
    pub reserved_bytes: u64,
    pub resident_bytes: u64,
    pub physical_resources: usize,
    pub consumers: usize,
    pub reservations: usize,
    pub submitted_frames: usize,
    /// Unique physical keys referenced by all currently submitted frame records.
    pub inflight_physical_bytes: u64,
    pub by_class: BTreeMap<ResourceClass, u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsumerBudgetStats {
    pub id: ConsumerId,
    pub kind: ConsumerKind,
    pub generation: u64,
    pub valid: bool,
    /// Unique consumer keys, including reservations and frame-only references.
    pub working_set_bytes: u64,
    pub resources: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceBudgetError {
    DeviceLost,
    WrongDomain,
    KeyConflict,
    DeviceBudgetExceeded,
    ConsumerBudgetExceeded,
    LimitExceeded(&'static str),
    Overflow,
    Busy,
    AlreadyCommitted,
}
impl fmt::Display for ResourceBudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DeviceLost => "device budget generation is invalid",
            Self::WrongDomain => "resource belongs to another device budget domain",
            Self::KeyConflict => "physical key has incompatible bytes or resource class",
            Self::DeviceBudgetExceeded => "device physical budget exceeded",
            Self::ConsumerBudgetExceeded => "consumer working-set budget exceeded",
            Self::LimitExceeded(name) => name,
            Self::Overflow => "resource budget arithmetic overflow",
            Self::Busy => "shared physical preparation is not ready or is retiring",
            Self::AlreadyCommitted => "resource reservation was already committed",
        })
    }
}
impl std::error::Error for ResourceBudgetError {}
type Result<T> = std::result::Result<T, ResourceBudgetError>;

#[derive(Clone)]
pub struct DeviceBudget {
    inner: Arc<Ledger>,
}
struct Ledger {
    generation: u64,
    limits: DeviceBudgetLimits,
    state: Mutex<State>,
}
struct State {
    valid: bool,
    next_id: u64,
    physical_bytes: u64,
    reserved_bytes: u64,
    resident_bytes: u64,
    peaks: DeviceBudgetPeaks,
    reservations: usize,
    physical: BTreeMap<PhysicalKey, PhysicalRecord>,
    consumers: BTreeMap<ConsumerId, ConsumerRecord>,
    frames: BTreeMap<SubmissionId, FrameRecord>,
    cpu_retiring: RetiringFrameCpuMetadata,
    cpu_metadata_overflow: bool,
}
impl State {
    /// Called under the original ledger lock only after a successful upward mutation.
    fn record_peaks(&mut self) {
        self.peaks.physical_bytes = self.peaks.physical_bytes.max(self.physical_bytes);
        self.peaks.reserved_bytes = self.peaks.reserved_bytes.max(self.reserved_bytes);
        self.peaks.resident_bytes = self.peaks.resident_bytes.max(self.resident_bytes);
        self.peaks.physical_resources = self.peaks.physical_resources.max(self.physical.len());
        self.peaks.submitted_frames = self.peaks.submitted_frames.max(self.frames.len());
    }
}
struct PhysicalRecord {
    serial: u64,
    allocation: Weak<PhysicalAllocation>,
    info: ResourceInfo,
    phase: Phase,
}
#[derive(Clone, Copy)]
enum Phase {
    Reserved { owner: Option<u64> },
    Resident,
}
struct ConsumerRecord {
    kind: ConsumerKind,
    limits: ConsumerBudgetLimits,
    bytes: u64,
    members: BTreeMap<PhysicalKey, Weak<ConsumerBinding>>,
}
struct PhysicalAllocation {
    inner: Arc<Ledger>,
    serial: u64,
    key: PhysicalKey,
    info: ResourceInfo,
}
struct ConsumerOwner {
    inner: Arc<Ledger>,
    id: ConsumerId,
}
struct ConsumerBinding {
    consumer: Arc<ConsumerOwner>,
    allocation: Arc<PhysicalAllocation>,
}

#[derive(Clone)]
pub struct ConsumerLease {
    owner: Arc<ConsumerOwner>,
}
/// A scope registry can recover the same consumer while views or submitted frames still own it,
/// without keeping a retired consumer slot alive itself. Upgrade does not imply device validity.
#[derive(Clone, Debug)]
pub struct WeakConsumerLease {
    owner: Weak<ConsumerOwner>,
}
impl WeakConsumerLease {
    pub fn upgrade(&self) -> Option<ConsumerLease> {
        self.owner.upgrade().map(|owner| ConsumerLease { owner })
    }
}
#[derive(Clone)]
pub struct PhysicalLease {
    allocation: Arc<PhysicalAllocation>,
}
#[derive(Clone)]
pub struct ResourceLease {
    binding: Arc<ConsumerBinding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocationState {
    Create,
    Waiting,
    Resident,
}

#[must_use = "uncommitted reservations roll back when dropped"]
pub struct Reservation {
    binding: Arc<ConsumerBinding>,
    ticket: u64,
    active: bool,
}

pub struct FramePins {
    // Created only for frames that produce reusable external images.
    pub(crate) queued: Option<Arc<std::sync::atomic::AtomicBool>>,
    inner: Arc<Ledger>,
    resources: BTreeMap<(ConsumerId, PhysicalKey), ResourceLease>,
    physical: BTreeMap<PhysicalKey, PhysicalLease>,
}
struct FrameRecord {
    resources: BTreeMap<(ConsumerId, PhysicalKey), ResourceLease>,
    physical: BTreeMap<PhysicalKey, PhysicalLease>,
}
enum RetiredFramePayload {
    One(FrameRecord),
    Many(BTreeMap<SubmissionId, FrameRecord>),
}
/// Real moved pin owners stay outside the ledger lock. Metadata is not released
/// until the trees and their strong leases have actually finished dropping.
struct RetiredFramePins {
    payload: Option<RetiredFramePayload>,
    inner: Arc<Ledger>,
    charge: Option<RetiringFrameCpuMetadata>,
}
impl RetiredFramePins {
    fn new(inner: Arc<Ledger>, state: &mut State, payload: RetiredFramePayload) -> Self {
        let charge = cpu_metadata::retirement_charge(&payload)
            .ok()
            .filter(|charge| {
                if let Some(total) = state.cpu_retiring.checked_add(*charge) {
                    state.cpu_retiring = total;
                    true
                } else {
                    false
                }
            });
        if charge.is_none() {
            // Accounting overflow must not stop original receipt cleanup or
            // change GPU admission; queries fail explicitly instead of undercounting.
            state.cpu_metadata_overflow = true;
        }
        Self {
            payload: Some(payload),
            inner,
            charge,
        }
    }
}
impl Drop for RetiredFramePins {
    fn drop(&mut self) {
        // Resource destructors can re-enter the same ledger. Never hold its lock here.
        drop(self.payload.take());
        if let Some(charge) = self.charge.take() {
            let mut state = lock(&self.inner.state);
            if let Some(total) = state.cpu_retiring.checked_sub(charge) {
                state.cpu_retiring = total;
            } else {
                state.cpu_metadata_overflow = true;
            }
        }
    }
}
/// Dropping this handle intentionally does not release submitted pins. The host binds complete()
/// to this submission's real GPU completion, or invalidates after confirmed terminal device loss.
#[derive(Clone)]
#[must_use = "bind explicit completion to this submitted frame"]
pub struct FrameSubmission {
    inner: Arc<Ledger>,
    id: SubmissionId,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn valid(state: &State) -> Result<()> {
    if state.valid {
        Ok(())
    } else {
        Err(ResourceBudgetError::DeviceLost)
    }
}
fn next_id(state: &mut State) -> Result<u64> {
    let id = state
        .next_id
        .checked_add(1)
        .ok_or(ResourceBudgetError::Overflow)?;
    state.next_id = id;
    Ok(id)
}

impl DeviceBudget {
    pub fn new(generation: u64, limits: DeviceBudgetLimits) -> Self {
        Self {
            inner: Arc::new(Ledger {
                generation,
                limits,
                state: Mutex::new(State {
                    valid: true,
                    next_id: 0,
                    physical_bytes: 0,
                    reserved_bytes: 0,
                    resident_bytes: 0,
                    peaks: DeviceBudgetPeaks::default(),
                    reservations: 0,
                    physical: BTreeMap::new(),
                    consumers: BTreeMap::new(),
                    frames: BTreeMap::new(),
                    cpu_retiring: RetiringFrameCpuMetadata::default(),
                    cpu_metadata_overflow: false,
                }),
            }),
        }
    }
    pub fn generation(&self) -> u64 {
        self.inner.generation
    }
    pub fn limits(&self) -> DeviceBudgetLimits {
        self.inner.limits
    }
    pub fn resource_info(&self, key: PhysicalKey) -> Option<ResourceInfo> {
        lock(&self.inner.state)
            .physical
            .get(&key)
            .map(|record| record.info)
    }
    pub fn is_valid(&self) -> bool {
        lock(&self.inner.state).valid
    }
    /// Observed submitted records only; excludes unsubmitted pins and explicit
    /// retiring owners. Does not allocate the temporary trees used by stats().
    /// This is not an admission reservation; submit still checks the limits.
    pub fn submitted_frame_count(&self) -> usize {
        lock(&self.inner.state).frames.len()
    }
    pub fn has_pending_frames(&self) -> bool {
        self.submitted_frame_count() != 0
    }
    pub fn owns_consumer(&self, lease: &ConsumerLease) -> bool {
        Arc::ptr_eq(&self.inner, &lease.owner.inner)
    }
    pub fn owns_physical(&self, lease: &PhysicalLease) -> bool {
        Arc::ptr_eq(&self.inner, &lease.allocation.inner)
    }
    pub fn owns_resource(&self, lease: &ResourceLease) -> bool {
        Arc::ptr_eq(&self.inner, &lease.binding.allocation.inner)
    }
    pub fn owns_frame(&self, frame: &FramePins) -> bool {
        frame.belongs_to(self)
    }

    pub fn register_consumer(
        &self,
        kind: ConsumerKind,
        limits: ConsumerBudgetLimits,
    ) -> Result<ConsumerLease> {
        let mut state = lock(&self.inner.state);
        valid(&state)?;
        if state.consumers.len() >= self.inner.limits.max_consumers {
            return Err(ResourceBudgetError::LimitExceeded(
                "device consumer count exceeded",
            ));
        }
        let id = ConsumerId(next_id(&mut state)?);
        let owner = Arc::new(ConsumerOwner {
            inner: self.inner.clone(),
            id,
        });
        state.consumers.insert(
            id,
            ConsumerRecord {
                kind,
                limits,
                bytes: 0,
                members: BTreeMap::new(),
            },
        );
        Ok(ConsumerLease { owner })
    }

    pub fn reserve(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        info: ResourceInfo,
    ) -> Result<Reservation> {
        if !self.owns_consumer(consumer) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        // Declare upgraded leases before the mutex guard: even early errors release the lock
        // before dropping a potentially last Arc whose destructor re-enters this ledger.
        let mut allocation_hold = None;
        let mut binding_hold = None;
        let mut state = lock(&self.inner.state);
        valid(&state)?;
        if let Some(record) = state.physical.get(&key) {
            if record.info != info {
                return Err(ResourceBudgetError::KeyConflict);
            }
            allocation_hold = Some(
                record
                    .allocation
                    .upgrade()
                    .ok_or(ResourceBudgetError::Busy)?,
            );
        }
        let record = state
            .consumers
            .get(&consumer.owner.id)
            .expect("live consumer record");
        if let Some(binding) = record.members.get(&key) {
            binding_hold = Some(binding.upgrade().ok_or(ResourceBudgetError::Busy)?);
        }
        let new_physical = allocation_hold.is_none();
        let new_member = binding_hold.is_none();
        let physical_bytes = state
            .physical_bytes
            .checked_add(if new_physical { info.bytes } else { 0 })
            .ok_or(ResourceBudgetError::Overflow)?;
        if physical_bytes > self.inner.limits.max_physical_bytes {
            return Err(ResourceBudgetError::DeviceBudgetExceeded);
        }
        if new_physical && state.physical.len() >= self.inner.limits.max_resources {
            return Err(ResourceBudgetError::LimitExceeded(
                "device resource count exceeded",
            ));
        }
        let consumer_bytes = record
            .bytes
            .checked_add(if new_member { info.bytes } else { 0 })
            .ok_or(ResourceBudgetError::Overflow)?;
        if consumer_bytes > record.limits.max_working_set_bytes {
            return Err(ResourceBudgetError::ConsumerBudgetExceeded);
        }
        if new_member && record.members.len() >= record.limits.max_resources {
            return Err(ResourceBudgetError::LimitExceeded(
                "consumer resource count exceeded",
            ));
        }
        let reservations = state
            .reservations
            .checked_add(1)
            .ok_or(ResourceBudgetError::Overflow)?;
        let ticket = next_id(&mut state)?;
        if new_physical {
            let allocation = Arc::new(PhysicalAllocation {
                inner: self.inner.clone(),
                serial: ticket,
                key,
                info,
            });
            state.physical.insert(
                key,
                PhysicalRecord {
                    serial: ticket,
                    allocation: Arc::downgrade(&allocation),
                    info,
                    phase: Phase::Reserved {
                        owner: Some(ticket),
                    },
                },
            );
            state.physical_bytes = physical_bytes;
            state.reserved_bytes += info.bytes;
            state.record_peaks();
            allocation_hold = Some(allocation);
        }
        if new_member {
            let binding = Arc::new(ConsumerBinding {
                consumer: consumer.owner.clone(),
                allocation: allocation_hold.as_ref().unwrap().clone(),
            });
            let record = state.consumers.get_mut(&consumer.owner.id).unwrap();
            record.bytes = consumer_bytes;
            record.members.insert(key, Arc::downgrade(&binding));
            binding_hold = Some(binding);
        }
        state.reservations = reservations;
        Ok(Reservation {
            binding: binding_hold.take().unwrap(),
            ticket,
            active: true,
        })
    }

    /// Read only the two report counters under the same lock. No class/pin
    /// collection is constructed, and no lease or capacity is acquired.
    pub fn usage_summary(&self) -> DeviceBudgetUsageSummary {
        let state = lock(&self.inner.state);
        DeviceBudgetUsageSummary {
            physical_bytes: state.physical_bytes,
            submitted_frames: state.frames.len(),
        }
    }

    /// Copy the mutation-recorded maxima under one lock, without containers,
    /// owner retention, clocks or GPU queries. This is not an admission permit.
    /// The platform mutex may initialize private storage on its first lock;
    /// this method does not add a query allocation or change that runtime behavior.
    pub fn peaks(&self) -> DeviceBudgetPeaks {
        lock(&self.inner.state).peaks
    }

    pub fn stats(&self) -> DeviceBudgetStats {
        let state = lock(&self.inner.state);
        let mut by_class = BTreeMap::new();
        for record in state.physical.values() {
            *by_class.entry(record.info.class).or_insert(0) += record.info.bytes;
        }
        let mut keys = BTreeMap::new();
        for frame in state.frames.values() {
            for lease in frame.resources.values() {
                keys.insert(lease.key(), lease.info().bytes);
            }
            for lease in frame.physical.values() {
                keys.insert(lease.key(), lease.info().bytes);
            }
        }
        DeviceBudgetStats {
            generation: self.generation(),
            valid: state.valid,
            physical_bytes: state.physical_bytes,
            reserved_bytes: state.reserved_bytes,
            resident_bytes: state.resident_bytes,
            physical_resources: state.physical.len(),
            consumers: state.consumers.len(),
            reservations: state.reservations,
            submitted_frames: state.frames.len(),
            inflight_physical_bytes: keys.values().sum(),
            by_class,
        }
    }

    /// Only for confirmed terminal device loss/destruction. Business/pool leases remain charged
    /// until released. Submitted pins may retire because that device can no longer execute them.
    pub fn invalidate(&self) {
        let retired = {
            let mut state = lock(&self.inner.state);
            state.valid = false;
            let frames = std::mem::take(&mut state.frames);
            RetiredFramePins::new(
                self.inner.clone(),
                &mut state,
                RetiredFramePayload::Many(frames),
            )
        };
        drop(retired);
    }
}

impl ConsumerLease {
    pub fn downgrade(&self) -> WeakConsumerLease {
        WeakConsumerLease {
            owner: Arc::downgrade(&self.owner),
        }
    }
    pub fn id(&self) -> ConsumerId {
        self.owner.id
    }
    pub fn generation(&self) -> u64 {
        self.owner.inner.generation
    }
    pub fn is_valid(&self) -> bool {
        lock(&self.owner.inner.state).valid
    }
    pub fn limits(&self) -> ConsumerBudgetLimits {
        lock(&self.owner.inner.state)
            .consumers
            .get(&self.owner.id)
            .expect("live consumer record")
            .limits
    }
    pub fn contains_resource(&self, key: PhysicalKey) -> bool {
        lock(&self.owner.inner.state)
            .consumers
            .get(&self.owner.id)
            .is_some_and(|record| record.members.contains_key(&key))
    }
    pub fn stats(&self) -> ConsumerBudgetStats {
        let state = lock(&self.owner.inner.state);
        let record = state
            .consumers
            .get(&self.owner.id)
            .expect("live consumer record");
        ConsumerBudgetStats {
            id: self.id(),
            kind: record.kind,
            generation: self.generation(),
            valid: state.valid,
            working_set_bytes: record.bytes,
            resources: record.members.len(),
        }
    }
}

impl PhysicalLease {
    pub fn key(&self) -> PhysicalKey {
        self.allocation.key
    }
    pub fn info(&self) -> ResourceInfo {
        self.allocation.info
    }
    pub fn generation(&self) -> u64 {
        self.allocation.inner.generation
    }
    pub fn is_valid(&self) -> bool {
        lock(&self.allocation.inner.state).valid
    }
    /// True only when no consumer, frame, reservation or other physical lease retains this
    /// allocation. A GPU pool must also check its resource Arc before evicting the actual object.
    pub fn is_exclusive(&self) -> bool {
        Arc::strong_count(&self.allocation) == 1
    }
}

impl ResourceLease {
    pub fn key(&self) -> PhysicalKey {
        self.binding.allocation.key
    }
    pub fn info(&self) -> ResourceInfo {
        self.binding.allocation.info
    }
    pub fn consumer_id(&self) -> ConsumerId {
        self.binding.consumer.id
    }
    pub fn generation(&self) -> u64 {
        self.binding.allocation.inner.generation
    }
    pub fn is_valid(&self) -> bool {
        lock(&self.binding.allocation.inner.state).valid
    }
    /// A pool may retain this lease after the consumer's own working set has been released.
    pub fn physical(&self) -> PhysicalLease {
        PhysicalLease {
            allocation: self.binding.allocation.clone(),
        }
    }
}

impl Reservation {
    pub(crate) fn consumer_id(&self) -> ConsumerId {
        self.binding.consumer.id
    }
    pub fn belongs_to(&self, budget: &DeviceBudget) -> bool {
        Arc::ptr_eq(&self.binding.allocation.inner, &budget.inner)
    }
    pub fn key(&self) -> PhysicalKey {
        self.binding.allocation.key
    }
    pub fn info(&self) -> ResourceInfo {
        self.binding.allocation.info
    }
    /// Claims creation if a previous producer dropped its reservation. Only Create may allocate;
    /// Waiting must await the host pool's producer, rather than allocate an uncharged duplicate.
    pub fn allocation_state(&self) -> Result<AllocationState> {
        let mut state = lock(&self.binding.allocation.inner.state);
        valid(&state)?;
        let record = state
            .physical
            .get_mut(&self.key())
            .expect("reserved physical record");
        match &mut record.phase {
            Phase::Resident => Ok(AllocationState::Resident),
            Phase::Reserved { owner } => {
                if owner.is_none() {
                    *owner = Some(self.ticket);
                }
                Ok(if *owner == Some(self.ticket) {
                    AllocationState::Create
                } else {
                    AllocationState::Waiting
                })
            }
        }
    }
    /// A waiting non-owner cannot publish before the shared allocation is committed. An error
    /// consumes and rolls back this reservation, without affecting any other consumer.
    pub fn commit(mut self) -> Result<ResourceLease> {
        self.try_commit()
    }
    /// On error, keep the reservation active so an already-created GPU candidate can be
    /// destroyed before its physical charge is released. Successful commits are single-use.
    pub fn try_commit(&mut self) -> Result<ResourceLease> {
        if !self.active {
            return Err(ResourceBudgetError::AlreadyCommitted);
        }
        {
            let mut state = lock(&self.binding.allocation.inner.state);
            valid(&state)?;
            let record = state
                .physical
                .get_mut(&self.key())
                .expect("reserved physical record");
            let becoming_resident = match record.phase {
                Phase::Resident => false,
                Phase::Reserved { owner } if owner == Some(self.ticket) => {
                    record.phase = Phase::Resident;
                    true
                }
                Phase::Reserved { .. } => return Err(ResourceBudgetError::Busy),
            };
            if becoming_resident {
                state.reserved_bytes -= self.info().bytes;
                state.resident_bytes += self.info().bytes;
                state.record_peaks();
            }
            state.reservations -= 1;
            self.active = false;
        }
        Ok(ResourceLease {
            binding: self.binding.clone(),
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if self.active {
            let mut state = lock(&self.binding.allocation.inner.state);
            state.reservations -= 1;
            if let Some(record) = state.physical.get_mut(&self.key())
                && let Phase::Reserved { owner } = &mut record.phase
                && *owner == Some(self.ticket)
            {
                *owner = None;
            }
        }
        // The binding field is released after this destructor's mutex guard is gone.
    }
}

impl Drop for ConsumerBinding {
    fn drop(&mut self) {
        let mut state = lock(&self.consumer.inner.state);
        if let Some(consumer) = state.consumers.get_mut(&self.consumer.id) {
            let key = self.allocation.key;
            if consumer
                .members
                .get(&key)
                .is_some_and(|binding| std::ptr::eq(binding.as_ptr(), self))
            {
                consumer.members.remove(&key);
                consumer.bytes -= self.allocation.info.bytes;
            }
        }
    }
}
impl Drop for ConsumerOwner {
    fn drop(&mut self) {
        let mut state = lock(&self.inner.state);
        if let Some(consumer) = state.consumers.remove(&self.id) {
            debug_assert!(consumer.members.is_empty());
        }
    }
}
impl Drop for PhysicalAllocation {
    fn drop(&mut self) {
        let mut state = lock(&self.inner.state);
        if state
            .physical
            .get(&self.key)
            .is_some_and(|record| record.serial == self.serial)
        {
            let record = state.physical.remove(&self.key).unwrap();
            state.physical_bytes -= self.info.bytes;
            match record.phase {
                Phase::Reserved { .. } => state.reserved_bytes -= self.info.bytes,
                Phase::Resident => state.resident_bytes -= self.info.bytes,
            }
        }
    }
}

impl FramePins {
    pub fn new(budget: &DeviceBudget) -> Result<Self> {
        valid(&lock(&budget.inner.state))?;
        Ok(Self {
            inner: budget.inner.clone(),
            queued: None,
            resources: BTreeMap::new(),
            physical: BTreeMap::new(),
        })
    }
    pub fn belongs_to(&self, budget: &DeviceBudget) -> bool {
        Arc::ptr_eq(&self.inner, &budget.inner)
    }
    pub fn generation(&self) -> u64 {
        self.inner.generation
    }
    fn admit_pin(&self, same_domain: bool, already_present: bool) -> Result<()> {
        if !same_domain {
            return Err(ResourceBudgetError::WrongDomain);
        }
        valid(&lock(&self.inner.state))?;
        if !already_present
            && self.resources.len() + self.physical.len() >= self.inner.limits.max_frame_pins
        {
            return Err(ResourceBudgetError::LimitExceeded(
                "frame resource pin count exceeded",
            ));
        }
        Ok(())
    }
    pub fn retain_resource(&mut self, lease: &ResourceLease) -> Result<()> {
        let key = (lease.consumer_id(), lease.key());
        self.admit_pin(
            Arc::ptr_eq(&self.inner, &lease.binding.allocation.inner),
            self.resources.contains_key(&key),
        )?;
        self.resources.entry(key).or_insert_with(|| lease.clone());
        Ok(())
    }
    /// Add an optional pass's entire working set or leave the frame unchanged.
    pub(crate) fn retain_resources(&mut self, leases: &[&ResourceLease]) -> Result<()> {
        if leases
            .iter()
            .any(|lease| !Arc::ptr_eq(&self.inner, &lease.binding.allocation.inner))
        {
            return Err(ResourceBudgetError::WrongDomain);
        }
        valid(&lock(&self.inner.state))?;
        let key = |lease: &ResourceLease| (lease.consumer_id(), lease.key());
        let additional = leases
            .iter()
            .enumerate()
            .filter(|(index, lease)| {
                let candidate = key(lease);
                !self.resources.contains_key(&candidate)
                    && leases[..*index].iter().all(|prior| key(prior) != candidate)
            })
            .count();
        if self.resources.len() + self.physical.len() + additional
            > self.inner.limits.max_frame_pins
        {
            return Err(ResourceBudgetError::LimitExceeded(
                "frame resource pin count exceeded",
            ));
        }
        for &lease in leases {
            self.resources
                .entry(key(lease))
                .or_insert_with(|| lease.clone());
        }
        Ok(())
    }
    pub fn retain_physical(&mut self, lease: &PhysicalLease) -> Result<()> {
        self.admit_pin(
            Arc::ptr_eq(&self.inner, &lease.allocation.inner),
            self.physical.contains_key(&lease.key()),
        )?;
        self.physical
            .entry(lease.key())
            .or_insert_with(|| lease.clone());
        Ok(())
    }
    pub fn submit(mut self) -> Result<FrameSubmission> {
        let mut state = lock(&self.inner.state);
        valid(&state)?;
        if state.frames.len() >= self.inner.limits.max_inflight_frames {
            return Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded",
            ));
        }
        let id = SubmissionId(next_id(&mut state)?);
        state.frames.insert(
            id,
            FrameRecord {
                resources: std::mem::take(&mut self.resources),
                physical: std::mem::take(&mut self.physical),
            },
        );
        state.record_peaks();
        Ok(FrameSubmission {
            inner: self.inner.clone(),
            id,
        })
    }
}

impl FrameSubmission {
    pub fn id(&self) -> SubmissionId {
        self.id
    }
    pub fn generation(&self) -> u64 {
        self.inner.generation
    }
    pub fn belongs_to(&self, budget: &DeviceBudget) -> bool {
        Arc::ptr_eq(&self.inner, &budget.inner)
    }
    pub fn complete(self) -> bool {
        let retired = self.take_retired();
        let completed = retired.is_some();
        drop(retired);
        completed
    }
    fn take_retired(self) -> Option<RetiredFramePins> {
        let mut state = lock(&self.inner.state);
        let frame = state.frames.remove(&self.id)?;
        Some(RetiredFramePins::new(
            self.inner.clone(),
            &mut state,
            RetiredFramePayload::One(frame),
        ))
    }
}

impl fmt::Debug for DeviceBudget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DeviceBudget").field(&self.stats()).finish()
    }
}
impl fmt::Debug for ConsumerLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ConsumerLease").field(&self.stats()).finish()
    }
}
impl fmt::Debug for PhysicalLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhysicalLease")
            .field("key", &self.key())
            .field("info", &self.info())
            .finish()
    }
}
impl fmt::Debug for ResourceLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceLease")
            .field("consumer", &self.consumer_id())
            .field("key", &self.key())
            .field("info", &self.info())
            .finish()
    }
}
impl fmt::Debug for Reservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reservation")
            .field("key", &self.key())
            .field("info", &self.info())
            .finish()
    }
}
impl fmt::Debug for FramePins {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FramePins")
            .field("generation", &self.generation())
            .field("resources", &self.resources.len())
            .field("physical", &self.physical.len())
            .finish()
    }
}
impl fmt::Debug for FrameSubmission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameSubmission")
            .field("generation", &self.generation())
            .field("id", &self.id)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: u8) -> PhysicalKey {
        PhysicalKey {
            digest: [id; 32],
            representation: [1; 32],
        }
    }
    fn info(bytes: u64) -> ResourceInfo {
        ResourceInfo {
            class: ResourceClass::Texture,
            bytes,
        }
    }
    fn device(bytes: u64) -> DeviceBudget {
        DeviceBudget::new(
            7,
            DeviceBudgetLimits {
                max_physical_bytes: bytes,
                max_resources: 8,
                max_consumers: 8,
                max_inflight_frames: 4,
                max_frame_pins: 16,
            },
        )
    }
    fn consumer(budget: &DeviceBudget, bytes: u64) -> ConsumerLease {
        budget
            .register_consumer(
                ConsumerKind::Scene,
                ConsumerBudgetLimits {
                    max_working_set_bytes: bytes,
                    max_resources: 8,
                },
            )
            .unwrap()
    }
    fn resource(
        budget: &DeviceBudget,
        consumer: &ConsumerLease,
        id: u8,
        bytes: u64,
    ) -> ResourceLease {
        budget
            .reserve(consumer, key(id), info(bytes))
            .unwrap()
            .commit()
            .unwrap()
    }

    #[test]
    fn optional_pass_pins_are_atomic_and_deduplicate_bindings() {
        let budget = DeviceBudget::new(
            7,
            DeviceBudgetLimits {
                max_frame_pins: 2,
                ..Default::default()
            },
        );
        let owner = consumer(&budget, 8);
        let required = resource(&budget, &owner, 1, 1);
        let binding = resource(&budget, &owner, 1, 1);
        let optional_a = resource(&budget, &owner, 2, 1);
        let optional_b = resource(&budget, &owner, 3, 1);
        let mut pins = FramePins::new(&budget).unwrap();
        pins.retain_resource(&required).unwrap();
        assert_eq!(
            pins.retain_resources(&[&binding, &optional_a, &optional_b]),
            Err(ResourceBudgetError::LimitExceeded(
                "frame resource pin count exceeded"
            ))
        );
        assert_eq!(pins.resources.len(), 1);
        pins.retain_resources(&[&binding, &optional_b, &optional_b])
            .unwrap();
        assert_eq!(pins.resources.len(), 2);
    }

    #[test]
    fn usage_summary_follows_original_ledger_and_retirement_without_stats_trees() {
        let budget = device(8);
        let owner = consumer(&budget, 8);
        let value = resource(&budget, &owner, 1, 4);
        let check = |physical_bytes, submitted_frames| {
            let summary = budget.usage_summary();
            assert_eq!(
                summary,
                DeviceBudgetUsageSummary {
                    physical_bytes,
                    submitted_frames
                }
            );
            let full = budget.stats();
            assert_eq!(summary.physical_bytes, full.physical_bytes);
            assert_eq!(summary.submitted_frames, full.submitted_frames);
        };
        check(4, 0);
        let mut pins = FramePins::new(&budget).unwrap();
        pins.retain_resource(&value).unwrap();
        check(4, 0);
        let receipt = pins.submit().unwrap();
        drop(value);
        check(4, 1);
        let retired = receipt.clone().take_retired().unwrap();
        check(4, 0); // removed record still owns actual retiring physical pins
        drop(retired);
        check(0, 0);
        budget.invalidate();
        check(0, 0);
        assert!(!receipt.complete());
    }
    #[test]
    fn narrow_frame_counters_follow_real_submission_completion_and_retirement() {
        let budget = device(8);
        let owner = consumer(&budget, 8);
        let value = resource(&budget, &owner, 1, 4);
        let check = |expected| {
            assert_eq!(budget.submitted_frame_count(), expected);
            assert_eq!(budget.has_pending_frames(), expected != 0);
            assert_eq!(budget.stats().submitted_frames, expected);
        };
        check(0);
        let mut open = FramePins::new(&budget).unwrap();
        open.retain_resource(&value).unwrap();
        check(0);
        let first = open.submit().unwrap();
        let first_duplicate = first.clone();
        check(1);
        let second = FramePins::new(&budget).unwrap().submit().unwrap();
        check(2);
        // A removed record is no longer submitted, while its real retiring
        // pins and physical owners can still be held outside the lock.
        let retired = first.take_retired().unwrap();
        check(1);
        assert_eq!(budget.cpu_metadata().unwrap().retiring.frames, 1);
        assert!(!first_duplicate.complete());
        check(1);
        drop(retired);
        assert_eq!(budget.cpu_metadata().unwrap().retiring.frames, 0);
        let second_duplicate = second.clone();
        assert!(second.complete());
        check(0);
        assert!(!second_duplicate.complete());
        check(0);
        let pending = FramePins::new(&budget).unwrap().submit().unwrap();
        check(1);
        budget.invalidate();
        check(0);
        assert!(!budget.is_valid());
        assert!(!pending.complete());
        check(0);
    }
    #[test]
    fn narrow_count_does_not_reserve_or_relax_frame_admission() {
        let budget = DeviceBudget::new(
            107,
            DeviceBudgetLimits {
                max_inflight_frames: 1,
                ..DeviceBudgetLimits::default()
            },
        );
        let first = FramePins::new(&budget).unwrap().submit().unwrap();
        assert_eq!(budget.submitted_frame_count(), 1);
        // Creating/opening an encoder's pins is distinct from actual submit.
        let second = FramePins::new(&budget).unwrap();
        assert_eq!(budget.submitted_frame_count(), 1);
        assert!(matches!(
            second.submit(),
            Err(ResourceBudgetError::LimitExceeded(_))
        ));
        assert_eq!(
            budget.submitted_frame_count(),
            budget.stats().submitted_frames
        );
        assert_eq!(budget.submitted_frame_count(), 1);
        assert!(first.complete());
        assert!(!budget.has_pending_frames());
    }
    #[test]
    fn same_key_is_physical_once_but_each_consumer_pays_its_full_unique_working_set() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let b = consumer(&budget, 8);
        let one = resource(&budget, &a, 1, 4);
        let duplicate = resource(&budget, &a, 1, 4);
        let other = resource(&budget, &b, 1, 4);
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(budget.stats().resident_bytes, 4);
        assert_eq!(budget.stats().physical_resources, 1);
        assert_eq!(a.stats().working_set_bytes, 4);
        assert_eq!(a.stats().resources, 1);
        assert_eq!(b.stats().working_set_bytes, 4);
        drop(one);
        assert_eq!(a.stats().working_set_bytes, 4);
        drop(duplicate);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(budget.stats().physical_bytes, 4);
        drop(other);
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(b.stats().working_set_bytes, 0);
    }

    #[test]
    fn pool_only_physical_lease_keeps_device_charge_without_holding_a_scene_charge() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let initial = resource(&budget, &a, 1, 4);
        let pool = initial.physical();
        drop(initial);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(budget.stats().physical_bytes, 4);
        let b = consumer(&budget, 3);
        let before = budget.stats();
        assert_eq!(
            budget.reserve(&b, key(1), info(4)).unwrap_err(),
            ResourceBudgetError::ConsumerBudgetExceeded
        );
        assert_eq!(
            budget.stats(),
            before,
            "physical reuse does not bypass the consumer budget"
        );
        let again = budget.reserve(&a, key(1), info(4)).unwrap();
        assert_eq!(again.allocation_state().unwrap(), AllocationState::Resident);
        drop(again.commit().unwrap());
        assert_eq!(budget.stats().physical_bytes, 4);
        drop(pool);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn shared_reservations_wait_for_one_creator_and_reclaim_creation_after_owner_drop() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let b = consumer(&budget, 8);
        let first = budget.reserve(&a, key(1), info(4)).unwrap();
        let follower = budget.reserve(&b, key(1), info(4)).unwrap();
        assert_eq!(first.allocation_state().unwrap(), AllocationState::Create);
        assert_eq!(
            follower.allocation_state().unwrap(),
            AllocationState::Waiting
        );
        assert_eq!(budget.stats().reserved_bytes, 4);
        assert_eq!(budget.stats().reservations, 2);
        assert_eq!(a.stats().working_set_bytes, 4);
        assert_eq!(b.stats().working_set_bytes, 4);
        drop(first);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(budget.stats().reserved_bytes, 4);
        assert_eq!(
            follower.allocation_state().unwrap(),
            AllocationState::Create
        );
        let accepted = follower.commit().unwrap();
        assert_eq!(budget.stats().reserved_bytes, 0);
        assert_eq!(budget.stats().resident_bytes, 4);
        assert_eq!(budget.stats().reservations, 0);
        drop(accepted);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn premature_shared_commit_rolls_back_only_that_reservation() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let b = consumer(&budget, 8);
        let first = budget.reserve(&a, key(1), info(4)).unwrap();
        let follower = budget.reserve(&b, key(1), info(4)).unwrap();
        assert_eq!(follower.commit().unwrap_err(), ResourceBudgetError::Busy);
        assert_eq!(budget.stats().reserved_bytes, 4);
        assert_eq!(budget.stats().reservations, 1);
        assert_eq!(b.stats().working_set_bytes, 0);
        let accepted = first.commit().unwrap();
        let follower = resource(&budget, &b, 1, 4);
        assert_eq!(budget.stats().resident_bytes, 4);
        drop(accepted);
        drop(follower);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn old_new_and_concurrent_preparations_are_admitted_against_the_same_peak() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let old = resource(&budget, &a, 1, 4);
        let new = budget.reserve(&a, key(2), info(4)).unwrap();
        let before = budget.stats();
        assert_eq!(before.physical_bytes, 8);
        assert_eq!(before.resident_bytes, 4);
        assert_eq!(before.reserved_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 8);
        assert_eq!(
            budget.reserve(&a, key(3), info(1)).unwrap_err(),
            ResourceBudgetError::DeviceBudgetExceeded
        );
        assert_eq!(budget.stats(), before);
        drop(new);
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 4);
        let replacement = resource(&budget, &a, 2, 4);
        drop(old);
        assert_eq!(budget.stats().physical_bytes, 4);
        drop(replacement);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn consumer_limits_reject_new_physical_allocations_atomically_and_detect_key_conflicts() {
        let budget = device(32);
        let a = consumer(&budget, 4);
        let old = resource(&budget, &a, 1, 4);
        let before = budget.stats();
        assert_eq!(
            budget.reserve(&a, key(2), info(1)).unwrap_err(),
            ResourceBudgetError::ConsumerBudgetExceeded
        );
        assert_eq!(budget.stats(), before);
        for changed in [
            info(5),
            ResourceInfo {
                class: ResourceClass::Geometry,
                bytes: 4,
            },
        ] {
            assert_eq!(
                budget.reserve(&a, key(1), changed).unwrap_err(),
                ResourceBudgetError::KeyConflict
            );
            assert_eq!(budget.stats(), before);
        }
        let b = consumer(&budget, 8);
        let mut distinct = key(1);
        distinct.representation = [2; 32];
        let compatible_elsewhere = budget
            .reserve(&b, distinct, info(4))
            .unwrap()
            .commit()
            .unwrap();
        assert_eq!(budget.stats().physical_resources, 2);
        drop(old);
        drop(compatible_elsewhere);
    }

    #[test]
    fn explicit_frames_keep_both_consumer_and_physical_leases_until_their_own_completion() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let value = resource(&budget, &a, 1, 4);
        let mut first = FramePins::new(&budget).unwrap();
        let mut second = FramePins::new(&budget).unwrap();
        first.retain_resource(&value).unwrap();
        first.retain_resource(&value).unwrap();
        second.retain_resource(&value).unwrap();
        let first = first.submit().unwrap();
        let second = second.submit().unwrap();
        let duplicate_receipt = second.clone();
        drop(value);
        assert_eq!(budget.stats().submitted_frames, 2);
        assert_eq!(budget.stats().inflight_physical_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 4);
        assert!(first.complete());
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 4);
        assert!(second.complete());
        assert!(!duplicate_receipt.complete());
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(a.stats().working_set_bytes, 0);
    }

    #[test]
    fn dropping_receipt_does_not_early_retire_and_terminal_invalidation_breaks_retention() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let value = resource(&budget, &a, 1, 4);
        let mut pins = FramePins::new(&budget).unwrap();
        pins.retain_resource(&value).unwrap();
        drop(pins.submit().unwrap());
        drop(value);
        drop(a);
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(budget.stats().consumers, 1);
        assert_eq!(budget.stats().submitted_frames, 1);
        budget.invalidate();
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(budget.stats().consumers, 0);
        assert_eq!(budget.stats().submitted_frames, 0);
        assert!(!budget.is_valid());
    }

    #[test]
    fn unsubmitted_frame_drop_and_rejected_submission_release_only_their_own_pins() {
        let budget = DeviceBudget::new(
            8,
            DeviceBudgetLimits {
                max_inflight_frames: 1,
                max_frame_pins: 1,
                ..device(16).inner.limits
            },
        );
        let a = consumer(&budget, 16);
        let value = resource(&budget, &a, 1, 4);
        let other = resource(&budget, &a, 2, 4);
        let mut first = FramePins::new(&budget).unwrap();
        first.retain_resource(&value).unwrap();
        first.retain_resource(&value).unwrap();
        assert!(matches!(
            first.retain_resource(&other),
            Err(ResourceBudgetError::LimitExceeded(_))
        ));
        let first = first.submit().unwrap();
        let mut rejected = FramePins::new(&budget).unwrap();
        rejected.retain_resource(&other).unwrap();
        assert!(matches!(
            rejected.submit(),
            Err(ResourceBudgetError::LimitExceeded(_))
        ));
        drop(other);
        drop(value);
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 4);
        assert!(first.complete());
        assert_eq!(budget.stats().physical_bytes, 0);
        let another = resource(&budget, &a, 3, 4);
        let mut unsubmitted = FramePins::new(&budget).unwrap();
        unsubmitted.retain_resource(&another).unwrap();
        drop(another);
        drop(unsubmitted);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn ownership_is_arc_domain_identity_even_when_generation_numbers_match() {
        let budget = device(8);
        let foreign = device(8);
        assert_eq!(budget.generation(), foreign.generation());
        let a = consumer(&budget, 8);
        let value = resource(&budget, &a, 1, 4);
        let physical = value.physical();
        assert!(budget.owns_consumer(&a));
        assert!(budget.owns_resource(&value));
        assert!(budget.owns_physical(&physical));
        assert!(!foreign.owns_consumer(&a));
        assert!(!foreign.owns_resource(&value));
        assert!(!foreign.owns_physical(&physical));
        assert_eq!(
            foreign.reserve(&a, key(2), info(4)).unwrap_err(),
            ResourceBudgetError::WrongDomain
        );
        let mut frame = FramePins::new(&foreign).unwrap();
        assert!(!frame.belongs_to(&budget));
        assert_eq!(
            frame.retain_resource(&value).unwrap_err(),
            ResourceBudgetError::WrongDomain
        );
        assert_eq!(
            frame.retain_physical(&physical).unwrap_err(),
            ResourceBudgetError::WrongDomain
        );
        assert_eq!(foreign.stats().physical_bytes, 0);
    }

    #[test]
    fn device_loss_rejects_new_work_but_does_not_uncharge_surviving_pool_or_business_leases() {
        let budget = device(16);
        let a = consumer(&budget, 16);
        let value = resource(&budget, &a, 1, 4);
        let physical = value.physical();
        let pending = budget.reserve(&a, key(2), info(4)).unwrap();
        let mut frame = FramePins::new(&budget).unwrap();
        frame.retain_resource(&value).unwrap();
        let mut submitted = FramePins::new(&budget).unwrap();
        submitted.retain_resource(&value).unwrap();
        let ticket = submitted.submit().unwrap();
        budget.invalidate();
        assert_eq!(budget.stats().physical_bytes, 8);
        assert!(!value.is_valid());
        assert!(!physical.is_valid());
        assert!(!a.is_valid());
        assert_eq!(
            budget.reserve(&a, key(3), info(1)).unwrap_err(),
            ResourceBudgetError::DeviceLost
        );
        assert_eq!(frame.submit().unwrap_err(), ResourceBudgetError::DeviceLost);
        assert_eq!(
            pending.commit().unwrap_err(),
            ResourceBudgetError::DeviceLost
        );
        assert!(!ticket.complete());
        assert_eq!(budget.stats().physical_bytes, 4);
        drop(value);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(budget.stats().physical_bytes, 4);
        drop(physical);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn physical_and_consumer_byte_overflow_preserve_all_accepted_accounting() {
        let budget = device(u64::MAX);
        let a = consumer(&budget, u64::MAX);
        let huge = resource(&budget, &a, 1, u64::MAX);
        let before = budget.stats();
        assert_eq!(
            budget.reserve(&a, key(2), info(1)).unwrap_err(),
            ResourceBudgetError::Overflow
        );
        assert_eq!(budget.stats(), before);
        assert_eq!(a.stats().working_set_bytes, u64::MAX);
        drop(huge);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn resource_and_consumer_count_limits_cannot_be_bypassed_by_zero_byte_entries() {
        let budget = DeviceBudget::new(
            3,
            DeviceBudgetLimits {
                max_resources: 1,
                max_consumers: 1,
                ..device(8).inner.limits
            },
        );
        let a = consumer(&budget, 8);
        assert!(matches!(
            budget.register_consumer(ConsumerKind::Asset, ConsumerBudgetLimits::default()),
            Err(ResourceBudgetError::LimitExceeded(_))
        ));
        let first = resource(&budget, &a, 1, 0);
        assert!(matches!(
            budget.reserve(&a, key(2), info(0)),
            Err(ResourceBudgetError::LimitExceeded(_))
        ));
        assert_eq!(budget.stats().physical_resources, 1);
        drop(first);
        drop(a);
        assert_eq!(budget.stats().consumers, 0);
    }

    #[test]
    fn completion_ticket_and_ledger_are_thread_safe_without_gpu_objects() {
        fn send_sync<T: Send + Sync>() {}
        send_sync::<DeviceBudget>();
        send_sync::<FrameSubmission>();
        let budget = device(8);
        let a = consumer(&budget, 8);
        let value = resource(&budget, &a, 1, 4);
        let mut frame = FramePins::new(&budget).unwrap();
        frame.retain_resource(&value).unwrap();
        let completion = frame.submit().unwrap();
        drop(value);
        assert!(
            std::thread::spawn(move || completion.complete())
                .join()
                .unwrap()
        );
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(a.stats().working_set_bytes, 0);
    }

    #[test]
    fn weak_consumer_preserves_one_scope_budget_through_frames_then_expires() {
        let budget = device(8);
        let a = consumer(&budget, 4);
        let original_id = a.id();
        let weak = a.downgrade();
        assert_eq!(weak.upgrade().unwrap().id(), original_id);
        let value = resource(&budget, &a, 1, 4);
        let mut frame = FramePins::new(&budget).unwrap();
        frame.retain_resource(&value).unwrap();
        drop(value);
        drop(a);
        assert_eq!(
            weak.upgrade().unwrap().id(),
            original_id,
            "unsubmitted FramePins also retain their consumer"
        );
        let completion = frame.submit().unwrap();
        let reopened = weak.upgrade().unwrap();
        assert_eq!(reopened.id(), original_id);
        assert_eq!(reopened.stats().working_set_bytes, 4);
        assert_eq!(
            budget.reserve(&reopened, key(2), info(4)).unwrap_err(),
            ResourceBudgetError::ConsumerBudgetExceeded
        );
        assert_eq!(
            budget.stats().consumers,
            1,
            "reopening cannot bypass the old in-flight working set"
        );
        drop(reopened);
        assert!(completion.complete());
        assert!(weak.upgrade().is_none());
        assert_eq!(budget.stats().consumers, 0);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn try_commit_failure_retains_preparation_charge_and_success_is_single_use() {
        let budget = device(8);
        let a = consumer(&budget, 8);
        let mut owner = budget.reserve(&a, key(1), info(4)).unwrap();
        let mut follower = budget.reserve(&a, key(1), info(4)).unwrap();
        let before = budget.stats();
        assert_eq!(
            follower.try_commit().unwrap_err(),
            ResourceBudgetError::Busy
        );
        assert_eq!(
            budget.stats(),
            before,
            "failed try_commit must retain its active reservation"
        );
        let accepted = owner.try_commit().unwrap();
        let after = budget.stats();
        assert_eq!(
            owner.try_commit().unwrap_err(),
            ResourceBudgetError::AlreadyCommitted
        );
        assert_eq!(
            budget.stats(),
            after,
            "a duplicate commit cannot decrement reservations again"
        );
        let duplicate = follower.try_commit().unwrap();
        assert_eq!(budget.stats().reservations, 0);
        drop(owner);
        drop(follower);
        drop(accepted);
        drop(duplicate);
        assert_eq!(budget.stats().physical_bytes, 0);

        let mut lost = budget.reserve(&a, key(2), info(4)).unwrap();
        budget.invalidate();
        assert_eq!(
            lost.try_commit().unwrap_err(),
            ResourceBudgetError::DeviceLost
        );
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(budget.stats().reserved_bytes, 4);
        assert_eq!(budget.stats().reservations, 1);
        assert_eq!(a.stats().working_set_bytes, 4);
        drop(lost);
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(budget.stats().reservations, 0);
    }
}
