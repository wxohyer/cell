use super::*;
#[cfg(feature = "memory-authoring-test")]
#[test]
fn recent_project_open_preserves_unsaved_assets_head_session_and_history() {
    let (temp, mut controller) = controller_fixture("RecentGuard");
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let other: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    save_fixture_before_durable_operation(&mut controller);
    let root = temp.path().join("RecentGuard.cell");
    let before_head = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
    let old = controller.session.clone().unwrap();
    let project = old.manifest().project_id;
    controller.enable_ui_session_edits_for_test();
    let opened = controller.open_document(project, ui);
    drain_scene_tasks(&mut controller, opened);
    let node = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let edited = controller.ui_create_widget("Button", Some(node));
    assert!(
        drain_scene_tasks(&mut controller, edited)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let opened = controller.open_document(project, other);
    drain_scene_tasks(&mut controller, opened);
    let history = old.history_state().unwrap();
    assert!(old.has_unsaved_author_changes().unwrap());
    let before = controller.application_session_generation();
    let result = controller.open_project(ProjectSelection::NativePath(
        temp.path()
            .join("Nonexistent.cell")
            .to_str()
            .unwrap()
            .into(),
    ));
    let outcomes = drain_scene_tasks(&mut controller, result);
    assert!(
        outcomes.iter().any(|o| o.status.contains("未保存作者状态")),
        "{outcomes:?}"
    );
    assert!(ProjectSessionHandle::ptr_eq(
        controller.session.as_ref().unwrap(),
        &old
    ));
    assert_eq!(before, controller.application_session_generation());
    assert_eq!(old.history_state().unwrap(), history);
    assert_eq!(
        std::fs::read(root.join(".cell/HEAD.json")).unwrap(),
        before_head
    );
}
