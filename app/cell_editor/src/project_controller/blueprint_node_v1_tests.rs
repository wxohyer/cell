//! 独立普通项目验收：只走默认 Provider、正式作品命令及全新 Session。
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use blueprint_editor::NodeTemplate;
use math::Vec2;
use std::time::Instant;

fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = controller.poll_async() {
            let retrying_cursor_read = matches!(
                outcome.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                ))
            ) && !outcome.discard_submitted_edit
                && outcome
                    .status
                    .starts_with("project session edit cursor failed")
                && controller.has_pending_author_operation();
            assert!(
                outcome.error_code.is_none() || retrying_cursor_read,
                "{outcome:?}"
            );
        }
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && (controller.active_document().is_none() || controller.blueprint_snapshot().is_some())
        {
            return;
        }
        assert!(Instant::now() < deadline, "node v1 settle timed out");
        std::thread::yield_now();
    }
}

fn fixture() -> (tempfile::TempDir, ProjectController, AssetId) {
    let temporary = tempfile::Builder::new()
        .prefix("reference-node-v1-")
        .tempdir()
        .unwrap();
    let mut controller = ProjectController::new();
    controller.set_product_user_state_provider_for_test(temporary.path().join("user-state"));
    let initial = controller.create_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut controller, initial);
    assert!(
        temporary
            .path()
            .join("Node.cell")
            .join(cell_project::publication::PROJECT_HEAD_PATH)
            .exists(),
        "fixture must use reference publication"
    );
    let initial = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, initial);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .unwrap()
        .0;
    let initial = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller, initial);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .is_some()
    );
    (temporary, controller, asset)
}

fn edit(controller: &mut ProjectController, kind: BlueprintEditKind) {
    let context = controller.blueprint_edit_context().unwrap();
    let initial = controller.apply_blueprint_edit(BlueprintEditAction { context, kind });
    settle(controller, initial);
}

