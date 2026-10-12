//! Metadata on the existing typed pool owner. Immutable nested uppers are caller
//! contracts, not introspection of arbitrary T. No extra callback runs under a
//! pool lock; unknown nested heaps, lifetime/scratch gaps and opaque runtime stay explicit.
use super::*;
use crate::core::resource_budget::{CpuMetadataFootprint, DeviceBudgetLimits};
use std::{
    alloc::Layout,
    mem::{align_of, size_of},
    sync::atomic::AtomicUsize,
};
type Result<T> = std::result::Result<T, ResourceBudgetError>;

/// Covers only directly owned managed metadata, not shared owners or resource
/// payloads. The bound must remain valid through T's entire life, including Drop;
/// interior growth beyond it violates the caller contract. Driver/runtime memory
/// is excluded even when the known Rust-owned nested upper is zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImmutableNestedCpuMetadata {
    #[default]
    Unknown,
    ImmutableOwnedMetadataUpper(u64),
}
/// Result of the existing creation factory. This adds data, not another callback.
pub struct PoolValue<T> {
    pub value: T,
    pub nested: ImmutableNestedCpuMetadata,
}
impl<T> PoolValue<T> {
    pub fn unknown(value: T) -> Self {
        Self {
            value,
            nested: ImmutableNestedCpuMetadata::Unknown,
        }
    }
    pub fn with_owned_metadata_upper(value: T, bytes: u64) -> Self {
        Self {
            value,
            nested: ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(bytes),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedGpuResourceCpuMetadata {
    /// Allocation of Arc<SharedGpuResource<T>>, including T inline once.
    pub arc_allocation_bytes: u64,
    pub nested: ImmutableNestedCpuMetadata,
    pub managed_layout_upper_bytes: Option<u64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetiringPoolCpuMetadata {
    pub batches: usize,
    pub entries: usize,
    pub entry_capacity: usize,
    pub direct_upper_bytes: u64,
    pub known_nested_upper_bytes: u64,
    pub unknown_nested_values: usize,
}
impl RetiringPoolCpuMetadata {
    pub(super) fn checked_add(self, r: Self) -> Option<Self> {
        Some(Self {
            batches: self.batches.checked_add(r.batches)?,
            entries: self.entries.checked_add(r.entries)?,
            entry_capacity: self.entry_capacity.checked_add(r.entry_capacity)?,
            direct_upper_bytes: self.direct_upper_bytes.checked_add(r.direct_upper_bytes)?,
            known_nested_upper_bytes: self
                .known_nested_upper_bytes
                .checked_add(r.known_nested_upper_bytes)?,
            unknown_nested_values: self
                .unknown_nested_values
                .checked_add(r.unknown_nested_values)?,
        })
    }
    pub(super) fn checked_sub(self, r: Self) -> Option<Self> {
        Some(Self {
            batches: self.batches.checked_sub(r.batches)?,
            entries: self.entries.checked_sub(r.entries)?,
            entry_capacity: self.entry_capacity.checked_sub(r.entry_capacity)?,
            direct_upper_bytes: self.direct_upper_bytes.checked_sub(r.direct_upper_bytes)?,
            known_nested_upper_bytes: self
                .known_nested_upper_bytes
                .checked_sub(r.known_nested_upper_bytes)?,
            unknown_nested_values: self
                .unknown_nested_values
                .checked_sub(r.unknown_nested_values)?,
        })
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolCpuMetadataCoverageGaps {
    pub nested_values: bool,
    pub external_strong_allocations: bool,
    pub external_weak_only_allocations: bool,
    pub ordinary_resource_drop_tails: bool,
    pub retirement_bounds: bool,
    pub factory_peak: bool,
    pub eviction_scratch: bool,
}
impl PoolCpuMetadataCoverageGaps {
    pub fn any(self) -> bool {
        self.nested_values
            || self.external_strong_allocations
            || self.external_weak_only_allocations
            || self.ordinary_resource_drop_tails
            || self.retirement_bounds
            || self.factory_peak
            || self.eviction_scratch
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolCpuMetadata {
    pub registered_entries: usize,
    /// Pool inline, its tree, registered resource Arc layouts and retiring direct layouts.
    pub direct: CpuMetadataFootprint,
    pub known_registered_nested_upper_bytes: u64,
    pub unknown_registered_nested_values: usize,
    pub retiring: RetiringPoolCpuMetadata,
    /// This observed owner subset only. None if any registered/retiring T is Unknown.
    /// Even Some is not a complete pool-lifetime bound or future allocation permission.
    pub registered_and_retiring_upper: Option<CpuMetadataFootprint>,
    pub coverage_gaps: PoolCpuMetadataCoverageGaps,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolCpuMetadataWorkloadLimits {
    pub max_cached_entries: usize,
    /// Unique resource allocations retained outside a dropped pool, not Arc alias count.
    pub max_external_strong_allocations: Option<usize>,
    pub max_external_weak_only_allocations: Option<usize>,
    pub max_ordinary_resource_drop_tails: Option<usize>,
    pub max_retiring_entries: Option<usize>,
    /// Aggregate Vec<Entry<T>> capacity, including a detached batch being built.
    pub max_retiring_entry_capacity: Option<usize>,
    pub max_retiring_batches: Option<usize>,
    /// Includes failure/unused-factory destruction outside the lock until complete.
    pub max_concurrent_factories: Option<usize>,
    /// Caller creation/closure/T temporary peak; excludes separately counted final resources.
    pub factory_peak_upper_bytes: Option<u64>,
    pub max_concurrent_evictions: Option<usize>,
    /// keys/available/victims/IntoIter capacity, growth, stable-sort scratch and
    /// legacy budget.stats scratch. Final removed Vec is in the retirement envelope.
    pub eviction_scratch_upper_bytes: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolCpuMetadataForecastCoverage {
    MissingBounds(PoolCpuMetadataCoverageGaps),
    /// Conditional declared managed layout, not a CPU admission lease. Payload,
    /// other owners, allocator/platform/runtime/backend internals remain excluded.
    CallerBounded,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolCpuMetadataForecast {
    pub footprint: Option<CpuMetadataFootprint>,
    pub coverage: PoolCpuMetadataForecastCoverage,
}
/// Static registered-owner subset, not a lifetime forecast or CPU allowance.
/// The caller must establish the actual maximum registered set. External
/// strong/weak allocations, drop tails, retirement, factory and eviction peaks
/// are excluded, not proven absent by transient_upper_bytes == 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(feature = "pathtrace", test))]
pub(crate) struct StaticRegisteredPoolCpuMetadata {
    pub max_registered_entries: usize,
    pub direct: CpuMetadataFootprint,
    pub nested: ImmutableNestedCpuMetadata,
    /// None for nonempty Unknown values; an empty set has no T to account for.
    pub registered_upper: Option<CpuMetadataFootprint>,
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn mul(a: u64, b: usize) -> Result<u64> {
    a.checked_mul(u64::try_from(b).map_err(|_| ResourceBudgetError::Overflow)?)
        .ok_or(ResourceBudgetError::Overflow)
}
fn count_add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn direct<T>() -> u64 {
    size_of::<T>() as u64
}
fn arc_layout<T>() -> Result<u64> {
    let (l, _) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| ResourceBudgetError::Overflow)?;
    Ok(l.pad_to_align().size() as u64)
}
// Private checked layout math, not another budget. Same locked-Rust B=6 model as
// the frozen ledger slice; tests compare its public FramePins forecast.
fn tree_node<K, V>() -> Result<u64> {
    let a = align_of::<K>()
        .max(align_of::<V>())
        .max(align_of::<usize>()) as u64;
    add(
        add(
            mul(add(direct::<K>(), direct::<V>())?, 11)?,
            add(mul(direct::<usize>(), 13)?, 4)?,
        )?,
        mul(a, 8)?,
    )
}
fn tree<K, V>(n: usize) -> Result<u64> {
    mul(tree_node::<K, V>()?, count_add(n, 1)?)
}
impl<T> SharedGpuResource<T> {
    /// This resource allocation only, useful while a caller retains it after its
    /// pool is dropped. PhysicalAllocation belongs to DeviceBudget, not this sum.
    pub fn cpu_metadata(&self) -> Result<SharedGpuResourceCpuMetadata> {
        let bytes = arc_layout::<Self>()?;
        Ok(SharedGpuResourceCpuMetadata {
            arc_allocation_bytes: bytes,
            nested: self.nested_cpu_metadata,
            managed_layout_upper_bytes: match self.nested_cpu_metadata {
                ImmutableNestedCpuMetadata::Unknown => None,
                ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(n) => Some(add(bytes, n)?),
            },
        })
    }
}
impl<T> SharedGpuPool<T> {
    #[cfg(any(feature = "pathtrace", test))]
    pub(crate) fn static_registered_cpu_metadata(
        max_registered_entries: usize,
        nested: ImmutableNestedCpuMetadata,
    ) -> Result<StaticRegisteredPoolCpuMetadata> {
        let direct = CpuMetadataFootprint {
            inline_bytes: direct::<Self>(),
            owned_heap_upper_bytes: add(
                tree::<PhysicalKey, Entry<T>>(max_registered_entries)?,
                mul(
                    arc_layout::<SharedGpuResource<T>>()?,
                    max_registered_entries,
                )?,
            )?,
            // This result excludes transient owners; it grants no zero lifetime bound.
            transient_upper_bytes: 0,
        };
        direct.total_upper_bytes()?;
        let registered_upper = match nested {
            ImmutableNestedCpuMetadata::Unknown if max_registered_entries != 0 => None,
            ImmutableNestedCpuMetadata::Unknown => Some(direct),
            ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(n) => {
                let mut upper = direct;
                upper.owned_heap_upper_bytes = add(
                    upper.owned_heap_upper_bytes,
                    mul(n, max_registered_entries)?,
                )?;
                upper.total_upper_bytes()?;
                Some(upper)
            }
        };
        Ok(StaticRegisteredPoolCpuMetadata {
            max_registered_entries,
            direct,
            nested,
            registered_upper,
        })
    }
    /// No query containers, T callbacks or Arc upgrades/clones. A cold platform
    /// mutex may initialize opaque private storage, excluded from this layout.
    pub fn cpu_metadata(&self) -> Result<PoolCpuMetadata> {
        let state = lock(&self.state);
        if state.cpu_metadata_overflow {
            return Err(ResourceBudgetError::Overflow);
        }
        let mut known = 0u64;
        let mut unknown = 0usize;
        for entry in state.entries.values() {
            match entry.resource.nested_cpu_metadata {
                ImmutableNestedCpuMetadata::Unknown => unknown = count_add(unknown, 1)?,
                ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(n) => {
                    known = add(known, n)?
                }
            }
        }
        let direct = CpuMetadataFootprint {
            inline_bytes: direct::<Self>(),
            owned_heap_upper_bytes: add(
                tree::<PhysicalKey, Entry<T>>(state.entries.len())?,
                mul(arc_layout::<SharedGpuResource<T>>()?, state.entries.len())?,
            )?,
            transient_upper_bytes: state.cpu_retiring.direct_upper_bytes,
        };
        direct.total_upper_bytes()?;
        let nested_gap = unknown > 0 || state.cpu_retiring.unknown_nested_values > 0;
        let registered_and_retiring_upper = if nested_gap {
            None
        } else {
            let mut f = direct;
            f.owned_heap_upper_bytes = add(f.owned_heap_upper_bytes, known)?;
            f.transient_upper_bytes = add(
                f.transient_upper_bytes,
                state.cpu_retiring.known_nested_upper_bytes,
            )?;
            f.total_upper_bytes()?;
            Some(f)
        };
        Ok(PoolCpuMetadata {
            registered_entries: state.entries.len(),
            direct,
            known_registered_nested_upper_bytes: known,
            unknown_registered_nested_values: unknown,
            retiring: state.cpu_retiring,
            registered_and_retiring_upper,
            coverage_gaps: PoolCpuMetadataCoverageGaps {
                nested_values: nested_gap,
                external_strong_allocations: true,
                external_weak_only_allocations: true,
                ordinary_resource_drop_tails: true,
                retirement_bounds: false,
                factory_peak: true,
                eviction_scratch: true,
            },
        })
    }
    /// Bounds must be reserved/enforced by the caller before the operations, and
    /// include ordinary destructor tails. Current entries or retry count are not
    /// inferred as a future limit. This does not change existing GPU admission.
    pub fn forecast_cpu_metadata(
        device_limits: DeviceBudgetLimits,
        w: PoolCpuMetadataWorkloadLimits,
        nested: ImmutableNestedCpuMetadata,
    ) -> Result<PoolCpuMetadataForecast> {
        if w.max_cached_entries > device_limits.max_resources {
            return Err(ResourceBudgetError::LimitExceeded(
                "pool metadata cached entries exceed device resource bound",
            ));
        }
        let gaps = PoolCpuMetadataCoverageGaps {
            nested_values: matches!(nested, ImmutableNestedCpuMetadata::Unknown),
            external_strong_allocations: w.max_external_strong_allocations.is_none(),
            external_weak_only_allocations: w.max_external_weak_only_allocations.is_none(),
            ordinary_resource_drop_tails: w.max_ordinary_resource_drop_tails.is_none(),
            retirement_bounds: w.max_retiring_entries.is_none()
                || w.max_retiring_entry_capacity.is_none()
                || w.max_retiring_batches.is_none(),
            factory_peak: w.max_concurrent_factories.is_none()
                || w.factory_peak_upper_bytes.is_none(),
            eviction_scratch: w.max_concurrent_evictions.is_none()
                || w.eviction_scratch_upper_bytes.is_none(),
        };
        if gaps.any() {
            return Ok(PoolCpuMetadataForecast {
                footprint: None,
                coverage: PoolCpuMetadataForecastCoverage::MissingBounds(gaps),
            });
        }
        let ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(nested) = nested else {
            unreachable!()
        };
        let (external, weak, tails, retired, capacity, batches) = (
            w.max_external_strong_allocations.unwrap(),
            w.max_external_weak_only_allocations.unwrap(),
            w.max_ordinary_resource_drop_tails.unwrap(),
            w.max_retiring_entries.unwrap(),
            w.max_retiring_entry_capacity.unwrap(),
            w.max_retiring_batches.unwrap(),
        );
        if retired > capacity || ((retired > 0 || capacity > 0) && batches == 0) {
            return Err(ResourceBudgetError::LimitExceeded(
                "pool metadata retirement capacity lacks an owner bound",
            ));
        }
        let per = arc_layout::<SharedGpuResource<T>>()?;
        let value = add(per, nested)?;
        let resident = add(
            tree::<PhysicalKey, Entry<T>>(w.max_cached_entries)?,
            mul(value, w.max_cached_entries)?,
        )?;
        let retired_upper = add(
            add(
                mul(direct::<RetiredPoolEntries<'_, T>>(), batches)?,
                mul(direct::<Entry<T>>(), capacity)?,
            )?,
            mul(value, retired)?,
        )?;
        let transient = [
            retired_upper,
            mul(value, external)?,
            mul(per, weak)?,
            mul(value, tails)?,
            mul(
                w.factory_peak_upper_bytes.unwrap(),
                w.max_concurrent_factories.unwrap(),
            )?,
            mul(
                w.eviction_scratch_upper_bytes.unwrap(),
                w.max_concurrent_evictions.unwrap(),
            )?,
        ]
        .into_iter()
        .try_fold(0, add)?;
        let footprint = CpuMetadataFootprint {
            inline_bytes: direct::<Self>(),
            owned_heap_upper_bytes: resident,
            transient_upper_bytes: transient,
        };
        footprint.total_upper_bytes()?;
        Ok(PoolCpuMetadataForecast {
            footprint: Some(footprint),
            coverage: PoolCpuMetadataForecastCoverage::CallerBounded,
        })
    }
}
pub(super) fn retirement_charge<T>(entries: &Vec<Entry<T>>) -> Result<RetiringPoolCpuMetadata> {
    let mut charge = RetiringPoolCpuMetadata {
        batches: 1,
        entries: entries.len(),
        entry_capacity: entries.capacity(),
        direct_upper_bytes: add(
            add(
                direct::<RetiredPoolEntries<'_, T>>(),
                mul(direct::<Entry<T>>(), entries.capacity())?,
            )?,
            mul(arc_layout::<SharedGpuResource<T>>()?, entries.len())?,
        )?,
        ..Default::default()
    };
    for entry in entries {
        match entry.resource.nested_cpu_metadata {
            ImmutableNestedCpuMetadata::Unknown => {
                charge.unknown_nested_values = count_add(charge.unknown_nested_values, 1)?
            }
            ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(n) => {
                charge.known_nested_upper_bytes = add(charge.known_nested_upper_bytes, n)?
            }
        }
    }
    Ok(charge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::resource_budget::{ConsumerBudgetLimits, ConsumerId, ConsumerKind, FramePins};
    use std::sync::{
        Weak,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    fn budget() -> DeviceBudget {
        DeviceBudget::new(
            83,
            DeviceBudgetLimits {
                max_resources: 8,
                max_consumers: 4,
                max_physical_bytes: 1024,
                ..Default::default()
            },
        )
    }
    fn consumer(b: &DeviceBudget) -> ConsumerLease {
        b.register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
            .unwrap()
    }
    fn key(n: u8) -> PhysicalKey {
        PhysicalKey {
            digest: [n; 32],
            representation: [0; 32],
        }
    }
    fn info() -> ResourceInfo {
        ResourceInfo {
            class: super::super::super::resource_budget::ResourceClass::Geometry,
            bytes: 64,
        }
    }
    fn workload() -> PoolCpuMetadataWorkloadLimits {
        PoolCpuMetadataWorkloadLimits {
            max_cached_entries: 4,
            max_external_strong_allocations: Some(2),
            max_external_weak_only_allocations: Some(4),
            max_ordinary_resource_drop_tails: Some(1),
            max_retiring_entries: Some(4),
            max_retiring_entry_capacity: Some(8),
            max_retiring_batches: Some(2),
            max_concurrent_factories: Some(2),
            factory_peak_upper_bytes: Some(128),
            max_concurrent_evictions: Some(2),
            eviction_scratch_upper_bytes: Some(512),
        }
    }
    #[test]
    fn static_registered_subset_preserves_unknown_and_the_empty_root() {
        let unknown = ImmutableNestedCpuMetadata::Unknown;
        let nonempty =
            SharedGpuPool::<Vec<u8>>::static_registered_cpu_metadata(2, unknown).unwrap();
        assert_eq!(nonempty.max_registered_entries, 2);
        assert_eq!(nonempty.nested, unknown);
        assert!(nonempty.registered_upper.is_none());
        assert_eq!(nonempty.direct.transient_upper_bytes, 0);
        let empty = SharedGpuPool::<Vec<u8>>::static_registered_cpu_metadata(0, unknown).unwrap();
        assert_eq!(empty.nested, unknown);
        assert_eq!(empty.registered_upper, Some(empty.direct));
        assert_eq!(
            empty.direct.owned_heap_upper_bytes,
            tree_node::<PhysicalKey, Entry<Vec<u8>>>().unwrap()
        );
        assert!(empty.direct.owned_heap_upper_bytes > 0);
    }
    #[test]
    fn static_registered_known_subset_matches_actual_pool_without_counting_gpu_bytes() {
        let b = budget();
        let c = consumer(&b);
        let pool = SharedGpuPool::new(b);
        let value = Vec::<u8>::with_capacity(97);
        let capacity = value.capacity() as u64;
        let resource = pool
            .acquire_with_cpu_metadata(&c, key(1), info(), || {
                Ok::<_, ResourceBudgetError>(PoolValue::with_owned_metadata_upper(value, capacity))
            })
            .unwrap();
        let plan = SharedGpuPool::<Vec<u8>>::static_registered_cpu_metadata(
            1,
            ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(capacity),
        )
        .unwrap();
        let current = pool.cpu_metadata().unwrap();
        assert_eq!(plan.direct, current.direct);
        assert_eq!(plan.registered_upper, current.registered_and_retiring_upper);
        assert_eq!(
            plan.registered_upper.unwrap().owned_heap_upper_bytes,
            plan.direct.owned_heap_upper_bytes + capacity
        );
        assert_eq!(resource.resource.info().bytes, 64);
        let two = SharedGpuPool::<Vec<u8>>::static_registered_cpu_metadata(
            2,
            ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(capacity),
        )
        .unwrap();
        assert_eq!(
            two.registered_upper.unwrap().owned_heap_upper_bytes,
            two.direct.owned_heap_upper_bytes + 2 * capacity
        );
    }
    #[test]
    fn static_registered_layout_checks_alignment_counts_and_nested_overflow() {
        #[repr(align(64))]
        struct Aligned([u8; 64]);
        assert_eq!(Aligned([13; 64]).0[0], 13);
        let known = ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(0);
        let plan = SharedGpuPool::<Aligned>::static_registered_cpu_metadata(1, known).unwrap();
        assert_eq!(plan.direct.inline_bytes, direct::<SharedGpuPool<Aligned>>());
        assert_eq!(
            plan.direct.owned_heap_upper_bytes,
            tree::<PhysicalKey, Entry<Aligned>>(1).unwrap()
                + arc_layout::<SharedGpuResource<Aligned>>().unwrap()
        );
        assert_eq!(
            SharedGpuPool::<Aligned>::static_registered_cpu_metadata(usize::MAX, known),
            Err(ResourceBudgetError::Overflow)
        );
        assert_eq!(
            SharedGpuPool::<Aligned>::static_registered_cpu_metadata(
                2,
                ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(u64::MAX)
            ),
            Err(ResourceBudgetError::Overflow)
        );
    }
    #[test]
    fn unknown_is_not_zero_and_cache_hits_never_run_or_upgrade_factory() {
        let b = budget();
        let c = consumer(&b);
        let pool = SharedGpuPool::new(b);
        let a = pool
            .acquire(&c, key(1), info(), || {
                Ok::<_, ResourceBudgetError>(Vec::<u8>::with_capacity(64))
            })
            .unwrap();
        let hit = pool
            .acquire_with_cpu_metadata(&c, key(1), info(), || -> Result<PoolValue<Vec<u8>>> {
                panic!("cache hit must not execute metadata factory")
            })
            .unwrap();
        assert!(Arc::ptr_eq(&a.resource, &hit.resource));
        assert_eq!(
            hit.resource.cpu_metadata().unwrap().nested,
            ImmutableNestedCpuMetadata::Unknown
        );
        let current = pool.cpu_metadata().unwrap();
        assert_eq!(current.unknown_registered_nested_values, 1);
        assert!(current.registered_and_retiring_upper.is_none());
        assert!(current.direct.owned_heap_upper_bytes > 0);
        let value = Vec::<u8>::with_capacity(97);
        let capacity = value.capacity() as u64;
        let known = pool
            .acquire_with_cpu_metadata(&c, key(2), info(), || {
                Ok::<_, ResourceBudgetError>(PoolValue::with_owned_metadata_upper(value, capacity))
            })
            .unwrap();
        let layout = known.resource.cpu_metadata().unwrap();
        assert_eq!(
            layout.managed_layout_upper_bytes,
            Some(layout.arc_allocation_bytes + capacity)
        );
        assert_eq!(
            pool.cpu_metadata()
                .unwrap()
                .known_registered_nested_upper_bytes,
            capacity
        );
    }
    #[test]
    fn actual_retired_vec_preserves_unknown_and_physical_owner_until_drop() {
        let b = budget();
        let c = consumer(&b);
        let pool = SharedGpuPool::new(b.clone());
        let r = pool
            .acquire(&c, key(1), info(), || {
                Ok::<_, ResourceBudgetError>(Vec::<u8>::with_capacity(32))
            })
            .unwrap();
        drop(r);
        let retired = {
            let mut state = lock(&pool.state);
            remove_entries(&mut state, vec![key(1)], &pool.state)
        };
        let cap = retired.entries.as_ref().unwrap().capacity();
        let current = pool.cpu_metadata().unwrap();
        assert_eq!(current.registered_entries, 0);
        assert_eq!(current.retiring.entries, 1);
        assert_eq!(current.retiring.entry_capacity, cap);
        assert_eq!(current.retiring.unknown_nested_values, 1);
        assert!(current.registered_and_retiring_upper.is_none());
        assert_eq!(b.stats().physical_resources, 1);
        assert_eq!(
            current.retiring.direct_upper_bytes,
            direct::<RetiredPoolEntries<'_, Vec<u8>>>()
                + cap as u64 * direct::<Entry<Vec<u8>>>()
                + arc_layout::<SharedGpuResource<Vec<u8>>>().unwrap()
        );
        drop(retired);
        assert_eq!(b.stats().physical_resources, 0);
        assert_eq!(
            pool.cpu_metadata().unwrap().retiring,
            RetiringPoolCpuMetadata::default()
        );
    }
    struct BlockingDrop {
        started: mpsc::Sender<()>,
        release: std::sync::Mutex<mpsc::Receiver<()>>,
        pool: Weak<SharedGpuPool<BlockingDrop>>,
        drops: Arc<AtomicUsize>,
    }
    impl Drop for BlockingDrop {
        fn drop(&mut self) {
            let p = self.pool.upgrade().unwrap();
            let snapshot = p.cpu_metadata().unwrap();
            assert_eq!(snapshot.retiring.entries, 1);
            self.started.send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
            self.drops.fetch_add(1, Ordering::Relaxed);
        }
    }
    #[test]
    fn blocking_t_drop_reenters_pool_and_keeps_retirement_charged_without_sleep() {
        let b = budget();
        let c = consumer(&b);
        let pool = Arc::new(SharedGpuPool::new(b.clone()));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let drops = Arc::new(AtomicUsize::new(0));
        let r = pool
            .acquire(&c, key(1), info(), || {
                Ok::<_, ResourceBudgetError>(BlockingDrop {
                    started: started_tx,
                    release: std::sync::Mutex::new(release_rx),
                    pool: Arc::downgrade(&pool),
                    drops: drops.clone(),
                })
            })
            .unwrap();
        drop(r);
        let worker = pool.clone();
        let thread = std::thread::spawn(move || worker.clear_unused());
        started_rx
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        let snapshot = pool.cpu_metadata().unwrap();
        assert_eq!(snapshot.registered_entries, 0);
        assert_eq!(snapshot.retiring.entries, 1);
        assert_eq!(b.stats().physical_resources, 1);
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        release_tx.send(()).unwrap();
        assert_eq!(thread.join().unwrap(), 1);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(b.stats().physical_resources, 0);
        assert_eq!(pool.cpu_metadata().unwrap().retiring.entries, 0);
    }
    #[test]
    fn resource_survives_pool_and_weak_history_is_an_explicit_gap() {
        let b = budget();
        let c = consumer(&b);
        let resource = {
            let pool = SharedGpuPool::new(b.clone());
            let r = pool
                .acquire_with_cpu_metadata(&c, key(1), info(), || {
                    Ok::<_, ResourceBudgetError>(PoolValue::with_owned_metadata_upper((), 0))
                })
                .unwrap();
            r.resource
        };
        assert!(
            resource
                .cpu_metadata()
                .unwrap()
                .managed_layout_upper_bytes
                .is_some()
        );
        assert_eq!(b.stats().physical_resources, 1);
        drop(resource);
        assert_eq!(b.stats().physical_resources, 0);
        let pool = SharedGpuPool::new(b);
        let mut weak = Vec::new();
        for _ in 0..3 {
            let r = pool
                .acquire_with_cpu_metadata(&c, key(1), info(), || {
                    Ok::<_, ResourceBudgetError>(PoolValue::with_owned_metadata_upper((), 0))
                })
                .unwrap();
            weak.push(Arc::downgrade(&r.resource));
            drop(r);
            assert_eq!(pool.clear_unused(), 1);
        }
        assert!(weak.iter().all(|w| w.upgrade().is_none()));
        let snapshot = pool.cpu_metadata().unwrap();
        assert_eq!(snapshot.registered_entries, 0);
        assert!(snapshot.coverage_gaps.external_weak_only_allocations);
    }
    #[test]
    fn forecast_missing_nested_scratch_or_lifetimes_never_grants_an_upper() {
        let limits = budget().limits();
        let w = workload();
        let known = ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(64);
        let f = SharedGpuPool::<Vec<u8>>::forecast_cpu_metadata(limits, w, known).unwrap();
        assert_eq!(f.coverage, PoolCpuMetadataForecastCoverage::CallerBounded);
        assert!(f.footprint.unwrap().total_upper_bytes().unwrap() > 0);
        assert!(
            SharedGpuPool::<Vec<u8>>::forecast_cpu_metadata(
                limits,
                w,
                ImmutableNestedCpuMetadata::Unknown
            )
            .unwrap()
            .footprint
            .is_none()
        );
        for case in 0..10 {
            let mut n = w;
            match case {
                0 => n.max_external_strong_allocations = None,
                1 => n.max_external_weak_only_allocations = None,
                2 => n.max_ordinary_resource_drop_tails = None,
                3 => n.max_retiring_entries = None,
                4 => n.max_retiring_entry_capacity = None,
                5 => n.max_retiring_batches = None,
                6 => n.max_concurrent_factories = None,
                7 => n.factory_peak_upper_bytes = None,
                8 => n.max_concurrent_evictions = None,
                _ => n.eviction_scratch_upper_bytes = None,
            };
            assert!(
                SharedGpuPool::<Vec<u8>>::forecast_cpu_metadata(limits, n, known)
                    .unwrap()
                    .footprint
                    .is_none()
            );
        }
        let mut invalid = w;
        invalid.max_retiring_entry_capacity = Some(0);
        assert!(SharedGpuPool::<Vec<u8>>::forecast_cpu_metadata(limits, invalid, known).is_err());
        let mut overflow = w;
        overflow.max_external_strong_allocations = Some(usize::MAX);
        assert_eq!(
            SharedGpuPool::<Vec<u8>>::forecast_cpu_metadata(limits, overflow, known).unwrap_err(),
            ResourceBudgetError::Overflow
        );
    }
    #[test]
    fn layout_matches_frozen_ledger_math_and_honors_high_alignment() {
        #[repr(align(64))]
        struct Aligned([u8; 3]);
        assert_eq!(Aligned([1, 2, 3]).0, [1, 2, 3]);
        let (_, offset) = Layout::new::<[AtomicUsize; 2]>()
            .extend(Layout::new::<SharedGpuResource<Aligned>>())
            .unwrap();
        assert_eq!(offset, 64);
        assert!(
            arc_layout::<SharedGpuResource<Aligned>>().unwrap()
                > 2 * direct::<usize>() + direct::<SharedGpuResource<Aligned>>()
        );
        for (r, p) in [(0, 0), (1, 1), (17, 33)] {
            assert_eq!(
                FramePins::forecast_cpu_metadata(r, p)
                    .unwrap()
                    .owned_heap_upper_bytes,
                tree::<(ConsumerId, PhysicalKey), ResourceLease>(r).unwrap()
                    + tree::<PhysicalKey, PhysicalLease>(p).unwrap()
            );
        }
        assert!(tree::<PhysicalKey, Entry<()>>(0).unwrap() > 0);
        assert!(tree::<PhysicalKey, Entry<()>>(usize::MAX).is_err());
    }
    struct DropCounter(Arc<AtomicUsize>);
    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    #[test]
    fn metadata_overflow_never_interrupts_real_value_or_physical_cleanup() {
        let b = budget();
        let c = consumer(&b);
        let pool = SharedGpuPool::new(b.clone());
        let drops = Arc::new(AtomicUsize::new(0));
        let r = pool
            .acquire(&c, key(1), info(), || {
                Ok::<_, ResourceBudgetError>(DropCounter(drops.clone()))
            })
            .unwrap();
        drop(r);
        lock(&pool.state).cpu_retiring.direct_upper_bytes = u64::MAX;
        assert_eq!(pool.clear_unused(), 1);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert_eq!(b.stats().physical_resources, 0);
        assert_eq!(
            pool.cpu_metadata().unwrap_err(),
            ResourceBudgetError::Overflow
        );
    }
    #[test]
    fn reserved_and_adopt_paths_store_records_but_old_paths_remain_unknown() {
        let b = budget();
        let c = consumer(&b);
        let pool = SharedGpuPool::new(b.clone());
        let reservation = b.reserve(&c, key(1), info()).unwrap();
        let a = pool
            .acquire_reserved_with_cpu_metadata(reservation, || {
                Ok::<_, ResourceBudgetError>(PoolValue::with_owned_metadata_upper((), 0))
            })
            .unwrap();
        assert_eq!(
            a.resource.cpu_metadata().unwrap().nested,
            ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(0)
        );
        let mut reservation = b.reserve(&c, key(2), info()).unwrap();
        let lease = reservation.try_commit().unwrap();
        let adopted = pool.adopt_existing((), lease.physical()).unwrap();
        assert_eq!(
            adopted.cpu_metadata().unwrap().nested,
            ImmutableNestedCpuMetadata::Unknown
        );
        let mut reservation = b.reserve(&c, key(3), info()).unwrap();
        let lease = reservation.try_commit().unwrap();
        let adopted = pool
            .adopt_existing_with_cpu_metadata(
                PoolValue::with_owned_metadata_upper((), 0),
                lease.physical(),
            )
            .unwrap();
        assert_eq!(
            adopted.cpu_metadata().unwrap().nested,
            ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(0)
        );
    }
}
