use super::*;
use cell_storage::{MemoryStorage, Storage};

fn object(bytes: impl Into<Arc<[u8]>>) -> (BlobId, Arc<[u8]>) {
    let bytes = bytes.into();
    (BlobId::for_bytes(&bytes), bytes)
}

#[test]
fn publishes_shared_segments_and_preserves_old_index_roots() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut budget = Budget::cold();
        let original: BTreeMap<_, _> = (0..100u16)
            .map(|n| object(n.to_le_bytes().to_vec()))
            .collect();
        let first = PreparedPack::build(&storage, None, &original, &BTreeMap::new(), &mut budget)
            .await
            .unwrap();
        assert_eq!(first.segments.len(), 1);
        assert!(first.pages.len() > 1);
        first.persist(&storage, &mut budget).await.unwrap();

        let (key, bytes) = object(b"new generation".as_slice());
        let (&existing, existing_bytes) = original.first_key_value().unwrap();
        let update = BTreeMap::from([(key, bytes.clone()), (existing, existing_bytes.clone())]);
        let second = PreparedPack::build(
            &storage,
            Some(first.root),
            &update,
            &BTreeMap::new(),
            &mut budget,
        )
        .await
        .unwrap();
        assert_ne!(first.root, second.root);
        assert_eq!(second.segments.len(), 1);
        assert_eq!(second.segments[0].members.len(), 1);
        assert!(second.pages.len() < first.pages.len());
        second.persist(&storage, &mut budget).await.unwrap();

        let cache = PageCache::default();
        let original_location = cache
            .locate(&storage, first.root, existing, &mut budget)
            .await
            .unwrap()
            .unwrap();
        let shared_location = cache
            .locate(&storage, second.root, existing, &mut budget)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(original_location, shared_location);
        assert!(
            cache
                .locate(&storage, first.root, key, &mut budget)
                .await
                .unwrap()
                .is_none()
        );
        let current = cache
            .locate(&storage, second.root, key, &mut budget)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            read_record(&storage, current, key, &OperationContext::default())
                .await
                .unwrap(),
            bytes.as_ref()
        );
        assert_eq!(
            read_record(
                &storage,
                shared_location,
                existing,
                &OperationContext::default()
            )
            .await
            .unwrap(),
            existing_bytes.as_ref()
        );
    });
}

#[test]
fn refuses_tampered_pages_and_wrong_record_identity() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut budget = Budget::cold();
        let (key_a, bytes_a) = object(b"alpha".as_slice());
        let (key_b, bytes_b) = object(b"beta".as_slice());
        let objects = BTreeMap::from([(key_a, bytes_a), (key_b, bytes_b)]);
        let pack = PreparedPack::build(&storage, None, &objects, &BTreeMap::new(), &mut budget)
            .await
            .unwrap();
        pack.persist(&storage, &mut budget).await.unwrap();
        let context = OperationContext::default();
        let cache = PageCache::default();
        let a = cache
            .locate(&storage, pack.root, key_a, &mut budget)
            .await
            .unwrap()
            .unwrap();
        let b = cache
            .locate(&storage, pack.root, key_b, &mut budget)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a.segment, b.segment);
        assert_ne!(a.offset, b.offset);
        assert!(read_record(&storage, a, key_b, &context).await.is_err());
        let page = page_path(pack.root).unwrap();
        let mut bytes = storage.read(&page, &context).unwrap();
        bytes[8] ^= 1;
        storage.write_atomic(&page, &bytes, &context).unwrap();
        assert!(
            PageCache::default()
                .locate(&storage, pack.root, key_a, &mut budget)
                .await
                .is_err()
        );
    });
}

#[test]
fn failed_unpublished_segment_write_allows_retry_with_the_same_root() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut budget = Budget::cold();
        let (old_digest, old) = object(b"accepted source".as_slice());
        let source = PreparedPack::build(
            &storage,
            None,
            &BTreeMap::from([(old_digest, old.clone())]),
            &BTreeMap::new(),
            &mut budget,
        )
        .await
        .unwrap();
        source.persist(&storage, &mut budget).await.unwrap();
        let next = PreparedPack::build(
            &storage,
            Some(source.root),
            &BTreeMap::from([object(b"next candidate".as_slice())]),
            &BTreeMap::new(),
            &mut budget,
        )
        .await
        .unwrap();
        storage.inject_next_write_failure();
        assert!(next.persist(&storage, &mut budget).await.is_err());
        let cache = PageCache::default();
        let loc = cache
            .locate(&storage, source.root, old_digest, &mut budget)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            read_record(&storage, loc, old_digest, &OperationContext::default())
                .await
                .unwrap(),
            old.as_ref()
        );
        assert!(storage.metadata(&page_path(next.root).unwrap()).is_err());
        next.persist(&storage, &mut budget).await.unwrap();
        assert!(
            cache
                .locate(&storage, next.root, old_digest, &mut budget)
                .await
                .unwrap()
                .is_some()
        );
    });
}