#[test]
fn reference_node_v1_create_move_delete_history_save_cold_reopen() {
    let (temporary, mut controller, asset) = fixture();
    let project = controller.current_project_id().unwrap();
    let baseline = controller.blueprint_snapshot().unwrap().clone();
    edit(
        &mut controller,
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::new(20., 30.),
        },
    );
    let created = controller.blueprint_snapshot().unwrap().clone();
    let node = created
        .document
        .nodes
        .iter()
        .find(|node| baseline.document.node(node.id).is_none())
        .unwrap()
        .clone();
    assert!(node.pin_id(0).is_some());
    assert_eq!(
        created.edit_cursor.unwrap().seq,
        baseline.edit_cursor.unwrap().seq + 1
    );
    edit(
        &mut controller,
        BlueprintEditKind::Move {
            node: node.id,
            position: Vec2::new(125., 240.),
        },
    );
    let moved = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node.id)
        .unwrap()
        .clone();
    assert_eq!(moved.position, Vec2::new(125., 240.));
    assert_eq!(moved.pin_id(0), node.pin_id(0));
    edit(&mut controller, BlueprintEditKind::Delete { node: node.id });
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .is_none()
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .position,
        moved.position
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .pin_id(0),
        moved.pin_id(0)
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
    settle(&mut controller, initial);
    assert!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .is_none()
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    // 撤销删除后，继续撤销移动和创建，证明全局历史没有隐藏第二个作者栈。
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .position,
        node.position
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    assert_eq!(
        serde_json::to_value(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(baseline.document.to_graph_data().unwrap()).unwrap()
    );
    for _ in 0..2 {
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        settle(&mut controller, initial);
    }
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .pin_id(0),
        node.pin_id(0)
    );
    let expected = serde_json::to_value(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
    )
    .unwrap();
    let initial = controller.save_project();
    settle(&mut controller, initial);
    assert!(!controller.blueprint_snapshot().unwrap().dirty);
    let initial = controller.close_project();
    settle(&mut controller, initial);
    drop(controller);
    let mut cold = ProjectController::new();
    cold.set_product_user_state_provider_for_test(temporary.path().join("cold-user-state"));
    let initial = cold.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut cold, initial);
    let initial = cold.open_document(project, asset);
    settle(&mut cold, initial);
    assert_eq!(
        serde_json::to_value(
            cold.blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap()
        )
        .unwrap(),
        expected
    );
    assert!(!cold.blueprint_snapshot().unwrap().dirty);
    // SavedSelection、原创建和移动的历史必须能在新Session撤销／重做，且重用原节点和Pin。
    for step in 0..3 {
        let initial = cold.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        settle(&mut cold, initial);
        let current = cold.blueprint_snapshot().unwrap();
        match step {
            0 => assert_eq!(
                current.document.node(node.id).unwrap().position,
                moved.position
            ),
            1 => assert_eq!(
                current.document.node(node.id).unwrap().position,
                node.position
            ),
            2 => assert!(current.document.node(node.id).is_none()),
            _ => unreachable!(),
        }
    }
    assert!(
        cold.blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .is_none()
    );
    for step in 0..3 {
        let initial = cold.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        settle(&mut cold, initial);
        let current = cold.blueprint_snapshot().unwrap();
        assert_eq!(
            current.document.node(node.id).unwrap().position,
            if step == 0 {
                node.position
            } else {
                moved.position
            }
        );
        assert_eq!(
            current.document.node(node.id).unwrap().pin_id(0),
            node.pin_id(0)
        );
        if step == 2 {
            assert!(!current.dirty);
        }
    }
    assert_eq!(
        serde_json::to_value(
            cold.blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap()
        )
        .unwrap(),
        expected
    );
    assert_eq!(
        cold.blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .pin_id(0),
        node.pin_id(0)
    );
    // 保存基线之后继续作者编辑，防止拓扑索引仅在首次新建期间可写。
    edit(
        &mut cold,
        BlueprintEditKind::Create {
            template: NodeTemplate::Text,
            position: Vec2::new(33., 44.),
        },
    );
    edit(
        &mut cold,
        BlueprintEditKind::Move {
            node: node.id,
            position: Vec2::new(500., 600.),
        },
    );
    let added = cold
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|candidate| candidate.id != node.id && baseline.document.node(candidate.id).is_none())
        .unwrap()
        .id;
    edit(&mut cold, BlueprintEditKind::Delete { node: added });
    let expected_second = serde_json::to_value(
        cold.blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
    )
    .unwrap();
    let initial = cold.save_project();
    settle(&mut cold, initial);
    let initial = cold.close_project();
    settle(&mut cold, initial);
    drop(cold);
    let mut second = ProjectController::new();
    second
        .set_product_user_state_provider_for_test(temporary.path().join("second-cold-user-state"));
    let initial = second.open_project(ProjectSelection::NativePath(
        temporary
            .path()
            .join("Node.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    settle(&mut second, initial);
    let initial = second.open_document(project, asset);
    settle(&mut second, initial);
    assert_eq!(
        serde_json::to_value(
            second
                .blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap()
        )
        .unwrap(),
        expected_second
    );
    assert_eq!(
        second
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node.id)
            .unwrap()
            .pin_id(0),
        node.pin_id(0)
    );
    assert!(!second.blueprint_snapshot().unwrap().dirty);
}

#[test]
fn reference_node_v1_stale_context_rejected_without_losing_confirmed_node() {
    let (_temporary, mut controller, _) = fixture();
    let stale = controller.blueprint_edit_context().unwrap();
    edit(
        &mut controller,
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::ZERO,
        },
    );
    let before = controller.blueprint_snapshot().unwrap().clone();
    let rejected = controller.apply_blueprint_edit(BlueprintEditAction {
        context: stale,
        kind: BlueprintEditKind::Create {
            template: NodeTemplate::Text,
            position: Vec2::new(99., 99.),
        },
    });
    assert!(
        rejected.error_code.is_some(),
        "stale baseline accepted: {rejected:?}"
    );
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.edit_cursor, before.edit_cursor);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(
        serde_json::to_value(after.document.to_graph_data().unwrap()).unwrap(),
        serde_json::to_value(before.document.to_graph_data().unwrap()).unwrap()
    );
}

#[test]
fn reference_node_v1_read_only_rejects_create_move_delete_without_history() {
    let (temporary, mut writer, asset) = fixture();
    let project = writer.current_project_id().unwrap();
    let initial = writer.save_project();
    settle(&mut writer, initial);
    let initial = writer.close_project();
    settle(&mut writer, initial);
    drop(writer);
    let mut reader = ProjectController::new();
    reader.set_product_user_state_provider_for_test(temporary.path().join("read-only-user-state"));
    let initial = reader.open_project_path_with_access(
        &temporary.path().join("Node.cell"),
        "只读打开",
        ProjectAccessMode::ReadOnly,
    );
    settle(&mut reader, initial);
    let initial = reader.open_document(project, asset);
    settle(&mut reader, initial);
    let before = reader.blueprint_snapshot().unwrap().clone();
    let ready = before.document.nodes[0].id;
    let history = reader.session.as_ref().unwrap().history_state().unwrap();
    for kind in [
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::ZERO,
        },
        BlueprintEditKind::Move {
            node: ready,
            position: Vec2::new(5., 7.),
        },
        BlueprintEditKind::Delete { node: ready },
    ] {
        // 只读视图可以没有可写上下文；无论哪种投影，正式入口都不能写作者状态。
        if let Some(context) = reader.blueprint_edit_context() {
            let result = reader.apply_blueprint_edit(BlueprintEditAction {
                context,
                kind: kind.clone(),
            });
            assert!(
                result.error_code.is_some(),
                "read-only action accepted: {result:?}"
            );
        } else {
            assert!(!reader.can_modify_project());
        }
        // 无窗口入口也必须拒绝，不能仅依赖前端禁用或缺少编辑上下文。
        let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            before.graph,
            &before.document,
            kind,
        )
        .unwrap()
        .unwrap();
        let command = ProjectCommand::ApplySemanticAction {
            asset,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: plan.target,
                operation: cell_semantics::SemanticName::new(plan.operation).unwrap(),
                arguments: plan.arguments,
                expected_revision: Some(before.document_revision),
                dry_run: false,
            },
        };
        let result = pollster::block_on(
            reader
                .session
                .as_ref()
                .unwrap()
                .execute_command(command, "只读拒绝验收".into()),
        );
        match result {
            Err(_) => {}
            Ok(result) => assert_ne!(
                result.status,
                ProjectCommandStatus::Applied,
                "read-only headless write applied"
            ),
        }
    }
    assert_eq!(
        reader.session.as_ref().unwrap().history_state().unwrap(),
        history
    );
    assert_eq!(
        reader.blueprint_snapshot().unwrap().document_revision,
        before.document_revision
    );
    assert_eq!(
        serde_json::to_value(
            reader
                .blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(before.document.to_graph_data().unwrap()).unwrap()
    );
}

