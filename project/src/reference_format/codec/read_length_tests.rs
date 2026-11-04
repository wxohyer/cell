//! Exercise the real CAS reader through both transparent project hosts. The
//! backend keeps actual bytes in MemoryStorage; only call counts and a hostile
//! returned-length variant are injected.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{
    ByteRange, MemoryStorage, Storage, StorageCapabilities, StorageMetadata, StorageMutation,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

type StorageResult<T> = std::result::Result<T, StorageError>;

#[derive(Default)]
struct Reads {
    inner: MemoryStorage,
    combined: AtomicUsize,
    separate_metadata: AtomicUsize,
    separate_read: AtomicUsize,
    extra_byte: AtomicBool,
}

impl Storage for Reads {
    fn capabilities(&self, scheme: StorageScheme) -> StorageResult<StorageCapabilities> {
        self.inner.capabilities(scheme)
    }

    fn read(&self, path: &VirtualPath, context: &OperationContext) -> StorageResult<Vec<u8>> {
        self.separate_read.fetch_add(1, Ordering::Relaxed);
        self.inner.read(path, context)
    }

    fn read_if_length_matches(
        &self,
        path: &VirtualPath,
        expected_length: u64,
        context: &OperationContext,
    ) -> StorageResult<Option<Vec<u8>>> {
        self.combined.fetch_add(1, Ordering::Relaxed);
        let mut bytes = self
            .inner
            .read_if_length_matches(path, expected_length, context)?;
        if self.extra_byte.load(Ordering::Relaxed) {
            if let Some(bytes) = &mut bytes {
                bytes.push(0);
            }
        }
        Ok(bytes)
    }

    fn read_range(
        &self,
        path: &VirtualPath,
        range: ByteRange,
        context: &OperationContext,
    ) -> StorageResult<Vec<u8>> {
        self.inner.read_range(path, range, context)
    }

