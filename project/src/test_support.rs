use cell_storage::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
// Synchronous per-file backend, with a failure at every persistence boundary.
#[derive(Default)]
pub(crate) struct CrashStorage {
    pub(crate) inner: MemoryStorage,
    pub(crate) atomic_batch: AtomicBool,
    pub(crate) max_batch_bytes: AtomicUsize,
    pub(crate) max_read_bytes: AtomicUsize,
    pub(crate) require_bounded_objects: AtomicBool,
    pub(crate) writes: AtomicUsize,
    pub(crate) fail_at: AtomicUsize,
    pub(crate) after_write: std::sync::Mutex<Option<(VirtualPath, VirtualPath, Vec<u8>)>>,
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
        caps.atomic_batch = self.atomic_batch.load(Ordering::SeqCst);
        Ok(caps)
    }
    fn read(&self, p: &VirtualPath, c: &OperationContext) -> Result<Vec<u8>, StorageError> {
        if self.require_bounded_objects.load(Ordering::SeqCst)
            && (p.path().starts_with(".cell/objects/")
                || p.path().starts_with(".cell/publication/objects/"))
            && self
                .inner
                .metadata(p)
                .is_ok_and(|metadata| metadata.len >= 1024 * 1024)
        {
            assert!(
                c.byte_budget.is_some_and(|limit| limit <= 4 * 1024 * 1024),
                "unbounded object read: {p}"
            );
        }
        let bytes = self.inner.read(p, c)?;
        self.max_read_bytes.fetch_max(bytes.len(), Ordering::SeqCst);
        Ok(bytes)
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
        self.inner.write_atomic(p, b, c)?;
        let mut hook = self.after_write.lock().unwrap();
        if hook.as_ref().is_some_and(|(trigger, _, _)| trigger == p) {
            let (_, target, bytes) = hook.take().unwrap();
            self.inner.write_atomic(&target, &bytes, c)?;
        }
        Ok(())
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.boundary()?;
        self.max_batch_bytes.fetch_max(
            mutations
                .iter()
                .map(|m| match m {
                    StorageMutation::Write { bytes, .. } => bytes.len(),
                    StorageMutation::Remove { .. } => 0,
                })
                .sum(),
            Ordering::SeqCst,
        );
        self.inner.apply_batch_atomic(mutations, context)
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
