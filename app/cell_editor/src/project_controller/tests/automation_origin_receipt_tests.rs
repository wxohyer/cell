//! Origin handoffs use real Native/Core receipts and the existing recovery scheduler.
//! The parent tests module is registered by Main; this file owns no production wiring.
#![cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]

use super::*;
use crate::blueprint_actions::BlueprintEditKind;
use crate::project_controller::blueprint_author::BlueprintAuthorSnapshot;
use blueprint_editor::{NodeId, NodeTemplate, author_commands::BlueprintAuthorPlan};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectEditCursor, ProjectHistoryState,
    ProjectRevision, ProjectSessionEditResult, ProjectSessionEditStatus, ProjectSessionSaveResult,
};
use cell_semantics::SemanticActionRequest;
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq)]
struct CoreProof {
    project: ProjectId,
    published: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    history: ProjectHistoryState,
    catalog: db::ResourceCatalog,
}

fn core(source: &ProjectSessionHandle) -> CoreProof {
    CoreProof {
        project: source.manifest().project_id,
        published: ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation),
        cursor: source.author_cursor().unwrap(),
        history: source.history_state().unwrap(),
        catalog: source.current_catalog().unwrap(),
    }
}

struct ViewProof {
    snapshot: BlueprintAuthorSnapshot,
    active: Option<(AssetId, EditorKind)>,
    generation: u64,
    published: Option<ProjectRevision>,
    selected: Vec<NodeId>,
    primary: Option<NodeId>,
    scene_cursor: Option<ProjectEditCursor>,
    scene_cursors: BTreeMap<AssetId, ProjectEditCursor>,
}

fn view(controller: &ProjectController) -> ViewProof {
    ViewProof {
        snapshot: controller.blueprint_snapshot().unwrap().clone(),
        active: controller.active_document(),
        generation: controller.automation_generation(),
        published: controller.document_revision,
        selected: controller.blueprint_selected_nodes(),
        primary: controller.blueprint_selected_node(),
        scene_cursor: controller.scene.session_cursor,
        scene_cursors: controller.scene.session_author_cursors.clone(),
    }
}

fn assert_view_frozen(controller: &ProjectController, before: &ViewProof) {
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.project, before.snapshot.project);
    assert_eq!(after.asset, before.snapshot.asset);
    assert_eq!(after.graph, before.snapshot.graph);
    assert_eq!(after.project_revision, before.snapshot.project_revision);
    assert_eq!(after.document_revision, before.snapshot.document_revision);
    assert_eq!(after.edit_cursor, before.snapshot.edit_cursor);
    assert_eq!(after.dirty, before.snapshot.dirty);
    assert!(Arc::ptr_eq(&after.document, &before.snapshot.document));
    match (&after.author_definition, &before.snapshot.author_definition) {
        (Some(after), Some(before)) => assert!(Arc::ptr_eq(after, before)),
        (None, None) => {}
        _ => panic!("a late origin changed the current Definition projection"),
    }
    assert_eq!(controller.active_document(), before.active);
    assert_eq!(controller.automation_generation(), before.generation);
    assert_eq!(controller.document_revision, before.published);
    assert_eq!(controller.blueprint_selected_nodes(), before.selected);
    assert_eq!(controller.blueprint_selected_node(), before.primary);
    assert_eq!(controller.scene.session_cursor, before.scene_cursor);
    assert_eq!(
        controller.scene.session_author_cursors,
        before.scene_cursors
    );
}

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        if !controller.has_pending_operation() && !controller.has_pending_publication() {
            break;
        }
        assert!(Instant::now() < deadline, "origin handoff did not settle");
        std::thread::yield_now();
    }
}

fn open(controller: &mut ProjectController, asset: AssetId) {
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(controller, opened);
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
    let selected = controller.blueprint_select_node(Some(node));
    assert!(selected.error_code.is_none(), "{selected:?}");
    assert_eq!(controller.blueprint_selected_nodes(), vec![node]);
}

fn fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (temporary, mut controller) = session_controller_fixture(name);
    assert_eq!(
        controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::Session
    );
    controller.author_interaction_active = true;
    let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
        .parse()
        .unwrap();
    // The session has accepted setup metadata. Publish that exact setup
    // explicitly before a Native read-only handoff or a scoped document save.
    let saved = controller.save_project();
    settle(&mut controller, saved);
    open(&mut controller, asset);
    let source = controller.automation_session().unwrap();
    assert!(
        source
            .session_is_fully_published(source.manifest().project_id, source.edit_cursor().unwrap())
            .unwrap()
    );
    (temporary, controller, asset)
}

