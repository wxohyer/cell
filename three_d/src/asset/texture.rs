use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelFormat {
    Rgba8Unorm,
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
                chunk.validate(&blocks, 4)?;
                used.insert(chunk.role.as_str());
                size = size.checked_add(chunk.len).ok_or(AssetError::Budget)?;
            }
            require(
                size == mip.width as u64 * mip.height as u64 * 4,
                "mip pixel byte count",
            )?;
            total = total.checked_add(size).ok_or(AssetError::Budget)?;
        }
        if total > 1024 * 1024 * 1024 {
            return Err(AssetError::Budget);
        }
        require(used.len() == blocks.len(), "unreferenced texture block")
    }
}
