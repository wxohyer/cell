//! Static resource representation keys and atomic cross-pool admission for one renderer update.
use super::{
    StaticRenderError,
    scene::{Geometry, Texture},
};
use crate::core::{resource_budget::*, shared_gpu_pool::*};
use cell_3d::{
    asset::{LocalId, ModelAsset, TextureAsset},
    projection::PrimitiveKey,
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) type GeometryPool = SharedGpuPool<Geometry>;
pub(super) type TexturePool = SharedGpuPool<Texture>;
fn representation(tag: &[u8]) -> [u8; 32] {
    let mut result = [0; 32];
    result[..tag.len()].copy_from_slice(tag);
    result
}
pub(super) fn geometry_key(
    model: &ModelAsset,
    primitive: &LocalId,
) -> Result<PhysicalKey, StaticRenderError> {
    let mut rep = representation(b"cell.mesh.v1");
    rep[16..24].copy_from_slice(&(super::scene::vertex_bytes() as u64).to_le_bytes());
    rep[24..32].copy_from_slice(&(super::scene::skin_vertex_bytes() as u64).to_le_bytes());
    Ok(PhysicalKey {
        digest: *model.primitive_fingerprint(primitive)?.as_bytes(),
        representation: rep,
    })
}
pub(super) fn texture_key(texture: &TextureAsset) -> Result<PhysicalKey, StaticRenderError> {
    // Canonical RGBA8, complete mips, 2D, sRGB + linear views, texture binding + upload.
    Ok(PhysicalKey {
        digest: *texture.mip_fingerprint()?.as_bytes(),
        representation: representation(b"cell.rgba8.srgb-linear.v1"),
    })
}
pub(super) fn material_key() -> PhysicalKey {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let serial = NEXT
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .expect("material allocation identity exhausted");
    let mut digest = [0; 32];
    digest[..8].copy_from_slice(&serial.to_le_bytes());
    PhysicalKey {
        digest,
        representation: representation(b"cell.material.uniform.v1"),
    }
}

/// Called while the device allocation transaction gate is held. Validate every admission before
/// allocating/uploading any candidate resource. Failed admission never replaces accepted state.
pub(super) fn reserve_candidate(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    geometry_pool: &GeometryPool,
    texture_pool: &TexturePool,
    requests: &BTreeMap<PhysicalKey, ResourceInfo>,
) -> Result<BTreeMap<PhysicalKey, Reservation>, StaticRenderError> {
    let attempt = || -> Result<BTreeMap<PhysicalKey, Reservation>, ResourceBudgetError> {
        let mut pending = BTreeMap::new();
        for (&key, &info) in requests {
            let reservation = budget.reserve(consumer, key, info)?;
            if reservation.allocation_state()? == AllocationState::Waiting {
                return Err(ResourceBudgetError::Busy);
            }
            pending.insert(key, reservation);
        }
        Ok(pending)
    };
    match attempt() {
        Ok(value) => return Ok(value),
        Err(error) => {
            if !matches!(
                error,
                ResourceBudgetError::DeviceBudgetExceeded | ResourceBudgetError::LimitExceeded(_)
            ) {
                return Err(error.into());
            }
            let stats = budget.stats();
            let logical = consumer.stats();
            let extra_logical = requests
                .iter()
                .filter(|(key, _)| !consumer.contains_resource(**key))
                .try_fold(0u64, |n, (_, i)| {
                    n.checked_add(i.bytes).ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_logical_count = requests
                .keys()
                .filter(|key| !consumer.contains_resource(**key))
                .count();
            if logical
                .working_set_bytes
                .checked_add(extra_logical)
                .is_none_or(|n| n > consumer.limits().max_working_set_bytes)
                || logical.resources.saturating_add(extra_logical_count)
                    > consumer.limits().max_resources
            {
                return Err(ResourceBudgetError::ConsumerBudgetExceeded.into());
            }
            let extra_physical = requests
                .iter()
                .filter(|(key, _)| budget.resource_info(**key).is_none())
                .try_fold(0u64, |n, (_, i)| {
                    n.checked_add(i.bytes).ok_or(ResourceBudgetError::Overflow)
                })?;
            let extra_physical_count = requests
                .keys()
                .filter(|key| budget.resource_info(**key).is_none())
                .count();
            let reclaim = geometry_pool.reclaimable_bytes() + texture_pool.reclaimable_bytes();
            let reclaim_count =
                geometry_pool.reclaimable_entries() + texture_pool.reclaimable_entries();
            if stats
                .physical_bytes
                .saturating_sub(reclaim)
                .checked_add(extra_physical)
                .is_none_or(|n| n > budget.limits().max_physical_bytes)
                || stats
                    .physical_resources
                    .saturating_sub(reclaim_count)
                    .saturating_add(extra_physical_count)
                    > budget.limits().max_resources
                || reclaim_count == 0
            {
                return Err(error.into());
            }
            geometry_pool.clear_unused();
            texture_pool.clear_unused();
        }
    }
    attempt().map_err(Into::into)
}

pub(super) fn take_reservation(
    reservations: &mut BTreeMap<PhysicalKey, Reservation>,
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    key: PhysicalKey,
    info: ResourceInfo,
) -> Result<Reservation, StaticRenderError> {
    // Multiple canonical versions may identify the same physical representation in this batch.
    match reservations.remove(&key) {
        Some(value) => Ok(value),
        None => budget.reserve(consumer, key, info).map_err(Into::into),
    }
}

pub(super) type GeometryKeys = BTreeMap<PrimitiveKey, PhysicalKey>;
