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

#[test]
fn embedded_blueprint_local_edit_preserves_ui_and_scene_host_snapshots_without_readback() {
    for (name, template, event) in [
        (
            "UiEmbeddedLocalNoReadback",
            ProjectAssetTemplate::Ui,
            "ui.mount",
        ),
        (
            "SceneEmbeddedLocalNoReadback",
            ProjectAssetTemplate::Scene,
            "scene.ready",
        ),
    ] {
        let (_temp, mut controller) = controller_fixture(name);
        let asset: AssetId = create_asset_for_test(&mut controller, None, template)
            .parse()
            .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, asset);
        settle(&mut controller, opened);
        let graph = handler(&mut controller, asset, event);
        assert!(controller.select_blueprint_graph_target(graph));
        let refresh = controller.start_blueprint_refresh().unwrap();
        settle(&mut controller, refresh);

        // 先确保宿主快照已就绪。
        if template == ProjectAssetTemplate::Ui {
            controller.set_ui_layout_projection_active(true);
            if controller.ui_refresh_needed()
                && let Some(r) = controller.start_ui_refresh()
            {
                settle(&mut controller, r);
            }
            assert!(controller.ui_snapshot().is_some());
            assert!(!controller.ui_refresh_needed());
        } else {
            if controller.scene.refresh_requested
                && let Some(r) = controller.start_scene_refresh()
            {
                settle(&mut controller, r);
            }
            assert!(controller.scene_snapshot().is_some());
            assert!(!controller.scene.refresh_requested);
        }

        let context = controller.blueprint_edit_context().unwrap();
        let initial_structure_revision = controller.blueprint_structure_revision();
        let node = controller.blueprint_snapshot().unwrap().document.nodes[0].clone();
        let target_pos = node.position + math::Vec2::new(40., 28.);

        let moved = controller.apply_blueprint_edit(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Move {
                node: node.id,
                position: target_pos,
            },
        });
        assert!(moved.error_code.is_none(), "{moved:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.background_read_in_flight()
            || controller.document_recovery.needs_poll()
            || controller.document_directory.needs_poll()
        {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                controller.blueprint_snapshot().is_some(),
                "{name}: 拖动节点结束时蓝图快照不应出现 None 空窗（会导致三视图回闪）"
            );
            assert!(
                matches!(
                    controller.blueprint_presentation_state(),
                    crate::blueprint_actions::BlueprintPresentationState::Qualified(_)
                ),
                "{name}: 拖动节点结束时蓝图表现态不应退化为 Invalid"
            );
            assert_eq!(
                controller.blueprint_structure_revision(),
                initial_structure_revision,
                "{name}: 拖动节点不应递增 structure_revision 重建 Hierarchy"
            );
            assert!(
                !controller.blueprint_refresh_needed(),
                "{name}: 拖动节点不应触发蓝图整文档异步回读"
            );
            assert!(Instant::now() < deadline, "embedded move did not settle");
            std::thread::yield_now();
        }

        let after_bp = controller.blueprint_snapshot().unwrap();
        assert_eq!(after_bp.document.node(node.id).unwrap().position, target_pos);
        assert_eq!(after_bp.document_revision, context.document_revision + 1);
        assert_eq!(
            controller.blueprint_structure_revision(),
            initial_structure_revision
        );
        assert!(!controller.blueprint_refresh_needed());

        if template == ProjectAssetTemplate::Ui {
            assert!(
                !controller.ui_refresh_needed(),
                "内嵌蓝图局部编辑不应触发 UI 宿主整文档回读"
            );
            let ui_snap = controller.ui_snapshot().expect("UI 宿主快照应继续常驻");
            assert_eq!(ui_snap.project_revision, after_bp.project_revision);
            assert_eq!(ui_snap.document_revision, after_bp.document_revision);
            assert!(ui_snap.dirty);

            // 继续验证 UI 内嵌蓝图节点标题编辑同样零回闪、零整文档回读。
            let title_context = controller.blueprint_edit_context().unwrap();
            let renamed = controller.apply_blueprint_edit(BlueprintEditAction {
                context: title_context,
                kind: BlueprintEditKind::SetProperty {
                    node: node.id,
                    name: "blueprint.title".into(),
                    value: SemanticValue::Text("OnMountRenamed".into()),
                },
            });
            assert!(renamed.error_code.is_none(), "{renamed:?}");
            let deadline = Instant::now() + Duration::from_secs(10);
            while controller.has_pending_operation()
                || controller.has_pending_publication()
                || controller.background_read_in_flight()
                || controller.document_recovery.needs_poll()
                || controller.document_directory.needs_poll()
            {
                if let Some(result) = controller.poll_async() {
                    assert!(result.error_code.is_none(), "{result:?}");
                }
                assert!(
                    controller.blueprint_snapshot().is_some(),
                    "UI 内嵌蓝图改名时蓝图快照不应出现 None 空窗"
                );
                assert!(
                    matches!(
                        controller.blueprint_presentation_state(),
                        crate::blueprint_actions::BlueprintPresentationState::Qualified(_)
                    ),
                    "UI 内嵌蓝图改名时蓝图表现态不应退化为 Invalid"
                );
                assert!(
                    !controller.blueprint_refresh_needed(),
                    "UI 内嵌蓝图改名不应触发整文档回读"
                );
                assert!(Instant::now() < deadline, "embedded rename did not settle");
                std::thread::yield_now();
            }
            assert_eq!(
                controller
                    .blueprint_snapshot()
                    .unwrap()
                    .document
                    .node(node.id)
                    .unwrap()
                    .title,
                "OnMountRenamed"
            );
            assert!(!controller.ui_refresh_needed());
        } else {
            assert!(
                !controller.scene.refresh_requested,
                "内嵌蓝图局部编辑不应触发 Scene 宿主整文档回读"
            );
            let scene_snap = controller
                .scene_snapshot()
                .expect("Scene 宿主快照应继续常驻");
            assert_eq!(scene_snap.project_revision, after_bp.project_revision);
        }
    }
}

