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

impl ResourceCache {
    pub fn new(limits: ResourceCacheLimits) -> Self {
        Self {
            limits,
            state: Mutex::new(CacheState::default()),
            managed: None,
        }
    }
    /// Optional same-domain foundation. Local caps/LRU remain authoritative.
    /// Control upper bounds are reserved before constructing this cache/keeper;
    /// producer amounts are conservatively retained until the final scope owner.
    pub fn new_with_managed_admission(
        limits: ResourceCacheLimits,
        admission: ManagedSourceAdmission,
    ) -> Result<Self, Error> {
        let control = Self::managed_control_upper_bytes(limits)?;
        let metadata = arc_layout_bytes::<ManagedCacheKeeper>()?;
        let receipt = admission.reserve(control).map_err(source_admission_error)?;
        Ok(Self {
            limits,
            state: Mutex::new(CacheState::default()),
            managed: Some(ManagedCacheScope {
                inner: Arc::new(ManagedCacheKeeper {
                    admission,
                    receipt: Mutex::new(receipt),
                    gate: Mutex::new(()),
                    metadata_bytes: metadata,
                }),
            }),
        })
    }
    pub fn managed_scope(&self) -> Option<ManagedCacheScope> {
        self.managed.clone()
    }
    /// Atomically cover the real cache receipt and the caller's entry receipt.
    /// Failure preserves both. Success consumes entry without a refund gap, and
    /// cache/Inspection/Trace/failure may retain aliases of the one same keeper.
    pub fn cover_managed_with(
        &self,
        entry: &mut ManagedSourceReceipt,
        peak: u64,
    ) -> Result<ManagedCacheScope, ManagedSourceAdmissionError> {
        let scope = self
            .managed
            .as_ref()
            .ok_or(ManagedSourceAdmissionError::WrongDomain)?;
        scope.cover_with(entry, peak)?;
        Ok(scope.clone())
    }
    /// Locked Rust B=6 tree controls, bounded local transient vectors, Flight/
    /// Waiter layouts and proof wrappers. This is a conservative upfront control
    /// reserve, not actual occupancy/RSS or an opaque executor bound.
    pub fn managed_control_upper_bytes(limits: ResourceCacheLimits) -> Result<u64, Error> {
        use std::mem::size_of;
        let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(budget_error);
        let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(budget_error);
        fn node<K, V>() -> Result<u64, Error> {
            let alignment = std::mem::align_of::<K>()
                .max(std::mem::align_of::<V>())
                .max(std::mem::align_of::<usize>()) as u64;
            ((std::mem::size_of::<K>() + std::mem::size_of::<V>()) as u64)
                .checked_mul(11)
                .and_then(|v| v.checked_add(13 * std::mem::size_of::<usize>() as u64 + 4))
                .and_then(|v| v.checked_add(8 * alignment))
                .ok_or_else(budget_error)
        }
        let ready = u64::try_from(limits.max_entries).map_err(|_| budget_error())?;
        let flights = u64::try_from(limits.max_inflight).map_err(|_| budget_error())?;
        let waiters = u64::try_from(limits.max_waiters_per_key).map_err(|_| budget_error())?;
        let trees = add(
            mul(add(ready, 1)?, node::<ResourceCacheKey, ReadyEntry>()?)?,
            mul(add(flights, 1)?, node::<ResourceCacheKey, Arc<Flight>>()?)?,
        )?;
        let flight_controls = mul(
            flights,
            add(
                arc_layout_bytes::<Flight>()?,
                add(
                    mul(add(waiters, 1)?, node::<u64, Waiter>()?)?,
                    mul(add(waiters, 1)?, 4 * size_of::<usize>() as u64)?,
                )?,
            )?,
        )?;
        let proof = [
            size_of::<VerifiedPrimitive>(),
            size_of::<VerifiedTextureMips>(),
            size_of::<VerifiedGaussian>(),
            size_of::<VerifiedBlob>(),
        ]
        .into_iter()
        .max()
        .unwrap() as u64;
        let wrappers = mul(ready, add(2 * proof, 8 * size_of::<usize>() as u64)?)?;
        // Locked RawVec growth is bounded by max(4,2*n), including tiny caches.
        // strict gate serializes LRU planning and clear/query mutation.
        let vector_capacity = mul(ready, 2)?.max(4);
        let local_vectors = mul(
            vector_capacity,
            (size_of::<(ResourceCacheKey, u64, u64)>()
                + 2 * size_of::<ResourceCacheKey>()
                + size_of::<ReadyEntry>()) as u64,
        )?;
        let per_flight_wake = mul(
            flights,
            mul(mul(waiters, 2)?.max(4), size_of::<Waker>() as u64)?,
        )?;
        let whole_wake = mul(
            mul(mul(flights, waiters)?, 2)?.max(4),
            size_of::<Waker>() as u64,
        )?;
        let flight_scan = mul(mul(flights, 2)?.max(4), size_of::<Arc<Flight>>() as u64)?;
        let wake_vectors = add(add(per_flight_wake, whole_wake)?, flight_scan)?;
        add(
            add(
                arc_layout_bytes::<Self>()?,
                arc_layout_bytes::<ManagedCacheKeeper>()?,
            )?,
            add(
                add(trees, flight_controls)?,
                add(wrappers, add(local_vectors, wake_vectors)?)?,
            )?,
        )
    }

    /// A ready immutable generated payload is an optimization after a host has authorized the
    /// current author parameters; this lookup grants no Catalog/Project permission.
    pub fn generated_mesh(
        &self,
        fingerprint: BlobId,
    ) -> Option<(u32, cell_3d::parametric::GeneratedMesh)> {
        let _gate = self.managed.as_ref().map(|scope| lock(&scope.inner.gate));
        let mut state = lock(&self.state);
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        let entry = state.ready.get_mut(&ResourceCacheKey {
            class: ResourceCacheClass::Geometry,
            digest: fingerprint,
        })?;
        let ResourceCacheValue::Geometry(value) = &entry.value else {
            return None;
        };
        let generated = value.generated_mesh()?;
        entry.used = tick;
        state.stats.cache_hits = state.stats.cache_hits.wrapping_add(1);
        Some(generated)
    }
    pub fn stats(&self) -> ResourceCacheStats {
        let state = lock(&self.state);
        let mut stats = state.stats;
        stats.entries = state.ready.len();
        stats.inflight = state.flights.len();
        stats.total_bytes = total_bytes(&stats).expect("admitted cache accounting overflow");
        stats
    }

    /// Conservative managed residency of a settled cache, including ready-map
    /// nodes and control owners. Payload may overlap a snapshot's own accounting;
    /// callers must retain this cache and must not infer a free overlap discount.
    /// Running flights are rejected: opaque executor/waker heaps are not covered.
    /// This is a point-in-time upper bound, not admission for future preparations
    /// and not allocator/driver/process RSS. BTree node layout assumes locked Rust B=6.
    pub fn settled_residency_upper_bytes(&self) -> Result<u64, Error> {
        use std::mem::{align_of, size_of};
        let state = lock(&self.state);
        let stats = &state.stats;
        if !state.flights.is_empty()
            || stats.reserved_raw_bytes != 0
            || stats.reserved_decoded_bytes != 0
            || stats.scratch_bytes != 0
        {
            return Err(error(
                Code::Busy,
                "resource cache residency requires settled preparation",
            ));
        }
        let add = |a: u64, b: u64| a.checked_add(b).ok_or_else(budget_error);
        let mul = |a: u64, b: u64| a.checked_mul(b).ok_or_else(budget_error);
        let arc = 4 * size_of::<usize>() as u64;
        let alignment = align_of::<ResourceCacheKey>()
            .max(align_of::<ReadyEntry>())
            .max(align_of::<usize>()) as u64;
        let node = add(
            mul(
                (size_of::<ResourceCacheKey>() + size_of::<ReadyEntry>()) as u64,
                11,
            )?,
            add(13 * size_of::<usize>() as u64 + 4, mul(8, alignment)?)?,
        )?;
        // An empty Rust BTreeMap may retain a leaf root after removal. Reserve
        // one root for both maps even before either has allocated it.
        let ready_tree = mul(add(state.ready.len() as u64, 1)?, node)?;
        let flight_alignment = align_of::<ResourceCacheKey>()
            .max(align_of::<Arc<Flight>>())
            .max(align_of::<usize>()) as u64;
        let flight_root = add(
            mul(
                (size_of::<ResourceCacheKey>() + size_of::<Arc<Flight>>()) as u64,
                11,
            )?,
            add(
                13 * size_of::<usize>() as u64 + 4,
                mul(8, flight_alignment)?,
            )?,
        )?;
        let trees = add(ready_tree, flight_root)?;
        let proof = [
            size_of::<VerifiedPrimitive>(),
            size_of::<VerifiedTextureMips>(),
            size_of::<VerifiedGaussian>(),
            size_of::<VerifiedBlob>(),
        ]
        .into_iter()
        .max()
        .unwrap_or(0) as u64;
        // Each decoded mip has a separate shared allocation/control header.
        // Inline proof bytes may be counted again by retained_bytes.
        let owners = state.ready.values().try_fold(0, |total, entry| {
            let count = match &entry.value {
                ResourceCacheValue::Raw(_) => 1,
                ResourceCacheValue::Geometry(_) | ResourceCacheValue::Gaussian(_) => 2,
                ResourceCacheValue::Mips(value) => add(value.len() as u64, 1)?,
            };
            add(total, add(mul(count, arc)?, mul(2, proof)?)?)
        })?;
        add(
            add(
                add(stats.raw_bytes, stats.decoded_bytes)?,
                add(size_of::<Self>() as u64, arc)?,
            )?,
            add(
                add(trees, owners)?,
                self.managed
                    .as_ref()
                    .map_or(0, |scope| scope.metadata_upper_bytes()),
            )?,
        )
    }

