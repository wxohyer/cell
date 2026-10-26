use crate::object_codec::{MAX_OBJECT_BYTES, decode, encode};
use db::BlobId;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn publisher_bounded_read_uses_logical_length() {
    pollster::block_on(async {
        let publisher =
            crate::publication::ProjectPublisher::new(cell_storage::MemoryStorage::default());
        let bytes = vec![b'x'; 100_000];
        let hash = publisher.store_object(&bytes).await.unwrap();
        let context = cell_storage::OperationContext::default().with_budget(bytes.len() as u64);
        assert_eq!(
            publisher
                .object_bounded(hash, bytes.len() as u64, &context)
                .await
                .unwrap(),
            bytes
        );
        assert!(
            publisher
                .object_bounded(hash, 99_999, &context)
                .await
                .is_err()
        );
        assert!(
            publisher
                .object_bounded(hash, 100_001, &context)
                .await
                .is_err()
        );
        assert!(
            publisher
                .object_bounded(hash, 100_000, &context.with_budget(99_999))
                .await
                .is_err()
        );
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn existing_object_declared_size_cannot_bypass_store_budget() {
    use cell_storage::{OperationContext, Storage};
    pollster::block_on(async {
        let publisher =
            crate::publication::ProjectPublisher::new(cell_storage::MemoryStorage::default());
        let logical = vec![b'x'; 8192];
        let hash = BlobId::for_bytes(&logical);
        let path = format!(
            "project://.cell/publication/objects/{}",
            hash.to_string().strip_prefix("blob:").unwrap()
        )
        .parse()
        .unwrap();
        let mut forged = encode(&logical).unwrap();
        forged[8..16].copy_from_slice(&MAX_OBJECT_BYTES.to_le_bytes());
        publisher
            .storage()
            .write_atomic(&path, &forged, &OperationContext::default())
            .unwrap();
        assert!(
            publisher
                .store_object_bounded(&logical, &OperationContext::default().with_budget(8192))
                .await
                .is_err()
        );
        assert_eq!(
            publisher
                .storage()
                .read(&path, &OperationContext::default())
                .unwrap(),
            forged
        );
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn compaction_guard_and_atomic_write_failure_preserve_head_and_logical_objects() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{OperationContext, Storage};
    use std::sync::atomic::Ordering;
    pollster::block_on(async {
        let publisher =
            crate::publication::ProjectPublisher::new(crate::test_support::CrashStorage::default());
        let mut ids = SequenceIdGenerator::default();
        let bytes = vec![b'x'; 100_000];
        let prepared = publisher
            .prepare(ids.generate(), None, 0, &bytes, &bytes, &[])
            .await
            .unwrap();
        let head = publisher.publish(prepared).await.unwrap();
        let hash = BlobId::for_bytes(&bytes);
        let path = format!(
            "project://.cell/publication/objects/{}",
            hash.to_string().strip_prefix("blob:").unwrap()
        )
        .parse()
        .unwrap();
        publisher
            .storage()
            .inner
            .write_atomic(&path, &bytes, &OperationContext::default())
            .unwrap();
        let before_writes = publisher.storage().writes.load(Ordering::SeqCst);
        let denied = || {
            Err(crate::ProjectCommitError::InvalidPlan(
                "writer cancelled".into(),
            ))
        };
        assert!(publisher.compact_objects(&head, denied).await.is_err());
        assert_eq!(
            publisher.storage().writes.load(Ordering::SeqCst),
            before_writes
        );
        publisher
            .storage()
            .fail_at
            .store(before_writes + 1, Ordering::SeqCst);
        assert!(publisher.compact_objects(&head, || Ok(())).await.is_err());
        assert_eq!(publisher.head().await.unwrap(), Some(head.clone()));
        assert_eq!(publisher.object(hash).await.unwrap(), bytes);
        publisher.storage().fail_at.store(0, Ordering::SeqCst);
        let report = publisher.compact_objects(&head, || Ok(())).await.unwrap();
        assert!(report.rewritten_objects > 0);
        assert_eq!(publisher.head().await.unwrap(), Some(head));
        assert_eq!(publisher.object(hash).await.unwrap(), bytes);
    });
}

#[test]
fn legacy_raw_and_marker_prefixed_raw_remain_readable() {
    for bytes in [
        b"legacy JSON".to_vec(),
        b"CELLOBZ1raw legacy content".to_vec(),
    ] {
        let hash = BlobId::for_bytes(&bytes);
        assert_eq!(
            decode(bytes.clone(), hash, bytes.len() as u64).unwrap(),
            bytes
        );
        assert!(decode(bytes.clone(), hash, bytes.len() as u64 - 1).is_err());
    }
}

#[test]
fn compressed_budget_counts_logical_bytes_and_rejects_wrong_digest() {
    let bytes = vec![b'x'; 100_000];
    let hash = BlobId::for_bytes(&bytes);
    let encoded = encode(&bytes).unwrap();
    assert!(encoded.len() < bytes.len());
    assert_eq!(
        decode(encoded.clone(), hash, bytes.len() as u64).unwrap(),
        bytes
    );
    assert!(decode(encoded.clone(), hash, bytes.len() as u64 - 1).is_err());
    assert!(decode(encoded, BlobId::for_bytes(b"wrong"), MAX_OBJECT_BYTES).is_err());
}

#[test]
fn corrupt_headers_truncation_and_trailing_data_are_rejected() {
    let bytes = vec![b'x'; 100_000];
    let hash = BlobId::for_bytes(&bytes);
    let encoded = encode(&bytes).unwrap();
    for length in [0, 7, 8, 15, 16, encoded.len() - 1] {
        assert!(
            decode(encoded[..length].to_vec(), hash, MAX_OBJECT_BYTES).is_err(),
            "length {length}"
        );
    }
    let mut tail = encoded.clone();
    tail.extend_from_slice(b"trailing garbage");
    assert!(decode(tail, hash, MAX_OBJECT_BYTES).is_err());
    for length in [
        0,
        bytes.len() as u64 - 1,
        bytes.len() as u64 + 1,
        MAX_OBJECT_BYTES + 1,
        u64::MAX,
    ] {
        let mut invalid = encoded.clone();
        invalid[8..16].copy_from_slice(&length.to_le_bytes());
        assert!(
            decode(invalid, hash, MAX_OBJECT_BYTES).is_err(),
            "declared {length}"
        );
    }
    let mut invalid = encoded;
    invalid[0] ^= 1;
    assert!(decode(invalid, hash, MAX_OBJECT_BYTES).is_err());
}
