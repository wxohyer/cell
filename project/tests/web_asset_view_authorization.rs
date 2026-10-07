#![cfg(target_arch = "wasm32")]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectEntryRef, ProjectHistoryState,
    ProjectSessionErrorCode, ProjectSessionQueryPort, WebProjectSessionRegistry,
};
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn web_bound_asset_group_authorization_is_synchronous_revisioned_and_readonly() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Authorize views {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    for name in ["one.bin", "two.bin"] {
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CreateAsset {
                        parent: ProjectEntryRef::Project { id: project },
                        name: name.into(),
                        kind: db::AssetKind::Binary
                    },
                    "权限检查"
                )
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
    }
    let catalog = session.current_catalog().unwrap();
    let assets = catalog.assets.keys().copied().collect::<Vec<_>>();
    let revision = session.revision().unwrap();
    let history = session.history_state().unwrap();
    assert_eq!(
        history,
        ProjectHistoryState {
            can_undo: true,
            can_redo: false,
            undo_len: 2,
            redo_len: 0,
        }
    );
    ProjectSessionQueryPort::authorize_asset_views(session.as_ref(), project, &assets, revision)
        .unwrap();
    assert_eq!(
        ProjectSessionQueryPort::authorize_asset_views(
            session.as_ref(),
            project,
            &[assets[0], SystemIdGenerator.generate()],
            revision
        )
        .unwrap_err()
        .code(),
        ProjectSessionErrorCode::NotFound
    );
    assert_eq!(
        ProjectSessionQueryPort::authorize_asset_views(
            session.as_ref(),
            project,
            &assets,
            cell_project::ProjectRevision::new(revision.value() + 1)
        )
        .unwrap_err()
        .code(),
        ProjectSessionErrorCode::RevisionConflict
    );
    assert_eq!(session.current_catalog().unwrap(), catalog);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.revision().unwrap(), revision);
    drop(session);
    let readonly = registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    assert_eq!(readonly.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    let readonly_revision = readonly.revision().unwrap();
    let readonly_history = readonly.history_state().unwrap();
    // Reopening restores published state and revision, but starts a new session's
    // Undo/Redo history. Authorization must preserve this session's own baseline.
    assert_eq!(readonly_revision, revision);
    assert_eq!(readonly_history, ProjectHistoryState::default());
    ProjectSessionQueryPort::authorize_asset_views(
        readonly.as_ref(),
        project,
        &assets,
        readonly_revision,
    )
    .unwrap();
    assert_eq!(readonly.access_mode().unwrap(), ProjectAccessMode::ReadOnly);
    assert_eq!(readonly.current_catalog().unwrap(), catalog);
    assert_eq!(readonly.history_state().unwrap(), readonly_history);
    assert_eq!(readonly.revision().unwrap(), readonly_revision);
}
