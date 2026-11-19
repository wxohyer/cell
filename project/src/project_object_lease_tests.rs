use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use cell_storage::Storage;

use crate::{
    DesktopProjectOpenError, DesktopProjectSession, DesktopProjectStoreProvider, ProjectAccessMode,
    ProjectCreateRequest, ProjectLocator, ProjectSessionHandle, ProjectStoreErrorCode,
    ProjectStoreProvider,
};

use super::*;

const TEST_PROCESS: &str = "project_object_lease::tests::object_lease_child_process";
const TEST_MODE: &str = "CELL_PROJECT_OBJECT_LEASE_TEST_MODE";
const TEST_ROOT: &str = "CELL_PROJECT_OBJECT_LEASE_TEST_ROOT";

fn read_mount_identity(root: &Path) -> Option<DesktopProjectMountIdentity> {
    DesktopFsStorage::builder()
        .mount_read_only(StorageScheme::Project, root)
        .build()
        .unwrap()
        .project_mount_identity()
        .unwrap()
}

fn create() -> Option<(
    tempfile::TempDir,
    PathBuf,
    ProjectSessionHandle,
    DesktopProjectMountIdentity,
)> {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("Project.cell");
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(directory.path().join("state"));
    let writer = pollster::block_on(provider.create_project(ProjectCreateRequest {
        name: "Object Lease".into(),
        locator: Some(ProjectLocator::DesktopPath(root.clone())),
    }))
    .unwrap();
    let identity = match read_mount_identity(&root) {
        Some(identity) => identity,
        None if cfg!(target_os = "linux") => {
            eprintln!("test filesystem has no supported directory lock");
            return None;
        }
        None => panic!("test filesystem does not support directory locking"),
    };
    Some((directory, root, writer, identity))
}

#[test]
fn mount_guard_outlives_writer_and_old_read_only_view() {
    let Some((_directory, root, writer, identity)) = create() else {
        return;
    };
    let reader = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert!(matches!(
        ProjectObjectMaintenance::try_acquire(&root, &identity),
        Err(ProjectObjectLeaseError::Busy)
    ));
    drop(writer);
    assert!(!root.join(".cell/session.lock").exists());
    assert!(matches!(
        ProjectObjectMaintenance::try_acquire(&root, &identity),
        Err(ProjectObjectLeaseError::Busy)
    ));
    drop(reader);
    let mut maintenance = ProjectObjectMaintenance::try_acquire(&root, &identity).unwrap();
    let workspace = ProjectWorkspace::open(&root).unwrap();
    assert!(matches!(
        ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id),
        Err(ProjectLeaseError::Busy(_))
    ));
    // The inspection mount cannot be misused as an ordinary writable backend.
    assert!(matches!(
        maintenance
            .storage()
            .remove(&"project://.cell/HEAD.json".parse().unwrap()),
        Err(StorageError::ReadOnly(_))
    ));
    assert!(matches!(
        maintenance.remove_objects([&"project://.cell/HEAD.json".parse().unwrap()]),
        Err(ProjectObjectLeaseError::NonObject(_))
    ));
    drop(maintenance);
    assert!(!root.join(".cell/session.lock").exists());
    let legacy =
        ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id).unwrap();
    assert!(matches!(
        ProjectObjectMaintenance::try_acquire(&root, &identity),
        Err(ProjectObjectLeaseError::Busy)
    ));
    drop(legacy);
    assert!(ProjectObjectMaintenance::try_acquire(&root, &identity).is_ok());
}

#[test]
fn anchored_removal_refuses_symlinks_and_rebound_workspace() {
    use std::os::unix::fs::symlink;

    let Some((directory, root, writer, identity)) = create() else {
        return;
    };
    drop(writer);
    let mut maintenance = ProjectObjectMaintenance::try_acquire(&root, &identity).unwrap();
    let (bytes, path, native) = (0u32..)
        .map(|seed| {
            let bytes = seed.to_le_bytes();
            let path = crate::publication::resource_object_path(BlobId::for_bytes(&bytes)).unwrap();
            let native = root.join(path.path());
            (bytes, path, native)
        })
        .find(|(_, _, native)| !native.parent().unwrap().exists())
        .unwrap();
    let external = directory.path().join("external");
    fs::create_dir(&external).unwrap();
    let external_object = external.join(native.file_name().unwrap());
    fs::write(&external_object, bytes).unwrap();

    let shard = native.parent().unwrap();
    assert!(!shard.exists());
    maintenance.remove_objects([&path]).unwrap();
    symlink(&external, shard).unwrap();
    assert!(maintenance.remove_objects([&path]).is_err());
    assert_eq!(fs::read(&external_object).unwrap(), bytes);
    fs::remove_file(shard).unwrap();
    fs::create_dir(shard).unwrap();
    fs::write(&native, bytes).unwrap();
    maintenance.remove_objects([&path]).unwrap();
    assert!(!native.exists());
    maintenance.remove_objects([&path]).unwrap();

    fs::write(&native, bytes).unwrap();
    let moved = directory.path().join("Moved.cell");
    fs::rename(&root, &moved).unwrap();
    fs::create_dir_all(&shard).unwrap();
    fs::write(&native, bytes).unwrap();
    let replacement = read_mount_identity(&root).unwrap();
    assert!(!identity.same_mount(&replacement));
    assert!(matches!(
        ProjectObjectMaintenance::try_acquire(&root, &identity),
        Err(ProjectObjectLeaseError::Storage(StorageError::PathEscape(
            _
        )))
    ));
    assert!(!root.join(".cell/session.lock").exists());
    assert!(maintenance.remove_objects([&path]).is_err());
    assert_eq!(fs::read(&native).unwrap(), bytes);
    assert_eq!(fs::read(moved.join(path.path())).unwrap(), bytes);
    fs::remove_dir_all(&root).unwrap();
    // Restore the legitimate directory so the holder can retire its record.
    fs::rename(&moved, &root).unwrap();
}

