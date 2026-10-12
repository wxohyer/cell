use super::*;
use crate::core::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, DeviceBudgetLimits, ResourceClass,
};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Probe {
    drops: Arc<AtomicUsize>,
    on_drop: Option<Box<dyn FnOnce() + Send + Sync>>,
}
impl Drop for Probe {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
        if let Some(f) = self.on_drop.take() {
            f();
        }
    }
}
fn setup() -> (DeviceBudget, Arc<SharedGpuPool<Probe>>, ConsumerLease) {
    let budget = DeviceBudget::new(
        701,
        DeviceBudgetLimits {
            max_physical_bytes: 32,
            ..Default::default()
        },
    );
    let consumer = budget
        .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
        .unwrap();
    let pool = Arc::new(SharedGpuPool::new(budget.clone()));
    (budget, pool, consumer)
}
fn key() -> PhysicalKey {
    PhysicalKey {
        digest: [71; 32],
        representation: [13; 32],
    }
}
fn info() -> ResourceInfo {
    ResourceInfo {
        class: ResourceClass::PipelineAuxiliary,
        bytes: 8,
    }
}

#[test]
fn staged_creation_is_unique_waiters_publish_only_actual_resident_value() {
    let (budget, pool, consumer) = setup();
    let creation = match pool.reserve_staged(&consumer, key(), info()).unwrap() {
        SharedGpuStage::Creation(value) => value,
        _ => panic!("first request must create"),
    };
    let reader = budget
        .register_consumer(ConsumerKind::Other, ConsumerBudgetLimits::default())
        .unwrap();
    let mut waiting = match pool.reserve_staged(&reader, key(), info()).unwrap() {
        SharedGpuStage::Waiting(value) => value,
        _ => panic!("one producer only"),
    };
    assert!(matches!(
        pool.finish_waiting(&mut waiting),
        Err(ResourceBudgetError::Busy)
    ));
    assert_eq!(pool.stats().resources, 0);
    assert_eq!(budget.stats().physical_bytes, 8);
    assert_eq!(budget.stats().reservations, 2);
    assert!(matches!(
        pool.acquire::<ResourceBudgetError, _>(&reader, key(), info(), || {
            panic!("a synchronous miss cannot duplicate a live asynchronous creator")
        }),
        Err(ResourceBudgetError::Busy)
    ));
    let drops = Arc::new(AtomicUsize::new(0));
    let created = pool
        .finish_creation(
            creation,
            PoolValue::with_owned_metadata_upper(
                Probe {
                    drops: drops.clone(),
                    on_drop: None,
                },
                0,
            ),
        )
        .unwrap();
    let joined = pool.finish_waiting(&mut waiting).unwrap();
    assert!(Arc::ptr_eq(&created.resource, &joined.resource));
    assert_eq!(pool.stats().allocations, 1);
    assert_eq!(budget.stats().reservations, 0);
    assert_eq!(pool.clear_unused(), 0, "Ready owners block eviction");
    let cached = match pool.reserve_staged(&reader, key(), info()).unwrap() {
        SharedGpuStage::Resident(value) => value,
        _ => panic!("actual resident cache hit"),
    };
    assert!(Arc::ptr_eq(&joined.resource, &cached.resource));
    drop(waiting);
    drop(created);
    drop(joined);
    drop(cached);
    assert_eq!(pool.clear_unused(), 1);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(budget.stats().physical_bytes, 0);
}

#[test]
fn cancelled_reader_keeps_live_producer_charge_until_result_destruction() {
    let (budget, pool, consumer) = setup();
    let creation = match pool.reserve_staged(&consumer, key(), info()).unwrap() {
        SharedGpuStage::Creation(v) => v,
        _ => panic!(),
    };
    let waiting = match pool.reserve_staged(&consumer, key(), info()).unwrap() {
        SharedGpuStage::Waiting(v) => v,
        _ => panic!(),
    };
    drop(waiting);
    assert_eq!(budget.stats().physical_bytes, 8);
    assert_eq!(budget.stats().reservations, 1);
    // The detached producer still owns its unique ticket while unwanted.
    assert_eq!(
        creation.reservation.allocation_state(),
        Ok(AllocationState::Create)
    );
    let observed = budget.clone();
    let weak = Arc::downgrade(&pool);
    let drops = Arc::new(AtomicUsize::new(0));
    let value = Probe {
        drops: drops.clone(),
        on_drop: Some(Box::new(move || {
            assert!(weak.upgrade().unwrap().state.try_lock().is_ok());
            assert_eq!(
                observed.stats().physical_bytes,
                8,
                "actual backend value drops before charge"
            );
        })),
    };
    drop(value);
    drop(creation);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(budget.stats().reservations, 0);
    assert_eq!(budget.stats().physical_bytes, 0);
    assert_eq!(pool.stats().allocations, 0);
}

#[test]
fn failed_settled_commit_destroys_value_outside_pool_lock_before_releasing_charge() {
    let (budget, pool, consumer) = setup();
    let creation = match pool.reserve_staged(&consumer, key(), info()).unwrap() {
        SharedGpuStage::Creation(v) => v,
        _ => panic!(),
    };
    let observed = budget.clone();
    let weak = Arc::downgrade(&pool);
    let drops = Arc::new(AtomicUsize::new(0));
    budget.invalidate();
    let value = Probe {
        drops: drops.clone(),
        on_drop: Some(Box::new(move || {
            assert!(weak.upgrade().unwrap().state.try_lock().is_ok());
            assert_eq!(observed.stats().physical_bytes, 8);
        })),
    };
    assert!(matches!(
        pool.finish_creation(creation, PoolValue::with_owned_metadata_upper(value, 0)),
        Err(ResourceBudgetError::DeviceLost)
    ));
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(budget.stats().physical_bytes, 0);
    assert_eq!(pool.stats().allocations, 0);
}
