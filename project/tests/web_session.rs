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

#[wasm_bindgen_test(async)]
async fn browser_v1_state_migrates_and_reopens_read_only_with_a_published_head() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectResourceSession, ProjectResourceState};
    use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath, WebStorage};
    let name = format!("cell-v1-migration-{}", js_sys::Date::now());
    let storage = WebStorage::open(&name).await.unwrap();
    let mut ids = SequenceIdGenerator::default();
    let state = ProjectResourceState::new(
        db::ResourceCatalog::new(ids.generate(), "Legacy"),
        Default::default(),
    )
    .unwrap();
    let mut value = serde_json::to_value(&state).unwrap();
    value["catalog"]["schema_version"] = 1.into();
    value["catalog"]
        .as_object_mut()
        .unwrap()
        .remove("retired_assets");
    for (path, bytes) in [
        (
            ".cell/catalog.json",
            serde_json::to_vec(&value["catalog"]).unwrap(),
        ),
        (
            ".cell/session/resource-state.json",
            serde_json::to_vec(&serde_json::json!({"schema_version":1,"revision":3,"state":value}))
                .unwrap(),
        ),
    ] {
        storage
            .write_atomic_async(
                &VirtualPath::new(StorageScheme::Project, path).unwrap(),
                &bytes,
                &OperationContext::default(),
            )
            .await
            .unwrap();
    }
    let session =
        ProjectResourceSession::open_with_system_ids(storage, ProjectAccessMode::Writable)
            .await
            .unwrap();
    assert_eq!(session.revision().value(), 3);
    assert_eq!(session.state(), &state);
    drop(session);
    let reopened = ProjectResourceSession::open_with_system_ids(
        WebStorage::open(&name).await.unwrap(),
        ProjectAccessMode::ReadOnly,
    )
    .await
    .unwrap();
    assert_eq!(reopened.revision().value(), 3);
    assert_eq!(reopened.state(), &state);
    let head = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
    assert!(
        reopened
            .storage()
            .read_async(&head, &OperationContext::default())
            .await
            .is_ok()
    );
}

#[wasm_bindgen_test(async)]
async fn indexeddb_external_plan_receives_content_and_rejects_changed_images() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::*;
    use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath, WebStorage};
    let name = format!("cell-external-plan-{}", js_sys::Date::now());
    let mut ids = SequenceIdGenerator::new(9000);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "External reception");
    for capability in [
        "asset.view",
        "project.resource.reconcile",
        "project.resource.import",
        "project.resource.create",
        "project.domain.edit",
        "project.domain.commit",
    ] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let mut session = ProjectResourceSession::create_with_system_ids(
        WebStorage::open(&name).await.unwrap(),
        ProjectResourceState::new(catalog, Default::default()).unwrap(),
        ProjectAccessMode::Writable,
    )
    .await
    .unwrap();
    let path = VirtualPath::new(StorageScheme::Project, "Content/imported.txt").unwrap();
    session
        .storage()
        .write_atomic_async(&path, b"first image", &OperationContext::default())
        .await
        .unwrap();
    let plan = session
        .prepare_external_changes(principal.clone(), &["Content/imported.txt".into()])
        .await
        .unwrap();
    let choices = std::collections::BTreeMap::from([(
        "Content/imported.txt".into(),
        ExternalChangeResolution::AcceptExternal,
    )]);
    assert_eq!(
        session.apply_external_changes(plan, &choices).await.status,
        ProjectCommandStatus::Applied
    );
    let asset = session
        .state()
        .catalog
        .asset_by_path(&db::AssetPath::new("imported.txt").unwrap())
        .unwrap()
        .id;
    session
        .storage()
        .write_atomic_async(&path, b"second image", &OperationContext::default())
        .await
        .unwrap();
    let plan = session
        .prepare_external_changes(principal, &["Content/imported.txt".into()])
        .await
        .unwrap();
    session
        .storage()
        .write_atomic_async(&path, b"third image", &OperationContext::default())
        .await
        .unwrap();
    assert_eq!(
        session.apply_external_changes(plan, &choices).await.status,
        ProjectCommandStatus::Conflict
    );
    drop(session);
    let reopened = ProjectResourceSession::open_with_system_ids(
        WebStorage::open(&name).await.unwrap(),
        ProjectAccessMode::ReadOnly,
    )
    .await
    .unwrap();
    assert_eq!(
        reopened.state().working_copies[&asset].bytes,
        b"first image"
    );
    assert_eq!(
        reopened
            .storage()
            .read_async(&path, &OperationContext::default())
            .await
            .unwrap(),
        b"third image"
    );
}
