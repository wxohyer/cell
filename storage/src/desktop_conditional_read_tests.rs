use super::*;
use crate::{AsyncStorage, StorageFuture};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::hint::black_box;
use std::task::{Context, Poll, Waker};

type Hook = Box<dyn FnOnce(&Path)>;
thread_local! {
    static AFTER_PATH_METADATA: RefCell<Option<Hook>> = const { RefCell::new(None) };
    static AFTER_FILE_METADATA: RefCell<Option<Hook>> = const { RefCell::new(None) };
    static PATH_INSPECTIONS: Cell<usize> = const { Cell::new(0) };
    static ALLOCATIONS: Cell<Option<Counts>> = const { Cell::new(None) };
}

pub(super) fn record_path_inspection() {
    PATH_INSPECTIONS.with(|count| count.set(count.get() + 1));
}
pub(super) fn after_path_metadata(path: &Path) {
    let hook = AFTER_PATH_METADATA.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook(path);
    }
}
pub(super) fn after_file_metadata(path: &Path) {
    let hook = AFTER_FILE_METADATA.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook(path);
    }
}
fn after_path(hook: impl FnOnce(&Path) + 'static) {
    AFTER_PATH_METADATA.with(|slot| {
        assert!(slot.borrow_mut().replace(Box::new(hook)).is_none());
    });
}
fn after_file(hook: impl FnOnce(&Path) + 'static) {
    AFTER_FILE_METADATA.with(|slot| {
        assert!(slot.borrow_mut().replace(Box::new(hook)).is_none());
    });
}

#[derive(Clone, Copy, Default, Debug)]
struct Counts {
    calls: usize,
    bytes: usize,
}
struct ObservedSystem;
#[global_allocator]
static ALLOCATOR: ObservedSystem = ObservedSystem;

fn record_allocation(bytes: usize) {
    let _ = ALLOCATIONS.try_with(|slot| {
        if let Some(mut counts) = slot.get() {
            counts.calls += 1;
            counts.bytes += bytes;
            slot.set(Some(counts));
        }
    });
}
unsafe impl GlobalAlloc for ObservedSystem {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            record_allocation(layout.size());
        }
        pointer
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            record_allocation(layout.size());
        }
        pointer
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let pointer = unsafe { System.realloc(pointer, layout, new_size) };
        if !pointer.is_null() {
            record_allocation(new_size);
        }
        pointer
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}
struct AllocationScope;
impl Drop for AllocationScope {
    fn drop(&mut self) {
        ALLOCATIONS.with(|slot| slot.set(None));
    }
}
fn measured<T>(work: impl FnOnce() -> T) -> (T, Counts) {
    ALLOCATIONS.with(|slot| assert!(slot.replace(Some(Counts::default())).is_none()));
    let guard = AllocationScope;
    let result = black_box(work());
    let counts = ALLOCATIONS.with(|slot| slot.replace(None).unwrap());
    drop(guard);
    (result, counts)
}

fn ready<T>(mut future: StorageFuture<'_, T>) -> Result<T, StorageError> {
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("Desktop storage unexpectedly suspended"),
    }
}
fn fixture(bytes: &[u8]) -> (tempfile::TempDir, DesktopFsStorage, VirtualPath) {
    let directory = tempfile::tempdir().unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, directory.path())
        .build()
        .unwrap();
    let path = "project://objects/aa/payload.bin".parse().unwrap();
    storage
        .write_atomic(&path, bytes, &OperationContext::default())
        .unwrap();
    (directory, storage, path)
}

