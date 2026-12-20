//! 项目存储提供者抽象、桌面端与远端网关的单元测试。

use super::*;

#[test]
fn capabilities_default_to_explicitly_unsupported() {
    assert_eq!(
        ProjectStoreCapabilities::default(),
        ProjectStoreCapabilities {
            create: false,
            open: false,
            list: false,
            delete: false,
            persistent_user_state: false,
        }
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn desktop_provider_owns_workspace_creation_opening_and_user_state() {
    let temporary = tempfile::tempdir().unwrap();
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("user-state"));
    let root = temporary.path().join("Provider.cell");
    let command: crate::ProjectCommandId =
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
    let session = pollster::block_on(provider.create_document_project(
        ProjectCreateRequest {
            name: "Provider".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        },
        crate::ProjectDocumentInitialState { main: None, assets: Vec::new() },
        command,
    ))
    .unwrap();
    let manifest = session
        .project_manifest(crate::ProjectDocumentSource::Author)
        .unwrap();
    assert_eq!(manifest.name, "Provider");
    assert!(provider.capabilities().persistent_user_state);

    let project = manifest.project_id;
    pollster::block_on(provider.write_user_state(
        project,
        EXPLORER_VIEW_STATE_KEY,
        b"state".to_vec(),
    ))
    .unwrap();
    assert_eq!(
        pollster::block_on(provider.read_user_state(project, EXPLORER_VIEW_STATE_KEY)).unwrap(),
        Some(b"state".to_vec())
    );

    drop(session);
    let reopened = pollster::block_on(provider.open_document_project(
        ProjectLocator::DesktopPath(root),
        ProjectAccessMode::Writable,
    ))
    .unwrap();
    assert_eq!(
        reopened
            .project_manifest(crate::ProjectDocumentSource::Author)
            .unwrap()
            .project_id,
        project
    );
}

#[cfg(not(target_arch = "wasm32"))]
struct MockRemoteGateway {
    record: ProjectStoreRecord,
}

#[cfg(not(target_arch = "wasm32"))]
impl RemoteProjectGateway for MockRemoteGateway {
    fn capabilities(&self) -> ProjectStoreCapabilities {
        ProjectStoreCapabilities {
            create: false,
            open: true,
            list: true,
            delete: false,
            persistent_user_state: true,
        }
    }

    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        let record = self.record.clone();
        Box::pin(async move { Ok(vec![record]) })
    }

    fn create_project(
        &self,
        _request: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "remote create",
            })
        })
    }

    fn open_project(
        &self,
        _remote_id: String,
        _access_mode: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "mock remote open",
            })
        })
    }

    fn delete_project(&self, _remote_id: String) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async {
            Err(ProjectStoreError::Unsupported {
                operation: "remote delete",
            })
        })
    }

    fn read_user_state(
        &self,
        _project: ProjectId,
        _key: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        Box::pin(async { Ok(None) })
    }

    fn write_user_state(
        &self,
        _project: ProjectId,
        _key: &str,
        _bytes: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn remote_provider_delegates_records_and_rejects_non_remote_locators() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    let mut ids = SequenceIdGenerator::default();
    let project = ids.generate();
    let gateway: RemoteProjectGatewayHandle = std::sync::Arc::new(MockRemoteGateway {
        record: ProjectStoreRecord {
            project_id: project,
            name: "Remote".into(),
            locator: ProjectLocator::RemoteProject("tenant/project".into()),
        },
    });
    let provider = RemoteProjectStoreProvider::new(gateway);
    assert!(provider.capabilities().list);
    assert_eq!(
        pollster::block_on(provider.list_projects()).unwrap()[0].locator,
        ProjectLocator::RemoteProject("tenant/project".into())
    );
    assert!(matches!(
        pollster::block_on(provider.open_project(
            ProjectLocator::BrowserProject(project),
            ProjectAccessMode::ReadOnly,
        )),
        Err(ProjectStoreError::InvalidLocator(ProjectLocator::BrowserProject(id))) if id == project
    ));
}
