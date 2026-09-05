#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

use cell_storage::{
    ByteRange, MemoryStorage, OperationContext, Storage, StorageError, VirtualPath,
};

fn path(value: &str) -> VirtualPath {
    value.parse().unwrap()
}

fn writable_storage_contract(storage: &dyn Storage) {
    let context = OperationContext::default();
    let source = path("project://contract/source.bin");
    storage.write_atomic(&source, b"012345", &context).unwrap();
    assert_eq!(storage.read(&source, &context).unwrap(), b"012345");
    assert_eq!(
        storage
            .read_range(&source, ByteRange::new(2, 2), &context)
            .unwrap(),
        b"23"
    );
    assert_eq!(storage.metadata(&source).unwrap().len, 6);
    assert_eq!(storage.list(&path("project://contract")).unwrap().len(), 1);

    storage.move_path(&source, &source, &context).unwrap();
    assert_eq!(storage.read(&source, &context).unwrap(), b"012345");
    let absent = path("project://contract/absent.bin");
    assert!(matches!(
        storage.move_path(&absent, &absent, &context),
        Err(StorageError::NotFound(_))
    ));

    let copied = path("project://contract/copied.bin");
    storage.copy(&source, &copied, &context).unwrap();
    let moved = path("project://contract/moved.bin");
    storage.move_path(&copied, &moved, &context).unwrap();
    assert_eq!(storage.read(&moved, &context).unwrap(), b"012345");
    storage.remove(&moved).unwrap();
    assert!(matches!(
        storage.read(&moved, &context),
        Err(StorageError::NotFound(_))
    ));

    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();
    assert_eq!(
        storage.move_path(&source, &source, &cancelled),
        Err(StorageError::Cancelled)
    );
    assert_eq!(storage.read(&source, &context).unwrap(), b"012345");
    assert_eq!(
        storage.read(&source, &cancelled),
        Err(StorageError::Cancelled)
    );
    assert!(matches!(
        storage.read(&source, &OperationContext::default().with_budget(2)),
        Err(StorageError::BudgetExceeded { .. })
    ));
}

#[test]
fn memory_backend_matches_the_shared_contract() {
    writable_storage_contract(&MemoryStorage::default());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn desktop_backend_matches_the_shared_contract() {
    let directory = tempfile::tempdir().unwrap();
    let storage = cell_storage::DesktopFsStorage::builder()
        .mount(cell_storage::StorageScheme::Project, directory.path())
        .build()
        .unwrap();
    writable_storage_contract(&storage);
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn memory_backend_supports_concurrent_reads() {
    let storage = Arc::new(MemoryStorage::default());
    let path = path("project://contract/concurrent.bin");
    storage
        .write_atomic(&path, b"concurrent", &OperationContext::default())
        .unwrap();
    let readers = (0..8)
        .map(|_| {
            let storage = storage.clone();
            let path = path.clone();
            std::thread::spawn(move || storage.read(&path, &OperationContext::default()).unwrap())
        })
        .collect::<Vec<_>>();

    for reader in readers {
        assert_eq!(reader.join().unwrap(), b"concurrent");
    }
}
