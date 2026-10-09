//! Utility pages retire author input without releasing the open document's resources.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};

fn settle(controller: &mut ProjectController) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        if !controller.has_pending_operation() {
            break;
        }
        assert!(Instant::now() < deadline, "author operation timed out");
        std::thread::yield_now();
    }
}

fn document_fixture(
    name: &str,
    template: ProjectAssetTemplate,
    kind: EditorKind,
) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (temporary, mut controller) = super::tests::controller_fixture(name);
    let created = controller.create_asset(None, template);
    assert!(created.error_code.is_none(), "{created:?}");
    settle(&mut controller);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, editor)| *editor == kind)
        .unwrap()
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle(&mut controller);
    (temporary, controller, asset)
}

#[test]
fn utility_tab_preserves_scene_residency_and_rejects_hidden_scene_edits() {
    let (_temporary, mut controller, asset) = document_fixture(
        "UtilitySceneResidency",
        ProjectAssetTemplate::Scene,
        EditorKind::Scene,
    );
    let project = controller.current_project_id().unwrap();
    let snapshot = controller.scene.snapshot.clone().unwrap();
    let generation = controller.scene.generation.load(Ordering::Acquire);
    let revision = controller.document_revision;
    let retained_count = controller.scene.cached_snapshots.len();

    controller.suspend_author_surface();
    controller.suspend_author_surface();
    assert!(controller.author_surface_suspended());
    assert_eq!(controller.active_document(), None);
    assert!(!controller.scene_editor_active());
    assert_eq!(controller.active_scene_asset(), None);
    assert!(
        controller
            .scene_set_translation([1., 2., 3.])
            .error_code
            .is_some()
    );
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &snapshot
    ));
    assert!(Arc::ptr_eq(
        &controller.scene.cached_snapshots[&asset],
        &snapshot
    ));
    assert_eq!(controller.scene.cached_snapshots.len(), retained_count);
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        generation
    );
    assert_eq!(controller.document_revision, revision);

    let opened = controller.open_document(project, asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    assert!(!controller.author_surface_suspended());
    assert_eq!(controller.active_scene_asset(), Some(asset));
    assert!(!controller.has_pending_operation());
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &snapshot
    ));
    assert_eq!(
        controller.scene.generation.load(Ordering::Acquire),
        generation
    );
}

#[test]
fn utility_tab_hides_ui_author_context_without_discarding_its_document() {
    let (_temporary, mut controller, asset) = document_fixture(
        "UtilityUiResidency",
        ProjectAssetTemplate::Ui,
        EditorKind::Ui,
    );
    let project = controller.current_project_id().unwrap();
    let revision = controller.ui_snapshot().unwrap().document_revision;
    let retained = controller.ui_snapshot().unwrap() as *const _;
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.author_cursor().unwrap();
    let history = session.history_state().unwrap();
    let published = session.current_explorer_snapshot().unwrap().generation;
    let generation = controller.ui_view_generation_for_test();
    controller.suspend_author_surface();
    assert!(!controller.ui_editor_active());
    assert_eq!(controller.active_ui_asset(), None);
    assert!(controller.ui_snapshot().is_none());
    assert_eq!(controller.ui_view_generation_for_test(), generation);

    let opened = controller.open_document(project, asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    assert!(!controller.has_pending_operation());
    assert_eq!(
        controller.ui_snapshot().unwrap().document_revision,
        revision
    );
    assert_eq!(controller.ui_view_generation_for_test(), generation);
    assert_eq!(controller.ui_snapshot().unwrap() as *const _, retained);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published
    );
}

#[test]
fn utility_tab_retires_blueprint_context_but_consumes_an_already_confirmed_edit() {
    let (_temporary, mut controller, asset) = document_fixture(
        "UtilityBlueprintReceipt",
        ProjectAssetTemplate::Blueprint,
        EditorKind::Blueprint,
    );
    let context = controller.blueprint_edit_context().unwrap();
    let before_nodes = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .len();
    let action = || BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    };
    let dispatched = controller.apply_blueprint_edit(action());
    assert!(dispatched.error_code.is_none(), "{dispatched:?}");
    controller.suspend_author_surface();
    assert!(controller.blueprint_snapshot().is_none());
    assert!(controller.blueprint_edit_context().is_none());
    assert!(
        controller
            .apply_blueprint_edit(action())
            .error_code
            .is_some()
    );
    settle(&mut controller);
    assert!(controller.author_surface_suspended());
    assert_eq!(controller.active_document(), None);

    let opened = controller.open_document(context.project, asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle(&mut controller);
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.document.nodes.len(), before_nodes + 1);
    assert!(after.document_revision > context.document_revision);
}

#[test]
fn utility_suspension_preserves_empty_editor_selection_semantics() {
    let mut controller = ProjectController::new();
    assert!(controller.scene_editor_active());
    assert_eq!(controller.active_document(), None);
    controller.suspend_author_surface();
    assert!(!controller.scene_editor_active());
    controller.activate_editor("unknown");
    assert!(controller.author_surface_suspended());
    controller.activate_editor("editor-scene");
    assert!(!controller.author_surface_suspended());
    assert!(controller.scene_editor_active());
    assert_eq!(controller.active_document(), None);
}
