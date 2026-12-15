//! A v3 toolbar save may publish the owner alone. A mixed plan requires project Save.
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

fn rename_prefab(controller: &mut ProjectController, asset: AssetId, name: &str) {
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
                    SemanticValue::Text(name.into()),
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
    assert_eq!(prefab.scene.entities[&prefab.root].name, name);
}

fn edit_graph(controller: &mut ProjectController, owner: AssetId, name: &str) {
    let context = controller.blueprint_edit_context().unwrap();
    assert_eq!(
        context.asset, owner,
        "embedded graphs must use their host asset"
    );
    let existing: std::collections::BTreeSet<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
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
        .find(|node| node.template == NodeTemplate::Text && !existing.contains(&node.id))
        .unwrap()
        .id;
    let renamed = controller.apply_blueprint_edit(BlueprintEditAction {
        context: controller.blueprint_edit_context().unwrap(),
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text(name.into()),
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

fn toolbar_save(
    controller: &mut ProjectController,
    template: ProjectAssetTemplate,
    graph: bool,
) -> ProjectControllerOutcome {
    if graph {
        controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Save,
        })
    } else if template == ProjectAssetTemplate::Ui {
        controller.ui_save()
    } else {
        controller.scene_save()
    }
}

fn scoped_save_case(name: &str, template: ProjectAssetTemplate, event: Option<&str>) {
    let (temporary, mut controller) = controller_fixture(name);
    let target: AssetId = create_asset_for_test(&mut controller, None, template)
        .parse()
        .unwrap();
    let other: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
        .parse()
        .unwrap();
    assert_ne!(target, other);
    save_fixture_before_durable_operation(&mut controller);
    let project = controller.current_project_id().unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    let documents = session.document_session().unwrap();
    let history = |asset| {
        documents
            .document_history(documents.current_open_document(asset).unwrap().baseline)
            .unwrap()
    };
    let saved_body = |asset| {
        pollster::block_on(documents.open_saved_document(asset))
            .unwrap()
            .working
            .encode()
    };
    let asset_count = controller.current_catalog().unwrap().assets.len();
    open(&mut controller, other);
    let original_other = read(&controller, other);
    open(&mut controller, target);
    let original = read(&controller, target);
    let original_history = history(target);
    let graph = event.is_some() || template == ProjectAssetTemplate::Blueprint;
    if let Some(event) = event {
        let target_graph = handler(&mut controller, target, event);
        select_graph(&mut controller, target, target_graph);
    }
    let edit_target = |controller: &mut ProjectController, name: &str| {
        if graph {
            edit_graph(controller, target, name);
        } else if template == ProjectAssetTemplate::Ui {
            rename_ui(controller, name);
        } else if template == ProjectAssetTemplate::Prefab {
            rename_prefab(controller, target, name);
        } else {
            let created = controller.scene_create_entity();
            settle(controller, created);
            let renamed =
                controller.scene_rename_entity(controller.scene_selected_entity().unwrap(), name);
            settle(controller, renamed);
        }
    };
    edit_target(&mut controller, "First target");
    let before = read(&controller, target);
    let before_history = history(target);
    assert!(before.document.dirty);
    assert!(before_history.undo_len > original_history.undo_len);
    assert_eq!(before.saved_revision, original.saved_revision);
    assert_eq!(saved_body(target).as_slice(), &*original.document.bytes);
    let selected_graph = graph.then(|| controller.blueprint_edit_context().unwrap().graph);
    let save = toolbar_save(&mut controller, template, graph);
    settle(&mut controller, save);
    let saved = read(&controller, target);
    assert_ne!(saved.saved_revision, original.saved_revision);
    assert_eq!(saved.document.bytes, before.document.bytes);
    assert_eq!(saved.document.revision, before.document.revision);
    assert!(!saved.document.dirty);
    assert_eq!(saved_body(target).as_slice(), &*before.document.bytes);
    assert_eq!(
        history(target),
        before_history,
        "Save is not a document edit"
    );
    assert_eq!(
        read(&controller, other).saved_revision,
        original_other.saved_revision
    );
    if let Some(graph) = selected_graph {
        let after = controller.blueprint_snapshot().unwrap();
        assert_eq!((after.asset, after.graph), (target, graph));
        assert_eq!(after.project_revision, saved.project_revision);
        assert_eq!(after.document_revision, before.document.revision);
        assert!(!after.dirty);
    }

    let clean = documents.state().unwrap();
    assert_eq!(clean.author, clean.saved_through);
    assert_eq!(clean.author, before.project_revision.value() + 1);
    let noop = toolbar_save(&mut controller, template, graph);
    settle(&mut controller, noop);
    assert_eq!(documents.state().unwrap(), clean);
    assert_eq!(history(target), before_history);
    assert_eq!(
        read(&controller, target).saved_revision,
        saved.saved_revision
    );

    // A second edit to the same owner plus an independent UI edit cannot be
    // published by one toolbar. Undo/Redo belongs only to the active UI.
    edit_target(&mut controller, "Second target");
    let second = read(&controller, target);
    let target_history = history(target);
    assert!(second.document.dirty);
    assert_ne!(second.document.bytes, saved.document.bytes);
    open(&mut controller, other);
    let other_history = history(other);
    rename_ui(&mut controller, "Other confirmed dirty UI");
    let changed_other = read(&controller, other);
    assert!(changed_other.document.dirty);
    assert_eq!(history(other).undo_len, other_history.undo_len + 1);
    for (command, expected) in [
        (ProjectCommand::Undo, &original_other),
        (ProjectCommand::Redo, &changed_other),
    ] {
        let moved = controller.execute(command, "UI history", CommandCompletionEffects::default());
        settle(&mut controller, moved);
        assert_eq!(
            read(&controller, other).document.bytes,
            expected.document.bytes
        );
        assert_eq!(
            read(&controller, target).document.bytes,
            second.document.bytes
        );
        assert_eq!(history(target), target_history);
    }
    open(&mut controller, target);
    if let Some(graph) = selected_graph {
        select_graph(&mut controller, target, graph);
    }
    let mixed = documents.state().unwrap();
    let rejected = toolbar_save(&mut controller, template, graph);
    let outcomes = drain_scene_tasks(&mut controller, rejected);
    let failures: Vec<_> = outcomes
        .iter()
        .filter(|outcome| outcome.error_code.is_some())
        .collect();
    assert_eq!(failures.len(), 1, "{outcomes:?}");
    assert_eq!(
        failures[0].error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::InvalidRequest
        ))
    );
    assert!(failures[0].status.contains("保存项目"), "{outcomes:?}");
    assert_eq!(documents.state().unwrap(), mixed);
    assert_eq!(history(target), target_history);
    for (edited, published) in [(&second, &saved), (&changed_other, &original_other)] {
        let current = read(&controller, edited.asset);
        assert!(current.document.dirty);
        assert_eq!(current.document.bytes, edited.document.bytes);
        assert_eq!(current.saved_revision, published.saved_revision);
        assert_eq!(
            saved_body(edited.asset).as_slice(),
            &*published.document.bytes
        );
    }

    save_fixture_before_durable_operation(&mut controller);
    let published = [read(&controller, target), read(&controller, other)];
    assert_eq!(published[0].document.bytes, second.document.bytes);
    assert_eq!(published[1].document.bytes, changed_other.document.bytes);
    assert_ne!(published[0].saved_revision, saved.saved_revision);
    assert_ne!(published[1].saved_revision, original_other.saved_revision);
    let writer = Arc::downgrade(&session);
    let closed = controller.close_project();
    settle(&mut controller, closed);
    drop(session);
    drop(controller);
    assert_eq!(
        writer.strong_count(),
        0,
        "cold open must acquire a new session"
    );

    let mut reopened = ProjectController::new();
    reopened.set_isolated_user_state_provider_for_test(temporary.path().join("cold-state"));
    let opened = reopened.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join(format!("{name}.cell"))
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut reopened, opened);
    assert_eq!(reopened.current_project_id(), Some(project));
    assert_eq!(
        reopened.current_catalog().unwrap().assets.len(),
        asset_count
    );
    for expected in published {
        open(&mut reopened, expected.asset);
        let actual = read(&reopened, expected.asset);
        assert_eq!(actual.document.bytes, expected.document.bytes);
        assert_eq!(actual.saved_revision, expected.saved_revision);
        assert!(!actual.document.dirty);
        if expected.asset == target
            && let Some(graph) = selected_graph
        {
            select_graph(&mut reopened, target, graph);
            let snapshot = reopened.blueprint_snapshot().unwrap();
            assert_eq!(snapshot.graph, graph);
            assert!(
                snapshot
                    .document
                    .nodes
                    .iter()
                    .any(|node| node.title == "Second target")
            );
            assert!(!snapshot.dirty);
        }
        assert_eq!(reopened.active_document_history().unwrap().undo_len, 0);
    }
}

