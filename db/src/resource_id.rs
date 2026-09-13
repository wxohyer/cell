use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

cell_id::define_id!(pub struct ProjectId("project"));
cell_id::define_id!(pub struct AssetId("asset"));
cell_id::define_id!(pub struct AssetRevisionId("revision"));
cell_id::define_id!(pub struct ProjectCheckpointId("checkpoint"));
cell_id::define_id!(pub struct ChangeSetId("changeset"));
cell_id::define_id!(pub struct DocumentId("document"));
cell_id::define_id!(pub struct CanvasId("canvas"));
cell_id::define_id!(pub struct DocumentNodeId("docnode"));

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobId([u8; 32]);

impl BlobId {
    pub fn for_bytes(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn hex(&self) -> String {
        hex::encode(self.0)
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "blob:{}", self.hex())
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("BlobId")
            .field(&self.to_string())
            .finish()
    }
}

impl FromStr for BlobId {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let raw = value
            .strip_prefix("blob:")
            .ok_or_else(|| "BlobId requires the `blob:` prefix".to_owned())?;
        let decoded = hex::decode(raw).map_err(|error| error.to_string())?;
        let bytes: [u8; 32] = decoded
            .try_into()
            .map_err(|_| "BlobId must contain exactly 32 bytes".to_owned())?;
        Ok(Self(bytes))
    }
}

impl Serialize for BlobId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for BlobId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_block_sha256_is_identical_on_accelerated_and_portable_targets() {
        assert_eq!(
            BlobId::for_bytes(&vec![b'a'; 1_000_000]).hex(),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn blob_ids_are_content_addressed_and_serde_stable() {
        let first = BlobId::for_bytes(b"Cell");
        let same = BlobId::for_bytes(b"Cell");
        let other = BlobId::for_bytes(b"cell");

        assert_eq!(first, same);
        assert_ne!(first, other);
        let json = serde_json::to_string(&first).unwrap();
        assert_eq!(serde_json::from_str::<BlobId>(&json).unwrap(), first);
        assert_eq!(first.to_string().parse::<BlobId>().unwrap(), first);
    }
}
