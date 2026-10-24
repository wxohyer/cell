//! No window or widgets: the clipboard controller and direct domain actions share Project history.
use super::*;

#[path = "p1_app_chain_qa_tests.rs"]
mod p1_app_chain_qa_tests;

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{}", initial.status);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while controller.has_pending_operation()
        || controller.has_pending_publication()
        || controller.author_read_requested()
    {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{}", outcome.status);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "clipboard project operation did not settle"
        );
        std::thread::yield_now();
    }
}

fn save_fixture_before_durable_operation(controller: &mut ProjectController) {
    // Publish fixture author state explicitly; do not switch authoring modes.
    let initial = controller.save_project();
    settle(controller, initial);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while controller.needs_background_poll() {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "clipboard fixture Save/publication drain did not settle"
        );
        std::thread::yield_now();
    }
    #[cfg(feature = "memory-authoring-test")]
    {
        let session = controller.session.as_ref().unwrap();
        assert!(
            session
                .session_is_fully_published(
                    session.manifest().project_id,
                    session.edit_cursor().unwrap(),
                )
                .unwrap(),
            "clipboard fixture must be fully published before a durable boundary"
        );
    }
}
fn create_ui(controller: &mut ProjectController) -> AssetId {
    let before: std::collections::BTreeSet<_> = controller
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .copied()
        .collect();
    let initial = controller.create_asset(None, ProjectAssetTemplate::Ui);
    settle(controller, initial);
    *controller
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .find(|id| !before.contains(*id))
        .unwrap()
}
fn open_ui(controller: &mut ProjectController, asset: AssetId) {
    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::OpenPreview {
            key: asset.to_string(),
        },
    );
    settle(controller, initial);
    assert_eq!(controller.active_ui_asset(), Some(asset));
}
fn document(controller: &ProjectController) -> LayoutDocument {
    controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .clone()
}
fn add(controller: &mut ProjectController, tag: &str, parent: Option<UiNodeId>) -> UiNodeId {
    let before = document(controller);
    let initial = controller.ui_create_widget(tag, parent);
    settle(controller, initial);
    *document(controller)
        .nodes
        .keys()
        .find(|id| !before.nodes.contains_key(*id))
        .unwrap()
}

