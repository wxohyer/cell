use super::pages::*;
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::MemoryStorage;
use db::AssetRevisionId;

fn ids() -> (ProjectId, AssetId, AssetId, AssetRevisionId) {
    let mut generator = SequenceIdGenerator::new(0xCD02);
    (
        generator.generate(),
        generator.generate(),
        generator.generate(),
        generator.generate(),
    )
}

struct SegmentFixture {
    id: BlobId,
    bytes: Vec<u8>,
}

impl SegmentFixture {
    fn new(name: &[u8]) -> Self {
        Self {
            id: BlobId::for_bytes(name),
            bytes: Vec::new(),
        }
    }

    fn append(&mut self, bytes: &[u8]) -> DocumentStorageRecordRef {
        let framed = segment::encode_frame(bytes).unwrap();
        let offset = self.bytes.len() as u64;
        self.bytes.extend_from_slice(&framed);
        DocumentStorageRecordRef {
            segment: self.id,
            offset,
            length: u32::try_from(framed.len()).unwrap(),
            digest: BlobId::for_bytes(bytes),
        }
    }

    fn install(self, storage: &MemoryStorage) {
        storage
            .insert_read_only(segment_path(self.id).unwrap(), self.bytes)
            .unwrap();
    }

    fn document(
        &mut self,
        project: ProjectId,
        asset: AssetId,
        author_revision: u64,
    ) -> DocumentDirectoryEntry {
        let metadata = self.append(b"opaque metadata");
        let first_page = self.append(b"opaque first content page");
        let root = self.append(
            &DocumentRootPage {
                asset,
                author_revision,
                first_page,
            }
            .encode(project)
            .unwrap(),
        );
        DocumentDirectoryEntry {
            asset,
            author_revision,
            saved_revision: None,
            metadata,
            root,
        }
    }
}

