//! Shared retained Scene-source measurement for preparation and dynamic Host admission.
//! Addresses identify allocation sharing only while all measured values remain alive.
//! This numerical gate does not reserve ManagedSourceAdmission bytes or grant execution.
use crate::{ResourceError, ResourceErrorCode, scene::SceneRuntimeSnapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
fn budget_error() -> ResourceError {
    ResourceError::new(
        ResourceErrorCode::BudgetExceeded,
        "measure Scene sources",
        "aggregate Scene source budget exceeded",
    )
}
/// Addresses identify genuine allocation sharing. Equal hashes in independent
/// allocations are charged independently, including decoded CPU payloads.
#[derive(Debug)]
pub struct SceneSourceBudget {
    sources: BTreeSet<usize>,
    allocations: BTreeMap<usize, u64>,
    bytes: u64,
    max_bytes: u64,
    max_sources: usize,
    failed: bool,
}
impl SceneSourceBudget {
    /// Absolute retained-source cap shared by Player and package preparation.
    pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
    pub const MAX_SOURCES: usize = 256;
    /// Only stricter per-run limits are accepted. This is retained allocation
    /// measurement, not permission and not a reservation in a managed cache.
    pub fn with_limits(max_bytes: u64, max_sources: usize) -> Result<Self, ResourceError> {
        if max_bytes == 0
            || max_bytes > Self::MAX_BYTES
            || max_sources == 0
            || max_sources > Self::MAX_SOURCES
        {
            return Err(budget_error());
        }
        Ok(Self {
            max_bytes,
            max_sources,
            ..Default::default()
        })
    }
    pub fn retained_bytes(&self) -> u64 {
        self.bytes
    }
    /// A caller-owned per-run cache may retain entries not represented by the
    /// current sources. Charge its settled residency high-water mark once.
    /// This conservatively includes overlap with source sealed payloads; do not
    /// use it for an editor-global cache shared with unrelated work.
    pub fn cache(
        &mut self,
        cache: &Arc<crate::resource_cache::ResourceCache>,
    ) -> Result<(), ResourceError> {
        if self.failed {
            return Err(budget_error());
        }
        let result = cache
            .settled_residency_upper_bytes()
            .and_then(|bytes| self.allocation(Arc::as_ptr(cache) as usize, bytes));
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    pub fn source_count(&self) -> usize {
        self.sources.len()
    }
    pub fn allocation_count(&self) -> usize {
        self.allocations.len()
    }
    fn charge(&mut self, bytes: u64) -> Result<(), ResourceError> {
        let Some(next) = self.bytes.checked_add(bytes) else {
            self.failed = true;
            return Err(budget_error());
        };
        self.bytes = next;
        if self.bytes > self.max_bytes {
            self.failed = true;
            return Err(budget_error());
        }
        Ok(())
    }
    /// Charge one genuine allocation address. All recorded allocations must stay
    /// alive while this observer is reused; equal content is not allocation sharing.
    pub fn allocation(&mut self, address: usize, bytes: u64) -> Result<(), ResourceError> {
        if self.failed {
            return Err(budget_error());
        }
        let previous = self.allocations.get(&address).copied().unwrap_or(0);
        if bytes > previous {
            self.charge(bytes - previous)?;
            self.allocations.insert(address, bytes);
        }
        Ok(())
    }
    fn descriptor<T: serde::Serialize>(
        &mut self,
        address: usize,
        value: &T,
    ) -> Result<(), ResourceError> {
        // Conservative allowance for descriptor strings, maps, and vectors,
        // separate from exact raw and sealed decoded payload lengths.
        let len = serde_json::to_vec(value)
            .map_err(|cause| {
                ResourceError::new(
                    ResourceErrorCode::InvalidRequest,
                    "measure Scene sources",
                    cause.to_string(),
                )
            })?
            .len() as u64;
        let bytes = len
            .checked_mul(4)
            .and_then(|n| n.checked_add(std::mem::size_of::<T>() as u64))
            .ok_or_else(budget_error)?;
        self.allocation(address, bytes)
    }
    fn vector<T>(&mut self, value: &Vec<T>) -> Result<(), ResourceError> {
        if value.capacity() == 0 {
            return Ok(());
        }
        let bytes = (value.capacity() as u64)
            .checked_mul(std::mem::size_of::<T>() as u64)
            .ok_or_else(budget_error)?;
        self.allocation(value.as_ptr() as usize, bytes)
    }
    /// Admit a source and all of its retained raw/decoded allocations. Callers
    /// keep every admitted Arc alive until discarding this complete observer.
    /// Failure poisons the candidate budget; it cannot be reused as a refund.
    pub fn source(&mut self, source: &Arc<SceneRuntimeSnapshot>) -> Result<(), ResourceError> {
        if self.failed {
            return Err(budget_error());
        }
        let result = self.source_inner(source);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn source_inner(&mut self, source: &Arc<SceneRuntimeSnapshot>) -> Result<(), ResourceError> {
        if !self.sources.insert(Arc::as_ptr(source) as usize) {
            return Ok(());
        }
        if self.sources.len() > self.max_sources {
            self.failed = true;
            return Err(budget_error());
        }
        self.descriptor(Arc::as_ptr(source) as usize, &source.scene)?;
        let slots = [
            source.resources.prefabs.len(),
            source.resources.models.len(),
            source.resources.gaussians.len(),
            source.projection.generated.len(),
            source.effects.len(),
            source.effect_models.len(),
            source.materials.len(),
            source.textures.len(),
            source.animations.len(),
            source.gaussians.len(),
            source.audios.len(),
            source.blocks.len(),
            source.current_versions.len(),
            source.readiness.len(),
            source.effect_version_aliases.len(),
        ]
        .into_iter()
        .try_fold(0u64, |sum, count| sum.checked_add(count as u64))
        .ok_or_else(budget_error)?;
        self.charge(
            slots
                .checked_mul(256)
                .and_then(|n| {
                    n.checked_add(std::mem::size_of::<SceneRuntimeSnapshot>() as u64)
                        .and_then(|n| n.checked_add(64))
                })
                .ok_or_else(budget_error)?,
        )?;
        self.vector(&source.projection.entities)?;
        self.vector(&source.projection.draws)?;
        self.vector(&source.projection.lines)?;
        self.vector(&source.projection.gaussians)?;
        self.vector(&source.projection.lights)?;
        for entity in &source.projection.entities {
            if entity.name.capacity() > 0 {
                self.allocation(entity.name.as_ptr() as usize, entity.name.capacity() as u64)?;
            }
        }
        for draw in &source.projection.draws {
            if let Some(palette) = &draw.skin_palette {
                self.vector(palette)?;
            }
        }
        for (key, geometry) in &source.projection.generated {
            self.allocation(Arc::as_ptr(geometry) as usize, geometry.resident_bytes())?;
            if let Some(sealed) = source.prepared.generated(key) {
                self.allocation(Arc::as_ptr(&sealed) as usize, sealed.retained_bytes())?;
            }
        }
        for bytes in source.blocks.values() {
            self.allocation(bytes.as_ptr() as usize, bytes.len() as u64)?;
        }
        for value in source.resources.prefabs.values() {
            self.descriptor(Arc::as_ptr(value) as usize, &value.document)?;
        }
        for value in source.resources.models.values() {
            self.descriptor(Arc::as_ptr(value) as usize, &value.document)?;
            for primitive in value
                .document
                .meshes
                .iter()
                .flat_map(|mesh| &mesh.primitives)
            {
                let key = cell_3d::projection::PrimitiveKey {
                    model: value.version,
                    primitive: primitive.id.clone(),
                };
                if let Some(decoded) = source.prepared.primitive(&key, &value.document) {
                    self.allocation(Arc::as_ptr(&decoded) as usize, decoded.retained_bytes())?;
                }
            }
        }
        for (version, value) in &source.effect_models {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
            for primitive in value.meshes.iter().flat_map(|mesh| &mesh.primitives) {
                let key = cell_3d::projection::PrimitiveKey {
                    model: *version,
                    primitive: primitive.id.clone(),
                };
                if let Some(decoded) = source.prepared.primitive(&key, value) {
                    self.allocation(Arc::as_ptr(&decoded) as usize, decoded.retained_bytes())?;
                }
            }
        }
        for value in source.effects.values() {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
        }
        for value in source.materials.values() {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
        }
        for (version, value) in &source.textures {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
            if let Some(decoded) = source.prepared.mips(*version, value) {
                self.allocation(Arc::as_ptr(&decoded) as usize, decoded.retained_bytes())?;
            }
        }
        for value in source.animations.values() {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
        }
        for bytes in source.audios.values() {
            self.allocation(bytes.as_ptr() as usize, bytes.len() as u64)?;
        }
        for value in source.gaussians.values() {
            self.allocation(Arc::as_ptr(value) as usize, value.retained_bytes())?;
        }
        Ok(())
    }
}

impl Default for SceneSourceBudget {
    fn default() -> Self {
        Self {
            sources: BTreeSet::new(),
            allocations: BTreeMap::new(),
            bytes: 0,
            max_bytes: Self::MAX_BYTES,
            max_sources: Self::MAX_SOURCES,
            failed: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::SceneRootKind;
    use cell_3d::{document::SceneDocument, projection::ResourceVersion};
    fn source() -> Arc<SceneRuntimeSnapshot> {
        Arc::new(
            SceneRuntimeSnapshot::from_scene_document(
                db::ProjectId::from_bytes([1; 16]).unwrap(),
                db::AssetId::from_bytes([2; 16]).unwrap(),
                SceneRootKind::Scene,
                SceneDocument::new("Source budget"),
            )
            .unwrap(),
        )
    }
    #[test]
    fn audio_allocations_are_charged_once_only_when_they_really_share_memory() {
        let version = ResourceVersion {
            asset: db::AssetId::from_bytes([3; 16]).unwrap(),
            revision: db::AssetRevisionId::from_bytes([4; 16]).unwrap(),
        };
        let mut first = source();
        Arc::make_mut(&mut first)
            .audios
            .insert(version, Arc::from(vec![7; 8192]));
        let shared = Arc::new(first.as_ref().clone());
        let mut independent = first.as_ref().clone();
        independent.audios.insert(version, Arc::from(vec![7; 8192]));
        let independent = Arc::new(independent);
        let mut sharing = SceneSourceBudget::default();
        sharing.source(&first).unwrap();
        let before = sharing.retained_bytes();
        sharing.source(&first.clone()).unwrap();
        assert_eq!(sharing.retained_bytes(), before);
        sharing.source(&shared).unwrap();
        let mut copying = SceneSourceBudget::default();
        copying.source(&first).unwrap();
        copying.source(&independent).unwrap();
        assert_eq!(copying.retained_bytes() - sharing.retained_bytes(), 8192);
        assert_eq!(sharing.source_count(), 2);
    }
    #[test]
    fn individually_small_scenes_are_rejected_when_the_retained_run_total_overflows() {
        let first = source();
        let second = Arc::new(first.as_ref().clone());
        let mut measure = SceneSourceBudget::default();
        measure.source(&first).unwrap();
        measure.source(&second).unwrap();
        let cap = measure.retained_bytes() - 1;
        for item in [&first, &second] {
            SceneSourceBudget::with_limits(cap, 256)
                .unwrap()
                .source(item)
                .unwrap();
        }
        let mut combined = SceneSourceBudget::with_limits(cap, 256).unwrap();
        combined.source(&first).unwrap();
        assert_eq!(
            combined.source(&second).unwrap_err().code(),
            ResourceErrorCode::BudgetExceeded
        );
        // A rejected candidate cannot be reused as an implicit refund.
        assert!(combined.source(&first).is_err());
    }
}