    /// Reclaims only values no longer retained by any consumer or completed flight.
    pub fn clear_unused(&self) {
        if let Some(scope) = &self.managed {
            let mut retired_entries = Vec::new();
            let mut keys = Vec::new();
            let gate = lock(&scope.inner.gate);
            // Full bounded capacities are covered by constructor controls.
            // Refuse before mutation if either scratch allocation fails.
            if retired_entries
                .try_reserve_exact(self.limits.max_entries)
                .is_err()
                || keys.try_reserve_exact(self.limits.max_entries).is_err()
            {
                return;
            }
            {
                let mut state = lock(&self.state);
                keys.extend(
                    state
                        .ready
                        .iter()
                        .filter(|(_, entry)| entry.unreferenced())
                        .map(|(key, _)| *key),
                );
                for key in &keys {
                    if let Some(entry) = take_ready(&mut state, *key) {
                        retired_entries.push(entry);
                    }
                }
            }
            drop(gate);
            drop(retired_entries);
            drop(keys);
            return;
        }
        let mut state = lock(&self.state);
        let keys: Vec<_> = state
            .ready
            .iter()
            .filter(|(_, entry)| entry.unreferenced())
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            remove_ready(&mut state, key);
        }
    }

    /// Call after cancelling consumer tokens. The bounded scan also wakes a cancelled leader
    /// when its last follower has cancelled, so its local producer can be dropped promptly.
    pub fn wake_cancelled_waiters(&self) {
        let flights: Vec<_> = lock(&self.state).flights.values().cloned().collect();
        let mut wake = Vec::new();
        for flight in flights {
            let mut state = lock(&flight.state);
            if state
                .waiters
                .values()
                .any(|w| w.cancellation.is_cancelled())
            {
                if state
                    .waiters
                    .values()
                    .all(|w| w.cancellation.is_cancelled())
                {
                    flight.context.cancellation.cancel();
                }
                if self.managed.is_some() {
                    let taken = waiter_wakers(&mut state, true);
                    drop(state);
                    wake.extend(taken);
                } else {
                    wake.extend(state.waiters.values().filter_map(|w| w.waker.clone()));
                }
            }
        }
        for waker in wake {
            waker.wake();
        }
    }

    /// Coalesces immutable preparation, not authorization. Callers must authorize the descriptor
    /// before this call and validate their full snapshot again before publishing it for display.
    /// A new request arriving while a fully cancelled producer is exiting receives Busy; it must
    /// retry after that receipt rather than inherit another consumer's cancelled shared context.
    pub async fn get_or_prepare<P, F>(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: OperationContext,
        prepare: P,
    ) -> Result<ResourceCacheValue, Error>
    where
        P: FnOnce(OperationContext) -> F,
        F: Future<Output = Result<ResourceCacheValue, Error>>,
    {
        self.get_or_prepare_internal(key, budget, caller, |context| async move {
            prepare(context).await.map(|value| PreparedCacheValue {
                value,
                raw_proof: None,
            })
        })
        .await
    }

    /// Share one validated Gaussian decode across Scene and preview consumers.
    /// The caller must independently authorize the exact source role/revision;
    /// this proof only binds these bytes to the frozen content digest.
    /// `splat_capacity` comes from the bounded source-header preflight; decoded
    /// count and retained bytes are checked before entering the shared cache.
    pub async fn get_or_prepare_gaussian<P, F>(
        &self,
        bytes: Arc<[u8]>,
        proof: VerifiedBlob,
        format: GaussianSourceFormat,
        splat_capacity: usize,
        caller: OperationContext,
        prepare: P,
    ) -> Result<Arc<GaussianCloud>, Error>
    where
        P: FnOnce(Arc<[u8]>, OperationContext) -> F,
        F: Future<Output = Result<GaussianCloud, Error>>,
    {
        if !proof.matches(&bytes) || bytes.len() > 128 * 1024 * 1024 {
            return Err(error(
                Code::InvalidRequest,
                "Gaussian source proof or size mismatch",
            ));
        }
        if splat_capacity == 0 || splat_capacity > MAX_GAUSSIANS {
            return Err(budget_error());
        }
        let source = proof.digest();
        let key = ResourceCacheKey {
            class: gaussian_class(format),
            digest: source,
        };
        let budget = ResourcePrepareBudget {
            // Includes a decoder Vec capacity rounded above the maximum valid splat count.
            value_bytes: (splat_capacity as u64)
                .saturating_mul(std::mem::size_of::<cell_3d::gaussian::GaussianSplat>() as u64)
                .saturating_mul(2)
                .saturating_add(std::mem::size_of::<GaussianCloud>() as u64),
            scratch_bytes: bytes.len() as u64,
        };
        let value = self
            .get_or_prepare(key, budget, caller, move |context| async move {
                context.check(0).map_err(|_| cancelled())?;
                let cloud = prepare(bytes, context.clone()).await?;
                if cloud.len() > splat_capacity {
                    return Err(budget_error());
                }
                context.check(0).map_err(|_| cancelled())?;
                Ok(ResourceCacheValue::Gaussian(Arc::new(VerifiedGaussian {
                    source,
                    format,
                    cloud: Arc::new(cloud),
                })))
            })
            .await?;
        let ResourceCacheValue::Gaussian(verified) = value else {
            return Err(error(Code::InvalidRequest, "shared Gaussian resource type"));
        };
        Ok(verified.cloud.clone())
    }
    /// Only the canonical hasher can construct the proof carried across this crate's loader.
    /// Shares bytes only after the caller has authorized the current descriptor and
    /// supplied a content proof; a cache hit is not an authorization decision.
    pub async fn get_or_prepare_raw<P, F>(
        &self,
        digest: BlobId,
        budget: ResourcePrepareBudget,
        caller: OperationContext,
        prepare: P,
    ) -> Result<(Arc<[u8]>, VerifiedBlob), Error>
    where
        P: FnOnce(OperationContext) -> F,
        F: Future<Output = Result<(Arc<[u8]>, VerifiedBlob), Error>>,
    {
        let key = ResourceCacheKey {
            class: ResourceCacheClass::Raw,
            digest,
        };
        let value = self
            .get_or_prepare_internal(key, budget, caller, |context| async move {
                prepare(context)
                    .await
                    .map(|(bytes, proof)| PreparedCacheValue {
                        value: ResourceCacheValue::Raw(bytes),
                        raw_proof: Some(proof),
                    })
            })
            .await?;
        let ResourceCacheValue::Raw(bytes) = value else {
            return Err(error(Code::InvalidRequest, "shared raw resource type"));
        };
        // The returned strong Arc prevents eviction while this matching retained proof is obtained.
        let proof = self
            .raw_proof(digest, &bytes)
            .ok_or_else(|| error(Code::InvalidRequest, "missing raw identity proof"))?;
        Ok((bytes, proof))
    }
    /// Returns a content proof for this exact retained allocation, not permission
    /// to use it for a particular asset or typed role.
    pub fn raw_proof(&self, digest: BlobId, bytes: &Arc<[u8]>) -> Option<VerifiedBlob> {
        let _gate = self.managed.as_ref().map(|scope| lock(&scope.inner.gate));
        lock(&self.state)
            .ready
            .get(&ResourceCacheKey {
                class: ResourceCacheClass::Raw,
                digest,
            })
            .and_then(|entry| entry.raw_proof.as_ref())
            .filter(|proof| proof.matches(bytes))
            .cloned()
    }
    async fn get_or_prepare_internal<P, F>(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: OperationContext,
        prepare: P,
    ) -> Result<ResourceCacheValue, Error>
    where
        P: FnOnce(OperationContext) -> F,
        F: Future<Output = Result<PreparedCacheValue, Error>>,
    {
        let mut prepare = Some(prepare);
        loop {
            if caller.cancellation.is_cancelled() {
                return Err(cancelled());
            }
            match self.admit(key, budget, &caller, std::mem::size_of::<F>())? {
                Admission::Ready(value) => {
                    return if caller.cancellation.is_cancelled() {
                        Err(cancelled())
                    } else {
                        checked_value_budget(value, budget)
                    };
                }
                Admission::Flight(guard) if !guard.leader => {
                    let outcome = poll_fn(|cx| {
                        guard.register_waker(cx.waker());
                        let flight = lock(&guard.flight.state);
                        if caller.cancellation.is_cancelled() {
                            return Poll::Ready(FlightOutcome::Finished(Err(cancelled())));
                        }
                        match &flight.outcome {
                            FlightOutcome::Preparing => Poll::Pending,
                            outcome => Poll::Ready(outcome.clone()),
                        }
                    })
                    .await;
                    drop(guard);
                    match outcome {
                        FlightOutcome::Finished(result) => {
                            return if caller.cancellation.is_cancelled() {
                                Err(cancelled())
                            } else {
                                result.and_then(|value| checked_value_budget(value, budget))
                            };
                        }
                        FlightOutcome::Abandoned => continue,
                        FlightOutcome::Preparing => unreachable!(),
                    }
                }
                Admission::Flight(guard) => {
                    let producer = prepare.take().expect("one producer per consumer");
                    let mut future = Box::pin(producer(guard.flight.context.clone()));
                    let result = poll_fn(|cx| {
                        let interested = {
                            guard.register_waker(cx.waker());
                            let state = lock(&guard.flight.state);
                            let interested = state
                                .waiters
                                .values()
                                .any(|w| !w.cancellation.is_cancelled());
                            if !interested {
                                guard.flight.context.cancellation.cancel();
                            }
                            interested
                        };
                        if !interested {
                            return Poll::Ready(Err(cancelled()));
                        }
                        // Polling may synchronously decode or complete an I/O operation. Neither
                        // the cache nor the flight mutex may be held during this call.
                        future.as_mut().poll(cx)
                    })
                    .await;
                    drop(future);
                    let result = {
                        let state = lock(&guard.flight.state);
                        if state
                            .waiters
                            .values()
                            .all(|w| w.cancellation.is_cancelled())
                        {
                            guard.flight.context.cancellation.cancel();
                            Err(cancelled())
                        } else {
                            result
                        }
                    };
                    let mut raw_proof = None;
                    let result = result.and_then(|prepared| {
                        let value = prepared.value;
                        if value.class() != key.class {
                            return Err(error(
                                Code::InvalidRequest,
                                "prepared cache identity mismatch",
                            ));
                        }
                        // Reject an oversized producer result before scanning any untrusted bytes.
                        let value = checked_value_budget(value, budget)?;
                        if let ResourceCacheValue::Raw(bytes) = &value {
                            let proof = if let Some(proof) = prepared.raw_proof {
                                if proof.digest() != key.digest || !proof.matches(bytes) {
                                    return Err(error(
                                        Code::InvalidRequest,
                                        "prepared cache identity mismatch",
                                    ));
                                }
                                proof
                            } else {
                                {
                                    let mut state = lock(&self.state);
                                    state.stats.raw_content_hashes += 1;
                                    state.stats.raw_content_hash_bytes += bytes.len() as u64;
                                }
                                VerifiedBlob::verify(bytes, key.digest).map_err(|_| {
                                    error(Code::InvalidRequest, "prepared cache identity mismatch")
                                })?
                            };
                            raw_proof = Some(proof);
                        } else if prepared.raw_proof.is_some() || value.fingerprint() != key.digest
                        {
                            return Err(error(
                                Code::InvalidRequest,
                                "prepared cache identity mismatch",
                            ));
                        }
                        Ok(value)
                    });
                    let result = self.complete(&guard, result, raw_proof);
                    drop(guard);
                    return if caller.cancellation.is_cancelled() {
                        Err(cancelled())
                    } else {
                        result
                    };
                }
            }
        }
    }

    fn admit(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: &OperationContext,
        future_bytes: usize,
    ) -> Result<Admission<'_>, Error> {
        let Some(scope) = &self.managed else {
            return self.admit_local(key, budget, caller);
        };
        // Declare witnesses before the gate so every error/panic drops the gate
        // before receipts. No lock is held across the caller producer or await.
        let mut temporary;
        let retired;
        let mut plan = ReservationPlan {
            victims: Vec::new(),
            _candidates: Vec::new(),
        };
        let mut retired_entries = Vec::new();
        let gate = lock(&scope.inner.gate);
        {
            let mut state = lock(&self.state);
            if state.ready.contains_key(&key) || state.flights.contains_key(&key) {
                state.tick = state.tick.wrapping_add(1);
                let tick = state.tick;
                if let Some(entry) = state.ready.get_mut(&key) {
                    entry.used = tick;
                    let value = entry.value.clone();
                    state.stats.cache_hits = state.stats.cache_hits.wrapping_add(1);
                    return Ok(Admission::Ready(value));
                }
                let waiter = state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
                let flight = state.flights.get(&key).unwrap().clone();
                {
                    let mut f = lock(&flight.state);
                    if flight.context.cancellation.is_cancelled() {
                        return Err(error(Code::Busy, "cancelled preparation is still exiting"));
                    }
                    if f.waiters.len() >= self.limits.max_waiters_per_key {
                        return Err(budget_error());
                    }
                    f.waiters.insert(
                        waiter,
                        Waiter {
                            cancellation: caller.cancellation.clone(),
                            waker: None,
                        },
                    );
                }
                state.next_waiter = waiter;
                state.stats.shared_waits = state.stats.shared_waits.wrapping_add(1);
                return Ok(Admission::Flight(ReadGuard {
                    cache: self,
                    key,
                    flight,
                    waiter,
                    leader: false,
                }));
            }
            if self.limits.max_waiters_per_key == 0
                || state.flights.len() >= self.limits.max_inflight
            {
                return Err(budget_error());
            }
            state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
        }
        let mut amount = budget
            .value_bytes
            .checked_add(budget.scratch_bytes)
            .ok_or_else(budget_error)?;
        amount = amount
            .checked_add(future_bytes as u64)
            .and_then(|v| v.checked_add(std::mem::size_of::<ReadGuard<'_>>() as u64))
            .and_then(|v| v.checked_add(std::mem::size_of::<PreparedCacheValue>() as u64))
            .ok_or_else(budget_error)?;
        // Every sealed mip includes a nonzero inline DecodedTextureMip in its
        // retained_bytes, bounding its extra shared-allocation controls.
        if key.class == ResourceCacheClass::Mips {
            let headers = budget.value_bytes
                / (std::mem::size_of::<cell_3d::asset::DecodedTextureMip>() as u64);
            amount = amount
                .checked_add(
                    headers
                        .checked_mul(4 * std::mem::size_of::<usize>() as u64)
                        .ok_or_else(budget_error)?,
                )
                .ok_or_else(budget_error)?;
        }
        temporary = scope
            .inner
            .admission
            .reserve(amount)
            .map_err(source_admission_error)?;
        plan._candidates
            .try_reserve_exact(self.limits.max_entries)
            .map_err(|_| budget_error())?;
        plan.victims
            .try_reserve_exact(self.limits.max_entries)
            .map_err(|_| budget_error())?;
        let (mut projected, mut entries) = {
            let state = lock(&self.state);
            plan._candidates.extend(
                state
                    .ready
                    .iter()
                    .filter(|(_, entry)| entry.unreferenced())
                    .map(|(key, entry)| (*key, entry.used, entry.bytes)),
            );
            (state.stats, state.ready.len() + state.flights.len() + 1)
        };
        add_reservation(&mut projected, key.class, budget)?;
        // A total (tick,key) order exactly matches the original stable tick sort
        // of BTreeMap-ordered unique keys; the strict sorter has no heap scratch.
        plan._candidates
            .sort_unstable_by_key(|(key, used, _)| (*used, *key));
        for &(key, _, bytes) in &plan._candidates {
            if self.fits(&projected, entries) {
                break;
            }
            subtract_resident(&mut projected, key.class, bytes);
            entries -= 1;
            plan.victims.push(key);
        }
        if !self.fits(&projected, entries) {
            return Err(budget_error());
        }
        retired_entries
            .try_reserve_exact(plan.victims.len())
            .map_err(|_| budget_error())?;
        retired = scope
            .absorb_temporary(&mut temporary)
            .map_err(source_admission_error)?;
        // Gate prevents a new leader or ready alias. Existing completions only
        // reduce reservation totals/entry count, so this preflight cannot worsen.
        let result = {
            let mut state = lock(&self.state);
            for victim in &plan.victims {
                if let Some(entry) = take_ready(&mut state, *victim) {
                    retired_entries.push(entry);
                }
            }
            add_reservation(&mut state.stats, key.class, budget)?;
            state.tick = state.tick.wrapping_add(1);
            let waiter = state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
            state.next_waiter = waiter;
            let mut context = OperationContext::default().with_priority(caller.priority);
            context.byte_budget = caller.byte_budget;
            let flight = Arc::new(Flight {
                budget,
                context,
                state: Mutex::new(FlightState {
                    outcome: FlightOutcome::Preparing,
                    waiters: BTreeMap::from([(
                        waiter,
                        Waiter {
                            cancellation: caller.cancellation.clone(),
                            waker: None,
                        },
                    )]),
                }),
            });
            state.flights.insert(key, flight.clone());
            state.stats.preparations = state.stats.preparations.wrapping_add(1);
            Admission::Flight(ReadGuard {
                cache: self,
                key,
                flight,
                waiter,
                leader: true,
            })
        };
        drop(gate);
        drop(retired_entries);
        drop(plan);
        drop(retired);
        drop(temporary);
        Ok(result)
    }

    fn admit_local(
        &self,
        key: ResourceCacheKey,
        budget: ResourcePrepareBudget,
        caller: &OperationContext,
    ) -> Result<Admission<'_>, Error> {
        let mut state = lock(&self.state);
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        if let Some(entry) = state.ready.get_mut(&key) {
            entry.used = tick;
            let value = entry.value.clone();
            state.stats.cache_hits = state.stats.cache_hits.wrapping_add(1);
            return Ok(Admission::Ready(value));
        }
        let waiter = state.next_waiter.checked_add(1).ok_or_else(budget_error)?;
        state.next_waiter = waiter;
        if let Some(flight) = state.flights.get(&key).cloned() {
            {
                let mut flight_state = lock(&flight.state);
                if flight.context.cancellation.is_cancelled() {
                    return Err(error(Code::Busy, "cancelled preparation is still exiting"));
                }
                if flight_state.waiters.len() >= self.limits.max_waiters_per_key {
                    return Err(budget_error());
                }
                flight_state.waiters.insert(
                    waiter,
                    Waiter {
                        cancellation: caller.cancellation.clone(),
                        waker: None,
                    },
                );
            }
            state.stats.shared_waits = state.stats.shared_waits.wrapping_add(1);
            return Ok(Admission::Flight(ReadGuard {
                cache: self,
                key,
                flight,
                waiter,
                leader: false,
            }));
        }
        if self.limits.max_waiters_per_key == 0 || state.flights.len() >= self.limits.max_inflight {
            return Err(budget_error());
        }
        self.reserve(&mut state, key.class, budget)?;
        let mut context = OperationContext::default().with_priority(caller.priority);
        context.byte_budget = caller.byte_budget;
        let flight = Arc::new(Flight {
            budget,
            context,
            state: Mutex::new(FlightState {
                outcome: FlightOutcome::Preparing,
                waiters: BTreeMap::from([(
                    waiter,
                    Waiter {
                        cancellation: caller.cancellation.clone(),
                        waker: None,
                    },
                )]),
            }),
        });
        state.flights.insert(key, flight.clone());
        state.stats.preparations = state.stats.preparations.wrapping_add(1);
        Ok(Admission::Flight(ReadGuard {
            cache: self,
            key,
            flight,
            waiter,
            leader: true,
        }))
    }

    fn reservation_plan(
        &self,
        state: &CacheState,
        class: ResourceCacheClass,
        budget: ResourcePrepareBudget,
    ) -> Result<ReservationPlan, Error> {
        let mut projected = state.stats;
        add_reservation(&mut projected, class, budget)?;
        let mut entries = state.ready.len() + state.flights.len() + 1;
        let mut candidates: Vec<_> = state
            .ready
            .iter()
            .filter(|(_, entry)| entry.unreferenced())
            .map(|(key, entry)| (*key, entry.used, entry.bytes))
            .collect();
        candidates.sort_by_key(|(_, used, _)| *used);
        let mut victims = Vec::new();
        for &(key, _, bytes) in &candidates {
            if self.fits(&projected, entries) {
                break;
            }
            subtract_resident(&mut projected, key.class, bytes);
            entries -= 1;
            victims.push(key);
        }
        if !self.fits(&projected, entries) {
            return Err(budget_error());
        }
        Ok(ReservationPlan {
            victims,
            _candidates: candidates,
        })
    }
    fn reserve(
        &self,
        state: &mut CacheState,
        class: ResourceCacheClass,
        budget: ResourcePrepareBudget,
    ) -> Result<(), Error> {
        let plan = self.reservation_plan(state, class, budget)?;
        for key in plan.victims {
            remove_ready(state, key);
        }
        add_reservation(&mut state.stats, class, budget)?;
        Ok(())
    }

    fn fits(&self, stats: &ResourceCacheStats, entries: usize) -> bool {
        let raw = stats.raw_bytes.checked_add(stats.reserved_raw_bytes);
        let decoded = stats
            .decoded_bytes
            .checked_add(stats.reserved_decoded_bytes);
        raw.is_some_and(|n| n <= self.limits.max_raw_bytes)
            && decoded.is_some_and(|n| n <= self.limits.max_decoded_bytes)
            && stats.scratch_bytes <= self.limits.max_scratch_bytes
            && total_bytes(stats).is_some_and(|n| n <= self.limits.max_total_bytes)
            && entries <= self.limits.max_entries
    }

    fn complete(
        &self,
        guard: &ReadGuard<'_>,
        mut result: Result<ResourceCacheValue, Error>,
        raw_proof: Option<VerifiedBlob>,
    ) -> Result<ResourceCacheValue, Error> {
        let mut retired_result = None;
        let wake = {
            let mut state = lock(&self.state);
            let mut flight = lock(&guard.flight.state);
            if !state
                .flights
                .get(&guard.key)
                .is_some_and(|v| Arc::ptr_eq(v, &guard.flight))
            {
                return Err(cancelled());
            }
            if flight
                .waiters
                .values()
                .all(|w| w.cancellation.is_cancelled())
            {
                guard.flight.context.cancellation.cancel();
                if self.managed.is_some() {
                    retired_result = Some(std::mem::replace(&mut result, Err(cancelled())));
                } else {
                    result = Err(cancelled());
                }
            }
            state.flights.remove(&guard.key);
            subtract_reservation(&mut state.stats, guard.key.class, guard.flight.budget);
            if let Ok(value) = &result {
                let bytes = value.retained_bytes();
                match guard.key.class {
                    ResourceCacheClass::Raw => state.stats.raw_bytes += bytes,
                    _ => state.stats.decoded_bytes += bytes,
                }
                let used = state.tick;
                state.ready.insert(
                    guard.key,
                    ReadyEntry {
                        value: value.clone(),
                        raw_proof,
                        bytes,
                        used,
                    },
                );
            }
            flight.outcome = FlightOutcome::Finished(result.clone());
            waiter_wakers(&mut flight, self.managed.is_some())
        };
        drop(retired_result);
        for waker in wake {
            waker.wake();
        }
        result
    }
}

