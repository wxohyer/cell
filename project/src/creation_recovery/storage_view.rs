//! 仅供完整候选验证的只读HEAD视图。它绝不表示实际HEAD已发布。
use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageCapabilities, StorageError, StorageFuture,
    StorageMetadata, StorageMutation, StorageScheme, VirtualPath,
};

pub(super) struct CandidateHead<'a, S> {
    pub storage: &'a S,
    pub head_path: VirtualPath,
    pub bytes: &'a [u8],
}
impl<S: AsyncStorage> AsyncStorage for CandidateHead<'_, S> {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        Box::pin(async move {
            let mut c = self.storage.capabilities_async(scheme).await?;
            c.read_only = true;
            c.atomic_replace = false;
            c.atomic_batch = false;
            Ok(c)
        })
    }
    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if path == &self.head_path {
                context.check(self.bytes.len() as u64)?;
                Ok(self.bytes.to_vec())
            } else {
                self.storage.read_async(path, context).await
            }
        })
    }
    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            if path != &self.head_path {
                return self.storage.read_range_async(path, range, context).await;
            }
            context.check(range.length)?;
            let end = range
                .offset
                .checked_add(range.length)
                .filter(|end| *end <= self.bytes.len() as u64)
                .ok_or_else(|| StorageError::InvalidRange {
                    path: path.clone(),
                    offset: range.offset,
                    length: range.length,
                    size: self.bytes.len() as u64,
                })?;
            Ok(self.bytes[range.offset as usize..end as usize].to_vec())
        })
    }
    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move {
            if path == &self.head_path {
                Ok(StorageMetadata {
                    path: path.clone(),
                    len: self.bytes.len() as u64,
                    is_directory: false,
                    read_only: true,
                })
            } else {
                self.storage.metadata_async(path).await
            }
        })
    }
    fn list_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.storage.list_async(path)
    }
    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        _bytes: &'a [u8],
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { Err(StorageError::ReadOnly(path.clone())) })
    }
    fn apply_batch_atomic_async<'a>(
        &'a self,
        _values: &'a [StorageMutation],
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async { Err(StorageError::Unsupported("creation validation view write")) })
    }
    fn copy_async<'a>(
        &'a self,
        _source: &'a VirtualPath,
        target: &'a VirtualPath,
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { Err(StorageError::ReadOnly(target.clone())) })
    }
    fn move_path_async<'a>(
        &'a self,
        _source: &'a VirtualPath,
        target: &'a VirtualPath,
        _context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move { Err(StorageError::ReadOnly(target.clone())) })
    }
    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        Box::pin(async move { Err(StorageError::ReadOnly(path.clone())) })
    }
    fn flush_async(&self, _scheme: StorageScheme) -> StorageFuture<'_, ()> {
        Box::pin(async { Err(StorageError::Unsupported("creation validation view flush")) })
    }
}
