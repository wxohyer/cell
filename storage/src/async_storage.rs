use std::future::Future;
use std::pin::Pin;

use crate::{
    ByteRange, OperationContext, Storage, StorageCapabilities, StorageError, StorageMetadata,
    StorageMutation, StorageScheme, VirtualPath,
};

pub type StorageFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StorageError>> + 'a>>;

/// Object-safe asynchronous storage contract used by cross-platform consumers such as `db`.
pub trait AsyncStorage {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities>;
    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>>;
    /// Async form of `Storage::read_if_length_matches`. The compatibility
    /// implementation keeps metadata and read as separate backend operations;
    /// returned bytes still require the caller's length/identity validation.
    fn read_if_length_matches_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        expected_length: u64,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let metadata = self.metadata_async(path).await?;
            if metadata.is_directory || metadata.len != expected_length {
                return Ok(None);
            }
            self.read_async(path, context).await.map(Some)
        })
    }
    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>>;
    /// Async form of `Storage::write_atomic`, with the same exact-byte success
    /// and uncertain-error contract. Await the backend's full completion
    /// boundary, not merely an intermediate request acknowledgement. Dropping
    /// or cancelling the future does not prove the write had no effect;
    /// transactional completion does not by itself promise Native-equivalent
    /// power-loss durability.
    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()>;
    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()>;
    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata>;
    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>>;
    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()>;
    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()>;
    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()>;
    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()>;
    /// Async form of `Storage::flush_parent`; unknown backends fail closed.
    fn flush_parent_async<'a>(&'a self, _path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async {
            Err(StorageError::Unsupported(
                "path parent durability confirmation",
            ))
        })
    }
}

impl<T: Storage> AsyncStorage for T {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        Box::pin(async move { self.capabilities(scheme) })
    }

    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move { self.read(path, context) })
    }

    fn read_if_length_matches_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        expected_length: u64,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move { self.read_if_length_matches(path, expected_length, context) })
    }

    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move { self.read_range(path, range, context) })
    }

    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.write_atomic(path, bytes, context) })
    }

    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.apply_batch_atomic(mutations, context) })
    }

    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move { self.metadata(path) })
    }

    fn list_async<'a>(
        &'a self,
        directory: &'a VirtualPath,
    ) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async move { self.list(directory) })
    }

    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.copy(source, destination, context) })
    }

    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.move_path(source, destination, context) })
    }

    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.remove(path) })
    }

    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        Box::pin(async move { self.flush(scheme) })
    }

    fn flush_parent_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move { self.flush_parent(path) })
    }
}
