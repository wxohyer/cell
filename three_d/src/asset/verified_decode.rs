//! Immutable decoded values with a content/layout identity. Only the canonical decoder can
//! construct them; renderer/host consumers cannot wrap arbitrary arrays as validated data.
use super::*;
use db::BlobId;
use std::{ops::Deref, sync::Arc};

#[derive(Debug)]
pub struct VerifiedPrimitive {
    fingerprint: BlobId,
    decoded: Arc<DecodedPrimitive>,
    generated: Option<(u32, Bounds)>,
}
impl Deref for VerifiedPrimitive {
    type Target = DecodedPrimitive;
    fn deref(&self) -> &Self::Target {
        &self.decoded
    }
}
impl VerifiedPrimitive {
    pub(super) fn from_checked(fingerprint: BlobId, decoded: DecodedPrimitive) -> Self {
        Self {
            fingerprint,
            decoded: Arc::new(decoded),
            generated: None,
        }
    }
    /// Seal an immutable result from the pure parametric generator. No Catalog identity,
    /// descriptor, or temporary Model is created; the generator version/parameters address it.
    pub fn from_generated(mesh: &crate::parametric::GeneratedMesh) -> AssetResult<Self> {
        Self::from_generated_with_cancel(mesh, &|| false)
    }
    pub fn from_generated_with_cancel(
        mesh: &crate::parametric::GeneratedMesh,
        cancelled: &dyn Fn() -> bool,
    ) -> AssetResult<Self> {
        if cancelled() {
            return Err(AssetError::Invalid("generated preparation cancelled"));
        }
        let decoded = mesh.decoded();
        let n = decoded.positions.len();
        // GeneratedMesh fields are private; its only constructors have already checked every
        // finite stream, index, triangle, normal and tangent. Repeating that bounded generator
        // proof here would remesh/scan a large object on the UI thread for every cache adoption.
        if n == 0
            || decoded.indices.is_empty()
            || !decoded.indices.len().is_multiple_of(3)
            || decoded.normals.as_ref().is_none_or(|v| v.len() != n)
            || decoded.tangents.as_ref().is_none_or(|v| v.len() != n)
            || decoded.texcoords.len() != 1
            || decoded.texcoords[0].len() != n
            || decoded.joints.is_some()
            || decoded.weights.is_some()
        {
            return Err(AssetError::Invalid("generated primitive streams"));
        }
        if n > crate::parametric::MAX_GENERATED_VERTICES
            || decoded.indices.len() / 3 > crate::parametric::MAX_GENERATED_TRIANGLES
            || mesh.resident_bytes() > crate::parametric::MAX_GENERATED_BYTES
        {
            return Err(AssetError::Budget);
        }
        Ok(Self {
            fingerprint: mesh.fingerprint(),
            decoded: mesh.decoded_arc(),
            generated: Some((
                crate::parametric::PARAMETRIC_GENERATOR_VERSION,
                mesh.bounds(),
            )),
        })
    }
    /// Recover only a generator-origin immutable payload from the shared CPU cache. A Model
    /// decoder result has no generator proof even if a caller supplies the same lookup digest.
    pub fn generated_mesh(&self) -> Option<(u32, crate::parametric::GeneratedMesh)> {
        let (version, bounds) = self.generated?;
        Some((
            version,
            crate::parametric::GeneratedMesh::from_verified_parts(
                self.decoded.clone(),
                bounds,
                self.fingerprint,
            ),
        ))
    }
    pub fn decoded_arc(&self) -> Arc<DecodedPrimitive> {
        self.decoded.clone()
    }
    pub fn decoded_ref_count(&self) -> usize {
        Arc::strong_count(&self.decoded)
    }
    pub fn fingerprint(&self) -> BlobId {
        self.fingerprint
    }
    /// Owned allocation payload, excluding allocator bookkeeping and Arc control header.
    pub fn retained_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + std::mem::size_of::<DecodedPrimitive>() as u64
            + self.decoded.positions.capacity() as u64 * 12
            + self.decoded.indices.capacity() as u64 * 4
            + self
                .decoded
                .normals
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 12)
            + self
                .decoded
                .tangents
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 16)
            + self
                .decoded
                .colors
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 16)
            + self
                .decoded
                .joints
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 8)
            + self
                .decoded
                .weights
                .as_ref()
                .map_or(0, |v| v.capacity() as u64 * 16)
            + self.decoded.texcoords.capacity() as u64 * std::mem::size_of::<Vec<[f32; 2]>>() as u64
            + self
                .decoded
                .texcoords
                .iter()
                .map(|v| v.capacity() as u64 * 8)
                .sum::<u64>()
    }
}

#[derive(Debug)]
pub struct VerifiedTextureMips {
    fingerprint: BlobId,
    decoded: Vec<Arc<DecodedTextureMip>>,
}
impl Deref for VerifiedTextureMips {
    type Target = [Arc<DecodedTextureMip>];
    fn deref(&self) -> &Self::Target {
        &self.decoded
    }
}
impl VerifiedTextureMips {
    pub fn fingerprint(&self) -> BlobId {
        self.fingerprint
    }
    /// This proof's direct layout, excluding shared decoded mip allocations,
    /// allocator bookkeeping and the Arc control header.
    pub fn direct_layout_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.decoded.capacity() as u64 * std::mem::size_of::<Arc<DecodedTextureMip>>() as u64
    }
    pub fn retained_bytes(&self) -> u64 {
        self.direct_layout_bytes()
            + self
                .decoded
                .iter()
                .map(|m| m.capacity_bytes() + std::mem::size_of::<DecodedTextureMip>() as u64)
                .sum::<u64>()
    }
}

