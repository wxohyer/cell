use super::super::tests::drain_scene_tasks;
use super::*;

fn drain(controller: &mut ProjectController, outcome: ProjectControllerOutcome) {
    let results = drain_scene_tasks(controller, outcome);
    assert!(
        results.iter().all(|result| result.error_code.is_none()),
        "real spatial fixture/command must settle without a rejected result: {results:#?}"
    );
}

fn fixture() -> (tempfile::TempDir, ProjectController, AssetId, AssetId) {
    let temporary = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    // Scope tests need isolated storage, not the recent-project reader that
    // competes with the real Session activation probe during project creation.
    controller.set_isolated_user_state_provider_for_test(temporary.path().join("state"));
    let result = controller.create_session_project_for_test(ProjectSelection::NativePath(
        temporary
            .path()
            .join("SpatialScope.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    drain(&mut controller, result);
    for _ in 0..2 {
        let result = controller.create_asset(None, ProjectAssetTemplate::Scene);
        drain(&mut controller, result);
    }
    assert_eq!(
        controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Session
    );
    let assets: Vec<_> = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .filter(|(_, _, kind)| *kind == EditorKind::Scene)
        .map(|(asset, _, _)| asset)
        .collect();
    assert_eq!(assets.len(), 2);
    let result = controller.open_document(controller.current_project_id().unwrap(), assets[0]);
    drain(&mut controller, result);
    controller.request_owned_blueprint_graph();
    // Complete the real owner query before exercising the public author entry.
    drain(
        &mut controller,
        outcome("Waiting for the initial spatial owner query"),
    );
    assert!(!controller.has_pending_author_operation());
    (temporary, controller, assets[0], assets[1])
}

fn owner(controller: &ProjectController, asset: AssetId) -> cell_project::ProjectAuthorDocument {
    let session = controller.session.as_ref().unwrap();
    let current = session.current_explorer_snapshot().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: current.project_id,
            asset,
            expected_project_revision: ProjectRevision::new(current.generation),
            max_bytes: 32 * 1024 * 1024,
        },
        cell_storage::OperationContext::default(),
    ))
    .unwrap()
}

#[test]
fn graphless_ready_is_one_unpublished_transaction_and_repeat_only_selects() {
    let (_temporary, mut controller, asset, _) = fixture();
    assert!(controller.blueprint_snapshot().is_none());
    let before = owner(&controller, asset);
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let published = session.current_explorer_snapshot().unwrap().generation;
    let result = controller.ensure_spatial_ready_handler();
    drain(&mut controller, result);
    let snapshot = controller
        .blueprint_snapshot()
        .expect("first real owned graph projection");
    assert_eq!(snapshot.asset, asset);
    assert_eq!(snapshot.project_revision.value(), published);
    assert_eq!(snapshot.document_revision, before.document.revision + 1);
    assert!(snapshot.dirty);
    let next_cursor = session.edit_cursor().unwrap();
    assert_eq!(next_cursor.session, cursor.session);
    assert_eq!(next_cursor.seq, cursor.seq + 1);
    let next_history = session.history_state().unwrap();
    assert_eq!(next_history.undo_len, history.undo_len + 1);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published
    );
    let graph = snapshot.graph;
    let result = controller.ensure_spatial_ready_handler();
    assert!(result.error_code.is_none());
    assert!(!controller.has_pending_operation());
    assert_eq!(controller.blueprint_graph_target(), Some(graph));
    assert_eq!(session.edit_cursor().unwrap(), next_cursor);
    assert_eq!(session.history_state().unwrap(), next_history);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        published
    );
}

