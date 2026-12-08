//! 资源缓存门面：定义托管作用域、缓存键值/预算/统计与内部状态结构，并聚合公开接口与准入在途控制子模块。

//! Bounded immutable payload sharing. Authorization stays with each caller's snapshot loader.
//!
//! Entries retain a strong Arc and remain charged while any returned Arc is alive. Hosts must
//! retain this service for the lifetime of their consumers. Byte limits cover payload allocations
//! and declared preparation scratch; bounded maps, Arc headers and executor allocations are not
//! an estimate of process RSS. A producer must respect its declared scratch/output reservation.
//!
//! Futures are not stored in the shared cache: resource producers may deliberately be non-Send.
//! The leader drives its producer even after its own token is cancelled if followers still need
//! it. Dropping that leader Future abandons this flight and lets followers retry transparently.
//! CancellationToken has no wake registration; after cancelling caller tokens, the host must call
//! `wake_cancelled_waiters`. No timer, polling thread or self-waking busy loop is installed here.
//!
//! Optional ManagedCacheScope is a same-domain admission foundation, not a full
//! source-loader qualification. It conservatively retains every admitted value,
//! scratch and known typed-control amount until the final cache/strict keeper
//! owner drops, including failed, cancelled and evicted preparations. Bare Arc
//! escape, weak tails, caller/provider/executor/waker and arbitrary error heaps
//! remain separate contracts; callers must retain the cache/scope appropriately.

use std::{
    alloc::Layout,
    collections::BTreeMap,
    future::{Future, poll_fn},
    sync::{Arc, Mutex, MutexGuard},
    task::{Poll, Waker},
};

use crate::managed_source_admission::{
    ManagedSourceAdmission, ManagedSourceAdmissionError, ManagedSourceReceipt,
    ManagedSourceSnapshot,
};
use crate::{ResourceError as Error, ResourceErrorCode as Code};
use cell_3d::{
    asset::{VerifiedBlob, VerifiedPrimitive, VerifiedTextureMips},
    gaussian::{GaussianCloud, MAX_GAUSSIANS},
};
use cell_storage::{CancellationToken, OperationContext};
use db::BlobId;

