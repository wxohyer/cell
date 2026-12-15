//! Document Save publishes its real owner while another confirmed document stays dirty.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use blueprint_editor::{GraphTarget, NodeTemplate, behavior::behavior_owner_ref};
use cell_project::{ProjectAuthorDocument, ProjectAuthorDocumentRequest};
use cell_semantics::{SemanticActionRequest, SemanticValue};

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|outcome| outcome.error_code.is_none()),
        "{outcomes:?}"
    );
}

fn read(controller: &ProjectController, asset: AssetId) -> ProjectAuthorDocument {
    let session = controller.session.as_ref().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            ),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}

fn trace_history_metadata(step: &str, changes: &[cell_project::ProjectChange]) {
    let summary = changes.iter().filter_map(|change| match change {
        cell_project::ProjectChange::WorkingCopyChanged { asset, dirty } => {
            Some(format!("working_copy asset={asset} dirty={dirty}"))
        }
        cell_project::ProjectChange::Semantic { asset, before_author_revision, after_author_revision, .. } => {
            Some(format!("author_revision asset={asset} before={before_author_revision:?} after={after_author_revision:?}"))
        }
        cell_project::ProjectChange::AssetRevisionChanged { asset, before, after } => {
            Some(format!("saved_pin asset={asset} before={before:?} after={after:?}"))
        }
        _ => None,
    }).take(16).collect::<Vec<_>>();
    eprintln!(
        "History metadata diagnostic step={step:?} source=original_receipt_inline total_changes={} metadata_first16={summary:?}",
        changes.len()
    );
}

fn trace_ui_reopen_metadata(
    controller: &ProjectController,
    session: &cell_project::ProjectSessionHandle,
    captured: &ProjectAuthorDocument,
    phase: &str,
) {
    let bounded = |text: &str| text.chars().take(160).collect::<String>();
    // Decode only the already captured Core body for root/name diagnostics; no
    // new author-document I/O, refresh, command, or mutation is performed here.
    let layout = ui_editor::UiProjectAdapter::new().decode_layout(&captured.document.bytes);
    let core_root = layout.as_ref().ok().map(|doc| doc.root);
    let core_name = layout
        .as_ref()
        .ok()
        .and_then(|doc| doc.nodes.get(&doc.root))
        .map(|node| bounded(&node.name));
    eprintln!(
        "UI reopen diagnostic phase={phase} source=read_author_document_captured expected_asset={} core_project={} core_pub={:?} core_doc_rev={} core_pin={:?} core_dirty={} core_body_root={:?} core_ui_root={core_root:?} core_name={core_name:?} decode_ok={}",
        captured.asset,
        captured.project,
        captured.project_revision,
        captured.document.revision,
        captured.saved_revision,
        captured.document.dirty,
        captured.document.bytes.root_identity(),
        layout.is_ok(),
    );
    eprintln!(
        "UI reopen diagnostic phase={phase} source=controller_getters active={:?} graph={:?} ui_session_edits={} ui_refresh_requested={} ui_pending=unavailable_private layout_projection_deferred=unavailable_private task_pending={} operation_pending={} publication_pending={} author_read_requested={} background_read={} binding_matches={} controller_pub={:?} ui_error={:?}",
        controller.active_document(),
        controller.blueprint_graph_target(),
        controller.ui_author.session_edits,
        controller.ui_author.refresh_requested,
        controller.tasks.is_pending(),
        controller.has_pending_operation(),
        controller.has_pending_publication(),
        controller.author_read_requested(),
        controller.background_read_in_flight(),
        controller
            .session
            .as_ref()
            .is_some_and(|bound| Arc::ptr_eq(bound, session)),
        controller.document_revision,
        controller.ui_error().map(bounded),
    );
    match session.current_catalog() {
        Ok(catalog) => eprintln!(
            "UI reopen diagnostic phase={phase} source=current_catalog asset={} live_saved_pin={:?}",
            captured.asset,
            catalog
                .assets
                .get(&captured.asset)
                .and_then(|asset| asset.current_revision)
        ),
        Err(error) => eprintln!(
            "UI reopen diagnostic phase={phase} source=current_catalog code={:?} error={:?}",
            error.code(),
            bounded(error.provider_message())
        ),
    }
    match session.edit_cursor() {
        Ok(cursor) => match session.session_author_image(
            captured.project,
            captured.asset,
            captured.project_revision,
            cursor,
            32 * 1024 * 1024,
        ) {
            Ok(image) => eprintln!(
                "UI reopen diagnostic phase={phase} source=session_author_image_live cursor={cursor:?} image_project={} image_asset={} image_pub={:?} image_cursor={:?} image_doc_rev={} image_dirty={} image_body_root={:?}",
                image.project,
                image.asset,
                image.published_revision,
                image.cursor,
                image.document.revision,
                image.document.dirty,
                image.document.bytes.root_identity(),
            ),
            Err(error) => eprintln!(
                "UI reopen diagnostic phase={phase} source=session_author_image_live cursor={cursor:?} code={:?} error={:?}",
                error.code(),
                bounded(error.provider_message())
            ),
        },
        Err(error) => eprintln!(
            "UI reopen diagnostic phase={phase} source=edit_cursor code={:?} error={:?}",
            error.code(),
            bounded(error.provider_message())
        ),
    }
    match controller.ui_snapshot() {
        Some(view) => {
            let root = view.document.as_ref().map(|doc| doc.root);
            let name = view
                .document
                .as_ref()
                .and_then(|doc| doc.nodes.get(&doc.root))
                .map(|node| bounded(&node.name));
            eprintln!(
                "UI reopen diagnostic phase={phase} source=ui_snapshot_existing_projection view_project={} view_asset={} view_pub={:?} view_doc_rev={} view_cursor={:?} view_dirty={} view_ui_root={root:?} view_name={name:?}",
                view.project,
                view.asset,
                view.project_revision,
                view.document_revision,
                view.edit_cursor,
                view.dirty,
            );
        }
        None => eprintln!(
            "UI reopen diagnostic phase={phase} source=ui_snapshot_existing_projection present=false"
        ),
    }
}

