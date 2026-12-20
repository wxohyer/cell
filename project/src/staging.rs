
#[cfg(target_arch = "wasm32")]
use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageFuture, StorageMetadata,
    StorageMutation, StorageScheme, VirtualPath,
};
use cell_storage::StorageError;
use db::BlobId;


cell_id::define_id!(pub struct ProjectCommitId("projectcommit"));

/// Exact images published by this session, used to acknowledge only our own writes.
#[derive(Clone, Debug, Default)]
pub struct ProjectPublicationReceipt {
    pub paths: std::collections::BTreeMap<String, Option<BlobId>>,
    /// Exact Head storage image written by publication or observed while opening.
    /// `paths[HEAD]` remains the canonical semantic Head digest used by reads.
    pub head_storage_image: Option<BlobId>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ExternalPublicationInputs {
    pub content: std::collections::BTreeMap<String, Option<Vec<u8>>>,
}

#[allow(clippy::too_many_arguments)]
#[cfg(target_arch = "wasm32")]
pub(crate) struct BorrowedStorage<'a, S: ?Sized>(pub(crate) &'a S);

#[cfg(target_arch = "wasm32")]
impl<S: AsyncStorage + ?Sized> AsyncStorage for BorrowedStorage<'_, S> {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        self.0.capabilities_async(scheme)
    }

    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.0.read_async(path, context)
    }

    fn read_if_length_matches_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        expected_length: u64,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Option<Vec<u8>>> {
        self.0
            .read_if_length_matches_async(path, expected_length, context)
    }

    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.0.read_range_async(path, range, context)
    }

    fn read_range_candidate_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, cell_storage::StorageRangeCandidate> {
        self.0.read_range_candidate_async(path, range, context)
    }

    fn reject_range_mirror(&self, path: &VirtualPath) {
        self.0.reject_range_mirror(path);
    }

    fn read_range_authoritative_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.0.read_range_authoritative_async(path, range, context)
    }

    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.write_atomic_async(path, bytes, context)
    }

    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.apply_batch_atomic_async(mutations, context)
    }

    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        self.0.metadata_async(path)
    }

    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.0.list_async(directory)
    }

    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.copy_async(source, destination, context)
    }

    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.0.move_path_async(source, destination, context)
    }

    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.0.remove_async(path)
    }

    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        self.0.flush_async(scheme)
    }

    fn flush_parent_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.0.flush_parent_async(path)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectCommitError {
    #[error(transparent)]
    ReadAdmission(#[from] crate::ProjectReadAdmissionError),
    #[error("content precondition changed at {path}")]
    PreconditionConflict { path: String },
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("invalid project commit plan: {0}")]
    InvalidPlan(String),
    #[error("project commit {id} publication is incomplete: {message}")]
    PublishIncomplete {
        id: ProjectCommitId,
        message: String,
    },
    #[error("project recovery is required at {path}: {message}")]
    RecoveryRequired { path: String, message: String },
}
