//! Typed sharing of device resources whose logical allocation was admitted by ResourceBudget.
//!
//! Every acquisition of a compatible typed key must pass through this pool. Its mutex serializes
//! cache lookup and bounded GPU creation; `create` must not perform I/O, asset decoding, await,
//! GPU polling, or recursive pool acquisition (including through its temporary destructors).
//! Resource destruction and unused factory destruction happen outside the pool mutex.
//!
//! Unreferenced LRU victims can be destroyed before creation to satisfy a hard physical budget.
//! An unsatisfiable admission preflight leaves the cache intact. If creation later fails, already
//! destroyed, unused victims cannot be restored; active and unselected cache entries stay intact.
//! The host must retain the returned consumer lease and pin submissions. Escaping backend handle
//! clones without retaining a matching physical lease is outside this ownership contract.

use super::resource_budget::{
    AllocationState, ConsumerLease, DeviceBudget, PhysicalKey, PhysicalLease, Reservation,
    ResourceBudgetError, ResourceInfo, ResourceLease,
};
use std::{
    collections::BTreeMap,
    fmt,
    ops::Deref,
    sync::{Arc, Mutex, MutexGuard},
};

mod cpu_metadata;
#[cfg(test)]
mod staged_tests;
pub use cpu_metadata::{
    ImmutableNestedCpuMetadata, PoolCpuMetadata, PoolCpuMetadataCoverageGaps,
    PoolCpuMetadataForecast, PoolCpuMetadataForecastCoverage, PoolCpuMetadataWorkloadLimits,
    PoolValue, RetiringPoolCpuMetadata, SharedGpuResourceCpuMetadata,
};

const MAX_ADMISSION_ATTEMPTS: usize = 8;

pub struct SharedGpuResource<T> {
    // Field order matters: destroy the GPU value before releasing its physical accounting.
    value: T,
    physical: PhysicalLease,
    // Scalar bookkeeping drops last; value-before-physical destruction is unchanged.
    nested_cpu_metadata: ImmutableNestedCpuMetadata,
}
impl<T> Deref for SharedGpuResource<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T> SharedGpuResource<T> {
    pub fn physical_lease(&self) -> &PhysicalLease {
        &self.physical
    }
    pub fn key(&self) -> PhysicalKey {
        self.physical.key()
    }
    pub fn info(&self) -> ResourceInfo {
        self.physical.info()
    }
}

pub struct SharedGpuAcquire<T> {
    pub resource: Arc<SharedGpuResource<T>>,
    pub lease: ResourceLease,
    pub created: bool,
}