impl ReadGuard<'_> {
    fn register_waker(&self, waker: &Waker) {
        if self.cache.managed.is_some() {
            let fresh = waker.clone();
            let retired = {
                let mut state = lock(&self.flight.state);
                state
                    .waiters
                    .get_mut(&self.waiter)
                    .unwrap()
                    .waker
                    .replace(fresh)
            };
            drop(retired); // arbitrary RawWaker Drop occurs outside flight/cache locks
        } else {
            lock(&self.flight.state)
                .waiters
                .get_mut(&self.waiter)
                .unwrap()
                .waker = Some(waker.clone());
        }
    }
}
fn waiter_wakers(state: &mut FlightState, strict: bool) -> Vec<Waker> {
    if strict {
        state
            .waiters
            .values_mut()
            .filter_map(|w| w.waker.take())
            .collect()
    } else {
        state
            .waiters
            .values()
            .filter_map(|w| w.waker.clone())
            .collect()
    }
}

impl Drop for ReadGuard<'_> {
    fn drop(&mut self) {
        let mut retired_waiter = None;
        let wake = {
            let mut state = lock(&self.cache.state);
            let mut flight = lock(&self.flight.state);
            if self.cache.managed.is_some() {
                retired_waiter = flight.waiters.remove(&self.waiter);
            } else {
                flight.waiters.remove(&self.waiter);
            }
            if flight
                .waiters
                .values()
                .all(|w| w.cancellation.is_cancelled())
            {
                self.flight.context.cancellation.cancel();
            }
            if self.leader && matches!(flight.outcome, FlightOutcome::Preparing) {
                // A forced Future drop cannot transfer a non-Send, borrowing producer. Release
                // its reservation and let remaining consumers elect a fresh local producer.
                if state
                    .flights
                    .get(&self.key)
                    .is_some_and(|v| Arc::ptr_eq(v, &self.flight))
                {
                    state.flights.remove(&self.key);
                    subtract_reservation(&mut state.stats, self.key.class, self.flight.budget);
                    state.stats.abandoned_flights = state.stats.abandoned_flights.wrapping_add(1);
                }
                flight.outcome = FlightOutcome::Abandoned;
            }
            waiter_wakers(&mut flight, self.cache.managed.is_some())
        };
        drop(retired_waiter);
        for waker in wake {
            waker.wake();
        }
    }
}

