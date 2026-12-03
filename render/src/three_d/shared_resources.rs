//! Static resource representation keys and atomic cross-pool admission for one renderer update.
use super::{StaticRenderError, scene::Geometry};
use crate::core::{resource_budget::*, shared_gpu_pool::*};
use cell_3d::{
    asset::{LocalId, ModelAsset, TextureAsset},
    projection::{GeometrySourceKey, ResourceVersion},
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) type GeometryPool = SharedGpuPool<Geometry>;
pub(super) type TexturePool = crate::core::gpu_texture::TexturePool;
pub(super) type MaterialPool = SharedGpuPool<super::scene::MaterialGpu>;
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
// A portable wire index stream follows the unchanged triangle index stream.
pub(super) fn with_wire_indices(mut key: PhysicalKey) -> PhysicalKey {
    key.representation[13] = 1;
    key
}
pub(super) fn has_wire_indices(key: PhysicalKey) -> bool {
    key.representation[13] == 1
}

pub(super) fn generated_geometry_key(
    key: &cell_3d::projection::GeneratedGeometryKey,
) -> PhysicalKey {
    let mut rep = representation(b"cell.generated.v1");
    rep[16..20].copy_from_slice(&key.generator_version.to_le_bytes());
    rep[20..24].copy_from_slice(&(super::scene::vertex_bytes() as u32).to_le_bytes());
    rep[24..28].copy_from_slice(&(super::scene::skin_vertex_bytes() as u32).to_le_bytes());
    PhysicalKey {
        digest: *key.fingerprint.as_bytes(),
        representation: rep,
    }
}
pub(super) fn texture_key(texture: &TextureAsset) -> Result<PhysicalKey, StaticRenderError> {
    // Canonical RGBA8, complete mips, 2D, sRGB + linear views, texture binding + upload.
    Ok(crate::core::gpu_texture::texture_key_from_fingerprint(
        *texture.mip_fingerprint()?.as_bytes(),
    ))
}
pub(super) fn material_key(
    uniform: &[u8],
    textures: [PhysicalKey; 7],
    samplers: [PhysicalKey; 7],
    demand: cell_3d::display::ResourceDemand,
    blend: bool,
    double_sided: bool,
) -> PhysicalKey {
    let mut hasher = Sha256::new();
    hasher.update(b"cell.material.bind.v3");
    hasher.update(uniform);
    for key in textures.into_iter().chain(samplers) {
        hasher.update(key.digest);
        hasher.update(key.representation);
    }
    hasher.update([
        demand.alpha_coverage as u8,
        demand.base_color as u8,
        demand.pbr_maps as u8,
        demand.matcap as u8,
        demand.studio_ibl as u8,
        blend as u8,
        double_sided as u8,
    ]);
    PhysicalKey {
        digest: hasher.finalize().into(),
        representation: representation(b"cell.material.bind.v3"),
    }
}

#[cfg(test)]
mod material_key_tests {
    use super::*;

    #[test]
    fn immutable_binding_key_includes_uniform_textures_samplers_and_demand() {
        let texture = PhysicalKey {
            digest: [1; 32],
            representation: [2; 32],
        };
        let sampler = PhysicalKey {
            digest: [3; 32],
            representation: [4; 32],
        };
        let base = material_key(
            &[0; 16],
            [texture; 7],
            [sampler; 7],
            cell_3d::display::ResourceDemand::FULL,
            false,
            false,
        );
        assert_eq!(
            base,
            material_key(
                &[0; 16],
                [texture; 7],
                [sampler; 7],
                cell_3d::display::ResourceDemand::FULL,
                false,
                false,
            )
        );
        assert_ne!(
            base,
            material_key(
                &[1; 16],
                [texture; 7],
                [sampler; 7],
                cell_3d::display::ResourceDemand::FULL,
                false,
                false,
            )
        );
        let mut other_textures = [texture; 7];
        other_textures[2].digest[0] ^= 1;
        assert_ne!(
            base,
            material_key(
                &[0; 16],
                other_textures,
                [sampler; 7],
                cell_3d::display::ResourceDemand::FULL,
                false,
                false,
            )
        );
        let mut other_samplers = [sampler; 7];
        other_samplers[4].digest[0] ^= 1;
        assert_ne!(
            base,
            material_key(
                &[0; 16],
                [texture; 7],
                other_samplers,
                cell_3d::display::ResourceDemand::FULL,
                false,
                false,
            )
        );
        assert_ne!(
            base,
            material_key(
                &[0; 16],
                [texture; 7],
                [sampler; 7],
                cell_3d::display::ResourceDemand::FULL,
                true,
                false,
            )
        );
    }
}

