//! Project save must publish confirmed author data even without an active editor.
use super::*;
use cell_semantics::SemanticValue;

fn complete(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
}

#[test]
fn save_project_publishes_ui_after_its_document_is_closed_and_reopens_clean() {
    let (temporary, mut controller) = controller_fixture("ProjectSaveAll");
    let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    open_ui_for_test(&mut controller, asset);
    let created = controller.ui_create_widget("Label", None);
    complete(&mut controller, created);
    let label = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let selected = controller.ui_select_node(label);
    complete(&mut controller, selected);
    let edit = controller.ui_set_property("name", SemanticValue::Text("saved_by_project".into()));
    complete(&mut controller, edit);
    assert!(controller.ui_snapshot().unwrap().dirty);
    controller.close_document(asset);
    assert!(controller.active_document().is_none());
    let save = controller.save_project();
    complete(&mut controller, save);
    open_ui_for_test(&mut controller, asset);
    assert!(
        !controller.ui_snapshot().unwrap().dirty,
        "project save must publish dirty UI working copies"
    );
    let source = controller.session.as_ref().unwrap().clone();
    let closed = controller.close_project();
    complete(&mut controller, closed);
    retire_controller_for_reopen(controller, source);

    let mut reopened = ProjectController::new();
    let opened = reopened.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("ProjectSaveAll.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete(&mut reopened, opened);
    let opened = reopened.open_document(project, asset);
    complete(&mut reopened, opened);
    let snapshot = reopened.ui_snapshot().unwrap();
    assert!(!snapshot.dirty);
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&label].name,
        "saved_by_project"
    );
}


#[test]
fn save_project_empty_batch_is_success_without_revision_or_history_change() {
    let (_temporary, mut controller) = controller_fixture("EmptyProjectSave");
    let session = controller.session.as_ref().unwrap().clone();
    let before = session.current_explorer_snapshot().unwrap().generation;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    let document_revision = controller.document_revision;
    let save = controller.save_project();
    complete(&mut controller, save);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        before
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(controller.document_revision, document_revision);
}


#[test]
fn checkpoint_keeps_dirty_ui_and_project_save_publishes_it() {
    let (_temporary, mut controller) = controller_fixture("SaveVersusCheckpoint");
    let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    open_ui_for_test(&mut controller, asset);
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let selected = controller.ui_select_node(root);
    complete(&mut controller, selected);
    let renamed =
        controller.ui_set_property("name", SemanticValue::Text("confirmed_author_root".into()));
    complete(&mut controller, renamed);
    let saved_revision = controller.current_catalog().unwrap().assets[&asset].current_revision;
    let checkpoint = controller.create_checkpoint();
    complete(&mut controller, checkpoint);
    assert!(controller.ui_snapshot().unwrap().dirty);
    assert_eq!(
        controller.current_catalog().unwrap().assets[&asset].current_revision,
        saved_revision
    );
    let save = controller.save_project();
    complete(&mut controller, save);
    assert!(!controller.ui_snapshot().unwrap().dirty);
    assert_ne!(
        controller.current_catalog().unwrap().assets[&asset].current_revision,
        saved_revision
    );
}

#[test]
fn save_project_publishes_three_closed_author_documents_in_one_revision() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    let (temporary, mut controller) = controller_fixture("ClosedMixedSave");
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let bp: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
        .parse()
        .unwrap();
    let scene: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();

    // Structural creation still uses the production Scene command path in the feature harness.
    let opened = controller.open_document(project, scene);
    complete(&mut controller, opened);
    let created = controller.scene_create_entity();
    complete(&mut controller, created);
    let entity = controller.scene_selected_entity().unwrap();
    let renamed = controller.scene_rename_entity(entity, "Saved Scene");
    complete(&mut controller, renamed);
    controller.close_document(scene);

    open_ui_for_test(&mut controller, ui);
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let selected = controller.ui_select_node(root);
    complete(&mut controller, selected);
    let renamed = controller.ui_set_property("name", SemanticValue::Text("saved_ui_root".into()));
    complete(&mut controller, renamed);
    controller.close_document(ui);

    let opened = controller.open_document(project, bp);
    complete(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    complete(&mut controller, created);
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    let renamed = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Saved Blueprint".into()),
        },
    });
    complete(&mut controller, renamed);
    controller.close_document(bp);
    assert!(controller.active_document().is_none());
    let before = controller
        .session
        .as_ref()
        .unwrap()
        .current_explorer_snapshot()
        .unwrap()
        .generation;
    let save = controller.save_project();
    complete(&mut controller, save);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        before + 1
    );
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    drop(controller);

    let mut reopened = ProjectController::new();
    let opened = reopened.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("ClosedMixedSave.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    complete(&mut reopened, opened);
    assert_eq!(
        reopened
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        before + 1,
        "close/drain must not implicitly publish another project revision"
    );
    open_ui_for_test(&mut reopened, ui);
    assert!(!reopened.ui_snapshot().unwrap().dirty);
    assert_eq!(
        reopened
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&root]
            .name,
        "saved_ui_root"
    );
    let opened = reopened.open_document(project, bp);
    complete(&mut reopened, opened);
    assert!(!reopened.blueprint_snapshot().unwrap().dirty);
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Saved Blueprint"
    );
    let opened = reopened.open_document(project, scene);
    complete(&mut reopened, opened);
    assert!(!reopened.scene_snapshot().unwrap().author_dirty);
    assert_eq!(
        reopened.scene_snapshot().unwrap().scene.entities[&entity].name,
        "Saved Scene"
    );
}
