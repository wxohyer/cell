use super::*;
use db::BlobId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataBlock {
    pub role: String,
    pub blob: BlobId,
    pub len: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlobSpan {
    pub role: String,
    pub offset: u64,
    pub len: u64,
}

pub(crate) fn block_map(blocks: &[DataBlock]) -> AssetResult<BTreeMap<&str, u64>> {
    if blocks.len() > MAX_ITEMS {
        return Err(AssetError::Budget);
    }
    let mut result = BTreeMap::new();
    for block in blocks {
        require(
            text_valid(&block.role, 128) && block.role != "content",
            "blob role",
        )?;
        require(block.len > 0 && block.len <= MAX_BLOB_BYTES, "blob size")?;
        require(
            result.insert(block.role.as_str(), block.len).is_none(),
            "duplicate blob role",
        )?;
    }
    Ok(result)
}
impl BlobSpan {
    pub(crate) fn validate(&self, blocks: &BTreeMap<&str, u64>, alignment: u64) -> AssetResult<()> {
        let limit = blocks
            .get(self.role.as_str())
            .ok_or(AssetError::Invalid("missing blob role"))?;
        let end = self
            .offset
            .checked_add(self.len)
            .ok_or(AssetError::Invalid("span overflow"))?;
        require(
            self.len > 0
                && end <= *limit
                && self.offset.is_multiple_of(alignment)
                && self.len.is_multiple_of(alignment),
            "span range or alignment",
        )
    }
    pub(crate) fn bytes<'a>(&self, data: &'a [u8]) -> AssetResult<&'a [u8]> {
        let end = self
            .offset
            .checked_add(self.len)
            .ok_or(AssetError::Invalid("span overflow"))?;
        let start = usize::try_from(self.offset).map_err(|_| AssetError::Budget)?;
        let end = usize::try_from(end).map_err(|_| AssetError::Budget)?;
        data.get(start..end)
            .ok_or(AssetError::Invalid("span bytes"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ElementFormat {
    F32x2,
    F32x3,
    F32x4,
    U32,
    U16x4,
}
impl ElementFormat {
    pub fn size(self) -> u64 {
        match self {
            Self::F32x2 => 8,
            Self::F32x3 => 12,
            Self::F32x4 => 16,
            Self::U32 => 4,
            Self::U16x4 => 8,
        }
    }
}

/// Packed little-endian elements. Chunks are ordered and never split an element.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedStream {
    pub format: ElementFormat,
    pub count: u64,
    pub stride: u32,
    pub chunks: Vec<BlobSpan>,
}
impl TypedStream {
    pub(crate) fn validate(&self, blocks: &BTreeMap<&str, u64>) -> AssetResult<()> {
        require(
            self.count > 0 && self.stride as u64 == self.format.size(),
            "packed stream stride or count",
        )?;
        if self.chunks.is_empty() || self.chunks.len() > MAX_ITEMS {
            return Err(AssetError::Budget);
        }
        let expected = self
            .count
            .checked_mul(self.format.size())
            .ok_or(AssetError::Invalid("stream size overflow"))?;
        let mut sum = 0u64;
        for chunk in &self.chunks {
            chunk.validate(blocks, 4)?;
            require(chunk.len % self.format.size() == 0, "split stream element")?;
            sum = sum
                .checked_add(chunk.len)
                .ok_or(AssetError::Invalid("stream size overflow"))?;
        }
        require(sum == expected, "stream byte count")
    }
}