/// Called while the device allocation transaction gate is held. Validate every admission before
/// allocating/uploading any candidate resource. Failed admission never replaces accepted state.
pub(super) fn reserve_candidate(
    budget: &DeviceBudget,
    consumer: &ConsumerLease,
    geometry_pool: &GeometryPool,
    texture_pool: &TexturePool,
    material_pool: &MaterialPool,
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
            let reclaim = geometry_pool.reclaimable_bytes()
                + texture_pool.reclaimable_bytes()
                + material_pool.reclaimable_bytes();
            let reclaim_count = geometry_pool.reclaimable_entries()
                + texture_pool.reclaimable_entries()
                + material_pool.reclaimable_entries();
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
            material_pool.clear_unused();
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

pub(super) type GeometryKeys = BTreeMap<GeometrySourceKey, PhysicalKey>;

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
    pub full_draws_examined: u64,
    pub material_only_calls: u64,
    pub material_slots_prepared: u64,
    pub texture_descriptors_validated: u64,
    /// Descriptor/mip identity hash operations, not a hardware texel fetch counter.
    pub texture_fingerprints: u64,
    pub material_signature_bytes: u64,
    pub material_metadata_validations: u64,
    pub material_owner_hits: u64,
    pub texture_owner_hits: u64,
    pub material_signature_hits: u64,
}
/// Count actual full-path draws once at scope exit, including failed preparation, without
/// adding a preparation-cache lock to every draw.
pub(super) struct FullDrawCounter<'a> {
    pub renderer: &'a super::StaticSceneRenderer,
    pub examined: u64,
}
impl Drop for FullDrawCounter<'_> {
    fn drop(&mut self) {
        self.renderer.preparation_work(|s| {
            s.full_draws_examined = s.full_draws_examined.saturating_add(self.examined)
        });
    }
}
#[derive(Default)]
pub(super) struct PreparationCache {
    models: BTreeMap<ResourceVersion, ModelIdentity>,
    pub(super) materials: BTreeMap<ResourceVersion, MaterialIdentity>,
    textures: BTreeMap<ResourceVersion, TextureIdentity>,
    pub(super) stats: StaticPreparationStats,
}
struct ModelIdentity {
    owner: super::SourceModelOwner,
    keys: BTreeMap<LocalId, PhysicalKey>,
}
pub(super) struct MaterialIdentity {
    pub owner: super::SourceMaterialOwner,
    pub demand: cell_3d::display::ResourceDemand,
    pub versions: [Option<ResourceVersion>; 7],
    pub cpu: super::scene::CpuMaterial,
    pub physical: Option<([PhysicalKey; 7], [PhysicalKey; 7], PhysicalKey)>,
}
struct TextureIdentity {
    owner: super::SourceTextureOwner,
    physical: PhysicalKey,
}
impl super::StaticSceneRenderer {
    pub(super) fn retain_preparation_materials(
        &self,
        versions: &std::collections::BTreeSet<ResourceVersion>,
    ) {
        self.preparation_cache
            .lock()
            .unwrap()
            .materials
            .retain(|v, _| versions.contains(v));
    }
    pub(super) fn retain_preparation_textures(
        &self,
        versions: &std::collections::BTreeSet<ResourceVersion>,
    ) {
        self.preparation_cache
            .lock()
            .unwrap()
            .textures
            .retain(|v, _| versions.contains(v));
    }
    pub(super) fn prepare_texture_identity(
        &self,
        version: ResourceVersion,
        document: &TextureAsset,
        source: &dyn super::SceneRenderSource,
    ) -> Result<PhysicalKey, StaticRenderError> {
        let mut cache = self.preparation_cache.lock().unwrap();
        if let Some(entry) = cache
            .textures
            .get(&version)
            .filter(|e| e.owner.matches(version, document))
        {
            let physical = entry.physical;
            cache.stats.texture_owner_hits += 1;
            return Ok(physical);
        }
        drop(cache);
        let owner = source.texture_owner(version);
        if owner
            .as_ref()
            .is_some_and(|owner| !owner.matches(version, document))
        {
            return Err(StaticRenderError::Missing("texture owner identity"));
        }
        self.preparation_work(|s| s.texture_descriptors_validated += 1);
        document.validate()?;
        self.preparation_work(|s| s.texture_fingerprints += 1);
        let physical = texture_key(document)?;
        if let Some(owner) = owner {
            self.preparation_cache
                .lock()
                .unwrap()
                .textures
                .insert(version, TextureIdentity { owner, physical });
        }
        Ok(physical)
    }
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
        if let Some(owner) = owner
            && let Some(entry) = cache
                .models
                .get_mut(&version)
                .filter(|entry| entry.owner.same_allocation(owner))
        {
            entry.keys.insert(primitive.clone(), key);
        }
        Ok(key)
    }
}
