//! Shared trusted staging glue. Domains retain their own candidate-graph rules.
use cell_3d::asset::DataBlock;
use cell_3d_tools::{BlobSink, ImportError, ImportFuture};
use cell_project::{ImportCandidateBlob, ImportRun, ProjectSessionCommandPort, StagedBlob};
use cell_storage::OperationContext;
use db::BlobId;
use std::collections::BTreeMap;

pub(crate) fn sink_error(error: impl std::fmt::Display) -> ImportError {
    ImportError::Sink(error.to_string())
}
fn invalid(message: &str) -> ImportError {
    ImportError::Invalid(message.into())
}

pub(crate) struct ProjectBlobSink<'a, P: ?Sized> {
    pub(crate) port: &'a P,
    pub(crate) run: &'a ImportRun,
    pub(crate) context: &'a OperationContext,
    pub(crate) blobs: BTreeMap<BlobId, StagedBlob>,
    pub(crate) bytes: u64,
    pub(crate) chunks: u64,
}
impl<P: ProjectSessionCommandPort + ?Sized> BlobSink for ProjectBlobSink<'_, P> {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let blob = self
                .port
                .stage_import_blob(self.run, bytes, self.context.clone())
                .await
                .map_err(sink_error)?;
            self.bytes = self
                .bytes
                .checked_add(blob.len())
                .ok_or(ImportError::Budget("staged bytes"))?;
            self.chunks += 1;
            let id = blob.blob_id();
            self.blobs.insert(id, blob);
            Ok(id)
        })
    }
}
pub(crate) fn staged_blocks(
    blocks: &[DataBlock],
    staged: &BTreeMap<BlobId, StagedBlob>,
) -> Result<Vec<ImportCandidateBlob>, ImportError> {
    blocks
        .iter()
        .map(|block| {
            let blob = staged
                .get(&block.blob)
                .filter(|blob| blob.len() == block.len)
                .ok_or_else(|| invalid("converter references an unstaged block"))?;
            Ok(ImportCandidateBlob {
                role: block.role.clone(),
                blob: blob.clone(),
            })
        })
        .collect()
}

impl<'a, P: ?Sized> ProjectBlobSink<'a, P> {
    pub(crate) fn new(port: &'a P, run: &'a ImportRun, context: &'a OperationContext) -> Self {
        Self {
            port,
            run,
            context,
            blobs: BTreeMap::new(),
            bytes: 0,
            chunks: 0,
        }
    }
}
