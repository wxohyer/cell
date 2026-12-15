//! Feature-gated GUI/Controller protocol checks for the one ProjectSession.
use super::*;

#[cfg(feature = "memory-authoring-test")]
#[test]
fn actual_blueprint_adapter_accepts_in_memory_then_saves_and_reopens() {
    use blueprint_editor::{BlueprintProjectAdapter, author_commands::BlueprintAuthorPlan};
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectSessionEditStatus;
    use cell_semantics::{SemanticActionRequest, SemanticValue};

    let (temporary, mut controller) = session_controller_fixture("MemoryBlueprintHost");
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: crate::blueprint_actions::BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    drain_scene_tasks(&mut controller, created);
    let baseline = controller.blueprint_snapshot().unwrap().clone();
    let node = baseline.document.nodes[0].id;
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        baseline.graph,
        &baseline.document,
        crate::blueprint_actions::BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Accepted in session".into()),
        },
    )
    .unwrap()
    .unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: plan.target,
                operation: plan.operation.parse().unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(baseline.document_revision),
                dry_run: false,
            },
        },
        "Edit Blueprint in session".into(),
        baseline.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(accepted.to.seq, cursor.seq + 1);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        baseline.project_revision.value(),
        "an accepted edit must not publish the project Head",
    );
    let image = session
        .session_author_image(
            project,
            asset,
            baseline.project_revision,
            accepted.to,
            8 * 1024 * 1024,
        )
        .unwrap();
    let graph = BlueprintProjectAdapter::new()
        .decode_graph(&image.document.bytes, Some(baseline.graph))
        .unwrap()
        .1;
    assert_eq!(graph.node(node).unwrap().title, "Accepted in session");

    let saved = pollster::block_on(session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Save Blueprint session".into(),
        baseline.project_revision,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert_eq!(saved.saved_through, accepted.to);
    retire_controller_for_reopen(controller, session);

    let mut reopened = ProjectController::new();
    reopened.set_isolated_user_state_provider_for_test(temporary.path().join("user-state"));
    let root = temporary.path().join("MemoryBlueprintHost.cell");
    let opened = reopened.open_session_project_for_test(&root, ProjectAccessMode::Writable);
    let results = drain_scene_tasks(&mut reopened, opened);
    assert!(
        results.iter().all(|outcome| outcome.error_code.is_none()),
        "reopen project: {results:?}"
    );
    let opened = reopened.open_document(project, asset);
    let results = drain_scene_tasks(&mut reopened, opened);
    assert!(
        results.iter().all(|outcome| outcome.error_code.is_none()),
        "reopen Blueprint: {results:?}"
    );
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Accepted in session"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn blueprint_controller_session_edit_reprojects_before_explicit_save() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use cell_semantics::SemanticValue;

    let (temporary, mut controller) = session_controller_fixture("MemoryBlueprintGui");
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    let opened = controller.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let baseline = controller.blueprint_snapshot().unwrap().project_revision;
    let baseline_cursor = controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap();
    let baseline_author_revision = controller.blueprint_snapshot().unwrap().document_revision;
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );

    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    let edited = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Immediate title".into()),
        },
    });
    assert!(
        drain_scene_tasks(&mut controller, edited)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let displayed = controller.blueprint_snapshot().unwrap();
    assert_eq!(
        displayed.document.node(node).unwrap().title,
        "Immediate title"
    );
    assert_eq!(displayed.project_revision, baseline);
    assert_eq!(
        displayed.edit_cursor.unwrap().session,
        baseline_cursor.session
    );
    assert_eq!(displayed.edit_cursor.unwrap().seq, baseline_cursor.seq + 2);
    assert_eq!(displayed.document_revision, baseline_author_revision + 2);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        baseline.value()
    );

    let undone = controller.execute(
        ProjectCommand::Undo,
        "撤销 Blueprint 会话编辑",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, undone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_ne!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Immediate title"
    );
    let redone = controller.execute(
        ProjectCommand::Redo,
        "重做 Blueprint 会话编辑",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, redone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Immediate title"
    );

    let saved = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Save,
    });
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let source = controller.session.as_ref().unwrap().clone();
    retire_controller_for_reopen(controller, source);
    let mut reopened = ProjectController::new();
    let root = temporary.path().join("MemoryBlueprintGui.cell");
    let opened = reopened.open_session_project_for_test(&root, ProjectAccessMode::Writable);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let opened = reopened.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Immediate title"
    );
}

