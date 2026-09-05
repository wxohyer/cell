use cell_storage::*;
use std::sync::atomic::{AtomicUsize, Ordering};
// Synchronous per-file backend, with a failure at every persistence boundary.
#[derive(Default)]
pub(crate) struct CrashStorage {
    pub(crate) inner: MemoryStorage,
    pub(crate) writes: AtomicUsize,
    pub(crate) fail_at: AtomicUsize,
}
impl CrashStorage {
    fn boundary(&self) -> Result<(), StorageError> {
        let index = self.writes.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_at.load(Ordering::SeqCst) == index {
            Err(StorageError::InjectedFailure(
                "publication persistence boundary",
            ))
        } else {
            Ok(())
        }
    }
}
impl Storage for CrashStorage {
    fn capabilities(&self, s: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        let mut caps = self.inner.capabilities(s)?;
        caps.atomic_batch = false;
        Ok(caps)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        self.inner.read(p, c)
    }
    fn read_range(
        &self,
        p: &VirtualPath,
        r: ByteRange,
        c: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(p, r, c)
    }
    fn write_atomic(
        &self,
        p: &VirtualPath,
        b: &[u8],
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.boundary()?;
        self.inner.write_atomic(p, b, c)
    }
    fn metadata(&self, p: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(p)
    }
    fn list(&self, p: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(p)
    }
    fn copy(
        &self,
        s: &VirtualPath,
        d: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.copy(s, d, c)
    }
    fn move_path(
        &self,
        s: &VirtualPath,
        d: &VirtualPath,
        c: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(s, d, c)
    }
    fn remove(&self, p: &VirtualPath) -> Result<(), StorageError> {
        self.boundary()?;
        self.inner.remove(p)
    }
    fn flush(&self, s: StorageScheme) -> Result<(), StorageError> {
        self.boundary()?;
        self.inner.flush(s)
    }
}
