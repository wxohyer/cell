use std::fs;
use std::process::{Child, Command};
use std::thread;
use std::time::Instant;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{OperationContext, Storage, VirtualPath};
use db::AssetPath;

use super::*;
use crate::reference_format::Head;
use crate::{
    DesktopProjectSession, DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand,
    ProjectCommandStatus, ProjectCreateRequest, ProjectEntryRef, ProjectFoldersSource,
    ProjectFoldersSourceQuery, ProjectLocator, ProjectSessionCommandPort, ProjectSessionEditStatus,
    ProjectSessionQueryPort, ProjectSessionSaveHistory, ProjectStoreProvider,
    finish_idle_project_object_collection,
};

const CHILD_TEST: &str = "open::post_save_gc::tests::run_scheduler_case";
const CASE: &str = "CELL_POST_SAVE_GC_SCHEDULER_TEST_CASE";
const SAVED: &str = "Saved folder";
const WAL: &str = "Recovered folder";

struct TestChild(Child);

impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_in_child(case: &str) {
    // The shutdown hook drains this process's worker registry. Isolate the
    // regression from unrelated projects that other tests may have open.
    let mut child = TestChild(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", CHILD_TEST, "--ignored", "--nocapture"])
            .env(CASE, case)
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success(), "scheduler process failed in {case}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "scheduler process hung in {case}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn save_and_idle_drain_respect_reader_and_retry_on_writable_reopen() {
    run_in_child("busy-reopen");
}

#[test]
fn writable_reopen_waits_for_local_collector_mount_release() {
    run_in_child("mount-handoff");
}

#[test]
fn save_drains_after_readers_close_and_keeps_newer_recovery_wal() {
    run_in_child("newer-wal");
}

fn open(root: &Path, mode: ProjectAccessMode) -> DesktopProjectSession {
    pollster::block_on(DesktopProjectSession::open(root, mode)).unwrap()
}

fn accepted(session: &DesktopProjectSession, command: ProjectCommand) {
    let cursor = session.edit_cursor().unwrap();
    let result = pollster::block_on(session.accept_session_edit(
        SystemIdGenerator.generate(),
        command,
        "object collection fixture edit".into(),
        session.revision(),
        cursor,
    ))
    .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.to.seq, cursor.seq + 1);
}

fn create_folder(session: &DesktopProjectSession, name: &str) {
    accepted(
        session,
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: name.into(),
        },
    );
}

fn folder(session: &DesktopProjectSession, name: &str, source: ProjectFoldersSource) -> bool {
    let view = pollster::block_on(session.query_project_folders_source(
        ProjectFoldersSourceQuery {
            project: session.manifest().project_id,
            expected_revision: session.revision(),
            expected_cursor: session.edit_cursor().unwrap(),
            source,
        },
    ))
    .unwrap();
    view.folders.contains(&AssetPath::new(name).unwrap())
}

fn place_orphan(storage: &DesktopFsStorage, writer: &DesktopProjectSession) -> PathBuf {
    let bytes = b"abandoned unpublished segment";
    let digest = BlobId::for_bytes(bytes).hex();
    let path = VirtualPath::new(
        StorageScheme::Project,
        format!(".cell/segments/{}/{}", &digest[..2], digest),
    )
    .unwrap();
    storage
        .write_atomic(&path, bytes, &OperationContext::default())
        .unwrap();
    writer.root().join(path.path())
}

