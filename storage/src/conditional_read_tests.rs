use super::*;
use crate::{AsyncStorage, MemoryStorage, StorageFuture};
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

// This adapter deliberately does not override the new method. It records the
// observable behavior that existing synchronous backends retain by default.
#[derive(Default)]
struct Probe {
    inner: MemoryStorage,
    events: Mutex<Vec<&'static str>>,
    metadata_error: Mutex<Option<StorageError>>,
    read_error: Mutex<Option<StorageError>>,
    replace_before_read: Mutex<Option<Vec<u8>>>,
}

impl Probe {
    fn take_events(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

impl Storage for Probe {
    fn capabilities(&self, scheme: StorageScheme) -> Result<StorageCapabilities, StorageError> {
        self.inner.capabilities(scheme)
    }
    fn read(
        &self,
        path: &VirtualPath,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.events.lock().unwrap().push("read");
        if let Some(error) = self.read_error.lock().unwrap().take() {
            return Err(error);
        }
        if let Some(bytes) = self.replace_before_read.lock().unwrap().take() {
            self.inner
                .write_atomic(path, &bytes, &OperationContext::default())?;
        }
        self.inner.read(path, context)
    }
    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> Result<Vec<u8>, StorageError> {
        self.inner.read_range(path, range, context)
    }
    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), StorageError> {
        self.inner.write_atomic(path, bytes, context)
    }
    fn metadata(&self, path: &VirtualPath) -> Result<StorageMetadata, StorageError> {
        self.events.lock().unwrap().push("metadata");
        if let Some(error) = self.metadata_error.lock().unwrap().take() {
            return Err(error);
        }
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
}

// This type implements only AsyncStorage, so calls really exercise that
// trait's default method instead of the blanket synchronous forwarding path.
struct AsyncDefault<'a>(&'a Probe);
impl AsyncStorage for AsyncDefault<'_> {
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
    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.0.read_range_async(path, range, context)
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
    fn list_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.0.list_async(path)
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
}

fn ready<T>(mut future: StorageFuture<'_, T>) -> Result<T, StorageError> {
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("synchronous test storage unexpectedly suspended"),
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Sync,
    Async,
}
impl Mode {
    fn read(
        self,
        storage: &Probe,
        path: &VirtualPath,
        expected_length: u64,
        context: &OperationContext,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        match self {
            Self::Sync => storage.read_if_length_matches(path, expected_length, context),
            Self::Async => ready(AsyncDefault(storage).read_if_length_matches_async(
                path,
                expected_length,
                context,
            )),
        }
    }
}

fn fixture() -> (Probe, VirtualPath) {
    let storage = Probe::default();
    let path = "project://entry.bin".parse().unwrap();
    storage
        .write_atomic(&path, b"old!", &OperationContext::default())
        .unwrap();
    (storage, path)
}

#[test]
fn conditional_read_defaults_preserve_metadata_then_fresh_read() {
    for mode in [Mode::Sync, Mode::Async] {
        let (storage, path) = fixture();
        let context = OperationContext::default().with_budget(4);
        assert_eq!(
            mode.read(&storage, &path, 4, &context).unwrap(),
            Some(b"old!".to_vec())
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
        storage.write_atomic(&path, b"new!", &context).unwrap();
        assert_eq!(
            mode.read(&storage, &path, 4, &context).unwrap(),
            Some(b"new!".to_vec())
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
        storage.write_atomic(&path, b"", &context).unwrap();
        assert_eq!(
            mode.read(&storage, &path, 0, &context).unwrap(),
            Some(Vec::new())
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
    }
}

#[test]
fn conditional_read_defaults_skip_payload_on_metadata_mismatch_or_failure() {
    for mode in [Mode::Sync, Mode::Async] {
        let (storage, path) = fixture();
        let context = OperationContext::default().with_budget(0);
        context.cancellation.cancel();
        // Keep metadata rejection before the original read's cancellation and
        // byte checks. Neither default invents a read on a mismatched object.
        assert_eq!(mode.read(&storage, &path, 3, &context).unwrap(), None);
        assert_eq!(storage.take_events(), ["metadata"]);
        let root = "project://".parse().unwrap();
        assert_eq!(mode.read(&storage, &root, 0, &context).unwrap(), None);
        assert_eq!(storage.take_events(), ["metadata"]);
        *storage.metadata_error.lock().unwrap() = Some(StorageError::InjectedFailure("metadata"));
        assert_eq!(
            mode.read(&storage, &path, 4, &context),
            Err(StorageError::InjectedFailure("metadata"))
        );
        assert_eq!(storage.take_events(), ["metadata"]);
    }
}

#[test]
fn conditional_read_defaults_preserve_read_errors_limits_and_observable_races() {
    for mode in [Mode::Sync, Mode::Async] {
        let (storage, path) = fixture();
        let context = OperationContext::default().with_budget(4);
        *storage.read_error.lock().unwrap() = Some(StorageError::InjectedFailure("read"));
        assert_eq!(
            mode.read(&storage, &path, 4, &context),
            Err(StorageError::InjectedFailure("read"))
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
        assert_eq!(
            mode.read(
                &storage,
                &path,
                4,
                &OperationContext::default().with_budget(3)
            ),
            Err(StorageError::BudgetExceeded {
                requested: 4,
                budget: 3
            })
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            mode.read(&storage, &path, 4, &cancelled),
            Err(StorageError::Cancelled)
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
        // The compatibility path remains two operations. It does not label
        // returned bytes as exact or suppress the caller's identity check.
        *storage.replace_before_read.lock().unwrap() = Some(b"no".to_vec());
        assert_eq!(
            mode.read(&storage, &path, 4, &context).unwrap(),
            Some(b"no".to_vec())
        );
        assert_eq!(storage.take_events(), ["metadata", "read"]);
    }
}