/// A conservative numerical envelope shared by the strict cache and its caller
/// owners. It exposes neither Arc/Weak nor a payload or permission capability.
/// All admitted producer value, scratch and typed control remain charged until
/// this keeper's final owner drops; clear/cancel/eviction never refund that amount.
/// Caller/executor/waker/error heaps and escaped bare payload aliases still need
/// their own proven bounds. This handle does not certify a complete source loader.
#[derive(Clone)]
pub struct ManagedCacheScope {
    inner: Arc<ManagedCacheKeeper>,
}
struct ManagedCacheKeeper {
    admission: ManagedSourceAdmission,
    receipt: Mutex<ManagedSourceReceipt>,
    gate: Mutex<()>,
    metadata_bytes: u64,
}
impl std::fmt::Debug for ManagedCacheScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManagedCacheScope")
            .field("snapshot", &self.snapshot())
            .finish()
    }
}
impl ManagedCacheScope {
    pub fn same_domain(&self, domain: &ManagedSourceAdmission) -> bool {
        self.inner.admission.same_domain(domain)
    }
    pub fn snapshot(&self) -> Result<ManagedSourceSnapshot, ManagedSourceAdmissionError> {
        self.inner.admission.snapshot()
    }
    /// The actual Arc header+keeper layout, excluding the already independently
    /// admitted domain control and allocator bookkeeping. Count once per keeper.
    pub fn metadata_upper_bytes(&self) -> u64 {
        self.inner.metadata_bytes
    }
    pub fn reserved_bytes(&self) -> Result<u64, ManagedSourceAdmissionError> {
        self.inner
            .receipt
            .lock()
            .map(|r| r.reserved_bytes())
            .map_err(|_| ManagedSourceAdmissionError::Poisoned)
    }
    pub fn grow_cover(&self, peak: u64) -> Result<(), ManagedSourceAdmissionError> {
        let retired = {
            let mut receipt = self
                .inner
                .receipt
                .lock()
                .map_err(|_| ManagedSourceAdmissionError::Poisoned)?;
            let replacement = self
                .inner
                .admission
                .cover_owned(std::slice::from_mut(&mut *receipt), peak)?;
            std::mem::replace(&mut *receipt, replacement)
        };
        drop(retired); // Consumed receipt and its domain Arc, outside keeper lock.
        Ok(())
    }
    /// Reserve a caller-declared additional known layout in this same envelope.
    /// The current receipt amount is read and checked under its one mutex; no
    /// snapshot/add race can lose concurrent read/future reservations. This does
    /// not infer a JSON/output heap forecast or remove any incomplete bound.
    pub fn atomic_add_known(&self, additional: u64) -> Result<(), ManagedSourceAdmissionError> {
        let retired = {
            let mut receipt = self
                .inner
                .receipt
                .lock()
                .map_err(|_| ManagedSourceAdmissionError::Poisoned)?;
            let total = receipt
                .reserved_bytes()
                .checked_add(additional)
                .ok_or(ManagedSourceAdmissionError::Overflow)?;
            let replacement = self
                .inner
                .admission
                .cover_owned(std::slice::from_mut(&mut *receipt), total)?;
            std::mem::replace(&mut *receipt, replacement)
        };
        drop(retired); // Consumed receipt/domain handle, after the keeper mutex.
        Ok(())
    }
    fn cover_with(
        &self,
        entry: &mut ManagedSourceReceipt,
        peak: u64,
    ) -> Result<(), ManagedSourceAdmissionError> {
        let retired = {
            let mut receipt = self
                .inner
                .receipt
                .lock()
                .map_err(|_| ManagedSourceAdmissionError::Poisoned)?;
            let replacement = self
                .inner
                .admission
                .cover_refs(&mut [&mut *receipt, entry], peak)?;
            std::mem::replace(&mut *receipt, replacement)
        };
        drop(retired);
        Ok(())
    }
    // The admission gate caller retains the consumed witness until the gate is
    // also unlocked; even inactive receipt Arcs are not dropped under that gate.
    fn absorb_temporary(
        &self,
        entry: &mut ManagedSourceReceipt,
    ) -> Result<ManagedSourceReceipt, ManagedSourceAdmissionError> {
        let mut receipt = self
            .inner
            .receipt
            .lock()
            .map_err(|_| ManagedSourceAdmissionError::Poisoned)?;
        let total = receipt
            .reserved_bytes()
            .checked_add(entry.reserved_bytes())
            .ok_or(ManagedSourceAdmissionError::Overflow)?;
        let replacement = self
            .inner
            .admission
            .cover_refs(&mut [&mut *receipt, entry], total)?;
        Ok(std::mem::replace(&mut *receipt, replacement))
    }
}
fn arc_layout_bytes<T>() -> Result<u64, Error> {
    let (layout, _) = Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| budget_error())?;
    u64::try_from(layout.pad_to_align().size()).map_err(|_| budget_error())
}
fn source_admission_error(failure: ManagedSourceAdmissionError) -> Error {
    match failure {
        ManagedSourceAdmissionError::Overflow
        | ManagedSourceAdmissionError::LimitExceeded { .. } => budget_error(),
        _ => error(Code::Internal, "managed resource cache admission failed"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceCacheClass {
    Raw,
    Geometry,
    Mips,
    GaussianSplat,
    GaussianPly,
    GaussianKsplat,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GaussianSourceFormat {
    Splat,
    Ply,
    Ksplat,
}

fn gaussian_class(format: GaussianSourceFormat) -> ResourceCacheClass {
    match format {
        GaussianSourceFormat::Splat => ResourceCacheClass::GaussianSplat,
        GaussianSourceFormat::Ply => ResourceCacheClass::GaussianPly,
        GaussianSourceFormat::Ksplat => ResourceCacheClass::GaussianKsplat,
    }
}

#[derive(Clone, Debug)]
pub struct VerifiedGaussian {
    source: BlobId,
    format: GaussianSourceFormat,
    cloud: Arc<GaussianCloud>,
}

/// Geometry/Mips digests are the verified wrapper's full descriptor/subresource fingerprint,
/// never a bare asset ID or an unverified source-file path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResourceCacheKey {
    pub class: ResourceCacheClass,
    pub digest: BlobId,
}

#[derive(Clone)]
pub enum ResourceCacheValue {
    Raw(Arc<[u8]>),
    Geometry(Arc<VerifiedPrimitive>),
    Mips(Arc<VerifiedTextureMips>),
    Gaussian(Arc<VerifiedGaussian>),
}

impl ResourceCacheValue {
    pub fn retained_bytes(&self) -> u64 {
        match self {
            Self::Raw(value) => value.len() as u64,
            Self::Geometry(value) => value.retained_bytes(),
            Self::Mips(value) => value.retained_bytes(),
            Self::Gaussian(value) => value.cloud.retained_bytes(),
        }
    }

    fn class(&self) -> ResourceCacheClass {
        match self {
            Self::Raw(_) => ResourceCacheClass::Raw,
            Self::Geometry(_) => ResourceCacheClass::Geometry,
            Self::Mips(_) => ResourceCacheClass::Mips,
            Self::Gaussian(value) => gaussian_class(value.format),
        }
    }

    fn fingerprint(&self) -> BlobId {
        match self {
            Self::Raw(value) => BlobId::for_bytes(value),
            Self::Geometry(value) => value.fingerprint(),
            Self::Mips(value) => value.fingerprint(),
            Self::Gaussian(value) => value.source,
        }
    }

    fn unreferenced(&self) -> bool {
        match self {
            Self::Raw(value) => Arc::strong_count(value) == 1,
            Self::Geometry(value) => {
                Arc::strong_count(value) == 1 && value.decoded_ref_count() == 1
            }
            Self::Mips(value) => {
                Arc::strong_count(value) == 1 && value.iter().all(|mip| Arc::strong_count(mip) == 1)
            }
            Self::Gaussian(value) => {
                Arc::strong_count(value) == 1 && Arc::strong_count(&value.cloud) == 1
            }
        }
    }
}

impl std::fmt::Debug for ResourceCacheValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceCacheValue")
            .field("class", &self.class())
            .field("retained_bytes", &self.retained_bytes())
            .finish()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ResourceCacheLimits {
    pub max_raw_bytes: u64,
    pub max_decoded_bytes: u64,
    pub max_scratch_bytes: u64,
    pub max_total_bytes: u64,
    pub max_entries: usize,
    pub max_inflight: usize,
    pub max_waiters_per_key: usize,
}

impl Default for ResourceCacheLimits {
    fn default() -> Self {
        Self {
            max_raw_bytes: 768 * 1024 * 1024,
            max_decoded_bytes: 768 * 1024 * 1024,
            max_scratch_bytes: 128 * 1024 * 1024,
            max_total_bytes: 1024 * 1024 * 1024,
            max_entries: 4096,
            max_inflight: 16,
            max_waiters_per_key: 64,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourcePrepareBudget {
    /// Upper bound including capacities of all allocations retained by the returned value.
    pub value_bytes: u64,
    /// Additional temporary preparation allocations, excluding the returned value.
    pub scratch_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceCacheStats {
    pub raw_bytes: u64,
    pub decoded_bytes: u64,
    pub reserved_raw_bytes: u64,
    pub reserved_decoded_bytes: u64,
    pub scratch_bytes: u64,
    pub total_bytes: u64,
    pub entries: usize,
    pub inflight: usize,
    pub cache_hits: u64,
    pub preparations: u64,
    pub shared_waits: u64,
    pub evictions: u64,
    pub abandoned_flights: u64,
    /// Raw producer outputs without a sealed proof require one cache-owned identity scan.
    pub raw_content_hashes: u64,
    pub raw_content_hash_bytes: u64,
}

pub struct ResourceCache {
    limits: ResourceCacheLimits,
    state: Mutex<CacheState>,
    managed: Option<ManagedCacheScope>,
}

impl std::fmt::Debug for ResourceCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResourceCache")
            .field("limits", &self.limits)
            .field("stats", &self.stats())
            .finish()
    }
}

#[derive(Default)]
struct CacheState {
    ready: BTreeMap<ResourceCacheKey, ReadyEntry>,
    flights: BTreeMap<ResourceCacheKey, Arc<Flight>>,
    stats: ResourceCacheStats,
    next_waiter: u64,
    tick: u64,
}

struct ReadyEntry {
    value: ResourceCacheValue,
    raw_proof: Option<VerifiedBlob>,
    bytes: u64,
    used: u64,
}

impl ReadyEntry {
    fn unreferenced(&self) -> bool {
        match &self.value {
            // One data Arc in the value and one in this entry's sealed proof. Any external
            // value/proof/finished-flight clone adds a reference and must keep the bytes charged.
            ResourceCacheValue::Raw(bytes) => {
                Arc::strong_count(bytes) == 1 + usize::from(self.raw_proof.is_some())
            }
            _ => self.value.unreferenced(),
        }
    }
}

struct PreparedCacheValue {
    value: ResourceCacheValue,
    raw_proof: Option<VerifiedBlob>,
}
// Keep both bounded scratch vectors alive through strict preflight/commit so
// even their backing allocations retire after the cache/gate locks are gone.
struct ReservationPlan {
    victims: Vec<ResourceCacheKey>,
    _candidates: Vec<(ResourceCacheKey, u64, u64)>,
}

struct Flight {
    budget: ResourcePrepareBudget,
    context: OperationContext,
    state: Mutex<FlightState>,
}

struct FlightState {
    outcome: FlightOutcome,
    waiters: BTreeMap<u64, Waiter>,
}

#[derive(Clone)]
enum FlightOutcome {
    Preparing,
    Finished(Result<ResourceCacheValue, Error>),
    Abandoned,
}

struct Waiter {
    cancellation: CancellationToken,
    waker: Option<Waker>,
}

enum Admission<'a> {
    Ready(ResourceCacheValue),
    Flight(ReadGuard<'a>),
}

struct ReadGuard<'a> {
    cache: &'a ResourceCache,
    key: ResourceCacheKey,
    flight: Arc<Flight>,
    waiter: u64,
    leader: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn error(code: Code, message: &'static str) -> Error {
    Error::new(code, "shared resource cache", message)
}

fn cancelled() -> Error {
    error(Code::Cancelled, "resource consumer cancelled")
}

fn budget_error() -> Error {
    error(
        Code::BudgetExceeded,
        "shared resource cache budget exceeded",
    )
}

impl Default for ResourceCache {
    fn default() -> Self {
        Self::new(ResourceCacheLimits::default())
    }
}

mod admission_and_flights;
mod public_api;

use admission_and_flights::{
    checked_value_budget, remove_ready, take_ready, total_bytes, waiter_wakers,
};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
