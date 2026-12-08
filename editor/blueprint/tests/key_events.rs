#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{author_commands::BlueprintAuthorPlan, *};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectCreateRequest, ProjectDocumentBaseline, ProjectDocumentInitialState,
    ProjectDocumentProjectHandle, ProjectLifecycleCommands, ProjectLocator, ProjectStoreProvider,
};
use cell_semantics::SemanticActionRequest;
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use math::Vec2;
use std::{path::PathBuf, sync::Arc};

fn command(
    snapshot: &cell_project::ProjectDocumentSnapshot,
    asset: AssetId,
    graph: GraphTarget,
    kind: BlueprintEditKind,
) -> ProjectCommand {
    let definition = working_definition_from_state(snapshot.working.as_ref())
        .unwrap()
        .materialize();
    let GraphTarget::Definition {
        graph: graph_id, ..
    } = graph;
    let editor = BlueprintEditor::from_graph_data(definition.graph(graph_id).unwrap()).unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(asset, graph, &editor, kind)
        .unwrap()
        .unwrap();
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            operation: plan.operation.parse().unwrap(),
            target: plan.target,
            arguments: plan.arguments,
            expected_revision: Some(snapshot.baseline.document_revision()),
            dry_run: false,
        },
    }
}

async fn run_command(
    session: &ProjectDocumentProjectHandle,
    baseline: ProjectDocumentBaseline,
    command: ProjectCommand,
) -> cell_project::ProjectDocumentCommandReceipt {
    let receipt = session
        .execute_document_command(baseline, command)
        .await
        .unwrap();
    assert_eq!(
        receipt.result.status,
        ProjectCommandStatus::AcceptedInSession
    );
    session.flush_document_recovery().await.unwrap();
    receipt
}

#[test]
fn key_event_rebind_preserves_identity_pins_and_wires_through_history_and_save() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let local_artifacts = PathBuf::from("/Volumes/App/codex");
        let root = if local_artifacts.is_dir() {
            local_artifacts.join("key-bp")
        } else {
            std::env::temp_dir()
        };
        let location = root.join(format!("blueprint-key-events-{asset}"));
        std::fs::create_dir_all(&location).unwrap();
        let locator = ProjectLocator::DesktopPath(location.join("Key Events.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(location.join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();

        let mut initial = behavior::deterministic_initial_behavior(asset.into_raw());
        let definition = initial.definition.id;
        let graph_id = initial.definition.graphs[0].id;
        let graph = GraphTarget::Definition {
            definition,
            graph: graph_id,
        };
        let print = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::PrintString);
        let print_id = print.id;
        let print_in = print
            .pins
            .iter()
            .copied()
            .enumerate()
            .find(|(index, _)| {
                print.pin(*index).is_some_and(|pin| {
                    pin.direction == PinDirection::Input && pin.data_type == PinType::Flow
                })
            })
            .unwrap()
            .1;
        initial.definition.graphs[0]
            .data
            .push_node(print, [320., 100.]);
        let document = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), initial),
            graph_id,
        );
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Key Events".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Input.bp").unwrap(),
                        display_name: "Input".into(),
                        tags: Default::default(),
                        message: "keyboard and mouse event fixture".into(),
                        bytes: encode_program(&document).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let initial_binding = BlueprintInputEvent {
            input: BlueprintInput::Keyboard(BlueprintKey::A),
            phase: BlueprintInputPhase::Released,
        };
        let added = run_command(
            &session,
            initial.baseline,
            command(
                &initial,
                asset,
                graph,
                BlueprintEditKind::CreateKeyEvent {
                    binding: initial_binding,
                    position: Vec2::new(32., 64.),
                },
            ),
        )
        .await;
        let read = |snapshot: &cell_project::ProjectDocumentSnapshot| {
            decode_program(&snapshot.working.encode())
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap()
                .clone()
        };
        let created = session.current_open_document(asset).unwrap();
        let initial_state = read(&created);
        let original_handler = initial_state
            .handlers
            .iter()
            .find(|handler| handler.host_event == initial_binding.host_event())
            .unwrap()
            .clone();
        let original_node = initial_state
            .graph(graph_id)
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.id == original_handler.entry)
            .unwrap()
            .clone();
        assert_eq!(original_node.title, "A Released");
        assert_eq!(
            (added.result.history.undo_len, added.result.history.redo_len),
            (1, 0)
        );

        run_command(
            &session,
            created.baseline,
            command(
                &created,
                asset,
                graph,
                BlueprintEditKind::Connect {
                    from_node: original_node.id,
                    from_pin: original_node.pins[0],
                    to_node: print_id,
                    to_pin: print_in,
                },
            ),
        )
        .await;
        let wired = session.current_open_document(asset).unwrap();
        let desired = BlueprintInput::Mouse(BlueprintMouseButton::Middle);
        let rebind = |snapshot: &cell_project::ProjectDocumentSnapshot| {
            command(
                snapshot,
                asset,
                graph,
                BlueprintEditKind::SetKeyEventInput {
                    node: original_node.id,
                    input: desired,
                },
            )
        };
        let confirmed = run_command(&session, wired.baseline, rebind(&wired)).await;
        let rebound = session.current_open_document(asset).unwrap();
        let rebound_state = read(&rebound);
        let rebound_handler = rebound_state
            .handlers
            .iter()
            .find(|handler| handler.id == original_handler.id)
            .unwrap();
        assert_eq!(rebound_handler.entry, original_handler.entry);
        assert_eq!(rebound_handler.event, original_handler.event);
        assert_eq!(
            BlueprintInputEvent::from_host_event(&rebound_handler.host_event),
            Some(BlueprintInputEvent {
                input: desired,
                ..initial_binding
            })
        );
        let rebound_graph = rebound_state.graph(graph_id).unwrap();
        let rebound_node = rebound_graph
            .nodes
            .iter()
            .find(|node| node.id == original_node.id)
            .unwrap();
        assert_eq!(rebound_node.title, "MMB Released");
        assert_eq!(rebound_node.pins, original_node.pins);
        assert_eq!(
            rebound_graph.connections,
            read(&wired).graph(graph_id).unwrap().connections
        );
        assert_eq!(rebound_graph.connections.len(), 1);

        let unchanged = session
            .execute_document_command(rebound.baseline, rebind(&rebound))
            .await
            .unwrap();
        assert_eq!(unchanged.baseline, rebound.baseline);
        assert_eq!(
            unchanged.result.history.undo_len,
            confirmed.result.history.undo_len
        );
        assert!(unchanged.result.diff.changes.is_empty());
        assert!(
            session
                .execute_document_command(wired.baseline, rebind(&wired))
                .await
                .is_err()
        );

        let undone = run_command(&session, rebound.baseline, ProjectCommand::Undo).await;
        assert_eq!(
            read(&session.current_open_document(asset).unwrap()),
            read(&wired)
        );
        let redone = run_command(&session, undone.baseline, ProjectCommand::Redo).await;
        assert_eq!(
            read(&session.current_open_document(asset).unwrap()),
            rebound_state
        );
        session
            .save_document_project(redone.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            read(&reopened.open_document(asset).await.unwrap()),
            rebound_state
        );
        drop(reopened);
        std::fs::remove_dir_all(location).unwrap();
    });
}
