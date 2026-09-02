#![cfg(target_arch = "wasm32")]

use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageError, StorageMutation, VirtualPath,
    WebHybridStorage, WebStorage, WebStorageTier,
};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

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

fn database_name() -> String {
    format!(
        "cell-storage-test-{}-{}",
        js_sys::Date::now(),
        js_sys::Math::random()
    )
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