fn fixture() -> (tempfile::TempDir, ProjectController) {
    let temp = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    controller.provider = Some(Arc::new(
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state")),
    ));
    let initial = controller.create_project(ProjectSelection::NativePath(
        temp.path()
            .join("UiClipboard.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    (temp, controller)
}

#[test]
fn ui_clipboard_cross_document_deleted_source_batch_history_and_saved_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("UiClipboard.cell");
    let mut controller = ProjectController::new();
    controller.provider = Some(Arc::new(
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state")),
    ));
    let initial = controller.create_project(ProjectSelection::NativePath(
        path.to_string_lossy().into_owned(),
    ));
    settle(&mut controller, initial);
    let source_asset = create_ui(&mut controller);
    let destination_asset = create_ui(&mut controller);
    open_ui(&mut controller, source_asset);
    let parent = add(&mut controller, "VBox", None);
    let leaf = add(&mut controller, "Label", Some(parent));
    let second = add(&mut controller, "Button", None);
    assert!(controller.ui_select_node(leaf).error_code.is_none());
    let initial = controller.ui_set_property(
        "text",
        SemanticValue::Text("original clipboard contents".into()),
    );
    settle(&mut controller, initial);
    let before = document(&controller);
    let revision = controller.ui_snapshot().unwrap().project_revision;
    let dirty = controller.ui_snapshot().unwrap().dirty;
    let payload = controller
        .ui_copy_fragment(&[parent, leaf, second, before.root])
        .unwrap();
    assert_eq!(document(&controller), before);
    assert_eq!(controller.ui_snapshot().unwrap().project_revision, revision);
    assert_eq!(controller.ui_snapshot().unwrap().dirty, dirty);
    let initial = controller.ui_delete_nodes(vec![parent, leaf, second]);
    settle(&mut controller, initial);
    assert_eq!(document(&controller).nodes.len(), 1);
    open_ui(&mut controller, destination_asset);
    let empty = document(&controller);
    let initial = controller.ui_paste_fragment(payload.clone(), None);
    settle(&mut controller, initial);
    let pasted = document(&controller);
    assert_eq!(pasted.nodes.len(), 4);
    assert!(
        pasted
            .nodes
            .values()
            .any(|node| node.text == "original clipboard contents")
    );
    let pasted_roots: std::collections::BTreeSet<_> = pasted.nodes[&pasted.root]
        .children
        .iter()
        .map(|link| link.child)
        .collect();
    assert_eq!(
        controller
            .ui_selected_nodes()
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>(),
        pasted_roots
    );
    assert!(pasted_roots.contains(&controller.ui_selected_node().unwrap()));
    assert!(
        [parent, leaf, second]
            .iter()
            .all(|id| !pasted.nodes.contains_key(id))
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    assert_eq!(
        document(&controller),
        empty,
        "one Undo removes the entire pasted forest"
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle(&mut controller, initial);
    assert_eq!(
        document(&controller),
        pasted,
        "Redo restores the same new identities"
    );
    let roots: Vec<_> = pasted.nodes[&pasted.root]
        .children
        .iter()
        .map(|link| link.child)
        .collect();
    let initial = controller.ui_duplicate_nodes(roots);
    settle(&mut controller, initial);
    assert_eq!(document(&controller).nodes.len(), 7);
    assert_eq!(controller.ui_selected_nodes().len(), 2);
    assert!(
        controller
            .ui_selected_nodes()
            .iter()
            .all(|id| !pasted.nodes.contains_key(id))
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    assert_eq!(
        document(&controller),
        pasted,
        "duplicate is one batch transaction"
    );
    let initial = controller.ui_paste_fragment(payload, Some(pasted.root));
    settle(&mut controller, initial);
    let expected = document(&controller);
    assert_eq!(expected.nodes.len(), 7);
    let initial = controller.ui_save();
    settle(&mut controller, initial);
    assert!(!controller.ui_snapshot().unwrap().dirty);
    // The deleted source is a separate dirty document; publish the fixture before reopening.
    save_fixture_before_durable_operation(&mut controller);
    assert!(controller.close_project().error_code.is_none());
    let initial = controller.open_project(ProjectSelection::NativePath(
        path.to_string_lossy().into_owned(),
    ));
    settle(&mut controller, initial);
    open_ui(&mut controller, source_asset);
    let reopened_source = document(&controller);
    assert_eq!(reopened_source.nodes.len(), 1);
    assert!(
        [parent, leaf, second]
            .iter()
            .all(|id| !reopened_source.nodes.contains_key(id))
    );
    open_ui(&mut controller, destination_asset);
    assert_eq!(document(&controller), expected);
}

#[test]
fn ui_clipboard_rejected_paste_and_late_applied_do_not_steal_selection() {
    let (_temp, mut controller) = fixture();
    let source_asset = create_ui(&mut controller);
    let destination_asset = create_ui(&mut controller);
    open_ui(&mut controller, destination_asset);
    let selected = add(&mut controller, "Label", None);
    assert!(controller.ui_select_node(selected).error_code.is_none());
    let before = document(&controller);
    let initial = controller.ui_paste_fragment("{invalid".into(), None);
    assert!(initial.error_code.is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut rejected = false;
    while controller.has_pending_operation() {
        if let Some(outcome) = controller.poll_async() {
            rejected |= outcome.error_code.is_some();
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(rejected);
    assert!(controller.ui_author.select_created.is_none());
    open_ui(&mut controller, destination_asset);
    assert_eq!(document(&controller), before);
    assert!(controller.ui_select_node(selected).error_code.is_none());
    open_ui(&mut controller, source_asset);
    let source = add(&mut controller, "Label", None);
    // This case deliberately exercises a durable Applied receipt, not a Session edit.
    // Save the real fixture, then capture its current source key and document revision.
    save_fixture_before_durable_operation(&mut controller);
    let key = controller.ui_request_key().unwrap();
    let revision = controller.ui_snapshot().unwrap().document_revision;
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: SemanticRef::document_path(
            name("ui.widget"),
            source_asset.into_raw(),
            SemanticPath::new(format!("ui/widget/{source}")).unwrap(),
        ),
        operation: name("ui.widget_duplicate"),
        arguments: BTreeMap::new(),
        expected_revision: Some(revision),
        dry_run: false,
    };
    // Execute through the shared port, then deliberately deliver its GUI completion late.
    let result = pollster::block_on(controller.session.as_ref().unwrap().execute_command(
        ProjectCommand::ApplySemanticAction {
            asset: source_asset,
            request,
        },
        "late clipboard duplicate".into(),
    ))
    .unwrap();
    assert_eq!(result.status, cell_project::ProjectCommandStatus::Applied);
    open_ui(&mut controller, destination_asset);
    assert!(controller.ui_select_node(selected).error_code.is_none());
    controller.ui_author.select_created = Some(UiCreatedSelection { key, applied: None });
    let outcome = controller.apply_ui_event(UiTaskEvent::Edited {
        key,
        label: "late clipboard duplicate".into(),
        result: Ok(result),
    });
    settle(&mut controller, outcome);
    assert_eq!(controller.active_ui_asset(), Some(destination_asset));
    assert_eq!(controller.ui_selected_nodes(), &[selected]);
    assert_eq!(document(&controller), before);
    assert!(controller.ui_author.select_created.is_none());
    // A subsequent unrelated creation must never be selected by the old clipboard marker.
    add(&mut controller, "Button", None);
    assert_eq!(controller.ui_selected_nodes(), &[selected]);
}
