#![cfg(target_arch = "wasm32")]

use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageError, StorageMutation, VirtualPath,
    WebHybridStorage, WebStorage, WebStorageTier,
};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn parent_confirmation_preserves_absence_across_indexeddb_and_hybrid_reopen() {
    let database = database_name();
    let path: VirtualPath = "project://.cell/publication/journal/receipt.json"
        .parse()
        .unwrap();
    let storage = WebStorage::open(&database).await.unwrap();
    storage
        .write_atomic_async(&path, b"receipt", &OperationContext::default())
        .await
        .unwrap();
    storage.remove_async(&path).await.unwrap();
    storage.flush_parent_async(&path).await.unwrap();
    assert!(matches!(
        storage.metadata_async(&path).await,
        Err(StorageError::NotFound(_))
    ));
    let reopened = WebHybridStorage::open(&database).await.unwrap();
    reopened.flush_parent_async(&path).await.unwrap();
    assert!(matches!(
        reopened.metadata_async(&path).await,
        Err(StorageError::NotFound(_))
    ));
    assert!(matches!(
        reopened
            .flush_parent_async(&VirtualPath::root(cell_storage::StorageScheme::Project))
            .await,
        Err(StorageError::IsDirectory(_))
    ));
}

fn path(value: &str) -> VirtualPath {
    value.parse().unwrap()
}

#[wasm_bindgen_test(async)]
async fn hybrid_backend_keeps_indexeddb_authoritative_and_uses_opfs_for_content() {
    let database = database_name();
    let storage = WebHybridStorage::open(&database).await.unwrap();
    assert_eq!(storage.tier(), WebStorageTier::IndexedDbWithOpfsContent);
    let context = OperationContext::default();
    let content = path("project://Content/Scenes/Main.scene");
    let metadata = path("project://.cell/session.json");
    storage
        .apply_batch_atomic_async(
            &[
                StorageMutation::Write {
                    path: content.clone(),
                    bytes: b"0123456789".to_vec(),
                },
                StorageMutation::Write {
                    path: metadata.clone(),
                    bytes: b"metadata".to_vec(),
                },
            ],
            &context,
        )
        .await
        .unwrap();

    assert_eq!(
        storage.read_async(&content, &context).await.unwrap(),
        b"0123456789"
    );
    assert_eq!(
        storage
            .read_range_async(&content, ByteRange::new(3, 4), &context)
            .await
            .unwrap(),
        b"3456"
    );

    let indexed_db = WebStorage::open(&database).await.unwrap();
    assert_eq!(
        indexed_db.read_async(&content, &context).await.unwrap(),
        b"0123456789"
    );
    assert_eq!(
        indexed_db.read_async(&metadata, &context).await.unwrap(),
        b"metadata"
    );

    let reopened = WebHybridStorage::open(&database).await.unwrap();
    assert_eq!(
        reopened.read_async(&content, &context).await.unwrap(),
        b"0123456789"
    );
}

#[wasm_bindgen_test(async)]
async fn identity_moves_validate_the_source_without_deleting_it() {
    async fn check<S: AsyncStorage>(storage: &S) {
        let ctx = OperationContext::default();
        for name in ["project://Content/a.bin", "project://.cell/a.bin"] {
            let file = path(name);
            assert!(matches!(
                storage.move_path_async(&file, &file, &ctx).await,
                Err(StorageError::NotFound(_))
            ));
            storage.write_atomic_async(&file, b"safe", &ctx).await.unwrap();
            let small = OperationContext::default().with_budget(1);
            assert!(matches!(
                storage.move_path_async(&file, &file, &small).await,
                Err(StorageError::BudgetExceeded { .. })
            ));
            storage.move_path_async(&file, &file, &ctx).await.unwrap();
            assert_eq!(storage.read_async(&file, &ctx).await.unwrap(), b"safe");
        }
    }
    check(&WebStorage::open(&database_name()).await.unwrap()).await;
    let name = database_name();
    check(&WebHybridStorage::open(&name).await.unwrap()).await;
    let reopened = WebStorage::open(&name).await.unwrap();
    assert_eq!(
        reopened
            .read_async(&path("project://Content/a.bin"), &OperationContext::default())
            .await
            .unwrap(),
        b"safe"
    );
}

fn database_name() -> String {
    format!(
        "cell-storage-test-{}-{}",
        js_sys::Date::now(),
        js_sys::Math::random()
    )
}

#[wasm_bindgen_test(async)]
async fn directory_listing_stays_within_scheme_and_component_prefix() {
    let storage = WebStorage::open(&database_name()).await.unwrap();
    let context = OperationContext::default();
    for value in [
        "project://Content/first.bin",
        "project://Content/nested/second.bin",
        "project://Content2/other.bin",
        "project://Other/file.bin",
        "user://Content/user.bin",
    ] {
        storage
            .write_atomic_async(&path(value), value.as_bytes(), &context)
            .await
            .unwrap();
    }
    let content = storage
        .list_async(&path("project://Content"))
        .await
        .unwrap();
    assert_eq!(content.len(), 2);
    assert!(
        content
            .iter()
            .any(|item| item.path == path("project://Content/first.bin") && !item.is_directory)
    );
    assert!(
        content
            .iter()
            .any(|item| item.path == path("project://Content/nested") && item.is_directory)
    );
    let project = storage.list_async(&path("project://")).await.unwrap();
    assert_eq!(project.len(), 3);
    assert!(
        project
            .iter()
            .all(|item| item.path.scheme() == cell_storage::StorageScheme::Project)
    );
    assert!(matches!(
        storage.list_async(&path("project://Missing")).await,
        Err(StorageError::NotFound(_))
    ));
}

