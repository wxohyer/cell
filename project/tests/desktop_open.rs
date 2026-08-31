#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectOpenError, DesktopProjectSession, DesktopProjectSessionRegistry,
    ProjectAccessMode, ProjectEntryRef, ProjectEntryState,
};
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};

fn project_fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Demo.cell");
    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let workspace = ProjectWorkspace::create(&root, ProjectManifest::new(project, "Demo")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let mut repository = pollster::block_on(ResourceRepository::create(
        storage,
        SequenceIdGenerator::default(),
        "Demo",
    ))
    .unwrap();
    assert_eq!(repository.catalog().project_id, project);
    pollster::block_on(repository.create_asset(
        AssetKind::Blueprint,
        AssetPath::new("Blueprints/Player.blueprint").unwrap(),
        "Player",
    ))
    .unwrap();
    (temporary, root)
}

#[test]
fn opens_metadata_only_and_projects_a_read_only_tree() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();

    assert_eq!(session.manifest().name, "Demo");
    assert_eq!(
        session.snapshot().entries,
        session.explorer_snapshot().entries
    );
    assert!(session.explorer_snapshot().entries.iter().any(|entry| {
        matches!(entry.key, ProjectEntryRef::Asset { .. })
            && entry.state == ProjectEntryState::ReadOnly
    }));
    assert!(!root.join(".cell/session.lock").exists());
}

#[test]
fn writable_open_is_exclusive_and_releases_the_lease() {
    let (_temporary, root) = project_fixture();
    let session = pollster::block_on(DesktopProjectSession::open(
        &root,
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert!(root.join(".cell/session.lock").exists());
    assert!(matches!(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable
        )),
        Err(DesktopProjectOpenError::Lease(_))
    ));
    drop(session);
    assert!(!root.join(".cell/session.lock").exists());
}

#[test]
fn registry_returns_one_session_handle_for_one_project() {
    let (_temporary, root) = project_fixture();
    let registry = DesktopProjectSessionRegistry::new();
    let first = pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();
    let second = pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();

    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(registry.live_session_count(), 1);
}

#[test]
fn registry_does_not_silently_upgrade_a_read_only_session() {
    let (_temporary, root) = project_fixture();
    let registry = DesktopProjectSessionRegistry::new();
    let _read_only = pollster::block_on(registry.open(&root, ProjectAccessMode::ReadOnly)).unwrap();

    assert!(matches!(
        pollster::block_on(registry.open(&root, ProjectAccessMode::Writable)),
        Err(DesktopProjectOpenError::ExistingSessionReadOnly)
    ));
}

#[test]
fn missing_catalog_is_an_explicit_open_error() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("Missing.cell");
    let mut ids = SequenceIdGenerator::default();
    ProjectWorkspace::create(&root, ProjectManifest::new(ids.generate(), "Missing")).unwrap();

    assert!(matches!(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::ReadOnly
        )),
        Err(DesktopProjectOpenError::Resource(_))
    ));
}
