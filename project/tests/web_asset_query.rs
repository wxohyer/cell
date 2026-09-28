#![cfg(target_arch = "wasm32")]
use cell_project::{
    ProjectAssetQuery, ProjectCommand, ProjectCommandStatus, ProjectEntryRef,
    ProjectSessionCommandPort, ProjectSessionQueryPort, WebProjectSessionRegistry,
};
use db::AssetKind;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn web_asset_query_and_bound_history_preserve_one_session_and_original_revision() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Asset query {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    for name in ["one.bin", "two.bin"] {
        let result = session
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: name.into(),
                    kind: AssetKind::Binary,
                },
                "Create",
            )
            .await
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
    }
    let original = session.revision().unwrap();
    let history = session.history_state().unwrap();
    let catalog = session.current_catalog().unwrap();
    let mut query = ProjectAssetQuery::new(project);
    query.limit = 1;
    let first = ProjectSessionQueryPort::query_assets(session.as_ref(), query.clone())
        .await
        .unwrap();
    query.cursor = first.next_cursor;
    assert!(query.cursor.is_some());
    let second = ProjectSessionQueryPort::query_assets(session.as_ref(), query)
        .await
        .unwrap();
    assert_eq!(second.assets.len(), 1);
    assert!(second.next_cursor.is_none());
    assert_eq!(session.revision().unwrap(), original);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    let rename = session
        .execute_command(
            ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset {
                    id: first.assets[0].asset,
                },
                name: "renamed.bin".into(),
            },
            "Rename",
        )
        .await
        .unwrap();
    assert_eq!(rename.status, ProjectCommandStatus::Applied);
    let before = session.current_catalog().unwrap();
    let revision = session.revision().unwrap();
    let stale = ProjectSessionCommandPort::execute_command_at_revision(
        session.as_ref(),
        ProjectCommand::Undo,
        "Old undo".into(),
        original,
    )
    .await
    .unwrap();
    assert_eq!(stale.status, ProjectCommandStatus::Conflict);
    assert_eq!(session.current_catalog().unwrap(), before);
    let result = ProjectSessionCommandPort::execute_command_at_revision(
        session.as_ref(),
        ProjectCommand::Undo,
        "Undo".into(),
        revision,
    )
    .await
    .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
}