#[test]
fn scene_host_edits_and_undo_redo_patch_snapshot_locally_without_full_readback() {
    let (_temp, mut controller) = controller_fixture("SceneHostLocalNoReadback");
    let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
        .parse()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    settle(&mut controller, opened);
    if controller.scene.refresh_requested
        && let Some(r) = controller.start_scene_refresh()
    {
        settle(&mut controller, r);
    }
    assert!(controller.scene_snapshot().is_some());
    assert!(!controller.scene.refresh_requested);

    let settle_no_scene_reload =
        |controller: &mut ProjectController, initial: ProjectControllerOutcome| {
            assert!(initial.error_code.is_none(), "{initial:?}");
            let deadline = Instant::now() + Duration::from_secs(10);
            while controller.has_pending_operation()
                || controller.has_pending_publication()
                || controller.background_read_in_flight()
                || controller.document_recovery.needs_poll()
                || controller.document_directory.needs_poll()
            {
                if let Some(result) = controller.poll_async() {
                    assert!(result.error_code.is_none(), "{result:?}");
                }
                assert!(Instant::now() < deadline, "scene edit did not settle");
                std::thread::yield_now();
            }
            assert!(
                !controller.scene.refresh_requested,
                "常规 Scene 编辑/Undo/Redo 应原地更新快照，不应触发整文档回读"
            );
        };

    // 1. 创建实体
    let before_count = controller.scene_snapshot().unwrap().scene.entities.len();
    let created = controller.scene_create_entity();
    settle_no_scene_reload(&mut controller, created);
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities.len(),
        before_count + 1
    );
    let entity_id = controller
        .scene_selection()
        .primary()
        .expect("新建实体应被自动选中并原地出现在快照中");

    // 2. 重命名实体
    let renamed = controller.scene_rename_entity(entity_id, "CubeRenamed");
    settle_no_scene_reload(&mut controller, renamed);
    assert_eq!(
        controller.scene_snapshot().unwrap().scene.entities[&entity_id].name,
        "CubeRenamed"
    );

    // 3. 修改 Transform
    let moved_transform = cell_3d::document::SceneTransform {
        translation: [3.5, 1.25, -2.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.0, 1.0],
    };
    let transformed = controller.scene_set_transform(moved_transform);
    settle_no_scene_reload(&mut controller, transformed);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity_id)
            .unwrap()
            .translation,
        [3.5, 1.25, -2.0]
    );

    // 4. Undo 变换
    let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle_no_scene_reload(&mut controller, undo);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity_id)
            .unwrap()
            .translation,
        [0.0, 0.0, 0.0]
    );

    // 5. Redo 变换
    let redo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle_no_scene_reload(&mut controller, redo);
    assert_eq!(
        controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity_id)
            .unwrap()
            .translation,
        [3.5, 1.25, -2.0]
    );

    // 6. 删除实体
    let deleted = controller.scene_delete_entity();
    settle_no_scene_reload(&mut controller, deleted);
    assert!(
        !controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .contains_key(&entity_id)
    );
}