/// A staged creator owns the original reservation across asynchronous backend
/// creation. Dropping a waiting reader never transfers its live producer ticket.
#[cfg(any(all(feature = "pathtrace", target_arch = "wasm32"), test))]
pub(crate) struct SharedGpuCreation {
    reservation: Reservation,
}
#[cfg(any(feature = "pathtrace", test))]
pub(crate) struct SharedGpuWaiting {
    reservation: Reservation,
}
#[cfg(any(all(feature = "pathtrace", target_arch = "wasm32"), test))]
pub(crate) enum SharedGpuStage<T> {
    Resident(SharedGpuAcquire<T>),
    Creation(SharedGpuCreation),
    Waiting(SharedGpuWaiting),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedGpuPoolStats {
    pub hits: u64,
    /// Successful committed creations, not backend calls made inside a failed factory.
    pub allocations: u64,
    /// Already created/accounted allocations adopted from the upload scheduler; no new GPU object.
    pub adoptions: u64,
    pub evictions: u64,
    pub resources: usize,
    pub bytes: u64,
}

pub struct SharedGpuPool<T> {
    budget: DeviceBudget,
    state: Mutex<PoolState<T>>,
}
struct PoolState<T> {
    entries: BTreeMap<PhysicalKey, Entry<T>>,
    tick: u64,
    stats: SharedGpuPoolStats,
    cpu_retiring: RetiringPoolCpuMetadata,
    cpu_metadata_overflow: bool,
}
struct Entry<T> {
    resource: Arc<SharedGpuResource<T>>,
    used: u64,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn reclaimable<T>(entry: &Entry<T>) -> bool {
    Arc::strong_count(&entry.resource) == 1 && entry.resource.physical.is_exclusive()
}

impl<T> SharedGpuPool<T> {
    pub fn new(budget: DeviceBudget) -> Self {
        Self {
            budget,
            state: Mutex::new(PoolState {
                entries: BTreeMap::new(),
                tick: 0,
                stats: SharedGpuPoolStats::default(),
                cpu_retiring: RetiringPoolCpuMetadata::default(),
                cpu_metadata_overflow: false,
            }),
        }
    }
    /// Internal producer transfer: value must clone the exact allocation represented by physical.
    /// No factory runs and no physical bytes are charged a second time. Only sealed completed
    /// uploads may use this entrypoint; ordinary cache misses still go through acquire/reserve.
    pub(crate) fn adopt_existing(
        &self,
        value: T,
        physical: PhysicalLease,
    ) -> Result<Arc<SharedGpuResource<T>>, ResourceBudgetError> {
        self.adopt_existing_with_cpu_metadata(PoolValue::unknown(value), physical)
    }
    pub(crate) fn adopt_existing_with_cpu_metadata(
        &self,
        value: PoolValue<T>,
        physical: PhysicalLease,
    ) -> Result<Arc<SharedGpuResource<T>>, ResourceBudgetError> {
        if !self.budget.owns_physical(&physical) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if !physical.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        let mut state = lock(&self.state);
        let key = physical.key();
        if let Some(existing) = state.entries.get(&key) {
            let resource = existing.resource.clone();
            if resource.info() != physical.info() {
                return Err(ResourceBudgetError::KeyConflict);
            }
            drop(state);
            return Ok(resource);
        }
        let bytes = state
            .stats
            .bytes
            .checked_add(physical.info().bytes)
            .ok_or(ResourceBudgetError::LimitExceeded("pool byte overflow"))?;
        let resource = Arc::new(SharedGpuResource {
            value: value.value,
            physical,
            nested_cpu_metadata: value.nested,
        });
        state.tick = state.tick.wrapping_add(1);
        let used = state.tick;
        state.entries.insert(
            key,
            Entry {
                resource: resource.clone(),
                used,
            },
        );
        state.stats.bytes = bytes;
        state.stats.adoptions = state.stats.adoptions.wrapping_add(1);
        Ok(resource)
    }
    pub fn stats(&self) -> SharedGpuPoolStats {
        let state = lock(&self.state);
        SharedGpuPoolStats {
            resources: state.entries.len(),
            ..state.stats
        }
    }
    /// Pins a candidate while its descriptor is checked. This does not admit a consumer, count
    /// a cache hit, or authorize drawing; actual use still requires reserve/acquire_reserved.
    pub fn peek(&self, key: PhysicalKey) -> Option<Arc<SharedGpuResource<T>>> {
        let state = lock(&self.state);
        if !self.budget.is_valid() {
            return None;
        }
        state.entries.get(&key).map(|entry| entry.resource.clone())
    }
    pub fn reclaimable_bytes(&self) -> u64 {
        lock(&self.state)
            .entries
            .values()
            .filter(|entry| reclaimable(entry))
            .map(|entry| entry.resource.info().bytes)
            .sum()
    }
    pub fn reclaimable_entries(&self) -> usize {
        lock(&self.state)
            .entries
            .values()
            .filter(|entry| reclaimable(entry))
            .count()
    }
    pub fn clear_unused(&self) -> usize {
        let removed = {
            let mut state = lock(&self.state);
            let keys: Vec<_> = state
                .entries
                .iter()
                .filter(|(_, entry)| reclaimable(entry))
                .map(|(key, _)| *key)
                .collect();
            remove_entries(&mut state, keys, &self.state)
        };
        let count = removed.len();
        drop(removed);
        count
    }

    /// Reserve without invoking a factory. No pool/ledger mutex escapes this
    /// method. Only Creation can start an asynchronous backend allocation;
    /// Waiting must drain the existing producer and Resident is an ordinary hit.
    #[cfg(any(all(feature = "pathtrace", target_arch = "wasm32"), test))]
    pub(crate) fn reserve_staged(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        info: ResourceInfo,
    ) -> Result<SharedGpuStage<T>, ResourceBudgetError> {
        for _ in 0..MAX_ADMISSION_ATTEMPTS {
            let mut state = lock(&self.state);
            let mut reservation = match self.budget.reserve(consumer, key, info) {
                Ok(value) => value,
                Err(error) => {
                    let Some(keys) = self.eviction_candidates(&state, consumer, info, error) else {
                        drop(state);
                        return Err(error);
                    };
                    let removed = remove_entries(&mut state, keys, &self.state);
                    drop(state);
                    drop(removed);
                    continue;
                }
            };
            if let Some(resource) = state.entries.get(&key).map(|entry| entry.resource.clone()) {
                if resource.info() != info {
                    drop(state);
                    drop(resource);
                    drop(reservation);
                    return Err(ResourceBudgetError::KeyConflict);
                }
                let lease = match reservation.try_commit() {
                    Ok(lease) => lease,
                    Err(error) => {
                        drop(state);
                        drop(resource);
                        drop(reservation);
                        return Err(error);
                    }
                };
                state.tick = state.tick.wrapping_add(1);
                let used = state.tick;
                state.entries.get_mut(&key).unwrap().used = used;
                state.stats.hits = state.stats.hits.wrapping_add(1);
                drop(state);
                return Ok(SharedGpuStage::Resident(SharedGpuAcquire {
                    resource,
                    lease,
                    created: false,
                }));
            }
            let allocation = reservation.allocation_state();
            drop(state);
            return match allocation? {
                AllocationState::Create => {
                    Ok(SharedGpuStage::Creation(SharedGpuCreation { reservation }))
                }
                AllocationState::Waiting => {
                    Ok(SharedGpuStage::Waiting(SharedGpuWaiting { reservation }))
                }
                AllocationState::Resident => Err(ResourceBudgetError::Busy),
            };
        }
        Err(ResourceBudgetError::Busy)
    }

