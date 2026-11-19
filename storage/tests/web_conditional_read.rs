#![cfg(target_arch = "wasm32")]

use cell_storage::{
    AsyncStorage, ByteRange, OperationContext, StorageError, StorageLimits, StorageMutation,
    VirtualPath, WebHybridStorage, WebStorage, WebStorageTier,
};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

fn path(value: &str) -> VirtualPath {
    value.parse().unwrap()
}
fn database_name() -> String {
    format!(
        "cell-conditional-read-{}-{}",
        js_sys::Date::now(),
        js_sys::Math::random()
    )
}

#[wasm_bindgen_test(async)]
async fn indexeddb_large_value_reads_only_the_requested_window_under_its_budget() {
    let database = database_name();
    let writer = WebStorage::open(&database).await.unwrap();
    let target = path("project://pages/part");
    let mut data = vec![0; 256 * 1024];
    let offset = data.len() - 5;
    data[offset..].copy_from_slice(b"abcde");
    writer
        .apply_batch_atomic_async(
            &[StorageMutation::Write {
                path: target.clone(),
                bytes: data,
            }],
            &OperationContext::default(),
        )
        .await
        .unwrap();
    let reader = WebStorage::open_with_limits(&database, StorageLimits { max_file_size: 8 })
        .await
        .unwrap();
    let context = OperationContext::default().with_budget(5);
    assert_eq!(
        reader
            .read_range_async(&target, ByteRange::new(offset as u64, 5), &context)
            .await
            .unwrap(),
        b"abcde"
    );
    assert!(matches!(
        reader
            .read_range_async(&target, ByteRange::new(offset as u64 + 1, 5), &context)
            .await,
        Err(StorageError::InvalidRange { .. })
    ));
}

#[wasm_bindgen_test(async)]
async fn conditional_indexeddb_read_preserves_bytes_and_metadata_rejections() {
    let database = database_name();
    let storage = WebStorage::open(&database).await.unwrap();
    let context = OperationContext::default().with_budget(4);
    let target = path("project://objects/aa/value.bin");
    storage
        .write_atomic_async(&target, b"old!", &context)
        .await
        .unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&target, 4, &context)
            .await
            .unwrap(),
        Some(b"old!".to_vec())
    );

    let rejected = OperationContext::default().with_budget(0);
    rejected.cancellation.cancel();
    assert_eq!(
        storage
            .read_if_length_matches_async(&target, 3, &rejected)
            .await
            .unwrap(),
        None
    );
    for directory in ["project://", "project://objects", "project://objects/aa"] {
        assert_eq!(
            storage
                .read_if_length_matches_async(&path(directory), 0, &rejected)
                .await
                .unwrap(),
            None
        );
    }
    assert_eq!(
        storage
            .read_if_length_matches_async(&path("project://missing"), 0, &context)
            .await,
        Err(StorageError::NotFound(path("project://missing")))
    );
    assert!(matches!(
        storage
            .read_if_length_matches_async(&path("package://value"), 0, &context)
            .await,
        Err(StorageError::Unmounted(_))
    ));

    // A second connection changes the authoritative bytes. No prior value or
    // same-length observation is retained by the conditional reader.
    let other = WebStorage::open(&database).await.unwrap();
    other
        .write_atomic_async(&target, b"new!", &context)
        .await
        .unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&target, 4, &context)
            .await
            .unwrap(),
        Some(b"new!".to_vec())
    );
    other
        .write_atomic_async(&target, b"", &context)
        .await
        .unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&target, 0, &context)
            .await
            .unwrap(),
        Some(Vec::new())
    );
}

