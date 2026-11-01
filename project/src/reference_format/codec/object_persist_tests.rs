//! Storage-boundary counters: read_async body reads, not browser-internal IDB
//! gets or budget units. Native uses real files; wasm uses real IndexedDB.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{
    ByteRange, StorageCapabilities, StorageFuture, StorageMetadata, StorageMutation,
};
use std::cell::Cell;

#[cfg(not(target_arch = "wasm32"))]
type Backend = cell_storage::DesktopFsStorage;
#[cfg(target_arch = "wasm32")]
type Backend = cell_storage::WebStorage;

struct CountedStorage {
    inner: Backend,
    reads: Cell<u64>,
    read_bytes: Cell<u64>,
    writes: Cell<u64>,
    write_bytes: Cell<u64>,
    lose_ack: Cell<bool>,
    #[cfg(not(target_arch = "wasm32"))]
    _root: tempfile::TempDir,
}
impl CountedStorage {
    async fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let (inner, root) = {
            let base = std::path::Path::new(
                "/Volumes/App/codex/cell-blueprint-storage-700-20261030/core-framework-20261101/object-persist-tests",
            );
            std::fs::create_dir_all(base).unwrap();
            let root = tempfile::Builder::new()
                .prefix("native-")
                .tempdir_in(base)
                .unwrap();
            let inner = Backend::builder()
                .mount(StorageScheme::Project, root.path())
                .build()
                .unwrap();
            (inner, root)
        };
        #[cfg(target_arch = "wasm32")]
        let inner = Backend::open(&format!(
            "cell-object-persist-{}-{}",
            js_sys::Date::now(),
            js_sys::Math::random()
        ))
        .await
        .unwrap();
        Self {
            inner,
            reads: Cell::new(0),
            read_bytes: Cell::new(0),
            writes: Cell::new(0),
            write_bytes: Cell::new(0),
            lose_ack: Cell::new(false),
            #[cfg(not(target_arch = "wasm32"))]
            _root: root,
        }
    }
}
impl AsyncStorage for CountedStorage {
    fn capabilities_async(&self, scheme: StorageScheme) -> StorageFuture<'_, StorageCapabilities> {
        self.inner.capabilities_async(scheme)
    }
    fn read_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.reads.set(self.reads.get() + 1);
            let bytes = self.inner.read_async(path, context).await?;
            self.read_bytes
                .set(self.read_bytes.get() + bytes.len() as u64);
            Ok(bytes)
        })
    }
    fn read_range_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        range: ByteRange,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, Vec<u8>> {
        self.inner.read_range_async(path, range, context)
    }
    fn write_atomic_async<'a>(
        &'a self,
        path: &'a VirtualPath,
        bytes: &'a [u8],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            self.writes.set(self.writes.get() + 1);
            self.inner.write_atomic_async(path, bytes, context).await?;
            self.write_bytes
                .set(self.write_bytes.get() + bytes.len() as u64);
            if self.lose_ack.replace(false) {
                return Err(StorageError::InjectedFailure(
                    "after atomic write completion",
                ));
            }
            Ok(())
        })
    }
    fn apply_batch_atomic_async<'a>(
        &'a self,
        mutations: &'a [StorageMutation],
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.apply_batch_atomic_async(mutations, context)
    }
    fn metadata_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, StorageMetadata> {
        self.inner.metadata_async(path)
    }
    fn list_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, Vec<StorageMetadata>> {
        self.inner.list_async(path)
    }
    fn copy_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.copy_async(source, destination, context)
    }
    fn move_path_async<'a>(
        &'a self,
        source: &'a VirtualPath,
        destination: &'a VirtualPath,
        context: &'a OperationContext,
    ) -> StorageFuture<'a, ()> {
        self.inner.move_path_async(source, destination, context)
    }
    fn remove_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.inner.remove_async(path)
    }
    fn flush_async(&self, scheme: StorageScheme) -> StorageFuture<'_, ()> {
        self.inner.flush_async(scheme)
    }
    fn flush_parent_async<'a>(&'a self, path: &'a VirtualPath) -> StorageFuture<'a, ()> {
        self.inner.flush_parent_async(path)
    }
}

fn project() -> ProjectId {
    SequenceIdGenerator::new(0x53335001).generate()
}
fn fixture() -> (ObjectBatch, ObjectRef, VirtualPath) {
    let mut batch = ObjectBatch::default();
    let reference = batch
        .raw(
            project(),
            Arc::from(&b"owned immutable bytes"[..]),
            &mut Budget::hot(),
        )
        .unwrap();
    let path = crate::publication::resource_object_path(reference.digest).unwrap();
    (batch, reference, path)
}
fn assert_same_root(actual: IndexRoot, expected: &IndexRoot) {
    assert_eq!(actual.tree, expected.tree);
    assert_eq!(actual.count, expected.count);
}

