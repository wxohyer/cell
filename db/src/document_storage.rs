//! Bootstrap and immutable range identities for a document-addressed project.
use crate::{BlobId, ProjectBootstrap, ProjectId, ProjectLayoutError};
use serde::{Deserialize, Serialize};

pub const DOCUMENT_STORAGE_FORMAT: &str = "cell-document-project";
pub const DOCUMENT_STORAGE_VERSION: u32 = 3;

/// Parsed before opening project data or taking a write lease.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentStorageBootstrap {
    pub project: ProjectId,
}

impl DocumentStorageBootstrap {
    pub const MAX_BYTES: usize = 512;

    pub fn encode(&self) -> Result<Vec<u8>, ProjectLayoutError> {
        Ok(serde_json::to_vec(&ProjectBootstrap {
            format: DOCUMENT_STORAGE_FORMAT.into(),
            version: DOCUMENT_STORAGE_VERSION,
            project: self.project,
        })?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProjectLayoutError> {
        if bytes.len() > Self::MAX_BYTES {
            return Err(ProjectLayoutError::InvalidManifest("bootstrap size".into()));
        }
        let header: ProjectBootstrap = serde_json::from_slice(bytes)?;
        if header.format != DOCUMENT_STORAGE_FORMAT || header.version != DOCUMENT_STORAGE_VERSION {
            return Err(ProjectLayoutError::UnsupportedFormat(format!(
                "{}/{}",
                header.format, header.version
            )));
        }
        let value = Self {
            project: header.project,
        };
        if value.encode()? != bytes {
            return Err(ProjectLayoutError::InvalidManifest(
                "noncanonical bootstrap".into(),
            ));
        }
        Ok(value)
    }
}

/// Offset in an immutable segment and digest of the exact referenced span.
/// The caller supplies a limit appropriate to its record role before issuing I/O.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentStorageRecordRef {
    pub segment: BlobId,
    pub offset: u64,
    pub length: u32,
    pub digest: BlobId,
}

impl DocumentStorageRecordRef {
    pub fn validate(&self, max_length: u32) -> Result<(), ProjectLayoutError> {
        if self.length == 0
            || self.length > max_length
            || self.offset.checked_add(u64::from(self.length)).is_none()
        {
            return Err(ProjectLayoutError::InvalidManifest(
                "invalid segment range".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_identifies_only_document_storage() {
        let golden = br#"{"format":"cell-document-project","version":3,"project":"project:00000000-0000-4000-8000-000000000001"}"#;
        let value = DocumentStorageBootstrap::decode(golden).unwrap();
        assert_eq!(value.encode().unwrap(), golden);
        for obsolete in [
            br#"{"format":"cell-document-project","version":1,"project":"project:00000000-0000-4000-8000-000000000001"}"#.as_slice(),
            br#"{"format":"cell-document-project","version":2,"project":"project:00000000-0000-4000-8000-000000000001"}"#.as_slice(),
        ] {
            assert!(matches!(
                DocumentStorageBootstrap::decode(obsolete),
                Err(ProjectLayoutError::UnsupportedFormat(_))
            ));
        }
        let packed = serde_json::to_vec(&ProjectBootstrap::new(value.project)).unwrap();
        assert!(matches!(
            DocumentStorageBootstrap::decode(&packed),
            Err(ProjectLayoutError::UnsupportedFormat(_))
        ));
        assert!(
            serde_json::from_slice::<ProjectBootstrap>(golden)
                .unwrap()
                .validate()
                .is_err()
        );
        assert!(DocumentStorageBootstrap::decode(&[golden.as_slice(), b" "].concat()).is_err());
        assert!(DocumentStorageBootstrap::decode(&[0; 513]).is_err());
    }

    #[test]
    fn range_checks_preserve_large_offsets_without_wrapping() {
        let digest = BlobId::for_bytes(b"page");
        let mut span = DocumentStorageRecordRef {
            segment: digest,
            digest,
            offset: 20 << 30,
            length: 4,
        };
        assert!(span.validate(4).is_ok());
        assert!(span.validate(3).is_err());
        span.offset = u64::MAX - 3;
        assert!(span.validate(4).is_err());
        span.length = 0;
        assert!(span.validate(4).is_err());
    }
}