fn read(source: &ProjectSessionHandle, asset: AssetId) -> ProjectAuthorDocument {
    pollster::block_on(source.read_author_document(
        ProjectAuthorDocumentRequest {
            project: source.manifest().project_id,
            asset,
            expected_project_revision: core(source).published,
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}

fn accept(controller: &ProjectController) -> (ProjectSessionHandle, ProjectSessionEditResult) {
    let snapshot = controller.blueprint_snapshot().unwrap();
    let source = controller.automation_session().unwrap();
    let before = core(&source);
    let document = read(&source, snapshot.asset);
    assert_eq!(snapshot.project, before.project);
    assert_eq!(snapshot.project_revision, before.published);
    assert_eq!(snapshot.document_revision, document.document.revision);
    assert_eq!(snapshot.edit_cursor, before.cursor);
    let plan = BlueprintAuthorPlan::from_kind_for_graph(
        snapshot.asset,
        snapshot.graph,
        &snapshot.document,
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: math::Vec2::new(180., 120.),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(plan.graph, snapshot.graph);
    assert_eq!(
        plan.target,
        blueprint_editor::graph_semantic_ref(snapshot.asset.into_raw(), snapshot.graph)
    );
    let prepared = pollster::block_on(source.prepare_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset: snapshot.asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: plan.target,
                operation: plan.operation.parse().unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(snapshot.document_revision),
                dry_run: false,
            },
        },
        "Actual origin author edit".into(),
        before.published,
        before.cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(core(&source), before, "prepare must not author or publish");
    let accepted = pollster::block_on(source.apply_prepared_session_edit(prepared)).unwrap();
    assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
    assert!(accepted.diagnostics.is_empty(), "{accepted:?}");
    assert_eq!(accepted.from, before.cursor.unwrap());
    assert_eq!(accepted.to.session, accepted.from.session);
    assert_eq!(accepted.to.seq, accepted.from.seq + 1);
    assert_eq!(accepted.published_revision, before.published);
    assert_eq!(accepted.history.undo_len, before.history.undo_len + 1);
    assert_eq!(accepted.history.redo_len, 0);
    assert!(!accepted.changes.is_empty());
    let after = core(&source);
    assert_eq!(after.project, before.project);
    assert_eq!(after.published, before.published);
    assert_eq!(after.cursor, Some(accepted.to));
    assert_eq!(after.history, accepted.history);
    let changed = read(&source, snapshot.asset);
    assert_eq!(changed.project, document.project);
    assert_eq!(changed.asset, document.asset);
    assert_eq!(changed.document.domain, "cell.blueprint");
    assert_eq!(changed.document.revision, document.document.revision + 1);
    assert!(changed.document.dirty);
    assert_ne!(changed.document.bytes, document.document.bytes);
    (source, accepted)
}

fn lifecycle(
    source: &ProjectSessionHandle,
    proof: &CoreProof,
) -> cell_project::ProjectSessionLifecycleStatus {
    let cursor = proof.cursor.unwrap();
    let status = source
        .query_session_lifecycle(proof.project, proof.published, cursor)
        .unwrap();
    assert_eq!(status.project, proof.project);
    assert_eq!(status.published_revision, proof.published);
    assert_eq!(status.cursor, cursor);
    status
}

fn save(
    source: &ProjectSessionHandle,
    asset: AssetId,
    expected_prefix: ProjectEditCursor,
) -> ProjectSessionSaveResult {
    let before = core(source);
    let prepared = pollster::block_on(source.prepare_session_save(
        cell_id::SystemIdGenerator.generate(),
        Some(asset),
        "Actual origin document save".into(),
        before.published,
        before.cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(prepared.project(), before.project);
    assert_eq!(prepared.asset(), Some(asset));
    assert_eq!(prepared.expected_edit(), before.cursor.unwrap());
    assert_eq!(prepared.expected_published_revision(), before.published);
    assert!(!prepared.is_reconciliation());
    assert!(!prepared.authorization_requirements().is_empty());
    assert_eq!(core(source), before, "save review must not publish");
    let saved = pollster::block_on(source.apply_prepared_session_save(prepared)).unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert!(saved.command.diagnostics.is_empty(), "{saved:?}");
    assert_eq!(saved.saved_through, expected_prefix);
    assert_eq!(saved.command.revision.value(), before.published.value() + 1);
    let after = core(source);
    assert_eq!(after.project, before.project);
    assert_eq!(after.published, saved.command.revision);
    assert_eq!(lifecycle(source, &after).saved_through, expected_prefix);
    assert_eq!(after.cursor, before.cursor);
    assert_eq!(after.history, saved.command.history);
    assert_eq!(after.history.undo_len, before.history.undo_len + 1);
    assert_eq!(after.history.redo_len, 0);
    saved
}

fn flush_original(controller: &mut ProjectController, source: &ProjectSessionHandle) {
    let before = core(source);
    let cursor = before.cursor.unwrap();
    controller.session_recovery.tick_after_for_test(300);
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller
        .session_recovery
        .synced_seq(before.project, cursor.session)
        .is_none_or(|synced| synced < cursor.seq)
    {
        if let Some(outcome) = controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        assert!(
            Instant::now() < deadline,
            "original recovery source was not acknowledged"
        );
        std::thread::yield_now();
    }
    assert_eq!(
        controller
            .session_recovery
            .synced_seq(before.project, cursor.session),
        Some(cursor.seq)
    );
    // The reference Session persists its accepted prefix in the project WAL.
    // Check Core separately from the Host scheduler; sidecar discovery is for
    // explicitly selected legacy logs and does not enumerate this prefix.
    let status = lifecycle(source, &before);
    assert_eq!(status.recovery_synced, cursor);
    assert!(status.saved_through.seq < cursor.seq);
    assert!(status.unpublished && !status.fully_published);
    assert_eq!(
        core(source),
        before,
        "recovery flush must not publish or advance history"
    );
}

fn consume_late_pair(
    controller: &mut ProjectController,
    source: ProjectSessionHandle,
    generation: u64,
    asset: AssetId,
    accepted: ProjectSessionEditResult,
) {
    let current = controller.automation_session().unwrap();
    let current_before = core(&current);
    let view_before = view(controller);
    let original_before = core(&source);
    let project = original_before.project;
    let accepted_to = accepted.to;
    assert_eq!(original_before.cursor, Some(accepted_to));
    assert!(
        !source
            .session_is_fully_published(project, accepted_to)
            .unwrap()
    );
    let consumed =
        controller.consume_automation_session_result(project, generation, source.clone(), accepted);
    assert!(
        !consumed.model_changed && consumed.error_code.is_none(),
        "{consumed:?}"
    );
    assert_view_frozen(controller, &view_before);
    assert_eq!(core(&current), current_before);
    assert_eq!(core(&source), original_before);
    flush_original(controller, &source);
    assert_view_frozen(controller, &view_before);
    assert_eq!(core(&current), current_before);
    let author_before = read(&source, asset);
    let saved = save(&source, asset, accepted_to);
    let saved_through = saved.saved_through;
    let published_before_consumption = core(&source);
    assert!(
        source
            .session_is_fully_published(project, saved_through)
            .unwrap()
    );
    let consumed =
        controller.consume_automation_session_save(project, generation, source.clone(), saved);
    assert!(
        !consumed.model_changed && consumed.error_code.is_none(),
        "{consumed:?}"
    );
    assert_view_frozen(controller, &view_before);
    assert_eq!(core(&current), current_before);
    assert_eq!(core(&source), published_before_consumption);
    let author_after = read(&source, asset);
    assert_eq!(author_after.document.bytes, author_before.document.bytes);
    assert_eq!(
        author_after.document.revision,
        author_before.document.revision
    );
    assert_ne!(author_after.saved_revision, author_before.saved_revision);
    assert!(!author_after.document.dirty);
    assert_eq!(
        controller
            .session_recovery
            .synced_seq(project, saved_through.session),
        None,
        "the retired original record must release only after Core publication proof"
    );
    eprintln!(
        "late pair: original_project={project} original_session={} current_project={} ptr_same={} receipt_generation={generation} current_generation={} seq={} pub={} -> {} recovery_record_retired=true view_unchanged=true",
        accepted_to.session,
        current_before.project,
        ProjectSessionHandle::ptr_eq(&source, &current),
        controller.automation_generation(),
        accepted_to.seq,
        original_before.published.value(),
        published_before_consumption.published.value()
    );
}

#[test]
fn same_project_changed_pointer_routes_original_receipts_without_current_projection_changes() {
    let name = "AutomationOriginPointer";
    let (temporary, mut controller, asset) = fixture(name);
    let generation = controller.automation_generation();
    let (source, accepted) = accept(&controller);
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("reader-state"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let replacement = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(temporary.path().join(format!("{name}.cell"))),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    assert_eq!(
        replacement.manifest().project_id,
        source.manifest().project_id
    );
    assert!(!ProjectSessionHandle::ptr_eq(&replacement, &source));
    controller.session_recovery.retire(&source);
    // A trusted direct binding replaces only the real port; retaining generation
    // deliberately isolates the pointer guard from the project/generation guards.
    controller.session = Some(replacement.clone());
    controller.reset_scene_state();
    controller.ensure_bound_authoring().unwrap();
    assert_eq!(
        controller.production_authoring_mode().unwrap(),
        ProjectAuthoringMode::ReadOnly
    );
    open(&mut controller, asset);
    assert_eq!(controller.automation_generation(), generation);
    assert!(ProjectSessionHandle::ptr_eq(
        &controller.automation_session().unwrap(),
        &replacement
    ));
    consume_late_pair(&mut controller, source, generation, asset, accepted);
}

#[test]
fn same_pointer_retired_generation_keeps_newer_author_cursor_selection_and_recovery() {
    let name = "AutomationOriginGeneration";
    let (temporary, mut controller, asset) = fixture(name);
    let old_generation = controller.automation_generation();
    let (source, old_accepted) = accept(&controller);
    let old_saved = save(&source, asset, old_accepted.to);
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    let reopened = controller.open_session_project_for_test(
        &temporary.path().join(format!("{name}.cell")),
        ProjectAccessMode::Writable,
    );
    settle(&mut controller, reopened);
    controller.author_interaction_active = true;
    assert!(ProjectSessionHandle::ptr_eq(
        &controller.automation_session().unwrap(),
        &source
    ));
    assert_ne!(controller.automation_generation(), old_generation);
    open(&mut controller, asset);
    let generation = controller.automation_generation();
    let (current, current_accepted) = accept(&controller);
    let current_cursor = current_accepted.to;
    assert!(current_cursor.seq > old_accepted.to.seq);
    let consumed = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        current.clone(),
        current_accepted,
    );
    assert!(consumed.model_changed, "{consumed:?}");
    settle(&mut controller, consumed);
    flush_original(&mut controller, &current);
    let before = core(&current);
    let view_before = view(&controller);
    assert_eq!(view_before.snapshot.edit_cursor, Some(current_cursor));
    assert!(view_before.snapshot.dirty);
    let accepted = controller.consume_automation_session_result(
        source.manifest().project_id,
        old_generation,
        source.clone(),
        old_accepted,
    );
    assert!(
        !accepted.model_changed && accepted.error_code.is_none(),
        "{accepted:?}"
    );
    assert_view_frozen(&controller, &view_before);
    assert_eq!(core(&current), before);
    assert_eq!(
        controller
            .session_recovery
            .synced_seq(before.project, current_cursor.session),
        Some(current_cursor.seq)
    );
    let saved_through = old_saved.saved_through;
    assert!(saved_through.seq < current_cursor.seq);
    let saved = controller.consume_automation_session_save(
        source.manifest().project_id,
        old_generation,
        source.clone(),
        old_saved,
    );
    assert!(
        !saved.model_changed && saved.error_code.is_none(),
        "{saved:?}"
    );
    assert_view_frozen(&controller, &view_before);
    assert_eq!(core(&current), before);
    assert_eq!(
        controller
            .session_recovery
            .synced_seq(before.project, current_cursor.session),
        Some(current_cursor.seq)
    );
    assert!(
        !source
            .session_is_fully_published(before.project, current_cursor)
            .unwrap()
    );
    assert!(
        controller.session_recovery.has_work(),
        "a late saved prefix cannot forget newer dirty author work"
    );
    eprintln!(
        "retired generation: project={} source_session={} ptr_same=true generation={old_generation} -> {generation} saved_through={} newer_seq={} published={} view_unchanged=true",
        before.project,
        current_cursor.session,
        saved_through.seq,
        current_cursor.seq,
        before.published.value()
    );
}

#[test]
fn different_project_late_receipts_consume_only_original_recovery_and_publication() {
    let (temporary, mut controller, old_asset) = fixture("AutomationOriginOldProject");
    let generation = controller.automation_generation();
    let (source, accepted) = accept(&controller);
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    let created = controller.create_session_project_for_test(ProjectSelection::NativePath(
        temporary
            .path()
            .join("AutomationOriginCurrent.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, created);
    controller.author_interaction_active = true;
    let current_asset =
        create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
            .parse()
            .unwrap();
    let initialized = controller.save_project();
    settle(&mut controller, initialized);
    open(&mut controller, current_asset);
    assert_ne!(
        controller.current_project_id(),
        Some(source.manifest().project_id)
    );
    assert!(!ProjectSessionHandle::ptr_eq(
        &controller.automation_session().unwrap(),
        &source
    ));
    consume_late_pair(&mut controller, source, generation, old_asset, accepted);
}

#[test]
fn current_source_refreshes_author_and_document_save_preserves_other_dirty_core_body() {
    let (_temporary, mut controller, target) = fixture("AutomationOriginCurrentSave");
    let other = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
        .parse()
        .unwrap();
    let initialized = controller.save_project();
    settle(&mut controller, initialized);
    open(&mut controller, target);
    let generation = controller.automation_generation();
    let before_view = view(&controller);
    let (source, accepted) = accept(&controller);
    let first_cursor = accepted.to;
    let source_after_accept = core(&source);
    let consumed = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        accepted,
    );
    assert!(
        consumed.model_changed && consumed.error_code.is_none(),
        "{consumed:?}"
    );
    settle(&mut controller, consumed);
    let refreshed = controller.blueprint_snapshot().unwrap();
    assert_eq!(refreshed.project, source_after_accept.project);
    assert_eq!(refreshed.asset, target);
    assert_eq!(refreshed.graph, before_view.snapshot.graph);
    assert_eq!(
        refreshed.project_revision,
        before_view.snapshot.project_revision
    );
    assert_eq!(
        refreshed.document_revision,
        before_view.snapshot.document_revision + 1
    );
    assert_eq!(refreshed.edit_cursor, Some(first_cursor));
    assert_eq!(
        refreshed.document.nodes.len(),
        before_view.snapshot.document.nodes.len() + 1
    );
    assert!(refreshed.dirty);
    assert_eq!(
        core(&source),
        source_after_accept,
        "consumption must not execute another edit"
    );
    open(&mut controller, other);
    let (other_source, other_accepted) = accept(&controller);
    assert!(ProjectSessionHandle::ptr_eq(&source, &other_source));
    let cursor = other_accepted.to;
    let consumed = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        other_accepted,
    );
    settle(&mut controller, consumed);
    open(&mut controller, target);
    let target_before = read(&source, target);
    let other_before = read(&source, other);
    assert!(target_before.document.dirty && other_before.document.dirty);
    let before_save_view = view(&controller);
    let before_save = core(&source);
    // The other dirty owner keeps the global publication prefix at the last
    // complete Save. The selected asset still receives a new Saved revision.
    let prefix = before_view.snapshot.edit_cursor.unwrap();
    assert_eq!(lifecycle(&source, &before_save).saved_through, prefix);
    assert!(prefix.seq < first_cursor.seq && first_cursor.seq < cursor.seq);
    let saved = save(&source, target, prefix);
    let saved_revision = saved.command.revision;
    let after_save = core(&source);
    let consumed = controller.consume_automation_session_save(
        source.manifest().project_id,
        generation,
        source.clone(),
        saved,
    );
    assert!(consumed.error_code.is_none(), "{consumed:?}");
    settle(&mut controller, consumed);
    assert_eq!(
        core(&source),
        after_save,
        "save consumption must not publish again"
    );
    let target_after = read(&source, target);
    let other_after = read(&source, other);
    for (before, after) in [
        (&target_before, &target_after),
        (&other_before, &other_after),
    ] {
        assert_eq!(after.project, before.project);
        assert_eq!(after.asset, before.asset);
        assert_eq!(after.project_revision, saved_revision);
        assert_eq!(after.document.domain, "cell.blueprint");
        assert_eq!(after.document.bytes, before.document.bytes);
        assert_eq!(after.document.revision, before.document.revision);
    }
    assert!(!target_after.document.dirty);
    assert_ne!(target_after.saved_revision, target_before.saved_revision);
    assert!(other_after.document.dirty);
    assert_eq!(other_after.saved_revision, other_before.saved_revision);
    assert!(
        !source
            .session_is_fully_published(source.manifest().project_id, cursor)
            .unwrap()
    );
    let refreshed = controller.blueprint_snapshot().unwrap();
    assert_eq!(refreshed.project_revision, saved_revision);
    assert_eq!(
        refreshed.document_revision,
        before_save_view.snapshot.document_revision
    );
    assert_eq!(refreshed.edit_cursor, Some(cursor));
    assert_eq!(refreshed.graph, before_save_view.snapshot.graph);
    assert!(Arc::ptr_eq(
        &refreshed.document,
        &before_save_view.snapshot.document
    ));
    assert_eq!(
        controller.blueprint_selected_nodes(),
        before_save_view.selected
    );
    assert_eq!(
        controller.blueprint_selected_node(),
        before_save_view.primary
    );
    assert!(!refreshed.dirty);
    eprintln!(
        "current source: project={} edit_session={} generation={generation} accepted_seq={} -> {} doc={} -> {} save_seq={} -> {} pub={} -> {} undo={} -> {} target_dirty=false other_dirty=true fully_published=false",
        source.manifest().project_id,
        cursor.session,
        before_view.snapshot.edit_cursor.unwrap().seq,
        first_cursor.seq,
        before_view.snapshot.document_revision,
        target_after.document.revision,
        before_save.cursor.unwrap().seq,
        after_save.cursor.unwrap().seq,
        before_save.published.value(),
        after_save.published.value(),
        before_save.history.undo_len,
        after_save.history.undo_len
    );
}

fn discard(source: &ProjectSessionHandle) -> cell_project::ProjectSessionDiscardResult {
    let before = core(source);
    let result = pollster::block_on(source.discard_all_session_edits(
        cell_id::SystemIdGenerator.generate(),
        "Actual origin project-wide discard".into(),
        before.project,
        before.published,
        before.cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{result:?}"
    );
    assert_eq!(result.from, before.cursor.unwrap());
    assert_ne!(result.from.session, result.to.session);
    assert_eq!(source.edit_cursor().unwrap(), result.to);
    assert!(
        source
            .session_is_fully_published(before.project, result.to)
            .unwrap()
    );
    result
}

#[test]
fn current_discard_consumes_new_epoch_and_reloads_the_saved_author_body() {
    let (_temporary, mut controller, asset) = fixture("AutomationOriginDiscardCurrent");
    let scene: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    let saved = controller.save_project();
    settle(&mut controller, saved);
    let project = controller.current_project_id().unwrap();
    let scene_opened = controller.open_document(project, scene);
    settle(&mut controller, scene_opened);
    assert!(controller.scene.snapshot.is_some());
    let ui_opened = controller.open_document(project, ui);
    settle(&mut controller, ui_opened);
    assert!(controller.ui_snapshot().is_some());
    open(&mut controller, asset);
    assert!(
        controller.scene.cached_snapshots.contains_key(&scene),
        "real inactive scene projection must exist before discard"
    );
    let baseline = read(&controller.automation_session().unwrap(), asset);
    let generation = controller.automation_generation();
    let (source, accepted) = accept(&controller);
    let accepted_to = accepted.to;
    let accepted = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        accepted,
    );
    settle(&mut controller, accepted);
    flush_original(&mut controller, &source);
    let discarded = discard(&source);
    let expected = discarded.to;
    let authoritative = core(&source);
    let consumed = controller.consume_automation_session_discard(
        source.manifest().project_id,
        generation,
        source.clone(),
        discarded,
    );
    assert!(
        consumed.model_changed && consumed.error_code.is_none(),
        "{consumed:?}"
    );
    assert!(controller.blueprint_snapshot().is_none());
    assert!(controller.scene.cached_snapshots.is_empty());
    assert!(controller.scene.cached_load_plans.is_empty());
    assert!(controller.scene.session_author_cursors.is_empty());
    assert_eq!(controller.scene.session_cursor, Some(expected));
    assert!(
        controller
            .session_recovery
            .drain_observations_for_test()
            .iter()
            .all(|record| record.edit_session != accepted_to.session)
    );
    assert_eq!(
        core(&source),
        authoritative,
        "receipt installation must not author or publish"
    );
    settle(&mut controller, consumed);
    let snapshot = controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.edit_cursor, Some(expected));
    assert!(!snapshot.dirty);
    assert_eq!(read(&source, asset).document.bytes, baseline.document.bytes);
    assert_eq!(source.history_state().unwrap().undo_len, 0);
    assert_eq!(source.history_state().unwrap().redo_len, 0);
    let ui_opened = controller.open_document(project, ui);
    settle(&mut controller, ui_opened);
    let snapshot = controller.ui_snapshot().unwrap();
    assert_eq!(snapshot.edit_cursor, Some(expected));
    assert!(!snapshot.dirty);
    let scene_opened = controller.open_document(project, scene);
    settle(&mut controller, scene_opened);
    let snapshot = controller.scene.snapshot.as_ref().unwrap();
    assert_eq!(snapshot.project_revision, authoritative.published);
    assert!(!snapshot.author_dirty);
    assert_eq!(controller.scene.session_cursor, Some(expected));
}

#[test]
fn retired_generation_discard_consumes_original_core_without_replacing_current_view() {
    let (temporary, mut controller, asset) = fixture("AutomationOriginDiscardLate");
    let generation = controller.automation_generation();
    let (source, accepted) = accept(&controller);
    let accepted = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        accepted,
    );
    settle(&mut controller, accepted);
    flush_original(&mut controller, &source);
    let discarded = discard(&source);
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    let reopened = controller.open_session_project_for_test(
        &temporary.path().join("AutomationOriginDiscardLate.cell"),
        ProjectAccessMode::Writable,
    );
    settle(&mut controller, reopened);
    controller.author_interaction_active = true;
    open(&mut controller, asset);
    assert_ne!(controller.automation_generation(), generation);
    let frozen = view(&controller);
    let authoritative = core(&source);
    let consumed = controller.consume_automation_session_discard(
        source.manifest().project_id,
        generation,
        source.clone(),
        discarded,
    );
    assert!(
        !consumed.model_changed && consumed.error_code.is_none(),
        "{consumed:?}"
    );
    assert_view_frozen(&controller, &frozen);
    assert_eq!(core(&source), authoritative);
}

fn real_recovered_fixture(
    name: &str,
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    ProjectSessionHandle,
    cell_project::session_recovery::RecoveryRestoreReport,
    ProjectEditCursor,
) {
    let (temporary, mut original, asset) = fixture(name);
    let generation = original.automation_generation();
    let (source, accepted) = accept(&original);
    let accepted_to = accepted.to;
    let consumed = original.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        accepted,
    );
    settle(&mut original, consumed);
    flush_original(&mut original, &source);
    let synced = core(&source);
    let expected = lifecycle(&source, &synced);
    let author = read(&source, asset);
    assert!(author.document.dirty);
    let original_source = Arc::downgrade(&source);
    drop(source);
    drop(original);
    let deadline = Instant::now() + Duration::from_secs(10);
    while original_source.upgrade().is_some() {
        assert!(
            Instant::now() < deadline,
            "original writer source did not retire"
        );
        std::thread::yield_now();
    }
    let mut controller = ProjectController::new();
    controller
        .set_isolated_user_state_provider_for_test(temporary.path().join("cold-reader-state"));
    controller.author_interaction_active = true;
    let reopened = controller.open_session_project_for_test(
        &temporary.path().join(format!("{name}.cell")),
        ProjectAccessMode::Writable,
    );
    settle(&mut controller, reopened);
    open(&mut controller, asset);
    let source = controller.automation_session().unwrap();
    // A fresh provider has already replayed the WAL at open. Bind the Host
    // handoff to its verified cursor, history and recovered author bytes.
    let recovered = core(&source);
    assert_eq!(recovered, synced);
    let actual = lifecycle(&source, &recovered);
    assert_eq!(actual, expected);
    assert_eq!(actual.cursor, accepted_to);
    assert_eq!(actual.recovery_synced, accepted_to);
    let restored = read(&source, asset);
    assert_eq!(restored.document.bytes, author.document.bytes);
    assert_eq!(restored.document.revision, author.document.revision);
    assert_eq!(restored.saved_revision, author.saved_revision);
    assert!(restored.document.dirty);
    // No sidecar segments were replayed. Only the verified Core prefixes are
    // handed to the GUI recovery observer, which rechecks them on delivery.
    let report = cell_project::session_recovery::RecoveryRestoreReport {
        restored_through_seq: actual.cursor.seq,
        saved_through_seq: actual.saved_through.seq,
        recovery_synced_seq: actual.recovery_synced.seq,
        frame_count: 0,
        ignored_tail_bytes: 0,
    };
    (temporary, controller, asset, source, report, accepted_to)
}

#[test]
fn current_recovery_completion_reuses_gui_installation_and_real_recovery_prefixes() {
    let (_temporary, mut controller, asset, source, report, cursor) =
        real_recovered_fixture("AutomationOriginRecoveryCurrent");
    let authoritative = core(&source);
    let generation = controller.automation_generation();
    let consumed = controller.consume_automation_session_recovery(
        source.manifest().project_id,
        generation,
        source.clone(),
        report,
        cursor,
    );
    assert!(
        consumed.model_changed && consumed.error_code.is_none(),
        "{consumed:?}"
    );
    assert!(controller.blueprint_snapshot().is_none());
    assert_eq!(controller.scene.session_cursor, Some(cursor));
    assert_eq!(
        controller
            .session_recovery
            .synced_seq(source.manifest().project_id, cursor.session),
        Some(report.recovery_synced_seq)
    );
    assert_eq!(core(&source), authoritative);
    settle(&mut controller, consumed);
    let snapshot = controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.asset, asset);
    assert_eq!(snapshot.edit_cursor, Some(cursor));
    assert!(snapshot.dirty);
    assert!(
        !source
            .session_is_fully_published(source.manifest().project_id, cursor)
            .unwrap()
    );
}

#[test]
fn old_recovery_epoch_cannot_replace_gui_after_confirmed_discard() {
    let (_temporary, mut controller, asset, source, report, restored_cursor) =
        real_recovered_fixture("AutomationOriginRecoveryDiscarded");
    let generation = controller.automation_generation();
    let discarded = discard(&source);
    let current_cursor = discarded.to;
    let consumed = controller.consume_automation_session_discard(
        source.manifest().project_id,
        generation,
        source.clone(),
        discarded,
    );
    settle(&mut controller, consumed);
    open(&mut controller, asset);
    let frozen = view(&controller);
    let authoritative = core(&source);
    let consumed = controller.consume_automation_session_recovery(
        source.manifest().project_id,
        generation,
        source.clone(),
        report,
        restored_cursor,
    );
    assert!(!consumed.model_changed);
    assert!(
        consumed.error_code.is_some(),
        "old restore identity must be diagnosed"
    );
    assert_view_frozen(&controller, &frozen);
    assert_eq!(core(&source), authoritative);
    assert_eq!(source.edit_cursor().unwrap(), current_cursor);
    assert!(
        controller
            .session_recovery
            .drain_observations_for_test()
            .iter()
            .all(|record| record.edit_session != restored_cursor.session)
    );
}

#[test]
fn old_accepted_and_save_receipts_do_not_rewind_gui_after_discard_epoch_change() {
    let (_temporary, mut controller, asset) = fixture("AutomationOriginDiscardOldReceipts");
    let generation = controller.automation_generation();
    let (source, old_accepted) = accept(&controller);
    let accepted = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        old_accepted.clone(),
    );
    settle(&mut controller, accepted);
    // Preserve a real old publication receipt for a later duplicate delivery.
    let old_saved = save(&source, asset, old_accepted.to);
    let published = controller.consume_automation_session_save(
        source.manifest().project_id,
        generation,
        source.clone(),
        old_saved.clone(),
    );
    settle(&mut controller, published);
    // Establish a distinct unpublished tail so discard is a real epoch change.
    let (_, tail) = accept(&controller);
    let accepted = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        tail,
    );
    settle(&mut controller, accepted);
    flush_original(&mut controller, &source);
    let discarded = discard(&source);
    let discarded_epoch = discarded.to.session;
    let consumed = controller.consume_automation_session_discard(
        source.manifest().project_id,
        generation,
        source.clone(),
        discarded,
    );
    settle(&mut controller, consumed);
    let frozen = view(&controller);
    let authoritative = core(&source);
    let old = controller.consume_automation_session_result(
        source.manifest().project_id,
        generation,
        source.clone(),
        old_accepted,
    );
    assert!(!old.model_changed && old.error_code.is_none(), "{old:?}");
    assert_view_frozen(&controller, &frozen);
    let old = controller.consume_automation_session_save(
        source.manifest().project_id,
        generation,
        source.clone(),
        old_saved,
    );
    assert!(!old.model_changed && old.error_code.is_none(), "{old:?}");
    assert_view_frozen(&controller, &frozen);
    assert_eq!(core(&source), authoritative);
    assert!(
        controller
            .session_recovery
            .drain_observations_for_test()
            .iter()
            .all(|record| record.edit_session == discarded_epoch)
    );
}