fn checked_value_budget(
    value: ResourceCacheValue,
    budget: ResourcePrepareBudget,
) -> Result<ResourceCacheValue, Error> {
    if value.retained_bytes() > budget.value_bytes {
        Err(budget_error())
    } else {
        Ok(value)
    }
}

fn total_bytes(stats: &ResourceCacheStats) -> Option<u64> {
    stats
        .raw_bytes
        .checked_add(stats.decoded_bytes)?
        .checked_add(stats.reserved_raw_bytes)?
        .checked_add(stats.reserved_decoded_bytes)?
        .checked_add(stats.scratch_bytes)
}

fn add_reservation(
    stats: &mut ResourceCacheStats,
    class: ResourceCacheClass,
    budget: ResourcePrepareBudget,
) -> Result<(), Error> {
    let slot = match class {
        ResourceCacheClass::Raw => &mut stats.reserved_raw_bytes,
        _ => &mut stats.reserved_decoded_bytes,
    };
    *slot = slot
        .checked_add(budget.value_bytes)
        .ok_or_else(budget_error)?;
    stats.scratch_bytes = stats
        .scratch_bytes
        .checked_add(budget.scratch_bytes)
        .ok_or_else(budget_error)?;
    Ok(())
}

fn subtract_reservation(
    stats: &mut ResourceCacheStats,
    class: ResourceCacheClass,
    budget: ResourcePrepareBudget,
) {
    match class {
        ResourceCacheClass::Raw => stats.reserved_raw_bytes -= budget.value_bytes,
        _ => stats.reserved_decoded_bytes -= budget.value_bytes,
    }
    stats.scratch_bytes -= budget.scratch_bytes;
}

fn subtract_resident(stats: &mut ResourceCacheStats, class: ResourceCacheClass, bytes: u64) {
    match class {
        ResourceCacheClass::Raw => stats.raw_bytes -= bytes,
        _ => stats.decoded_bytes -= bytes,
    }
}