fn fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
    let (temporary, mut controller) = session_controller_fixture(name);
    // Hold automatic publication while explicitly exercising DocumentSave and ProjectSave.
    controller.author_interaction_active = true;
    (temporary, controller)
}

fn open(controller: &mut ProjectController, asset: AssetId) {
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(controller, opened);
}

fn handler(controller: &mut ProjectController, asset: AssetId, event: &str) -> GraphTarget {
    let initial = if matches!(event, "scene.ready" | "prefab.ready") {
        controller.ensure_spatial_ready_handler()
    } else {
        let author = read(controller, asset);
        controller.execute(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: behavior_owner_ref(asset.into_raw()),
                    operation: "behavior.event_handler_ensure".parse().unwrap(),
                    arguments: BTreeMap::from([(
                        "behavior.host_event".parse().unwrap(),
                        SemanticValue::Text(event.into()),
                    )]),
                    expected_revision: Some(author.document.revision),
                    dry_run: false,
                },
            },
            "Ensure scoped owner graph",
            CommandCompletionEffects::default(),
        )
    };
    settle(controller, initial);
    let author = read(controller, asset);
    let projection = super::super::author_graph::decode_owner_graph(
        &author.document.domain,
        &author.document.bytes,
        None,
    )
    .unwrap();
    let definition = projection.definition.unwrap();
    let handler = definition
        .handlers
        .iter()
        .find(|handler| handler.host_event == event && handler.target.is_none())
        .unwrap();
    GraphTarget::Definition {
        definition: definition.id,
        graph: handler.graph,
    }
}

fn select_graph(controller: &mut ProjectController, owner: AssetId, graph: GraphTarget) {
    controller.select_blueprint_graph_target(graph);
    assert_eq!(controller.blueprint_graph_target(), Some(graph));
    if let Some(refresh) = controller.start_blueprint_refresh() {
        settle(controller, refresh);
    }
    let context = controller.blueprint_edit_context().unwrap();
    assert_eq!(context.project, controller.current_project_id().unwrap());
    assert_eq!(context.asset, owner);
    assert_eq!(context.graph, graph);
    let author = read(controller, owner);
    assert_eq!(context.project_revision, author.project_revision);
    assert_eq!(context.document_revision, author.document.revision);
}

