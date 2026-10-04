#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, path::Path};

fn inventory(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut result = BTreeMap::new();
    visit(root, root, &mut result);
    result
}
fn create(root: &Path) {
    pollster::block_on(async {
        let project = SequenceIdGenerator::new(88_740_000).generate();
        db::ProjectWorkspace::create(root, db::ProjectManifest::new(project, "Baseline")).unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root)
            .build()
            .unwrap();
        let state = ProjectResourceState::new(
            db::ResourceCatalog::new(project, "Baseline"),
            Default::default(),
        )
        .unwrap();
        drop(
            ProjectResourceSession::create_with_system_ids(
                storage,
                state,
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap(),
        );
    });
}
fn update_json(path: &Path, apply: impl FnOnce(&mut serde_json::Value)) {
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    apply(&mut value);
    std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}
fn damage_object(root: &Path, field: &str, apply: impl FnOnce(&mut serde_json::Value)) {
    let head_path = root.join(publication::PROJECT_HEAD_PATH);
    let mut head: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&head_path).unwrap()).unwrap();
    let hash: db::BlobId = serde_json::from_value(head[field].clone()).unwrap();
    let original = root.join(".cell/publication/objects").join(hash.hex());
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(original).unwrap()).unwrap();
    apply(&mut value);
    let bytes = serde_json::to_vec(&value).unwrap();
    let hash = db::BlobId::for_bytes(&bytes);
    std::fs::write(
        root.join(".cell/publication/objects").join(hash.hex()),
        bytes,
    )
    .unwrap();
    head[field] = serde_json::to_value(hash).unwrap();
    std::fs::write(head_path, serde_json::to_vec(&head).unwrap()).unwrap();
}
#[test]
fn new_project_publishes_current_head_directly_and_reopens_readonly_without_writes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Current.cell");
    create(&root);
    let head: publication::ProjectHead =
        serde_json::from_slice(&std::fs::read(root.join(publication::PROJECT_HEAD_PATH)).unwrap())
            .unwrap();
    assert_eq!(head.schema_version, 1);
    assert_eq!(head.format_generation, db::CELL_FORMAT_GENERATION);
    assert_eq!(head.generation, 0);
    assert!(!root.join(".cell/migrations").exists());
    assert!(!root.join(".cell/domain-migrations").exists());
    assert!(!root.join(".cell/session/resource-state.json").exists());
    let before = inventory(&root);
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert_eq!(session.revision().value(), 0);
    drop(session);
    assert_eq!(inventory(&root), before);
}
#[test]
fn old_or_mixed_format_is_rejected_before_a_writer_lease_or_recovery_writes() {
    for case in 0..8 {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Rejected.cell");
        create(&root);
        match case {
            0 => update_json(&root.join("project.json"), |v| {
                v.as_object_mut().unwrap().remove("format_generation");
            }),
            1 => update_json(&root.join("project.json"), |v| {
                v["format_generation"] = "old".into()
            }),
            2 => update_json(&root.join(publication::PROJECT_HEAD_PATH), |v| {
                v.as_object_mut().unwrap().remove("format_generation");
            }),
            3 => update_json(&root.join(publication::PROJECT_HEAD_PATH), |v| {
                v["schema_version"] = 16.into()
            }),
            4 => damage_object(&root, "catalog_hash", |v| {
                v.as_object_mut().unwrap().remove("format_generation");
            }),
            5 => damage_object(&root, "session_hash", |v| {
                v.as_object_mut().unwrap().remove("format_generation");
            }),
            6 => {
                let archive = root.join(".cell/publication/archive");
                let entry = std::fs::read_dir(&archive)
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                let journal = root
                    .join(".cell/publication/journal")
                    .join(entry.file_name().unwrap());
                std::fs::write(&journal, std::fs::read(&entry).unwrap()).unwrap();
                update_json(&journal, |v| {
                    v.as_object_mut().unwrap().remove("format_generation");
                });
            }
            7 => update_json(&root.join("project.json"), |v| {
                v["format_version"] = 2.into()
            }),
            _ => unreachable!(),
        }
        let before = inventory(&root);
        for mode in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
            assert!(
                pollster::block_on(DesktopProjectSession::open(&root, mode)).is_err(),
                "case {case}"
            );
            assert_eq!(inventory(&root), before, "case {case} mode {mode:?}");
            assert!(!root.join(".cell/session.lock").exists());
        }
    }
}
#[test]
fn old_recovery_magic_is_rejected_before_lease_write() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Recovery.cell");
    create(&root);
    let dir = root.join(".cell/recovery/old");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("segment.rec"), b"CELLREC1old").unwrap();
    let before = inventory(&root);
    assert!(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable
        ))
        .is_err()
    );
    assert_eq!(inventory(&root), before);
}
