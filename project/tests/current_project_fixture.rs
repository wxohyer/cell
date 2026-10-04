#![cfg(not(target_arch = "wasm32"))]
use cell_project::{ProjectAccessMode, ProjectResourceSession, ProjectResourceState};
use cell_storage::{DesktopFsStorage, StorageScheme};
pub fn initialize(root: impl AsRef<std::path::Path>) {
    let root = root.as_ref();
    if root.join(".cell/HEAD.json").exists() {
        return;
    }
    pollster::block_on(async {
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root.join(".cell"))
            .build()
            .unwrap();
        let repository = db::ResourceRepository::open_with_system_ids(storage)
            .await
            .unwrap();
        let manifest = db::ProjectWorkspace::open(root).unwrap();
        let state = ProjectResourceState::new(
            repository.catalog().clone(),
            manifest.manifest().entrypoints.clone(),
        )
        .unwrap();
        drop(repository);
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root)
            .build()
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
