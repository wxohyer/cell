//! No window or widgets: the clipboard controller and direct domain actions share Project history.
use super::*;

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{}", initial.status);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while controller.has_pending_operation()
        || controller.has_pending_publication()
        || controller.document_work_pending_for_test()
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
    assert_document_project_saved(controller);
}

fn assert_document_project_saved(controller: &ProjectController) {
    let state = controller.document_state_for_test();
    assert_eq!(state.saved_through, state.author);
    assert!(!state.dirty && !state.save_in_flight && !state.publication_uncertain);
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
    controller.set_isolated_user_state_provider_for_test(temp.path().join("state"));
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
    let (temp, mut controller) = fixture();
    let path = temp.path().join("UiClipboard.cell");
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
    let history = controller.document_history_for_test();
    let payload = controller
        .ui_copy_fragment(&[parent, leaf, second, before.root])
        .unwrap();
    assert_eq!(document(&controller), before);
    assert_eq!(controller.ui_snapshot().unwrap().project_revision, revision);
    assert_eq!(controller.ui_snapshot().unwrap().dirty, dirty);
    assert_eq!(controller.document_history_for_test(), history);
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
    // Publish the new resources and the deleted source together. The final
    // paste then has an isolated destination eligible for the toolbar Save.
    save_fixture_before_durable_operation(&mut controller);
    let initial = controller.ui_paste_fragment(payload, Some(pasted.root));
    settle(&mut controller, initial);
    let expected = document(&controller);
    assert_eq!(expected.nodes.len(), 7);
    let initial = controller.ui_save();
    settle(&mut controller, initial);
    assert!(!controller.ui_snapshot().unwrap().dirty);
    assert_document_project_saved(&controller);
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
fn ui_clipboard_rejected_paste_and_late_accepted_do_not_steal_selection() {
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
    assert!(controller.authoring.ui_author.select_created.is_none());
    open_ui(&mut controller, destination_asset);
    assert_eq!(document(&controller), before);
    assert!(controller.ui_select_node(selected).error_code.is_none());
    open_ui(&mut controller, source_asset);
    let source = add(&mut controller, "Label", None);
    // Capture the original view and baseline only after setup has been saved.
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
    assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
    open_ui(&mut controller, destination_asset);
    assert!(controller.ui_select_node(selected).error_code.is_none());
    controller.authoring.ui_author.select_created = Some(UiCreatedSelection { key, applied: None });
    let outcome = controller.apply_ui_event(UiTaskEvent::Edited {
        key,
        label: "late clipboard duplicate".into(),
        result: Ok(result),
    });
    settle(&mut controller, outcome);
    assert_eq!(controller.active_ui_asset(), Some(destination_asset));
    assert_eq!(controller.ui_selected_nodes(), &[selected]);
    assert_eq!(document(&controller), before);
    assert!(controller.authoring.ui_author.select_created.is_none());
    // A subsequent unrelated creation must never be selected by the old clipboard marker.
    add(&mut controller, "Button", None);
    assert_eq!(controller.ui_selected_nodes(), &[selected]);
    open_ui(&mut controller, source_asset);
    let duplicated = document(&controller);
    assert_eq!(duplicated.nodes.len(), 3);
    assert!(duplicated.nodes.contains_key(&source));
}

#[test]
fn ui_clipboard_explicit_clear_while_copy_pending_wins_over_selection_receipt() {
    let (_temp, mut controller) = fixture();
    let asset = create_ui(&mut controller);
    open_ui(&mut controller, asset);
    let original = add(&mut controller, "Label", None);
    assert!(controller.ui_select_node(original).error_code.is_none());
    let history = controller.document_history_for_test();
    let initial = controller.ui_duplicate_nodes(vec![original]);
    assert!(controller.authoring.ui_author.select_created.is_some());
    assert!(controller.ui_clear_selection().error_code.is_none());
    settle(&mut controller, initial);
    assert_eq!(document(&controller).nodes.len(), 3);
    assert_eq!(
        controller.document_history_for_test().undo_len,
        history.undo_len + 1
    );
    assert_eq!(controller.ui_selected_node(), None);
    assert!(controller.ui_selected_nodes().is_empty());
    assert!(controller.authoring.ui_author.select_created.is_none());
}

#[test]
fn ui_edits_and_undo_redo_patch_snapshot_locally_without_full_readback() {
    fn settle_local(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
        assert!(initial.error_code.is_none(), "{}", initial.status);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.document_work_pending_for_test()
        {
            if let Some(outcome) = controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{}", outcome.status);
            }
            assert!(
                !controller.ui_refresh_needed(),
                "常规 UI 局部编辑/撤销/重做不应触发整文档失效回读"
            );
            assert!(
                std::time::Instant::now() < deadline,
                "local UI operation did not settle"
            );
            std::thread::yield_now();
        }
        assert!(
            !controller.ui_refresh_needed(),
            "编辑完成后 UI 刷新标志必须保持为 false"
        );
    }

    let (_temp, mut controller) = fixture();
    let asset = create_ui(&mut controller);
    open_ui(&mut controller, asset);
    let root = document(&controller).root;
    let initial_rev = controller.ui_snapshot().unwrap().document_revision;

    // 1. 创建控件（结构编辑）：原地局部更新且不触发整文档回读
    let created = controller.ui_create_widget("Label", None);
    settle_local(&mut controller, created);
    let label = *document(&controller)
        .nodes
        .keys()
        .find(|id| **id != root)
        .expect("Label 应已局部插入快照");
    assert_eq!(
        controller.ui_snapshot().unwrap().document_revision,
        initial_rev + 1
    );

    // 2. 修改文本与可见性（属性编辑）：原地局部更新且不触发整文档回读
    assert!(controller.ui_select_node(label).error_code.is_none());
    let set_text = controller.ui_set_property(
        "text",
        SemanticValue::Text("局部增量更新文本".into()),
    );
    settle_local(&mut controller, set_text);
    assert_eq!(
        document(&controller).nodes[&label].text,
        "局部增量更新文本"
    );

    let set_vis = controller.ui_set_property("visible", SemanticValue::Bool(false));
    settle_local(&mut controller, set_vis);
    assert!(!document(&controller).nodes[&label].visible);

    // 3. Undo / Redo：原地局部更新且不触发整文档回读
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle_local(&mut controller, undo);
    assert!(document(&controller).nodes[&label].visible);

    let redo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle_local(&mut controller, redo);
    assert!(!document(&controller).nodes[&label].visible);

    // 4. 删除控件：原地局部更新且不触发整文档回读，选择集同步清理
    let deleted = controller.ui_delete_nodes(vec![label]);
    settle_local(&mut controller, deleted);
    assert!(!document(&controller).nodes.contains_key(&label));
    assert_eq!(controller.ui_selected_node(), None);
}
