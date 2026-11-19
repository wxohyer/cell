//! Formal Native Save and dirty WAL reopened in a different process.
#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use db::AssetPath;
use serde_json::Value;
use std::{path::Path, process::Command};

const SAVED: &str = "Saved pack folder";
const DIRTY: &str = "Dirty pack folder";
const REOPEN_ENV: &str = "CELL_TEST_PACKED_REOPEN_ROOT";

fn head(root: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(root.join(".cell/HEAD.json")).unwrap()).unwrap()
}

fn reopen_child(root: &Path) {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "packed_reopen_child", "--ignored", "--nocapture"])
        .env(REOPEN_ENV, root)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
}

async fn accepted_folder(session: &DesktopProjectSession, name: &str) {
    let result = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: session.manifest().project_id,
                },
                name: name.into(),
            },
            "exercise packed publication".into(),
            session.revision(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
}

#[test]
fn packed_native_saved_and_wal_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Generations.cell");
    let (dirty_head, orphan) = pollster::block_on(async {
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("host"));
        drop(
            provider
                .create_project(ProjectCreateRequest {
                    name: "Packed Native test".into(),
                    locator: Some(ProjectLocator::DesktopPath(root.clone())),
                })
                .await
                .unwrap(),
        );
        let writer = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let initial = head(&root);
        assert!(initial["pack_index"].is_string());
        let abandoned = b"unpublished segment fixture";
        let name = db::BlobId::for_bytes(abandoned).hex();
        let orphan = root.join(".cell/segments").join(&name[..2]).join(name);
        std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
        std::fs::write(&orphan, abandoned).unwrap();
        accepted_folder(&writer, SAVED).await;
        let cursor = writer.edit_cursor().unwrap();
        let saved = writer
            .save_all_session_edits_with_history(
                SystemIdGenerator.generate(),
                "save at pack boundary".into(),
                writer.revision(),
                cursor,
                ProjectSessionSaveHistory::Preserve,
            )
            .await
            .unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, cursor);
        let saved_head = head(&root);
        assert_ne!(initial["pack_index"], saved_head["pack_index"]);
        accepted_folder(&writer, DIRTY).await;
        let through = writer.edit_cursor().unwrap().seq;
        assert_eq!(writer.flush_session_recovery().await.unwrap(), through);
        let dirty_head = head(&root);
        assert_ne!(saved_head["pack_index"], dirty_head["pack_index"]);
        assert_eq!(
            dirty_head["root_view"]["last_sequence"].as_u64(),
            saved_head["root_view"]["last_sequence"]
                .as_u64()
                .map(|saved| saved + 1),
        );
        assert!(!dirty_head["root_view"]["wal_tip"].is_null());
        let reader = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        drop(writer);
        reopen_child(&root);
        assert_eq!(head(&root), dirty_head);
        assert!(orphan.exists(), "the active reader excludes collection");
        drop(reader);
        (dirty_head, orphan)
    });
    finish_idle_project_object_collection();
    assert!(
        !orphan.exists(),
        "collection reclaimed the abandoned segment"
    );
    let compacted_head = head(&root);
    assert_ne!(compacted_head["pack_index"], dirty_head["pack_index"]);
    assert_eq!(compacted_head["root_view"], dirty_head["root_view"]);
    reopen_child(&root);
}

#[test]
#[ignore = "spawned by the Native packed reopen regression"]
fn packed_reopen_child() {
    let root = std::env::var_os(REOPEN_ENV).expect("original Native project root");
    pollster::block_on(async {
        let reader = DesktopProjectSession::open(Path::new(&root), ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        for (source, dirty) in [
            (ProjectFoldersSource::SelectedSaved, false),
            (ProjectFoldersSource::Author, true),
        ] {
            let folders = reader
                .query_project_folders_source(ProjectFoldersSourceQuery {
                    project: reader.manifest().project_id,
                    expected_revision: reader.revision(),
                    expected_cursor: reader.edit_cursor().unwrap(),
                    source,
                })
                .await
                .unwrap();
            assert!(folders.folders.contains(&AssetPath::new(SAVED).unwrap()));
            assert_eq!(
                folders.folders.contains(&AssetPath::new(DIRTY).unwrap()),
                dirty
            );
        }
        assert_eq!(reader.history_state().undo_len, 2);
    });
}