#[test]
fn reference_node_v1_headless_move_matches_host_and_returns_authority_change() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_semantics::{SemanticActionRequest, SemanticName};
    let (_temporary, mut controller, asset) = fixture();
    edit(
        &mut controller,
        BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::ZERO,
        },
    );
    let baseline = controller.blueprint_snapshot().unwrap().clone();
    let node = baseline.document.nodes.last().unwrap().id;
    let kind = BlueprintEditKind::Move {
        node,
        position: Vec2::new(410., 230.),
    };
    edit(&mut controller, kind.clone());
    let expected = serde_json::to_value(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
    )
    .unwrap();
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    let snapshot = controller.blueprint_snapshot().unwrap().clone();
    let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        snapshot.graph,
        &snapshot.document,
        kind,
    )
    .unwrap()
    .unwrap();
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: plan.target,
            operation: SemanticName::new(plan.operation).unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(snapshot.document_revision),
            dry_run: false,
        },
    };
    let session = controller.session.as_ref().unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        SystemIdGenerator.generate(),
        command,
        "无窗口移动".into(),
        snapshot.project_revision,
        session.edit_cursor().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(accepted.to.seq, accepted.from.seq + 1);
    assert!(
        !accepted.changes.is_empty(),
        "accepted write must deliver its authority changes"
    );
    let document = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: snapshot.project,
            asset,
            expected_project_revision: snapshot.project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let program = blueprint_editor::decode_program(&document.document.bytes).unwrap();
    let graph = program
        .attachment
        .inline_definition()
        .unwrap()
        .graphs
        .iter()
        .find(|graph| graph.id == program.main_graph)
        .unwrap();
    assert_eq!(serde_json::to_value(&graph.data).unwrap(), expected);
}

fn read_program(
    controller: &ProjectController,
    asset: AssetId,
) -> blueprint_editor::BlueprintProgramDocument {
    let snapshot = controller.blueprint_snapshot().unwrap();
    let author = pollster::block_on(controller.session.as_ref().unwrap().read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: snapshot.project,
            asset,
            expected_project_revision: snapshot.project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    blueprint_editor::decode_program(&author.document.bytes).unwrap()
}

#[test]
fn reference_node_v1_delete_ready_removes_handler_and_undo_restores_exact_program() {
    let (_temporary, mut controller, asset) = fixture();
    let before = read_program(&controller, asset);
    let definition = before.attachment.inline_definition().unwrap();
    let ready = definition
        .events
        .iter()
        .find(|event| event.host_event.as_deref() == Some("blueprint.ready"))
        .unwrap()
        .entry
        .unwrap();
    let event = definition
        .events
        .iter()
        .find(|event| event.entry == Some(ready))
        .unwrap()
        .id;
    assert!(
        definition
            .handlers
            .iter()
            .any(|handler| handler.entry == ready)
    );
    edit(&mut controller, BlueprintEditKind::Delete { node: ready });
    let deleted = read_program(&controller, asset);
    let definition = deleted.attachment.inline_definition().unwrap();
    assert_eq!(
        definition
            .events
            .iter()
            .find(|candidate| candidate.id == event)
            .unwrap()
            .entry,
        None
    );
    assert!(
        !definition
            .handlers
            .iter()
            .any(|handler| handler.entry == ready)
    );
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
    settle(&mut controller, initial);
    assert_eq!(
        serde_json::to_value(read_program(&controller, asset)).unwrap(),
        serde_json::to_value(before).unwrap()
    );
}