fn drain_document_recovery(controller: &mut ProjectController) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.document_recovery.needs_poll() {
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        assert!(Instant::now() < deadline, "document recovery did not drain");
        std::thread::yield_now();
    }
}

fn pending_blueprint_recovery(
    name: &str,
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    std::sync::mpsc::Sender<()>,
) {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};

    let (temporary, mut controller) = controller_fixture(name);
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    drain_document_recovery(&mut controller);
    // Publish the empty graph as a distinct Saved baseline for the recovery checks.
    let saved = controller.save_project();
    let outcomes = drain_scene_tasks(&mut controller, saved);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    drain_document_recovery(&mut controller);
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let session = controller.session.as_ref().unwrap().clone();
    let documents = session.document_session().unwrap();
    let before = documents.current_open_document(asset).unwrap();
    let before_history = documents.document_history(before.baseline).unwrap();
    let before_cursor = session.author_cursor().unwrap().unwrap();
    let baseline = documents.state().unwrap();
    assert!(!baseline.dirty);
    assert_eq!(baseline.recovery_synced, baseline.author);

    // Hold only the real document recovery worker. The author command and read
    // projection must complete while the edit is still short of RecoverySynced.
    let (release, wait) = std::sync::mpsc::channel();
    let wait = std::sync::Mutex::new(Some(wait));
    controller.document_recovery.tasks =
        ProjectTaskHost::with_spawner(Arc::new(move |name, task| {
            let wait = wait.lock().unwrap().take().unwrap();
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    if wait.recv().is_ok() {
                        task();
                    }
                })
                .map(|_| ())
        }));
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    let outcomes = drain_scene_tasks(&mut controller, created);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let cursor = session.author_cursor().unwrap().unwrap();
    assert_eq!(cursor.session, before_cursor.session);
    assert_eq!(cursor.seq, before_cursor.seq + 1);
    let accepted = documents.current_open_document(asset).unwrap();
    assert_eq!(
        accepted.baseline.document_revision(),
        before.baseline.document_revision() + 1
    );
    assert_eq!(
        controller.blueprint_snapshot().unwrap().document_revision,
        accepted.baseline.document_revision()
    );
    assert_eq!(
        documents
            .document_history(accepted.baseline)
            .unwrap()
            .undo_len,
        before_history.undo_len + 1
    );
    let state = documents.state().unwrap();
    assert_eq!(state.author, cursor.seq);
    assert_eq!(state.recovery_synced, baseline.recovery_synced);
    assert_eq!(state.saved_through, baseline.saved_through);
    assert!(state.dirty);
    assert!(controller.document_recovery.publishing_for(&session));
    assert!(
        !controller.has_pending_operation(),
        "recovery must not occupy the author task gate"
    );
    (temporary, controller, asset, release)
}

#[test]
fn accepted_blueprint_edit_flushes_recovery_on_independent_task_lane() {
    let (_temporary, mut controller, asset, release) =
        pending_blueprint_recovery("MemoryRecoveryHost");
    let session = controller.session.as_ref().unwrap().clone();
    let documents = session.document_session().unwrap();
    let cursor = session.author_cursor().unwrap().unwrap();
    let accepted = documents.state().unwrap();
    release.send(()).unwrap();
    drain_document_recovery(&mut controller);
    assert_eq!(session.author_cursor().unwrap(), Some(cursor));
    let state = documents.state().unwrap();
    assert_eq!(state.recovery_synced, cursor.seq);
    assert_eq!(state.saved_through, accepted.saved_through);
    assert!(state.dirty);
    let status = session
        .query_session_lifecycle(
            session.manifest().project_id,
            cell_project::ProjectRevision::new(accepted.saved_through),
            cursor,
        )
        .unwrap();
    assert_eq!(status.recovery_synced, cursor);
    assert!(status.unpublished && !status.fully_published);
    let saved = pollster::block_on(documents.open_saved_document(asset)).unwrap();
    let author = documents.current_open_document(asset).unwrap();
    assert_ne!(author.working.encode(), saved.working.encode());
}

