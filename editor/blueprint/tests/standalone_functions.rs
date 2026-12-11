#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{
    BehaviorAttachment, BlueprintProgramDocument, BlueprintProjectAdapter, FunctionPurity,
    GraphData, GraphDefinition, GraphTarget, InterfaceDeclaration, InterfaceKind,
    InterfaceVisibility, NodeData, NodeProperty, NodeTemplate, PinType, author_signature, behavior,
    decode_program, encode_program, function_layout, graph_semantic_ref, node_semantic_ref,
    pin_semantic_ref,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectChange, ProjectCommand,
    ProjectCommandStatus, ProjectCreateRequest, ProjectDocumentCommandReceipt,
    ProjectDocumentInitialState, ProjectDocumentProjectHandle, ProjectDocumentSnapshot,
    ProjectLifecycleCommands, ProjectLocator, ProjectSessionErrorCode, ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticRef, SemanticValue};
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use std::{path::Path, sync::Arc};

const COLD_ROOT: &str = "CELL_STANDALONE_FUNCTION_COLD_ROOT";
const COLD_ASSET: &str = "CELL_STANDALONE_FUNCTION_COLD_ASSET";

fn provider(location: &Path) -> DesktopProjectStoreProvider {
    let provider = DesktopProjectStoreProvider::with_user_state_root(location.join("state"));
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
}

fn locator(location: &Path) -> ProjectLocator {
    ProjectLocator::DesktopPath(location.join("Functions.cell"))
}

fn text(value: &str) -> SemanticValue {
    SemanticValue::Text(value.into())
}

fn edit(
    snapshot: &ProjectDocumentSnapshot,
    asset: AssetId,
    operation: &str,
    target: SemanticRef,
    arguments: impl IntoIterator<Item = (&'static str, SemanticValue)>,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            operation: operation.parse().unwrap(),
            target,
            arguments: arguments
                .into_iter()
                .map(|(key, value)| (key.parse().unwrap(), value))
                .collect(),
            expected_revision: Some(snapshot.baseline.document_revision()),
            dry_run: false,
        },
    }
}

async fn accept(
    session: &ProjectDocumentProjectHandle,
    snapshot: &ProjectDocumentSnapshot,
    command: ProjectCommand,
    undo_len: usize,
    redo_len: usize,
) -> ProjectDocumentCommandReceipt {
    let receipt = session
        .execute_document_command(snapshot.baseline, command)
        .await
        .unwrap();
    assert_eq!(
        receipt.result.status,
        ProjectCommandStatus::AcceptedInSession
    );
    assert_eq!(
        receipt.baseline.document_revision(),
        snapshot.baseline.document_revision() + 1
    );
    assert_eq!(
        receipt.baseline.project_revision().value(),
        snapshot.baseline.project_revision().value() + 1
    );
    assert_eq!(receipt.result.history.undo_len, undo_len);
    assert_eq!(receipt.result.history.redo_len, redo_len);
    assert!(!receipt.result.diff.changes.is_empty());
    assert_eq!(
        session
            .current_open_document(snapshot.asset.id)
            .unwrap()
            .baseline,
        receipt.baseline
    );
    session.flush_document_recovery().await.unwrap();
    receipt
}

fn semantic_changes(receipt: &ProjectDocumentCommandReceipt, asset: AssetId) -> &[SemanticChange] {
    receipt
        .result
        .diff
        .changes
        .iter()
        .find_map(|change| match change {
            ProjectChange::Semantic {
                asset: owner, diff, ..
            } if *owner == asset => Some(diff.changes.as_slice()),
            _ => None,
        })
        .expect("a semantic diff for the edited asset")
}

fn port(name: &str, data_type: &str) -> SemanticValue {
    SemanticValue::List(vec![SemanticValue::Object(
        [
            ("behavior.name".parse().unwrap(), text(name)),
            ("behavior.type".parse().unwrap(), text(data_type)),
        ]
        .into(),
    )])
}

