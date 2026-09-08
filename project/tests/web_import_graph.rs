#![cfg(target_arch = "wasm32")]

#[path = "support/import_graph.rs"]
mod graph_support;

use cell_project::{
    ImportBudget, ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectEntryRef,
    ProjectSessionCommandPort, ProjectSessionErrorCode, ProjectSessionQueryPort,
    WebProjectSessionRegistry,
};
use cell_storage::OperationContext;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn browser_graph_port_publishes_undoes_redoes_reopens_and_rejects_cancelled_plan() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Graph {}", js_sys::Date::now()))
        .await
        .unwrap();
    session
        .register_domain_adapter(graph_support::adapter())
        .unwrap();
    let project = session.manifest().project_id;
    let revision = session.revision().unwrap();
    let context = OperationContext::default();
    let run = session
        .begin_import(ImportBudget::default(), revision, context.clone())
        .await
        .unwrap();
    let bytes = vec![graph_support::BLOCK_BYTE; 3 * 1024 * 1024];
    let blob = session
        .stage_import_blob(&run, &bytes, context.clone())
        .await
        .unwrap();
    let seal = session.seal_import(&run, context.clone()).await.unwrap();
    let plan = session
        .prepare_import_graph(
            seal,
            graph_support::graph(blob),
            ProjectEntryRef::Project { id: project },
            "Browser graph".into(),
            revision,
            context.clone(),
        )
        .await
        .unwrap();
    let preview = plan.preview().clone();
    assert_eq!(preview.imported_assets.len(), 4);
    assert_eq!(session.revision().unwrap(), revision);
    assert!(session.current_catalog().unwrap().assets.is_empty());
    let result = session.apply_prepared(plan).await.unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    assert_eq!(result.diff.changes, preview.changes);
    assert_eq!(session.revision().unwrap().value(), revision.value() + 1);
    let catalog = session.current_catalog().unwrap();
    assert_eq!(catalog.dependencies.len(), 3);
    assert_eq!(catalog.assets.len(), 4);
    assert_eq!(
        session
            .execute_command(ProjectCommand::Undo, "Undo import")
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert!(session.current_catalog().unwrap().assets.is_empty());
    assert_eq!(
        session
            .execute_command(ProjectCommand::Redo, "Redo import")
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let run = session
        .begin_import(
            ImportBudget::default(),
            session.revision().unwrap(),
            context.clone(),
        )
        .await
        .unwrap();
    let blob = session
        .stage_import_blob(&run, &[graph_support::BLOCK_BYTE; 16], context.clone())
        .await
        .unwrap();
    let seal = session.seal_import(&run, context.clone()).await.unwrap();
    let mut graph = graph_support::graph(blob);
    for node in &mut graph.assets {
        node.path = db::AssetPath::new(format!("Second/{}", node.path.as_str())).unwrap();
    }
    let plan = session
        .prepare_import_graph(
            seal,
            graph,
            ProjectEntryRef::Project { id: project },
            "Cancelled graph".into(),
            session.revision().unwrap(),
            context.clone(),
        )
        .await
        .unwrap();
    session.cancel_import(&run, context.clone()).await.unwrap();
    assert_ne!(
        session.apply_prepared(plan).await.unwrap().status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(session.current_catalog().unwrap().assets.len(), 4);
    drop(session);
    drop(registry);
    let reopened_registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = reopened_registry
        .open_project(project, ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(reopened.current_catalog().unwrap().assets, catalog.assets);
    assert_eq!(
        reopened.current_catalog().unwrap().revisions,
        catalog.revisions
    );
    assert_eq!(
        reopened.current_catalog().unwrap().dependencies,
        catalog.dependencies
    );
    drop(reopened);
    drop(reopened_registry);
    let read_only_registry = WebProjectSessionRegistry::open().await.unwrap();
    let read_only = read_only_registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    assert_eq!(
        read_only
            .begin_import(
                ImportBudget::default(),
                read_only.revision().unwrap(),
                context
            )
            .await
            .err()
            .unwrap()
            .code(),
        ProjectSessionErrorCode::ReadOnly
    );
}

#[wasm_bindgen_test(async)]
async fn dropped_staging_future_releases_browser_slot_without_poisoning_publication() {
    use std::{
        future::Future,
        pin::Pin,
        task::{Context, Poll, Waker},
    };
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Import drop {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let revision = session.revision().unwrap();
    let context = OperationContext::default();
    let run = session
        .begin_import(ImportBudget::default(), revision, context.clone())
        .await
        .unwrap();
    let bytes = vec![7; 1024 * 1024];
    let mut pending = session.stage_import_blob(&run, &bytes, context.clone());
    let mut poll_context = Context::from_waker(Waker::noop());
    assert!(matches!(
        Pin::new(&mut pending).poll(&mut poll_context),
        Poll::Pending
    ));
    assert_eq!(
        ProjectSessionQueryPort::current_catalog(session.as_ref())
            .err()
            .unwrap()
            .code(),
        ProjectSessionErrorCode::Busy
    );
    drop(pending);
    assert!(ProjectSessionQueryPort::current_catalog(session.as_ref()).is_ok());
    session.cancel_import(&run, context).await.unwrap();
    let result = session
        .execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "After drop".into(),
            },
            "After drop",
        )
        .await
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    assert_eq!(session.revision().unwrap().value(), revision.value() + 1);
}
