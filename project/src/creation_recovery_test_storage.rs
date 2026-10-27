// Transparent test-only wrapper around the original Native filesystem backend.
use super::*;
use cell_storage::{ByteRange, StorageCapabilities, StorageMetadata, StorageMutation};
use std::path::Path;
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum HeadIo {
    BeforeWrite(u64),
    AfterWrite(u64),
}

type Action = dyn Fn(HeadIo, &Path, &[u8]) -> Result<(), StorageError> + Send + Sync;

pub(super) struct Probe {
    attempts: AtomicU64,
    delegates: AtomicU64,
    reads: AtomicU64,
    written: Mutex<Vec<Vec<u8>>>,
    action: Box<Action>,
}

impl Probe {
    pub(super) fn counts(&self) -> (u64, u64, u64) {
        (
            self.attempts.load(Ordering::SeqCst),
            self.delegates.load(Ordering::SeqCst),
            self.reads.load(Ordering::SeqCst),
        )
    }
    pub(super) fn written_heads(&self) -> Vec<Vec<u8>> {
        self.written.lock().unwrap().clone()
    }
}

fn registrations() -> &'static Mutex<std::collections::BTreeMap<PathBuf, Weak<Probe>>> {
    static REGISTRATIONS: OnceLock<Mutex<std::collections::BTreeMap<PathBuf, Weak<Probe>>>> =
        OnceLock::new();
    REGISTRATIONS.get_or_init(Default::default)
}

pub(super) struct Registration {
    target: PathBuf,
    probe: Arc<Probe>,
}
impl Registration {
    pub(super) fn probe(&self) -> Arc<Probe> {
        self.probe.clone()
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut registered) = registrations().lock()
            && registered
                .get(&self.target)
                .is_some_and(|value| value.ptr_eq(&Arc::downgrade(&self.probe)))
        {
            registered.remove(&self.target);
        }
    }
}

pub(super) fn register(
    target: &Path,
    action: impl Fn(HeadIo, &Path, &[u8]) -> Result<(), StorageError> + Send + Sync + 'static,
) -> Result<Registration, ProjectStoreError> {
    let target = canonical_creation_target(target)?;
    let probe = Arc::new(Probe {
        attempts: AtomicU64::new(0),
        delegates: AtomicU64::new(0),
        reads: AtomicU64::new(0),
        written: Mutex::new(Vec::new()),
        action: Box::new(action),
    });
    let mut registered = registrations().lock().unwrap();
    if registered.get(&target).and_then(Weak::upgrade).is_some() {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::Conflict,
            "register creation I/O test observer",
            "this exact target already has an observer",
        ));
    }
    registered.insert(target.clone(), Arc::downgrade(&probe));
    Ok(Registration { target, probe })
}

pub(super) struct ObservedStorage {
    inner: DesktopFsStorage,
    actual_root: PathBuf,
    probe: Option<Arc<Probe>>,
}

pub(super) fn wrap(inner: DesktopFsStorage, target: &Path, actual_root: &Path) -> ObservedStorage {
    let probe = registrations()
        .lock()
        .unwrap()
        .get(target)
        .and_then(Weak::upgrade);
    ObservedStorage {
        inner,
        actual_root: actual_root.to_owned(),
        probe,
    }
}

fn is_head(path: &VirtualPath) -> bool {
    path.path() == crate::publication::PROJECT_HEAD_PATH
}

impl Storage for ObservedStorage {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(scheme)
    }
    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        if is_head(path)
            && let Some(probe) = &self.probe
        {
            probe.reads.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.read(path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        if is_head(path)
            && let Some(probe) = &self.probe
        {
            probe.reads.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.read_range(path, range, context)
    }
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        if !is_head(path) {
            return self.inner.write_atomic(path, bytes, context);
        }
        let Some(probe) = &self.probe else {
            return self.inner.write_atomic(path, bytes, context);
        };
        let attempt = probe.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        (probe.action)(HeadIo::BeforeWrite(attempt), &self.actual_root, bytes)?;
        self.inner.write_atomic(path, bytes, context)?;
        probe.delegates.fetch_add(1, Ordering::SeqCst);
        probe.written.lock().unwrap().push(bytes.to_vec());
        (probe.action)(HeadIo::AfterWrite(attempt), &self.actual_root, bytes)
    }
    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.apply_batch_atomic(mutations, context)
    }
    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.inner.metadata(path)
    }
    fn list(&self, path: &VirtualPath) -> Result<Vec<StorageMetadata>, StorageError> {
        self.inner.list(path)
    }
    fn copy(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.copy(source, destination, context)
    }
    fn move_path(
        &self,
        source: &VirtualPath,
        destination: &VirtualPath,
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.move_path(source, destination, context)
    }
    fn remove(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.inner.remove(path)
    }
    fn flush(&self, scheme: StorageScheme) -> Result<(), StorageError> {
        self.inner.flush(scheme)
    }
    fn flush_parent(&self, path: &VirtualPath) -> Result<(), StorageError> {
        self.inner.flush_parent(path)
    }
}