#[test]
fn project_switch_drains_the_old_session_recovery_without_touching_new_project() {
    let (temporary, mut controller, asset, release) =
        pending_blueprint_recovery("MemoryRecoverySwitch");
    let old = controller.session.as_ref().unwrap().clone();
    let old_project = old.manifest().project_id;
    let documents = old.document_session().unwrap();
    let accepted = documents.state().unwrap();
    let body = documents
        .current_open_document(asset)
        .unwrap()
        .working
        .encode();
    let other_path = temporary.path().join("Other.cell");
    let other = ProjectSelection::NativePath(other_path.to_string_lossy().into_owned());
    // v3 requires the original receipt to drain before a project can be replaced.
    let blocked = controller.create_project(other.clone());
    assert_eq!(
        blocked.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::Busy
        ))
    );
    assert_eq!(controller.current_project_id(), Some(old_project));
    assert!(!other_path.exists());
    release.send(()).unwrap();
    drain_document_recovery(&mut controller);
    let synced = documents.state().unwrap();
    assert_eq!(synced.recovery_synced, accepted.author);
    assert_eq!(synced.saved_through, accepted.saved_through);
    assert!(synced.dirty);
    let closed = controller.close_project();
    assert!(
        closed.error_code.is_none() && closed.model_changed,
        "{closed:?}"
    );
    drop(old);
    let opened = controller.create_project(other);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    let other_project = controller.current_project_id().unwrap();
    assert_ne!(other_project, old_project);
    let current = controller.session.as_ref().unwrap().clone();
    let initial = current.document_session().unwrap().state().unwrap();
    assert!(!initial.dirty);

    // Cold-open through a fresh provider. v3 restores the synchronized author
    // directly, while Saved must still select the original graph.
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("reader"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let reopened = pollster::block_on(provider.open_document_project(
        ProjectLocator::DesktopPath(temporary.path().join("MemoryRecoverySwitch.cell")),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    let author = pollster::block_on(reopened.open_document(asset)).unwrap();
    assert_eq!(author.baseline.project(), old_project);
    assert_eq!(reopened.state().unwrap(), synced);
    assert_eq!(author.working.encode(), body);
    let saved = pollster::block_on(reopened.open_saved_document(asset)).unwrap();
    assert_ne!(saved.working.encode(), body);
    assert_eq!(controller.current_project_id(), Some(other_project));
    assert_eq!(
        current.document_session().unwrap().state().unwrap(),
        initial
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn blueprint_controller_rejects_stale_cursor_then_reads_accepted_authority() {
    use blueprint_editor::author_commands::BlueprintAuthorPlan;
    use cell_id::IdGeneratorExt;
    use cell_semantics::{SemanticActionRequest, SemanticValue};

    let (_temporary, mut controller) = session_controller_fixture("MemoryBlueprintStale");
    let asset: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let project = controller.current_project_id().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    let opened = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, opened);
    let created = controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: crate::blueprint_actions::BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    drain_scene_tasks(&mut controller, created);
    let stale = controller.blueprint_snapshot().unwrap().clone();
    let node = stale.document.nodes[0].id;
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        stale.graph,
        &stale.document,
        crate::blueprint_actions::BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Outside".into()),
        },
    )
    .unwrap()
    .unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    let external = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: plan.target,
                operation: plan.operation.parse().unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(stale.document_revision),
                dry_run: false,
            },
        },
        "external accepted edit".into(),
        stale.project_revision,
        stale.edit_cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(
        external.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let attempted =
        controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: crate::blueprint_actions::BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Stale".into()),
            },
        });
    let outcomes = drain_scene_tasks(&mut controller, attempted);
    assert!(outcomes.iter().any(|outcome| outcome.error_code
        == Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))));
    if let Some(refreshed) = controller.start_blueprint_refresh() {
        drain_scene_tasks(&mut controller, refreshed);
    }
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Outside"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn actual_ui_slot_adapter_accepts_in_memory_then_saves_and_reopens() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectSessionEditStatus;
    use cell_semantics::{SemanticActionRequest, SemanticPath, SemanticRef, SemanticValue};
    use ui_editor::{author_commands::UiAuthorCommandPlan, layout_document::StoredSlot};

    let (temporary, mut controller) = session_controller_fixture("MemoryUiHost");
    let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, opened);
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let created = controller.ui_create_widget("Button", Some(root));
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let baseline = controller.ui_snapshot().unwrap().clone();
    let child = baseline
        .document
        .as_ref()
        .unwrap()
        .nodes
        .keys()
        .copied()
        .find(|id| *id != root)
        .unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                ),
                operation: "ui.property_set".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([
                    (
                        "ui.property_name".parse().unwrap(),
                        SemanticValue::Text("name".into()),
                    ),
                    (
                        "ui.property_value".parse().unwrap(),
                        SemanticValue::Text("Session UI".into()),
                    ),
                ]),
                expected_revision: Some(baseline.document_revision),
                dry_run: false,
            },
        },
        "Edit UI in session".into(),
        baseline.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        baseline.project_revision.value()
    );
    let image = session
        .session_author_image(
            project,
            asset,
            baseline.project_revision,
            accepted.to,
            8 * 1024 * 1024,
        )
        .unwrap();
    let layout = ui_editor::UiProjectAdapter::new()
        .decode_layout(&image.document.bytes)
        .unwrap();
    assert_eq!(layout.nodes[&root].name, "Session UI");
    let slot = ui_editor::slot_inspector::parse_slot_field(
        *layout.layout(child).unwrap(),
        "item.margin.left",
        "42",
    )
    .unwrap();
    assert!(matches!(slot, StoredSlot::Overlay { .. }));
    let plan = UiAuthorCommandPlan::layout_set(Some(asset), vec![(child, slot)]).unwrap();
    let accepted_slot = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    SemanticPath::new(format!("ui/widget/{child}")).unwrap(),
                ),
                operation: plan.operation.parse().unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(image.document.revision),
                dry_run: false,
            },
        },
        "Edit UI Slot in session".into(),
        baseline.project_revision,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(
        accepted_slot.status,
        ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(accepted_slot.to.seq, accepted.to.seq + 1);
    let image = session
        .session_author_image(
            project,
            asset,
            baseline.project_revision,
            accepted_slot.to,
            8 * 1024 * 1024,
        )
        .unwrap();
    let layout = ui_editor::UiProjectAdapter::new()
        .decode_layout(&image.document.bytes)
        .unwrap();
    assert_eq!(layout.nodes[&root].name, "Session UI");
    assert_eq!(layout.layout(child), Some(&slot));
    let saved = pollster::block_on(session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Save UI session".into(),
        baseline.project_revision,
        accepted_slot.to,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert_eq!(saved.saved_through, accepted_slot.to);
    drop(session);
    drop(controller);

    let mut reopened = ProjectController::new();
    let root_path = temporary.path().join("MemoryUiHost.cell");
    let opened = reopened.open_session_project_for_test(&root_path, ProjectAccessMode::Writable);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let opened = reopened.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        reopened
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&root]
            .name,
        "Session UI"
    );
    assert_eq!(
        reopened
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(child),
        Some(&slot)
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn ui_controller_session_edits_reproject_undo_and_save_once() {
    use cell_semantics::SemanticValue;

    let (temporary, mut controller) = session_controller_fixture("MemoryUiGui");
    let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    controller.enable_ui_session_edits_for_test();
    let opened = controller.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut controller, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let baseline = controller.ui_snapshot().unwrap().project_revision;
    let baseline_cursor = controller.ui_snapshot().unwrap().edit_cursor.unwrap();
    let baseline_author_revision = controller.ui_snapshot().unwrap().document_revision;
    assert!(controller.ui_snapshot().unwrap().edit_cursor.is_some());
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let created = controller.ui_create_widget("Button", Some(root));
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let child = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Button")
        .unwrap()
        .id;
    let selected = controller.ui_select_node(child);
    assert!(selected.error_code.is_none());
    let edited = controller.ui_set_property("name", SemanticValue::Text("Session Button".into()));
    assert!(
        drain_scene_tasks(&mut controller, edited)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let snapshot = controller.ui_snapshot().unwrap();
    assert_eq!(
        snapshot.document.as_ref().unwrap().nodes[&child].name,
        "Session Button"
    );
    assert_eq!(snapshot.project_revision, baseline);
    assert_eq!(
        snapshot.edit_cursor.unwrap().session,
        baseline_cursor.session
    );
    assert_eq!(snapshot.edit_cursor.unwrap().seq, baseline_cursor.seq + 2);
    assert_eq!(snapshot.document_revision, baseline_author_revision + 2);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        baseline.value()
    );
    let undone = controller.execute(
        ProjectCommand::Undo,
        "撤销 UI 会话编辑",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, undone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_ne!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&child]
            .name,
        "Session Button"
    );
    let redone = controller.execute(
        ProjectCommand::Redo,
        "重做 UI 会话编辑",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, redone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&child]
            .name,
        "Session Button"
    );
    let slot = *controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .layout(child)
        .unwrap();
    let wider = ui_editor::slot_inspector::parse_slot_field(slot, "item.width", "120px").unwrap();
    let resized = controller.ui_set_layout(wider);
    assert!(
        drain_scene_tasks(&mut controller, resized)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(child),
        Some(&wider)
    );
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let source = controller.session.as_ref().unwrap().clone();
    retire_controller_for_reopen(controller, source);

    let mut reopened = ProjectController::new();
    let path = temporary.path().join("MemoryUiGui.cell");
    let opened = reopened.open_session_project_for_test(&path, ProjectAccessMode::Writable);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let opened = reopened.open_document(project, asset);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        reopened
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&child]
            .name,
        "Session Button"
    );
    assert_eq!(
        reopened
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(child),
        Some(&wider)
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn ui_session_duplicate_keeps_created_selection() {
    let (_temporary, mut controller) = session_controller_fixture("MemoryUiDuplicate");
    let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    controller.enable_ui_session_edits_for_test();
    let opened = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, opened);
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let created = controller.ui_create_widget("Button", Some(root));
    drain_scene_tasks(&mut controller, created);
    let original = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Button")
        .unwrap()
        .id;
    let selected = controller.ui_select_node(original);
    assert!(selected.error_code.is_none());
    let duplicated = controller.ui_duplicate_nodes(vec![original]);
    assert!(
        drain_scene_tasks(&mut controller, duplicated)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let selected = controller.ui_selected_node().unwrap();
    assert_ne!(selected, original);
    assert!(
        controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .contains_key(&selected)
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn three_editors_share_one_session_save_all_without_cross_tab_loss() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use cell_semantics::SemanticValue;

    let (temporary, mut controller) = session_controller_fixture("MemoryMixedEditors");
    let blueprint: AssetId =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let scene: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, scene);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller opened: {outcomes:?}"
    );
    let created = controller.scene_create_entity();
    let outcomes = drain_scene_tasks(&mut controller, created);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller created: {outcomes:?}"
    );
    let scene_entity = controller.scene_selected_entity().unwrap();
    controller.enable_blueprint_session_edits_for_test();
    controller.enable_ui_session_edits_for_test();
    let opened = controller.open_document(project, blueprint);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller opened: {outcomes:?}"
    );
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    let outcomes = drain_scene_tasks(&mut controller, created);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller created: {outcomes:?}"
    );
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    let edited = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Shared save BP".into()),
        },
    });
    let outcomes = drain_scene_tasks(&mut controller, edited);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller edited: {outcomes:?}"
    );
    let published = controller.blueprint_snapshot().unwrap().project_revision;

    let opened = controller.open_document(project, ui);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller opened: {outcomes:?}"
    );
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let edited = controller.ui_select_node(root);
    assert!(edited.error_code.is_none());
    let edited = controller.ui_set_property("name", SemanticValue::Text("Shared save UI".into()));
    let outcomes = drain_scene_tasks(&mut controller, edited);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller edited: {outcomes:?}"
    );
    assert_eq!(
        controller.ui_snapshot().unwrap().project_revision,
        published
    );
    let opened = controller.open_document(project, scene);
    let outcomes = drain_scene_tasks(&mut controller, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller opened: {outcomes:?}"
    );
    controller.enable_scene_session_edits_for_test().unwrap();
    let renamed = controller.scene_rename_entity(scene_entity, "Shared save Scene");
    let outcomes = drain_scene_tasks(&mut controller, renamed);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor controller renamed: {outcomes:?}"
    );
    assert_eq!(
        controller.scene_snapshot().unwrap().project_revision,
        published
    );
    let source = controller.session.as_ref().unwrap().clone();
    let save_cursor = source.edit_cursor().unwrap();
    let saved = controller.save_project();
    let save_outcomes = drain_scene_tasks(&mut controller, saved);
    assert!(
        save_outcomes
            .iter()
            .all(|outcome| outcome.error_code.is_none()),
        "mixed-editor Save failed: {save_outcomes:?}"
    );
    // Publication and remaining original-source host receipts must settle before cold Open.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while controller.needs_background_poll() {
        if let Some(outcome) = controller.poll_async_without_publication() {
            assert!(
                outcome.error_code.is_none(),
                "mixed-editor post-Save drain: {outcome:?}"
            );
        }
        assert!(
            std::time::Instant::now() < deadline,
            "mixed-editor post-Save drain timed out: author={} publication={}",
            controller.has_pending_operation(),
            controller.has_pending_publication(),
        );
        std::thread::yield_now();
    }
    assert_eq!(source.edit_cursor().unwrap(), save_cursor);
    assert!(
        source
            .session_is_fully_published(project, save_cursor)
            .unwrap_or_else(|error| panic!("mixed-editor publication proof: {error:?}")),
        "mixed-editor fixture still has unpublished accepted author state"
    );
    let closed = controller.close_project();
    let close_outcomes = drain_scene_tasks(&mut controller, closed);
    assert!(
        close_outcomes
            .iter()
            .all(|outcome| outcome.error_code.is_none()),
        "mixed-editor Close failed: {close_outcomes:?}"
    );
    assert_eq!(controller.current_project_id(), None);
    drop(controller);
    drop(source);

    let mut reopened = ProjectController::new();
    let path = temporary.path().join("MemoryMixedEditors.cell");
    let opened = reopened.open_session_project_for_test(&path, ProjectAccessMode::Writable);
    let open_outcomes = drain_scene_tasks(&mut reopened, opened);
    assert!(
        open_outcomes
            .iter()
            .all(|outcome| outcome.error_code.is_none()),
        "mixed-editor cold Open path={} project={project}: {open_outcomes:?}",
        path.display(),
    );
    assert_eq!(reopened.current_project_id(), Some(project));
    let opened = reopened.open_document(project, blueprint);
    let outcomes = drain_scene_tasks(&mut reopened, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor reopened opened: {outcomes:?}"
    );
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Shared save BP"
    );
    let opened = reopened.open_document(project, ui);
    let outcomes = drain_scene_tasks(&mut reopened, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor reopened opened: {outcomes:?}"
    );
    assert_eq!(
        reopened
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&root]
            .name,
        "Shared save UI"
    );
    let opened = reopened.open_document(project, scene);
    let outcomes = drain_scene_tasks(&mut reopened, opened);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "mixed-editor reopened opened: {outcomes:?}"
    );
    assert_eq!(
        reopened.scene_snapshot().unwrap().scene.entities[&scene_entity].name,
        "Shared save Scene"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn actual_scene_adapter_accepts_in_memory_then_saves_and_reopens() {
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectSessionEditStatus;
    use cell_semantics::{SemanticActionRequest, SemanticValue};

    let (temporary, mut controller, scene_asset, _) =
        with_scene_assets(session_controller_fixture("MemorySceneHost"));
    open_scene_for_test(&mut controller, scene_asset);
    let created = controller.scene_create_entity();
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let entity = controller.scene_selected_entity().unwrap();
    let baseline = controller.scene_snapshot().unwrap().clone();
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset: scene_asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: scene_editor::entity_ref(scene_asset, entity),
                operation: "scene.entity_rename".parse().unwrap(),
                arguments: std::collections::BTreeMap::from([(
                    "scene.name".parse().unwrap(),
                    SemanticValue::Text("Session Engine".into()),
                )]),
                expected_revision: Some(baseline.author_revision),
                dry_run: false,
            },
        },
        "Edit Scene in session".into(),
        baseline.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        baseline.project_revision.value()
    );
    let image = session
        .session_author_image(
            baseline.project,
            scene_asset,
            baseline.project_revision,
            accepted.to,
            8 * 1024 * 1024,
        )
        .unwrap();
    let scene = scene_editor::SceneProjectAdapter::new()
        .decode(&image.document.bytes)
        .unwrap();
    assert_eq!(scene.entities[&entity].name, "Session Engine");
    let saved = pollster::block_on(session.save_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Save Scene session".into(),
        baseline.project_revision,
        accepted.to,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    drop(session);
    drop(controller);

    let mut reopened = ProjectController::new();
    let root_path = temporary.path().join("MemorySceneHost.cell");
    let opened = reopened.open_session_project_for_test(&root_path, ProjectAccessMode::Writable);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    open_scene_for_test(&mut reopened, scene_asset);
    assert_eq!(
        reopened.scene_snapshot().unwrap().scene.entities[&entity].name,
        "Session Engine"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn scene_controller_scalar_edits_reproject_and_save() {
    let (temporary, mut controller, scene_asset, _) =
        with_scene_assets(session_controller_fixture("MemorySceneGui"));
    open_scene_for_test(&mut controller, scene_asset);
    let created = controller.scene_create_entity();
    assert!(
        drain_scene_tasks(&mut controller, created)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let entity = controller.scene_selected_entity().unwrap();
    let before = controller.scene_snapshot().unwrap().clone();
    controller.enable_scene_session_edits_for_test().unwrap();
    let renamed = controller.scene_rename_entity(entity, "Session Engine");
    assert!(
        drain_scene_tasks(&mut controller, renamed)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let after_rename = controller.scene_snapshot().unwrap();
    assert_eq!(after_rename.scene.entities[&entity].name, "Session Engine");
    assert_eq!(after_rename.project_revision, before.project_revision);
    let mut transform = *after_rename.scene.transform(entity).unwrap();
    transform.translation[0] = 2.5;
    let moved = controller.scene_set_transform(transform);
    assert!(
        drain_scene_tasks(&mut controller, moved)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation[0],
        2.5
    );
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        before.project_revision.value()
    );
    let undone = controller.execute(
        ProjectCommand::Undo,
        "撤销 Scene 会话编辑",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, undone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation[0],
        0.0
    );
    let redone = controller.execute(
        ProjectCommand::Redo,
        "重做 Scene 会话编辑",
        CommandCompletionEffects::default(),
    );
    assert!(
        drain_scene_tasks(&mut controller, redone)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation[0],
        2.5
    );
    let saved = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, saved)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let project = controller.current_project_id().unwrap();
    drop(controller);

    let mut reopened = ProjectController::new();
    let path = temporary.path().join("MemorySceneGui.cell");
    let opened = reopened.open_session_project_for_test(&path, ProjectAccessMode::Writable);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let opened = reopened.open_document(project, scene_asset);
    assert!(
        drain_scene_tasks(&mut reopened, opened)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        reopened.scene_snapshot().unwrap().scene.entities[&entity].name,
        "Session Engine"
    );
    assert_eq!(
        reopened
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation[0],
        2.5
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn scene_session_transform_retains_loaded_model_blocks() {
    let (_temporary, mut controller, scene_asset, other_scene) =
        with_scene_assets(session_controller_fixture("MemorySceneResourceReuse"));
    open_scene_for_test(&mut controller, scene_asset);
    let imported = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
    assert!(
        drain_scene_tasks(&mut controller, imported)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let prefab = controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == AssetKind::Prefab)
        .unwrap()
        .id;
    let target = controller.scene_drop_target_id().unwrap();
    let dropped = controller.scene_drop_resource(
        &target,
        eui_components::ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: prefab.to_string(),
        },
    );
    assert!(
        drain_scene_tasks(&mut controller, dropped)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let before = controller.scene_snapshot().unwrap().clone();
    assert!(!before.blocks.is_empty());
    let entity = *before.scene.roots.first().unwrap();
    controller.enable_scene_session_edits_for_test().unwrap();
    let moved = controller.scene_rename_entity(entity, "Retained blocks");
    assert!(
        drain_scene_tasks(&mut controller, moved)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let after = controller.scene_snapshot().unwrap();
    assert_eq!(after.scene.entities[&entity].name, "Retained blocks");
    assert_eq!(after.blocks.len(), before.blocks.len());
    for (id, bytes) in &before.blocks {
        assert!(
            Arc::ptr_eq(bytes, &after.blocks[id]),
            "same model payload must remain resident"
        );
    }
    assert_eq!(after.project_revision, before.project_revision);
    let key = controller.scene_request_key().unwrap();
    controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(Arc::new(before.clone())),
    });
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities[&entity].name,
        "Retained blocks",
        "a published-Head read cannot replace accepted session state"
    );
    let project = controller.current_project_id().unwrap();
    let switched = controller.open_document(project, other_scene);
    assert!(
        drain_scene_tasks(&mut controller, switched)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let returned = controller.open_document(project, scene_asset);
    assert!(
        drain_scene_tasks(&mut controller, returned)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    let retained = controller.scene_snapshot().unwrap();
    assert_eq!(retained.scene.entities[&entity].name, "Retained blocks");
    for (id, bytes) in &before.blocks {
        assert!(Arc::ptr_eq(bytes, &retained.blocks[id]));
    }
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn accepted_scene_receipt_after_tab_switch_updates_its_retained_view_only() {
    use cell_id::IdGeneratorExt;

    let (_temporary, mut controller, scene_asset, other_scene) =
        with_scene_assets(session_controller_fixture("MemorySceneLate"));
    open_scene_for_test(&mut controller, scene_asset);
    let created = controller.scene_create_entity();
    drain_scene_tasks(&mut controller, created);
    let entity = controller.scene_selected_entity().unwrap();
    controller.enable_scene_session_edits_for_test().unwrap();
    let old = controller.scene_snapshot().unwrap().clone();
    let key = controller.scene_request_key().unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = controller.scene.session_cursor.unwrap();
    let command = scene_editor::plan_scene_scalar_edit(
        scene_asset,
        &old.scene,
        old.author_revision,
        &SceneEditRequest::RenameEntity {
            entity,
            name: "Late accepted".into(),
        },
        &mut cell_id::SystemIdGenerator,
    )
    .unwrap()
    .unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        command,
        "late Scene edit".into(),
        old.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let image = session
        .session_author_image(
            key.project,
            key.scene,
            old.project_revision,
            accepted.to,
            scene_editor::SceneSnapshotLimits::default().max_author_bytes,
        )
        .unwrap();
    let delivered = Arc::new(
        old.with_scalar_author_body(
            &image.document.bytes,
            image.document.revision,
            image.document.dirty,
            cell_3d::projection::ProjectionLimits::default(),
        )
        .unwrap(),
    );
    let switched = controller.open_document(key.project, other_scene);
    drain_scene_tasks(&mut controller, switched);
    controller.apply_task_event(ProjectTaskEvent::SceneSessionEditCompleted {
        key,
        session,
        label: "late Scene edit".into(),
        result: Ok(Some(accepted)),
        delivery: Some(Ok(delivered)),
    });
    assert_eq!(controller.active_scene_asset(), Some(other_scene));
    let returned = controller.open_document(key.project, scene_asset);
    drain_scene_tasks(&mut controller, returned);
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities[&entity].name,
        "Late accepted"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn scene_stale_cursor_rejects_old_edit_and_resyncs_session_authority() {
    use cell_id::IdGeneratorExt;

    let (_temporary, mut controller, scene_asset, _) =
        with_scene_assets(session_controller_fixture("MemorySceneStale"));
    open_scene_for_test(&mut controller, scene_asset);
    let created = controller.scene_create_entity();
    drain_scene_tasks(&mut controller, created);
    let entity = controller.scene_selected_entity().unwrap();
    controller.enable_scene_session_edits_for_test().unwrap();
    let before = controller.scene_snapshot().unwrap().clone();
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = controller.scene.session_cursor.unwrap();
    let command = scene_editor::plan_scene_scalar_edit(
        scene_asset,
        &before.scene,
        before.author_revision,
        &SceneEditRequest::RenameEntity {
            entity,
            name: "Outside".into(),
        },
        &mut cell_id::SystemIdGenerator,
    )
    .unwrap()
    .unwrap();
    let external = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        command,
        "outside Scene edit".into(),
        before.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        external.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let attempted = controller.scene_rename_entity(entity, "Stale");
    let outcomes = drain_scene_tasks(&mut controller, attempted);
    assert!(outcomes.iter().any(|outcome| outcome.error_code
        == Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))));
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities[&entity].name,
        "Outside"
    );
    assert!(controller.scene_error().is_none());
    let next = controller.scene_rename_entity(entity, "After resync");
    assert!(
        drain_scene_tasks(&mut controller, next)
            .iter()
            .all(|outcome| outcome.error_code.is_none())
    );
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities[&entity].name,
        "After resync"
    );
}
