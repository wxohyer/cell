use db::BlobId;

use crate::{ReaderLimits, ReleaseError, Result};

pub const MAGIC: [u8; 8] = *b"CELLAPP\0";
pub const CONTAINER_VERSION: u32 = 1;
pub const HEADER_LENGTH: usize = 80;

/// All ranges are relative to the package, never to its executable/file shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub package_length: u64,
    pub manifest_length: u64,
    pub manifest_sha256: BlobId,
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LENGTH] {
        let mut bytes = [0; HEADER_LENGTH];
        bytes[..8].copy_from_slice(&MAGIC);
        bytes[8..12].copy_from_slice(&CONTAINER_VERSION.to_le_bytes());
        bytes[12..16].copy_from_slice(&(HEADER_LENGTH as u32).to_le_bytes());
        bytes[16..24].copy_from_slice(&self.package_length.to_le_bytes());
        bytes[24..32].copy_from_slice(&(HEADER_LENGTH as u64).to_le_bytes());
        bytes[32..40].copy_from_slice(&self.manifest_length.to_le_bytes());
        bytes[40..72].copy_from_slice(self.manifest_sha256.as_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8], limits: &ReaderLimits) -> Result<Self> {
        limits.validate()?;
        if bytes.len() != HEADER_LENGTH {
            return Err(ReleaseError::InvalidStructure(
                "truncated or oversized header".into(),
            ));
        }
        if bytes[..8] != MAGIC
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) != CONTAINER_VERSION
        {
            return Err(ReleaseError::UnsupportedFormat(
                "magic or container version".into(),
            ));
        }
        if u32::from_le_bytes(bytes[12..16].try_into().unwrap()) != HEADER_LENGTH as u32
            || u64::from_le_bytes(bytes[24..32].try_into().unwrap()) != HEADER_LENGTH as u64
            || bytes[72..].iter().any(|byte| *byte != 0)
        {
            return Err(ReleaseError::InvalidStructure(
                "header layout or reserved bytes".into(),
            ));
        }
        let package_length = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
        let manifest_length = u64::from_le_bytes(bytes[32..40].try_into().unwrap());
        if package_length > limits.max_package_bytes || manifest_length > limits.max_manifest_bytes
        {
            return Err(ReleaseError::BudgetExceeded(
                "package or manifest length".into(),
            ));
        }
        if manifest_length == 0
            || (HEADER_LENGTH as u64)
                .checked_add(manifest_length)
                .is_none_or(|end| end > package_length)
        {
            return Err(ReleaseError::InvalidStructure("manifest range".into()));
        }
        let digest = bytes[40..72]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(Self {
            package_length,
            manifest_length,
            manifest_sha256: format!("blob:{digest}")
                .parse()
                .map_err(ReleaseError::InvalidStructure)?,
        })
    }
}
