//! Private publication CAS representation. Resource CAS and logical hashes stay raw.
use crate::{BlobId, ResourceError};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::io::{Read, Write};
const MAGIC: &[u8; 8] = b"CELLOBZ1";
pub const MAX_OBJECT_BYTES: u64 = 512 * 1024 * 1024;
fn error(message: &str) -> ResourceError {
    ResourceError::InconsistentCatalog(message.into())
}
pub fn encode(bytes: &[u8]) -> Result<Vec<u8>, ResourceError> {
    if bytes.len() as u64 > MAX_OBJECT_BYTES {
        return Err(error("publication object budget exceeded"));
    }
    if bytes.len() < 4096 {
        return Ok(bytes.to_vec());
    }
    let mut compressor = ZlibEncoder::new(Vec::new(), Compression::default());
    compressor
        .write_all(bytes)
        .map_err(|_| error("publication compression failed"))?;
    let compressed = compressor
        .finish()
        .map_err(|_| error("publication compression failed"))?;
    if compressed.len() + 16 >= bytes.len() {
        return Ok(bytes.to_vec());
    }
    let mut result = Vec::with_capacity(compressed.len() + 16);
    result.extend_from_slice(MAGIC);
    result.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    result.extend_from_slice(&compressed);
    Ok(result)
}
pub fn decode(bytes: Vec<u8>, hash: BlobId, limit: u64) -> Result<Vec<u8>, ResourceError> {
    let limit = limit.min(MAX_OBJECT_BYTES);
    // A legacy raw object may itself start with the codec marker.
    if bytes.len() as u64 <= limit && BlobId::for_bytes(&bytes) == hash {
        return Ok(bytes);
    }
    if bytes.len() < 16 || &bytes[..8] != MAGIC {
        return Err(error("immutable object hash mismatch"));
    }
    let len = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    if len > limit {
        return Err(error("publication decoded object budget exceeded"));
    }
    let mut decoder = ZlibDecoder::new(&bytes[16..]);
    let mut decoded = Vec::new();
    decoder
        .by_ref()
        .take(len + 1)
        .read_to_end(&mut decoded)
        .map_err(|_| error("invalid compressed publication object"))?;
    if decoded.len() as u64 != len
        || decoder.total_in() != (bytes.len() - 16) as u64
        || BlobId::for_bytes(&decoded) != hash
    {
        return Err(error(
            "compressed publication object length or digest mismatch",
        ));
    }
    Ok(decoded)
}