struct ChildProcess(Child);

impl Drop for ChildProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn child(root: &Path, mode: &str) -> ChildProcess {
    ChildProcess(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST_PROCESS, "--ignored", "--nocapture"])
            .env(TEST_ROOT, root)
            .env(TEST_MODE, mode)
            .spawn()
            .unwrap(),
    )
}

fn ready_path(root: &Path) -> PathBuf {
    root.with_extension("ready")
}

fn await_child_ready(child: &mut ChildProcess, root: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready_path(root).exists() {
        assert!(Instant::now() < deadline, "child did not acquire its lease");
        assert!(child.0.try_wait().unwrap().is_none(), "lease child exited");
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::remove_file(ready_path(root)).unwrap();
}

#[test]
#[ignore = "spawned by the native object lease process test"]
fn object_lease_child_process() {
    let root: PathBuf = std::env::var_os(TEST_ROOT).unwrap().into();
    match std::env::var(TEST_MODE).unwrap().as_str() {
        "read" => {
            let _reader = pollster::block_on(DesktopProjectSession::open(
                &root,
                ProjectAccessMode::ReadOnly,
            ))
            .unwrap();
            fs::write(ready_path(&root), b"").unwrap();
            loop {
                std::thread::park();
            }
        }
        "exclusive" => {
            let identity = read_mount_identity(&root).unwrap();
            let _maintenance = ProjectObjectMaintenance::try_acquire(&root, &identity).unwrap();
            fs::write(ready_path(&root), b"").unwrap();
            loop {
                std::thread::park();
            }
        }
        "blocked" => {
            let provider = DesktopProjectStoreProvider::new();
            for mode in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
                assert!(matches!(
                    pollster::block_on(DesktopProjectSession::open(&root, mode)),
                    Err(DesktopProjectOpenError::Storage(StorageError::MountBusy(
                        StorageScheme::Project
                    )))
                ));
                let result = pollster::block_on(
                    provider.open_project(ProjectLocator::DesktopPath(root.clone()), mode),
                );
                assert!(
                    matches!(result, Err(error) if error.code() == ProjectStoreErrorCode::LeaseBusy)
                );
            }
        }
        _ => panic!("unknown test child mode"),
    }
}

#[test]
fn process_exit_releases_shared_and_exclusive_ownership() {
    let Some((_directory, root, writer, identity)) = create() else {
        return;
    };
    drop(writer);
    let mut reader = child(&root, "read");
    await_child_ready(&mut reader, &root);
    assert!(matches!(
        ProjectObjectMaintenance::try_acquire(&root, &identity),
        Err(ProjectObjectLeaseError::Busy)
    ));
    drop(reader);
    assert!(ProjectObjectMaintenance::try_acquire(&root, &identity).is_ok());

    let mut maintenance = child(&root, "exclusive");
    await_child_ready(&mut maintenance, &root);
    assert!(child(&root, "blocked").0.wait().unwrap().success());
    let lock = root.join(".cell/session.lock");
    let owner = fs::read(&lock).unwrap();
    drop(maintenance);
    assert_eq!(fs::read(&lock).unwrap(), owner);
    let resumed = ProjectObjectMaintenance::try_acquire(&root, &identity).unwrap();
    assert_ne!(fs::read(&lock).unwrap(), owner);
    let mut archived = fs::read_dir(root.join(".cell/journal/stale-leases")).unwrap();
    assert_eq!(
        fs::read(archived.next().unwrap().unwrap().path()).unwrap(),
        owner
    );
    assert!(archived.next().is_none());
    drop(resumed);
    assert!(!lock.exists());
}