#[test]
fn sparse_segment_rewrite_preserves_both_roots_until_reclamation() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut budget = Budget::cold();
        let (live_id, live_body) = object(b"retained state".as_slice());
        let (dead_id, dead_body) = object(vec![42; 2048]);
        let source = PreparedPack::build(
            &storage,
            None,
            &BTreeMap::from([(live_id, live_body.clone()), (dead_id, dead_body)]),
            &BTreeMap::new(),
            &mut budget,
        )
        .await
        .unwrap();
        source.persist(&storage, &mut budget).await.unwrap();
        let inventory = inventory(&storage, source.root, 16, &mut budget)
            .await
            .unwrap();
        let original = inventory.entries[&live_id];
        let physical = BTreeMap::from([(original.segment, source.segments[0].len)]);
        let (compacted, live_segments, _) = PreparedPack::for_collection(
            &storage,
            &inventory,
            BTreeMap::from([(live_id, original)]),
            &physical,
            &mut budget,
        )
        .await
        .unwrap();
        assert_ne!(compacted.root, source.root);
        assert!(!live_segments.contains(&original.segment));
        storage.inject_next_write_failure();
        assert!(compacted.persist(&storage, &mut budget).await.is_err());
        let context = OperationContext::default();
        assert_eq!(
            read_record(&storage, original, live_id, &context)
                .await
                .unwrap(),
            live_body.as_ref()
        );
        assert!(
            storage
                .metadata(&page_path(compacted.root).unwrap())
                .is_err()
        );
        compacted.persist(&storage, &mut budget).await.unwrap();
        let cache = PageCache::default();
        let relocated = cache
            .locate(&storage, compacted.root, live_id, &mut budget)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(original.segment, relocated.segment);
        assert!(
            cache
                .locate(&storage, compacted.root, dead_id, &mut budget)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            cache
                .locate(&storage, source.root, dead_id, &mut budget)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            read_record(&storage, relocated, live_id, &context)
                .await
                .unwrap(),
            live_body.as_ref()
        );
    });
}

#[test]
fn target_range_does_not_read_unrelated_virtual_ten_or_twenty_gib() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let mut budget = Budget::cold();
        let (wanted, body) = object(b"target blueprint".as_slice());
        let physical = PreparedPack::build(
            &storage,
            None,
            &BTreeMap::from([(wanted, body.clone())]),
            &BTreeMap::new(),
            &mut budget,
        )
        .await
        .unwrap();
        physical.persist(&storage, &mut budget).await.unwrap();
        let target = PageCache::default()
            .locate(&storage, physical.root, wanted, &mut budget)
            .await
            .unwrap()
            .unwrap();
        for virtual_gib in [10u64, 20] {
            let mut entries = BTreeMap::from([(wanted, target)]);
            for marker in 0..2 * virtual_gib {
                let key = BlobId::for_bytes(&marker.to_le_bytes());
                entries.insert(
                    key,
                    Location {
                        segment: key,
                        length: 512 << 20,
                        offset: 0,
                        retention_flags: KEEP_OPAQUE,
                    },
                );
            }
            assert_eq!(
                entries
                    .values()
                    .map(|location| location.length)
                    .sum::<u64>()
                    - target.length,
                virtual_gib << 30
            );
            // The unrelated segment bodies deliberately do not exist in this
            // Storage Port fixture. Only the common target can be range-read.
            let page = Page::Leaf(entries).encode();
            let root = BlobId::for_bytes(&page);
            storage
                .write_atomic(
                    &page_path(root).unwrap(),
                    &page,
                    &OperationContext::default(),
                )
                .unwrap();
            let location = PageCache::default()
                .locate(&storage, root, wanted, &mut budget)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                read_record(
                    &storage,
                    location,
                    wanted,
                    &OperationContext::default().with_budget(target.length)
                )
                .await
                .unwrap(),
                body.as_ref()
            );
        }
    });
}
