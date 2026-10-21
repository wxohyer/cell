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
    let first_revision =
        cell_project::ProjectSessionQueryPort::current_project_revision(session.as_ref()).unwrap();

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
    assert!(
        cell_project::ProjectSessionQueryPort::current_project_revision(session.as_ref())
            .unwrap()
            .value()
            > first_revision.value()
    );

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
        reopened.state().working_copies[&asset].bytes.as_slice(),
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

#[wasm_bindgen_test(async)]
async fn browser_prepared_port_preserves_preview_and_returns_busy_without_refcell_panics() {
    use cell_project::{ProjectSessionCommandPort, ProjectSessionQueryPort};
    use std::{
        future::Future,
        pin::Pin,
        task::{Context, Poll, Waker},
    };
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Prepared {}", js_sys::Date::now()))
        .await
        .unwrap();
    let command = ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project {
            id: session.manifest().project_id,
        },
        name: "Reviewed".into(),
    };
    let mut preparing = ProjectSessionCommandPort::prepare_command(
        session.as_ref(),
        command,
        "Reviewed".into(),
        session.revision().unwrap(),
    );
    let waker = Waker::noop();
    let mut context = Context::from_waker(waker);
    let plan = match Pin::new(&mut preparing).poll(&mut context) {
        Poll::Pending => {
            assert!(ProjectSessionQueryPort::current_catalog(session.as_ref()).is_err());
            assert_eq!(
                ProjectSessionQueryPort::current_project_revision(session.as_ref())
                    .unwrap_err()
                    .code(),
                cell_project::ProjectSessionErrorCode::Busy
            );
            preparing.await.unwrap()
        }
        Poll::Ready(plan) => plan.unwrap(),
    };
    let preview = plan.preview().clone();
    let result = ProjectSessionCommandPort::apply_prepared(session.as_ref(), plan)
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    assert_eq!(result.diff.changes, preview.changes);
    assert!(ProjectSessionQueryPort::current_catalog(session.as_ref()).is_ok());
}

#[wasm_bindgen_test(async)]
async fn dropping_browser_write_future_requires_recovery_and_releases_the_session() {
    use std::{
        future::Future,
        pin::Pin,
        task::{Context, Poll, Waker},
    };
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Cancelled {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let command = ProjectCommand::CreateFolder {
        parent: ProjectEntryRef::Project { id: project },
        name: "Interrupted".into(),
    };
    let mut pending = Box::pin(session.execute_command(command.clone(), "Interrupted"));
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(
        Pin::new(&mut pending).poll(&mut context),
        Poll::Pending
    ));
    drop(pending);
    let rejected = session
        .execute_command(command.clone(), "Requires recovery")
        .await
        .unwrap();
    assert!(
        rejected
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == cell_project::ProjectErrorCode::RecoveryRequired)
    );
    session.reload_external_changes().await.unwrap();
    let result = session
        .execute_command(command, "After recovery")
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
}