    fn write_atomic(
        &self,
        path: &VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> StorageResult<()> {
        self.inner.write_atomic(path, bytes, context)
    }

    fn apply_batch_atomic(
        &self,
        mutations: &[StorageMutation],
        context: &OperationContext,
    ) -> StorageResult<()> {
        self.inner.apply_batch_atomic(mutations, context)
    }

    fn metadata(&self, path: &VirtualPath) -> StorageResult<StorageMetadata> {
        self.separate_metadata.fetch_add(1, Ordering::Relaxed);
        self.inner.metadata(path)
    }

    fn list(&self, path: &VirtualPath) -> StorageResult<Vec<StorageMetadata>> {
        self.inner.list(path)
    }

    fn copy(
        &self,
        from: &VirtualPath,
        to: &VirtualPath,
        context: &OperationContext,
    ) -> StorageResult<()> {
        self.inner.copy(from, to, context)
    }

    fn move_path(
        &self,
        from: &VirtualPath,
        to: &VirtualPath,
        context: &OperationContext,
    ) -> StorageResult<()> {
        self.inner.move_path(from, to, context)
    }

    fn remove(&self, path: &VirtualPath) -> StorageResult<()> {
        self.inner.remove(path)
    }

    fn flush(&self, scheme: StorageScheme) -> StorageResult<()> {
        self.inner.flush(scheme)
    }

    fn flush_parent(&self, path: &VirtualPath) -> StorageResult<()> {
        self.inner.flush_parent(path)
    }
}

fn fixture() -> (Reads, ObjectRef, VirtualPath) {
    let project = SequenceIdGenerator::new(0x6361_736c_656e).generate();
    let bytes = b"fresh CAS bytes";
    let reference = ObjectRef {
        project,
        role: Role::RawBody,
        version: VERSION,
        digest: BlobId::for_bytes(bytes),
        length: bytes.len() as u64,
    };
    let path = crate::publication::resource_object_path(reference.digest).unwrap();
    let storage = Reads::default();
    storage
        .inner
        .write_atomic(&path, bytes, &OperationContext::default())
        .unwrap();
    (storage, reference, path)
}

#[test]
fn combined_cas_read_forwards_through_both_hosts_and_preserves_all_charges() {
    let (storage, reference, _) = fixture();
    let host = crate::project_storage_host::ProjectStorageHost::new(storage);
    let borrowed = crate::staging::BorrowedStorage(&host);
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    let bytes = pollster::block_on(read_raw(
        &borrowed,
        &reference,
        reference.project,
        Role::RawBody,
        &mut budget,
    ))
    .unwrap();
    assert_eq!(bytes, b"fresh CAS bytes");
    assert_eq!(host.as_inner().combined.load(Ordering::Relaxed), 1);
    assert_eq!(host.as_inner().separate_metadata.load(Ordering::Relaxed), 0);
    assert_eq!(host.as_inner().separate_read.load(Ordering::Relaxed), 0);
    let mut expected = before;
    expected.visits -= 1;
    expected.logical_io -= reference.length;
    expected.work -= reference.length;
    expected.stage -= reference.length;
    assert_eq!(budget.remaining_allowance(), expected);
}

#[test]
fn combined_cas_read_rejects_changed_length_and_digest_after_success() {
    let (storage, reference, path) = fixture();
    for (bytes, message) in [
        (&b"fresh CAS bytes"[..], None),
        (&b"fresh CAS byteS"[..], Some("CAS original byte identity")),
        (&b"short"[..], Some("CAS logical length")),
        (&b"fresh CAS bytes"[..], None),
    ] {
        storage
            .inner
            .write_atomic(&path, bytes, &OperationContext::default())
            .unwrap();
        let result = pollster::block_on(read_raw(
            &storage,
            &reference,
            reference.project,
            Role::RawBody,
            &mut Budget::cold(),
        ));
        if let Some(message) = message {
            let error = result.unwrap_err();
            assert_eq!(error.code, crate::ProjectErrorCode::InvalidRequest);
            assert_eq!(error.message, message);
        } else {
            assert_eq!(result.unwrap(), bytes);
        }
    }
    assert_eq!(
        storage.combined.load(Ordering::Relaxed),
        4,
        "each attempt must read afresh"
    );
}

#[test]
fn combined_cas_read_rechecks_the_returned_length_from_the_backend() {
    let (storage, reference, _) = fixture();
    storage.extra_byte.store(true, Ordering::Relaxed);
    let error = pollster::block_on(read_raw(
        &storage,
        &reference,
        reference.project,
        Role::RawBody,
        &mut Budget::cold(),
    ))
    .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::InvalidRequest);
    assert_eq!(error.message, "CAS original byte identity");
    assert_eq!(storage.combined.load(Ordering::Relaxed), 1);
}

#[test]
fn combined_cas_read_checks_reference_and_every_charged_axis_before_io() {
    let (storage, reference, _) = fixture();
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    let error = pollster::block_on(read_raw(
        &storage,
        &reference,
        reference.project,
        Role::Image,
        &mut budget,
    ))
    .unwrap_err();
    assert_eq!(error.code, crate::ProjectErrorCode::InvalidRequest);
    assert_eq!(budget.remaining_allowance(), before);
    assert_eq!(storage.combined.load(Ordering::Relaxed), 0);

    for axis in 0..4 {
        let mut limits = [1, reference.length, reference.length, reference.length];
        limits[axis] -= 1;
        let mut owner = Budget::cold();
        let mut limited = owner
            .take_allowance(limits[0], limits[1], limits[2], limits[3], 0)
            .unwrap();
        let error = pollster::block_on(read_raw(
            &storage,
            &reference,
            reference.project,
            Role::RawBody,
            &mut limited,
        ))
        .unwrap_err();
        assert_eq!(error.code, crate::ProjectErrorCode::BudgetExceeded);
        assert_eq!(
            storage.combined.load(Ordering::Relaxed),
            0,
            "axis {axis} must admit first"
        );
    }
}
