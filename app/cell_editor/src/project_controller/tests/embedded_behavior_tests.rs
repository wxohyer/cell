//! GUI Controller and public semantic commands edit one complete owning asset.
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
fn handler(controller: &mut ProjectController, asset: AssetId, event: &str) -> GraphTarget {
    let author = read(controller, asset);
    let initial = controller.execute(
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
        "创建所属资源事件",
        CommandCompletionEffects::default(),
    );
    settle(controller, initial);
    let author = read(controller, asset);
    let data: serde_json::Value = serde_json::from_slice(&author.document.bytes).unwrap();
    let behavior = if author.document.domain == "cell.prefab" {
        &data["scene"]["attachment"]["source"]
    } else {
        &data["attachment"]["source"]
    };
    assert_eq!(
        behavior["kind"], "inline",
        "fresh author template retains a real inline source"
    );
    GraphTarget::Definition {
        definition: serde_json::from_value(behavior["definition"]["id"].clone()).unwrap(),
        graph: serde_json::from_value(behavior["definition"]["handlers"][0]["graph"].clone())
            .unwrap(),
    }
}

#[test]
fn ui_and_scene_graph_controller_commit_the_owner_and_reopen_with_the_same_identity() {
    for (name, template, event, schema) in [
        (
            "UiOwnedGraph",
            ProjectAssetTemplate::Ui,
            "ui.mount",
            ui_editor::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION,
        ),
        (
            "SceneOwnedGraph",
            ProjectAssetTemplate::Scene,
            "scene.ready",
            cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION,
        ),
    ] {
        let (temp, mut controller) = controller_fixture(name);
        let asset: AssetId = create_asset_for_test(&mut controller, None, template)
            .parse()
            .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, asset);
        settle(&mut controller, opened);
        let before_assets = controller.document_catalog().unwrap().len();
        let graph = handler(&mut controller, asset, event);
        assert!(controller.select_blueprint_graph_target(graph));
        let refresh = controller.start_blueprint_refresh().unwrap();
        settle(&mut controller, refresh);
        let context = controller.blueprint_edit_context().unwrap();
        assert_eq!(context.asset, asset);
        assert_eq!(context.graph, graph);
        let initial = controller.apply_blueprint_edit(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Create {
                template: NodeTemplate::Float,
                position: math::Vec2::new(12., 24.),
            },
        });
        settle(&mut controller, initial);
        let node = controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::Float)
            .unwrap()
            .id;
        let author = read(&controller, asset);
        assert_eq!(author.document.revision, context.document_revision + 1);
        assert_eq!(
            controller.document_catalog().unwrap().len(),
            before_assets,
            "no hidden Blueprint asset"
        );
        if template == ProjectAssetTemplate::Ui {
            let snapshot = controller.ui_snapshot().unwrap();
            assert_eq!(
                snapshot.document_revision, author.document.revision,
                "owner view must refresh with the graph"
            );
            assert!(
                snapshot
                    .document
                    .as_ref()
                    .unwrap()
                    .attachment
                    .as_ref()
                    .unwrap()
                    .inline_definition()
                    .unwrap()
                    .graph(match graph {
                        GraphTarget::Definition { graph, .. } => graph,
                    })
                    .unwrap()
                    .nodes
                    .iter()
                    .any(|stored| stored.id == node)
            );
        }
        let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        settle(&mut controller, undo);
        assert!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .is_none()
        );
        let redo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        settle(&mut controller, redo);
        assert!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .is_some()
        );
        let saved = controller.save_project();
        settle(&mut controller, saved);
        let persisted = read(&controller, asset);
        assert!(!persisted.document.dirty);
        let data: serde_json::Value = serde_json::from_slice(&persisted.document.bytes).unwrap();
        assert_eq!(data["schema_version"], schema);
        let source = controller.session.as_ref().unwrap().clone();
        let closed = controller.close_project();
        assert!(closed.error_code.is_none());
        settle(&mut controller, closed);
        retire_controller_for_reopen(controller, source);
        let path = temp.path().join(format!("{name}.cell"));
        let mut reopened = ProjectController::new();
        let opened = reopened.open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
        settle(&mut reopened, opened);
        let opened = reopened.open_document(project, asset);
        settle(&mut reopened, opened);
        assert!(reopened.select_blueprint_graph_target(graph));
        let refresh = reopened.start_blueprint_refresh().unwrap();
        settle(&mut reopened, refresh);
        assert_eq!(reopened.blueprint_snapshot().unwrap().graph, graph);
        assert!(
            reopened
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .is_some()
        );
        assert_eq!(
            read(&reopened, asset).document.bytes,
            persisted.document.bytes
        );
    }
}