#[wasm_bindgen_test(async)]
async fn conditional_indexeddb_read_preserves_cancellation_and_limits() {
    let database = database_name();
    let storage = WebStorage::open(&database).await.unwrap();
    let target = path("user://large.bin");
    let bytes = vec![0x5a; 1024 * 1024];
    let length = bytes.len() as u64;
    storage
        .write_atomic_async(&target, &bytes, &OperationContext::default())
        .await
        .unwrap();

    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();
    assert_eq!(
        storage
            .read_if_length_matches_async(&target, length, &cancelled)
            .await,
        Err(StorageError::Cancelled)
    );
    assert_eq!(
        storage
            .read_if_length_matches_async(
                &target,
                length,
                &OperationContext::default().with_budget(1024),
            )
            .await,
        Err(StorageError::BudgetExceeded {
            requested: length,
            budget: 1024
        })
    );
    let limited = WebStorage::open_with_limits(
        &database,
        StorageLimits {
            max_file_size: 1024,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        limited
            .read_if_length_matches_async(&target, length, &OperationContext::default())
            .await,
        Err(StorageError::SizeLimitExceeded {
            requested: length,
            limit: 1024
        })
    );
    assert_eq!(
        limited
            .read_if_length_matches_async(&target, 1, &cancelled)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        storage
            .read_if_length_matches_async(
                &target,
                length,
                &OperationContext::default().with_budget(length),
            )
            .await
            .unwrap(),
        Some(bytes)
    );
}

#[wasm_bindgen_test(async)]
async fn conditional_hybrid_read_preserves_authority_and_stamp_fallback() {
    let database = database_name();
    let storage = WebHybridStorage::open(&database).await.unwrap();
    assert_eq!(storage.tier(), WebStorageTier::IndexedDbWithOpfsContent);
    let indexed = WebStorage::open(&database).await.unwrap();
    let context = OperationContext::default();
    let content = path("project://Content/conditional.bin");
    let object = path("project://.cell/objects/aa/conditional.bin");
    let stamp = path("project://.cell/opfs-mirror/Content/conditional.bin.stamp");
    storage
        .apply_batch_atomic_async(
            &[
                StorageMutation::Write {
                    path: content.clone(),
                    bytes: b"old!".to_vec(),
                },
                StorageMutation::Write {
                    path: object.clone(),
                    bytes: b"cas!".to_vec(),
                },
            ],
            &context,
        )
        .await
        .unwrap();
    for (target, bytes) in [(&content, b"old!"), (&object, b"cas!")] {
        assert_eq!(
            storage
                .read_if_length_matches_async(target, 4, &context)
                .await
                .unwrap(),
            Some(bytes.to_vec())
        );
        assert_eq!(
            storage
                .read_if_length_matches_async(target, 3, &context)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            storage
                .read_if_length_matches_async(
                    target,
                    4,
                    &OperationContext::default().with_budget(3),
                )
                .await,
            Err(StorageError::BudgetExceeded {
                requested: 4,
                budget: 3
            })
        );
        let cancelled = OperationContext::default();
        cancelled.cancellation.cancel();
        assert_eq!(
            storage
                .read_if_length_matches_async(target, 4, &cancelled)
                .await,
            Err(StorageError::Cancelled)
        );
    }
    indexed
        .write_atomic_async(&object, b"new!", &context)
        .await
        .unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&object, 4, &context)
            .await
            .unwrap(),
        Some(b"new!".to_vec())
    );

    // Change authoritative content and stamp in one IDB transaction without
    // updating the old OPFS mirror. A mismatching stamp must force fresh IDB.
    assert_ne!(
        indexed.read_async(&stamp, &context).await.unwrap(),
        vec![0; 16]
    );
    indexed
        .apply_batch_atomic_async(
            &[
                StorageMutation::Write {
                    path: content.clone(),
                    bytes: b"new!".to_vec(),
                },
                StorageMutation::Write {
                    path: stamp.clone(),
                    bytes: vec![0; 16],
                },
            ],
            &context,
        )
        .await
        .unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&content, 4, &context)
            .await
            .unwrap(),
        Some(b"new!".to_vec())
    );
    indexed.remove_async(&stamp).await.unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&content, 4, &context)
            .await
            .unwrap(),
        Some(b"new!".to_vec())
    );
    // Stale OPFS bytes cannot stand in for an absent authoritative object.
    indexed.remove_async(&content).await.unwrap();
    assert_eq!(
        storage
            .read_if_length_matches_async(&content, 4, &context)
            .await,
        Err(StorageError::NotFound(content))
    );
}
