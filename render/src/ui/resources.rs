//! Allocation ownership shared by UI renderers and their external-image producers.
use crate::core::{
    device_resources::DeviceResources,
    resource_budget::{
        ConsumerLease, PhysicalKey, ResourceBudgetError, ResourceClass, ResourceInfo, ResourceLease,
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone)]
pub struct UiResourceScope {
    pub(crate) domain: Arc<DeviceResources>,
    pub(crate) consumer: ConsumerLease,
}
impl std::fmt::Debug for UiResourceScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiResourceScope")
            .field("consumer", &self.consumer.id())
            .finish()
    }
}
impl UiResourceScope {
    pub fn new(
        domain: Arc<DeviceResources>,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        if !domain.budget().owns_consumer(&consumer) {
            return Err(ResourceBudgetError::WrongDomain);
        }
        if !consumer.is_valid() {
            return Err(ResourceBudgetError::DeviceLost);
        }
        Ok(Self { domain, consumer })
    }
    /// UI mutable allocations have unique physical identity, never a content hash. A target
    /// transferred between registries reuses the original key and only adds a consumer binding.
    pub fn allocate(
        &self,
        class: ResourceClass,
        bytes: u64,
    ) -> Result<ResourceLease, ResourceBudgetError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| ResourceBudgetError::Overflow)?;
        let mut digest = [0; 32];
        digest[..8].copy_from_slice(&id.to_le_bytes());
        let mut representation = [0; 32];
        representation[..21].copy_from_slice(b"cell.ui.allocation.v1");
        self.domain
            .budget()
            .reserve(
                &self.consumer,
                PhysicalKey {
                    digest,
                    representation,
                },
                ResourceInfo { class, bytes },
            )?
            .commit()
    }
}
