//! Project error mapping around the shared private-publication byte codec.
use crate::ProjectCommitError;
use db::BlobId;
pub(crate) const MAX_OBJECT_BYTES: u64 = db::publication_object_codec::MAX_OBJECT_BYTES;
pub(crate) fn encode(bytes: &[u8]) -> Result<Vec<u8>, ProjectCommitError> {
    db::publication_object_codec::encode(bytes).map_err(codec_error)
}
pub(crate) fn decode(
    bytes: Vec<u8>,
    hash: BlobId,
    limit: u64,
) -> Result<Vec<u8>, ProjectCommitError> {
    db::publication_object_codec::decode(bytes, hash, limit).map_err(codec_error)
}

fn codec_error(error: db::ResourceError) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: ".cell/publication/objects".into(),
        message: error.to_string(),
    }
}