#[test]
fn discard_of_selected_unsaved_graph_retires_view_target_and_keeps_late_receipt_consumption() {
    let (_temporary, mut controller, asset) = fixture("AutomationOriginDiscardGraph");
    let source = controller.automation_session().unwrap();
    let generation = controller.automation_generation();
    let original_graph = controller.blueprint_snapshot().unwrap().graph;
    let blueprint_editor::GraphTarget::Definition { definition, .. } = original_graph;
    let before = core(&source);
    let context = controller.blueprint_edit_context().unwrap();
    let accepted = pollster::block_on(source.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::behavior::definition_ref(asset.into_raw(), definition),
                operation: "behavior.graph_create".parse().unwrap(),
                arguments: BTreeMap::from([(
                    "behavior.name".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("Discarded scratch graph".into()),
                )]),
                expected_revision: Some(context.document_revision),
                dry_run: false,
            },
        },
        "Create real unsaved graph".into(),
        before.published,
        before.cursor.unwrap(),
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{accepted:?}"
    );
    let consumed = controller.consume_automation_session_result(
        before.project,
        generation,
        source.clone(),
        accepted.clone(),
    );
    settle(&mut controller, consumed);
    let owner = read(&source, asset);
    let program = blueprint_editor::decode_program(&owner.document.bytes).unwrap();
    let graph = program
        .attachment
        .inline_definition()
        .unwrap()
        .graphs
        .iter()
        .find(|graph| graph.name == "Discarded scratch graph")
        .unwrap()
        .id;
    let target = blueprint_editor::GraphTarget::Definition { definition, graph };
    assert!(controller.select_blueprint_graph_target(target));
    settle(&mut controller, ProjectControllerOutcome::default());
    assert_eq!(controller.blueprint_snapshot().unwrap().graph, target);
    flush_original(&mut controller, &source);
    let discarded = discard(&source);
    let consumed = controller.consume_automation_session_discard(
        before.project,
        generation,
        source.clone(),
        discarded,
    );
    settle(&mut controller, consumed);
    assert_eq!(
        controller.blueprint_snapshot().unwrap().graph,
        original_graph
    );
    let saved = read(&source, asset);
    let program = blueprint_editor::decode_program(&saved.document.bytes).unwrap();
    assert!(
        !program
            .attachment
            .inline_definition()
            .unwrap()
            .graphs
            .iter()
            .any(|current| current.id == graph)
    );
    let frozen = view(&controller);
    let authoritative = core(&source);
    let late = controller.consume_automation_session_result(
        before.project,
        generation,
        source.clone(),
        accepted,
    );
    assert!(!late.model_changed && late.error_code.is_none(), "{late:?}");
    assert_view_frozen(&controller, &frozen);
    assert_eq!(core(&source), authoritative);
}