fn take_ready(state: &mut CacheState, key: ResourceCacheKey) -> Option<ReadyEntry> {
    let entry = state.ready.remove(&key)?;
    subtract_resident(&mut state.stats, key.class, entry.bytes);
    state.stats.evictions = state.stats.evictions.wrapping_add(1);
    Some(entry)
}
fn remove_ready(state: &mut CacheState, key: ResourceCacheKey) {
    // Original None path keeps its original immediate local retirement.
    drop(take_ready(state, key));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::{
        pin::Pin,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        task::{Context, Wake},
    };

    fn managed_limits() -> ResourceCacheLimits {
        ResourceCacheLimits {
            max_raw_bytes: 8,
            max_decoded_bytes: 4096,
            max_scratch_bytes: 64,
            max_total_bytes: 8192,
            max_entries: 4,
            max_inflight: 2,
            max_waiters_per_key: 4,
        }
    }
    fn managed_cache(extra: u64) -> (ResourceCache, ManagedSourceAdmission) {
        let limits = managed_limits();
        let control = ResourceCache::managed_control_upper_bytes(limits).unwrap();
        let domain = ManagedSourceAdmission::new(
            ManagedSourceAdmission::control_layout_bytes().unwrap() + control + extra,
        )
        .unwrap();
        (
            ResourceCache::new_with_managed_admission(limits, domain.clone()).unwrap(),
            domain,
        )
    }
    #[test]
    fn managed_atomic_add_known_exact_quota_and_overflow_preserve_receipt() {
        let (cache, domain) = managed_cache(17);
        let scope = cache.managed_scope().unwrap();
        let initial = scope.snapshot().unwrap();
        scope.atomic_add_known(17).unwrap();
        let full = scope.snapshot().unwrap();
        assert_eq!(full.live_reserved_bytes, initial.live_reserved_bytes + 17);
        assert_eq!(full.active_receipts, initial.active_receipts);
        let amount = scope.reserved_bytes().unwrap();
        assert!(matches!(
            scope.atomic_add_known(1),
            Err(ManagedSourceAdmissionError::LimitExceeded { .. })
        ));
        assert_eq!(scope.snapshot().unwrap(), full);
        assert_eq!(scope.reserved_bytes().unwrap(), amount);
        assert_eq!(
            scope.atomic_add_known(u64::MAX),
            Err(ManagedSourceAdmissionError::Overflow)
        );
        assert_eq!(scope.snapshot().unwrap(), full);
        assert!(scope.same_domain(&domain));
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn managed_atomic_add_known_real_concurrent_calls_never_lose_amounts() {
        let (cache, domain) = managed_cache(16);
        let scope = cache.managed_scope().unwrap();
        let initial = scope.snapshot().unwrap();
        let start = Arc::new(std::sync::Barrier::new(17));
        let workers: Vec<_> = (0..16)
            .map(|_| {
                let (scope, start) = (scope.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    scope.atomic_add_known(1)
                })
            })
            .collect();
        start.wait();
        for worker in workers {
            worker.join().unwrap().unwrap();
        }
        let full = domain.snapshot().unwrap();
        assert_eq!(full.live_reserved_bytes, initial.live_reserved_bytes + 16);
        assert_eq!(full.active_receipts, initial.active_receipts);
        assert!(scope.atomic_add_known(1).is_err());
        assert_eq!(scope.snapshot().unwrap(), full);
    }

    #[test]
    fn managed_constructor_controls_precede_allocation_and_none_keeps_local_behavior() {
        let limits = managed_limits();
        let bytes = ResourceCache::managed_control_upper_bytes(limits).unwrap();
        let domain = ManagedSourceAdmission::new(
            ManagedSourceAdmission::control_layout_bytes().unwrap() + bytes - 1,
        )
        .unwrap();
        let before = domain.snapshot().unwrap();
        assert_eq!(
            ResourceCache::new_with_managed_admission(limits, domain.clone())
                .unwrap_err()
                .code(),
            Code::BudgetExceeded
        );
        assert_eq!(domain.snapshot().unwrap(), before);
        let (cache, domain) = managed_cache(1024);
        let scope = cache.managed_scope().unwrap();
        assert!(scope.same_domain(&domain));
        assert_eq!(scope.reserved_bytes().unwrap(), bytes);
        assert_eq!(
            scope.metadata_upper_bytes(),
            arc_layout_bytes::<ManagedCacheKeeper>().unwrap()
        );
        let plain = ResourceCache::new(limits);
        assert!(plain.managed_scope().is_none());
        assert_eq!(
            cache.settled_residency_upper_bytes().unwrap()
                - plain.settled_residency_upper_bytes().unwrap(),
            scope.metadata_upper_bytes()
        );
        let overflow = ResourceCacheLimits {
            max_entries: usize::MAX,
            ..limits
        };
        assert_eq!(
            ResourceCache::managed_control_upper_bytes(overflow)
                .unwrap_err()
                .code(),
            Code::BudgetExceeded
        );
    }
    #[test]
    fn managed_same_key_real_leader_and_follower_charge_one_envelope() {
        let (cache, domain) = managed_cache(4096);
        let before = domain.snapshot().unwrap();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 3),
            OperationContext::default(),
            |cx| gated(&gate, cx),
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 7),
            OperationContext::default(),
            |_| async { panic!("follower producer") },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        let admitted = domain.snapshot().unwrap();
        assert!(admitted.live_reserved_bytes >= before.live_reserved_bytes + 7);
        assert_eq!(admitted.active_receipts, 1);
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        assert_eq!(domain.snapshot().unwrap(), admitted);
        gate.release();
        let a = ready(poll_once(first.as_mut(), &wake)).unwrap();
        let b = ready(poll_once(second.as_mut(), &wake)).unwrap();
        assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
        assert_eq!(cache.stats().shared_waits, 1);
        let hit = pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { panic!("cache hit producer") },
        ))
        .unwrap();
        assert_eq!(domain.snapshot().unwrap(), admitted);
        drop((a, b, hit, first, second));
        cache.clear_unused();
        assert_eq!(cache.stats().entries, 0);
        assert_eq!(
            domain.snapshot().unwrap(),
            admitted,
            "scratch/value envelope is deliberately retained after eviction"
        );
        drop(cache);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            before.control_reserve_bytes
        );
    }
    #[test]
    fn managed_global_refusal_does_not_evict_or_change_the_local_lru() {
        let (cache, domain) = managed_cache(4096);
        for bytes in [b"aaaa", b"bbbb"] {
            drop(
                pollster::block_on(cache.get_or_prepare(
                    raw_key(bytes),
                    reservation(4, 0),
                    OperationContext::default(),
                    |_| async { Ok(raw(bytes)) },
                ))
                .unwrap(),
            );
        }
        let before_cache = cache.stats();
        let before_keys = {
            let state = lock(&cache.state);
            state
                .ready
                .iter()
                .map(|(k, v)| (*k, v.used))
                .collect::<Vec<_>>()
        };
        let snap = domain.snapshot().unwrap();
        let _fill = domain
            .reserve(snap.limit_bytes - snap.live_reserved_bytes)
            .unwrap();
        let full = domain.snapshot().unwrap();
        let denied = pollster::block_on(cache.get_or_prepare(
            raw_key(b"cccc"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { panic!("global refusal must precede producer") },
        ));
        assert_eq!(denied.unwrap_err().code(), Code::BudgetExceeded);
        assert_eq!(cache.stats(), before_cache);
        assert_eq!(domain.snapshot().unwrap(), full);
        assert_eq!(
            {
                let state = lock(&cache.state);
                state
                    .ready
                    .iter()
                    .map(|(k, v)| (*k, v.used))
                    .collect::<Vec<_>>()
            },
            before_keys
        );
    }
    #[test]
    fn managed_local_refusal_retires_temporary_receipt_outside_mutexes() {
        let (cache, domain) = managed_cache(4096);
        let before = domain.snapshot().unwrap();
        let refused = pollster::block_on(cache.get_or_prepare(
            raw_key(b"too large"),
            reservation(9, 0),
            OperationContext::default(),
            |_| async { panic!("local limit") },
        ));
        assert_eq!(refused.unwrap_err().code(), Code::BudgetExceeded);
        let after = domain.snapshot().unwrap();
        assert_eq!(after.live_reserved_bytes, before.live_reserved_bytes);
        assert_eq!(after.active_receipts, before.active_receipts);
        assert_eq!(cache.stats().total_bytes, 0);
        assert_eq!(cache.stats().preparations, 0);
        assert!(cache.state.try_lock().is_ok());
        assert!(
            cache
                .managed
                .as_ref()
                .unwrap()
                .inner
                .gate
                .try_lock()
                .is_ok()
        );
        assert!(
            cache
                .managed
                .as_ref()
                .unwrap()
                .inner
                .receipt
                .try_lock()
                .is_ok()
        );
    }
    #[test]
    fn managed_tiny_control_vectors_and_lru_retirement_keep_exact_authority() {
        for count in [1usize, 2] {
            let limits = ResourceCacheLimits {
                max_entries: count,
                max_inflight: 1,
                max_waiters_per_key: 1,
                max_raw_bytes: 4 * count as u64,
                ..managed_limits()
            };
            let control = ResourceCache::managed_control_upper_bytes(limits).unwrap();
            let vectors = 4
                * (std::mem::size_of::<(ResourceCacheKey, u64, u64)>()
                    + 2 * std::mem::size_of::<ResourceCacheKey>()
                    + std::mem::size_of::<ReadyEntry>()) as u64;
            assert!(control >= vectors);
            let domain = ManagedSourceAdmission::new(
                ManagedSourceAdmission::control_layout_bytes().unwrap() + control + 8192,
            )
            .unwrap();
            let cache = ResourceCache::new_with_managed_admission(limits, domain.clone()).unwrap();
            for bytes in [b"aaaa", b"bbbb"].into_iter().take(count) {
                drop(
                    pollster::block_on(cache.get_or_prepare(
                        raw_key(bytes),
                        reservation(4, 0),
                        OperationContext::default(),
                        |_| async { Ok(raw(bytes)) },
                    ))
                    .unwrap(),
                );
            }
            let live = domain.snapshot().unwrap().live_reserved_bytes;
            drop(
                pollster::block_on(cache.get_or_prepare(
                    raw_key(b"cccc"),
                    reservation(4, 0),
                    OperationContext::default(),
                    |_| async {
                        assert!(cache.state.try_lock().is_ok());
                        assert!(
                            cache
                                .managed
                                .as_ref()
                                .unwrap()
                                .inner
                                .gate
                                .try_lock()
                                .is_ok()
                        );
                        assert!(
                            cache
                                .managed
                                .as_ref()
                                .unwrap()
                                .inner
                                .receipt
                                .try_lock()
                                .is_ok()
                        );
                        assert!(
                            !lock(&cache.state).ready.contains_key(&raw_key(b"aaaa")),
                            "same original LRU victim"
                        );
                        Ok(raw(b"cccc"))
                    },
                ))
                .unwrap(),
            );
            assert_eq!(cache.stats().evictions, 1);
            assert_eq!(cache.stats().entries, count);
            assert!(domain.snapshot().unwrap().live_reserved_bytes > live);
            cache.clear_unused();
            assert_eq!(cache.stats().entries, 0);
            assert_eq!(cache.stats().total_bytes, 0);
            assert!(
                domain.snapshot().unwrap().live_reserved_bytes > live,
                "clear only retires payload; aggregate stays held"
            );
        }
    }
    struct ManagedDropProbe<'a> {
        domain: ManagedSourceAdmission,
        cache: &'a ResourceCache,
        base: u64,
        saw: &'a AtomicBool,
    }
    impl Future for ManagedDropProbe<'_> {
        type Output = Result<ResourceCacheValue, Error>;
        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            Poll::Pending
        }
    }
    impl Drop for ManagedDropProbe<'_> {
        fn drop(&mut self) {
            assert!(self.domain.snapshot().unwrap().live_reserved_bytes >= self.base + 4 + 32);
            assert!(self.cache.state.try_lock().is_ok());
            assert!(
                self.cache
                    .managed
                    .as_ref()
                    .unwrap()
                    .inner
                    .gate
                    .try_lock()
                    .is_ok()
            );
            self.saw.store(true, Ordering::SeqCst);
        }
    }
    #[test]
    fn managed_forced_drop_and_cancellation_keep_charge_through_real_producer_drop() {
        for cancel in [false, true] {
            let (cache, domain) = managed_cache(8192);
            let base = domain.snapshot().unwrap().live_reserved_bytes;
            let saw = AtomicBool::new(false);
            let wake = Arc::new(WakeCount::default());
            let caller = OperationContext::default();
            let d = domain.clone();
            let c = &cache;
            let mut future = Box::pin(cache.get_or_prepare(
                raw_key(b"data"),
                reservation(4, 32),
                caller.clone(),
                |_| ManagedDropProbe {
                    domain: d,
                    cache: c,
                    base,
                    saw: &saw,
                },
            ));
            assert!(poll_once(future.as_mut(), &wake).is_pending());
            let admitted = domain.snapshot().unwrap().live_reserved_bytes;
            if cancel {
                caller.cancellation.cancel();
                cache.wake_cancelled_waiters();
                assert_eq!(
                    ready(poll_once(future.as_mut(), &wake)).unwrap_err().code(),
                    Code::Cancelled
                );
            }
            drop(future);
            assert!(saw.load(Ordering::SeqCst));
            assert_eq!(cache.stats().inflight, 0);
            assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, admitted);
            drop(cache);
            assert_eq!(
                domain.snapshot().unwrap().live_reserved_bytes,
                domain.snapshot().unwrap().control_reserve_bytes
            );
        }
    }
    struct ManagedReenterWake {
        cache: std::sync::Weak<ResourceCache>,
        saw: Arc<AtomicBool>,
    }
    #[expect(
        clippy::manual_noop_waker,
        reason = "The owned waker's Drop probes lock release; the static noop waker cannot exercise that invariant"
    )]
    impl Wake for ManagedReenterWake {
        fn wake(self: Arc<Self>) {}
    }
    impl Drop for ManagedReenterWake {
        fn drop(&mut self) {
            let cache = self.cache.upgrade().unwrap();
            assert!(
                cache.state.try_lock().is_ok(),
                "RawWaker destructor must be outside cache lock"
            );
            assert!(
                cache
                    .managed
                    .as_ref()
                    .unwrap()
                    .inner
                    .gate
                    .try_lock()
                    .is_ok()
            );
            assert!(
                cache
                    .managed
                    .as_ref()
                    .unwrap()
                    .inner
                    .receipt
                    .try_lock()
                    .is_ok()
            );
            self.saw.store(true, Ordering::SeqCst);
        }
    }
    #[test]
    fn managed_forced_guard_drop_runs_last_waker_destructor_outside_all_cache_locks() {
        let (cache, domain) = managed_cache(8192);
        let cache = Arc::new(cache);
        let saw = Arc::new(AtomicBool::new(false));
        let waker = Waker::from(Arc::new(ManagedReenterWake {
            cache: Arc::downgrade(&cache),
            saw: saw.clone(),
        }));
        let mut future = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| std::future::pending(),
        ));
        assert!(
            future
                .as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        let admitted = domain.snapshot().unwrap().live_reserved_bytes;
        drop(waker);
        assert!(!saw.load(Ordering::SeqCst));
        drop(future);
        assert!(saw.load(Ordering::SeqCst));
        assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, admitted);
    }

    #[test]
    fn managed_failed_producer_retains_conservative_reservation_and_can_retry() {
        let (cache, domain) = managed_cache(8192);
        let before = domain.snapshot().unwrap().live_reserved_bytes;
        let failure = pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 32),
            OperationContext::default(),
            |_| async { Err(error(Code::InvalidRequest, "producer failed")) },
        ));
        assert_eq!(failure.unwrap_err().code(), Code::InvalidRequest);
        let failed = domain.snapshot().unwrap().live_reserved_bytes;
        assert!(failed > before);
        assert_eq!(cache.stats().total_bytes, 0);
        drop(
            pollster::block_on(cache.get_or_prepare(
                raw_key(b"data"),
                reservation(4, 0),
                OperationContext::default(),
                |_| async { Ok(raw(b"data")) },
            ))
            .unwrap(),
        );
        assert!(domain.snapshot().unwrap().live_reserved_bytes > failed);
        assert_eq!(cache.stats().preparations, 2);
    }
    #[test]
    fn managed_entry_atomic_cover_and_last_scope_owner_keep_all_amounts() {
        let (cache, domain) = managed_cache(4096);
        let scope = cache.managed_scope().unwrap();
        let mut entry = domain.reserve(64).unwrap();
        let before = domain.snapshot().unwrap();
        let merged = cache
            .cover_managed_with(&mut entry, scope.reserved_bytes().unwrap())
            .unwrap();
        assert!(!entry.is_active());
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            before.live_reserved_bytes
        );
        assert_eq!(domain.snapshot().unwrap().active_receipts, 1);
        drop(entry);
        let held = domain.snapshot().unwrap().live_reserved_bytes;
        drop(cache);
        drop(scope);
        assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, held);
        let wanted = merged.reserved_bytes().unwrap() + 100;
        merged.grow_cover(wanted).unwrap();
        assert_eq!(merged.reserved_bytes().unwrap(), wanted);
        drop(merged);
        assert_eq!(
            domain.snapshot().unwrap().live_reserved_bytes,
            before.control_reserve_bytes
        );
    }
    #[test]
    fn managed_cover_failure_is_atomic_for_cache_entry_and_foreign_domain() {
        let (cache, domain) = managed_cache(1024);
        let mut entry = domain.reserve(8).unwrap();
        let before = domain.snapshot().unwrap();
        let old = cache.managed_scope().unwrap().reserved_bytes().unwrap();
        assert!(matches!(
            cache.cover_managed_with(&mut entry, u64::MAX),
            Err(ManagedSourceAdmissionError::Overflow
                | ManagedSourceAdmissionError::LimitExceeded { .. })
        ));
        assert!(entry.is_active());
        assert_eq!(entry.reserved_bytes(), 8);
        assert_eq!(domain.snapshot().unwrap(), before);
        assert_eq!(
            cache.managed_scope().unwrap().reserved_bytes().unwrap(),
            old
        );
        let other = ManagedSourceAdmission::new(512).unwrap();
        let mut foreign = other.reserve(1).unwrap();
        let other_before = other.snapshot().unwrap();
        assert!(matches!(
            cache.cover_managed_with(&mut foreign, old),
            Err(ManagedSourceAdmissionError::WrongDomain)
        ));
        assert_eq!(other.snapshot().unwrap(), other_before);
        assert_eq!(domain.snapshot().unwrap(), before);
    }

    #[test]
    fn gaussian_decode_is_shared_only_for_the_same_proven_source_and_format() {
        let cloud = || {
            GaussianCloud::new(
                vec![cell_3d::gaussian::GaussianSplat {
                    position: [0.; 3],
                    scale: [1.; 3],
                    rotation_wxyz: [1., 0., 0., 0.],
                    opacity: 1.,
                    sh: [[0.; 3]; 16],
                }],
                0,
            )
            .unwrap()
        };
        let bytes: Arc<[u8]> = vec![1_u8; 32].into();
        let digest = BlobId::for_bytes(&bytes);
        let proof = VerifiedBlob::verify(&bytes, digest).unwrap();
        let cache = ResourceCache::default();
        let first = pollster::block_on(cache.get_or_prepare_gaussian(
            bytes.clone(),
            proof.clone(),
            GaussianSourceFormat::Splat,
            1,
            OperationContext::default(),
            |_, _| async { Ok(cloud()) },
        ))
        .unwrap();
        let second = pollster::block_on(cache.get_or_prepare_gaussian(
            bytes.clone(),
            proof.clone(),
            GaussianSourceFormat::Splat,
            1,
            OperationContext::default(),
            |_, _| async { panic!("a cache hit must not decode again") },
        ))
        .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(cache.stats().preparations, 1);
        assert_eq!(cache.stats().cache_hits, 1);

        let copied: Arc<[u8]> = bytes.to_vec().into();
        assert_eq!(
            pollster::block_on(cache.get_or_prepare_gaussian(
                copied,
                proof.clone(),
                GaussianSourceFormat::Splat,
                1,
                OperationContext::default(),
                |_, _| async { Ok(cloud()) },
            ))
            .unwrap_err()
            .code(),
            Code::InvalidRequest
        );
        assert!(
            pollster::block_on(cache.get_or_prepare_gaussian(
                bytes,
                proof,
                GaussianSourceFormat::Ply,
                1,
                OperationContext::default(),
                |_, _| async { Err(error(Code::InvalidRequest, "different format")) },
            ))
            .is_err()
        );
    }

    #[test]
    fn tiny_non_splat_gaussian_fits_a_small_decoded_budget() {
        for format in [GaussianSourceFormat::Ply, GaussianSourceFormat::Ksplat] {
            let bytes: Arc<[u8]> = vec![1; 32].into();
            let proof = VerifiedBlob::verify(&bytes, BlobId::for_bytes(&bytes)).unwrap();
            let cache = ResourceCache::new(ResourceCacheLimits {
                max_decoded_bytes: 2048,
                max_total_bytes: 4096,
                ..Default::default()
            });
            let result = pollster::block_on(cache.get_or_prepare_gaussian(
                bytes,
                proof,
                format,
                1,
                OperationContext::default(),
                |_, _| async {
                    Ok(GaussianCloud::new(
                        vec![cell_3d::gaussian::GaussianSplat {
                            position: [0.; 3],
                            scale: [1.; 3],
                            rotation_wxyz: [1., 0., 0., 0.],
                            opacity: 1.,
                            sh: [[0.; 3]; 16],
                        }],
                        0,
                    )
                    .unwrap())
                },
            ));
            assert!(
                result.is_ok(),
                "tiny {format:?} should fit its actual reservation: {result:?}"
            );
        }
    }

    #[test]
    fn gaussian_producer_cannot_exceed_declared_point_capacity() {
        let bytes: Arc<[u8]> = vec![1; 32].into();
        let proof = VerifiedBlob::verify(&bytes, BlobId::for_bytes(&bytes)).unwrap();
        let cache = ResourceCache::default();
        let result = pollster::block_on(cache.get_or_prepare_gaussian(
            bytes,
            proof,
            GaussianSourceFormat::Ply,
            1,
            OperationContext::default(),
            |_, _| async {
                Ok(GaussianCloud::new(
                    vec![
                        cell_3d::gaussian::GaussianSplat {
                            position: [0.; 3],
                            scale: [1.; 3],
                            rotation_wxyz: [1., 0., 0., 0.],
                            opacity: 1.,
                            sh: [[0.; 3]; 16],
                        };
                        2
                    ],
                    0,
                )
                .unwrap())
            },
        ));
        assert_eq!(result.unwrap_err().code(), Code::BudgetExceeded);
        assert_eq!(cache.stats().decoded_bytes, 0);
    }

    fn raw_key(bytes: &[u8]) -> ResourceCacheKey {
        ResourceCacheKey {
            class: ResourceCacheClass::Raw,
            digest: BlobId::for_bytes(bytes),
        }
    }
    fn reservation(value_bytes: u64, scratch_bytes: u64) -> ResourcePrepareBudget {
        ResourcePrepareBudget {
            value_bytes,
            scratch_bytes,
        }
    }
    fn raw(bytes: &[u8]) -> ResourceCacheValue {
        ResourceCacheValue::Raw(Arc::from(bytes))
    }
    #[test]
    fn settled_residency_includes_ready_management_and_keeps_payload_charged() {
        let cache = ResourceCache::default();
        let empty = cache.settled_residency_upper_bytes().unwrap();
        assert!(empty >= std::mem::size_of::<ResourceCache>() as u64);
        let value = pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"data")) },
        ))
        .unwrap();
        let occupied = cache.settled_residency_upper_bytes().unwrap();
        assert!(occupied > empty + cache.stats().total_bytes);
        cache.clear_unused();
        assert_eq!(cache.settled_residency_upper_bytes().unwrap(), occupied);
        drop(value);
        cache.clear_unused();
        assert_eq!(cache.settled_residency_upper_bytes().unwrap(), empty);
    }
    #[test]
    fn settled_residency_rejects_a_real_inflight_then_recovers_after_drain() {
        let cache = ResourceCache::default();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let mut pending = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |context| gated(&gate, context),
        ));
        assert!(poll_once(pending.as_mut(), &wake).is_pending());
        assert_eq!(
            cache.settled_residency_upper_bytes().unwrap_err().code(),
            Code::Busy
        );
        gate.release();
        let _value = ready(poll_once(pending.as_mut(), &wake)).unwrap();
        assert_eq!(cache.stats().inflight, 0);
        assert!(cache.settled_residency_upper_bytes().is_ok());
    }
    #[test]
    fn settled_residency_checked_sum_does_not_wrap_payload_accounting() {
        let cache = ResourceCache::default();
        let mut state = lock(&cache.state);
        state.stats.raw_bytes = u64::MAX;
        state.stats.decoded_bytes = 1;
        drop(state);
        assert_eq!(
            cache.settled_residency_upper_bytes().unwrap_err().code(),
            Code::BudgetExceeded
        );
    }
    #[test]
    fn settled_residency_includes_each_verified_mip_control_owner() {
        use cell_3d::asset::{
            BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
        };
        let pixels = vec![255u8; 84];
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&pixels),
                len: 84,
            }],
            mips: [(4, 0, 64), (2, 64, 16), (1, 80, 4)]
                .into_iter()
                .map(|(edge, offset, len)| TextureMip {
                    width: edge,
                    height: edge,
                    chunks: vec![BlobSpan {
                        role: "pixels".into(),
                        offset,
                        len,
                    }],
                })
                .collect(),
        };
        let cache = ResourceCache::default();
        let key = ResourceCacheKey {
            class: ResourceCacheClass::Mips,
            digest: texture.mip_fingerprint().unwrap(),
        };
        let value = pollster::block_on(cache.get_or_prepare(
            key,
            reservation(4096, 0),
            OperationContext::default(),
            |_| async {
                Ok(ResourceCacheValue::Mips(Arc::new(
                    texture
                        .decode_verified_mips(84, |_| Some(pixels.as_slice()))
                        .unwrap(),
                )))
            },
        ))
        .unwrap();
        let ResourceCacheValue::Mips(mips) = &value else {
            panic!()
        };
        assert_eq!(mips.len(), 3);
        let upper = cache.settled_residency_upper_bytes().unwrap();
        assert!(
            upper
                >= cache.stats().total_bytes
                    + std::mem::size_of::<ResourceCache>() as u64
                    + 5 * 4 * std::mem::size_of::<usize>() as u64
        );
    }
    fn tiny_cache() -> ResourceCache {
        ResourceCache::new(ResourceCacheLimits {
            max_raw_bytes: 8,
            max_decoded_bytes: 4096,
            max_scratch_bytes: 64,
            max_total_bytes: 8192,
            max_entries: 4,
            max_inflight: 2,
            max_waiters_per_key: 4,
        })
    }
    #[derive(Default)]
    struct WakeCount(AtomicUsize);
    impl Wake for WakeCount {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    fn poll_once<F: Future>(future: Pin<&mut F>, wake: &Arc<WakeCount>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(&Waker::from(wake.clone())))
    }
    fn ready<T>(poll: Poll<T>) -> T {
        match poll {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("expected completed cache call"),
        }
    }
    #[derive(Default)]
    struct Gate {
        open: AtomicBool,
        calls: AtomicUsize,
        waker: Mutex<Option<Waker>>,
        shared: Mutex<Option<CancellationToken>>,
    }
    impl Gate {
        fn release(&self) {
            self.open.store(true, Ordering::SeqCst);
            let wake = lock(&self.waker).take();
            if let Some(wake) = wake {
                wake.wake();
            }
        }
        fn shared_cancelled(&self) -> bool {
            lock(&self.shared).as_ref().unwrap().is_cancelled()
        }
    }
    async fn gated(gate: &Gate, context: OperationContext) -> Result<ResourceCacheValue, Error> {
        gate.calls.fetch_add(1, Ordering::SeqCst);
        *lock(&gate.shared) = Some(context.cancellation.clone());
        poll_fn(|cx| {
            *lock(&gate.waker) = Some(cx.waker().clone());
            if gate.open.load(Ordering::SeqCst) {
                Poll::Ready(Ok(raw(b"data")))
            } else {
                Poll::Pending
            }
        })
        .await
    }

    #[test]
    fn concurrent_consumers_prepare_once_and_share_one_charged_allocation() {
        let cache = tiny_cache();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let followers_prepared = AtomicUsize::new(0);
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 3),
            OperationContext::default(),
            |context| gated(&gate, context),
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 7),
            OperationContext::default(),
            |_| async {
                followers_prepared.fetch_add(1, Ordering::SeqCst);
                Ok(raw(b"data"))
            },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        assert_eq!(cache.stats().reserved_raw_bytes, 4);
        assert_eq!(
            cache.stats().scratch_bytes,
            3,
            "followers do not reserve a second producer"
        );
        gate.release();
        let a = ready(poll_once(first.as_mut(), &wake)).unwrap();
        let b = ready(poll_once(second.as_mut(), &wake)).unwrap();
        let (ResourceCacheValue::Raw(a), ResourceCacheValue::Raw(b)) = (&a, &b) else {
            panic!()
        };
        assert!(Arc::ptr_eq(a, b));
        assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
        assert_eq!(followers_prepared.load(Ordering::SeqCst), 0);
        assert_eq!(cache.stats().preparations, 1);
        assert_eq!(cache.stats().shared_waits, 1);
        assert_eq!(cache.stats().raw_bytes, 4);
        assert_eq!(cache.stats().scratch_bytes, 0);
        cache.clear_unused();
        assert_eq!(
            cache.stats().raw_bytes,
            4,
            "live output Arcs remain charged"
        );
    }

    #[test]
    fn cancelled_follower_cannot_cancel_an_interested_leader() {
        let cache = tiny_cache();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let caller = OperationContext::default();
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |context| gated(&gate, context),
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            caller.clone(),
            |_| async { panic!("follower must not prepare") },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        caller.cancellation.cancel();
        cache.wake_cancelled_waiters();
        assert!(wake.0.load(Ordering::SeqCst) > 0);
        assert_eq!(
            ready(poll_once(second.as_mut(), &wake)).unwrap_err().code(),
            Code::Cancelled
        );
        assert!(!gate.shared_cancelled());
        assert_eq!(cache.stats().reserved_raw_bytes, 4);
        gate.release();
        assert!(ready(poll_once(first.as_mut(), &wake)).is_ok());
        assert_eq!(cache.stats().preparations, 1);
    }

    #[test]
    fn cancelled_leader_finishes_original_producer_for_interested_followers() {
        let cache = tiny_cache();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let caller = OperationContext::default();
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            caller.clone(),
            |context| gated(&gate, context),
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |_| async { panic!("follower must not restart work") },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        caller.cancellation.cancel();
        cache.wake_cancelled_waiters();
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(!gate.shared_cancelled());
        gate.release();
        assert_eq!(
            ready(poll_once(first.as_mut(), &wake)).unwrap_err().code(),
            Code::Cancelled
        );
        assert!(ready(poll_once(second.as_mut(), &wake)).is_ok());
        assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
        assert_eq!(cache.stats().preparations, 1);
        assert_eq!(cache.stats().abandoned_flights, 0);
    }

    #[test]
    fn last_cancel_rolls_back_after_producer_exit_and_does_not_cache_failure() {
        let cache = tiny_cache();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let one = OperationContext::default();
        let two = OperationContext::default();
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            one.clone(),
            |context| gated(&gate, context),
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            two.clone(),
            |_| async { panic!("cancelled follower must not prepare") },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        one.cancellation.cancel();
        two.cancellation.cancel();
        cache.wake_cancelled_waiters();
        assert!(gate.shared_cancelled());
        assert_eq!(
            cache.stats().reserved_raw_bytes,
            4,
            "do not release an executing producer's reservation"
        );
        let mut later = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |_| async { panic!("new caller cannot join an already cancelled shared context") },
        ));
        assert_eq!(
            ready(poll_once(later.as_mut(), &wake)).unwrap_err().code(),
            Code::Busy
        );
        assert_eq!(
            ready(poll_once(second.as_mut(), &wake)).unwrap_err().code(),
            Code::Cancelled
        );
        assert_eq!(
            ready(poll_once(first.as_mut(), &wake)).unwrap_err().code(),
            Code::Cancelled
        );
        let stats = cache.stats();
        assert_eq!(
            (stats.entries, stats.inflight, stats.total_bytes),
            (0, 0, 0)
        );
        let value = pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"data")) },
        ))
        .unwrap();
        assert_eq!(value.retained_bytes(), 4);
        assert_eq!(cache.stats().preparations, 2);
    }

    #[test]
    fn cancellation_during_synchronous_prepare_does_not_publish_an_unwanted_value() {
        let cache = tiny_cache();
        let caller = OperationContext::default();
        let result = pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            caller.clone(),
            |_| async {
                assert_eq!(
                    cache.stats().inflight,
                    1,
                    "producer must not run under the cache mutex"
                );
                caller.cancellation.cancel();
                Ok(raw(b"data"))
            },
        ));
        assert_eq!(result.unwrap_err().code(), Code::Cancelled);
        assert_eq!(cache.stats().total_bytes, 0);
        assert_eq!(cache.stats().entries, 0);
    }

    #[test]
    fn forced_leader_drop_wakes_followers_to_retry_without_stranded_reservation() {
        let cache = tiny_cache();
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |context| gated(&gate, context),
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |_| async { Ok(raw(b"data")) },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        drop(first);
        assert_eq!(cache.stats().total_bytes, 0);
        assert!(wake.0.load(Ordering::SeqCst) > 0);
        assert!(ready(poll_once(second.as_mut(), &wake)).is_ok());
        assert!(
            gate.shared_cancelled(),
            "last old-flight waiter leaves during transparent retry"
        );
        assert_eq!(cache.stats().abandoned_flights, 1);
        assert_eq!(cache.stats().preparations, 2);
    }

    #[test]
    fn producer_error_reaches_existing_waiters_but_a_later_call_can_retry() {
        let cache = tiny_cache();
        let gate = Gate::default();
        let gate_ref = &gate;
        let wake = Arc::new(WakeCount::default());
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |context| async move {
                gated(gate_ref, context).await?;
                Err(error(Code::StorageUnavailable, "injected read failure"))
            },
        ));
        let mut second = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |_| async { panic!("failure is shared with existing waiters") },
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        assert!(poll_once(second.as_mut(), &wake).is_pending());
        gate.release();
        assert_eq!(
            ready(poll_once(first.as_mut(), &wake)).unwrap_err().code(),
            Code::StorageUnavailable
        );
        assert_eq!(
            ready(poll_once(second.as_mut(), &wake)).unwrap_err().code(),
            Code::StorageUnavailable
        );
        assert_eq!(cache.stats().total_bytes, 0);
        assert!(
            pollster::block_on(cache.get_or_prepare(
                raw_key(b"data"),
                reservation(4, 0),
                OperationContext::default(),
                |_| async { Ok(raw(b"data")) }
            ))
            .is_ok()
        );
    }

    #[test]
    fn rejected_admission_preserves_cache_and_lru_never_evicts_live_values() {
        let cache = ResourceCache::new(ResourceCacheLimits {
            max_total_bytes: 10,
            ..tiny_cache().limits
        });
        let a = pollster::block_on(cache.get_or_prepare(
            raw_key(b"aaaa"),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(b"aaaa")) },
        ))
        .unwrap();
        drop(
            pollster::block_on(cache.get_or_prepare(
                raw_key(b"bbbb"),
                reservation(4, 0),
                OperationContext::default(),
                |_| async { Ok(raw(b"bbbb")) },
            ))
            .unwrap(),
        );
        let rejected = pollster::block_on(cache.get_or_prepare(
            raw_key(b"cccc"),
            reservation(4, 3),
            OperationContext::default(),
            |_| async { panic!("reservation must fail before prepare") },
        ));
        assert_eq!(rejected.unwrap_err().code(), Code::BudgetExceeded);
        assert_eq!((cache.stats().entries, cache.stats().raw_bytes), (2, 8));
        drop(
            pollster::block_on(cache.get_or_prepare(
                raw_key(b"bbbb"),
                reservation(4, 0),
                OperationContext::default(),
                |_| async { panic!("failed admission must not evict b") },
            ))
            .unwrap(),
        );
        let c = pollster::block_on(cache.get_or_prepare(
            raw_key(b"cccc"),
            reservation(4, 2),
            OperationContext::default(),
            |_| async { Ok(raw(b"cccc")) },
        ))
        .unwrap();
        assert_eq!(cache.stats().evictions, 1);
        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 8);
        drop(a);
        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 4);
        drop(c);
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
    }

    #[test]
    fn simultaneous_reservations_and_waiters_obey_the_same_limits() {
        let cache = ResourceCache::new(ResourceCacheLimits {
            max_scratch_bytes: 3,
            max_waiters_per_key: 1,
            ..tiny_cache().limits
        });
        let gate = Gate::default();
        let wake = Arc::new(WakeCount::default());
        let mut first = Box::pin(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(4, 2),
            OperationContext::default(),
            |context| gated(&gate, context),
        ));
        assert!(poll_once(first.as_mut(), &wake).is_pending());
        for key in [raw_key(b"data"), raw_key(b"else")] {
            let result = pollster::block_on(cache.get_or_prepare(
                key,
                reservation(4, 2),
                OperationContext::default(),
                |_| async { panic!("bounded admission precedes producer") },
            ));
            assert_eq!(result.unwrap_err().code(), Code::BudgetExceeded);
        }
        assert_eq!(cache.stats().reserved_raw_bytes, 4);
        assert_eq!(cache.stats().scratch_bytes, 2);
        drop(first);
        assert_eq!(cache.stats().total_bytes, 0);
    }

    #[test]
    fn overflowing_reservation_is_rejected_before_allocating_or_changing_the_ledger() {
        let cache = ResourceCache::new(ResourceCacheLimits {
            max_raw_bytes: u64::MAX,
            max_total_bytes: u64::MAX,
            ..tiny_cache().limits
        });
        let result = pollster::block_on(cache.get_or_prepare(
            raw_key(b"data"),
            reservation(u64::MAX, 1),
            OperationContext::default(),
            |_| async { panic!("overflow must fail before prepare") },
        ));
        assert_eq!(result.unwrap_err().code(), Code::BudgetExceeded);
        assert_eq!(cache.stats().total_bytes, 0);
        assert_eq!(cache.stats().inflight, 0);
    }

    #[test]
    fn wrong_identity_class_and_oversized_outputs_rollback_and_remain_retryable() {
        let cache = tiny_cache();
        for (key, bytes, expected) in [
            (raw_key(b"data"), b"evil".as_slice(), Code::InvalidRequest),
            (
                ResourceCacheKey {
                    class: ResourceCacheClass::Geometry,
                    digest: BlobId::for_bytes(b"data"),
                },
                b"data".as_slice(),
                Code::InvalidRequest,
            ),
            (raw_key(b"large"), b"large".as_slice(), Code::BudgetExceeded),
        ] {
            let result = pollster::block_on(cache.get_or_prepare(
                key,
                reservation(4, 0),
                OperationContext::default(),
                |_| async { Ok(raw(bytes)) },
            ));
            assert_eq!(result.unwrap_err().code(), expected);
            assert_eq!(cache.stats().total_bytes, 0);
        }
        assert!(
            pollster::block_on(cache.get_or_prepare(
                raw_key(b"data"),
                reservation(4, 0),
                OperationContext::default(),
                |_| async { Ok(raw(b"data")) }
            ))
            .is_ok()
        );
    }

    #[test]
    fn decoded_mips_and_escaped_child_mips_remain_charged_separately_from_raw() {
        use cell_3d::asset::{
            BlobSpan, DataBlock, PixelFormat, PixelOrigin, TextureAsset, TextureMip,
        };
        let cache = tiny_cache();
        let pixels = [255, 128, 0, 255];
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&pixels),
                len: 4,
            }],
            mips: vec![TextureMip {
                width: 1,
                height: 1,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 4,
                }],
            }],
        };
        let key = ResourceCacheKey {
            class: ResourceCacheClass::Mips,
            digest: texture.mip_fingerprint().unwrap(),
        };
        let source = pollster::block_on(cache.get_or_prepare(
            raw_key(&pixels),
            reservation(4, 0),
            OperationContext::default(),
            |_| async { Ok(raw(&pixels)) },
        ))
        .unwrap();
        let decoded = pollster::block_on(cache.get_or_prepare(
            key,
            reservation(4096, 16),
            OperationContext::default(),
            |_| async {
                Ok(ResourceCacheValue::Mips(Arc::new(
                    texture.decode_verified_mips(4, |_| Some(&pixels)).unwrap(),
                )))
            },
        ))
        .unwrap();
        let retained = decoded.retained_bytes();
        assert!(retained > 4);
        assert_eq!(cache.stats().raw_bytes, 4);
        assert_eq!(cache.stats().decoded_bytes, retained);
        let ResourceCacheValue::Mips(mips) = &decoded else {
            panic!()
        };
        let child = mips[0].clone();
        drop(decoded);
        cache.clear_unused();
        assert_eq!(
            cache.stats().decoded_bytes,
            retained,
            "escaped FX mip must pin its parent allocation"
        );
        drop(child);
        cache.clear_unused();
        assert_eq!(cache.stats().decoded_bytes, 0);
        assert_eq!(cache.stats().raw_bytes, 4);
        drop(source);
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
    }

    #[test]
    fn escaped_verified_geometry_payload_keeps_its_cache_entry_charged() {
        use cell_3d::asset::*;
        let cache = tiny_cache();
        let mut bytes: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
        let id = |s| LocalId::new(s).unwrap();
        let stream = |format: ElementFormat, offset, len| TypedStream {
            format,
            count: 3,
            stride: format.size() as u32,
            chunks: vec![BlobSpan {
                role: "geometry".into(),
                offset,
                len,
            }],
        };
        let model = ModelAsset {
            lighting: None,
            skinning: None,
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: "geometry".into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: id("node"),
                name: "Triangle".into(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(id("mesh")),
            }],
            meshes: vec![ModelMesh {
                id: id("mesh"),
                primitives: vec![MeshPrimitive {
                    id: id("primitive"),
                    positions: stream(ElementFormat::F32x3, 0, 36),
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    indices: stream(ElementFormat::U32, 36, 12),
                    material_slot: None,
                    joints: None,
                    weights: None,
                    bounds: Bounds {
                        min: [0.; 3],
                        max: [1., 1., 0.],
                    },
                }],
            }],
            material_slots: vec![],
        };
        let primitive = id("primitive");
        let key = ResourceCacheKey {
            class: ResourceCacheClass::Geometry,
            digest: model.primitive_fingerprint(&primitive).unwrap(),
        };
        let value = pollster::block_on(cache.get_or_prepare(
            key,
            reservation(4096, 0),
            OperationContext::default(),
            |_| async {
                Ok(ResourceCacheValue::Geometry(Arc::new(
                    model
                        .decode_verified_primitive(&primitive, 48, |_| Some(bytes.as_slice()))
                        .unwrap(),
                )))
            },
        ))
        .unwrap();
        let retained = value.retained_bytes();
        let ResourceCacheValue::Geometry(verified) = value else {
            panic!()
        };
        let escaped = verified.decoded_arc();
        drop(verified);
        cache.clear_unused();
        assert_eq!(cache.stats().decoded_bytes, retained);
        assert_eq!(escaped.positions.len(), 3);
        drop(escaped);
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
    }
    #[test]
    fn sealed_raw_proof_keeps_cache_bytes_charged_without_a_raw_consumer() {
        pollster::block_on(async {
            let cache = ResourceCache::default();
            let bytes: Arc<[u8]> = Arc::from(b"proof".as_slice());
            let digest = BlobId::for_bytes(&bytes);
            let proof = VerifiedBlob::verify(&bytes, digest).unwrap();
            let (returned, proof) = cache
                .get_or_prepare_raw(
                    digest,
                    ResourcePrepareBudget {
                        value_bytes: 5,
                        scratch_bytes: 5,
                    },
                    OperationContext::default(),
                    |_| async move { Ok((bytes, proof)) },
                )
                .await
                .unwrap();
            assert_eq!(cache.stats().raw_content_hashes, 0);
            drop(returned);
            cache.clear_unused();
            assert_eq!(cache.stats().raw_bytes, 5);
            drop(proof);
            cache.clear_unused();
            assert_eq!(cache.stats().raw_bytes, 0);
            assert_eq!(cache.stats().entries, 0);
        });
    }
    #[test]
    fn producer_cannot_attach_a_proof_from_another_allocation() {
        pollster::block_on(async {
            let cache = ResourceCache::default();
            let original: Arc<[u8]> = Arc::from(b"good".as_slice());
            let digest = BlobId::for_bytes(&original);
            let proof = VerifiedBlob::verify(&original, digest).unwrap();
            let replacement: Arc<[u8]> = Arc::from(b"evil".as_slice());
            let result = cache
                .get_or_prepare_raw(
                    digest,
                    ResourcePrepareBudget {
                        value_bytes: 4,
                        scratch_bytes: 4,
                    },
                    OperationContext::default(),
                    |_| async move { Ok((replacement, proof)) },
                )
                .await;
            assert!(matches!(result,Err(e) if e.code()==Code::InvalidRequest));
            assert_eq!(cache.stats().raw_bytes, 0);
            assert_eq!(cache.stats().entries, 0);
        });
    }
    #[test]
    fn oversized_raw_result_is_rejected_before_hashing() {
        pollster::block_on(async {
            let cache = ResourceCache::default();
            let bytes: Arc<[u8]> = Arc::from(b"too large".as_slice());
            let digest = BlobId::for_bytes(&bytes);
            let result = cache
                .get_or_prepare(
                    ResourceCacheKey {
                        class: ResourceCacheClass::Raw,
                        digest,
                    },
                    ResourcePrepareBudget {
                        value_bytes: 1,
                        scratch_bytes: 1,
                    },
                    OperationContext::default(),
                    |_| async { Ok(ResourceCacheValue::Raw(bytes)) },
                )
                .await;
            assert!(matches!(result,Err(e) if e.code()==Code::BudgetExceeded));
            assert_eq!(cache.stats().raw_content_hashes, 0);
        });
    }
}
