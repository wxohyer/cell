//! New test projects publish the full current Project authority at creation.
//! Repository catalog creation alone is deliberately insufficient to open a project.
#![allow(dead_code)]
use cell_project::{ProjectAccessMode, ProjectResourceSession, ProjectResourceState};
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::ResourceCatalog;
use std::path::Path;

pub async fn initialize_current(root: &Path, catalog: ResourceCatalog) {
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap();
    drop(
        ProjectResourceSession::create_with_system_ids(
            storage,
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap(),
    );
}
