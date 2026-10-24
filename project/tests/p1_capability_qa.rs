//! Independent Native lifecycle checks. All temporary projects use TMPDIR under /Volumes/App/codex.
#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, path::Path};
fn inventory(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                if !name.starts_with(".cell/session.lock") {
                    out.insert(name, std::fs::read(path).unwrap());
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, root, &mut out);
    out
}
fn create(root: &Path) {
    pollster::block_on(async {
        let project = SequenceIdGenerator::new(982_100_000).generate();
        db::ProjectWorkspace::create(root, db::ProjectManifest::new(project, "P1 capability QA"))
            .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root)
            .build()
            .unwrap();
        let state = ProjectResourceState::new(
            db::ResourceCatalog::new(project, "P1 capability QA"),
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
fn read_json(path: impl AsRef<Path>) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}
#[test]
fn explicit_migration_is_readonly_until_execute_preserves_head_parent_and_is_idempotent() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Migration.cell");
        create(&root);
        let cid = SequenceIdGenerator::new(982_200_000).generate();
        let before = inventory(&root);
        let old_head = before[publication::PROJECT_HEAD_PATH].clone();
        let plan = plan_desktop_format_migration(&root, cid).await.unwrap();
        assert_eq!(
            before,
            inventory(&root),
            "planning must not write lease/recovery or upgrade envelopes"
        );
        assert_eq!(
            query_desktop_format_migration(&root, cid).await.unwrap(),
            ProjectFormatMigrationState::NotStarted
        );
        let proof = execute_desktop_format_migration(&root, &plan)
            .await
            .unwrap();
        assert_eq!(proof.command_id, cid);
        let manifest = read_json(root.join("project.json"));
        let head = read_json(root.join(publication::PROJECT_HEAD_PATH));
        assert_eq!(manifest["format_version"], 2);
        assert_eq!(head["schema_version"], 2);
        assert_eq!(
            manifest["required_capabilities"],
            serde_json::json!(["cell.project.ui-author-delta.v1"])
        );
        assert_eq!(
            manifest["required_capabilities"],
            head["required_capabilities"]
        );
        let old: serde_json::Value = serde_json::from_slice(&old_head).unwrap();
        assert_eq!(
            head["generation"].as_u64().unwrap(),
            old["generation"].as_u64().unwrap() + 1
        );
        assert_eq!(
            head["parent_hash"],
            serde_json::to_value(db::BlobId::for_bytes(
                &serde_json::to_vec(
                    &serde_json::from_slice::<publication::ProjectHead>(&old_head).unwrap()
                )
                .unwrap()
            ))
            .unwrap()
        );
        let stable = inventory(&root);
        assert_eq!(
            execute_desktop_format_migration(&root, &plan)
                .await
                .unwrap(),
            proof
        );
        assert_eq!(
            stable,
            inventory(&root),
            "same exact operation only queries settled proof"
        );
        let opened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        drop(opened);
        assert_eq!(
            stable,
            inventory(&root),
            "new reader readonly reopen does not mutate migrated project"
        );
    });
}
#[test]
fn migration_rejects_source_drift_live_writer_unknown_capability_and_mismatched_envelope() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Migration.cell");
        create(&root);
        let cid = SequenceIdGenerator::new(982_300_000).generate();
        let plan = plan_desktop_format_migration(&root, cid).await.unwrap();
        let writer = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert!(
            execute_desktop_format_migration(&root, &plan)
                .await
                .is_err(),
            "live writer must be fenced by real lease"
        );
        drop(writer);
        let plan = plan_desktop_format_migration(&root, cid).await.unwrap();
        let file = root.join("extra-author.txt");
        std::fs::write(&file, b"external edit").unwrap();
        let before = inventory(&root);
        assert!(
            execute_desktop_format_migration(&root, &plan)
                .await
                .is_err()
        );
        assert_eq!(before, inventory(&root));
        std::fs::remove_file(file).unwrap();
        execute_desktop_format_migration(&root, &plan)
            .await
            .unwrap();
        for mode in 0..3 {
            let original = std::fs::read(root.join("project.json")).unwrap();
            let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
            match mode {
                0 => manifest["required_capabilities"] = serde_json::json!(["unknown.capability"]),
                1 => {
                    manifest
                        .as_object_mut()
                        .unwrap()
                        .remove("required_capabilities");
                }
                _ => manifest["format_version"] = 1.into(),
            }
            std::fs::write(
                root.join("project.json"),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
            let damaged = inventory(&root);
            assert!(
                DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
                    .await
                    .is_err(),
                "mode {mode}"
            );
            assert_eq!(
                damaged,
                inventory(&root),
                "reject before lease or recovery writes"
            );
            std::fs::write(root.join("project.json"), original).unwrap();
        }
    });
}

#[test]
#[ignore = "explicit isolated fixture migration for Native/Web acceptance; set CELL_P1_QA_MIGRATION_ROOT"]
fn p1_migrate_isolated_runtime_fixture() {
    let root = std::env::var("CELL_P1_QA_MIGRATION_ROOT").unwrap();
    assert!(root.starts_with("/Volumes/App/codex/cell-large-document-p1/"));
    pollster::block_on(async {
        let cid = SequenceIdGenerator::new(982_600_000).generate();
        let proposal = plan_desktop_format_migration(&root, cid).await.unwrap();
        let proof = execute_desktop_format_migration(&root, &proposal)
            .await
            .unwrap();
        println!("{}", serde_json::to_string_pretty(&proof).unwrap());
        let reader = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        drop(reader);
    });
}

#[test]
fn complete_proof_rejects_later_v1_pair_before_native_writer_lease() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Direction.cell");
        create(&root);
        let cid = SequenceIdGenerator::new(984_100_000).generate();
        let plan = plan_desktop_format_migration(&root, cid).await.unwrap();
        let proof = execute_desktop_format_migration(&root, &plan)
            .await
            .unwrap();
        for (file, version_key) in [
            ("project.json", "format_version"),
            (publication::PROJECT_HEAD_PATH, "schema_version"),
        ] {
            let mut value = read_json(root.join(file));
            value[version_key] = 1.into();
            value
                .as_object_mut()
                .unwrap()
                .remove("required_capabilities");
            std::fs::write(root.join(file), serde_json::to_vec(&value).unwrap()).unwrap();
        }
        let before = inventory(&root);
        assert!(
            DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
                .await
                .is_err()
        );
        assert_eq!(before, inventory(&root));
        assert_eq!(
            query_desktop_format_migration(&root, cid).await.unwrap(),
            ProjectFormatMigrationState::Settled(proof)
        );
        assert_eq!(before, inventory(&root));
    });
}
