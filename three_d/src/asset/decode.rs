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

/// One canonical, tightly packed payload. Variants distinguish byte interpretation;
/// float bytes never inhabit the RGBA8 variant and have no parallel quantized copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TexturePixels {
    Rgba8Unorm(Vec<u8>),
    Rgba16Float(Vec<u8>),
}
impl TexturePixels {
    pub fn format(&self) -> PixelFormat {
        match self {
            Self::Rgba8Unorm(_) => PixelFormat::Rgba8Unorm,
            Self::Rgba16Float(_) => PixelFormat::Rgba16Float,
        }
    }
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Rgba8Unorm(v) | Self::Rgba16Float(v) => v,
        }
    }
    pub fn capacity_bytes(&self) -> u64 {
        match self {
            Self::Rgba8Unorm(v) | Self::Rgba16Float(v) => v.capacity() as u64,
        }
    }
}
/// One tightly packed, top-left-origin mip, retaining canonical straight-alpha bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedTextureMip {
    pub width: u32,
    pub height: u32,
    pub pixels: TexturePixels,
}
impl DecodedTextureMip {
    pub fn new_rgba8(width: u32, height: u32, bytes: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels: TexturePixels::Rgba8Unorm(bytes),
        }
    }
    pub fn format(&self) -> PixelFormat {
        self.pixels.format()
    }
    pub fn bytes(&self) -> &[u8] {
        self.pixels.bytes()
    }
    pub fn capacity_bytes(&self) -> u64 {
        self.pixels.capacity_bytes()
    }
    pub fn rgba8_bytes(&self) -> Option<&[u8]> {
        match &self.pixels {
            TexturePixels::Rgba8Unorm(v) => Some(v),
            _ => None,
        }
    }
    pub fn rgba8_bytes_mut(&mut self) -> Option<&mut Vec<u8>> {
        match &mut self.pixels {
            TexturePixels::Rgba8Unorm(v) => Some(v),
            _ => None,
        }
    }
    pub fn validate(&self) -> AssetResult<()> {
        let bytes = u64::from(self.width)
            .checked_mul(u64::from(self.height))
            .and_then(|v| v.checked_mul(self.format().bytes_per_pixel()))
            .ok_or(AssetError::Budget)?;
        require(
            self.width > 0 && self.height > 0 && bytes == self.bytes().len() as u64,
            "decoded mip dimensions/bytes",
        )?;
        self.format().validate_pixel_bytes(self.bytes())
    }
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
    /// Metadata, the level, and this mip's complete format-specific output budget are checked before reads.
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
            self.format.bytes_per_pixel(),
            max_output_bytes,
        )?;
        let roles: BTreeSet<_> = mip.chunks.iter().map(|chunk| chunk.role.as_str()).collect();
        let mut blocks = BTreeMap::new();
        for descriptor in self
            .blocks
            .iter()
            .filter(|entry| roles.contains(entry.role.as_str()))
        {
            let bytes = verified_block(descriptor, &block)?;
            self.validate_blob_contents(&descriptor.role, bytes)?;
            blocks.insert(descriptor.role.as_str(), bytes);
        }
        decode_texture_mip(self.format, self.encoding, mip, &blocks)
    }

    /// Decodes all consecutive mips without changing channel order, origin or alpha convention.
    /// The output budget covers the sum of format-specific bytes across every mip and is checked before reads.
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
                self.format.bytes_per_pixel(),
                max_output_bytes,
            )
        })?;
        let mut blocks = BTreeMap::new();
        for descriptor in &self.blocks {
            let bytes = verified_block(descriptor, &block)?;
            self.validate_blob_contents(&descriptor.role, bytes)?;
            blocks.insert(descriptor.role.as_str(), bytes);
        }
        let mut result = output_vec(self.mips.len() as u64)?;
        for mip in &self.mips {
            result.push(decode_texture_mip(
                self.format,
                self.encoding,
                mip,
                &blocks,
            )?);
        }
        Ok(result)
    }
}

fn decode_texture_mip(
    format: PixelFormat,
    encoding: TextureEncoding,
    mip: &TextureMip,
    blocks: &BTreeMap<&str, &[u8]>,
) -> AssetResult<DecodedTextureMip> {
    let count = u64::from(mip.width) * u64::from(mip.height) * format.bytes_per_pixel();
    if let Some(image_format) = encoding.image_format() {
        require(
            format == PixelFormat::Rgba8Unorm,
            "compressed texture pixel format",
        )?;
        let encoded_len = mip
            .chunks
            .iter()
            .try_fold(0u64, |sum, c| sum.checked_add(c.len))
            .ok_or(AssetError::Budget)?;
        let single_slice = if let [only] = mip.chunks.as_slice() {
            Some(chunk_bytes(only, blocks)?)
        } else {
            None
        };
        let mut scratch;
        let encoded = if let Some(slice) = single_slice {
            slice
        } else {
            scratch = output_vec(encoded_len)?;
            for chunk in &mip.chunks {
                scratch.extend_from_slice(chunk_bytes(chunk, blocks)?);
            }
            scratch.as_slice()
        };
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(mip.width);
        limits.max_image_height = Some(mip.height);
        limits.max_alloc = Some(count.saturating_mul(2).saturating_add(1024 * 1024));
        let mut reader =
            image::ImageReader::with_format(std::io::Cursor::new(encoded), image_format);
        reader.limits(limits);
        let decoder = reader
            .into_decoder()
            .map_err(|_| AssetError::Invalid("compressed texture header"))?;
        use image::ImageDecoder as _;
        require(
            decoder.dimensions() == (mip.width, mip.height)
                && matches!(
                    decoder.color_type(),
                    image::ColorType::L8
                        | image::ColorType::La8
                        | image::ColorType::Rgb8
                        | image::ColorType::Rgba8
                ),
            "compressed texture dimensions or color type",
        )?;
        let pixels = image::DynamicImage::from_decoder(decoder)
            .map_err(|_| AssetError::Invalid("compressed texture body"))?
            .into_rgba8()
            .into_raw();
        require(pixels.len() as u64 == count, "decoded mip byte count")?;
        return Ok(DecodedTextureMip {
            width: mip.width,
            height: mip.height,
            pixels: TexturePixels::Rgba8Unorm(pixels),
        });
    }
    let mut pixels = output_vec(count)?;
    for chunk in &mip.chunks {
        pixels.extend_from_slice(chunk_bytes(chunk, blocks)?);
    }
    require(pixels.len() as u64 == count, "decoded mip byte count")?;
    Ok(DecodedTextureMip {
        width: mip.width,
        height: mip.height,
        pixels: match format {
            PixelFormat::Rgba8Unorm => TexturePixels::Rgba8Unorm(pixels),
            PixelFormat::Rgba16Float => TexturePixels::Rgba16Float(pixels),
        },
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
        let (elements, remainder) = bytes.as_chunks::<8>();
        require(remainder.is_empty(), "split decoded joints")?;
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
            for (value, bytes) in value.iter_mut().zip(element.as_chunks::<4>().0) {
                *value = f32::from_le_bytes(*bytes);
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
        let (elements, remainder) = bytes.as_chunks::<4>();
        require(remainder.is_empty(), "split decoded index")?;
        for bytes in elements {
            output.push(u32::from_le_bytes(*bytes));
        }
    }
    require(output.len() as u64 == stream.count, "decoded index count")?;
    Ok(output)
}