    /// Publish an actual backend result, not a marker pipeline. Destruction on
    /// failed commit happens outside the pool lock and before reservation release.
    #[cfg(any(all(feature = "pathtrace", target_arch = "wasm32"), test))]
    pub(crate) fn finish_creation(
        &self,
        creation: SharedGpuCreation,
        value: PoolValue<T>,
    ) -> Result<SharedGpuAcquire<T>, ResourceBudgetError> {
        if !creation.reservation.belongs_to(&self.budget) {
            drop(value);
            drop(creation);
            return Err(ResourceBudgetError::WrongDomain);
        }
        let mut state = lock(&self.state);
        let mut reservation = creation.reservation;
        let key = reservation.key();
        let info = reservation.info();
        let allocation = reservation.allocation_state();
        if state.entries.contains_key(&key) || allocation != Ok(AllocationState::Create) {
            let error = allocation.err().unwrap_or(ResourceBudgetError::KeyConflict);
            drop(state);
            drop(value);
            drop(reservation);
            return Err(error);
        }
        let lease = match reservation.try_commit() {
            Ok(value) => value,
            Err(error) => {
                drop(state);
                drop(value);
                drop(reservation);
                return Err(error);
            }
        };
        let resource = Arc::new(SharedGpuResource {
            value: value.value,
            physical: lease.physical(),
            nested_cpu_metadata: value.nested,
        });
        state.tick = state.tick.wrapping_add(1);
        let used = state.tick;
        state.entries.insert(
            key,
            Entry {
                resource: resource.clone(),
                used,
            },
        );
        state.stats.bytes += info.bytes;
        state.stats.allocations = state.stats.allocations.wrapping_add(1);
        drop(state);
        Ok(SharedGpuAcquire {
            resource,
            lease,
            created: true,
        })
    }

    /// Commit a reader only after the exact typed producer result is resident.
    /// Busy retains its reservation; failure/cancellation is owned by the caller.
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn finish_waiting(
        &self,
        waiting: &mut SharedGpuWaiting,
    ) -> Result<SharedGpuAcquire<T>, ResourceBudgetError> {
        if !waiting.reservation.belongs_to(&self.budget) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        let mut state = lock(&self.state);
        let key = waiting.reservation.key();
        let Some(resource) = state.entries.get(&key).map(|entry| entry.resource.clone()) else {
            return Err(ResourceBudgetError::Busy);
        };
        if resource.info() != waiting.reservation.info() {
            drop(state);
            drop(resource);
            return Err(ResourceBudgetError::KeyConflict);
        }
        let lease = match waiting.reservation.try_commit() {
            Ok(value) => value,
            Err(error) => {
                drop(state);
                drop(resource);
                return Err(error);
            }
        };
        state.tick = state.tick.wrapping_add(1);
        let used = state.tick;
        state.entries.get_mut(&key).unwrap().used = used;
        state.stats.hits = state.stats.hits.wrapping_add(1);
        drop(state);
        Ok(SharedGpuAcquire {
            resource,
            lease,
            created: false,
        })
    }

    pub fn acquire<E, F>(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        info: ResourceInfo,
        create: F,
    ) -> Result<SharedGpuAcquire<T>, E>
    where
        E: From<ResourceBudgetError>,
        F: FnOnce() -> Result<T, E>,
    {
        self.acquire_with_cpu_metadata(consumer, key, info, move || {
            create().map(PoolValue::unknown)
        })
    }
    /// Registers an immutable owned-metadata upper from the existing factory.
    /// No additional callback runs under the lock. Cache hits keep their original
    /// knowledge, including Unknown, and never run the unused factory.
    pub fn acquire_with_cpu_metadata<E, F>(
        &self,
        consumer: &ConsumerLease,
        key: PhysicalKey,
        info: ResourceInfo,
        create: F,
    ) -> Result<SharedGpuAcquire<T>, E>
    where
        E: From<ResourceBudgetError>,
        F: FnOnce() -> Result<PoolValue<T>, E>,
    {
        let mut create = Some(create);
        for _ in 0..MAX_ADMISSION_ATTEMPTS {
            let mut state = lock(&self.state);
            match self.budget.reserve(consumer, key, info) {
                Ok(reservation) => {
                    return self.finish_reserved(state, reservation, create.take().unwrap());
                }
                Err(error) => {
                    let Some(keys) = self.eviction_candidates(&state, consumer, info, error) else {
                        drop(state);
                        return Err(error.into());
                    };
                    let removed = remove_entries(&mut state, keys, &self.state);
                    drop(state);
                    drop(removed);
                    // A different acquisition may have populated this key while victims were
                    // being destroyed. Recheck the map and reserve again before ever creating.
                }
            }
        }
        Err(ResourceBudgetError::Busy.into())
    }

