#![cfg(target_arch = "wasm32")]

#[path = "support/import_graph.rs"]
mod graph_support;

use std::rc::Rc;

use cell_project::{
    ImportBudget, ProjectAccessMode, ProjectCommandStatus, ProjectEntryRef,
    ProjectResourceBlobRequest, ProjectRevision, ProjectSessionCommandPort,
    ProjectSessionErrorCode, ProjectSessionQueryPort, WebProjectSession, WebProjectSessionRegistry,
};
use cell_storage::OperationContext;
use db::{BlobId, ResourceCatalog};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

async fn imported_project(
    label: &str,
) -> (
    WebProjectSessionRegistry,
    Rc<WebProjectSession>,
    Vec<u8>,
    ProjectRevision,
) {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Resource read {label} {}", js_sys::Date::now()))
        .await
        .unwrap();
    session
        .register_domain_adapter(graph_support::adapter())
        .unwrap();
    let initial_revision = session.revision().unwrap();
    let context = OperationContext::default();
    let run = session
        .begin_import(ImportBudget::default(), initial_revision, context.clone())
        .await
        .unwrap();
    let bytes = vec![graph_support::BLOCK_BYTE; 64 * 1024];
    let blob = session
        .stage_import_blob(&run, &bytes, context.clone())
        .await
        .unwrap();
    let seal = session.seal_import(&run, context.clone()).await.unwrap();
    let plan = session
        .prepare_import_graph(
            seal,
            graph_support::graph(blob),
            ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            "Import resource read fixture".into(),
            initial_revision,
            context,
        )
        .await
        .unwrap();
    let result = session.apply_prepared(plan).await.unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    (registry, session, bytes, initial_revision)
}

fn request(
    catalog: &ResourceCatalog,
    asset_name: &str,
    role: &str,
    project_revision: ProjectRevision,
    max_bytes: u64,
) -> ProjectResourceBlobRequest {
    let asset = catalog
        .assets
        .values()
        .find(|asset| asset.display_name == asset_name)
        .unwrap();
    ProjectResourceBlobRequest {
        project: catalog.project_id,
        asset: asset.id,
        revision: asset.current_revision.unwrap(),
        role: role.into(),
        max_bytes,
        expected_project_revision: Some(project_revision),
    }
}

