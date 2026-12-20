//! Explicit, bounded import writes. Prepared commands remain free of persistent writes.
use super::*;
use cell_permission::PrincipalId;
use db::{BlobId, ProjectId};
use std::collections::BTreeMap;

const MAX_CHUNK_BYTES: u64 = crate::publication::MAX_IMPORTED_OBJECT_BYTES;
const MAX_CHUNKS: u32 = 4096;
const MAX_ACTIVE_RUNS: usize = 8;
cell_id::define_id!(pub struct ImportRunId("importrun"));

/// Per-run limits, charged for every submitted chunk, including deduplication hits.
/// Session mutation serializes staging, so at most one chunk is in flight per session.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImportBudget {
    pub chunk_bytes: u64,
    pub total_bytes: u64,
    pub chunks: u32,
}
impl Default for ImportBudget {
    fn default() -> Self {
        Self {
            chunk_bytes: MAX_CHUNK_BYTES,
            total_bytes: 512 * 1024 * 1024,
            chunks: MAX_CHUNKS,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImportStats {
    pub submitted_bytes: u64,
    pub submitted_chunks: u32,
    pub unique_bytes: u64,
    pub unique_chunks: u32,
    pub largest_chunk: u64,
}
/// Host-owned handle. It cannot be constructed from client IDs or serialized for remote upload.
#[derive(Clone, Debug)]
pub struct ImportRun {
    binding: Arc<()>,
    id: ImportRunId,
}
impl ImportRun {
    pub fn id(&self) -> ImportRunId {
        self.id
    }
}
/// A reference to a verified chunk in a particular run. It contains no payload bytes.
#[derive(Clone, Debug)]
pub struct StagedBlob {
    run: ImportRunId,
    blob: BlobId,
    len: u64,
}
impl StagedBlob {
    pub fn blob_id(&self) -> BlobId {
        self.blob
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
/// An immutable, non-cloneable seal. Later graph preparation consumes this value.
#[derive(Debug)]
pub struct SealedImport {
    run: ImportRun,
    stats: ImportStats,
    blobs: Vec<StagedBlob>,
}
impl SealedImport {
    pub fn run_id(&self) -> ImportRunId {
        self.run.id
    }
    pub fn stats(&self) -> ImportStats {
        self.stats
    }
    pub fn blobs(&self) -> &[StagedBlob] {
        &self.blobs
    }
    pub fn contains(&self, blob: &StagedBlob) -> bool {
        blob.run == self.run.id
            && self
                .blobs
                .iter()
                .any(|b| b.blob == blob.blob && b.len == blob.len)
    }
}
/// 纯图planner只需完整成员关系，不取得run、writer或接受授权。
pub(crate) trait ImportBlobSet {
    fn contains(&self, blob: &StagedBlob) -> bool;
}
impl ImportBlobSet for SealedImport {
    fn contains(&self, blob: &StagedBlob) -> bool {
        SealedImport::contains(self, blob)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Staging,
    Sealed,
    Cancelled,
    Consumed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct RunState {
    schema_version: u32,
    id: ImportRunId,
    project: ProjectId,
    principal: PrincipalId,
    head: Option<crate::publication::ProjectHead>,
    budget: ImportBudget,
    stats: ImportStats,
    phase: Phase,
    blobs: BTreeMap<BlobId, u64>,
}
