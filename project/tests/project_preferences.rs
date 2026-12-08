#![cfg(not(target_arch = "wasm32"))]

use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCreateRequest,
    ProjectDocumentInitialState, ProjectLifecycleCommands, ProjectLocator, ProjectSessionErrorCode,
    ProjectStoreProvider,
};

#[test]
fn project_preferences_reopen_without_advancing_author_or_saved() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Layout.cell");
        let locator = ProjectLocator::DesktopPath(path.clone());
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Layout".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: Vec::new(),
                },
            )
            .await
            .unwrap();
        let key = "workbench-layout";
        let file = path.join(".cell/editor/workbench-layout.json");
        assert_eq!(session.read_project_preference(key).await.unwrap(), None);
        let original_head = std::fs::read(path.join(".cell/HEAD.json")).unwrap();
        let layout = br#"{"version":1,"layout":{"width":340}}"#.to_vec();
        session
            .write_project_preference(key, layout.clone())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), layout);
        assert_eq!(
            std::fs::read(path.join(".cell/HEAD.json")).unwrap(),
            original_head
        );
        assert!(
            session
                .write_project_preference("../HEAD", Vec::new())
                .await
                .is_err()
        );
        assert!(
            session
                .write_project_preference(key, vec![0; 17 * 1024])
                .await
                .is_err()
        );
        drop(session);

        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            reopened.read_project_preference(key).await.unwrap(),
            Some(layout.clone())
        );
        assert_eq!(
            reopened
                .write_project_preference(key, b"{}".to_vec())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::ReadOnly
        );
        assert_eq!(std::fs::read(file).unwrap(), layout);
    });
}
