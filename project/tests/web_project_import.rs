#![cfg(target_arch = "wasm32")]

#[path = "support/project_import.rs"]
mod support;

use cell_project::{
    ProjectAccessMode, ProjectImportFileEntry, ProjectImportRequest, ProjectLifecycleCommands,
    ProjectLifecycleRequest, ProjectLocator, ProjectResourceBlobRequest, ProjectStoreErrorCode,
    ProjectStoreProvider, WebProjectStoreProvider,
};
use cell_storage::OperationContext;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn desktop_project_import_preserves_assets_reopens_and_never_overwrites() {
    let (manifest, request) = support::fixture().await;
    let provider = WebProjectStoreProvider::open().await.unwrap();
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::import(request.clone()))
        .await
        .into_session()
        .unwrap();
    let original = session.current_catalog().unwrap();
    assert_eq!(original.project_id, manifest.project_id);
    assert!(
        provider
            .list_projects()
            .await
            .unwrap()
            .iter()
            .any(|record| record.project_id == manifest.project_id)
    );
    let duplicate = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::import(request))
        .await
        .into_session()
        .err()
        .unwrap();
    assert_eq!(duplicate.code(), ProjectStoreErrorCode::AlreadyExists);
    drop(session);
    drop(provider);
    let reopened = WebProjectStoreProvider::open().await.unwrap();
    let session = reopened
        .open_project(
            ProjectLocator::BrowserProject(manifest.project_id),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .unwrap();
    let snapshot = session.current_explorer_snapshot().unwrap();
    assert!(
        snapshot
            .entries
            .iter()
            .any(|entry| entry.display_name == "model.bin")
    );
    let catalog = session.current_catalog().unwrap();
    assert_eq!(catalog.assets, original.assets);
    assert_eq!(catalog.revisions, original.revisions);
    let revision = catalog.revisions.values().next().unwrap();
    let data = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: manifest.project_id,
                asset: revision.asset_id,
                revision: revision.id,
                role: "content".into(),
                max_bytes: 1024,
                expected_project_revision: None,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(data.bytes, b"portable model and texture bytes");
}

#[wasm_bindgen_test(async)]
async fn invalid_project_is_not_registered() {
    let provider = WebProjectStoreProvider::open().await.unwrap();
    let before = provider.list_projects().await.unwrap();
    let result = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::import(ProjectImportRequest {
            files: vec![ProjectImportFileEntry {
                relative_path: "project.json".into(),
                bytes: b"{}".to_vec(),
            }],
        }))
        .await
        .into_session();
    assert_eq!(
        result.err().unwrap().code(),
        ProjectStoreErrorCode::InvalidRequest
    );
    assert_eq!(provider.list_projects().await.unwrap(), before);
}