#[test]
fn view_retirement_before_prepare_does_not_accept_or_replan() {
    let (_temporary, mut controller, asset, other) = fixture();
    let source = controller
        .freeze_spatial_ready_source(asset, EditorKind::Scene)
        .unwrap();
    let session = source.session.clone();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    let result = controller.open_document(source.project, other);
    drain(&mut controller, result);
    let generation = controller
        .blueprint_author
        .generation
        .load(Ordering::Acquire);
    let completion = pollster::block_on(prepare_spatial_ready_completion(source));
    assert_eq!(
        completion.result.as_ref().unwrap_err().code(),
        ProjectSessionErrorCode::Cancelled
    );
    assert!(completion.delivery.is_none());
    let outcome = controller.apply_spatial_ready_completion(completion);
    assert!(outcome.error_code.is_none());
    assert_eq!(
        controller.active_document(),
        Some((other, EditorKind::Scene))
    );
    assert_eq!(
        controller
            .blueprint_author
            .generation
            .load(Ordering::Acquire),
        generation
    );
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), history);
}

#[test]
fn late_real_accepted_ready_preserves_original_owner_without_selecting_new_asset() {
    let (_temporary, mut controller, asset, other) = fixture();
    let before = owner(&controller, asset);
    let source = controller
        .freeze_spatial_ready_source(asset, EditorKind::Scene)
        .unwrap();
    let session = source.session.clone();
    let completion = pollster::block_on(prepare_spatial_ready_completion(source));
    let accepted = completion.result.as_ref().unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let accepted_cursor = accepted.to;
    assert!(completion.delivery.as_ref().unwrap().is_ok());
    let result = controller.open_document(controller.current_project_id().unwrap(), other);
    drain(&mut controller, result);
    let targets = controller.blueprint_author.graph_targets.clone();
    let selected = controller.blueprint_author.selected;
    let generation = controller
        .blueprint_author
        .generation
        .load(Ordering::Acquire);
    let outcome = controller.apply_spatial_ready_completion(completion);
    assert!(outcome.error_code.is_none());
    assert_eq!(
        controller.active_document(),
        Some((other, EditorKind::Scene))
    );
    assert_eq!(controller.blueprint_author.graph_targets, targets);
    assert_eq!(controller.blueprint_author.selected, selected);
    assert_eq!(
        controller
            .blueprint_author
            .generation
            .load(Ordering::Acquire),
        generation
    );
    assert_eq!(session.edit_cursor().unwrap(), accepted_cursor);
    let actual = owner(&controller, asset);
    assert_eq!(actual.document.revision, before.document.revision + 1);
    assert!(actual.document.dirty);
    let document = scene_editor::SceneProjectAdapter::new()
        .decode(&actual.document.bytes)
        .unwrap();
    assert!(
        document
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .handlers
            .iter()
            .any(|handler| handler.host_event == "scene.ready")
    );
}

#[test]
fn same_pointer_retired_binding_cannot_install_a_real_accepted_ready_projection() {
    let (_temporary, mut controller, asset, _) = fixture();
    let before = owner(&controller, asset);
    let source = controller
        .freeze_spatial_ready_source(asset, EditorKind::Scene)
        .unwrap();
    let session = source.session.clone();
    let completion = pollster::block_on(prepare_spatial_ready_completion(source));
    let accepted = completion.result.as_ref().unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    let accepted_cursor = accepted.to;
    let targets = controller.blueprint_author.graph_targets.clone();
    let selected = controller.blueprint_author.selected;
    // Retire only the controller lease; the real Core result/body are not fabricated.
    controller.session_binding_generation += 1;
    let outcome = controller.apply_spatial_ready_completion(completion);
    assert!(outcome.error_code.is_none());
    assert!(ProjectSessionHandle::ptr_eq(
        controller.session.as_ref().unwrap(),
        &session
    ));
    assert_eq!(controller.blueprint_author.graph_targets, targets);
    assert_eq!(controller.blueprint_author.selected, selected);
    assert!(controller.blueprint_snapshot().is_none());
    assert_eq!(session.edit_cursor().unwrap(), accepted_cursor);
    assert_eq!(
        owner(&controller, asset).document.revision,
        before.document.revision + 1
    );
}
