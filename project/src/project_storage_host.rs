//! 同一Session原Storage的共享句柄；只延长backend生命期，不重开backend或取得第二写者。
use std::sync::Arc;

use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageFuture, StorageMetadata,
    StorageMutation, StorageScheme, VirtualPath,
};

pub(crate) struct ProjectStorageHost<S>(Arc<S>);

impl<S> ProjectStorageHost<S> {
    pub(crate) fn new(storage: S) -> Self {
        Self(Arc::new(storage))
    }

    pub(crate) fn as_inner(&self) -> &S {
        self.0.as_ref()
    }

    /// 私有Host只创建强引用，从不创建或暴露Weak；消费独占Session前据此保留busy返回路径。
    pub(crate) fn is_uniquely_owned(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }

    /// 仅消费没有在途I/O持有者的原Session；错误把同一backend句柄还给调用者。
    pub(crate) fn try_into_inner(self) -> Result<S, Self> {
        Arc::try_unwrap(self.0).map_err(Self)
    }
}

impl<S> Clone for ProjectStorageHost<S> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<S> std::ops::Deref for ProjectStorageHost<S> {
    type Target = S;
    fn deref(&self) -> &Self::Target {
        self.as_inner()
    }
}

impl<S: AsyncStorage> AsyncStorage for ProjectStorageHost<S> {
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