fn rename_prefab(controller: &mut ProjectController, asset: AssetId) {
    assert_eq!(
        controller.active_document(),
        Some((asset, EditorKind::Prefab))
    );
    let author = read(controller, asset);
    assert_eq!(author.document.domain, "cell.prefab");
    let prefab = scene_editor::PrefabProjectAdapter::new()
        .decode(&author.document.bytes)
        .unwrap();
    let renamed = controller.execute(
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: scene_editor::prefab_entity_ref(asset, prefab.root),
                operation: "prefab.entity_rename".parse().unwrap(),
                arguments: BTreeMap::from([(
                    "prefab.name".parse().unwrap(),
                    SemanticValue::Text("Scoped target Prefab root".into()),
                )]),
                expected_revision: Some(author.document.revision),
                dry_run: false,
            },
        },
        "Rename scoped Prefab root",
        CommandCompletionEffects::default(),
    );
    settle(controller, renamed);
    let changed = read(controller, asset);
    let prefab = scene_editor::PrefabProjectAdapter::new()
        .decode(&changed.document.bytes)
        .unwrap();
    assert_eq!(
        prefab.scene.entities[&prefab.root].name,
        "Scoped target Prefab root"
    );
}

fn history_step(controller: &mut ProjectController, redo: bool, step: &str) {
    let session = controller.session.as_ref().unwrap().clone();
    let before = session.history_state().unwrap();
    let cursor = session.edit_cursor().unwrap();
    let revision = session.current_explorer_snapshot().unwrap().generation;
    let pending_before = (
        controller.tasks.is_pending(),
        controller.has_pending_operation(),
        controller.has_pending_publication(),
    );
    let moved = controller.execute(
        if redo {
            ProjectCommand::Redo
        } else {
            ProjectCommand::Undo
        },
        step,
        CommandCompletionEffects::default(),
    );
    assert!(moved.error_code.is_none(), "step={step}: {moved:?}");
    let pending_after_dispatch = (
        controller.tasks.is_pending(),
        controller.has_pending_operation(),
        controller.has_pending_publication(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let event = loop {
        if let Some(event) = controller.tasks.poll() {
            break event.expect("history task must return its formal receipt");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "step={step}: receipt timed out"
        );
        std::thread::yield_now();
    };
    // Diagnostic only: borrow the first actual event without converting,
    // swallowing or relaxing the original receipt assertion below.
    fn bounded(text: &str, max_chars: usize) -> String {
        text.chars().take(max_chars).collect()
    }
    let pending_after_poll = (
        controller.tasks.is_pending(),
        controller.has_pending_operation(),
        controller.has_pending_publication(),
    );
    eprintln!(
        "History event diagnostic step={:?} moved_status={:?} pending_tuple=(task,operation,publication) before={pending_before:?} after_dispatch={pending_after_dispatch:?} after_poll={pending_after_poll:?} discriminant={:?}",
        bounded(step, 80),
        bounded(&moved.status, 160),
        std::mem::discriminant(&event),
    );
    macro_rules! trace_history_result {
        ($variant:literal, $project:expr, $source:expr, $label:expr, $result:expr) => {{
            let project_match = *($project) == session.manifest().project_id;
            let session_match = Arc::ptr_eq($source, &session);
            match $result {
                Ok(receipt) => {
                    let diagnostics = receipt.diagnostics.iter().take(4).map(|diagnostic| {
                        (format!("{:?}", diagnostic.code), bounded(&diagnostic.message, 160))
                    }).collect::<Vec<_>>();
                    eprintln!(
                        "History event diagnostic step={:?} variant={} project={} project_match={project_match} session_match={session_match} label={:?} outcome=Ok command_id={} status={:?} published={:?} from={:?} to={:?} history={:?} diagnostics_total={} diagnostics_first4={diagnostics:?}",
                        bounded(step, 80), $variant, $project, bounded($label, 80),
                        receipt.command_id, receipt.status, receipt.published_revision,
                        receipt.from, receipt.to, receipt.history, receipt.diagnostics.len(),
                    );
                }
                Err(error) => eprintln!(
                    "History event diagnostic step={:?} variant={} project={} project_match={project_match} session_match={session_match} label={:?} outcome=Err code={:?} operation={:?} message={:?}",
                    bounded(step, 80), $variant, $project, bounded($label, 80),
                    error.code(), bounded(error.operation(), 80), bounded(error.provider_message(), 160),
                ),
            }
        }};
    }
    match &event {
        ProjectTaskEvent::Blueprint(blueprint_author::BlueprintTaskEvent::HistoryReceipt {
            project,
            session: source,
            label,
            result,
            ..
        }) => {
            trace_history_result!("Blueprint::HistoryReceipt", project, source, label, result);
            if step == "RedoSave:full-chain"
                && let Ok(receipt) = result
            {
                match &receipt.changes {
                    cell_project::ProjectSessionChangeDelivery::Inline { changes } => {
                        trace_history_metadata(step, changes)
                    }
                    cell_project::ProjectSessionChangeDelivery::Reference { reference } => {
                        eprintln!(
                            "History metadata diagnostic step={step:?} source=original_receipt_reference command={} total_changes={} digest={} metadata_not_inlined=true no_extra_read=true",
                            reference.command_id, reference.total_changes, reference.digest,
                        )
                    }
                }
            }
        }
        ProjectTaskEvent::SessionHistoryCompleted {
            project,
            session: source,
            label,
            result,
            ..
        } => {
            trace_history_result!("SessionHistoryCompleted", project, source, label, result);
            if step == "RedoSave:full-chain"
                && let Ok(receipt) = result
            {
                trace_history_metadata(step, &receipt.changes);
            }
        }
        ProjectTaskEvent::Blueprint(inner) => eprintln!(
            "History event diagnostic step={:?} variant=Blueprint::other inner_discriminant={:?}",
            bounded(step, 80),
            std::mem::discriminant(inner),
        ),
        ProjectTaskEvent::Observed { event: inner, .. } => eprintln!(
            "History event diagnostic step={:?} variant=Observed inner_discriminant={:?}",
            bounded(step, 80),
            std::mem::discriminant(inner.as_ref()),
        ),
        _ => eprintln!(
            "History event diagnostic step={:?} variant=other discriminant={:?}",
            bounded(step, 80),
            std::mem::discriminant(&event),
        ),
    }
    // Read-only observation of the two real receipt protocols. Every field
    // below borrows its original result; the production event stays untouched
    // and is requeued for the normal controller consumer below.
    struct BorrowedHistoryObservation<'a> {
        command_id: &'a cell_project::ProjectCommandId,
        published_revision: &'a cell_project::ProjectRevision,
        from: &'a cell_project::ProjectEditCursor,
        to: &'a cell_project::ProjectEditCursor,
        history: &'a cell_project::ProjectHistoryState,
        status: &'a cell_project::ProjectSessionEditStatus,
        diagnostics: &'a [cell_project::ProjectDiagnostic],
    }
    macro_rules! borrow_history_result {
        ($result:expr) => {
            ($result)
                .as_ref()
                .map(|receipt| BorrowedHistoryObservation {
                    command_id: &receipt.command_id,
                    published_revision: &receipt.published_revision,
                    from: &receipt.from,
                    to: &receipt.to,
                    history: &receipt.history,
                    status: &receipt.status,
                    diagnostics: &receipt.diagnostics,
                })
        };
    }
    let (project, source, result) = match &event {
        ProjectTaskEvent::Blueprint(blueprint_author::BlueprintTaskEvent::HistoryReceipt {
            project,
            session: source,
            result,
            ..
        }) => (project, source, borrow_history_result!(result)),
        ProjectTaskEvent::SessionHistoryCompleted {
            project,
            session: source,
            result,
            ..
        } => (project, source, borrow_history_result!(result)),
        _ => panic!("step={step}: expected the actual history receipt"),
    };
    assert_eq!(*project, session.manifest().project_id);
    assert!(Arc::ptr_eq(source, &session));
    match result {
        Ok(receipt) => eprintln!(
            "Observed history step={step:?} command={} command_id={} project={} scope={:?} graph={:?} published={:?} from={:?} to={:?} before_history={before:?} result_history={:?} status={:?} diagnostics={:?}",
            if redo { "Redo" } else { "Undo" },
            receipt.command_id,
            project,
            controller.active_document(),
            controller.blueprint_graph_target(),
            receipt.published_revision,
            receipt.from,
            receipt.to,
            receipt.history,
            receipt.status,
            receipt.diagnostics,
        ),
        Err(error) => eprintln!(
            "Observed history step={step:?} project={project} scope={:?} cursor={cursor:?} before_history={before:?} error={error:?}",
            controller.active_document(),
        ),
    }
    // Requeue the exact receipt unchanged: the normal poll_async path must still
    // consume it, including recovery bookkeeping and retained-view refreshes.
    controller
        .tasks
        .dispatch(move || async move { event })
        .unwrap();
    settle(controller, moved);
    let after = session.history_state().unwrap();
    assert_eq!(session.edit_cursor().unwrap().session, cursor.session);
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        revision
    );
    if redo {
        assert_eq!(after.undo_len, before.undo_len + 1);
        assert_eq!(after.redo_len + 1, before.redo_len);
    } else {
        assert_eq!(after.undo_len + 1, before.undo_len);
        assert_eq!(after.redo_len, before.redo_len + 1);
    }
}

