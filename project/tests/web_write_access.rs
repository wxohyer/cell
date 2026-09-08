#![cfg(target_arch = "wasm32")]

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectEntryRef,
    ProjectExplorerSnapshot, ProjectHistoryState, ProjectPreparedCommand, ProjectRevision,
    ProjectSessionCommandPort, ProjectSessionErrorCode, WebProjectError, WebProjectSession,
    WebProjectSessionRegistry,
};
use db::{ProjectId, ResourceCatalog};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

fn folder(project: ProjectId) -> ProjectCommand {
    ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project { id: project },
        name: "Permission probe".into(),
    }
}

fn state(
    session: &WebProjectSession,
) -> (
    ProjectRevision,
    ResourceCatalog,
    ProjectHistoryState,
    ProjectExplorerSnapshot,
) {
    (
        session.revision().unwrap(),
        session.current_catalog().unwrap(),
        session.history_state().unwrap(),
        session.current_explorer_snapshot().unwrap(),
    )
}

async fn prepare_folder(session: &WebProjectSession) -> ProjectPreparedCommand {
    ProjectSessionCommandPort::prepare_command(
        session,
        folder(session.manifest().project_id),
        "Prepare writable folder".into(),
        session.revision().unwrap(),
    )
    .await
    .unwrap()
}

#[wasm_bindgen_test(async)]
async fn read_only_prepare_apply_and_execute_preserve_state_and_report_read_only() {
    let nonce: ProjectId = SystemIdGenerator.generate();
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Read-only command contract {nonce}"))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let plan = prepare_folder(session.as_ref()).await;
    drop(session);
    drop(registry);
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let observer = registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    assert_eq!(observer.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    let before = state(observer.as_ref());
    let error = ProjectSessionCommandPort::prepare_command(
        observer.as_ref(),
        folder(project),
        "Forbidden prepare".into(),
        observer.revision().unwrap(),
    )
    .await
    .err()
    .expect("a read-only session must not produce a command plan");
    assert_eq!(error.code(), ProjectSessionErrorCode::ReadOnly);
    assert_eq!(state(observer.as_ref()), before);

    // A valid plan prepared by this project's owner before close is still forbidden when the
    // same project reopens read-only; applying must fail before beginning a publication.
    let error = ProjectSessionCommandPort::apply_prepared(observer.as_ref(), plan)
        .await
        .unwrap_err();
    assert_eq!(error.code(), ProjectSessionErrorCode::ReadOnly);
    assert_eq!(state(observer.as_ref()), before);

    let error = ProjectSessionCommandPort::execute_command(
        observer.as_ref(),
        folder(project),
        "Forbidden execute".into(),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), ProjectSessionErrorCode::ReadOnly);
    assert_eq!(state(observer.as_ref()), before);
    assert!(matches!(
        observer
            .execute_command(folder(project), "Direct execute")
            .await,
        Err(WebProjectError::ReadOnly)
    ));
    assert_eq!(state(observer.as_ref()), before);
}

#[wasm_bindgen_test(async)]
async fn writable_session_keeps_another_principals_plan_permission_denial_distinct() {
    let nonce: ProjectId = SystemIdGenerator.generate();
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let owner = registry
        .create_project(&format!("Owner command contract {nonce}"))
        .await
        .unwrap();
    let other = registry
        .create_project(&format!("Other principal command contract {nonce}"))
        .await
        .unwrap();
    let owner_before = state(owner.as_ref());
    let other_before = state(other.as_ref());
    let plan = prepare_folder(owner.as_ref()).await;
    assert_eq!(state(owner.as_ref()), owner_before);
    assert_eq!(other.access_mode().unwrap(), ProjectAccessMode::Writable);

    // Each project has its own local Principal. A writable session must not apply another
    // Principal's opaque plan; this remains a permission denial rather than ReadOnly.
    let error = ProjectSessionCommandPort::apply_prepared(other.as_ref(), plan)
        .await
        .unwrap_err();
    assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
    assert_eq!(error.operation(), "apply prepared command");
    assert_eq!(state(other.as_ref()), other_before);
    assert_eq!(state(owner.as_ref()), owner_before);

    let own_plan = prepare_folder(other.as_ref()).await;
    let result = ProjectSessionCommandPort::apply_prepared(other.as_ref(), own_plan)
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
}
