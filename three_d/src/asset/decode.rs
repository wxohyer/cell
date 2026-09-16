//! Checked CPU decoding of canonical packed streams. Callers retain ownership of immutable blocks.

use std::collections::{BTreeMap, BTreeSet};

use super::*;

/// Owned, tightly packed primitive attributes in canonical local coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedPrimitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub tangents: Option<Vec<[f32; 4]>>,
    pub texcoords: Vec<Vec<[f32; 2]>>,
    pub colors: Option<Vec<[f32; 4]>>,
    pub joints: Option<Vec<[u16; 4]>>,
    pub weights: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u32>,
}

/// One tightly packed, top-left-origin mip, retaining the canonical straight-alpha RGBA8 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedTextureMip {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

impl ModelAsset {
    /// Decodes one stable primitive identity. The output budget counts packed attribute/index bytes.
    ///
    /// Metadata and the complete output budget are checked before requesting blocks or allocating
    /// output vectors. Each referenced block is requested once, validated for length/digest and all
    /// typed uses of that role, then borrowed unchanged for decoding. Unrelated blocks are not read.
    pub fn decode_primitive<'a>(
        &self,
        primitive: &LocalId,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<DecodedPrimitive> {
        self.validate()?;
        self.decode_primitive_validated(primitive, max_output_bytes, block, |role, bytes| {
            self.validate_blob(role, bytes)
        })
    }

    pub(super) fn decode_primitive_validated<'a>(
        &self,
        primitive: &LocalId,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
        validate_contents: impl Fn(&str, &[u8]) -> AssetResult<()>,
    ) -> AssetResult<DecodedPrimitive> {
        let primitive = self
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .find(|candidate| candidate.id == *primitive)
            .ok_or(AssetError::Invalid("primitive identity"))?;
        primitive_streams(primitive).try_fold(0, |total, stream| {
            output_bytes(total, stream.count, stream.format.size(), max_output_bytes)
        })?;
        let roles: BTreeSet<_> = primitive_streams(primitive)
            .flat_map(|stream| stream.chunks.iter().map(|chunk| chunk.role.as_str()))
            .collect();
        let mut blocks = BTreeMap::new();
        for descriptor in self
            .blocks
            .iter()
            .filter(|entry| roles.contains(entry.role.as_str()))
        {
            let bytes = verified_block(descriptor, &block)?;
            validate_contents(&descriptor.role, bytes)?;
            blocks.insert(descriptor.role.as_str(), bytes);
        }
        Ok(DecodedPrimitive {
            positions: float_stream(&primitive.positions, &blocks)?,
            normals: primitive
                .normals
                .as_ref()
                .map(|stream| float_stream(stream, &blocks))
                .transpose()?,
            tangents: primitive
                .tangents
                .as_ref()
                .map(|stream| float_stream(stream, &blocks))
                .transpose()?,
            texcoords: primitive
                .texcoords
                .iter()
                .map(|stream| float_stream(stream, &blocks))
                .collect::<AssetResult<_>>()?,
            colors: primitive
                .colors
                .as_ref()
                .map(|stream| float_stream(stream, &blocks))
                .transpose()?,
            joints: primitive
                .joints
                .as_ref()
                .map(|stream| u16x4_stream(stream, &blocks))
                .transpose()?,
            weights: primitive
                .weights
                .as_ref()
                .map(|stream| float_stream(stream, &blocks))
                .transpose()?,
            indices: index_stream(&primitive.indices, &blocks)?,
        })
    }
}

impl TextureAsset {
    /// Decodes one mip without reading blocks referenced only by other levels.
    /// Metadata, the level, and this mip's complete RGBA8 output budget are checked before reads.
    /// Each referenced block is requested once and verified for its full length and digest.
    pub fn decode_mip<'a>(
        &self,
        level: usize,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<DecodedTextureMip> {
        self.validate()?;
        let mip = self
            .mips
            .get(level)
            .ok_or(AssetError::Invalid("mip level"))?;
        output_bytes(
            0,
            u64::from(mip.width) * u64::from(mip.height),
            4,
            max_output_bytes,
        )?;
        let roles: BTreeSet<_> = mip.chunks.iter().map(|chunk| chunk.role.as_str()).collect();
        let mut blocks = BTreeMap::new();
        for descriptor in self
            .blocks
            .iter()
            .filter(|entry| roles.contains(entry.role.as_str()))
        {
            blocks.insert(
                descriptor.role.as_str(),
                verified_block(descriptor, &block)?,
            );
        }
        decode_texture_mip(mip, &blocks)
    }

    /// Decodes all consecutive mips without changing channel order, origin or alpha convention.
    /// The output budget covers the sum of RGBA8 bytes across every mip and is checked before reads.
    pub fn decode_mips<'a>(
        &self,
        max_output_bytes: u64,
        block: impl Fn(&DataBlock) -> Option<&'a [u8]>,
    ) -> AssetResult<Vec<DecodedTextureMip>> {
        self.validate()?;
        self.mips.iter().try_fold(0, |total, mip| {
            output_bytes(
                total,
                u64::from(mip.width) * u64::from(mip.height),
                4,
                max_output_bytes,
            )
        })?;
        let mut blocks = BTreeMap::new();
        for descriptor in &self.blocks {
            blocks.insert(
                descriptor.role.as_str(),
                verified_block(descriptor, &block)?,
            );
        }
        let mut result = output_vec(self.mips.len() as u64)?;
        for mip in &self.mips {
            result.push(decode_texture_mip(mip, &blocks)?);
        }
        Ok(result)
    }
}