#[wasm_bindgen_test(async)]
async fn indexed_db_backend_persists_and_matches_core_contract() {
    let database = database_name();
    let storage = WebStorage::open(&database).await.unwrap();
    let context = OperationContext::default();
    let source = path("project://assets/source.bin");
    storage
        .write_atomic_async(&source, b"012345", &context)
        .await
        .unwrap();
    assert_eq!(
        storage.read_async(&source, &context).await.unwrap(),
        b"012345"
    );
    assert_eq!(
        storage
            .read_range_async(&source, ByteRange::new(2, 3), &context)
            .await
            .unwrap(),
        b"234"
    );
    assert_eq!(
        storage
            .list_async(&path("project://assets"))
            .await
            .unwrap()
            .len(),
        1
    );

    let reopened = WebStorage::open(&database).await.unwrap();
    assert_eq!(
        reopened.read_async(&source, &context).await.unwrap(),
        b"012345"
    );

    let moved = path("project://moved.bin");
    reopened
        .move_path_async(&source, &moved, &context)
        .await
        .unwrap();
    assert!(matches!(
        reopened.read_async(&source, &context).await,
        Err(StorageError::NotFound(_))
    ));
    reopened.remove_async(&moved).await.unwrap();
}

#[wasm_bindgen_test(async)]
async fn indexed_db_backend_honors_cancellation_and_budget() {
    let storage = WebStorage::open(&database_name()).await.unwrap();
    let path = path("user://settings.bin");
    storage
        .write_atomic_async(&path, b"settings", &OperationContext::default())
        .await
        .unwrap();

    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();
    assert_eq!(
        storage.read_async(&path, &cancelled).await,
        Err(StorageError::Cancelled)
    );
    assert!(matches!(
        storage
            .read_async(&path, &OperationContext::default().with_budget(2))
            .await,
        Err(StorageError::BudgetExceeded { .. })
    ));
}

#[wasm_bindgen_test(async)]
async fn indexed_db_batch_writes_and_removes_in_one_transaction() {
    let storage = WebStorage::open(&database_name()).await.unwrap();
    let first = path("project://batch/first.bin");
    let second = path("project://batch/second.bin");
    storage
        .write_atomic_async(&second, b"remove-me", &OperationContext::default())
        .await
        .unwrap();
    storage
        .apply_batch_atomic_async(
            &[
                StorageMutation::Write {
                    path: first.clone(),
                    bytes: b"first".to_vec(),
                },
                StorageMutation::Remove {
                    path: second.clone(),
                },
            ],
            &OperationContext::default(),
        )
        .await
        .unwrap();

    assert_eq!(
        storage
            .read_async(&first, &OperationContext::default())
            .await
            .unwrap(),
        b"first"
    );
    assert!(matches!(
        storage
            .read_async(&second, &OperationContext::default())
            .await,
        Err(StorageError::NotFound(_))
    ));
}

#[wasm_bindgen_test(async)]
async fn bounded_reads_and_metadata_work_for_both_web_backends() {
    let indexed = WebStorage::open(&database_name()).await.unwrap();
    let hybrid = WebHybridStorage::open(&database_name()).await.unwrap();
    for storage in [&indexed as &dyn AsyncStorage, &hybrid as &dyn AsyncStorage] {
        let context = OperationContext::default();
        let small = path("project://Content/one.bin");
        let large = path("project://Content/nested/large.bin");
        storage
            .write_atomic_async(&small, b"012345", &context)
            .await
            .unwrap();
        storage
            .write_atomic_async(&large, &vec![3; 1024 * 1024], &context)
            .await
            .unwrap();
        assert_eq!(storage.metadata_async(&small).await.unwrap().len, 6);
        let directory = path("project://Content");
        assert!(
            storage
                .metadata_async(&directory)
                .await
                .unwrap()
                .is_directory
        );
        let children = storage.list_async(&directory).await.unwrap();
        assert_eq!(children.len(), 2);
        assert!(
            children
                .iter()
                .any(|entry| entry.path == small && entry.len == 6 && !entry.is_directory)
        );
        assert!(
            children
                .iter()
                .any(|entry| entry.path == path("project://Content/nested") && entry.is_directory)
        );
        assert!(matches!(
            storage
                .read_async(&small, &context.clone().with_budget(2))
                .await,
            Err(StorageError::BudgetExceeded { .. })
        ));
        assert_eq!(
            storage
                .read_range_async(
                    &small,
                    ByteRange::new(2, 2),
                    &context.clone().with_budget(2)
                )
                .await
                .unwrap(),
            b"23"
        );
        assert_eq!(
            storage
                .read_range_async(
                    &large,
                    ByteRange::new(500_000, 2),
                    &context.clone().with_budget(2)
                )
                .await
                .unwrap(),
            [3, 3]
        );
        assert!(matches!(
            storage
                .read_range_async(&small, ByteRange::new(5, 2), &context)
                .await,
            Err(StorageError::InvalidRange { .. })
        ));
        assert!(matches!(
            storage.metadata_async(&path("project://missing")).await,
            Err(StorageError::NotFound(_))
        ));
    }
}
