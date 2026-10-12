//! Observed direct layouts of the existing device registries only. Nested service
//! heaps, initialization peaks and external lifetimes remain explicit gaps.
//! Allocator, platform synchronization/runtime and backend/driver internals are
//! excluded. Queries create no containers; a cold platform mutex may allocate.
use super::*;
use std::{
    alloc::Layout,
    mem::{align_of, size_of},
    sync::atomic::AtomicUsize,
};

type Result<T> = std::result::Result<T, ResourceBudgetError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedRegistryCpuMetadata {
    pub registered_types: usize,
    pub initialized_types: usize,
    /// Includes initializers currently running; their unpublished values are not zero-sized.
    pub uninitialized_types: usize,
    /// Tree nodes, boxed cell handles, cell Arcs and observed published value Arcs.
    /// Headers are already part of DeviceResources inline, not included again here.
    pub owned_direct_heap_upper_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedRegistryCpuMetadata {
    /// All records, including dead Weak entries. Query does not upgrade or clean them.
    pub entries: usize,
    pub key_capacity_bytes: u64,
    /// Tree nodes and actual String capacities, not ConsumerOwner referents.
    pub owned_direct_heap_upper_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegistryCpuMetadataCoverageGaps {
    pub service_nested_metadata: bool,
    pub initializer_peak: bool,
    pub external_service_strong_and_weak_allocations: bool,
    pub ordinary_service_drop_tails: bool,
    pub scope_weak_referents: bool,
    pub other_domain_arc_referents: bool,
}
impl RegistryCpuMetadataCoverageGaps {
    // Fixed API boundaries, including when the observed registries are empty.
    const REGISTERED_DIRECT_ONLY: Self = Self {
        service_nested_metadata: true,
        initializer_peak: true,
        external_service_strong_and_weak_allocations: true,
        ordinary_service_drop_tails: true,
        scope_weak_referents: true,
        other_domain_arc_referents: true,
    };
}
/// The two tables are sampled under separate locks, not one atomic domain snapshot.
/// This has no future allowance or complete lifetime total. Opaque allocator,
/// synchronization/runtime and driver internals are always excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceRegistryCpuMetadata {
    /// Includes registry headers/handles once. Excludes the outer Arc<Self> header
    /// and referents of instance/device/queue/budget handles.
    pub domain_inline_bytes: u64,
    pub shared: SharedRegistryCpuMetadata,
    pub scopes: ScopedRegistryCpuMetadata,
    pub coverage_gaps: RegistryCpuMetadataCoverageGaps,
}

/// Direct layout ingredients for one fully initialized typed service and no
/// scope records. This constructs no owner and invokes no callback. It does not
/// include service nested heaps, the ledger, initialization/retirement/external
/// lifetimes or opaque allocator/platform/runtime/backend allocations.
/// The caller must establish that the actual service set is exactly this T.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(feature = "pathtrace", test))]
pub(crate) struct StaticOneServiceRegistryLayout {
    /// Includes DeviceResources inline, all registry headers and handle fields once.
    pub domain_arc_allocation_bytes: u64,
    pub instance_arc_allocation_bytes: u64,
    pub device_arc_allocation_bytes: u64,
    pub queue_arc_allocation_bytes: u64,
    pub budget_arc_allocation_bytes: u64,
    /// One actual registration tree, boxed cell handle, cell Arc and Arc<T>.
    pub service_registry_heap_upper_bytes: u64,
    /// A possible retained empty root, not any String or Weak referent.
    pub empty_scope_registry_heap_upper_bytes: u64,
    /// Concrete capture Box only. Its budget Arc referent is already counted above.
    pub device_lost_callback_box_bytes: u64,
    /// Informational subset already included in the service Arc, never add again.
    /// In particular, pools inside T have already had their inline bytes counted.
    pub service_value_inline_bytes: u64,
    /// Informational subset already included in budget_arc_allocation_bytes.
    /// Compose DeviceBudget's forecast using its heap/transient, not its inline again.
    pub budget_value_inline_bytes: u64,
}
#[cfg(any(feature = "pathtrace", test))]
pub(crate) fn static_one_service_registry_layout<T: DeviceResourceValue>()
-> Result<StaticOneServiceRegistryLayout> {
    let service = registration_layout::<T>()?;
    let layout = StaticOneServiceRegistryLayout {
        domain_arc_allocation_bytes: arc_layout::<DeviceResources>()?,
        instance_arc_allocation_bytes: arc_layout::<wgpu::Instance>()?,
        device_arc_allocation_bytes: arc_layout::<wgpu::Device>()?,
        queue_arc_allocation_bytes: arc_layout::<wgpu::Queue>()?,
        budget_arc_allocation_bytes: arc_layout::<DeviceBudget>()?,
        service_registry_heap_upper_bytes: add(
            tree::<TypeId, SharedRegistration>(1)?,
            add(
                add(
                    service.box_allocation_bytes,
                    service.cell_arc_allocation_bytes,
                )?,
                service.value_arc_allocation_bytes,
            )?,
        )?,
        empty_scope_registry_heap_upper_bytes: tree::<String, WeakConsumerLease>(0)?,
        device_lost_callback_box_bytes: device_lost_callback_layout(device_lost_callback)?,
        service_value_inline_bytes: direct::<T>()?,
        budget_value_inline_bytes: direct::<DeviceBudget>()?,
    };
    // Check the composed direct subset, but expose only its ingredients. The
    // two informational inline subsets must not be added a second time.
    [
        layout.domain_arc_allocation_bytes,
        layout.instance_arc_allocation_bytes,
        layout.device_arc_allocation_bytes,
        layout.queue_arc_allocation_bytes,
        layout.budget_arc_allocation_bytes,
        layout.service_registry_heap_upper_bytes,
        layout.empty_scope_registry_heap_upper_bytes,
        layout.device_lost_callback_box_bytes,
    ]
    .into_iter()
    .try_fold(0, add)?;
    Ok(layout)
}
#[cfg(any(feature = "pathtrace", test))]
fn device_lost_callback_layout<F>(_: fn(Arc<DeviceBudget>) -> F) -> Result<u64>
where
    F: Fn(wgpu::DeviceLostReason, String) + Send + 'static,
{
    bytes(Layout::new::<F>().size())
}

#[derive(Clone, Copy)]
pub(super) struct SharedRegistrationDirectLayout {
    box_allocation_bytes: u64,
    cell_arc_allocation_bytes: u64,
    value_arc_allocation_bytes: u64,
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn count_add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(ResourceBudgetError::Overflow)
}
fn bytes(n: usize) -> Result<u64> {
    u64::try_from(n).map_err(|_| ResourceBudgetError::Overflow)
}
fn direct<T>() -> Result<u64> {
    bytes(size_of::<T>())
}
fn mul(a: u64, n: usize) -> Result<u64> {
    a.checked_mul(bytes(n)?)
        .ok_or(ResourceBudgetError::Overflow)
}
fn arc_layout<T>() -> Result<u64> {
    let (layout, _) = Layout::new::<[AtomicUsize; 2]>()
        .extend(Layout::new::<T>())
        .map_err(|_| ResourceBudgetError::Overflow)?;
    bytes(layout.pad_to_align().size())
}
// Locked Rust B=6 conservative node bound, including a possible retained empty
// root. This is the same layout policy as the ledger/pool, not another budget.
fn tree_node<K, V>() -> Result<u64> {
    let alignment = bytes(
        align_of::<K>()
            .max(align_of::<V>())
            .max(align_of::<usize>()),
    )?;
    add(
        add(
            mul(add(direct::<K>()?, direct::<V>()?)?, 11)?,
            add(mul(direct::<usize>()?, 13)?, 4)?,
        )?,
        mul(alignment, 8)?,
    )
}
fn tree<K, V>(entries: usize) -> Result<u64> {
    mul(tree_node::<K, V>()?, count_add(entries, 1)?)
}
pub(super) fn registration_layout<T>() -> Result<SharedRegistrationDirectLayout> {
    Ok(SharedRegistrationDirectLayout {
        // The Box stores an Arc handle, not the OnceLock or T inline.
        box_allocation_bytes: direct::<Arc<OnceLock<Arc<T>>>>()?,
        cell_arc_allocation_bytes: arc_layout::<OnceLock<Arc<T>>>()?,
        value_arc_allocation_bytes: arc_layout::<T>()?,
    })
}
impl SharedRegistry {
    fn cpu_metadata(&self) -> Result<SharedRegistryCpuMetadata> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let mut heap = tree::<TypeId, SharedRegistration>(entries.len())?;
        let mut initialized = 0usize;
        for entry in entries.values() {
            let layout = entry.direct_layout?;
            heap = add(
                heap,
                add(
                    layout.box_allocation_bytes,
                    layout.cell_arc_allocation_bytes,
                )?,
            )?;
            // This is a Core-owned downcast/get function, never a T callback.
            if (entry.is_initialized)(entry.erased.as_ref()) {
                initialized = count_add(initialized, 1)?;
                heap = add(heap, layout.value_arc_allocation_bytes)?;
            }
        }
        Ok(SharedRegistryCpuMetadata {
            registered_types: entries.len(),
            initialized_types: initialized,
            uninitialized_types: entries
                .len()
                .checked_sub(initialized)
                .ok_or(ResourceBudgetError::Overflow)?,
            owned_direct_heap_upper_bytes: heap,
        })
    }
}
fn scoped_registry_cpu_metadata(
    consumers: &Mutex<BTreeMap<String, WeakConsumerLease>>,
) -> Result<ScopedRegistryCpuMetadata> {
    let entries = consumers.lock().unwrap_or_else(|e| e.into_inner());
    let mut capacity = 0;
    for key in entries.keys() {
        capacity = add(capacity, bytes(key.capacity())?)?;
    }
    Ok(ScopedRegistryCpuMetadata {
        entries: entries.len(),
        key_capacity_bytes: capacity,
        owned_direct_heap_upper_bytes: add(
            tree::<String, WeakConsumerLease>(entries.len())?,
            capacity,
        )?,
    })
}
fn registry_cpu_metadata(
    pools: &SharedRegistry,
    consumers: &Mutex<BTreeMap<String, WeakConsumerLease>>,
) -> Result<DeviceRegistryCpuMetadata> {
    // Each helper releases its own lock before the next helper is called.
    let shared = pools.cpu_metadata()?;
    let scopes = scoped_registry_cpu_metadata(consumers)?;
    let domain_inline_bytes = direct::<DeviceResources>()?;
    // Validate arithmetic for the observed direct subset without exposing this
    // sum as a complete domain/lifetime total or an admission allowance.
    add(
        domain_inline_bytes,
        add(
            shared.owned_direct_heap_upper_bytes,
            scopes.owned_direct_heap_upper_bytes,
        )?,
    )?;
    Ok(DeviceRegistryCpuMetadata {
        domain_inline_bytes,
        shared,
        scopes,
        coverage_gaps: RegistryCpuMetadataCoverageGaps::REGISTERED_DIRECT_ONLY,
    })
}
impl DeviceResources {
    /// Observed direct registry layouts only, sampled under two separate locks.
    /// No service callback, Weak upgrade, initialization wait or query collection.
    /// Nested heaps, creation peaks, external lifetimes and opaque internals are
    /// not measured and remain explicit fixed gaps, even for empty registries.
    pub fn cpu_registry_metadata(&self) -> Result<DeviceRegistryCpuMetadata> {
        registry_cpu_metadata(&self.pools, &self.consumers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::resource_budget::{ConsumerId, FramePins, PhysicalKey};
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[cfg(not(target_arch = "wasm32"))]
    use std::sync::{Barrier, mpsc};
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Duration;

    fn scopes() -> Mutex<BTreeMap<String, WeakConsumerLease>> {
        Mutex::new(BTreeMap::new())
    }
    #[test]
    fn static_service_layout_constructs_no_value_and_matches_actual_registry_heap() {
        static CONSTRUCTIONS: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        struct Value([u8; 91]);
        impl Value {
            fn new() -> Self {
                CONSTRUCTIONS.fetch_add(1, Ordering::Relaxed);
                Self([5; 91])
            }
        }
        impl Drop for Value {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
        let plan: crate::core::device_resources::StaticOneServiceRegistryLayout =
            crate::core::device_resources::static_one_service_registry_layout::<Value>().unwrap();
        assert_eq!(CONSTRUCTIONS.load(Ordering::Relaxed), 0);
        assert_eq!(DROPS.load(Ordering::Relaxed), 0);
        let registry = SharedRegistry::new();
        let value = registry.shared(Value::new);
        assert_eq!(value.0[0], 5);
        assert_eq!(CONSTRUCTIONS.load(Ordering::Relaxed), 1);
        let observed = registry.cpu_metadata().unwrap();
        assert_eq!(observed.registered_types, 1);
        assert_eq!(observed.initialized_types, 1);
        assert_eq!(
            plan.service_registry_heap_upper_bytes,
            observed.owned_direct_heap_upper_bytes
        );
        assert_eq!(plan.service_value_inline_bytes, size_of::<Value>() as u64);
        assert_eq!(
            plan.empty_scope_registry_heap_upper_bytes,
            scoped_registry_cpu_metadata(&scopes())
                .unwrap()
                .owned_direct_heap_upper_bytes
        );
        drop(value);
        assert_eq!(DROPS.load(Ordering::Relaxed), 0);
        drop(registry);
        assert_eq!(DROPS.load(Ordering::Relaxed), 1);
    }
    #[test]
    fn static_domain_breakdown_uses_aligned_arcs_without_readding_inline_subsets() {
        #[repr(align(64))]
        struct Aligned([u8; 64]);
        let value = Aligned([11; 64]);
        assert_eq!(value.0[0], 11);
        let plan = static_one_service_registry_layout::<Aligned>().unwrap();
        let service = registration_layout::<Aligned>().unwrap();
        assert_eq!(service.value_arc_allocation_bytes, 128);
        assert_eq!(plan.service_value_inline_bytes, 64);
        assert_eq!(
            plan.service_registry_heap_upper_bytes,
            tree::<TypeId, SharedRegistration>(1).unwrap()
                + service.box_allocation_bytes
                + service.cell_arc_allocation_bytes
                + 128
        );
        assert_eq!(
            plan.domain_arc_allocation_bytes,
            arc_layout::<DeviceResources>().unwrap()
        );
        assert_eq!(
            plan.instance_arc_allocation_bytes,
            arc_layout::<wgpu::Instance>().unwrap()
        );
        assert_eq!(
            plan.device_arc_allocation_bytes,
            arc_layout::<wgpu::Device>().unwrap()
        );
        assert_eq!(
            plan.queue_arc_allocation_bytes,
            arc_layout::<wgpu::Queue>().unwrap()
        );
        assert_eq!(
            plan.budget_arc_allocation_bytes,
            arc_layout::<DeviceBudget>().unwrap()
        );
        assert_eq!(
            plan.budget_value_inline_bytes,
            size_of::<DeviceBudget>() as u64
        );
        assert!(plan.domain_arc_allocation_bytes > size_of::<DeviceResources>() as u64);
        assert!(plan.budget_arc_allocation_bytes > plan.budget_value_inline_bytes);
        assert_eq!(
            plan.empty_scope_registry_heap_upper_bytes,
            tree_node::<String, WeakConsumerLease>().unwrap()
        );
    }
    #[test]
    fn static_callback_layout_is_the_actual_registered_factory_type() {
        let budget = Arc::new(DeviceBudget::new(103, DeviceBudgetLimits::default()));
        let receipt = FramePins::new(&budget).unwrap().submit().unwrap();
        assert_eq!(budget.submitted_frame_count(), 1);
        let callback = device_lost_callback(budget.clone());
        let plan = static_one_service_registry_layout::<()>().unwrap();
        assert_eq!(
            plan.device_lost_callback_box_bytes,
            Layout::for_value(&callback).size() as u64
        );
        assert_eq!(
            plan.device_lost_callback_box_bytes,
            device_lost_callback_layout(device_lost_callback).unwrap()
        );
        assert_eq!(Arc::strong_count(&budget), 2);
        callback(wgpu::DeviceLostReason::Unknown, String::new());
        assert!(!budget.is_valid());
        assert_eq!(budget.submitted_frame_count(), 0);
        assert!(!budget.has_pending_frames());
        assert!(!receipt.complete());
        drop(callback);
        assert_eq!(Arc::strong_count(&budget), 1);
    }
    #[test]
    fn empty_registry_keeps_possible_roots_and_all_lifetime_gaps() {
        let registry = SharedRegistry::new();
        let snapshot = registry_cpu_metadata(&registry, &scopes()).unwrap();
        assert_eq!(
            snapshot.domain_inline_bytes,
            size_of::<DeviceResources>() as u64
        );
        assert_eq!(snapshot.shared.registered_types, 0);
        assert_eq!(snapshot.shared.initialized_types, 0);
        assert_eq!(snapshot.shared.uninitialized_types, 0);
        assert_eq!(
            snapshot.shared.owned_direct_heap_upper_bytes,
            tree_node::<TypeId, SharedRegistration>().unwrap()
        );
        assert_eq!(
            snapshot.scopes.owned_direct_heap_upper_bytes,
            tree_node::<String, WeakConsumerLease>().unwrap()
        );
        assert_eq!(snapshot.scopes.key_capacity_bytes, 0);
        assert_eq!(
            snapshot.coverage_gaps,
            RegistryCpuMetadataCoverageGaps::REGISTERED_DIRECT_ONLY
        );
    }
    #[test]
    fn typed_cell_and_value_are_separate_and_nested_capacity_is_unknown() {
        let registry = SharedRegistry::new();
        let cell = registry.cell::<(Vec<u8>, String)>();
        let before = registry.cpu_metadata().unwrap();
        let layout = registration_layout::<(Vec<u8>, String)>().unwrap();
        assert_eq!(before.registered_types, 1);
        assert_eq!(before.uninitialized_types, 1);
        assert_eq!(
            before.owned_direct_heap_upper_bytes,
            tree::<TypeId, SharedRegistration>(1).unwrap()
                + layout.box_allocation_bytes
                + layout.cell_arc_allocation_bytes
        );
        let value = registry.shared(|| (Vec::<u8>::with_capacity(257), String::with_capacity(513)));
        assert!(Arc::ptr_eq(&value, cell.get().unwrap()));
        assert_eq!(value.0.len(), 0);
        assert!(value.0.capacity() >= 257 && value.1.capacity() >= 513);
        let after = registry.cpu_metadata().unwrap();
        assert_eq!(after.initialized_types, 1);
        assert_eq!(after.uninitialized_types, 0);
        assert_eq!(
            after.owned_direct_heap_upper_bytes - before.owned_direct_heap_upper_bytes,
            arc_layout::<(Vec<u8>, String)>().unwrap()
        );
        let other = SharedRegistry::new();
        other.shared(|| (Vec::<u8>::with_capacity(8192), String::with_capacity(16384)));
        assert_eq!(other.cpu_metadata().unwrap(), after);
        let snapshot = registry_cpu_metadata(&registry, &scopes()).unwrap();
        assert!(snapshot.coverage_gaps.service_nested_metadata);
    }
    #[test]
    // Native registries promise Send + Sync; Web service values stay on their JS thread.
    #[cfg(not(target_arch = "wasm32"))]
    fn concurrent_same_type_keeps_single_factory_and_original_arc() {
        let registry = Arc::new(SharedRegistry::new());
        let barrier = Arc::new(Barrier::new(8));
        let count = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        for _ in 0..8 {
            let (registry, barrier, count) = (registry.clone(), barrier.clone(), count.clone());
            threads.push(std::thread::spawn(move || {
                barrier.wait();
                registry.shared(|| {
                    count.fetch_add(1, Ordering::Relaxed);
                    83u64
                })
            }));
        }
        let values: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(values.iter().all(|v| Arc::ptr_eq(v, &values[0])));
        let hit: Arc<u64> = registry.shared(|| panic!("cache hit factory must not run"));
        assert!(Arc::ptr_eq(&hit, &values[0]));
        assert_eq!(registry.cpu_metadata().unwrap().initialized_types, 1);
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn running_initializers_do_not_block_query_and_can_reenter_other_type() {
        let registry = Arc::new(SharedRegistry::new());
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker_registry = registry.clone();
        let worker = std::thread::spawn(move || {
            worker_registry.shared(|| {
                let nested = worker_registry.shared(|| 7u32);
                assert_eq!(*nested, 7);
                let during = worker_registry.cpu_metadata().unwrap();
                assert_eq!(during.registered_types, 2);
                assert_eq!(during.initialized_types, 1);
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                19u64
            })
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let (query_tx, query_rx) = mpsc::channel();
        let query_registry = registry.clone();
        let query = std::thread::spawn(move || {
            // A different type can initialize while u64 is still constructing.
            query_registry.shared(|| 23u16);
            query_tx.send(query_registry.cpu_metadata()).unwrap();
        });
        let result = query_rx.recv_timeout(Duration::from_secs(5));
        release_tx.send(()).unwrap();
        assert_eq!(*worker.join().unwrap(), 19);
        query.join().unwrap();
        let snapshot = result.unwrap().unwrap();
        assert_eq!(snapshot.registered_types, 3);
        assert_eq!(snapshot.initialized_types, 2);
        assert_eq!(snapshot.uninitialized_types, 1);
        assert_eq!(registry.cpu_metadata().unwrap().initialized_types, 3);
    }
    #[test]
    fn scope_query_counts_actual_capacity_without_upgrading_or_removing_dead_weak() {
        let budget = DeviceBudget::new(97, DeviceBudgetLimits::default());
        let live = budget
            .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
            .unwrap();
        let dead = budget
            .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
            .unwrap();
        let scopes = scopes();
        let mut name = String::with_capacity(1024);
        name.push_str("small-scope");
        let spare_capacity = name.capacity();
        {
            let mut entries = scopes.lock().unwrap();
            entries.insert(name, live.downgrade());
            entries.insert("dead".to_owned(), dead.downgrade());
        }
        drop(dead);
        let before = budget.cpu_metadata().unwrap();
        let snapshot = scoped_registry_cpu_metadata(&scopes).unwrap();
        assert_eq!(snapshot.entries, 2);
        assert_eq!(snapshot.key_capacity_bytes, (spare_capacity + 4) as u64);
        assert!(snapshot.key_capacity_bytes > 256);
        assert_eq!(
            snapshot.owned_direct_heap_upper_bytes,
            tree::<String, WeakConsumerLease>(2).unwrap() + snapshot.key_capacity_bytes
        );
        assert_eq!(budget.cpu_metadata().unwrap(), before);
        assert_eq!(scopes.lock().unwrap().len(), 2);
        assert!(
            scopes
                .lock()
                .unwrap()
                .get("dead")
                .unwrap()
                .upgrade()
                .is_none()
        );
        drop(live);
        assert_eq!(scoped_registry_cpu_metadata(&scopes).unwrap(), snapshot);
        assert_eq!(budget.cpu_metadata().unwrap().consumers, 0);
    }
    #[test]
    fn dropping_registry_does_not_bound_external_strong_or_weak_lifetimes() {
        struct Value(Arc<AtomicUsize>);
        impl Drop for Value {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let drops = Arc::new(AtomicUsize::new(0));
        let registry = SharedRegistry::new();
        let value = registry.shared(|| Value(drops.clone()));
        let weak = Arc::downgrade(&value);
        let current = registry_cpu_metadata(&registry, &scopes()).unwrap();
        assert!(
            current
                .coverage_gaps
                .external_service_strong_and_weak_allocations
        );
        assert!(current.coverage_gaps.ordinary_service_drop_tails);
        drop(registry);
        assert_eq!(drops.load(Ordering::Relaxed), 0);
        assert_eq!(Arc::strong_count(&value), 1);
        drop(value);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
        assert!(weak.upgrade().is_none());
        // This still owns the allocation's weak control block, outside the registry query.
        drop(weak);
    }
    #[test]
    fn checked_layout_failure_only_affects_query_and_factory_can_still_initialize() {
        let registry = SharedRegistry::new();
        registry.cell::<u64>();
        registry
            .entries
            .lock()
            .unwrap()
            .get_mut(&TypeId::of::<u64>())
            .unwrap()
            .direct_layout = Err(ResourceBudgetError::Overflow);
        let value = registry.shared(|| 113u64);
        assert_eq!(*value, 113);
        assert_eq!(registry.cpu_metadata(), Err(ResourceBudgetError::Overflow));
        assert_eq!(add(u64::MAX, 1), Err(ResourceBudgetError::Overflow));
        assert_eq!(mul(u64::MAX, 2), Err(ResourceBudgetError::Overflow));
        assert_eq!(
            tree::<TypeId, SharedRegistration>(usize::MAX),
            Err(ResourceBudgetError::Overflow)
        );
    }
    #[test]
    fn arc_alignment_and_tree_bounds_match_existing_public_layout_policy() {
        #[repr(align(64))]
        struct Aligned([u8; 64]);
        let aligned = Aligned([3; 64]);
        assert_eq!(aligned.0[0], 3);
        assert_eq!(arc_layout::<Aligned>().unwrap(), 128);
        let registry = SharedRegistry::new();
        registry.cell::<Aligned>();
        let before = registry.cpu_metadata().unwrap();
        registry.shared(|| aligned);
        assert_eq!(
            registry
                .cpu_metadata()
                .unwrap()
                .owned_direct_heap_upper_bytes
                - before.owned_direct_heap_upper_bytes,
            128
        );
        for n in [0, 1, 4] {
            // FramePins owns resource and physical trees with these exact key/value handles.
            let expected = add(
                tree::<
                    (ConsumerId, PhysicalKey),
                    super::super::super::resource_budget::ResourceLease,
                >(n)
                .unwrap(),
                tree::<PhysicalKey, super::super::super::resource_budget::PhysicalLease>(n)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                FramePins::forecast_cpu_metadata(n, n)
                    .unwrap()
                    .owned_heap_upper_bytes,
                expected
            );
        }
    }
    #[test]
    fn panic_keeps_cell_retryable_and_unused_factory_drops_outside_registry_lock() {
        let registry = Arc::new(SharedRegistry::new());
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            registry.shared::<u64>(|| panic!("intentional initializer failure"));
        }));
        assert!(failed.is_err());
        assert_eq!(registry.cpu_metadata().unwrap().uninitialized_types, 1);
        let value = registry.shared(|| 29u64);
        assert_eq!(*value, 29);
        struct ReenterOnDrop {
            registry: Arc<SharedRegistry>,
            drops: Arc<AtomicUsize>,
        }
        impl Drop for ReenterOnDrop {
            fn drop(&mut self) {
                assert_eq!(self.registry.cpu_metadata().unwrap().initialized_types, 1);
                self.drops.fetch_add(1, Ordering::Relaxed);
            }
        }
        let drops = Arc::new(AtomicUsize::new(0));
        let captured = ReenterOnDrop {
            registry: registry.clone(),
            drops: drops.clone(),
        };
        let hit = registry.shared(move || {
            drop(captured);
            31u64
        });
        assert!(Arc::ptr_eq(&hit, &value));
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }
}
