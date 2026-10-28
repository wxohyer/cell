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
        assert!(Instant::now() < deadline, "wire v2 settle timed out");
        std::thread::yield_now();
    }
}

fn fixture() -> (tempfile::TempDir, ProjectController, AssetId) {
    let temporary = tempfile::Builder::new()
        .prefix("reference-wire-v2-")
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

fn graph(controller: &ProjectController) -> serde_json::Value {
    serde_json::to_value(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
    )
    .unwrap()
}
fn create(
    controller: &mut ProjectController,
    template: NodeTemplate,
) -> blueprint_editor::BlueprintNode {
    edit(
        controller,
        BlueprintEditKind::Create {
            template,
            position: Vec2::ZERO,
        },
    );
    controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .last()
        .unwrap()
        .clone()
}
fn connect(
    from: &blueprint_editor::BlueprintNode,
    a: usize,
    to: &blueprint_editor::BlueprintNode,
    b: usize,
) -> BlueprintEditKind {
    BlueprintEditKind::Connect {
        from_node: from.id,
        from_pin: from.pin_id(a).unwrap(),
        to_node: to.id,
        to_pin: to.pin_id(b).unwrap(),
    }
}
fn history(controller: &mut ProjectController, action: ProjectExplorerAction) {
    let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, action);
    settle(controller, initial);
}
fn reopen(
    temporary: &tempfile::TempDir,
    mut controller: ProjectController,
    asset: AssetId,
    state: &str,
) -> ProjectController {
    let project = controller.current_project_id().unwrap();
    let initial = controller.save_project();
    settle(&mut controller, initial);
    let initial = controller.close_project();
    settle(&mut controller, initial);
    drop(controller);
    let mut cold = ProjectController::new();
    cold.set_product_user_state_provider_for_test(temporary.path().join(state));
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
    cold
}

#[test]
fn reference_wire_v2_flow_data_replace_disconnect_history_two_cold_opens() {
    let (temporary, mut controller, asset) = fixture();
    let a = create(&mut controller, NodeTemplate::Float);
    let b = create(&mut controller, NodeTemplate::Float);
    let sum = create(&mut controller, NodeTemplate::Add);
    let print = create(&mut controller, NodeTemplate::PrintString);
    let other = create(&mut controller, NodeTemplate::PrintString);
    let ready = controller.blueprint_snapshot().unwrap().document.nodes[0].clone();
    edit(&mut controller, connect(&a, 0, &sum, 0));
    let first = graph(&controller);
    let cursor = controller
        .blueprint_snapshot()
        .unwrap()
        .edit_cursor
        .unwrap();
    edit(&mut controller, connect(&b, 0, &sum, 0));
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .edit_cursor
            .unwrap()
            .seq,
        cursor.seq + 1
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        1
    );
    let replacement = graph(&controller);
    history(&mut controller, ProjectExplorerAction::Undo);
    assert_eq!(graph(&controller), first);
    history(&mut controller, ProjectExplorerAction::Redo);
    assert_eq!(graph(&controller), replacement);
    edit(&mut controller, connect(&ready, 0, &print, 0));
    let flow_first = graph(&controller);
    edit(&mut controller, connect(&ready, 0, &other, 0));
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        2
    );
    let flow_replaced = graph(&controller);
    history(&mut controller, ProjectExplorerAction::Undo);
    assert_eq!(graph(&controller), flow_first);
    history(&mut controller, ProjectExplorerAction::Redo);
    assert_eq!(graph(&controller), flow_replaced);
    edit(
        &mut controller,
        BlueprintEditKind::Disconnect {
            node: sum.id,
            pin: sum.pin_id(0).unwrap(),
        },
    );
    assert_eq!(
        controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        1
    );
    history(&mut controller, ProjectExplorerAction::Undo);
    assert_eq!(graph(&controller), flow_replaced);
    history(&mut controller, ProjectExplorerAction::Redo);
    let saved = graph(&controller);
    let mut cold = reopen(&temporary, controller, asset, "cold-state");
    assert_eq!(graph(&cold), saved);
    assert!(!cold.blueprint_snapshot().unwrap().dirty);
    history(&mut cold, ProjectExplorerAction::Undo);
    assert_eq!(graph(&cold), saved); // Save is one history item.
    history(&mut cold, ProjectExplorerAction::Undo);
    assert_eq!(graph(&cold), flow_replaced);
    history(&mut cold, ProjectExplorerAction::Redo);
    assert_eq!(graph(&cold), saved);
    history(&mut cold, ProjectExplorerAction::Redo);
    assert!(!cold.blueprint_snapshot().unwrap().dirty);
    for node in [&a, &b, &sum, &ready] {
        assert_eq!(
            cold.blueprint_snapshot()
                .unwrap()
                .document
                .node(node.id)
                .unwrap()
                .pin_id(0),
            node.pin_id(0)
        );
    }
    edit(&mut cold, connect(&a, 0, &sum, 1));
    edit(
        &mut cold,
        BlueprintEditKind::Disconnect {
            node: ready.id,
            pin: ready.pin_id(0).unwrap(),
        },
    );
    let second = graph(&cold);
    let reopened = reopen(&temporary, cold, asset, "second-cold-state");
    assert_eq!(graph(&reopened), second);
    assert!(!reopened.blueprint_snapshot().unwrap().dirty);
}