    /// For a host that reserved its entire candidate transaction before any allocation/upload.
    /// This path never evicts. A physical record without a matching typed object is not a hit.
    pub fn acquire_reserved<E, F>(
        &self,
        reservation: Reservation,
        create: F,
    ) -> Result<SharedGpuAcquire<T>, E>
    where
        E: From<ResourceBudgetError>,
        F: FnOnce() -> Result<T, E>,
    {
        self.acquire_reserved_with_cpu_metadata(reservation, move || {
            create().map(PoolValue::unknown)
        })
    }
    pub fn acquire_reserved_with_cpu_metadata<E, F>(
        &self,
        reservation: Reservation,
        create: F,
    ) -> Result<SharedGpuAcquire<T>, E>
    where
        E: From<ResourceBudgetError>,
        F: FnOnce() -> Result<PoolValue<T>, E>,
    {
        if !reservation.belongs_to(&self.budget) {
            return Err(ResourceBudgetError::WrongDomain.into());
        }
        self.finish_reserved(lock(&self.state), reservation, create)
    }

    fn finish_reserved<E, F>(
        &self,
        mut state: MutexGuard<'_, PoolState<T>>,
        mut reservation: Reservation,
        create: F,
    ) -> Result<SharedGpuAcquire<T>, E>
    where
        E: From<ResourceBudgetError>,
        F: FnOnce() -> Result<PoolValue<T>, E>,
    {
        let key = reservation.key();
        let info = reservation.info();
        if let Some(resource) = state.entries.get(&key).map(|entry| entry.resource.clone()) {
            if resource.info() != info {
                drop(state);
                drop(resource);
                drop(reservation);
                return Err(ResourceBudgetError::KeyConflict.into());
            }
            let lease = match reservation.try_commit() {
                Ok(lease) => lease,
                Err(error) => {
                    drop(state);
                    drop(resource);
                    drop(reservation);
                    return Err(error.into());
                }
            };
            state.tick = state.tick.wrapping_add(1);
            let tick = state.tick;
            state.entries.get_mut(&key).unwrap().used = tick;
            state.stats.hits = state.stats.hits.wrapping_add(1);
            drop(state);
            drop(create);
            return Ok(SharedGpuAcquire {
                resource,
                lease,
                created: false,
            });
        }
        let allocation = match reservation.allocation_state() {
            Ok(state) => state,
            Err(error) => {
                drop(state);
                drop(reservation);
                return Err(error.into());
            }
        };
        if allocation != AllocationState::Create {
            drop(state);
            drop(reservation);
            return Err(ResourceBudgetError::Busy.into());
        }
        let value = match create() {
            Ok(value) => value,
            Err(error) => {
                drop(state);
                drop(reservation);
                return Err(error);
            }
        };
        let lease = match reservation.try_commit() {
            Ok(lease) => lease,
            Err(error) => {
                drop(state);
                drop(value);
                drop(reservation);
                return Err(error.into());
            }
        };
        let resource = Arc::new(SharedGpuResource {
            value: value.value,
            physical: lease.physical(),
            nested_cpu_metadata: value.nested,
        });
        state.tick = state.tick.wrapping_add(1);
        let used = state.tick;
        state.entries.insert(
            key,
            Entry {
                resource: resource.clone(),
                used,
            },
        );
        state.stats.bytes += info.bytes;
        state.stats.allocations = state.stats.allocations.wrapping_add(1);
        drop(state);
        Ok(SharedGpuAcquire {
            resource,
            lease,
            created: true,
        })
    }

