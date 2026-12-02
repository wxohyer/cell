//! Exercises the current Shell and retained TreeView against the imported petrol.glb project.
use super::*;
use cell_project::ProjectAccessMode;
use eui::{SemanticsAction, SemanticsActionRequest, SemanticsRole, TreeNode, TreeView};
use std::time::{Duration, Instant};

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn present(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}

fn wait_for(app: &mut CellEditor, description: &str, ready: impl Fn(&CellEditor) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(preview) = app.project_controller.saved_open_preview() {
            app.project_controller
                .mark_saved_preview_presented(preview.generation);
        }
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        present(app);
        if ready(app) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn tree<R>(app: &CellEditor, read: impl FnOnce(&TreeView) -> R) -> R {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.model_hierarchy.tree_id(), |widget| {
            read(
                widget
                    .as_any()
                    .downcast_ref::<TreeView>()
                    .expect("retained TreeView"),
            )
        })
        .unwrap()
}

fn count_nodes(roots: &[TreeNode]) -> usize {
    roots
        .iter()
        .map(|node| 1 + count_nodes(&node.children))
        .sum()
}

fn semantic_node(app: &CellEditor, id: WidgetId) -> Option<eui::SemanticsNode> {
    app.declarative
        .runtime()
        .scene()
        .semantics_tree()?
        .find(id)
        .cloned()
}

fn perform(app: &mut CellEditor, target: WidgetId, action: SemanticsAction) {
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest { target, action });
    present(app);
    present(app);
}

fn eye(app: &CellEditor, row: WidgetId, label: &str) -> WidgetId {
    let row = semantic_node(app, row).expect("visible TreeItem");
    let button = row.children.iter().find(|node| {
        node.semantics.role == SemanticsRole::Button
            && node.semantics.label.as_deref() == Some(label)
    });
    let button = button.unwrap_or_else(|| panic!("missing {label:?} in {:?}", row.children));
    assert!(button.enabled);
    button.id
}

fn petrol_project_path() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var_os("CELL_MODEL_HIERARCHY_PROJECT_PATH")
            .expect("set CELL_MODEL_HIERARCHY_PROJECT_PATH to the imported petrol.glb project"),
    )
}

fn open_petrol(
    path: &std::path::Path,
    user_state: &std::path::Path,
    access: ProjectAccessMode,
) -> CellEditor {
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::current());
    app.project_controller
        .set_product_user_state_provider_for_test(user_state.to_owned());
    let opened = app.project_controller.open_project_path_with_access(
        path,
        "Petrol model hierarchy QA",
        access,
    );
    assert!(opened.error_code.is_none(), "{opened:?}");
    app.apply_project_outcome(opened);
    wait_for(&mut app, "open project", |app| {
        app.project_controller.has_open_project() && !app.project_controller.has_pending_operation()
    });
    app
}

fn open_petrol_model(app: &mut CellEditor) {
    wait_for(app, "petrol Model directory entry", |app| {
        app.project_controller
            .document_catalog()
            .is_ok_and(|entries| {
                entries
                    .iter()
                    .any(|(_, _, kind)| *kind == EditorKind::Model)
            })
    });
    let (asset, _, _) = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Model)
        .expect("saved petrol.glb Model");
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    wait_for(app, "Model TreeView", |app| {
        assert!(
            app.project_controller.model_preview_error(asset).is_none(),
            "{:?}",
            app.project_controller.model_preview_error(asset)
        );
        tree(app, |tree| !tree.roots().is_empty())
    });
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Model))
    );
}