async fn missing_case() {
    let storage = CountedStorage::new().await;
    let (batch, reference, path) = fixture();
    let mut budget = Budget::hot();
    let before = budget.remaining_allowance();
    batch.persist(&storage, &mut budget).await.unwrap();
    assert_eq!((storage.reads.get(), storage.read_bytes.get()), (0, 0));
    assert_eq!(
        (storage.writes.get(), storage.write_bytes.get()),
        (1, reference.length)
    );
    let after = budget.remaining_allowance();
    assert_eq!(before.visits - after.visits, 1);
    assert_eq!(before.work - after.work, reference.length * 2);
    assert_eq!(before.logical_io - after.logical_io, reference.length * 2);
    // Independent audit after the measured persist scope, not an implicit
    // production readback. The real backend contains the exact written bytes.
    assert_eq!(
        storage
            .inner
            .read_async(&path, &OperationContext::default())
            .await
            .unwrap()
            .as_slice(),
        batch.objects[&reference.digest].as_ref()
    );
}
async fn existing_case() {
    let storage = CountedStorage::new().await;
    let (batch, reference, path) = fixture();
    storage
        .inner
        .write_atomic_async(
            &path,
            &batch.objects[&reference.digest],
            &OperationContext::default(),
        )
        .await
        .unwrap();
    batch.persist(&storage, &mut Budget::hot()).await.unwrap();
    assert_eq!(
        (storage.reads.get(), storage.read_bytes.get()),
        (1, reference.length)
    );
    assert_eq!(storage.writes.get(), 0);
}
async fn invalid_existing_case(mode: u8) {
    let storage = CountedStorage::new().await;
    let (batch, reference, path) = fixture();
    let context = OperationContext::default();
    let mut bytes = batch.objects[&reference.digest].to_vec();
    match mode {
        0 => bytes[0] ^= 1,
        1 => {
            bytes.pop();
        }
        2 => {}
        _ => unreachable!(),
    }
    let seed_path = if mode == 2 {
        VirtualPath::new(
            StorageScheme::Project,
            format!("{}/directory-child", path.path()),
        )
        .unwrap()
    } else {
        path.clone()
    };
    storage
        .inner
        .write_atomic_async(&seed_path, &bytes, &context)
        .await
        .unwrap();
    let error = batch
        .persist(&storage, &mut Budget::hot())
        .await
        .unwrap_err();
    assert!(
        error.message.contains("immutable object changed"),
        "{error:?}"
    );
    assert_eq!(
        storage.writes.get(),
        0,
        "an invalid CAS occupant must never be replaced"
    );
    assert_eq!(storage.reads.get(), u64::from(mode == 0));
    assert_eq!(
        storage
            .inner
            .read_async(&seed_path, &context)
            .await
            .unwrap(),
        bytes
    );
    if mode == 2 {
        assert!(
            storage
                .inner
                .metadata_async(&path)
                .await
                .unwrap()
                .is_directory
        );
    }
}
async fn lost_ack_case() {
    let storage = CountedStorage::new().await;
    let (mut batch, reference, _) = fixture();
    let index = super::super::index::Index::default()
        .put("body".into(), reference, &mut Budget::hot())
        .unwrap();
    let expected = index
        .project(project(), &mut batch, &mut Budget::hot())
        .unwrap();
    let objects = batch.objects.clone();
    assert_eq!(batch.index_nodes.len(), 1);
    storage.lose_ack.set(true);
    let error = batch
        .persist(&storage, &mut Budget::hot())
        .await
        .unwrap_err();
    assert!(
        error.message.contains("after atomic write completion"),
        "{error:?}"
    );
    assert_eq!((storage.reads.get(), storage.writes.get()), (0, 1));
    let mut unconfirmed = ObjectBatch::default();
    assert_same_root(
        index
            .project(project(), &mut unconfirmed, &mut Budget::hot())
            .unwrap(),
        &expected,
    );
    assert_eq!(
        unconfirmed.index_nodes.len(),
        1,
        "failure cannot install the index confirmation cache"
    );
    // Resume this exact frozen batch: the first atomic write really succeeded,
    // so it is checked once and reused; only the remaining object is written.
    batch.persist(&storage, &mut Budget::hot()).await.unwrap();
    assert_eq!(batch.objects, objects);
    assert_eq!((storage.reads.get(), storage.writes.get()), (1, 2));
    assert_eq!(
        storage.write_bytes.get(),
        objects.values().map(|b| b.len() as u64).sum::<u64>()
    );
    let mut confirmed = ObjectBatch::default();
    assert_same_root(
        index
            .project(project(), &mut confirmed, &mut Budget::hot())
            .unwrap(),
        &expected,
    );
    assert!(confirmed.objects.is_empty() && confirmed.index_nodes.is_empty());
}

macro_rules! async_case {
    ($name:ident, $body:expr) => {
        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn $name() {
            pollster::block_on($body);
        }
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen_test::wasm_bindgen_test]
        async fn $name() {
            $body.await;
        }
    };
}
async_case!(
    object_persist_missing_writes_without_body_readback,
    missing_case()
);
async_case!(
    object_persist_existing_checks_once_without_rewrite,
    existing_case()
);
async_case!(
    object_persist_same_length_corruption_is_not_overwritten,
    invalid_existing_case(0)
);
async_case!(
    object_persist_truncation_is_not_overwritten,
    invalid_existing_case(1)
);
async_case!(
    object_persist_directory_is_not_overwritten,
    invalid_existing_case(2)
);
async_case!(
    object_persist_lost_ack_resumes_original_batch_before_confirming_cache,
    lost_ack_case()
);
