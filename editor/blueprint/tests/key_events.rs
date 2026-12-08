#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{author_commands::BlueprintAuthorPlan, *};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
    ProjectCreateRequest, ProjectDocumentBaseline, ProjectDocumentInitialState,
    ProjectDocumentProjectHandle, ProjectLifecycleCommands, ProjectLocator, ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use math::Vec2;
use std::{path::PathBuf, sync::Arc};

const COLD_ROOT: &str = "CELL_BLUEPRINT_MODIFIER_COLD_ROOT";
const COLD_ASSET: &str = "CELL_BLUEPRINT_MODIFIER_COLD_ASSET";

fn provider(location: &std::path::Path) -> DesktopProjectStoreProvider {
    let provider = DesktopProjectStoreProvider::with_user_state_root(location.join("state"));
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
}

fn read(snapshot: &cell_project::ProjectDocumentSnapshot) -> BlueprintDefinition {
    decode_program(&snapshot.working.encode())
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone()
}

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
fn key_event_modifiers_and_rebind_preserve_identity_wiring_history_and_save() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let local_artifacts = PathBuf::from("/Volumes/App/codex");
        let root = if local_artifacts.is_dir() {
            local_artifacts.join("keyevent-modifiers")
        } else {
            std::env::temp_dir()
        };
        let location = root.join(format!("blueprint-key-events-{asset}"));
        std::fs::create_dir_all(&location).unwrap();
        let locator = ProjectLocator::DesktopPath(location.join("Key Events.cell"));
        let provider = provider(&location);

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
        let existing_entry = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::BeginPlay);
        let existing_entry_id = existing_entry.id;
        let initial_graph = &mut initial.definition.graphs[0].data;
        initial_graph.push_node(existing_entry, [32., 240.]);
        initial_graph
            .presentation
            .nodes
            .get_mut(&existing_entry_id)
            .unwrap()
            .size = [210., 68.];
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
            modifiers: BlueprintInputModifiers::default(),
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
            initial_state.graph(graph_id).unwrap().presentation.nodes[&original_node.id],
            NodePresentation {
                position: [32., 64.],
                size: [200., 80.]
            }
        );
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
        let modifiers = BlueprintInputModifiers {
            command: true,
            shift: true,
            ..BlueprintInputModifiers::default()
        };
        let set_modifiers = |snapshot: &cell_project::ProjectDocumentSnapshot, modifiers| {
            command(
                snapshot,
                asset,
                graph,
                BlueprintEditKind::SetKeyEventModifiers {
                    node: original_node.id,
                    modifiers,
                },
            )
        };
        let mut invalid = set_modifiers(&wired, modifiers);
        if let ProjectCommand::ApplySemanticAction { request, .. } = &mut invalid {
            request.arguments.remove("blueprint.input_shift");
        }
        assert!(
            session
                .execute_document_command(wired.baseline, invalid)
                .await
                .is_err()
        );
        let modified =
            run_command(&session, wired.baseline, set_modifiers(&wired, modifiers)).await;
        let keyboard = session.current_open_document(asset).unwrap();
        let keyboard_state = read(&keyboard);
        let keyboard_graph = keyboard_state.graph(graph_id).unwrap();
        let keyboard_node = keyboard_graph
            .nodes
            .iter()
            .find(|node| node.id == original_node.id)
            .unwrap();
        let keyboard_handler = keyboard_state
            .handlers
            .iter()
            .find(|handler| handler.id == original_handler.id)
            .unwrap();
        let keyboard_event = keyboard_state
            .events
            .iter()
            .find(|event| event.id == original_handler.event)
            .unwrap();
        assert_eq!(keyboard_node.title, "Command + Shift + A Released");
        assert_eq!(keyboard_node.pins, original_node.pins);
        assert_eq!(
            keyboard_graph.connections,
            read(&wired).graph(graph_id).unwrap().connections
        );
        assert_eq!(
            BlueprintInputEvent::from_declarations(keyboard_handler, keyboard_event),
            Some(BlueprintInputEvent {
                modifiers,
                ..initial_binding
            })
        );
        assert_eq!(modified.result.history.undo_len, 3);
        let unchanged = session
            .execute_document_command(keyboard.baseline, set_modifiers(&keyboard, modifiers))
            .await
            .unwrap();
        assert_eq!(unchanged.baseline, keyboard.baseline);
        assert_eq!(unchanged.result.history.undo_len, 3);
        assert!(unchanged.result.diff.changes.is_empty());
        assert!(
            session
                .execute_document_command(wired.baseline, set_modifiers(&wired, modifiers))
                .await
                .is_err()
        );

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
        let confirmed = run_command(&session, keyboard.baseline, rebind(&keyboard)).await;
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
                modifiers,
                ..initial_binding
            })
        );
        let rebound_graph = rebound_state.graph(graph_id).unwrap();
        let rebound_node = rebound_graph
            .nodes
            .iter()
            .find(|node| node.id == original_node.id)
            .unwrap();
        assert_eq!(rebound_node.title, "Command + Shift + MMB Released");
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
            keyboard_state
        );
        let undone = run_command(&session, undone.baseline, ProjectCommand::Undo).await;
        assert_eq!(
            read(&session.current_open_document(asset).unwrap()),
            read(&wired)
        );
        let redone = run_command(&session, undone.baseline, ProjectCommand::Redo).await;
        assert_eq!(
            read(&session.current_open_document(asset).unwrap()),
            keyboard_state
        );
        let redone = run_command(&session, redone.baseline, ProjectCommand::Redo).await;
        assert_eq!(
            read(&session.current_open_document(asset).unwrap()),
            rebound_state
        );
        let rebound = session.current_open_document(asset).unwrap();
        assert_eq!(redone.baseline, rebound.baseline);
        let renamed = run_command(
            &session,
            rebound.baseline,
            command(
                &rebound,
                asset,
                graph,
                BlueprintEditKind::SetProperty {
                    node: original_node.id,
                    name: "blueprint.title".into(),
                    value: SemanticValue::Text("Custom input title".into()),
                },
            ),
        )
        .await;
        let renamed_snapshot = session.current_open_document(asset).unwrap();
        let mouse_modifiers = BlueprintInputModifiers {
            control: true,
            alt: true,
            ..BlueprintInputModifiers::default()
        };
        let modified_mouse = run_command(
            &session,
            renamed.baseline,
            set_modifiers(&renamed_snapshot, mouse_modifiers),
        )
        .await;
        let final_snapshot = session.current_open_document(asset).unwrap();
        let final_state = read(&final_snapshot);
        let final_graph = final_state.graph(graph_id).unwrap();
        let node = final_graph
            .nodes
            .iter()
            .find(|node| node.id == original_node.id)
            .unwrap();
        let handler = final_state
            .handlers
            .iter()
            .find(|handler| handler.id == original_handler.id)
            .unwrap();
        let event = final_state
            .events
            .iter()
            .find(|event| event.id == original_handler.event)
            .unwrap();
        assert_eq!(node.title, "Custom input title");
        assert_eq!(node.pins, original_node.pins);
        assert_eq!(final_graph.connections, rebound_graph.connections);
        assert_eq!(
            BlueprintInputEvent::from_declarations(handler, event),
            Some(BlueprintInputEvent {
                input: desired,
                modifiers: mouse_modifiers,
                ..initial_binding
            })
        );

        let mut snapshot = final_snapshot;
        assert_eq!(modified_mouse.baseline, snapshot.baseline);
        for kind in [
            BlueprintEditKind::CreateKeyEvent {
                binding: BlueprintInputEvent {
                    phase: BlueprintInputPhase::Pressed,
                    ..initial_binding
                },
                position: Vec2::new(32., 360.),
            },
            BlueprintEditKind::Create {
                template: NodeTemplate::BeginPlay,
                position: Vec2::new(32., 480.),
            },
        ] {
            run_command(
                &session,
                snapshot.baseline,
                command(&snapshot, asset, graph, kind),
            )
            .await;
            snapshot = session.current_open_document(asset).unwrap();
            let state = read(&snapshot);
            let canvas = state.graph(graph_id).unwrap();
            let added = canvas.nodes.last().unwrap();
            assert_eq!(added.template, NodeTemplate::BeginPlay);
            assert_eq!(canvas.presentation.nodes[&added.id].size, [200., 80.]);
            assert_eq!(
                canvas.presentation.nodes[&existing_entry_id].size,
                [210., 68.]
            );
        }
        let saved = session
            .save_document_project(snapshot.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        drop(session);
        drop(provider);
        std::fs::write(location.join("expected.bp"), snapshot.working.encode()).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "key_event_modifiers_cold_open_child",
            ])
            .env(COLD_ROOT, &location)
            .env(COLD_ASSET, asset.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "cold reopen failed\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_dir_all(location).unwrap();
    });
}

#[test]
#[ignore = "subprocess entry used by the parent KeyEvent integration test"]
fn key_event_modifiers_cold_open_child() {
    pollster::block_on(async {
        let location = PathBuf::from(std::env::var_os(COLD_ROOT).unwrap());
        let asset: AssetId = std::env::var(COLD_ASSET).unwrap().parse().unwrap();
        let session = provider(&location)
            .open_document_project(
                ProjectLocator::DesktopPath(location.join("Key Events.cell")),
                ProjectAccessMode::Writable,
            )
            .await
            .unwrap();
        let expected = std::fs::read(location.join("expected.bp")).unwrap();
        let saved = session.open_saved_document(asset).await.unwrap();
        let author = session.open_document(asset).await.unwrap();
        assert_eq!(saved.working.encode(), expected);
        assert_eq!(author.working.encode(), expected);
        assert!(!author.dirty);
    });
}
