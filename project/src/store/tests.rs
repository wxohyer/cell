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