#[wasm_bindgen_test(async)]
async fn browser_reads_exact_resource_roles_without_mutation_and_after_read_only_reopen() {
    let (registry, session, bytes, _) = imported_project("roles").await;
    let project = session.manifest().project_id;
    let revision = session.revision().unwrap();
    let catalog = session.current_catalog().unwrap();
    let history = session.history_state().unwrap();
    let snapshot = session.current_explorer_snapshot().unwrap();
    assert_eq!(catalog.assets.len(), 4);
    let mut content_reads = 0;
    let mut block_reads = 0;

    for asset in catalog.assets.values() {
        let asset_revision = asset.current_revision.unwrap();
        for reference in &catalog.revisions[&asset_revision].blobs {
            let result = session
                .read_resource_blob(
                    request(
                        &catalog,
                        &asset.display_name,
                        &reference.role,
                        revision,
                        reference.len,
                    ),
                    OperationContext::default().with_budget(reference.len),
                )
                .await
                .unwrap();
            assert_eq!(result.project, project);
            assert_eq!(result.project_revision, revision);
            assert_eq!(result.asset, asset.id);
            assert_eq!(result.revision, asset_revision);
            assert_eq!(result.role, reference.role);
            assert_eq!(result.blob, reference.blob);
            assert_eq!(result.bytes.len() as u64, reference.len);
            assert_eq!(BlobId::for_bytes(&result.bytes), reference.blob);
            if reference.role == "content" {
                content_reads += 1;
                let document: graph_support::TestDocument =
                    serde_json::from_slice(&result.bytes).unwrap();
                assert_eq!(document.asset, Some(asset.id));
                assert_eq!(document.kind, asset.kind);
            } else {
                block_reads += 1;
                assert!(matches!(reference.role.as_str(), "geometry/0" | "pixels/0"));
                assert_eq!(result.bytes, bytes);
            }
        }
    }
    assert_eq!(content_reads, 4);
    assert_eq!(block_reads, 2);
    assert_eq!(session.revision().unwrap(), revision);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.current_explorer_snapshot().unwrap(), snapshot);

    drop(session);
    drop(registry);
    let reopened_registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = reopened_registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    assert_eq!(reopened.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    let reopened_history = reopened.history_state().unwrap();
    let reopened_snapshot = reopened.current_explorer_snapshot().unwrap();
    for (asset_name, role) in [("model", "geometry/0"), ("texture", "pixels/0")] {
        let result = reopened
            .read_resource_blob(
                request(&catalog, asset_name, role, revision, bytes.len() as u64),
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(result.project, project);
        assert_eq!(result.project_revision, revision);
        assert_eq!(result.role, role);
        assert_eq!(result.blob, BlobId::for_bytes(&bytes));
        assert_eq!(result.bytes, bytes);
    }
    assert_eq!(reopened.revision().unwrap(), revision);
    assert_eq!(reopened.current_catalog().unwrap(), catalog);
    assert_eq!(reopened.history_state().unwrap(), reopened_history);
    assert_eq!(
        reopened.current_explorer_snapshot().unwrap(),
        reopened_snapshot
    );
}

#[wasm_bindgen_test(async)]
async fn browser_resource_reads_reject_wrong_identity_budget_cancellation_and_stale_revision() {
    let (registry, session, bytes, initial_revision) = imported_project("reject").await;
    let revision = session.revision().unwrap();
    assert_ne!(revision, initial_revision);
    let catalog = session.current_catalog().unwrap();
    let history = session.history_state().unwrap();
    let snapshot = session.current_explorer_snapshot().unwrap();
    let valid = || {
        request(
            &catalog,
            "model",
            "geometry/0",
            revision,
            bytes.len() as u64,
        )
    };

    let mut wrong_owner = valid();
    wrong_owner.revision = request(&catalog, "texture", "pixels/0", revision, 1).revision;
    let mut missing_role = valid();
    missing_role.role = "pixels/0".into();
    let mut small_request = valid();
    small_request.max_bytes -= 1;
    let mut stale = valid();
    stale.expected_project_revision = Some(initial_revision);
    let cancelled = OperationContext::default();
    cancelled.cancellation.cancel();

    let other = registry
        .create_project(&format!("Resource read other {}", js_sys::Date::now()))
        .await
        .unwrap();
    let mut wrong_project = valid();
    wrong_project.project = other.manifest().project_id;
    for (request, context, expected) in [
        (
            wrong_owner,
            OperationContext::default(),
            ProjectSessionErrorCode::InvalidTarget,
        ),
        (
            missing_role,
            OperationContext::default(),
            ProjectSessionErrorCode::NotFound,
        ),
        (
            wrong_project,
            OperationContext::default(),
            ProjectSessionErrorCode::InvalidTarget,
        ),
        (
            small_request,
            OperationContext::default(),
            ProjectSessionErrorCode::BudgetExceeded,
        ),
        (
            valid(),
            OperationContext::default().with_budget(bytes.len() as u64 - 1),
            ProjectSessionErrorCode::BudgetExceeded,
        ),
        (valid(), cancelled, ProjectSessionErrorCode::Cancelled),
        (
            stale,
            OperationContext::default(),
            ProjectSessionErrorCode::RevisionConflict,
        ),
    ] {
        let error = session
            .read_resource_blob(request, context)
            .await
            .err()
            .unwrap();
        assert_eq!(error.code(), expected, "{error}");
    }
    let error = other
        .read_resource_blob(valid(), OperationContext::default())
        .await
        .err()
        .unwrap();
    assert_eq!(
        error.code(),
        ProjectSessionErrorCode::InvalidTarget,
        "{error}"
    );

    let mut unpinned_project_revision = valid();
    unpinned_project_revision.expected_project_revision = None;
    let result = session
        .read_resource_blob(unpinned_project_revision, OperationContext::default())
        .await
        .unwrap();
    assert_eq!(result.project_revision, revision);
    assert_eq!(result.bytes, bytes);
    assert_eq!(session.revision().unwrap(), revision);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.current_explorer_snapshot().unwrap(), snapshot);
}

#[wasm_bindgen_test(async)]
async fn dropping_a_pending_browser_resource_read_releases_busy_slot_without_mutation() {
    use std::{
        future::Future,
        pin::Pin,
        task::{Context, Poll, Waker},
    };

    let (_registry, session, bytes, _) = imported_project("drop").await;
    let revision = session.revision().unwrap();
    let catalog = session.current_catalog().unwrap();
    let history = session.history_state().unwrap();
    let snapshot = session.current_explorer_snapshot().unwrap();
    let valid = || {
        request(
            &catalog,
            "model",
            "geometry/0",
            revision,
            bytes.len() as u64,
        )
    };
    let mut pending = session.read_resource_blob(valid(), OperationContext::default());
    let mut poll_context = Context::from_waker(Waker::noop());
    assert!(matches!(
        Pin::new(&mut pending).poll(&mut poll_context),
        Poll::Pending
    ));
    let error = session
        .read_resource_blob(valid(), OperationContext::default())
        .await
        .err()
        .unwrap();
    assert_eq!(error.code(), ProjectSessionErrorCode::Busy, "{error}");
    drop(pending);

    let result = session
        .read_resource_blob(valid(), OperationContext::default())
        .await
        .unwrap();
    assert_eq!(result.bytes, bytes);
    assert_eq!(session.revision().unwrap(), revision);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.current_explorer_snapshot().unwrap(), snapshot);
}