impl ModelAsset {
    /// Includes the primitive's complete stream layout and immutable blob identities; transforms
    /// and material overrides do not change local geometry or prevent legitimate cache sharing.
    pub fn primitive_fingerprint(&self, primitive: &LocalId) -> AssetResult<BlobId> {
        let primitive = self
            .meshes
            .iter()
            .flat_map(|m| &m.primitives)
            .find(|p| &p.id == primitive)
            .ok_or(AssetError::Invalid("primitive identity"))?;
        let roles: std::collections::BTreeSet<_> = super::decode::primitive_streams(primitive)
            .flat_map(|s| s.chunks.iter().map(|c| c.role.as_str()))
            .collect();
        let blocks: Vec<_> = self
            .blocks
            .iter()
            .filter(|b| roles.contains(b.role.as_str()))
            .collect();
        Ok(BlobId::for_bytes(&serde_json::to_vec(&(
            "cell-decoded-primitive-v1",
            primitive,
            blocks,
        ))?))
    }
    pub fn primitive_output_bytes(&self, primitive: &LocalId) -> AssetResult<u64> {
        let p = self
            .meshes
            .iter()
            .flat_map(|m| &m.primitives)
            .find(|p| &p.id == primitive)
            .ok_or(AssetError::Invalid("primitive identity"))?;
        let mut streams = vec![&p.positions, &p.indices];
        streams.extend(p.normals.iter());
        streams.extend(p.tangents.iter());
        streams.extend(p.colors.iter());
        streams.extend(p.joints.iter());
        streams.extend(p.weights.iter());
        streams.extend(p.texcoords.iter());
        streams.into_iter().try_fold(0u64, |n, s| {
            n.checked_add(
                s.count
                    .checked_mul(s.format.size())
                    .ok_or(AssetError::Budget)?,
            )
            .ok_or(AssetError::Budget)
        })
    }
    pub fn decode_verified_primitive<'a>(
        &self,
        primitive: &LocalId,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<VerifiedPrimitive> {
        self.validated()?
            .decode_verified_primitive(primitive, max_output_bytes, block)
    }
}
impl TextureAsset {
    pub fn mip_fingerprint(&self) -> AssetResult<BlobId> {
        Ok(BlobId::for_bytes(&serde_json::to_vec(&(
            "cell-decoded-mips-v1",
            self,
        ))?))
    }
    pub fn mip_output_bytes(&self) -> AssetResult<u64> {
        self.mips.iter().try_fold(0u64, |n, m| {
            n.checked_add(
                u64::from(m.width)
                    .checked_mul(u64::from(m.height))
                    .and_then(|v| v.checked_mul(self.format.bytes_per_pixel()))
                    .ok_or(AssetError::Budget)?,
            )
            .ok_or(AssetError::Budget)
        })
    }
    pub fn decode_verified_mips<'a>(
        &self,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<VerifiedTextureMips> {
        let decoded = self.decode_mips(max_output_bytes, block)?;
        Ok(VerifiedTextureMips {
            fingerprint: self.mip_fingerprint()?,
            decoded: decoded.into_iter().map(Arc::new).collect(),
        })
    }
}

#[cfg(test)]
mod generated_origin_tests {
    use super::*;
    #[test]
    fn direct_layout_keeps_spare_capacity_and_excludes_shared_mips() {
        let mut text = String::with_capacity(256);
        text.push_str("node");
        let id = LocalId::new(text).unwrap();
        assert_eq!(id.heap_capacity_bytes(), 256);
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"node\"");
        let mut decoded = Vec::with_capacity(8);
        let mut rgba8 = Vec::with_capacity(128);
        rgba8.extend_from_slice(&[0; 4]);
        decoded.push(Arc::new(DecodedTextureMip {
            width: 1,
            height: 1,
            pixels: crate::asset::TexturePixels::Rgba8Unorm(rgba8),
        }));
        let proof = VerifiedTextureMips {
            fingerprint: BlobId::for_bytes(b"layout"),
            decoded,
        };
        assert_eq!(
            proof.direct_layout_bytes(),
            (std::mem::size_of::<VerifiedTextureMips>()
                + 8 * std::mem::size_of::<Arc<DecodedTextureMip>>()) as u64
        );
        assert_eq!(
            proof.retained_bytes(),
            proof.direct_layout_bytes() + std::mem::size_of::<DecodedTextureMip>() as u64 + 128
        );
    }
    #[test]
    fn a_model_decoder_seal_cannot_be_used_as_generated_origin_proof() {
        let mesh = crate::parametric::generate_mesh(
            &crate::parametric::ParametricMeshKind::Cube.default_mesh(),
        )
        .unwrap();
        let canonical = VerifiedPrimitive::from_checked(mesh.fingerprint(), mesh.decoded().clone());
        assert!(canonical.generated_mesh().is_none());
        let generated = VerifiedPrimitive::from_generated(&mesh).unwrap();
        let (version, recovered) = generated.generated_mesh().unwrap();
        assert_eq!(version, crate::parametric::PARAMETRIC_GENERATOR_VERSION);
        assert_eq!(recovered.fingerprint(), mesh.fingerprint());
        assert!(Arc::ptr_eq(&recovered.decoded_arc(), &mesh.decoded_arc()));
    }
}
