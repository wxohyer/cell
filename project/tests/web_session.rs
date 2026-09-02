#![cfg(target_arch = "wasm32")]

use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectEntryRef, WebProjectError,
    WebProjectLeaseError, WebProjectSessionRegistry,
};
use cell_storage::WebStorageTier;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn web_project_create_checkpoint_and_reopen_use_one_hybrid_session_contract() {
    let name = format!("Web Session {}", js_sys::Date::now());
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry.create_project(&name).await.unwrap();
    assert_eq!(
        session.storage_tier().unwrap(),
        WebStorageTier::IndexedDbWithOpfsContent
    );
    let project = session.manifest().project_id;

    let created = session
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "Browser Assets".into(),
            },
            "Create Browser Assets",
        )
        .await
        .unwrap();
    assert_eq!(created.status, ProjectCommandStatus::Applied);

    let checkpoint = session
        .execute_command(
            ProjectCommand::CreateCheckpoint {
                message: "Browser save".into(),
            },
            "Save Browser Project",
        )
        .await
        .unwrap();
    assert_eq!(checkpoint.status, ProjectCommandStatus::Applied);
    assert!(
        session
            .current_catalog()
            .unwrap()
            .checkpoints
            .values()
            .any(|checkpoint| checkpoint.message == "Browser save")
    );
    assert!(
        registry
            .projects()
            .await
            .unwrap()
            .iter()
            .any(|record| { record.project_id == project && record.name == name })
    );

    let competing_registry = WebProjectSessionRegistry::open().await.unwrap();
    assert!(matches!(
        competing_registry
            .open_project(project, ProjectAccessMode::Writable)
            .await,
        Err(WebProjectError::Lease(WebProjectLeaseError::Busy(id))) if id == project
    ));

    drop(session);
    drop(registry);
    drop(competing_registry);

    let reopened_registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = reopened_registry
        .open_project(project, ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert!(
        reopened
            .current_explorer_snapshot()
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.display_name == "Browser Assets")
    );
    assert!(
        reopened
            .current_catalog()
            .unwrap()
            .checkpoints
            .values()
            .any(|checkpoint| checkpoint.message == "Browser save")
    );
}
