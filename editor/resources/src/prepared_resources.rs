//! Frozen, verified CPU representations shared by authorized snapshot consumers.
use crate::resource_cache::*;
use cell_3d::{
    asset::*,
    projection::{GeneratedGeometryKey, PrimitiveKey, ResourceVersion},
};
use cell_project::{ProjectSessionErrorCode, ProjectSessionPortError};
use cell_storage::OperationContext;
use db::BlobId;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Default)]
pub struct PreparedResources {
    /// Keep the accounting owner alive as long as any snapshot consumes its cached values.
    pub cache: Option<Arc<ResourceCache>>,
    primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
    generated: BTreeMap<GeneratedGeometryKey, Arc<VerifiedPrimitive>>,
    mips: BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
}
impl std::fmt::Debug for PreparedResources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedResources")
            .field("primitives", &self.primitives.len())
            .field("textures", &self.mips.len())
            .finish()
    }
}
fn invalid(e: impl std::fmt::Display) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::InvalidRequest,
        "prepare shared CPU resources",
        e.to_string(),
    )
}
impl PreparedResources {
    /// Only the loader calls this after comparing complete, newly authorized descriptors
    /// with a retained plan. Cloning these sealed values does not decode or allocate payloads.
    pub fn retain_versions(&self, versions: &std::collections::BTreeSet<ResourceVersion>) -> Self {
        Self {
            cache: self.cache.clone(),
            generated: self.generated.clone(),
            primitives: self
                .primitives
                .iter()
                .filter(|(k, _)| versions.contains(&k.model))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            mips: self
                .mips
                .iter()
                .filter(|(k, _)| versions.contains(k))
                .map(|(k, v)| (*k, v.clone()))
                .collect(),
        }
    }
    /// Assemble values already sealed by the canonical decoder, for offline/procedural sources.
    /// This performs no IO, decoding or authorization. The host owns source authorization and
    /// budgets; lookups still compare each sealed fingerprint with the requested descriptor.
    /// Cache-backed callers must also retain that cache owner (the public `cache` field).
    pub fn from_verified(
        primitives: BTreeMap<PrimitiveKey, Arc<VerifiedPrimitive>>,
        mips: BTreeMap<ResourceVersion, Arc<VerifiedTextureMips>>,
    ) -> Self {
        Self {
            cache: None,
            generated: BTreeMap::new(),
            primitives,
            mips,
        }
    }
    pub fn extend(&mut self, other: Self) {
        if self.cache.is_none() {
            self.cache = other.cache;
        }
        self.primitives.extend(other.primitives);
        self.generated.extend(other.generated);
        self.mips.extend(other.mips);
    }
    pub fn primitive(
        &self,
        key: &PrimitiveKey,
        model: &ModelAsset,
    ) -> Option<Arc<VerifiedPrimitive>> {
        let value = self.primitives.get(key)?;
        (model.primitive_fingerprint(&key.primitive).ok()? == value.fingerprint())
            .then(|| value.clone())
    }
    pub fn generated(&self, key: &GeneratedGeometryKey) -> Option<Arc<VerifiedPrimitive>> {
        self.generated
            .get(key)
            .filter(|value| value.fingerprint() == key.fingerprint)
            .cloned()
    }
    pub async fn prepare_generated_cached(
        &mut self,
        projection: &cell_3d::projection::SceneProjection,
        context: &OperationContext,
    ) -> Result<(), ProjectSessionPortError> {
        let Some(cache) = self.cache.clone() else {
            return self.prepare_generated(projection);
        };
        let mut next = BTreeMap::new();
        for (key, value) in &projection.generated {
            let cell_3d::parametric::GeneratedCurve::Tube(mesh) = value.as_ref() else {
                continue;
            };
            let size = mesh.resident_bytes();
            let cached = cache
                .get_or_prepare(
                    ResourceCacheKey {
                        class: ResourceCacheClass::Geometry,
                        digest: key.fingerprint,
                    },
                    ResourcePrepareBudget {
                        value_bytes: size
                            .checked_mul(2)
                            .and_then(|v| v.checked_add(4096))
                            .ok_or_else(|| invalid("generated CPU budget overflow"))?,
                        scratch_bytes: size,
                    },
                    context.clone(),
                    |shared| async move {
                        shared.check(0).map_err(invalid)?;
                        let sealed = VerifiedPrimitive::from_generated(mesh).map_err(invalid)?;
                        shared.check(0).map_err(invalid)?;
                        Ok(ResourceCacheValue::Geometry(Arc::new(sealed)))
                    },
                )
                .await?;
            let ResourceCacheValue::Geometry(sealed) = cached else {
                return Err(invalid("generated resource cache type"));
            };
            next.insert(key.clone(), sealed);
        }
        self.generated = next;
        Ok(())
    }
    pub fn prepare_generated(
        &mut self,
        projection: &cell_3d::projection::SceneProjection,
    ) -> Result<(), ProjectSessionPortError> {
        self.prepare_generated_with_cancel(projection, &|| false)
    }
    pub fn prepare_generated_with_cancel(
        &mut self,
        projection: &cell_3d::projection::SceneProjection,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), ProjectSessionPortError> {
        let mut next = BTreeMap::new();
        for (key, value) in &projection.generated {
            let cell_3d::parametric::GeneratedCurve::Tube(mesh) = value.as_ref() else {
                continue;
            };
            if cancelled() {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Cancelled,
                    "prepare generated geometry",
                    "generation cancelled",
                ));
            }
            let sealed = self.generated(key).map(Ok).unwrap_or_else(|| {
                VerifiedPrimitive::from_generated_with_cancel(mesh, cancelled)
                    .map(Arc::new)
                    .map_err(invalid)
            })?;
            next.insert(key.clone(), sealed);
        }
        self.generated = next;
        Ok(())
    }
    pub fn mips(
        &self,
        version: ResourceVersion,
        texture: &TextureAsset,
    ) -> Option<Arc<VerifiedTextureMips>> {
        let value = self.mips.get(&version)?;
        (texture.mip_fingerprint().ok()? == value.fingerprint()).then(|| value.clone())
    }
    pub async fn prepare(
        cache: Option<Arc<ResourceCache>>,
        models: &BTreeMap<ResourceVersion, Arc<ModelAsset>>,
        textures: &BTreeMap<ResourceVersion, Arc<TextureAsset>>,
        requested_textures: &std::collections::BTreeSet<ResourceVersion>,
        blocks: &BTreeMap<BlobId, Arc<[u8]>>,
        context: &OperationContext,
    ) -> Result<Self, ProjectSessionPortError> {
        let Some(cache) = cache else {
            return Ok(Self::default());
        };
        let mut result = Self {
            cache: Some(cache.clone()),
            ..Default::default()
        };
        for (version, model) in models {
            let validated = model.validated().map_err(invalid)?;
            for primitive in model.meshes.iter().flat_map(|m| &m.primitives) {
                let size = model
                    .primitive_output_bytes(&primitive.id)
                    .map_err(invalid)?;
                let upper = size
                    .checked_mul(2)
                    .and_then(|v| v.checked_add(4096))
                    .ok_or_else(|| invalid("decoded primitive budget overflow"))?;
                let key = ResourceCacheKey {
                    class: ResourceCacheClass::Geometry,
                    digest: model
                        .primitive_fingerprint(&primitive.id)
                        .map_err(invalid)?,
                };
                let validated = &validated;
                let value = cache
                    .get_or_prepare(
                        key,
                        ResourcePrepareBudget {
                            value_bytes: upper,
                            scratch_bytes: size,
                        },
                        context.clone(),
                        |shared| async move {
                            shared.check(0).map_err(invalid)?;
                            let value = validated
                                .decode_verified_primitive(&primitive.id, size, |b| {
                                    blocks.get(&b.blob).map(AsRef::as_ref)
                                })
                                .map_err(invalid)?;
                            shared.check(0).map_err(invalid)?;
                            Ok(ResourceCacheValue::Geometry(Arc::new(value)))
                        },
                    )
                    .await?;
                let ResourceCacheValue::Geometry(value) = value else {
                    return Err(invalid("wrong shared primitive type"));
                };
                result.primitives.insert(
                    PrimitiveKey {
                        model: *version,
                        primitive: primitive.id.clone(),
                    },
                    value,
                );
            }
        }
        for (version, texture) in textures {
            if !requested_textures.contains(version) {
                continue;
            }
            // Descriptor presence is not readiness: R07 may intentionally omit these pixels.
            if texture.blocks.iter().any(|b| !blocks.contains_key(&b.blob)) {
                continue;
            }
            texture.validate().map_err(invalid)?;
            let size = texture.mip_output_bytes().map_err(invalid)?;
            let upper = size
                .checked_mul(2)
                .and_then(|v| v.checked_add(4096))
                .ok_or_else(|| invalid("decoded mip budget overflow"))?;
            let key = ResourceCacheKey {
                class: ResourceCacheClass::Mips,
                digest: texture.mip_fingerprint().map_err(invalid)?,
            };
            let value = cache
                .get_or_prepare(
                    key,
                    ResourcePrepareBudget {
                        value_bytes: upper,
                        scratch_bytes: size,
                    },
                    context.clone(),
                    |shared| async move {
                        shared.check(0).map_err(invalid)?;
                        let value = texture
                            .decode_verified_mips(size, |b| blocks.get(&b.blob).map(AsRef::as_ref))
                            .map_err(invalid)?;
                        shared.check(0).map_err(invalid)?;
                        Ok(ResourceCacheValue::Mips(Arc::new(value)))
                    },
                )
                .await?;
            let ResourceCacheValue::Mips(value) = value else {
                return Err(invalid("wrong shared mip type"));
            };
            result.mips.insert(*version, value);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod generated_tests {
    use super::*;
    use cell_3d::{parametric::*, projection::*};
    #[test]
    fn generated_cpu_cache_reuses_payload_and_recovers_only_generator_origin() {
        pollster::block_on(async {
            let mesh = generate_mesh(&ParametricMeshKind::Cube.default_mesh()).unwrap();
            let key = GeneratedGeometryKey {
                generator_version: PARAMETRIC_GENERATOR_VERSION,
                fingerprint: mesh.fingerprint(),
            };
            let projection = SceneProjection {
                generated: BTreeMap::from([(
                    key.clone(),
                    Arc::new(GeneratedCurve::Tube(mesh.clone())),
                )]),
                ..Default::default()
            };
            let cache = Arc::new(ResourceCache::new(Default::default()));
            let mut first = PreparedResources {
                cache: Some(cache.clone()),
                ..Default::default()
            };
            first
                .prepare_generated_cached(&projection, &OperationContext::default())
                .await
                .unwrap();
            let sealed = first.generated(&key).unwrap();
            assert!(Arc::ptr_eq(&sealed.decoded_arc(), &mesh.decoded_arc()));
            let (_, warm) = cache.generated_mesh(key.fingerprint).unwrap();
            assert!(Arc::ptr_eq(&warm.decoded_arc(), &mesh.decoded_arc()));
            let rebuilt = generate_mesh(&ParametricMeshKind::Cube.default_mesh()).unwrap();
            assert!(!Arc::ptr_eq(&rebuilt.decoded_arc(), &mesh.decoded_arc()));
            let second_projection = SceneProjection {
                generated: BTreeMap::from([(key.clone(), Arc::new(GeneratedCurve::Tube(rebuilt)))]),
                ..Default::default()
            };
            let mut second = PreparedResources {
                cache: Some(cache.clone()),
                ..Default::default()
            };
            second
                .prepare_generated_cached(&second_projection, &OperationContext::default())
                .await
                .unwrap();
            assert!(Arc::ptr_eq(&sealed, &second.generated(&key).unwrap()));
            assert_eq!(cache.stats().preparations, 1);
        });
    }
}

#[cfg(test)]
#[path = "hdr_mips_tests.rs"]
mod hdr_mips_tests;
