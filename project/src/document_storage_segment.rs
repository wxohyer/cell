//! Frozen framed pages belonging to a single writer's unpublished transaction.
use super::{DOCUMENT_PAGE_MAX_BYTES, Result, damaged, segment_path};
use crate::publication::ProjectPublisher;
use crate::{ProjectCommandError, ProjectCommandId, ProjectErrorCode};
use cell_storage::{AsyncStorage, OperationContext};
use db::{BlobId, DocumentStorageRecordRef, ProjectId};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::DeflateEncoder};
use std::io::Write;

const SEGMENT_MAX: usize = 8 << 20;
const FRAME_RAW: u8 = 0;
const FRAME_DEFLATE: u8 = 1;
const DEFLATE_HEADER_BYTES: usize = 5;
const MIN_COMPRESS_INPUT: usize = 96;
const MIN_COMPRESS_SAVINGS: usize = 24;
pub(crate) const MAX_FRAME_OVERHEAD: u32 = 1;

/// Deterministic bounded frame encoding: compressible pages shrink via raw Deflate
/// while already-compressed media or tiny pages fall back to 1-byte raw framing.
pub(crate) fn encode_frame(logical: &[u8]) -> Result<Vec<u8>> {
    if logical.is_empty() || logical.len() > DOCUMENT_PAGE_MAX_BYTES as usize {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidRequest,
            "invalid page length",
        ));
    }
    if logical.len() >= MIN_COMPRESS_INPUT {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        if encoder.write_all(logical).is_ok()
            && let Ok(compressed) = encoder.finish()
            && DEFLATE_HEADER_BYTES + compressed.len() + MIN_COMPRESS_SAVINGS <= logical.len()
        {
            let mut framed = Vec::with_capacity(DEFLATE_HEADER_BYTES + compressed.len());
            framed.push(FRAME_DEFLATE);
            framed.extend_from_slice(&(logical.len() as u32).to_le_bytes());
            framed.extend_from_slice(&compressed);
            return Ok(framed);
        }
    }
    let mut framed = Vec::with_capacity(1 + logical.len());
    framed.push(FRAME_RAW);
    framed.extend_from_slice(logical);
    Ok(framed)
}

/// Strictly bounded frame decoding. Evaluates length bounds before allocation and
/// rejects truncated, overlong or trailing-byte streams fail-closed.
pub(crate) fn decode_frame(stored: &[u8], max_logical: u32) -> Result<Vec<u8>> {
    let Some((&tag, rest)) = stored.split_first() else {
        return Err(damaged("empty document segment frame"));
    };
    match tag {
        FRAME_RAW => {
            if rest.is_empty() || rest.len() > max_logical as usize {
                return Err(damaged("raw document segment frame exceeds bound"));
            }
            Ok(rest.to_vec())
        }
        FRAME_DEFLATE => {
            let Some((len_bytes, compressed)) = rest.split_first_chunk::<4>() else {
                return Err(damaged("truncated compressed document segment frame"));
            };
            let expected_len = u32::from_le_bytes(*len_bytes);
            if expected_len == 0
                || expected_len > max_logical
                || compressed.is_empty()
                || stored.len() > expected_len as usize
            {
                return Err(damaged("compressed document segment frame logical bound"));
            }
            let cap = expected_len as usize;
            let mut output = Vec::with_capacity(cap);
            let mut decompressor = Decompress::new(false);
            let status = decompressor
                .decompress_vec(compressed, &mut output, FlushDecompress::Finish)
                .map_err(|_| damaged("corrupted compressed document segment frame"))?;
            if status != Status::StreamEnd
                || decompressor.total_in() != compressed.len() as u64
                || output.len() != cap
            {
                return Err(damaged(
                    "compressed document segment frame incomplete or has trailing bytes",
                ));
            }
            Ok(output)
        }
        _ => Err(damaged("unknown document segment frame tag")),
    }
}

pub(crate) struct DocumentSegment {
    id: BlobId,
    bytes: Vec<u8>,
}

impl DocumentSegment {
    /// A stable transaction/ordinal namespace allows parents to reference children in
    /// the same segment before it is sealed. Every individual range is content verified.
    pub(crate) fn new(project: ProjectId, command: ProjectCommandId, ordinal: u32) -> Self {
        let mut key = Vec::from(b"cell.document-project.segment.v3\0".as_slice());
        key.extend(project.to_bytes());
        key.extend(command.to_bytes());
        key.extend(ordinal.to_le_bytes());
        Self {
            id: BlobId::for_bytes(&key),
            bytes: Vec::new(),
        }
    }

    pub(crate) fn append_page(&mut self, bytes: &[u8]) -> Result<DocumentStorageRecordRef> {
        let framed = encode_frame(bytes)?;
        if framed.len() > SEGMENT_MAX - self.bytes.len() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "document segment full",
            ));
        }
        let location = DocumentStorageRecordRef {
            segment: self.id,
            offset: self.bytes.len() as u64,
            length: framed.len() as u32,
            digest: BlobId::for_bytes(bytes),
        };
        self.bytes.extend_from_slice(&framed);
        Ok(location)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn inventory_entry(&self) -> (BlobId, u64) {
        (self.id, self.bytes.len() as u64)
    }

    pub(crate) fn available(&self) -> usize {
        SEGMENT_MAX
            .saturating_sub(self.bytes.len())
            .saturating_sub(MAX_FRAME_OVERHEAD as usize)
    }

    /// Caller holds the project writer's lease. Successful staging alone does not
    /// publish a transaction. Retry a failed attempt with the same frozen bytes.
    pub(crate) async fn stage<S: AsyncStorage>(
        &self,
        publisher: &ProjectPublisher<S>,
        context: &OperationContext,
    ) -> std::result::Result<(), crate::ProjectCommitError> {
        if self.bytes.is_empty() {
            return Err(crate::ProjectCommitError::InvalidPlan(
                "empty document segment".into(),
            ));
        }
        context.check(self.bytes.len() as u64)?;
        let path = segment_path(self.id)?;
        publisher
            .store_immutable_at(path.clone(), &self.bytes, context)
            .await?;
        // A retry can find the exact bytes of a previous write whose rename
        // succeeded but whose parent sync failed.
        publisher.storage().flush_parent_async(&path).await?;
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::document_storage::{DocumentStorageReadBudget, DocumentStorageReader};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::MemoryStorage;

    #[test]
    fn staging_is_idempotent_and_a_collision_preserves_the_first_segment() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(0x513);
            let project = ids.generate();
            let command = ids.generate();
            let publisher = ProjectPublisher::new(MemoryStorage::default());
            let context = OperationContext::default();
            let mut first = DocumentSegment::new(project, command, 0);
            first.append_page(b"first").unwrap();
            let repetitive = b"repetitive structured JSON payload ".repeat(64);
            let second_page = first.append_page(&repetitive).unwrap();
            assert!((second_page.length as usize) < repetitive.len() / 2);
            first.stage(&publisher, &context).await.unwrap();
            first.stage(&publisher, &context).await.unwrap();
            let mut collision = DocumentSegment::new(project, command, 0);
            collision.append_page(b"otherselected").unwrap();
            assert!(collision.stage(&publisher, &context).await.is_err());
            let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
            let bytes = reader
                .read_record(
                    second_page,
                    DOCUMENT_PAGE_MAX_BYTES,
                    &mut DocumentStorageReadBudget::new(second_page.length as u64, 1),
                )
                .await
                .unwrap();
            assert_eq!(bytes, repetitive);
        });
    }
}
