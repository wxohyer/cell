use std::io::Write;

use cell_storage::OperationContext;
use db::BlobId;

use crate::{
    ChunkCodec, ChunkRecord, ChunkRole, HEADER_LENGTH, Header, Manifest, ReaderLimits,
    ReleaseError, ReleaseReader, Result, SliceSource,
};

/// Physical chunk order may change without changing logical identity. References
/// in Manifest resolve these ids to content tuples, never to offsets.
pub struct ChunkInput {
    pub id: String,
    pub role: ChunkRole,
    pub codec: ChunkCodec,
    pub bytes: Vec<u8>,
}

struct EncodedChunk {
    record: ChunkRecord,
    bytes: Vec<u8>,
}

fn align8(offset: u64) -> Result<u64> {
    offset
        .checked_add(7)
        .map(|value| value & !7)
        .ok_or_else(|| ReleaseError::InvalidStructure("alignment overflow".into()))
}

/// Creates a bounded package and verifies every physical payload before return.
/// Domain producers must have already validated their opaque DTOs. This function
/// does not write files or alter any Project state; publication is the caller's
/// atomic staging/replace responsibility.
pub fn encode_package(
    mut manifest: Manifest,
    inputs: Vec<ChunkInput>,
    limits: &ReaderLimits,
    context: &OperationContext,
) -> Result<Vec<u8>> {
    limits.validate()?;
    context.check(0)?;
    if inputs.len() > limits.max_chunks {
        return Err(ReleaseError::BudgetExceeded("writer chunk count".into()));
    }
    let mut chunks = Vec::with_capacity(inputs.len());
    let mut total_stored = 0u64;
    for input in inputs {
        if input.bytes.len() as u64 > limits.max_decoded_chunk_bytes {
            return Err(ReleaseError::BudgetExceeded(format!(
                "writer chunk {} decoded length",
                input.id
            )));
        }
        context.check(input.bytes.len() as u64)?;
        let decoded_length = input.bytes.len() as u64;
        let decoded_sha256 = BlobId::for_bytes(&input.bytes);
        let bytes = match input.codec {
            ChunkCodec::None => input.bytes,
            ChunkCodec::Deflate => {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                // Bound cancellation latency while producing a large block.
                for part in input.bytes.chunks(8192) {
                    context.check(decoded_length)?;
                    encoder.write_all(part)?;
                }
                encoder.finish()?
            }
        };
        total_stored = total_stored
            .checked_add(bytes.len() as u64)
            .filter(|value| *value <= limits.max_package_bytes)
            .ok_or_else(|| ReleaseError::BudgetExceeded("writer total stored bytes".into()))?;
        let record = ChunkRecord {
            id: input.id,
            role: input.role,
            offset: 0,
            stored_length: bytes.len() as u64,
            decoded_length,
            codec: input.codec,
            stored_sha256: BlobId::for_bytes(&bytes),
            decoded_sha256,
        };
        chunks.push(EncodedChunk { record, bytes });
    }
    manifest.chunks = chunks.iter().map(|chunk| chunk.record.clone()).collect();
    manifest.content_id = manifest.compute_content_id()?;
    // Offset decimal widths affect manifest size. Iteration is monotone from
    // zero offsets; every threshold can only increase the next encoded length.
    let mut manifest_length = 0u64;
    let mut final_bytes = None;
    let mut package_length = 0u64;
    for _ in 0..32 {
        let mut cursor = align8(HEADER_LENGTH as u64 + manifest_length)?;
        for chunk in &mut manifest.chunks {
            chunk.offset = cursor;
            cursor =
                align8(cursor.checked_add(chunk.stored_length).ok_or_else(|| {
                    ReleaseError::BudgetExceeded("writer package overflow".into())
                })?)?;
        }
        package_length = cursor;
        if package_length > limits.max_package_bytes {
            return Err(ReleaseError::BudgetExceeded("writer package bytes".into()));
        }
        let bytes = serde_json_canonicalizer::to_vec(&manifest)?;
        if bytes.len() as u64 > limits.max_manifest_bytes {
            return Err(ReleaseError::BudgetExceeded("writer manifest bytes".into()));
        }
        let new_length = bytes.len() as u64;
        if new_length == manifest_length {
            final_bytes = Some(bytes);
            break;
        }
        manifest_length = new_length;
    }
    let manifest_bytes = final_bytes
        .ok_or_else(|| ReleaseError::InvalidStructure("manifest offset fixed point".into()))?;
    manifest.validate(
        limits,
        HEADER_LENGTH as u64 + manifest_length,
        package_length,
    )?;
    let header = Header {
        package_length,
        manifest_length,
        manifest_sha256: BlobId::for_bytes(&manifest_bytes),
    };
    context.check(package_length)?;
    let capacity = usize::try_from(package_length)
        .map_err(|_| ReleaseError::BudgetExceeded("writer allocation".into()))?;
    let mut output = Vec::with_capacity(capacity);
    output.extend_from_slice(&header.encode());
    output.extend_from_slice(&manifest_bytes);
    for (record, chunk) in manifest.chunks.iter().zip(chunks) {
        output.resize(record.offset as usize, 0);
        output.extend_from_slice(&chunk.bytes);
    }
    output.resize(capacity, 0);
    let reader = ReleaseReader::open(
        SliceSource(&output),
        0,
        package_length,
        limits.clone(),
        context,
    )?;
    reader.verify_all(context)?;
    Ok(output)
}
