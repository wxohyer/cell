use super::*;
use crate::{
    ProjectAuthorDocumentRequest, ProjectCreateRequest, ProjectDocumentResourceImport,
    ProjectImportFileEntry, ProjectImportRequest, ProjectLifecycleCommands,
    ProjectLifecycleRequest, ProjectLocator, ProjectStoreProvider, WebProjectStoreProvider,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use db::{AssetImport, AssetRevisionId};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

fn asset(id: AssetId, path: &str, bytes: &[u8]) -> AssetImport {
    AssetImport {
        id,
        kind: AssetKind::Binary,
        path: db::AssetPath::new(path).unwrap(),
        display_name: path.into(),
        tags: Default::default(),
        bytes: bytes.to_vec(),
        message: "Portable test asset".into(),
    }
}

async fn portable_workspace() -> (ProjectId, AssetId, AssetRevisionId, ProjectImportRequest) {
    let project = SystemIdGenerator.generate();
    let id = SystemIdGenerator.generate();
    let mut manifest = ProjectManifest::new(project, "Portable document project");
    manifest.format = db::DOCUMENT_STORAGE_FORMAT.into();
    manifest.format_version = db::DOCUMENT_STORAGE_VERSION;
    let mut policies = PolicySet::new();
    // The source uses the owner identity in existing Desktop v2 workspaces.
    let principal = crate::host::local_principal(project, "desktop");
    crate::host::bootstrap_local_policy(project, &mut policies, &principal, "desktop").unwrap();
    let publisher = ProjectPublisher::new(MemoryStorage::default());
    let storage = publisher.storage();
    runtime::initialize(
        &publisher,
        manifest,
        ProjectDocumentInitialState {
            main: None,
            assets: vec![asset(id, "Original.bin", b"portable bytes")],
        },
        &[],
        policies,
        SystemIdGenerator.generate(),
    )
    .await
    .unwrap();
    let source = runtime::open_session(
        BorrowedStorage(storage),
        ProjectAccessMode::ReadOnly,
        runtime::select_mount(storage).await.unwrap(),
        None,
        Vec::new(),
    )
    .await
    .unwrap();
    let revision = source
        .read_project_document_metadata(ProjectDocumentSource::Saved, id)
        .await
        .unwrap()
        .current_revision
        .unwrap();
    let mut files = Vec::new();
    let mut pending = vec![VirtualPath::new(StorageScheme::Project, "").unwrap()];
    let context = OperationContext::default();
    while let Some(directory) = pending.pop() {
        for entry in storage.list_async(&directory).await.unwrap() {
            if entry.is_directory {
                pending.push(entry.path);
            } else {
                files.push(ProjectImportFileEntry {
                    relative_path: entry.path.path().into(),
                    bytes: storage.read_async(&entry.path, &context).await.unwrap(),
                });
            }
        }
    }
    (project, id, revision, ProjectImportRequest { files })
}

#[wasm_bindgen_test(async)]
async fn document_project_import_preserves_identity_across_browser_mounts() {
    let (project, asset, revision, request) = portable_workspace().await;
    let provider = WebProjectStoreProvider::open().await.unwrap();
    let commands = ProjectLifecycleCommands::trusted_local(&provider);
    let mut missing_head = request.clone();
    missing_head
        .files
        .retain(|file| file.relative_path != crate::publication::PROJECT_HEAD_PATH);
    assert_eq!(
        commands
            .import_document_project_for_request(ProjectLifecycleRequest::import(missing_head))
            .await
            .err()
            .unwrap()
            .code(),
        ProjectStoreErrorCode::InvalidRequest
    );
    assert!(
        !provider
            .list_document_projects()
            .await
            .unwrap()
            .iter()
            .any(|row| row.project_id == project)
    );
    let session = commands
        .import_document_project_for_request(ProjectLifecycleRequest::import(request.clone()))
        .await
        .unwrap();
    assert_eq!(session.manifest().project_id, project);
    assert_eq!(
        commands
            .import_document_project_for_request(ProjectLifecycleRequest::import(request))
            .await
            .err()
            .unwrap()
            .code(),
        ProjectStoreErrorCode::AlreadyExists
    );
    let locator = ProjectLocator::BrowserProject(project);
    let second_provider = WebProjectStoreProvider::open().await.unwrap();
    assert_eq!(
        second_provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .err()
            .unwrap()
            .code(),
        ProjectStoreErrorCode::LeaseBusy
    );
    drop(session);
    let reopened = second_provider
        .open_document_project(locator, ProjectAccessMode::Writable)
        .await
        .unwrap();
    let current = reopened.current_revision().unwrap();
    let data = reopened
        .read_execution_document(
            ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision: current,
                max_bytes: 1024,
            },
            Some(revision),
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(data.saved_revision, Some(revision));
    assert_eq!(&*data.document.bytes, b"portable bytes");
}

#[wasm_bindgen_test(async)]
async fn document_project_creation_and_resource_publication_reopen_read_only() {
    let provider = WebProjectStoreProvider::open().await.unwrap();
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .create_empty_document_project(ProjectCreateRequest {
            name: "Browser document project".into(),
            locator: None,
        })
        .await
        .unwrap();
    let project = session.manifest().project_id;
    assert_eq!(
        session.manifest().format_version,
        db::DOCUMENT_STORAGE_VERSION
    );
    let id = SystemIdGenerator.generate();
    let revision = SystemIdGenerator.generate();
    session
        .execute_project_command(
            session.current_revision().unwrap(),
            SystemIdGenerator.generate(),
            ProjectCommand::ImportDocumentResources {
                resources: vec![ProjectDocumentResourceImport {
                    asset: asset(id, "New.bin", b"browser bytes"),
                    revision,
                    blobs: Vec::new(),
                }],
            },
        )
        .await
        .unwrap();
    session.flush_document_recovery().await.unwrap();
    drop(session);
    let provider = WebProjectStoreProvider::open().await.unwrap();
    let reopened = provider
        .open_document_project(
            ProjectLocator::BrowserProject(project),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .unwrap();
    assert_eq!(reopened.access_mode(), ProjectAccessMode::ReadOnly);
    let metadata = reopened
        .read_project_document_metadata(ProjectDocumentSource::Saved, id)
        .await
        .unwrap();
    assert_eq!(metadata.current_revision, Some(revision));
    assert!(!reopened.state().unwrap().dirty);
}
