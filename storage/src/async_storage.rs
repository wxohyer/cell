use std::future::Future;
use std::pin::Pin;

use crate::{
    ByteRange, OperationContext, Storage, StorageCapabilities, StorageError, StorageMetadata,
    StorageMutation, StorageScheme, VirtualPath,
};

pub type StorageFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, StorageError>> + 'a>>;

/// Range bytes for a consumer that verifies lengths and authenticated digests.
pub enum StorageRangeCandidate {
    Authoritative(Vec<u8>),
    Mirror(Vec<u8>),
}

/// Object-safe asynchronous storage contract used by cross-platform consumers such as `db`.
pub trait AsyncStorage {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities>;
    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>>;
    /// `Storage::read_if_length_matches` 的异步形式。
    /// 默认路径仍先 metadata 再 read；调用方须复核返回正文的实际长度与身份。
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
    /// Select a candidate copy of an immutable range. A Mirror is never a
    /// substitute for the caller's digest check. Ordinary backends need no
    /// separate copy and use the default implementation.
    fn read_range_candidate_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, StorageRangeCandidate> {
        Box::pin(async move {
            self.read_range_async(path, range, context)
                .await
                .map(StorageRangeCandidate::Authoritative)
        })
    }
    /// Quarantine a mirror that failed caller-side validation. This must not
    /// remove authoritative data or block on an optional cache write.
    fn reject_range_mirror(&self, _path: &VirtualPath) {}
    /// Re-read a range directly from the authority, without consulting a
    /// cache. Any implementation returning Mirror above must override this.
    fn read_range_authoritative_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.read_range_async(path, range, context)
    }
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
        // 直接保留同步后端的组合读取能力，避免退回两次异步调用。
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
