//! Static resource representation keys and atomic cross-pool admission for one renderer update.
use super::{StaticRenderError, scene::Geometry};
use crate::core::{resource_budget::*, shared_gpu_pool::*};
use cell_3d::{
    asset::{LocalId, ModelAsset, TextureAsset},
    projection::{PrimitiveKey, ResourceVersion},
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) type GeometryPool = SharedGpuPool<Geometry>;
pub(super) type TexturePool = crate::core::gpu_texture::TexturePool;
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
    Ok(crate::core::gpu_texture::texture_key_from_fingerprint(
        *texture.mip_fingerprint()?.as_bytes(),
    ))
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

/// Cumulative CPU preparation work, separate from uploaded bytes and GPU frame timings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StaticPreparationStats {
    pub preparation_calls: u64,
    pub model_metadata_validations: u64,
    pub model_owner_hits: u64,
    pub geometry_fingerprints: u64,
    pub geometry_identity_hits: u64,
    pub decoded_source_queries: u64,
    pub pending_decoded_reuses: u64,
}
#[derive(Default)]
pub(super) struct PreparationCache {
    models: BTreeMap<ResourceVersion, ModelIdentity>,
    stats: StaticPreparationStats,
}
struct ModelIdentity {
    owner: super::SourceModelOwner,
    keys: BTreeMap<LocalId, PhysicalKey>,
}
impl super::StaticSceneRenderer {
    pub fn preparation_stats(&self) -> StaticPreparationStats {
        self.preparation_cache.lock().unwrap().stats
    }
    pub(super) fn preparation_work(&self, change: impl FnOnce(&mut StaticPreparationStats)) {
        change(&mut self.preparation_cache.lock().unwrap().stats);
    }
    pub(super) fn retain_preparation_models(
        &self,
        versions: &std::collections::BTreeSet<ResourceVersion>,
    ) {
        self.preparation_cache
            .lock()
            .unwrap()
            .models
            .retain(|version, _| versions.contains(version));
    }
    pub(super) fn prepare_model_identity(
        &self,
        version: ResourceVersion,
        model: &ModelAsset,
        source: &dyn super::SceneRenderSource,
    ) -> Result<Option<super::SourceModelOwner>, StaticRenderError> {
        let mut cache = self.preparation_cache.lock().unwrap();
        if let Some(owner) = cache
            .models
            .get(&version)
            .filter(|entry| entry.owner.matches(version, model))
            .map(|entry| entry.owner.clone())
        {
            cache.stats.model_owner_hits += 1;
            return Ok(Some(owner));
        }
        drop(cache);
        let Some(owner) = source.model_owner(version) else {
            return Ok(None);
        };
        if !owner.matches(version, model) {
            return Err(StaticRenderError::Missing("model owner identity"));
        }
        // A strong owner is not a validation assertion. Only this renderer seals a new owner.
        model.validate()?;
        let mut cache = self.preparation_cache.lock().unwrap();
        cache.stats.model_metadata_validations += 1;
        cache.models.insert(
            version,
            ModelIdentity {
                owner: owner.clone(),
                keys: BTreeMap::new(),
            },
        );
        Ok(Some(owner))
    }
    pub(super) fn prepare_geometry_identity(
        &self,
        version: ResourceVersion,
        owner: Option<&super::SourceModelOwner>,
        model: &ModelAsset,
        primitive: &LocalId,
    ) -> Result<PhysicalKey, StaticRenderError> {
        if let Some(owner) = owner {
            if !owner.matches(version, model) {
                return Err(StaticRenderError::Missing(
                    "model changed during preparation",
                ));
            }
            let mut cache = self.preparation_cache.lock().unwrap();
            if let Some(key) = cache
                .models
                .get(&version)
                .filter(|entry| entry.owner.same_allocation(owner))
                .and_then(|entry| entry.keys.get(primitive))
                .copied()
            {
                cache.stats.geometry_identity_hits += 1;
                return Ok(key);
            }
        }
        let key = geometry_key(model, primitive)?;
        let mut cache = self.preparation_cache.lock().unwrap();
        cache.stats.geometry_fingerprints += 1;
        if let Some(owner) = owner {
            if let Some(entry) = cache
                .models
                .get_mut(&version)
                .filter(|entry| entry.owner.same_allocation(owner))
            {
                entry.keys.insert(primitive.clone(), key);
            }
        }
        Ok(key)
    }
}
