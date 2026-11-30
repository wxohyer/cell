use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelFormat {
    Rgba8Unorm,
    /// Four finite IEEE binary16 channels, packed little-endian and linear.
    Rgba16Float,
}
impl PixelFormat {
    pub fn bytes_per_pixel(self) -> u64 {
        match self {
            Self::Rgba8Unorm => 4,
            Self::Rgba16Float => 8,
        }
    }
    pub(crate) fn validate_pixel_bytes(self, bytes: &[u8]) -> AssetResult<()> {
        require(
            (bytes.len() as u64).is_multiple_of(self.bytes_per_pixel()),
            "split texture pixel",
        )?;
        if self == Self::Rgba16Float {
            for component in bytes.as_chunks::<2>().0 {
                let bits = u16::from_le_bytes(*component);
                require(bits & 0x7c00 != 0x7c00, "non-finite half texture component")?;
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelOrigin {
    TopLeft,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureEncoding {
    #[default]
    Raw,
    Png,
    Jpeg,
}
impl TextureEncoding {
    pub fn is_raw(&self) -> bool {
        matches!(self, Self::Raw)
    }
    pub(crate) fn image_format(self) -> Option<image::ImageFormat> {
        match self {
            Self::Raw => None,
            Self::Png => Some(image::ImageFormat::Png),
            Self::Jpeg => Some(image::ImageFormat::Jpeg),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureMip {
    pub width: u32,
    pub height: u32,
    pub chunks: Vec<BlobSpan>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureAsset {
    pub format: PixelFormat,
    pub origin: PixelOrigin,
    #[serde(default, skip_serializing_if = "TextureEncoding::is_raw")]
    pub encoding: TextureEncoding,
    pub blocks: Vec<DataBlock>,
    /// Base level followed by optional consecutive levels. No row padding, straight alpha.
    pub mips: Vec<TextureMip>,
}
impl TextureAsset {
    pub fn validate(&self) -> AssetResult<()> {
        let blocks = block_map(&self.blocks)?;
        require(!self.mips.is_empty() && self.mips.len() <= 15, "mip count")?;
        if !self.encoding.is_raw() {
            require(
                self.format == PixelFormat::Rgba8Unorm,
                "compressed texture pixel format",
            )?;
        }
        let mut expected = (self.mips[0].width, self.mips[0].height);
        require(
            expected.0 > 0 && expected.1 > 0 && expected.0 <= 16_384 && expected.1 <= 16_384,
            "texture dimensions",
        )?;
        let alignment = if self.encoding.is_raw() {
            self.format.bytes_per_pixel()
        } else {
            1
        };
        let mut used = BTreeSet::new();
        let mut count = 0usize;
        let mut total = 0u64;
        for (level, mip) in self.mips.iter().enumerate() {
            if level > 0 {
                require(expected != (1, 1), "extra mip after 1x1")?;
                expected = ((expected.0 / 2).max(1), (expected.1 / 2).max(1));
            }
            require((mip.width, mip.height) == expected, "mip dimensions")?;
            let mut size = 0u64;
            count = count
                .checked_add(mip.chunks.len())
                .ok_or(AssetError::Budget)?;
            if count > MAX_ITEMS {
                return Err(AssetError::Budget);
            }
            for chunk in &mip.chunks {
                chunk.validate(&blocks, alignment)?;
                used.insert(chunk.role.as_str());
                size = size.checked_add(chunk.len).ok_or(AssetError::Budget)?;
            }
            let decoded_bytes =
                mip.width as u64 * mip.height as u64 * self.format.bytes_per_pixel();
            if self.encoding.is_raw() {
                require(size == decoded_bytes, "mip pixel byte count")?;
            } else {
                require(
                    size > 0 && size <= decoded_bytes.max(65_536),
                    "compressed mip byte count",
                )?;
            }
            total = total.checked_add(decoded_bytes).ok_or(AssetError::Budget)?;
        }
        if total > 1024 * 1024 * 1024 {
            return Err(AssetError::Budget);
        }
        require(used.len() == blocks.len(), "unreferenced texture block")
    }
    /// Validate this role's identity and EVERY mip span using it, including
    /// uses outside a requested single decode level. Unreferenced padding has
    /// no typed pixel meaning and is covered only by the blob SHA.
    pub fn validate_blob(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        self.validate()?;
        let block = self
            .blocks
            .iter()
            .find(|b| b.role == role)
            .ok_or(AssetError::Invalid("unknown blob role"))?;
        require(
            bytes.len() as u64 == block.len && db::BlobId::for_bytes(bytes) == block.blob,
            "blob length or digest",
        )?;
        self.validate_blob_contents(role, bytes)
    }
    pub(crate) fn validate_blob_contents(&self, role: &str, bytes: &[u8]) -> AssetResult<()> {
        if let Some(image_format) = self.encoding.image_format() {
            for mip in &self.mips {
                if let [span] = mip.chunks.as_slice()
                    && span.role == role
                {
                    let slice = span.bytes(bytes)?;
                    let mut limits = image::Limits::default();
                    limits.max_image_width = Some(mip.width);
                    limits.max_image_height = Some(mip.height);
                    let mut reader =
                        image::ImageReader::with_format(std::io::Cursor::new(slice), image_format);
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
                } else {
                    for span in mip.chunks.iter().filter(|s| s.role == role) {
                        let _ = span.bytes(bytes)?;
                    }
                }
            }
            return Ok(());
        }
        for span in self
            .mips
            .iter()
            .flat_map(|m| &m.chunks)
            .filter(|s| s.role == role)
        {
            self.format.validate_pixel_bytes(span.bytes(bytes)?)?;
        }
        Ok(())
    }
}