fn edit_graph(controller: &mut ProjectController, owner: AssetId) {
    let context = controller.blueprint_edit_context().unwrap();
    assert_eq!(
        context.asset, owner,
        "embedded graphs must use their host asset"
    );
    let created = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: NodeTemplate::Text,
            position: math::Vec2::ZERO,
        },
    });
    settle(controller, created);
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::Text)
        .unwrap()
        .id;
    let renamed = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("Scoped target graph".into()),
        },
    });
    settle(controller, renamed);
}

fn rename_ui(controller: &mut ProjectController, name: &str) {
    let root = controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let selected = controller.ui_select_node(root);
    settle(controller, selected);
    let renamed = controller.ui_set_property("name", SemanticValue::Text(name.into()));
    settle(controller, renamed);
}

fn assert_author(controller: &ProjectController, expected: &ProjectAuthorDocument, dirty: bool) {
    let current = read(controller, expected.asset);
    assert_eq!(current.document.bytes, expected.document.bytes);
    assert_eq!(current.document.revision, expected.document.revision);
    assert_eq!(current.document.dirty, dirty);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut attempts = 0usize;
    let metadata = loop {
        if let Some(metadata) =
            controller.current_session_author_metadata(current.asset, current.project_revision)
        {
            break metadata;
        }
        attempts += 1;
        let session = controller.session.as_ref().unwrap();
        // Diagnose the original readonly proof; never retry an author Command.
        let observation = session.edit_cursor().and_then(|cursor| {
            session
                .session_author_image(
                    current.project,
                    current.asset,
                    current.project_revision,
                    cursor,
                    32 * 1024 * 1024,
                )
                .map(|image| {
                    assert_eq!(image.project, current.project);
                    assert_eq!(image.asset, current.asset);
                    assert_eq!(image.published_revision, current.project_revision);
                    assert_eq!(image.cursor, cursor);
                    assert_eq!(image.document.revision, current.document.revision);
                    assert_eq!(image.document.dirty, dirty);
                    cursor
                })
        });
        match &observation {
            Ok(cursor) => eprintln!(
                "readonly author metadata proof raced: attempt={attempts} project={} asset={} published={:?} cursor={cursor:?}",
                current.project, current.asset, current.project_revision,
            ),
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => eprintln!(
                "readonly author metadata Busy: attempt={attempts} project={} asset={} published={:?} error={error:?}",
                current.project, current.asset, current.project_revision,
            ),
            Err(error) => panic!(
                "readonly author metadata proof failed: project={} asset={} published={:?} error={error:?}",
                current.project, current.asset, current.project_revision,
            ),
        }
        assert!(
            std::time::Instant::now() < deadline,
            "readonly author metadata proof timed out: attempts={attempts} project={} asset={} published={:?} observation={observation:?}",
            current.project,
            current.asset,
            current.project_revision,
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    assert_eq!(metadata.document_revision, current.document.revision);
    assert_eq!(metadata.dirty, dirty);
}

fn scoped_save_case(name: &str, template: ProjectAssetTemplate, event: Option<&str>) {
    let (temporary, mut controller) = fixture(name);
    let target: AssetId = create_asset_for_test(&mut controller, None, template)
        .parse()
        .unwrap();
    let other: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    assert_ne!(target, other);
    // Scoped Save requires existing catalog entries and saved asset revisions.
    let setup = controller.save_project();
    settle(&mut controller, setup);
    let project = controller.current_project_id().unwrap();
    let asset_count = controller.current_catalog().unwrap().assets.len();
    let target_original = read(&controller, target);
    let other_original = read(&controller, other);
    assert!(target_original.saved_revision.is_some());
    assert!(other_original.saved_revision.is_some());
    let initial_history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    open(&mut controller, other);
    let original_ui = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
    let other_original_name = original_ui.nodes[&original_ui.root].name.clone();
    open(&mut controller, target);
    let graph = if let Some(event) = event {
        let graph = handler(&mut controller, target, event);
        select_graph(&mut controller, target, graph);
        Some(graph)
    } else {
        None
    };
    if event.is_some() || template == ProjectAssetTemplate::Blueprint {
        edit_graph(&mut controller, target);
    } else if template == ProjectAssetTemplate::Ui {
        rename_ui(&mut controller, "Scoped target UI");
    } else if template == ProjectAssetTemplate::Prefab {
        rename_prefab(&mut controller, target);
    } else {
        let created = controller.scene_create_entity();
        settle(&mut controller, created);
        let entity = controller.scene_selected_entity().unwrap();
        let renamed = controller.scene_rename_entity(entity, "Scoped target spatial document");
        settle(&mut controller, renamed);
    }
    open(&mut controller, other);
    rename_ui(&mut controller, "Other confirmed dirty UI");
    let target_before = read(&controller, target);
    let other_before = read(&controller, other);
    assert!(target_before.document.dirty);
    assert!(other_before.document.dirty);
    assert_eq!(
        target_before.project_revision,
        other_before.project_revision
    );
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let history = session.history_state().unwrap();
    assert!(history.can_undo);
    assert_eq!(history.redo_len, 0);
    let author_steps = history.undo_len - initial_history.undo_len;
    assert!(
        author_steps >= 2,
        "both assets must have real author history"
    );

    open(&mut controller, target);
    if let Some(graph) = graph {
        select_graph(&mut controller, target, graph);
    }
    let graph_before = if event.is_some() || template == ProjectAssetTemplate::Blueprint {
        Some(controller.blueprint_snapshot().unwrap().clone())
    } else {
        None
    };
    let saved = if graph_before.is_some() {
        // The workbench Save action saves all documents. Exercise the
        // scoped Session command here, including its host-owner resolution.
        controller.save_blueprint_session_edits("Save graph owner")
    } else if template == ProjectAssetTemplate::Ui {
        controller.ui_save()
    } else {
        controller.scene_save()
    };
    settle(&mut controller, saved);

    let target_saved = read(&controller, target);
    let other_unsaved = read(&controller, other);
    assert_eq!(
        target_saved.project_revision.value(),
        target_before.project_revision.value() + 1
    );
    assert_ne!(target_saved.saved_revision, target_before.saved_revision);
    assert_eq!(other_unsaved.saved_revision, other_before.saved_revision);
    assert_eq!(
        session.edit_cursor().unwrap(),
        cursor,
        "Save must not add an author edit"
    );
    let saved_history = session.history_state().unwrap();
    assert_eq!(saved_history.undo_len, history.undo_len + 1);
    assert_eq!(saved_history.redo_len, 0);
    assert!(saved_history.can_undo);
    assert!(!saved_history.can_redo);
    assert_eq!(
        controller.current_catalog().unwrap().assets.len(),
        asset_count
    );
    assert_author(&controller, &target_before, false);
    assert_author(&controller, &other_before, true);
    if let Some(before) = &graph_before {
        let after = controller.blueprint_snapshot().unwrap();
        assert!(Arc::ptr_eq(&before.document, &after.document));
        assert_eq!(after.asset, target);
        assert_eq!(after.graph, before.graph);
        assert_eq!(after.document_revision, before.document_revision);
        assert_eq!(after.edit_cursor, Some(cursor));
        assert_eq!(after.project_revision, target_saved.project_revision);
        assert!(!after.dirty);
    } else if template == ProjectAssetTemplate::Ui {
        let after = controller.ui_snapshot().unwrap();
        assert_eq!(after.edit_cursor, Some(cursor));
        assert_eq!(after.project_revision, target_saved.project_revision);
        assert_eq!(after.document_revision, target_before.document.revision);
        assert!(!after.dirty);
    } else if template == ProjectAssetTemplate::Scene {
        let after = controller.scene_snapshot().unwrap();
        assert_eq!(after.project_revision, target_saved.project_revision);
        assert_eq!(after.author_revision, target_before.document.revision);
        assert!(!after.author_dirty);
        assert_eq!(controller.scene.session_author_cursors[&target], cursor);
    } else {
        assert_eq!(
            controller.active_document(),
            Some((target, EditorKind::Prefab))
        );
        assert_eq!(target_saved.document.domain, "cell.prefab");
    }

    // Exercise the real save receipt even when the UI's public clean fast path would skip it.
    let noop = if graph_before.is_some() {
        controller.save_blueprint_session_edits("Save clean graph owner")
    } else if template == ProjectAssetTemplate::Ui {
        controller.save_ui_session_edits("Save clean UI owner")
    } else {
        controller.save_scene_session_edits("Save clean spatial owner")
    };
    settle(&mut controller, noop);
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    assert_eq!(session.history_state().unwrap(), saved_history);
    let clean_noop = read(&controller, target);
    assert_eq!(clean_noop.project_revision, target_saved.project_revision);
    assert_eq!(clean_noop.saved_revision, target_saved.saved_revision);
    assert_author(&controller, &target_saved, false);
    assert_author(&controller, &other_before, true);

    // Save is its own reversible history step: Undo changes its pin/baseline,
    // while retaining both complete confirmed author bodies.
    history_step(&mut controller, false, "UndoSave:first");
    assert_author(&controller, &target_before, true);
    assert_author(&controller, &other_before, true);
    assert_eq!(
        read(&controller, target).saved_revision,
        target_before.saved_revision
    );
    assert_eq!(
        read(&controller, other).saved_revision,
        other_before.saved_revision
    );
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(session.history_state().unwrap().undo_len, history.undo_len);
    assert_eq!(session.history_state().unwrap().redo_len, 1);
    history_step(&mut controller, true, "RedoSave:first");
    assert_eq!(session.edit_cursor().unwrap().seq, cursor.seq + 2);
    assert_eq!(session.history_state().unwrap(), saved_history);
    assert_author(&controller, &target_saved, false);
    assert_eq!(
        read(&controller, target).saved_revision,
        target_saved.saved_revision
    );
    assert_author(&controller, &other_before, true);
    assert_eq!(
        read(&controller, other).saved_revision,
        other_before.saved_revision
    );

    // Rewind Save and every accepted author edit, without touching asset creation.
    history_step(&mut controller, false, "UndoSave:full-rewind");
    assert_author(&controller, &target_before, true);
    assert_author(&controller, &other_before, true);
    history_step(&mut controller, false, "UndoAuthor:other-UI");
    open(&mut controller, other);
    let core_author = read(&controller, other);
    let core_ui = ui_editor::UiProjectAdapter::new()
        .decode_layout(&core_author.document.bytes)
        .unwrap();
    let view = controller.ui_snapshot().unwrap();
    let undone_ui = view.document.as_ref().unwrap();
    eprintln!(
        "Observed root after=UndoAuthor:other-UI expected_project={project} expected_asset={other} active={:?} graph={:?} cursor={:?} history={:?} core_project={} core_asset={} core_domain={} core_pub={:?} core_doc_rev={} core_pin={:?} core_dirty={} core_root={} core_name={:?} view_project={} view_asset={} view_pub={:?} view_doc_rev={} view_cursor={:?} view_dirty={} view_root={} view_name={:?} expected_name={:?}",
        controller.active_document(),
        controller.blueprint_graph_target(),
        session.edit_cursor().unwrap(),
        session.history_state().unwrap(),
        core_author.project,
        core_author.asset,
        core_author.document.domain,
        core_author.project_revision,
        core_author.document.revision,
        core_author.saved_revision,
        core_author.document.dirty,
        core_ui.root,
        core_ui.nodes[&core_ui.root].name,
        view.project,
        view.asset,
        view.project_revision,
        view.document_revision,
        view.edit_cursor,
        view.dirty,
        undone_ui.root,
        undone_ui.nodes[&undone_ui.root].name,
        other_original_name,
    );
    assert_eq!(core_author.project, project);
    assert_eq!(core_author.asset, other);
    assert_eq!(core_author.document.domain, "cell.ui");
    assert_eq!(view.project, project);
    assert_eq!(view.asset, other);
    assert_eq!(view.project_revision, core_author.project_revision);
    assert_eq!(undone_ui.root, core_ui.root);
    assert_eq!(undone_ui.nodes[&undone_ui.root].name, other_original_name);
    for index in 1..author_steps {
        history_step(
            &mut controller,
            false,
            &format!("UndoAuthor:target:{index}"),
        );
    }
    assert_eq!(
        session.history_state().unwrap().undo_len,
        initial_history.undo_len
    );
    assert_eq!(session.history_state().unwrap().redo_len, author_steps + 1);
    for original in [&target_original, &other_original] {
        let actual = read(&controller, original.asset);
        assert_eq!(actual.document.bytes, original.document.bytes);
        assert_eq!(actual.saved_revision, original.saved_revision);
    }
    for index in 0..=author_steps {
        let step = if index == author_steps {
            "RedoSave:full-chain".to_owned()
        } else if index + 1 == author_steps {
            "RedoAuthor:other-UI".to_owned()
        } else {
            format!("RedoAuthor:target:{}", index + 1)
        };
        history_step(&mut controller, true, &step);
    }
    assert_eq!(session.history_state().unwrap(), saved_history);
    let redone = read(&controller, other);
    assert_eq!(redone.document.bytes, other_before.document.bytes);
    assert_eq!(redone.document.revision, other_before.document.revision);
    assert!(redone.document.dirty);
    assert_eq!(redone.saved_revision, other_before.saved_revision);
    assert_author(&controller, &target_saved, false);
    trace_ui_reopen_metadata(&controller, &session, &redone, "before-final-open-other");
    open(&mut controller, other);
    trace_ui_reopen_metadata(&controller, &session, &redone, "after-final-open-other");
    let other_view = controller.ui_snapshot().unwrap();
    assert!(other_view.dirty);
    assert_eq!(other_view.edit_cursor, Some(session.edit_cursor().unwrap()));
    assert_eq!(other_view.project_revision, target_saved.project_revision);
    assert_eq!(other_view.document_revision, redone.document.revision);

    let before_project_save = session.edit_cursor().unwrap();
    let project_save = controller.save_project();
    settle(&mut controller, project_save);
    assert_eq!(session.edit_cursor().unwrap(), before_project_save);
    assert_author(&controller, &target_saved, false);
    assert_author(&controller, &redone, false);
    assert_eq!(
        read(&controller, target).saved_revision,
        target_saved.saved_revision
    );
    assert_ne!(
        read(&controller, other).saved_revision,
        other_before.saved_revision
    );
    let target_published = read(&controller, target);
    let other_published = read(&controller, other);
    assert_eq!(
        target_published.project_revision.value(),
        target_saved.project_revision.value() + 1
    );
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    settle(&mut controller, closed);
    retire_controller_for_reopen(controller, session);

    let mut reopened = ProjectController::new();
    reopened.set_isolated_user_state_provider_for_test(temporary.path().join("cold-state"));
    let opened = reopened.open_session_project_for_test(
        &temporary.path().join(format!("{name}.cell")),
        ProjectAccessMode::Writable,
    );
    settle(&mut reopened, opened);
    reopened.author_interaction_active = true;
    assert_eq!(reopened.current_project_id(), Some(project));
    assert_eq!(
        reopened.current_catalog().unwrap().assets.len(),
        asset_count
    );
    for expected in [target_published, other_published] {
        open(&mut reopened, expected.asset);
        let actual = read(&reopened, expected.asset);
        assert_eq!(actual.document.bytes, expected.document.bytes);
        assert_eq!(actual.saved_revision, expected.saved_revision);
        assert!(!actual.document.dirty);
    }
}

#[test]
fn blueprint_document_save_keeps_other_dirty_then_project_save_reopens_both() {
    scoped_save_case("ScopedBlueprint", ProjectAssetTemplate::Blueprint, None);
}

#[test]
fn ui_document_save_keeps_other_dirty_then_project_save_reopens_both() {
    scoped_save_case("ScopedUi", ProjectAssetTemplate::Ui, None);
}

#[test]
fn scene_document_save_keeps_other_dirty_then_project_save_reopens_both() {
    scoped_save_case("ScopedScene", ProjectAssetTemplate::Scene, None);
}

#[test]
fn prefab_document_save_keeps_other_dirty_then_project_save_reopens_both() {
    scoped_save_case("ScopedPrefab", ProjectAssetTemplate::Prefab, None);
}

#[test]
fn embedded_ui_blueprint_save_publishes_host_and_keeps_other_dirty() {
    scoped_save_case("ScopedUiGraph", ProjectAssetTemplate::Ui, Some("ui.mount"));
}

#[test]
fn embedded_scene_blueprint_save_publishes_host_and_keeps_other_dirty() {
    scoped_save_case(
        "ScopedSceneGraph",
        ProjectAssetTemplate::Scene,
        Some("scene.ready"),
    );
}

#[test]
fn embedded_prefab_blueprint_save_publishes_host_and_keeps_other_dirty() {
    scoped_save_case(
        "ScopedPrefabGraph",
        ProjectAssetTemplate::Prefab,
        Some("prefab.ready"),
    );
}
