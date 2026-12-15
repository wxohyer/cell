use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};

#[test]
fn same_binding_busy_is_reprobed_without_implicit_capability_downgrade() {
    let (_temporary, mut controller) = controller_fixture("TransientCapabilityRetry");
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let inner = controller.session.take().unwrap();
    controller.session = Some(Arc::new(PublishedOnlyPort {
        inner,
        advertised_author: false,
        access_error: None,
        transient_busy: Some(busy.clone()),
    }));
    let binding = controller.session.clone().unwrap();
    assert_eq!(
        controller.ensure_bound_authoring().unwrap_err().code(),
        ProjectSessionErrorCode::Busy
    );
    assert!(controller.production_authoring_mode().is_err());
    busy.store(false, Ordering::SeqCst);
    let deadline = Instant::now() + Duration::from_secs(2);
    while controller.production_authoring_mode().is_err() {
        controller.poll_async();
        assert!(
            Instant::now() < deadline,
            "natural capability retry did not finish"
        );
        std::thread::yield_now();
    }
    assert!(Arc::ptr_eq(&binding, controller.session.as_ref().unwrap()));
    assert_eq!(
        controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::PublishedOnly
    );
    assert!(!controller.has_pending_author_operation());
}

#[test]
fn scene_save_rebase_uses_asset_metadata_after_unrelated_blueprint_suffix() {
    let (_temporary, mut controller, scene, _) =
        with_scene_assets(session_controller_fixture("PerAssetSaveLease"));
    let blueprint: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    open_scene_for_test(&mut controller, scene);
    let created = controller.scene_create_entity();
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let before_scene = controller.scene_snapshot().unwrap().clone();
    let opened = controller.open_document(project, blueprint);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: math::Vec2::ZERO,
        },
    });
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let before = controller.blueprint_snapshot().unwrap().clone();
    let node = before
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::Float)
        .unwrap()
        .id;
    let session = controller.session.clone().unwrap();
    let frozen = session.edit_cursor().unwrap();
    let saved = pollster::block_on(session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Freeze initial scene and graph".into(),
        before.project_revision,
        frozen,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        blueprint,
        before.graph,
        &before.document,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: cell_semantics::SemanticValue::Text("Later graph only".into()),
        },
    )
    .unwrap()
    .unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset: blueprint,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: plan.target,
                operation: plan.operation.parse().unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(before.document_revision),
                dry_run: false,
            },
        },
        "Later graph only".into(),
        saved.command.revision,
        frozen,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    controller.record_session_accepted(project, session.clone(), &accepted);
    assert!(controller.scene.session_author_cursors[&scene].seq > saved.saved_through.seq);
    let published = controller.apply_session_publication(
        project,
        session.clone(),
        "Consume saved prefix".into(),
        Ok(saved),
    );
    assert!(published.error_code.is_none(), "{published:?}");
    let after_scene = &controller.scene.cached_snapshots[&scene];
    assert_eq!(after_scene.author_revision, before_scene.author_revision);
    assert!(
        !after_scene.author_dirty,
        "unrelated suffix must not dirty an already saved Scene"
    );
    assert_eq!(after_scene.scene, before_scene.scene);
    assert!(
        controller.blueprint_snapshot().unwrap().dirty,
        "later own Blueprint suffix must survive"
    );
    let scene_meta = controller
        .current_session_author_metadata(scene, after_scene.project_revision)
        .unwrap();
    assert!(!scene_meta.dirty);
    let graph_meta = controller
        .current_session_author_metadata(blueprint, after_scene.project_revision)
        .unwrap();
    assert!(graph_meta.dirty);
}
