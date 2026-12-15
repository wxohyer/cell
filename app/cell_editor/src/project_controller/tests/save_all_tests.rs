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

#[cfg(feature = "memory-authoring-test")]
#[test]
fn ui_save_rebase_uses_asset_metadata_after_unrelated_cursor_advances() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectSessionEditStatus;
    use cell_semantics::SemanticActionRequest;

    let (_temporary, mut controller) = session_controller_fixture("UiSaveMetadata");
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let scene: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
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
    let renamed = controller.ui_set_property("name", SemanticValue::Text("Saved UI root".into()));
    complete(&mut controller, renamed);
    let before = controller.ui_snapshot().unwrap().clone();
    assert!(before.dirty);
    let session = controller.session.as_ref().unwrap().clone();
    let saved = pollster::block_on(session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Save UI frozen prefix".into(),
        before.project_revision,
        before.edit_cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(
        saved.command.status,
        cell_project::ProjectCommandStatus::Applied
    );

    // Model a delayed save receipt followed by a real unrelated accepted edit.
    // No view body is manufactured or installed outside the formal Session.
    let cursor = session.edit_cursor().unwrap();
    let other = pollster::block_on(
        session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset: scene,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: scene_editor::scene_root_ref(scene),
                    operation: "scene.entity_create".parse().unwrap(),
                    arguments: [(
                        "scene.name".parse().unwrap(),
                        SemanticValue::Text("Other asset edit".into()),
                    )]
                    .into(),
                    expected_revision: Some(0),
                    dry_run: false,
                },
            },
            "Unrelated accepted Scene edit".into(),
            saved.command.revision,
            cursor,
        ),
    )
    .unwrap();
    assert_eq!(other.status, ProjectSessionEditStatus::AcceptedInSession);
    controller.advance_session_ui_cursor(&other);
    let advanced = controller.ui_snapshot().unwrap();
    assert_eq!(advanced.edit_cursor, Some(other.to));
    assert!(other.to.seq > saved.saved_through.seq);
    assert!(advanced.dirty, "save receipt has not been consumed yet");

    controller.rebase_session_ui_publication(&saved);
    let rebased = controller.ui_snapshot().unwrap();
    assert_eq!(rebased.project_revision, saved.command.revision);
    assert_eq!(rebased.document_revision, before.document_revision);
    assert_eq!(rebased.document, before.document);
    assert_eq!(rebased.edit_cursor, Some(other.to));
    assert!(
        !rebased.dirty,
        "an unrelated later cursor cannot make this saved UI dirty"
    );
    let metadata = controller
        .current_session_author_metadata(ui, saved.command.revision)
        .unwrap();
    assert_eq!(metadata.document_revision, rebased.document_revision);
    assert!(!metadata.dirty);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        saved.command.revision.value()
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
    #[cfg(feature = "memory-authoring-test")]
    let publication_edges = controller.scene.publication_edges.clone();
    let save = controller.save_project();
    complete(&mut controller, save);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        before
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(controller.document_revision, document_revision);
    #[cfg(feature = "memory-authoring-test")]
    assert_eq!(controller.scene.publication_edges, publication_edges);
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn save_project_clean_published_ui_is_noop_without_advancing_publication_or_author_lease() {
    let (_temporary, mut controller) = session_controller_fixture("CleanPublishedProjectSave");
    controller.author_interaction_active = true;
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
        controller.ui_set_property("name", SemanticValue::Text("Already published UI".into()));
    complete(&mut controller, renamed);
    let saved = controller.save_project();
    complete(&mut controller, saved);

    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    assert!(cursor.seq > 0);
    let revision = session.current_explorer_snapshot().unwrap().generation;
    let history = session.history_state().unwrap();
    let published = controller.ui_snapshot().unwrap().clone();
    assert!(!published.dirty);
    assert_eq!(published.edit_cursor, Some(cursor));
    let pin = controller.current_catalog().unwrap().assets[&asset].current_revision;
    assert!(pin.is_some());
    let lease = controller
        .current_session_author_metadata(asset, published.project_revision)
        .unwrap();
    let publication_edges = controller.scene.publication_edges.clone();
    let document_revision = controller.document_revision;
    let model_generation = controller.model.generation;

    let noop = controller.save_project();
    complete(&mut controller, noop);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        revision
    );
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(controller.scene.publication_edges, publication_edges);
    assert_eq!(controller.document_revision, document_revision);
    assert_eq!(controller.model.generation, model_generation);
    assert_eq!(
        controller.current_catalog().unwrap().assets[&asset].current_revision,
        pin
    );
    let after = controller.ui_snapshot().unwrap();
    assert_eq!(after.project, published.project);
    assert_eq!(after.asset, published.asset);
    assert_eq!(after.project_revision, published.project_revision);
    assert_eq!(after.document_revision, published.document_revision);
    assert_eq!(after.edit_cursor, published.edit_cursor);
    assert_eq!(after.document, published.document);
    assert!(!after.dirty);
    let after_lease = controller
        .current_session_author_metadata(asset, after.project_revision)
        .unwrap();
    assert_eq!(after_lease.cursor, lease.cursor);
    assert_eq!(after_lease.document_revision, lease.document_revision);
    assert_eq!(after_lease.dirty, lease.dirty);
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
    #[cfg(feature = "memory-authoring-test")]
    {
        controller.enable_blueprint_session_edits_for_test();
        controller.enable_ui_session_edits_for_test();
        controller.enable_scene_session_edits_for_test().unwrap();
    }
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
    #[cfg(feature = "memory-authoring-test")]
    let source = {
        let session = controller.session.as_ref().unwrap();
        let cursor = session.edit_cursor().unwrap();
        let revision = cell_project::ProjectRevision::new(before + 1);
        for asset in [ui, bp, scene] {
            let metadata = controller
                .current_session_author_metadata(asset, revision)
                .unwrap();
            assert_eq!(metadata.cursor, cursor);
            assert!(
                !metadata.dirty,
                "close requires every confirmed document to be saved"
            );
        }
        assert_eq!(
            controller
                .session_recovery
                .synced_seq(project, cursor.session),
            Some(cursor.seq)
        );
        assert!(!controller.has_pending_operation());
        assert!(!controller.has_pending_publication());
        let weak = Arc::downgrade(session);
        eprintln!(
            "Observed saved_close phase=before_close project={project} cursor={cursor:?} refs={} recovery_work={} synced={:?}",
            weak.strong_count(),
            controller.session_recovery.has_work(),
            controller
                .session_recovery
                .synced_seq(project, cursor.session),
        );
        weak
    };
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    #[cfg(feature = "memory-authoring-test")]
    {
        eprintln!(
            "Observed saved_close phase=after_close project={project} refs={} recovery_work={} background_poll={}",
            source.strong_count(),
            controller.session_recovery.has_work(),
            controller.needs_background_poll(),
        );
        // Closing the binding is distinct from draining a native recovery worker.
        // Consume its original replies without permitting an implicit publication.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(outcome) = controller.poll_async_without_publication() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
            }
            if !controller.session_recovery.has_work() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "saved source recovery task did not drain"
            );
            std::thread::yield_now();
        }
        eprintln!(
            "Observed saved_close phase=after_drain project={project} refs={} recovery_work={}",
            source.strong_count(),
            controller.session_recovery.has_work(),
        );
        assert_eq!(
            source.strong_count(),
            0,
            "closed clean source must release its write lease after tasks drain"
        );
    }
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