fn assert_unchanged(
    session: &ProjectDocumentProjectHandle,
    source: &ProjectDocumentSnapshot,
    expected_history: (usize, usize),
) {
    let current = session.current_open_document(source.asset.id).unwrap();
    assert_eq!(current.baseline, source.baseline);
    assert_eq!(current.working.encode(), source.working.encode());
    let history = session.document_history(source.baseline).unwrap();
    assert_eq!((history.undo_len, history.redo_len), expected_history);
}

#[test]
fn standalone_functions_use_paged_commands_history_and_cold_reopen() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let artifacts = Path::new("/Volumes/App/codex");
        let root = if artifacts.is_dir() {
            artifacts.join("blueprint-variable-viewer/tree-grid/integration")
        } else {
            std::env::temp_dir()
        };
        let location = root.join(format!("standalone-functions-{asset}"));
        std::fs::create_dir_all(&location).unwrap();

        let behavior = behavior::deterministic_initial_behavior(asset.into_raw());
        let main_graph = behavior.definition.graphs[0].id;
        let mut document = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
            main_graph,
        );
        let definition = document.attachment.inline_definition_mut().unwrap();
        let definition_id = definition.id;
        let referenced = SystemIdGenerator.generate();
        let referenced_graph = SystemIdGenerator.generate();
        let public = SystemIdGenerator.generate();
        for (id, graph, name, visibility) in [
            (
                referenced,
                referenced_graph,
                "Referenced",
                InterfaceVisibility::Private,
            ),
            (
                public,
                SystemIdGenerator.generate(),
                "Public",
                InterfaceVisibility::Public,
            ),
        ] {
            definition.interfaces.push(InterfaceDeclaration {
                id,
                name: name.into(),
                kind: InterfaceKind::Function,
                purity: FunctionPurity::Pure,
                visibility,
                inputs: vec![],
                outputs: vec![],
                graph: Some(graph),
                variable: None,
                event: None,
            });
            definition.graphs.push(GraphDefinition {
                id: graph,
                name: name.into(),
                locals: vec![],
                data: GraphData::default(),
            });
            function_layout::initialize_function(definition, id).unwrap();
        }

        let call = SystemIdGenerator.generate();
        definition
            .graphs
            .iter_mut()
            .find(|row| row.id == main_graph)
            .unwrap()
            .data
            .push_node(
                NodeData::new(call, NodeTemplate::CallFunction),
                [250., 150.],
            );
        author_signature::configure_nodes(
            definition,
            &[(main_graph, call, NodeProperty::Export(Some(referenced)))],
            &blueprint::builtin_operation_specs(),
        )
        .unwrap();

        let provider = provider(&location);
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Functions".into(),
                    locator: Some(locator(&location)),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Functions.bp").unwrap(),
                        display_name: "Functions".into(),
                        tags: Default::default(),
                        message: "standalone function fixture".into(),
                        bytes: encode_program(&document).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let create = |name| {
            edit(
                &initial,
                asset,
                "behavior.function_create",
                behavior::definition_ref(asset.into_raw(), definition_id),
                [
                    ("behavior.name", text(name)),
                    ("behavior.inputs", port("operand", "integer")),
                    ("behavior.outputs", port("result", "number")),
                    ("behavior.pure", SemanticValue::Bool(true)),
                    ("behavior.visibility", text("private")),
                ],
            )
        };
        let member = |id| behavior::member_ref(asset.into_raw(), definition_id, "interfaces", id);

        let durable_initial = session.flush_document_recovery().await.unwrap();
        let cancelled = session
            .prepare_document_command(
                initial.baseline,
                SystemIdGenerator.generate(),
                create("Cancelled"),
            )
            .await
            .unwrap();
        assert!(!cancelled.preview().changes.is_empty());
        drop(cancelled);
        assert_unchanged(&session, &initial, (0, 0));
        assert_eq!(
            session.flush_document_recovery().await.unwrap(),
            durable_initial
        );

        let creation = accept(&session, &initial, create("Compute"), 1, 0).await;
        let created = session.current_open_document(asset).unwrap();
        let created_program = decode_program(&created.working.encode()).unwrap();
        let definition = created_program.attachment.inline_definition().unwrap();
        let declaration = definition
            .interfaces
            .iter()
            .find(|row| row.name == "Compute")
            .unwrap();
        let export = declaration.id;
        let graph = declaration.graph.unwrap();
        assert_ne!(graph, referenced_graph);
        assert_ne!(graph, main_graph);
        assert_eq!(declaration.kind, InterfaceKind::Function);
        assert_eq!(declaration.purity, FunctionPurity::Pure);
        assert_eq!(declaration.visibility, InterfaceVisibility::Private);
        assert_eq!(declaration.inputs.len(), 1);
        assert_eq!(declaration.inputs[0].name, "operand");
        assert_eq!(declaration.inputs[0].data_type, PinType::Integer);
        assert_eq!(declaration.outputs.len(), 1);
        assert_eq!(declaration.outputs[0].name, "result");
        assert_eq!(declaration.outputs[0].data_type, PinType::Number);
        assert_ne!(declaration.inputs[0].id, declaration.outputs[0].id);

        let body = definition.graph(graph).unwrap();
        assert_eq!(body.nodes.len(), 2);
        let entry = &body.nodes[0];
        let returned = &body.nodes[1];
        assert_eq!(entry.template, NodeTemplate::FunctionEntry);
        assert_eq!(returned.template, NodeTemplate::Return);
        assert_eq!(entry.property, NodeProperty::Export(Some(export)));
        assert_eq!(returned.property, NodeProperty::Export(Some(export)));
        assert_eq!(entry.pins.len(), 2);
        assert_eq!(returned.pins.len(), 2);
        assert_eq!(entry.pin(1).unwrap().port, Some(declaration.inputs[0].id));
        assert_eq!(
            returned.pin(1).unwrap().port,
            Some(declaration.outputs[0].id)
        );
        assert_eq!(body.connections.len(), 1);
        let wire = &body.connections[0];
        assert_eq!((wire.from_node, wire.from_pin), (entry.id, entry.pins[0]));
        assert_eq!((wire.to_node, wire.to_pin), (returned.id, returned.pins[0]));
        let target = GraphTarget::Definition {
            definition: definition_id,
            graph,
        };
        let owner = asset.into_raw();
        let mut witnesses = vec![
            member(export),
            graph_semantic_ref(owner, target),
            behavior::declaration_port_ref(
                owner,
                definition_id,
                "interfaces",
                export,
                declaration.inputs[0].id,
            ),
            behavior::declaration_port_ref(
                owner,
                definition_id,
                "interfaces",
                export,
                declaration.outputs[0].id,
            ),
        ];
        for node in &body.nodes {
            witnesses.push(node_semantic_ref(owner, target, node.id));
            witnesses.extend(
                node.pins
                    .iter()
                    .map(|pin| pin_semantic_ref(owner, target, node.id, *pin)),
            );
        }
        let graph_reference = graph_semantic_ref(owner, target);
        let graph_record = text(&serde_json::to_string(body).unwrap());
        let assert_diff =
            |receipt: &ProjectDocumentCommandReceipt, added: bool| {
                let changes = semantic_changes(receipt, asset);
                for reference in &witnesses {
                    assert!(
                        changes.iter().any(|change| match change {
                            SemanticChange::NodeAdded { node } =>
                                added && &node.reference == reference,
                            SemanticChange::NodeRemoved { target } => !added && target == reference,
                            _ => false,
                        }),
                        "missing function diff for {reference:?}"
                    );
                }
                let (before, after) = if added {
                    (None, Some(&graph_record))
                } else {
                    (Some(&graph_record), None)
                };
                assert!(changes.iter().any(|change| matches!(change,
                SemanticChange::PropertyChanged { target, property, before: old, after: new }
                if target == &graph_reference && property.as_str() == "behavior.graph_record"
                    && old.as_ref() == before && new.as_ref() == after
            )), "missing exact graph diff with the execution wire");
            };
        assert_diff(&creation, true);

        let durable_created = session.flush_document_recovery().await.unwrap();
        let delete = |source, id| edit(source, asset, "behavior.interface_delete", member(id), []);
        let blocked = session
            .execute_document_command(created.baseline, delete(&created, referenced))
            .await
            .err()
            .expect("a function called from the main graph cannot be deleted");
        assert_eq!(blocked.code(), ProjectSessionErrorCode::InvalidRequest);
        let message = blocked.provider_message();
        assert!(message.contains(&main_graph.to_string()), "{blocked}");
        assert!(message.contains(&call.to_string()), "{blocked}");
        assert_unchanged(&session, &created, (1, 0));
        let public_blocked = session
            .execute_document_command(created.baseline, delete(&created, public))
            .await
            .err()
            .expect("public function deletion requires checking other assets");
        assert_eq!(public_blocked.code(), ProjectSessionErrorCode::Unsupported);
        assert!(
            public_blocked.provider_message().contains("跨文档调用"),
            "{public_blocked}"
        );
        assert_unchanged(&session, &created, (1, 0));
        assert_eq!(
            session.flush_document_recovery().await.unwrap(),
            durable_created
        );

        let saved = session
            .save_document_project(created.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        let after_save = session.current_open_document(asset).unwrap();
        assert_eq!(after_save.working.encode(), created.working.encode());

        let deletion = accept(&session, &after_save, delete(&after_save, export), 2, 0).await;
        assert_diff(&deletion, false);
        let deleted = session.current_open_document(asset).unwrap();
        assert_eq!(deleted.working.encode(), initial.working.encode());

        for (command, expected, history, added, original) in [
            (ProjectCommand::Undo, &created, (1, 1), true, None),
            (ProjectCommand::Undo, &initial, (0, 2), false, None),
            (
                ProjectCommand::Redo,
                &created,
                (1, 1),
                true,
                Some(&creation),
            ),
            (
                ProjectCommand::Redo,
                &initial,
                (2, 0),
                false,
                Some(&deletion),
            ),
        ] {
            let source = session.current_open_document(asset).unwrap();
            let receipt = accept(&session, &source, command, history.0, history.1).await;
            let current = session.current_open_document(asset).unwrap();
            assert_eq!(current.working.encode(), expected.working.encode());
            assert_diff(&receipt, added);
            if let Some(original) = original {
                assert_eq!(
                    semantic_changes(&receipt, asset),
                    semantic_changes(original, asset)
                );
            }
        }

        let recovery = session.current_open_document(asset).unwrap();
        assert!(recovery.dirty);
        std::fs::write(location.join("saved.bp"), created.working.encode()).unwrap();
        std::fs::write(location.join("recovery.bp"), recovery.working.encode()).unwrap();
        drop(session);
        drop(provider);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "standalone_function_cold_open_child",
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
#[ignore = "subprocess entry used by the standalone function integration test"]
fn standalone_function_cold_open_child() {
    pollster::block_on(async {
        let location = std::path::PathBuf::from(std::env::var_os(COLD_ROOT).unwrap());
        let asset: AssetId = std::env::var(COLD_ASSET).unwrap().parse().unwrap();
        let provider = provider(&location);
        let session = provider
            .open_document_project(locator(&location), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let saved = session.open_saved_document(asset).await.unwrap();
        let author = session.open_document(asset).await.unwrap();
        assert_eq!(
            saved.working.encode(),
            std::fs::read(location.join("saved.bp")).unwrap()
        );
        assert_eq!(
            author.working.encode(),
            std::fs::read(location.join("recovery.bp")).unwrap()
        );
        assert!(author.dirty);
        let history = session.document_history(author.baseline).unwrap();
        assert_eq!((history.undo_len, history.redo_len), (0, 0));
    });
}