fn decode_texture_mip(
    mip: &TextureMip,
    blocks: &BTreeMap<&str, &[u8]>,
) -> AssetResult<DecodedTextureMip> {
    let count = u64::from(mip.width) * u64::from(mip.height) * 4;
    let mut rgba8 = output_vec(count)?;
    for chunk in &mip.chunks {
        rgba8.extend_from_slice(chunk_bytes(chunk, blocks)?);
    }
    require(rgba8.len() as u64 == count, "decoded mip byte count")?;
    Ok(DecodedTextureMip {
        width: mip.width,
        height: mip.height,
        rgba8,
    })
}

pub(super) fn primitive_streams(primitive: &MeshPrimitive) -> impl Iterator<Item = &TypedStream> {
    std::iter::once(&primitive.positions)
        .chain(primitive.normals.iter())
        .chain(primitive.tangents.iter())
        .chain(primitive.texcoords.iter())
        .chain(primitive.colors.iter())
        .chain(primitive.joints.iter())
        .chain(primitive.weights.iter())
        .chain(std::iter::once(&primitive.indices))
}

fn u16x4_stream(
    stream: &TypedStream,
    blocks: &BTreeMap<&str, &[u8]>,
) -> AssetResult<Vec<[u16; 4]>> {
    require(stream.format == ElementFormat::U16x4, "decoded joint width")?;
    let mut output = output_vec(stream.count)?;
    for chunk in &stream.chunks {
        let bytes = chunk_bytes(chunk, blocks)?;
        let elements = bytes.chunks_exact(8);
        require(elements.remainder().is_empty(), "split decoded joints")?;
        for element in elements {
            output.push(std::array::from_fn(|index| {
                u16::from_le_bytes(element[index * 2..index * 2 + 2].try_into().unwrap())
            }));
        }
    }
    require(output.len() as u64 == stream.count, "decoded joint count")?;
    Ok(output)
}

fn output_bytes(total: u64, count: u64, stride: u64, limit: u64) -> AssetResult<u64> {
    total
        .checked_add(count.checked_mul(stride).ok_or(AssetError::Budget)?)
        .filter(|bytes| *bytes <= limit)
        .ok_or(AssetError::Budget)
}

fn output_vec<T>(count: u64) -> AssetResult<Vec<T>> {
    let count = usize::try_from(count).map_err(|_| AssetError::Budget)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(count)
        .map_err(|_| AssetError::Budget)?;
    Ok(output)
}

fn verified_block<'a>(
    descriptor: &DataBlock,
    block: &impl Fn(&DataBlock) -> Option<&'a [u8]>,
) -> AssetResult<&'a [u8]> {
    let bytes = block(descriptor).ok_or(AssetError::Invalid("missing decode block"))?;
    require(
        bytes.len() as u64 == descriptor.len && db::BlobId::for_bytes(bytes) == descriptor.blob,
        "blob length or digest",
    )?;
    Ok(bytes)
}

fn chunk_bytes<'a>(chunk: &BlobSpan, blocks: &BTreeMap<&str, &'a [u8]>) -> AssetResult<&'a [u8]> {
    chunk.bytes(
        blocks
            .get(chunk.role.as_str())
            .copied()
            .ok_or(AssetError::Invalid("missing decode block"))?,
    )
}

fn float_stream<const N: usize>(
    stream: &TypedStream,
    blocks: &BTreeMap<&str, &[u8]>,
) -> AssetResult<Vec<[f32; N]>> {
    require(
        stream.format.size() == (N * 4) as u64,
        "decoded attribute width",
    )?;
    let mut output = output_vec(stream.count)?;
    for chunk in &stream.chunks {
        let bytes = chunk_bytes(chunk, blocks)?;
        let elements = bytes.chunks_exact(N * 4);
        require(elements.remainder().is_empty(), "split decoded attribute")?;
        for element in elements {
            let mut value = [0.0; N];
            for (value, bytes) in value.iter_mut().zip(element.chunks_exact(4)) {
                *value = f32::from_le_bytes(
                    bytes
                        .try_into()
                        .map_err(|_| AssetError::Invalid("float bytes"))?,
                );
            }
            output.push(value);
        }
    }
    require(
        output.len() as u64 == stream.count,
        "decoded attribute count",
    )?;
    Ok(output)
}

fn index_stream(stream: &TypedStream, blocks: &BTreeMap<&str, &[u8]>) -> AssetResult<Vec<u32>> {
    let mut output = output_vec(stream.count)?;
    for chunk in &stream.chunks {
        let bytes = chunk_bytes(chunk, blocks)?;
        let elements = bytes.chunks_exact(4);
        require(elements.remainder().is_empty(), "split decoded index")?;
        for bytes in elements {
            output.push(u32::from_le_bytes(
                bytes
                    .try_into()
                    .map_err(|_| AssetError::Invalid("index bytes"))?,
            ));
        }
    }
    require(output.len() as u64 == stream.count, "decoded index count")?;
    Ok(output)
}