#[test]
#[ignore = "opens the local petrol.glb fixture in CELL_MODEL_HIERARCHY_PROJECT_PATH"]
fn model_hierarchy_existing_petrol_project_read_only() {
    let preferences = tempfile::tempdir().unwrap();
    let mut app = open_petrol(
        &petrol_project_path(),
        &preferences.path().join("preferences"),
        ProjectAccessMode::ReadOnly,
    );
    assert!(!app.project_controller.has_project_write_access());
    let session = app.project_controller.automation_session().unwrap();
    assert!(!session.has_unsaved_author_changes().unwrap());
    let authority = app.project_controller.image_authority_for_test();
    open_petrol_model(&mut app);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.primary_side_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::SideBarHost>()
                    .unwrap()
                    .active_key()
                    == Some("model-hierarchy-view")
            })
            .unwrap()
    );

    let (piston, leaf, leaf_key) = tree(&app, |tree| {
        assert_eq!(count_nodes(tree.roots()), 73);
        let [root] = tree.roots() else {
            panic!("expected one petrol.glb root");
        };
        assert_eq!(root.label, "ENGINE_REFERENCE_V3");
        assert!(root.expanded);
        assert_eq!(root.children.len(), 27);
        let piston = root
            .children
            .iter()
            .find(|node| node.label == "MECH_Piston")
            .unwrap();
        assert!(!piston.expanded);
        assert_eq!(piston.children.len(), 5);
        let leaf = piston
            .children
            .iter()
            .find(|node| node.label == "Piston • compression ring.001")
            .unwrap();
        assert!(leaf.children.is_empty());
        (piston.id, leaf.id, leaf.key.clone())
    });
    assert!(semantic_node(&app, leaf).is_none());
    perform(&mut app, piston, SemanticsAction::Expand);
    assert_eq!(
        semantic_node(&app, piston).unwrap().semantics.expanded,
        Some(true)
    );
    perform(&mut app, piston, SemanticsAction::Collapse);
    assert!(semantic_node(&app, leaf).is_none());

    let search = app.model_hierarchy.search_id();
    perform(
        &mut app,
        search,
        SemanticsAction::SetValue("compression ring.001".into()),
    );
    tree(&app, |tree| {
        let [root] = tree.roots() else {
            panic!("search must retain the root");
        };
        let [piston] = root.children.as_slice() else {
            panic!("search must retain the parent");
        };
        let [leaf] = piston.children.as_slice() else {
            panic!("search must isolate the leaf");
        };
        assert_eq!(leaf.key, leaf_key);
    });
    let visible_leaf = semantic_node(&app, leaf).expect("search reveals the match");
    assert_eq!(visible_leaf.semantics.role, SemanticsRole::TreeItem);
    perform(&mut app, leaf, SemanticsAction::Activate);
    assert_eq!(
        tree(&app, |tree| tree.state().selected_key),
        Some(leaf_key.clone())
    );
    let selected_node = app
        .editor_documents
        .active_model_mut()
        .unwrap()
        .hierarchy_state()
        .selected
        .clone()
        .expect("TreeItem activation selects the node in the Model document view");
    assert_eq!(selected_node.as_str(), leaf_key);

    let hide = eye(&app, leaf, "隐藏 Piston • compression ring.001");
    perform(&mut app, hide, SemanticsAction::Activate);
    let show = eye(&app, leaf, "显示 Piston • compression ring.001");
    assert!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .hierarchy_state()
            .hidden
            .contains(&selected_node)
    );
    assert_eq!(
        tree(&app, |tree| tree.state().selected_key),
        Some(leaf_key.clone())
    );
    perform(&mut app, show, SemanticsAction::Activate);
    eye(&app, leaf, "隐藏 Piston • compression ring.001");
    assert!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .hierarchy_state()
            .hidden
            .is_empty()
    );

    perform(&mut app, search, SemanticsAction::SetValue(String::new()));
    assert_eq!(tree(&app, |tree| count_nodes(tree.roots())), 73);
    assert_eq!(
        semantic_node(&app, piston).unwrap().semantics.expanded,
        Some(false)
    );
    assert!(semantic_node(&app, leaf).is_none());
    assert_eq!(
        app.editor_documents
            .active_model_mut()
            .unwrap()
            .hierarchy_state()
            .selected
            .as_ref(),
        Some(&selected_node)
    );
    perform(&mut app, piston, SemanticsAction::Expand);
    assert_eq!(
        semantic_node(&app, leaf).unwrap().semantics.selected,
        Some(true)
    );
    assert_eq!(tree(&app, |tree| tree.state().selected_key), Some(leaf_key));
    assert_eq!(app.project_controller.image_authority_for_test(), authority);
    assert!(!session.has_unsaved_author_changes().unwrap());
    assert!(!app.project_controller.has_pending_author_operation());
    assert!(!app.project_controller.has_pending_publication());
}

include!("model_controls_tests.rs");