    fn eviction_candidates(
        &self,
        state: &PoolState<T>,
        consumer: &ConsumerLease,
        info: ResourceInfo,
        error: ResourceBudgetError,
    ) -> Option<Vec<PhysicalKey>> {
        if !matches!(
            error,
            ResourceBudgetError::DeviceBudgetExceeded | ResourceBudgetError::LimitExceeded(_)
        ) {
            return None;
        }
        let limits = self.budget.limits();
        let consumer_limits = consumer.limits();
        let consumer_stats = consumer.stats();
        // Pool-only victims do not pay any consumer's logical cost and cannot fix a full scene.
        if info.bytes > limits.max_physical_bytes
            || consumer_stats.working_set_bytes.checked_add(info.bytes)?
                > consumer_limits.max_working_set_bytes
            || consumer_stats.resources >= consumer_limits.max_resources
        {
            return None;
        }
        let stats = self.budget.stats();
        let mut bytes = stats.physical_bytes;
        let mut entries = stats.physical_resources;
        let fits = |bytes: u64, entries: usize| {
            bytes
                .checked_add(info.bytes)
                .is_some_and(|n| n <= limits.max_physical_bytes)
                && entries < limits.max_resources
        };
        let mut available: Vec<_> = state
            .entries
            .iter()
            .filter(|(_, entry)| reclaimable(entry))
            .map(|(key, entry)| (*key, entry.used, entry.resource.info().bytes))
            .collect();
        available.sort_by_key(|(_, used, _)| *used);
        let mut victims = Vec::new();
        for (key, _, cost) in available {
            if fits(bytes, entries) {
                break;
            }
            bytes = bytes.checked_sub(cost)?;
            entries = entries.checked_sub(1)?;
            victims.push(key);
        }
        fits(bytes, entries).then_some(victims)
    }
}

fn remove_entries<'a, T>(
    state: &mut PoolState<T>,
    keys: Vec<PhysicalKey>,
    owner: &'a Mutex<PoolState<T>>,
) -> RetiredPoolEntries<'a, T> {
    let mut removed = Vec::new();
    for key in keys {
        // Recheck both ownership counts at removal, including a lease-only submitted frame.
        if state.entries.get(&key).is_some_and(reclaimable) {
            let entry = state.entries.remove(&key).unwrap();
            state.stats.bytes -= entry.resource.info().bytes;
            state.stats.evictions = state.stats.evictions.wrapping_add(1);
            removed.push(entry);
        }
    }
    RetiredPoolEntries::new(owner, state, removed)
}

/// Owns real detached entries while arbitrary T destruction happens outside the pool lock.
struct RetiredPoolEntries<'a, T> {
    entries: Option<Vec<Entry<T>>>,
    owner: &'a Mutex<PoolState<T>>,
    charge: Option<RetiringPoolCpuMetadata>,
}
impl<'a, T> RetiredPoolEntries<'a, T> {
    fn new(
        owner: &'a Mutex<PoolState<T>>,
        state: &mut PoolState<T>,
        entries: Vec<Entry<T>>,
    ) -> Self {
        let charge = cpu_metadata::retirement_charge(&entries)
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
            state.cpu_metadata_overflow = true;
        }
        Self {
            entries: Some(entries),
            owner,
            charge,
        }
    }
    fn len(&self) -> usize {
        self.entries.as_ref().map_or(0, Vec::len)
    }
}
impl<T> Drop for RetiredPoolEntries<'_, T> {
    fn drop(&mut self) {
        drop(self.entries.take());
        if let Some(charge) = self.charge.take() {
            let mut state = lock(self.owner);
            if let Some(total) = state.cpu_retiring.checked_sub(charge) {
                state.cpu_retiring = total;
            } else {
                state.cpu_metadata_overflow = true;
            }
        }
    }
}