#[test]
fn blueprint_document_save_rejects_mixed_plan_then_project_save_reopens_both() {
    scoped_save_case("ScopedBlueprint", ProjectAssetTemplate::Blueprint, None);
}

#[test]
fn ui_document_save_rejects_mixed_plan_then_project_save_reopens_both() {
    scoped_save_case("ScopedUi", ProjectAssetTemplate::Ui, None);
}

#[test]
fn scene_document_save_rejects_mixed_plan_then_project_save_reopens_both() {
    scoped_save_case("ScopedScene", ProjectAssetTemplate::Scene, None);
}

#[test]
fn prefab_document_save_rejects_mixed_plan_then_project_save_reopens_both() {
    scoped_save_case("ScopedPrefab", ProjectAssetTemplate::Prefab, None);
}

#[test]
fn embedded_ui_blueprint_save_publishes_host_and_rejects_mixed_plan() {
    scoped_save_case("ScopedUiGraph", ProjectAssetTemplate::Ui, Some("ui.mount"));
}

#[test]
fn embedded_scene_blueprint_save_publishes_host_and_rejects_mixed_plan() {
    scoped_save_case(
        "ScopedSceneGraph",
        ProjectAssetTemplate::Scene,
        Some("scene.ready"),
    );
}

#[test]
fn embedded_prefab_blueprint_save_publishes_host_and_rejects_mixed_plan() {
    scoped_save_case(
        "ScopedPrefabGraph",
        ProjectAssetTemplate::Prefab,
        Some("prefab.ready"),
    );
}