#[test]
fn desktop_conditional_read_reduces_actual_allocations_and_path_inspections() {
    let payload = vec![0x5a; 4096];
    let (_directory, storage, path) = fixture(&payload);
    let context = OperationContext::default().with_budget(payload.len() as u64);
    // Initialize test-only fault-hook TLS outside either allocation window.
    AFTER_PATH_METADATA.with(|slot| assert!(slot.borrow().is_none()));
    AFTER_FILE_METADATA.with(|slot| assert!(slot.borrow().is_none()));
    PATH_INSPECTIONS.with(|count| count.set(0));
    let (legacy, legacy_alloc) = measured(|| {
        let metadata = ready(storage.metadata_async(black_box(&path))).unwrap();
        assert!(!metadata.is_directory && metadata.len == payload.len() as u64);
        ready(storage.read_async(&path, &context))
    });
    let legacy_paths = PATH_INSPECTIONS.with(Cell::get);
    PATH_INSPECTIONS.with(|count| count.set(0));
    let (current, current_alloc) = measured(|| {
        ready(storage.read_if_length_matches_async(
            black_box(&path),
            payload.len() as u64,
            &context,
        ))
    });
    let current_paths = PATH_INSPECTIONS.with(Cell::get);
    assert_eq!(legacy.unwrap(), payload);
    assert_eq!(current.unwrap().unwrap(), payload);
    assert_eq!(legacy_paths, 2);
    assert_eq!(current_paths, 1);
    assert!(
        current_alloc.calls < legacy_alloc.calls,
        "{legacy_alloc:?} -> {current_alloc:?}"
    );
    assert!(
        current_alloc.bytes < legacy_alloc.bytes,
        "{legacy_alloc:?} -> {current_alloc:?}"
    );
    println!(
        "COLD_STORAGE_READ_ALLOCATION legacy_calls={} current_calls={} legacy_bytes={} current_bytes={} legacy_path_checks={} current_path_checks={}",
        legacy_alloc.calls,
        current_alloc.calls,
        legacy_alloc.bytes,
        current_alloc.bytes,
        legacy_paths,
        current_paths,
    );
}

#[test]
fn desktop_conditional_read_rejects_metadata_mismatch_without_payload_allocation() {
    let (directory, storage, path) = fixture(b"old!");
    let native = directory.path().join("objects/aa/payload.bin");
    OpenOptions::new()
        .write(true)
        .open(&native)
        .unwrap()
        .set_len(8 * 1024 * 1024)
        .unwrap();
    let context = OperationContext::default().with_budget(4);
    let (result, allocation) = measured(|| storage.read_if_length_matches(&path, 4, &context));
    assert_eq!(result.unwrap(), None);
    assert!(
        allocation.bytes < 1024 * 1024,
        "mismatch allocated a payload: {allocation:?}"
    );
    let root = "project://".parse().unwrap();
    assert_eq!(
        storage.read_if_length_matches(&root, 0, &context).unwrap(),
        None
    );
    let missing = "project://missing".parse().unwrap();
    assert_eq!(
        storage.read_if_length_matches(&missing, 0, &context),
        Err(StorageError::NotFound(missing))
    );
    // A special file must not be opened as an empty byte object.
    #[cfg(unix)]
    {
        let socket_path = directory.path().join("socket");
        let _listener = std::os::unix::net::UnixListener::bind(&socket_path).unwrap();
        let socket = "project://socket".parse().unwrap();
        assert_eq!(
            storage
                .read_if_length_matches(&socket, 0, &context)
                .unwrap(),
            None
        );
    }
}

#[test]
fn desktop_conditional_read_preserves_cancellation_byte_and_file_limits() {
    let (directory, storage, path) = fixture(b"old!");
    let context = OperationContext::default().with_budget(4);
    assert_eq!(
        storage.read_if_length_matches(&path, 4, &context).unwrap(),
        Some(b"old!".to_vec())
    );
    assert_eq!(
        storage.read_if_length_matches(&path, 4, &OperationContext::default().with_budget(3)),
        Err(StorageError::BudgetExceeded {
            requested: 4,
            budget: 3
        })
    );
    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();
    assert_eq!(
        storage.read_if_length_matches(&path, 4, &cancelled),
        Err(StorageError::Cancelled)
    );
    let during_read = OperationContext::default();
    let cancellation = during_read.cancellation.clone();
    after_file(move |_| cancellation.cancel());
    assert_eq!(
        storage.read_if_length_matches(&path, 4, &during_read),
        Err(StorageError::Cancelled)
    );
    let limited = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, directory.path())
        .with_limits(StorageLimits { max_file_size: 3 })
        .build()
        .unwrap();
    assert_eq!(
        limited.read_if_length_matches(&path, 4, &context),
        Err(StorageError::SizeLimitExceeded {
            requested: 4,
            limit: 3
        })
    );
    storage.write_atomic(&path, b"", &context).unwrap();
    assert_eq!(
        storage.read_if_length_matches(&path, 0, &context).unwrap(),
        Some(Vec::new())
    );
}