impl<T> fmt::Debug for SharedGpuResource<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedGpuResource")
            .field("key", &self.key())
            .field("info", &self.info())
            .finish()
    }
}
impl<T> fmt::Debug for SharedGpuAcquire<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedGpuAcquire")
            .field("resource", &self.resource)
            .field("lease", &self.lease)
            .field("created", &self.created)
            .finish()
    }
}
impl<T> fmt::Debug for SharedGpuPool<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedGpuPool")
            .field("stats", &self.stats())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::super::resource_budget::{
        ConsumerBudgetLimits, ConsumerKind, DeviceBudgetLimits, FramePins, ResourceClass,
    };
    use super::*;
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };

    struct Dummy {
        id: u8,
        drops: Arc<AtomicUsize>,
        on_drop: Option<Box<dyn FnOnce() + Send + Sync>>,
    }
    impl Drop for Dummy {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
            if let Some(callback) = self.on_drop.take() {
                callback();
            }
        }
    }
    fn budget(bytes: u64) -> DeviceBudget {
        DeviceBudget::new(
            5,
            DeviceBudgetLimits {
                max_physical_bytes: bytes,
                max_resources: 8,
                max_consumers: 16,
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
    fn take(
        pool: &SharedGpuPool<Dummy>,
        consumer: &ConsumerLease,
        id: u8,
        drops: &Arc<AtomicUsize>,
    ) -> SharedGpuAcquire<Dummy> {
        pool.acquire::<ResourceBudgetError, _>(consumer, key(id), info(4), || {
            Ok(Dummy {
                id,
                drops: drops.clone(),
                on_drop: None,
            })
        })
        .unwrap()
    }

    #[test]
    fn consumers_share_one_creation_and_closing_one_keeps_the_other_usable() {
        let budget = budget(16);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 8);
        let b = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        let first = take(&pool, &a, 1, &drops);
        let second = take(&pool, &b, 1, &drops);
        assert!(first.created);
        assert!(!second.created);
        assert!(Arc::ptr_eq(&first.resource, &second.resource));
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 4);
        assert_eq!(b.stats().working_set_bytes, 4);
        drop(first);
        drop(a);
        assert_eq!(second.resource.id, 1);
        assert!(second.lease.is_valid());
        assert_eq!(pool.clear_unused(), 0);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(second);
        assert_eq!(b.stats().working_set_bytes, 0);
        assert_eq!(
            budget.stats().physical_bytes,
            4,
            "the pool still retains its physical lease"
        );
        assert_eq!(pool.reclaimable_entries(), 1);
        assert_eq!(pool.reclaimable_bytes(), 4);
        assert_eq!(pool.clear_unused(), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(pool.stats().allocations, 1);
        assert_eq!(pool.stats().hits, 1);
    }

    #[derive(Debug, PartialEq, Eq)]
    enum TestError {
        Budget(ResourceBudgetError),
        Create,
    }
    impl From<ResourceBudgetError> for TestError {
        fn from(error: ResourceBudgetError) -> Self {
            Self::Budget(error)
        }
    }

    #[test]
    fn creation_failure_rolls_back_new_charge_and_preserves_unselected_cache() {
        let budget = budget(16);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 16);
        let drops = Arc::new(AtomicUsize::new(0));
        drop(take(&pool, &a, 1, &drops));
        let before = pool.stats();
        let error = pool
            .acquire(&a, key(2), info(4), || Err::<Dummy, _>(TestError::Create))
            .unwrap_err();
        assert_eq!(error, TestError::Create);
        assert_eq!(pool.stats(), before);
        assert_eq!(budget.stats().physical_bytes, 4);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert!(!take(&pool, &a, 1, &drops).created);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        pool.clear_unused();
    }

    #[test]
    fn device_loss_after_creation_keeps_reservation_until_gpu_candidate_is_destroyed() {
        let budget = budget(8);
        let pool = Arc::new(SharedGpuPool::new(budget.clone()));
        let a = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        let observed_budget = budget.clone();
        let weak_pool = Arc::downgrade(&pool);
        let error = pool
            .acquire::<ResourceBudgetError, _>(&a, key(1), info(4), || {
                budget.invalidate();
                Ok(Dummy {
                    id: 1,
                    drops: drops.clone(),
                    on_drop: Some(Box::new(move || {
                        assert_eq!(
                            weak_pool.upgrade().unwrap().stats().resources,
                            0,
                            "candidate destruction must not hold the pool mutex"
                        );
                        assert_eq!(observed_budget.stats().physical_bytes, 4);
                        assert_eq!(observed_budget.stats().reserved_bytes, 4);
                        assert_eq!(observed_budget.stats().reservations, 1);
                    })),
                })
            })
            .unwrap_err();
        assert_eq!(error, ResourceBudgetError::DeviceLost);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(budget.stats().physical_bytes, 0);
        assert_eq!(budget.stats().reservations, 0);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(pool.stats().allocations, 0);
        assert_eq!(pool.stats().resources, 0);
    }

    #[test]
    fn impossible_device_or_consumer_admission_does_not_evict_a_cached_value() {
        let budget = budget(8);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 8);
        let b = consumer(&budget, 4);
        let drops = Arc::new(AtomicUsize::new(0));
        drop(take(&pool, &a, 1, &drops));
        let live = take(&pool, &b, 2, &drops);
        let before = pool.stats();
        for (consumer, bytes) in [(&a, 9), (&b, 4)] {
            let error = pool
                .acquire::<ResourceBudgetError, _>(consumer, key(3), info(bytes), || {
                    panic!("impossible admission must fail before creation")
                })
                .unwrap_err();
            assert!(matches!(
                error,
                ResourceBudgetError::DeviceBudgetExceeded
                    | ResourceBudgetError::ConsumerBudgetExceeded
            ));
            assert_eq!(pool.stats(), before);
            assert_eq!(drops.load(Ordering::SeqCst), 0);
        }
        assert!(!take(&pool, &a, 1, &drops).created);
        drop(live);
        pool.clear_unused();
    }

    #[test]
    fn lease_only_inflight_frame_blocks_eviction_until_explicit_completion() {
        let budget = budget(4);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        let first = take(&pool, &a, 1, &drops);
        let mut frame = FramePins::new(&budget).unwrap();
        frame
            .retain_physical(first.resource.physical_lease())
            .unwrap();
        let completion = frame.submit().unwrap();
        drop(first);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(pool.reclaimable_bytes(), 0);
        assert_eq!(pool.clear_unused(), 0);
        assert_eq!(
            pool.acquire::<ResourceBudgetError, _>(&a, key(2), info(4), || {
                panic!("an in-flight physical pin cannot be evicted")
            })
            .unwrap_err(),
            ResourceBudgetError::DeviceBudgetExceeded
        );
        assert_eq!(pool.stats().allocations, 1);
        assert!(completion.complete());
        assert_eq!(pool.reclaimable_bytes(), 4);
        let replacement = take(&pool, &a, 2, &drops);
        assert!(replacement.created);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(pool.stats().evictions, 1);
        assert_eq!(budget.stats().physical_bytes, 4);
        drop(replacement);
        pool.clear_unused();
    }

    #[test]
    fn live_gpu_arc_pins_object_even_after_its_consumer_lease_is_released() {
        let budget = budget(4);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        let held = take(&pool, &a, 1, &drops);
        let resource = held.resource.clone();
        drop(held);
        assert!(resource.physical_lease().is_exclusive());
        assert_eq!(
            pool.clear_unused(),
            0,
            "GPU Arc ownership is a second independent pin"
        );
        drop(resource);
        assert_eq!(pool.clear_unused(), 1);
    }

    #[test]
    fn peek_pins_candidate_without_charging_consumer_or_counting_a_hit() {
        let budget = budget(8);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        drop(take(&pool, &a, 1, &drops));
        let before = pool.stats();
        let candidate = pool.peek(key(1)).unwrap();
        assert_eq!(candidate.id, 1);
        assert_eq!(pool.stats(), before);
        assert_eq!(a.stats().working_set_bytes, 0);
        assert_eq!(pool.reclaimable_entries(), 0);
        assert_eq!(pool.clear_unused(), 0);
        assert!(pool.peek(key(2)).is_none());
        let accepted = pool
            .acquire_reserved::<ResourceBudgetError, _>(
                budget.reserve(&a, key(1), info(4)).unwrap(),
                || panic!("peek candidate must be reused after real consumer admission"),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&candidate, &accepted.resource));
        assert_eq!(a.stats().working_set_bytes, 4);
        assert_eq!(pool.stats().hits, before.hits + 1);
        drop(accepted);
        budget.invalidate();
        let before_invalid_peek = pool.stats();
        assert!(pool.peek(key(1)).is_none());
        assert_eq!(pool.stats(), before_invalid_peek);
        assert_eq!(pool.clear_unused(), 0);
        drop(candidate);
        assert_eq!(pool.clear_unused(), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(budget.stats().physical_bytes, 0);
    }

    #[test]
    fn reserved_path_reuses_hits_and_rejects_unowned_physical_records_or_foreign_domains() {
        let budget = budget(16);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 16);
        let drops = Arc::new(AtomicUsize::new(0));
        let first = pool
            .acquire_reserved::<ResourceBudgetError, _>(
                budget.reserve(&a, key(1), info(4)).unwrap(),
                || {
                    Ok(Dummy {
                        id: 1,
                        drops: drops.clone(),
                        on_drop: None,
                    })
                },
            )
            .unwrap();
        let second = pool
            .acquire_reserved::<ResourceBudgetError, _>(
                budget.reserve(&a, key(1), info(4)).unwrap(),
                || panic!("reserved hit must not recreate"),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&first.resource, &second.resource));
        let external = budget
            .reserve(&a, key(2), info(4))
            .unwrap()
            .commit()
            .unwrap();
        assert_eq!(
            pool.acquire_reserved::<ResourceBudgetError, _>(
                budget.reserve(&a, key(2), info(4)).unwrap(),
                || { panic!("a committed key outside this pool must not be allocated twice") }
            )
            .unwrap_err(),
            ResourceBudgetError::Busy
        );
        let other = DeviceBudget::new(5, budget.limits());
        let foreign = consumer(&other, 16);
        assert_eq!(
            pool.acquire_reserved::<ResourceBudgetError, _>(
                other.reserve(&foreign, key(3), info(4)).unwrap(),
                || { panic!("foreign reservation must be rejected") }
            )
            .unwrap_err(),
            ResourceBudgetError::WrongDomain
        );
        assert_eq!(pool.stats().allocations, 1);
        drop(first);
        drop(second);
        drop(external);
        pool.clear_unused();
    }

    #[test]
    fn all_candidate_reservations_can_precede_creation_and_a_waiting_creator_cannot_duplicate() {
        let budget = budget(8);
        let pool = SharedGpuPool::new(budget.clone());
        let a = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        let first = budget.reserve(&a, key(1), info(4)).unwrap();
        let second = budget.reserve(&a, key(2), info(4)).unwrap();
        assert_eq!(budget.stats().reserved_bytes, 8);
        let follower = budget.reserve(&a, key(1), info(4)).unwrap();
        assert_eq!(
            pool.acquire_reserved::<ResourceBudgetError, _>(follower, || {
                panic!("Waiting is not a second allocation permit")
            })
            .unwrap_err(),
            ResourceBudgetError::Busy
        );
        for (id, reservation) in [(1, first), (2, second)] {
            drop(
                pool.acquire_reserved::<ResourceBudgetError, _>(reservation, || {
                    Ok(Dummy {
                        id,
                        drops: drops.clone(),
                        on_drop: None,
                    })
                })
                .unwrap(),
            );
        }
        assert_eq!(budget.stats().resident_bytes, 8);
        assert_eq!(budget.stats().reserved_bytes, 0);
        assert_eq!(pool.stats().allocations, 2);
        pool.clear_unused();
    }

    #[test]
    fn victim_drop_is_outside_pool_mutex_and_still_has_physical_accounting() {
        let budget = budget(4);
        let pool = Arc::new(SharedGpuPool::new(budget.clone()));
        let a = consumer(&budget, 8);
        let drops = Arc::new(AtomicUsize::new(0));
        let weak = Arc::downgrade(&pool);
        let observed_budget = budget.clone();
        drop(
            pool.acquire::<ResourceBudgetError, _>(&a, key(1), info(4), || {
                Ok(Dummy {
                    id: 1,
                    drops: drops.clone(),
                    on_drop: Some(Box::new(move || {
                        assert_eq!(weak.upgrade().unwrap().stats().resources, 0);
                        assert_eq!(
                            observed_budget.stats().physical_bytes,
                            4,
                            "GPU value is destroyed before its physical lease"
                        );
                    })),
                })
            })
            .unwrap(),
        );
        drop(take(&pool, &a, 2, &drops));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        pool.clear_unused();
    }

    #[test]
    fn concurrent_same_key_calls_create_exactly_once() {
        const COUNT: usize = 6;
        let budget = budget(16);
        let pool = Arc::new(SharedGpuPool::new(budget.clone()));
        let creates = Arc::new(AtomicUsize::new(0));
        let drops = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(COUNT));
        let consumers: Vec<_> = (0..COUNT).map(|_| consumer(&budget, 8)).collect();
        let workers: Vec<_> = consumers
            .iter()
            .map(|consumer| {
                let consumer = consumer.clone();
                let pool = pool.clone();
                let creates = creates.clone();
                let drops = drops.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    pool.acquire::<ResourceBudgetError, _>(&consumer, key(1), info(4), || {
                        creates.fetch_add(1, Ordering::SeqCst);
                        Ok(Dummy {
                            id: 1,
                            drops,
                            on_drop: None,
                        })
                    })
                    .unwrap()
                })
            })
            .collect();
        let values: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert_eq!(creates.load(Ordering::SeqCst), 1);
        assert_eq!(pool.stats().allocations, 1);
        assert_eq!(pool.stats().hits, (COUNT - 1) as u64);
        assert_eq!(budget.stats().physical_bytes, 4);
        for (consumer, value) in consumers.iter().zip(&values) {
            assert_eq!(consumer.stats().working_set_bytes, 4);
            assert!(Arc::ptr_eq(&values[0].resource, &value.resource));
        }
        drop(values);
        assert_eq!(pool.clear_unused(), 1);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn adopts_existing_allocation_without_recharging_or_creating_and_rejects_foreign_domain() {
        let budget = budget(16);
        let owner = consumer(&budget, 16);
        let info = ResourceInfo {
            class: ResourceClass::Texture,
            bytes: 16,
        };
        let lease = budget
            .reserve(&owner, key(1), info)
            .unwrap()
            .commit()
            .unwrap();
        let pool = SharedGpuPool::new(budget.clone());
        let adopted = pool.adopt_existing(42u32, lease.physical()).unwrap();
        assert_eq!(budget.stats().physical_bytes, 16);
        let other = consumer(&budget, 16);
        let hit: SharedGpuAcquire<u32> = pool
            .acquire(
                &other,
                key(1),
                info,
                || -> Result<u32, ResourceBudgetError> { panic!("adoption must not create") },
            )
            .unwrap();
        assert!(Arc::ptr_eq(&adopted, &hit.resource));
        assert_eq!(other.stats().working_set_bytes, 16);
        assert_eq!(pool.stats().allocations, 0);
        assert_eq!(pool.stats().adoptions, 1);
        let foreign = SharedGpuPool::new(DeviceBudget::new(
            5,
            DeviceBudgetLimits {
                max_physical_bytes: 16,
                ..Default::default()
            },
        ));
        assert!(matches!(
            foreign.adopt_existing(43u32, lease.physical()),
            Err(ResourceBudgetError::WrongDomain)
        ));
        let mut frame = FramePins::new(&budget).unwrap();
        frame.retain_resource(&lease).unwrap();
        let fence = frame.submit().unwrap();
        drop(adopted);
        drop(hit);
        drop(lease);
        drop(owner);
        drop(other);
        assert_eq!(pool.clear_unused(), 0);
        fence.complete();
        assert_eq!(pool.clear_unused(), 1);
        assert_eq!(budget.stats().physical_bytes, 0);
    }
}
