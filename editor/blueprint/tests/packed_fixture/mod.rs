use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{BlobId, ProjectId};
use std::{collections::BTreeMap, fs, path::Path, sync::Arc};

pub(super) type Records = BTreeMap<BlobId, Arc<[u8]>>;

pub(super) fn pin(root: &Path) -> DesktopFsStorage {
    DesktopFsStorage::builder()
        .mount_read_only(StorageScheme::Project, root)
        .build()
        .unwrap()
}

pub(super) fn read(root: &Path, project: ProjectId, digest: BlobId, length: u64) -> Vec<u8> {
    pollster::block_on(cell_project::read_packed_object_for_test(
        &pin(root),
        project,
        digest,
        length,
    ))
    .unwrap()
}

pub(super) fn add(records: &mut Records, digest: BlobId, bytes: &[u8]) {
    assert_eq!(BlobId::for_bytes(bytes), digest);
    if let Some(original) = records.get(&digest) {
        assert_eq!(original.as_ref(), bytes);
    } else {
        records.insert(digest, Arc::from(bytes));
    }
}

pub(super) fn select(
    root: &Path,
    original_head: &[u8],
    changed_head: Vec<u8>,
    records: &Records,
) -> Vec<u8> {
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap();
    let index = pollster::block_on(cell_project::stage_packed_records_for_test(
        &storage,
        original_head,
        records,
    ))
    .unwrap();
    let original: serde_json::Value = serde_json::from_slice(original_head).unwrap();
    let updated: serde_json::Value = serde_json::from_slice(&changed_head).unwrap();
    assert_eq!(original["pack_index"], updated["pack_index"]);
    assert_ne!(original["pack_index"], serde_json::json!(index));
    let old_field = format!("\"pack_index\":{}", original["pack_index"]);
    let new_field = format!("\"pack_index\":{}", serde_json::to_string(&index).unwrap());
    let mut bytes = String::from_utf8(changed_head).unwrap();
    assert_eq!(bytes.matches(&old_field).count(), 1);
    let at = bytes.find(&old_field).unwrap();
    bytes.replace_range(at..at + old_field.len(), &new_field);
    let bytes = bytes.into_bytes();
    fs::write(root.join(".cell/HEAD.json"), &bytes).unwrap();
    bytes
}
