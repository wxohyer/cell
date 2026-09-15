//! Immutable decoded values with a content/layout identity. Only the canonical decoder can
//! construct them; renderer/host consumers cannot wrap arbitrary arrays as validated data.
use super::*;
use db::BlobId;
use std::{ops::Deref, sync::Arc};

#[derive(Debug)]
pub struct VerifiedPrimitive {
    fingerprint: BlobId,
    decoded: Arc<DecodedPrimitive>,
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
        }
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
    pub fn retained_bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.decoded.capacity() as u64 * std::mem::size_of::<Arc<DecodedTextureMip>>() as u64
            + self
                .decoded
                .iter()
                .map(|m| {
                    m.rgba8.capacity() as u64 + std::mem::size_of::<DecodedTextureMip>() as u64
                })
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
                    .checked_mul(s.format.size() as u64)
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
                    .and_then(|v| v.checked_mul(4))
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
