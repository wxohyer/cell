//! Domain-neutral ordered raw-source metadata. No release container, Project,
//! paths, editor helpers or execution authorization are stored here.
use cell_storage::{OperationContext, StorageError};
use db::BlobId;
use serde::{Deserialize, Serialize};
use std::{fmt, ops::Range};

pub const RAW_RUNTIME_SOURCE_SCHEMA_ID: &str = "cell.raw_runtime_source";
pub const RAW_RUNTIME_SOURCE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug)]
pub struct RawSourceLimits {
    pub max_source_bytes: u64,
    pub max_part_bytes: u64,
    pub max_parts: usize,
    pub max_descriptor_bytes: u64,
}
impl Default for RawSourceLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 128 * 1024 * 1024,
            max_part_bytes: 16 * 1024 * 1024,
            max_parts: 128,
            max_descriptor_bytes: 64 * 1024,
        }
    }
}
impl RawSourceLimits {
    pub fn validate(self) -> Result<(), RawSourceError> {
        let supported = Self::default();
        if self.max_source_bytes > supported.max_source_bytes
            || self.max_part_bytes > supported.max_part_bytes
            || self.max_parts > supported.max_parts
            || self.max_descriptor_bytes > supported.max_descriptor_bytes
        {
            return Err(RawSourceError::Budget(
                "host cannot enlarge raw-source v1 limits",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawSourceError {
    UnsupportedFormat,
    Invalid(&'static str),
    Budget(&'static str),
    Integrity(&'static str),
    Cancelled,
    Json(String),
}
impl fmt::Display for RawSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => f.write_str("unsupported raw runtime source schema"),
            Self::Invalid(why) => write!(f, "invalid raw runtime source: {why}"),
            Self::Budget(why) => write!(f, "raw runtime source budget exceeded: {why}"),
            Self::Integrity(why) => write!(f, "raw runtime source integrity failure: {why}"),
            Self::Cancelled => f.write_str("raw runtime source cancelled"),
            Self::Json(why) => write!(f, "raw runtime source JSON: {why}"),
        }
    }
}
impl std::error::Error for RawSourceError {}
fn context(context: &OperationContext, requested: u64) -> Result<(), RawSourceError> {
    context.check(requested).map_err(|error| match error {
        StorageError::Cancelled => RawSourceError::Cancelled,
        _ => RawSourceError::Budget("caller operation byte limit"),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawSourcePart {
    pub decoded_sha256: BlobId,
    pub len: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawRuntimeSource {
    pub schema_id: String,
    pub schema_version: u32,
    /// Explicit domain format (for example media.gaussian.splat or media.audio).
    /// The consuming domain must reject unknown formats before interpreting bytes.
    pub format: String,
    pub total_length: u64,
    pub source_sha256: BlobId,
    /// Business order, not a set. Physical container chunk identities are separate.
    pub parts: Vec<RawSourcePart>,
}
impl RawRuntimeSource {
    pub fn for_bytes(
        format: impl Into<String>,
        bytes: &[u8],
        part_bytes: u64,
        limits: RawSourceLimits,
    ) -> Result<Self, RawSourceError> {
        limits.validate()?;
        if part_bytes == 0
            || part_bytes > limits.max_part_bytes
            || bytes.len() as u64 > limits.max_source_bytes
        {
            return Err(RawSourceError::Budget("source/part length"));
        }
        let count = (bytes.len() as u64).div_ceil(part_bytes);
        if count > limits.max_parts as u64 {
            return Err(RawSourceError::Budget("part count"));
        }
        let source = Self {
            schema_id: RAW_RUNTIME_SOURCE_SCHEMA_ID.into(),
            schema_version: RAW_RUNTIME_SOURCE_SCHEMA_VERSION,
            format: format.into(),
            total_length: bytes.len() as u64,
            source_sha256: BlobId::for_bytes(bytes),
            parts: bytes
                .chunks(part_bytes as usize)
                .map(|part| RawSourcePart {
                    decoded_sha256: BlobId::for_bytes(part),
                    len: part.len() as u64,
                })
                .collect(),
        };
        source.validate(limits)?;
        Ok(source)
    }
    pub fn validate(&self, limits: RawSourceLimits) -> Result<(), RawSourceError> {
        limits.validate()?;
        if self.schema_id != RAW_RUNTIME_SOURCE_SCHEMA_ID
            || self.schema_version != RAW_RUNTIME_SOURCE_SCHEMA_VERSION
        {
            return Err(RawSourceError::UnsupportedFormat);
        }
        if self.format.is_empty()
            || self.format.len() > 128
            || !self.format.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/')
            })
        {
            return Err(RawSourceError::Invalid("explicit source format"));
        }
        if self.total_length > limits.max_source_bytes || self.parts.len() > limits.max_parts {
            return Err(RawSourceError::Budget("source length/part count"));
        }
        let mut total = 0u64;
        for part in &self.parts {
            if part.len == 0 {
                return Err(RawSourceError::Invalid("empty raw part"));
            }
            if part.len > limits.max_part_bytes {
                return Err(RawSourceError::Budget("part length"));
            }
            total = total
                .checked_add(part.len)
                .ok_or(RawSourceError::Budget("source length overflow"))?;
        }
        if total != self.total_length {
            return Err(RawSourceError::Invalid(
                "part lengths do not cover exact source",
            ));
        }
        if self.total_length == 0 && self.source_sha256 != BlobId::for_bytes(b"") {
            return Err(RawSourceError::Integrity("empty source digest"));
        }
        Ok(())
    }
    pub fn encode(&self, limits: RawSourceLimits) -> Result<Vec<u8>, RawSourceError> {
        self.validate(limits)?;
        let bytes =
            serde_json::to_vec(self).map_err(|error| RawSourceError::Json(error.to_string()))?;
        if bytes.len() as u64 > limits.max_descriptor_bytes {
            return Err(RawSourceError::Budget("encoded descriptor"));
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8], limits: RawSourceLimits) -> Result<Self, RawSourceError> {
        limits.validate()?;
        cell_3d::bounded_json::validate(
            bytes,
            cell_3d::bounded_json::JsonLimits {
                max_bytes: limits.max_descriptor_bytes,
                max_depth: 8,
                max_values: 4096,
                max_text_bytes: 32 * 1024,
                max_string_bytes: 128,
                max_object_entries: 8,
                max_array_entries: limits.max_parts,
                named_arrays: &[("parts", limits.max_parts)],
            },
        )
        .map_err(|error| match error {
            cell_3d::asset::AssetError::Budget => {
                RawSourceError::Budget("descriptor JSON structure/text")
            }
            _ => RawSourceError::Json(error.to_string()),
        })?;
        let source: Self = serde_json::from_slice(bytes)
            .map_err(|error| RawSourceError::Json(error.to_string()))?;
        source.validate(limits)?;
        Ok(source)
    }
    pub fn ranges(&self, limits: RawSourceLimits) -> Result<Vec<Range<usize>>, RawSourceError> {
        self.validate(limits)?;
        let mut cursor = 0usize;
        self.parts
            .iter()
            .map(|part| {
                let end = cursor
                    .checked_add(part.len as usize)
                    .ok_or(RawSourceError::Budget("source range"))?;
                let range = cursor..end;
                cursor = end;
                Ok(range)
            })
            .collect()
    }
    /// Caller must charge retained input parts plus this assembly allocation and
    /// subsequent decoder output against its total CPU/source budget.
    pub fn assemble_parts(
        &self,
        parts: &[&[u8]],
        limits: RawSourceLimits,
        operation: &OperationContext,
    ) -> Result<Vec<u8>, RawSourceError> {
        self.validate(limits)?;
        context(operation, self.total_length)?;
        if parts.len() != self.parts.len() {
            return Err(RawSourceError::Invalid("physical raw part count"));
        }
        // Verify every supplied part before reserving the contiguous source.
        for (bytes, part) in parts.iter().zip(&self.parts) {
            context(operation, self.total_length)?;
            if bytes.len() as u64 != part.len || BlobId::for_bytes(bytes) != part.decoded_sha256 {
                return Err(RawSourceError::Integrity(
                    "raw part length/SHA-256 or order",
                ));
            }
        }
        let mut output = Vec::with_capacity(self.total_length as usize);
        for bytes in parts {
            context(operation, self.total_length)?;
            output.extend_from_slice(bytes);
        }
        if BlobId::for_bytes(&output) != self.source_sha256 {
            return Err(RawSourceError::Integrity("complete raw source SHA-256"));
        }
        context(operation, 0)?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_over_single_chunk_limit_uses_the_same_ordered_codec() {
        let mut bytes = vec![7u8; 24 * 1024 * 1024];
        bytes[17 * 1024 * 1024] = 19;
        let limits = RawSourceLimits::default();
        let source =
            RawRuntimeSource::for_bytes("media.binary", &bytes, 16 * 1024 * 1024, limits).unwrap();
        assert_eq!(source.parts.len(), 2);
        let wire = source.encode(limits).unwrap();
        let decoded = RawRuntimeSource::decode(&wire, limits).unwrap();
        let slices = source
            .ranges(limits)
            .unwrap()
            .iter()
            .map(|range| &bytes[range.clone()])
            .collect::<Vec<_>>();
        assert_eq!(
            decoded
                .assemble_parts(&slices, limits, &OperationContext::default())
                .unwrap(),
            bytes
        );
        let mut wrong = slices.clone();
        wrong.reverse();
        assert!(
            decoded
                .assemble_parts(&wrong, limits, &OperationContext::default())
                .is_err()
        );
    }
    #[test]
    fn raw_metadata_rejects_duplicate_keys_unknown_schema_and_budget_before_assembly() {
        let limits = RawSourceLimits::default();
        let source = RawRuntimeSource::for_bytes("media.audio", b"frozen", 4, limits).unwrap();
        let bytes = source.encode(limits).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        let duplicate = text.replacen('{', "{\"format\":\"media.audio\",", 1);
        assert!(RawRuntimeSource::decode(duplicate.as_bytes(), limits).is_err());
        let bad = text.replace("cell.raw_runtime_source", "cell.other");
        assert!(RawRuntimeSource::decode(bad.as_bytes(), limits).is_err());
        let mut declared_oversized = source.clone();
        declared_oversized.total_length = 129 * 1024 * 1024;
        assert!(matches!(
            declared_oversized.validate(limits),
            Err(RawSourceError::Budget(_))
        ));
        let raised = RawSourceLimits {
            max_source_bytes: 129 * 1024 * 1024,
            ..limits
        };
        assert!(matches!(raised.validate(), Err(RawSourceError::Budget(_))));
        let tiny = RawSourceLimits {
            max_source_bytes: 5,
            ..limits
        };
        assert!(matches!(
            source.validate(tiny),
            Err(RawSourceError::Budget(_))
        ));
        let mut oversized = source.clone();
        oversized.parts[0].len = 17 * 1024 * 1024;
        assert!(matches!(
            oversized.validate(limits),
            Err(RawSourceError::Budget(_))
        ));
        let mut forged = source.clone();
        forged.source_sha256 = BlobId::for_bytes(b"other");
        assert!(matches!(
            forged.assemble_parts(&[b"froz", b"en"], limits, &OperationContext::default()),
            Err(RawSourceError::Integrity(_))
        ));
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert!(matches!(
            source.assemble_parts(&[b"froz", b"en"], limits, &context),
            Err(RawSourceError::Cancelled)
        ));
    }
}
