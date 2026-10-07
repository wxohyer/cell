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
            for component in bytes.chunks_exact(2) {
                let bits = u16::from_le_bytes(component.try_into().unwrap());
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
    pub blocks: Vec<DataBlock>,
    /// Base level followed by optional consecutive levels. No row padding, straight alpha.
    pub mips: Vec<TextureMip>,
}
impl TextureAsset {
    pub fn validate(&self) -> AssetResult<()> {
        let blocks = block_map(&self.blocks)?;
        require(!self.mips.is_empty() && self.mips.len() <= 15, "mip count")?;
        let mut expected = (self.mips[0].width, self.mips[0].height);
        require(
            expected.0 > 0 && expected.1 > 0 && expected.0 <= 16_384 && expected.1 <= 16_384,
            "texture dimensions",
        )?;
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
                chunk.validate(&blocks, self.format.bytes_per_pixel())?;
                used.insert(chunk.role.as_str());
                size = size.checked_add(chunk.len).ok_or(AssetError::Budget)?;
            }
            require(
                size == mip.width as u64 * mip.height as u64 * self.format.bytes_per_pixel(),
                "mip pixel byte count",
            )?;
            total = total.checked_add(size).ok_or(AssetError::Budget)?;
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