fn head_bytes(root: &Path) -> Vec<u8> {
    fs::read(root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap()
}

fn scheduled_worker(root: &Path) -> Arc<Worker> {
    workers().lock().unwrap().get(root).unwrap().clone()
}

// Replay the exclusive phase with the real mount and writer held until the
// opener observes contention. No sleeps or assumptions about GC duration.
fn reopen_during_collection(root: &Path, worker: &Arc<Worker>) -> DesktopProjectSession {
    let request = worker.state.lock().unwrap().latest.clone();
    let access = exclusive_access(root, &request, worker).unwrap().unwrap();
    assert!(
        workers()
            .lock()
            .unwrap()
            .insert(root.to_owned(), worker.clone())
            .is_none()
    );
    let path = root.to_owned();
    let opener = thread::spawn(move || open(&path, ProjectAccessMode::Writable));
    // Only the fixture and registry own this retired worker until open_mount
    // pins it to wait for the handoff.
    let deadline = Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(worker) < 3 {
        assert!(!opener.is_finished(), "open returned before mount release");
        assert!(Instant::now() < deadline, "open did not reach the handoff");
        thread::yield_now();
    }
    drop(access);
    let session = opener.join().unwrap();
    workers().lock().unwrap().remove(root);
    session
}

#[test]
#[ignore = "run by the isolated post-save collection tests"]
fn run_scheduler_case() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("Collection.cell");
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(directory.path().join("state"));
    drop(
        pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Collection".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .unwrap(),
    );
    let root = root.canonicalize().unwrap();
    let writer = open(&root, ProjectAccessMode::Writable);
    let reader = open(&root, ProjectAccessMode::ReadOnly);
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, &root)
        .build()
        .unwrap();
    if storage.project_mount_identity().unwrap().is_none() {
        assert!(
            cfg!(target_os = "linux"),
            "the test needs a supported local filesystem"
        );
        eprintln!("test filesystem has no supported directory lock");
        return;
    }
    let orphan = place_orphan(&storage, &writer);
    drop(storage);

    create_folder(&writer, SAVED);
    let cursor = writer.edit_cursor().unwrap();
    let saved = pollster::block_on(writer.save_all_session_edits_with_history(
        SystemIdGenerator.generate(),
        "object collection fixture save".into(),
        writer.revision(),
        cursor,
        ProjectSessionSaveHistory::Preserve,
    ))
    .unwrap();
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{saved:?}"
    );
    assert_eq!(saved.saved_through, cursor);
    let saved_bytes = head_bytes(&root);
    let saved_head: Head = serde_json::from_slice(&saved_bytes).unwrap();
    assert!(saved_head.supports_object_collection());
    let worker = scheduled_worker(&root);
    assert_eq!(
        worker.state.lock().unwrap().latest.head,
        BlobId::for_bytes(&saved_bytes)
    );
    assert!(orphan.is_file());
    assert!(
        !reader
            .current_explorer_snapshot()
            .entries
            .iter()
            .any(|entry| entry.display_name == SAVED)
    );

    let has_newer_wal = match case.as_str() {
        "busy-reopen" | "mount-handoff" => {
            drop(writer);
            finish_idle_project_object_collection();
            assert!(orphan.is_file());
            assert!(!workers().lock().unwrap().contains_key(&root));
            drop(reader);

            let reopened = if case == "mount-handoff" {
                reopen_during_collection(&root, &worker)
            } else {
                open(&root, ProjectAccessMode::Writable)
            };
            assert!(!workers().lock().unwrap().contains_key(&root));
            assert!(folder(
                &reopened,
                SAVED,
                ProjectFoldersSource::SelectedSaved
            ));
            drop(reopened);
            false
        }
        "newer-wal" => {
            create_folder(&writer, WAL);
            let cursor = writer.edit_cursor().unwrap();
            assert_eq!(
                pollster::block_on(writer.flush_session_recovery()).unwrap(),
                cursor.seq
            );
            let flushed: Head = serde_json::from_slice(&head_bytes(&root)).unwrap();
            assert!(flushed.storage_generation > saved_head.storage_generation);
            assert!(flushed.root_view.last_sequence > flushed.root_view.covered_sequence);
            assert_eq!(
                worker.state.lock().unwrap().latest.generation,
                saved_head.storage_generation
            );
            assert!(orphan.is_file());
            drop(writer);
            drop(reader);
            true
        }
        _ => panic!("unexpected scheduler case {case}"),
    };

    let before_collection = head_bytes(&root);
    finish_idle_project_object_collection();
    assert!(
        !orphan.exists(),
        "the eligible object survived an idle drain"
    );
    let before: Head = serde_json::from_slice(&before_collection).unwrap();
    let after: Head = serde_json::from_slice(&head_bytes(&root)).unwrap();
    assert_eq!(before.root_view, after.root_view);
    assert_eq!(before.pending_plan, after.pending_plan);
    assert!(after.storage_generation >= before.storage_generation);

    let cold = open(&root, ProjectAccessMode::Writable);
    assert_eq!(
        cold.history_state().undo_len,
        if has_newer_wal { 2 } else { 1 }
    );
    assert!(folder(&cold, SAVED, ProjectFoldersSource::Author));
    assert!(folder(&cold, SAVED, ProjectFoldersSource::SelectedSaved));
    assert_eq!(
        folder(&cold, WAL, ProjectFoldersSource::Author),
        has_newer_wal
    );
    assert!(!folder(&cold, WAL, ProjectFoldersSource::SelectedSaved));
    accepted(&cold, ProjectCommand::Undo);
    assert_eq!(
        folder(&cold, SAVED, ProjectFoldersSource::Author),
        has_newer_wal
    );
    assert!(!folder(&cold, WAL, ProjectFoldersSource::Author));
    assert!(cold.history_state().can_redo);
    let undone_cursor = cold.edit_cursor().unwrap();
    assert_eq!(
        pollster::block_on(cold.flush_session_recovery()).unwrap(),
        undone_cursor.seq
    );
    drop(cold);
    finish_idle_project_object_collection();
    let cold_undo = open(&root, ProjectAccessMode::ReadOnly);
    assert_eq!(cold_undo.edit_cursor().unwrap(), undone_cursor);
    assert!(cold_undo.history_state().can_redo);
    assert!(folder(
        &cold_undo,
        SAVED,
        ProjectFoldersSource::SelectedSaved
    ));
}