#[test]
fn desktop_conditional_read_rechecks_replacement_between_path_and_opened_metadata() {
    for replacement in [b"no".as_slice(), b"longer".as_slice(), b"new!".as_slice()] {
        let (_directory, storage, path) = fixture(b"old!");
        let replacement = replacement.to_vec();
        let expected = (replacement.len() == 4).then(|| replacement.clone());
        after_path(move |native| {
            let next = native.with_extension("replacement");
            fs::write(&next, &replacement).unwrap();
            fs::remove_file(native).unwrap();
            fs::rename(next, native).unwrap();
        });
        assert_eq!(
            storage
                .read_if_length_matches(&path, 4, &OperationContext::default().with_budget(4))
                .unwrap(),
            expected
        );
    }
}

#[test]
fn desktop_conditional_read_rejects_growth_and_truncation_after_opened_metadata() {
    for length in [2, 6] {
        let (_directory, storage, path) = fixture(b"old!");
        after_file(move |native| {
            OpenOptions::new()
                .write(true)
                .open(native)
                .unwrap()
                .set_len(length)
                .unwrap();
        });
        let result =
            storage.read_if_length_matches(&path, 4, &OperationContext::default().with_budget(4));
        if length == 2 {
            assert!(matches!(
                result,
                Err(StorageError::Io {
                    operation: "read",
                    ..
                })
            ));
        } else {
            assert_eq!(
                result,
                Err(StorageError::BudgetExceeded {
                    requested: 5,
                    budget: 4
                })
            );
        }
    }
    let (_directory, storage, path) = fixture(b"old!");
    after_file(|native| {
        OpenOptions::new()
            .write(true)
            .open(native)
            .unwrap()
            .set_len(6)
            .unwrap();
    });
    assert!(matches!(
        storage.read_if_length_matches(&path, 4, &OperationContext::default()),
        Err(StorageError::Io {
            operation: "read",
            ..
        })
    ));
}

#[cfg(unix)]
#[test]
fn desktop_conditional_read_uses_opened_file_and_observes_later_replacement() {
    let (_directory, storage, path) = fixture(b"old!");
    after_file(|native| {
        let next = native.with_extension("replacement");
        fs::write(&next, b"new!").unwrap();
        fs::rename(next, native).unwrap();
    });
    let context = OperationContext::default().with_budget(4);
    assert_eq!(
        storage.read_if_length_matches(&path, 4, &context).unwrap(),
        Some(b"old!".to_vec())
    );
    assert_eq!(
        storage.read_if_length_matches(&path, 4, &context).unwrap(),
        Some(b"new!".to_vec())
    );
}

#[test]
fn desktop_conditional_read_preserves_mount_and_symlink_boundaries() {
    let (directory, storage, _path) = fixture(b"old!");
    let unmounted = "cache://entry.bin".parse().unwrap();
    assert!(matches!(
        storage.read_if_length_matches(&unmounted, 4, &OperationContext::default()),
        Err(StorageError::Unmounted(_))
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("payload"), b"old!").unwrap();
        symlink(outside.path(), directory.path().join("escape")).unwrap();
        symlink(
            outside.path().join("payload"),
            directory.path().join("leaf"),
        )
        .unwrap();
        for name in ["project://escape/payload", "project://leaf"] {
            let path = name.parse().unwrap();
            assert_eq!(
                storage.read_if_length_matches(&path, 4, &OperationContext::default()),
                Err(StorageError::PathEscape(path))
            );
        }
    }
}