#[test]
fn reference_wire_v2_invalid_direction_type_identity_same_node_and_stale_reject() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let (_temporary, mut controller, _) = fixture();
    let a = create(&mut controller, NodeTemplate::Float);
    let sum = create(&mut controller, NodeTemplate::Add);
    let text = create(&mut controller, NodeTemplate::String);
    let stale = controller.blueprint_edit_context().unwrap();
    edit(&mut controller, connect(&a, 0, &sum, 0));
    let before = graph(&controller);
    let cursor = controller.blueprint_snapshot().unwrap().edit_cursor;
    let state = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    for kind in [
        connect(&sum, 0, &a, 0),
        connect(&text, 0, &sum, 1),
        connect(&sum, 2, &sum, 1),
        BlueprintEditKind::Connect {
            from_node: a.id,
            from_pin: SystemIdGenerator.generate(),
            to_node: sum.id,
            to_pin: sum.pin_id(1).unwrap(),
        },
        BlueprintEditKind::Disconnect {
            node: SystemIdGenerator.generate(),
            pin: a.pin_id(0).unwrap(),
        },
    ] {
        let context = controller.blueprint_edit_context().unwrap();
        let result = controller.apply_blueprint_edit(BlueprintEditAction { context, kind });
        let mut rejected = result.error_code.is_some();
        let deadline = Instant::now() + Duration::from_secs(30);
        while controller.has_pending_operation() {
            if let Some(outcome) = controller.poll_async() {
                rejected |= outcome.error_code.is_some();
            }
            assert!(
                Instant::now() < deadline,
                "invalid wire rejection timed out"
            );
            std::thread::yield_now();
        }
        assert!(rejected, "invalid wire was not rejected");
        assert_eq!(graph(&controller), before);
        assert_eq!(controller.blueprint_snapshot().unwrap().edit_cursor, cursor);
    }
    let result = controller.apply_blueprint_edit(BlueprintEditAction {
        context: stale,
        kind: connect(&a, 0, &sum, 1),
    });
    assert!(result.error_code.is_some());
    assert_eq!(graph(&controller), before);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        state
    );
}