fn store_page(
    segment: &mut SegmentFixture,
    project: ProjectId,
    page: DocumentDirectoryPage,
) -> DocumentStorageRecordRef {
    segment.append(&page.encode(project).unwrap())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn document_directory_split_retains_saved_rows_and_paginates_by_asset() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(0x427);
        let project = ids.generate();
        let publisher = crate::publication::ProjectPublisher::new(MemoryStorage::default());
        let context = OperationContext::default();
        let mut existing_segment = SegmentFixture::new(b"existing directory");
        let mut existing = (0..DIRECTORY_MAX_ITEMS)
            .map(|_| {
                let mut row = existing_segment.document(project, ids.generate(), 1);
                row.saved_revision = Some(ids.generate());
                row
            })
            .collect::<Vec<_>>();
        existing.sort_unstable_by_key(|row| row.asset);
        let saved = store_page(
            &mut existing_segment,
            project,
            DocumentDirectoryPage::Leaf(existing.clone()),
        );
        existing_segment.install(publisher.storage());
        let mut new_segment = SegmentFixture::new(b"new asset");
        let mut new = new_segment.document(project, ids.generate(), 1);
        new.saved_revision = Some(ids.generate());
        new_segment.install(publisher.storage());

        let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
        let mut changed_segment = segment::DocumentSegment::new(project, ids.generate(), 0);
        let mut budget = DocumentStorageReadBudget::new(256 << 10, 24);
        let author = reader
            .insert_directory_entry(saved, new, &mut changed_segment, &mut budget)
            .await
            .unwrap();
        changed_segment.stage(&publisher, &context).await.unwrap();
        assert_eq!(
            reader
                .changed_author_entries(author, saved, &mut budget)
                .await
                .unwrap()
                .changed,
            vec![(new, None)]
        );
        let source = DocumentDirectorySource::Author(author);
        let first = reader
            .directory_entries(source, None, 32, &mut budget)
            .await
            .unwrap();
        let rest = reader
            .directory_entries(source, first.last().map(|row| row.asset), 64, &mut budget)
            .await
            .unwrap();
        let index = existing.partition_point(|row| row.asset < new.asset);
        existing.insert(index, new);
        assert_eq!(first.into_iter().chain(rest).collect::<Vec<_>>(), existing);
    });
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn document_storage_empty_directory_golden_page() {
    let project = "project:00000000-0000-4000-8000-000000000001"
        .parse()
        .unwrap();
    let bytes = DocumentDirectoryPage::Leaf(Vec::new())
        .encode(project)
        .unwrap();
    assert_eq!(
        bytes,
        b"CDP3\x01\x01\0\0\0\0\0\0\x40\0\x80\0\0\0\0\0\0\x01\0\0\0"
    );
    assert_eq!(
        DocumentDirectoryPage::decode(project, &bytes).unwrap(),
        DocumentDirectoryPage::Leaf(Vec::new())
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn document_storage_codec_rejects_noncanonical_or_unbounded_pages() {
    let (project, one, two, _) = ids();
    let mut data = SegmentFixture::new(b"documents");
    let first = data.document(project, one, 4);
    let second = data.document(project, two, 7);
    let valid = DocumentDirectoryPage::Leaf(vec![first, second])
        .encode(project)
        .unwrap();
    let mut wrong_magic = valid.clone();
    wrong_magic[0] = b'P';
    let mut wrong_version = valid.clone();
    wrong_version[4] += 1;
    let mut wrong_role = valid.clone();
    wrong_role[5] = 2;
    let mut too_high = valid.clone();
    too_high[22] = u8::MAX;
    let mut too_many = valid.clone();
    too_many[23..25].copy_from_slice(&u16::MAX.to_le_bytes());
    let mut nil_asset = valid.clone();
    nil_asset[25..41].fill(0);
    let mut unordered = valid.clone();
    unordered[25..41].copy_from_slice(&two.to_bytes());
    let mut trailing = valid.clone();
    trailing.push(0);
    for invalid in [
        wrong_magic,
        wrong_version,
        wrong_role,
        too_high,
        too_many,
        nil_asset,
        unordered,
        trailing,
    ] {
        assert_eq!(
            DocumentDirectoryPage::decode(project, &invalid)
                .unwrap_err()
                .code,
            ProjectErrorCode::RecoveryRequired
        );
    }
    for length in 0..valid.len() {
        assert!(DocumentDirectoryPage::decode(project, &valid[..length]).is_err());
    }
    assert!(DocumentDirectoryPage::decode(ProjectId::from_raw(one.into_raw()), &valid).is_err());
    let invalid_entry = DocumentDirectoryEntry {
        root: DocumentStorageRecordRef {
            offset: u64::MAX,
            ..first.root
        },
        ..first
    };
    assert!(
        DocumentDirectoryPage::Leaf(vec![invalid_entry])
            .encode(project)
            .is_err()
    );
    let child = DocumentDirectoryChild {
        first: one,
        last: two,
        page: first.root,
    };
    assert!(
        DocumentDirectoryPage::Branch {
            height: 1,
            children: vec![child, child]
        }
        .encode(project)
        .is_err()
    );
    assert!(
        DocumentDirectoryPage::Branch {
            height: 1,
            children: vec![DocumentDirectoryChild {
                first: two,
                last: one,
                ..child
            }]
        }
        .encode(project)
        .is_err()
    );
}

async fn point_lookup_and_saved() {
    let storage = MemoryStorage::default();
    let (project, one, two, saved_revision) = ids();
    let mut data = SegmentFixture::new(b"document data");
    let latest_entry = data.document(project, one, 7);
    let saved_entry = DocumentDirectoryEntry {
        saved_revision: Some(saved_revision),
        ..data.document(project, one, 4)
    };
    let mut pages = SegmentFixture::new(b"directory index");
    let unrelated = SegmentFixture::new(b"unopened documents").append(b"unread range");
    let author_leaf = store_page(
        &mut pages,
        project,
        DocumentDirectoryPage::Leaf(vec![latest_entry]),
    );
    let author_root = store_page(
        &mut pages,
        project,
        DocumentDirectoryPage::Branch {
            height: 1,
            children: vec![
                DocumentDirectoryChild {
                    first: one,
                    last: one,
                    page: author_leaf,
                },
                DocumentDirectoryChild {
                    first: two,
                    last: two,
                    page: unrelated,
                },
            ],
        },
    );
    let saved_root = store_page(
        &mut pages,
        project,
        DocumentDirectoryPage::Leaf(vec![saved_entry]),
    );
    let read_bytes = u64::from(author_root.length + author_leaf.length + latest_entry.root.length);
    let context = OperationContext::default().with_budget(read_bytes);
    // A full read of either segment would exceed the entire operation budget.
    pages.bytes.extend([0xd1; 1024]);
    data.bytes.extend([0xd2; 1024]);
    pages.install(&storage);
    data.install(&storage);

    let reader = DocumentStorageReader::new(&storage, project, &context);
    let mut budget = DocumentStorageReadBudget::new(read_bytes, 3);
    let current = reader
        .lookup(
            DocumentDirectorySource::Author(author_root),
            one,
            &mut budget,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(current, latest_entry);
    assert_eq!(
        reader
            .read_document_root(current, &mut budget)
            .await
            .unwrap()
            .author_revision,
        7
    );
    assert_eq!(
        budget.usage(),
        DocumentStorageReadUsage {
            requested_bytes: read_bytes,
            range_attempts: 3
        }
    );

    let mut budget = DocumentStorageReadBudget::new(read_bytes, 3);
    let saved = reader
        .lookup(DocumentDirectorySource::Saved(saved_root), one, &mut budget)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.saved_revision, Some(saved_revision));
    assert_eq!(
        reader
            .read_document_root(saved, &mut budget)
            .await
            .unwrap()
            .author_revision,
        4
    );

    let mut budget = DocumentStorageReadBudget::new(read_bytes, 3);
    let error = reader
        .lookup(
            DocumentDirectorySource::Author(author_root),
            two,
            &mut budget,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ProjectErrorCode::RecoveryRequired);
    assert_eq!(budget.usage().range_attempts, 2);
    assert_eq!(
        budget.usage().requested_bytes,
        u64::from(author_root.length + unrelated.length)
    );

    let mut budget = DocumentStorageReadBudget::new(read_bytes, 1);
    assert_eq!(
        reader
            .lookup(DocumentDirectorySource::Saved(saved_root), two, &mut budget)
            .await
            .unwrap(),
        None
    );
    assert_eq!(budget.usage().range_attempts, 1);
}

async fn reject_wrong_bindings_and_tampering() {
    let storage = MemoryStorage::default();
    let (project, one, two, _) = ids();
    let mut data = SegmentFixture::new(b"data");
    let entry = data.document(project, one, 3);
    let leaf = store_page(&mut data, project, DocumentDirectoryPage::Leaf(vec![entry]));
    let wrong_fence = store_page(
        &mut data,
        project,
        DocumentDirectoryPage::Branch {
            height: 1,
            children: vec![DocumentDirectoryChild {
                first: one,
                last: two,
                page: leaf,
            }],
        },
    );
    let wrong_depth = store_page(
        &mut data,
        project,
        DocumentDirectoryPage::Branch {
            height: 2,
            children: vec![DocumentDirectoryChild {
                first: one,
                last: one,
                page: leaf,
            }],
        },
    );
    let damaged = data.append(b"detect modification");
    data.bytes[damaged.offset as usize] ^= 1;
    data.install(&storage);

    let context = OperationContext::default();
    let reader = DocumentStorageReader::new(&storage, project, &context);
    let mut budget = DocumentStorageReadBudget::new(8_192, 16);
    for root in [wrong_fence, wrong_depth] {
        assert_eq!(
            reader
                .lookup(DocumentDirectorySource::Author(root), one, &mut budget)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RecoveryRequired
        );
    }
    assert_eq!(
        reader
            .lookup(DocumentDirectorySource::Saved(leaf), one, &mut budget)
            .await
            .unwrap_err()
            .code,
        ProjectErrorCode::RecoveryRequired
    );
    for wrongly_bound in [
        DocumentDirectoryEntry {
            asset: two,
            ..entry
        },
        DocumentDirectoryEntry {
            author_revision: 4,
            ..entry
        },
        DocumentDirectoryEntry {
            root: leaf,
            ..entry
        },
    ] {
        assert_eq!(
            reader
                .read_document_root(wrongly_bound, &mut budget)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RecoveryRequired
        );
    }
    assert_eq!(
        reader
            .read_record(damaged, DOCUMENT_PAGE_MAX_BYTES, &mut budget)
            .await
            .unwrap_err()
            .code,
        ProjectErrorCode::RecoveryRequired
    );
}

async fn cumulative_admission() {
    let storage = MemoryStorage::default();
    let (project, _, _, _) = ids();
    let mut data = SegmentFixture::new(b"admission");
    let record = data.append(b"one");
    data.append(b"another");
    data.install(&storage);
    let context = OperationContext::default().with_budget(5);
    let reader = DocumentStorageReader::new(&storage, project, &context);
    let mut budget = DocumentStorageReadBudget::new(8, 3);
    assert_eq!(
        reader.read_record(record, 3, &mut budget).await.unwrap(),
        b"one"
    );
    assert_eq!(
        reader
            .read_record(record, 3, &mut budget)
            .await
            .unwrap_err()
            .code,
        ProjectErrorCode::BudgetExceeded
    );
    assert_eq!(
        reader
            .read_record(record, 2, &mut budget)
            .await
            .unwrap_err()
            .code,
        ProjectErrorCode::RecoveryRequired
    );
    assert_eq!(
        reader
            .read_record(
                DocumentStorageRecordRef {
                    offset: u64::MAX,
                    ..record
                },
                3,
                &mut budget
            )
            .await
            .unwrap_err()
            .code,
        ProjectErrorCode::RecoveryRequired
    );
    assert_eq!(
        budget.usage(),
        DocumentStorageReadUsage {
            requested_bytes: 4,
            range_attempts: 1
        }
    );
    context.cancellation.cancel();
    assert_eq!(
        reader
            .read_record(record, 3, &mut budget)
            .await
            .unwrap_err()
            .code,
        ProjectErrorCode::Cancelled
    );
    assert_eq!(budget.usage().range_attempts, 1);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn document_storage_bounded_point_lookup() {
    pollster::block_on(point_lookup_and_saved());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn document_storage_rejects_bad_child_and_root_bindings() {
    pollster::block_on(reject_wrong_bindings_and_tampering());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn document_storage_caps_read_attempts_and_bytes() {
    pollster::block_on(cumulative_admission());
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn document_storage_bounded_lookup_and_validation() {
    point_lookup_and_saved().await;
    reject_wrong_bindings_and_tampering().await;
    cumulative_admission().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn changing_one_document_preserves_the_old_root_and_unopened_sibling() {
    pollster::block_on(async {
        let (project, asset, other, _) = ids();
        use cell_storage::{DesktopFsStorage, Storage};
        let directory = tempfile::tempdir().unwrap();
        let open = || {
            DesktopFsStorage::builder()
                .mount(StorageScheme::Project, directory.path())
                .build()
                .unwrap()
        };
        let publisher = crate::publication::ProjectPublisher::new(open());
        let context = OperationContext::default();
        let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
        let mut initial = SegmentFixture::new(b"initial");
        let before = initial.document(project, asset, 3);
        let leaf = store_page(
            &mut initial,
            project,
            DocumentDirectoryPage::Leaf(vec![before]),
        );
        let unrelated = DocumentDirectoryChild {
            first: other,
            last: other,
            page: SegmentFixture::new(b"unopened").append(b"absent"),
        };
        let root = store_page(
            &mut initial,
            project,
            DocumentDirectoryPage::Branch {
                height: 1,
                children: vec![
                    DocumentDirectoryChild {
                        first: asset,
                        last: asset,
                        page: leaf,
                    },
                    unrelated,
                ],
            },
        );
        publisher
            .storage()
            .write_atomic(&segment_path(initial.id).unwrap(), &initial.bytes, &context)
            .unwrap();
        let mut segment =
            segment::DocumentSegment::new(project, SequenceIdGenerator::new(9).generate(), 0);
        let new_content = segment.append_page(b"edited").unwrap();
        let new_root = DocumentRootPage {
            asset,
            author_revision: 4,
            first_page: new_content,
        };
        let after = DocumentDirectoryEntry {
            author_revision: 4,
            root: segment
                .append_page(&new_root.encode(project).unwrap())
                .unwrap(),
            ..before
        };
        let mut budget = DocumentStorageReadBudget::new(u64::from(root.length + leaf.length), 2);
        let updated = reader
            .replace_author_entry(root, before, after, &mut segment, &mut budget)
            .await
            .unwrap();
        segment.stage(&publisher, &context).await.unwrap();
        assert_eq!(budget.usage().range_attempts, 2);
        let reopened = open();
        let reader = DocumentStorageReader::new(&reopened, project, &context);
        let mut verify = DocumentStorageReadBudget::new(1 << 20, 8);
        for (directory, expected) in [(root, before), (updated, after)] {
            assert_eq!(
                reader
                    .lookup(
                        DocumentDirectorySource::Author(directory),
                        asset,
                        &mut verify
                    )
                    .await
                    .unwrap(),
                Some(expected)
            );
        }
        let bytes = reader
            .read_record(updated, DOCUMENT_PAGE_MAX_BYTES, &mut verify)
            .await
            .unwrap();
        let DocumentDirectoryPage::Branch { children, .. } =
            DocumentDirectoryPage::decode(project, &bytes).unwrap()
        else {
            panic!("directory lost unaffected branch");
        };
        assert_eq!(children[1], unrelated);
        assert_eq!(
            reader.read_document_root(after, &mut verify).await.unwrap(),
            new_root
        );
    });
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn document_storage_v3_frames_compress_and_coalesce_contiguous_range_reads() {
    pollster::block_on(async {
        let storage = MemoryStorage::default();
        let (project, _, _, _) = ids();
        let command = SequenceIdGenerator::new(0xCD03).generate();
        let context = OperationContext::default();
        let mut seg = segment::DocumentSegment::new(project, command, 1);

        let compressible = b"{\"node\":\"cylinder\",\"stroke\":4,\"active\":true}\n".repeat(120);
        let tiny_raw = b"short raw record".to_vec();
        let high_entropy = (0..16u32)
            .flat_map(|i| *BlobId::for_bytes(&i.to_le_bytes()).as_bytes())
            .collect::<Vec<_>>();

        let r1 = seg.append_page(&compressible).unwrap();
        let r2 = seg.append_page(&tiny_raw).unwrap();
        let r3 = seg.append_page(&high_entropy).unwrap();
        assert!(
            (r1.length as usize) < compressible.len() / 4,
            "structured payload should deflate cleanly"
        );
        assert_eq!(r2.length as usize, tiny_raw.len() + 1);
        assert_eq!(r3.length as usize, high_entropy.len() + 1);
        assert_eq!(r1.offset + u64::from(r1.length), r2.offset);
        assert_eq!(r2.offset + u64::from(r2.length), r3.offset);

        let publisher = crate::publication::ProjectPublisher::new(storage);
        seg.stage(&publisher, &context).await.unwrap();
        let reader = DocumentStorageReader::new(publisher.storage(), project, &context);
        let mut budget = DocumentStorageReadBudget::new(64 << 10, 1);
        let decoded = reader
            .read_records(&[r1, r2, r3], DOCUMENT_PAGE_MAX_BYTES, &mut budget)
            .await
            .unwrap();
        assert_eq!(budget.usage().range_attempts, 1);
        assert_eq!(decoded[0], compressible);
        assert_eq!(decoded[1], tiny_raw);
        assert_eq!(decoded[2], high_entropy);
    });
}

#[cfg(not(target_arch = "wasm32"))]
mod mirror_revalidation {
    use super::*;
    use cell_storage::{StorageCapabilities, StorageFuture, StorageMetadata, StorageMutation};
    use std::cell::Cell;

    struct Replica {
        authority: MemoryStorage,
        mirror: Vec<u8>,
        quarantined: Cell<bool>,
        authoritative_reads: Cell<u32>,
    }

    impl AsyncStorage for Replica {
        fn capabilities_async(
            &self,
            scheme: StorageScheme,
        ) -> StorageFuture<'_, StorageCapabilities> {
            self.authority.capabilities_async(scheme)
        }

        fn read_async<'a>(
            &'a self,
            path: &'a VirtualPath,
            context: &'a OperationContext,
        ) -> StorageFuture<'a, Vec<u8>> {
            self.authority.read_async(path, context)
        }

        fn read_range_async<'a>(
            &'a self,
            path: &'a VirtualPath,
            range: ByteRange,
            context: &'a OperationContext,
        ) -> StorageFuture<'a, Vec<u8>> {
            self.authority.read_range_async(path, range, context)
        }

        fn read_range_candidate_async<'a>(
            &'a self,
            path: &'a VirtualPath,
            range: ByteRange,
            context: &'a OperationContext,
        ) -> StorageFuture<'a, StorageRangeCandidate> {
            Box::pin(async move {
                if self.quarantined.get() {
                    self.read_range_authoritative_async(path, range, context)
                        .await
                        .map(StorageRangeCandidate::Authoritative)
                } else {
                    let end = (range.offset + range.length) as usize;
                    Ok(StorageRangeCandidate::Mirror(
                        self.mirror[range.offset as usize..end].to_vec(),
                    ))
                }
            })
        }

        fn reject_range_mirror(&self, _: &VirtualPath) {
            self.quarantined.set(true);
        }

        fn read_range_authoritative_async<'a>(
            &'a self,
            path: &'a VirtualPath,
            range: ByteRange,
            context: &'a OperationContext,
        ) -> StorageFuture<'a, Vec<u8>> {
            self.authoritative_reads
                .set(self.authoritative_reads.get() + 1);
            self.authority.read_range_async(path, range, context)
        }

        fn metadata_async<'a>(
            &'a self,
            path: &'a VirtualPath,
        ) -> StorageFuture<'a, StorageMetadata> {
            self.authority.metadata_async(path)
        }
        fn list_async<'a>(
            &'a self,
            path: &'a VirtualPath,
        ) -> StorageFuture<'a, Vec<StorageMetadata>> {
            self.authority.list_async(path)
        }
        fn write_atomic_async<'a>(
            &'a self,
            _: &'a VirtualPath,
            _: &'a [u8],
            _: &'a OperationContext,
        ) -> StorageFuture<'a, ()> {
            unsupported()
        }
        fn apply_batch_atomic_async<'a>(
            &'a self,
            _: &'a [StorageMutation],
            _: &'a OperationContext,
        ) -> StorageFuture<'a, ()> {
            unsupported()
        }
        fn copy_async<'a>(
            &'a self,
            _: &'a VirtualPath,
            _: &'a VirtualPath,
            _: &'a OperationContext,
        ) -> StorageFuture<'a, ()> {
            unsupported()
        }
        fn move_path_async<'a>(
            &'a self,
            _: &'a VirtualPath,
            _: &'a VirtualPath,
            _: &'a OperationContext,
        ) -> StorageFuture<'a, ()> {
            unsupported()
        }
        fn remove_async<'a>(&'a self, _: &'a VirtualPath) -> StorageFuture<'a, ()> {
            unsupported()
        }
        fn flush_async(&self, _: StorageScheme) -> StorageFuture<'_, ()> {
            unsupported()
        }
    }

    fn unsupported() -> StorageFuture<'static, ()> {
        Box::pin(async { Err(StorageError::Unsupported("read-only mirror fixture")) })
    }

    fn fixture(
        corrupt_authority: bool,
    ) -> (Replica, DocumentStorageRecordRef, DocumentStorageRecordRef) {
        let mut segment = SegmentFixture::new(b"mirror fixture");
        let first = segment.append(b"frame one");
        let second = segment.append(b"frame two");
        let mut mirror = segment.bytes.clone();
        *mirror.last_mut().unwrap() ^= 0x20;
        if corrupt_authority {
            segment.bytes[1] ^= 0x20;
        }
        let authority = MemoryStorage::default();
        segment.install(&authority);
        (
            Replica {
                authority,
                mirror,
                quarantined: Cell::new(false),
                authoritative_reads: Cell::new(0),
            },
            first,
            second,
        )
    }

    #[test]
    fn document_storage_revalidates_the_entire_coalesced_range_against_the_authority() {
        pollster::block_on(async {
            let (storage, first, second) = fixture(false);
            let (project, _, _, _) = ids();
            let context = OperationContext::default();
            let reader = DocumentStorageReader::new(&storage, project, &context);
            let both = u64::from(first.length + second.length);
            let mut budget = DocumentStorageReadBudget::new(both * 2, 2);
            assert_eq!(
                reader
                    .read_records(&[second, first], DOCUMENT_PAGE_MAX_BYTES, &mut budget)
                    .await
                    .unwrap(),
                vec![b"frame two".to_vec(), b"frame one".to_vec()]
            );
            assert!(storage.quarantined.get());
            assert_eq!(storage.authoritative_reads.get(), 1);
            assert_eq!(budget.usage().requested_bytes, both * 2);
            assert_eq!(budget.usage().range_attempts, 2);
        });
    }

    #[test]
    fn document_storage_never_recovers_from_corrupt_authority_or_exceeds_the_retry_budget() {
        pollster::block_on(async {
            let (storage, first, second) = fixture(true);
            let (project, _, _, _) = ids();
            let context = OperationContext::default();
            let reader = DocumentStorageReader::new(&storage, project, &context);
            let mut budget = DocumentStorageReadBudget::new(100, 1);
            assert_eq!(
                reader
                    .read_record(second, DOCUMENT_PAGE_MAX_BYTES, &mut budget)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::BudgetExceeded
            );
            assert!(storage.quarantined.get());
            assert_eq!(storage.authoritative_reads.get(), 0);
            let mut budget = DocumentStorageReadBudget::new(100, 2);
            assert_eq!(
                reader
                    .read_record(first, DOCUMENT_PAGE_MAX_BYTES, &mut budget)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::RecoveryRequired
            );
            assert_eq!(storage.authoritative_reads.get(), 1);
        });
    }
}