#[test]
fn reference_wire_v2_headless_connect_matches_host_and_returns_authority_change() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_semantics::{SemanticActionRequest, SemanticName};
    let (_temporary, mut controller, asset) = fixture();
    let source = create(&mut controller, NodeTemplate::Float);
    let target = create(&mut controller, NodeTemplate::Add);
    let original = create(&mut controller, NodeTemplate::Float);
    edit(&mut controller, connect(&original, 0, &target, 0));
    let kind = connect(&source, 0, &target, 0);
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
    let before_document = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: snapshot.project,
            asset,
            expected_project_revision: snapshot.project_revision,
            max_bytes: 8 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let expected_diff = match &command {
        ProjectCommand::ApplySemanticAction { request, .. } => {
            cell_project::ProjectDomainAdapter::apply_action_with_sources(
                &blueprint_editor::BlueprintProjectAdapter::new(),
                asset,
                &before_document.document.bytes,
                snapshot.document_revision,
                request,
                &cell_project::ProjectDomainDescriptors::default(),
            )
            .unwrap()
            .diff
        }
        _ => unreachable!(),
    };
    let accepted = pollster::block_on(session.accept_session_edit(
        SystemIdGenerator.generate(),
        command,
        "无窗口替换连线".into(),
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
    let expected_relation =
        |node: &blueprint_editor::BlueprintNode| cell_semantics::SemanticRelation {
            kind: SemanticName::new("blueprint.connected_to").unwrap(),
            source: blueprint_editor::pin_semantic_ref(
                asset.into_raw(),
                snapshot.graph,
                node.id,
                node.pin_id(0).unwrap(),
            ),
            target: blueprint_editor::pin_semantic_ref(
                asset.into_raw(),
                snapshot.graph,
                target.id,
                target.pin_id(0).unwrap(),
            ),
            label: None,
        };
    let diffs = accepted
        .changes
        .iter()
        .filter_map(|change| match change {
            cell_project::ProjectChange::Semantic {
                asset: changed,
                diff,
                ..
            } if *changed == asset => Some(diff),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(diffs.len(), 1);
    assert_eq!(
        *diffs[0], expected_diff,
        "receipt must include the complete canonical semantic diff"
    );
    assert!(
        diffs[0]
            .changes
            .contains(&cell_semantics::SemanticChange::RelationRemoved {
                relation: expected_relation(&original)
            })
    );
    assert!(
        diffs[0]
            .changes
            .contains(&cell_semantics::SemanticChange::RelationAdded {
                relation: expected_relation(&source)
            })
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

#[test]
fn reference_wire_v2_read_only_rejects_connect_disconnect_without_history() {
    let (temporary, mut writer, asset) = fixture();
    let source = create(&mut writer, NodeTemplate::Float);
    let target = create(&mut writer, NodeTemplate::Add);
    edit(&mut writer, connect(&source, 0, &target, 0));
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
    let history = reader.session.as_ref().unwrap().history_state().unwrap();
    for kind in [
        connect(&source, 0, &target, 1),
        BlueprintEditKind::Disconnect {
            node: target.id,
            pin: target.pin_id(0).unwrap(),
        },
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
fn reference_wire_v2_identical_connect_and_empty_disconnect_are_validated_noops() {
    let (_temporary, mut controller, _) = fixture();
    let source = create(&mut controller, NodeTemplate::Float);
    let target = create(&mut controller, NodeTemplate::Add);
    let edge = connect(&source, 0, &target, 0);
    edit(&mut controller, edge.clone());
    let before = controller.blueprint_snapshot().unwrap().clone();
    let author = graph(&controller);
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    for kind in [
        edge,
        BlueprintEditKind::Disconnect {
            node: target.id,
            pin: target.pin_id(1).unwrap(),
        },
    ] {
        edit(&mut controller, kind);
        let after = controller.blueprint_snapshot().unwrap();
        assert_eq!(graph(&controller), author);
        assert_eq!(after.edit_cursor, before.edit_cursor);
        assert_eq!(after.document_revision, before.document_revision);
        assert_eq!(after.dirty, before.dirty);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap(),
            history
        );
        assert!(!controller.has_pending_operation());
    }
}

#[test]
fn reference_wire_v2_headless_noop_with_stale_document_revision_is_rejected() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let (_temporary, mut controller, asset) = fixture();
    let source = create(&mut controller, NodeTemplate::Float);
    let target = create(&mut controller, NodeTemplate::Add);
    let stale = controller.blueprint_snapshot().unwrap().document_revision;
    edit(&mut controller, connect(&source, 0, &target, 0));
    let before = controller.blueprint_snapshot().unwrap().clone();
    let author = graph(&controller);
    let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        before.graph,
        &before.document,
        connect(&source, 0, &target, 0),
    )
    .unwrap()
    .unwrap();
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: cell_semantics::SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: plan.target,
            operation: cell_semantics::SemanticName::new(plan.operation).unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(stale),
            dry_run: false,
        },
    };
    let session = controller.session.as_ref().unwrap();
    let history = session.history_state().unwrap();
    let accepted = pollster::block_on(session.accept_session_edit(
        SystemIdGenerator.generate(),
        command,
        "旧版本无窗口拒绝".into(),
        before.project_revision,
        session.edit_cursor().unwrap(),
    ));
    match accepted {
        Err(_) => {}
        Ok(receipt) => assert!(
            matches!(
                receipt.status,
                cell_project::ProjectSessionEditStatus::Rejected
                    | cell_project::ProjectSessionEditStatus::Conflict
            ),
            "stale no-op must reject: {receipt:?}"
        ),
    }
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(graph(&controller), author);
}
