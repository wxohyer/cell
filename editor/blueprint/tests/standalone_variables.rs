#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{
    AuthorValue, BehaviorAttachment, BlueprintEditor, BlueprintProgramDocument,
    BlueprintProjectAdapter, GraphData, GraphDefinition, GraphTarget, LocalVariableDeclaration,
    NodeData, NodeProperty, NodeTemplate, PinDirection, PinType, VariableDeclaration,
    author_commands::{BlueprintAuthorPlan, BlueprintEditKind, ConnectedBinding},
    author_signature, behavior, decode_program, encode_program, graph_semantic_ref,
    local_authoring, node_semantic_ref, pin_semantic_ref,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectChange, ProjectCommand,
    ProjectCommandStatus, ProjectCreateRequest, ProjectDocumentCommandReceipt,
    ProjectDocumentInitialState, ProjectDocumentProjectHandle, ProjectDocumentSnapshot,
    ProjectDomainQuery, ProjectLifecycleCommands, ProjectLocator, ProjectSessionErrorCode,
    ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticRef, SemanticValue};
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use std::{path::Path, sync::Arc};

const COLD_ROOT: &str = "CELL_STANDALONE_VARIABLE_COLD_ROOT";
const COLD_ASSET: &str = "CELL_STANDALONE_VARIABLE_COLD_ASSET";

fn provider(location: &Path) -> DesktopProjectStoreProvider {
    let provider = DesktopProjectStoreProvider::with_user_state_root(location.join("state"));
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
}

fn locator(location: &Path) -> ProjectLocator {
    ProjectLocator::DesktopPath(location.join("Variables.cell"))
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

#[test]
fn standalone_variable_edits_preserve_identity_history_and_saved_document() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let artifacts = Path::new("/Volumes/App/codex");
        let root = if artifacts.is_dir() {
            artifacts.join("blueprint-variable-viewer/tree-grid/integration")
        } else {
            std::env::temp_dir()
        };
        let location = root.join(format!("standalone-variables-{asset}"));
        std::fs::create_dir_all(&location).unwrap();

        let behavior = behavior::deterministic_initial_behavior(asset.into_raw());
        let graph = behavior.definition.graphs[0].id;
        let mut document = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
            graph,
        );
        let definition = document.attachment.inline_definition_mut().unwrap();
        let definition_id = definition.id;
        let protected = SystemIdGenerator.generate();
        let getter = SystemIdGenerator.generate();
        let secondary_graph = SystemIdGenerator.generate();
        let secondary_getter = SystemIdGenerator.generate();
        definition.variables.push(VariableDeclaration {
            id: protected,
            name: "Referenced".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(17),
        });
        definition
            .graphs
            .iter_mut()
            .find(|row| row.id == graph)
            .unwrap()
            .data
            .push_node(NodeData::new(getter, NodeTemplate::GetVariable), [32., 64.]);
        // Both graphs' nodes fit in one Program node group.
        let mut secondary_data = GraphData::default();
        secondary_data.push_node(
            NodeData::new(secondary_getter, NodeTemplate::GetVariable),
            [64., 64.],
        );
        definition.graphs.push(GraphDefinition {
            id: secondary_graph,
            name: "Secondary".into(),
            locals: Vec::new(),
            data: secondary_data,
        });
        author_signature::configure_nodes(
            definition,
            &[
                (graph, getter, NodeProperty::Variable(Some(protected))),
                (
                    secondary_graph,
                    secondary_getter,
                    NodeProperty::Variable(Some(protected)),
                ),
            ],
            &blueprint::builtin_operation_specs(),
        )
        .unwrap();
        document
            .attachment
            .slot
            .initial_values
            .insert(protected, AuthorValue::Integer(31));

        let provider = provider(&location);
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Variables".into(),
                    locator: Some(locator(&location)),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Variables.bp").unwrap(),
                        display_name: "Variables".into(),
                        tags: Default::default(),
                        message: "standalone variable fixture".into(),
                        bytes: encode_program(&document).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let member = |id| behavior::member_ref(asset.into_raw(), definition_id, "variables", id);
        let retype_referenced = edit(
            &initial,
            asset,
            "behavior.variable_set",
            member(protected),
            [("behavior.type", text("number"))],
        );
        accept(&session, &initial, retype_referenced, 1, 0).await;
        let retyped = session.current_open_document(asset).unwrap();
        let retyped_program = decode_program(&retyped.working.encode()).unwrap();
        let retyped_definition = retyped_program.attachment.inline_definition().unwrap();
        let old_definition = document.attachment.inline_definition().unwrap();
        for (graph, getter) in [(graph, getter), (secondary_graph, secondary_getter)] {
            let old_getter = old_definition
                .graph(graph)
                .unwrap()
                .nodes
                .iter()
                .find(|node| node.id == getter)
                .unwrap();
            let retyped_getter = retyped_definition
                .graph(graph)
                .unwrap()
                .nodes
                .iter()
                .find(|node| node.id == getter)
                .unwrap();
            assert_eq!(retyped_getter.pins, old_getter.pins);
            assert_eq!(retyped_getter.dynamic_pins[0].data_type, PinType::Number);
        }
        assert_eq!(
            retyped_definition.variables[0].default,
            AuthorValue::Number(17.)
        );
        assert_eq!(
            retyped_program.attachment.slot.initial_values[&protected],
            AuthorValue::Number(31.)
        );
        accept(&session, &retyped, ProjectCommand::Undo, 0, 1).await;
        let reverted = session.current_open_document(asset).unwrap();
        assert_eq!(reverted.working.encode(), initial.working.encode());

        let create = edit(
            &reverted,
            asset,
            "behavior.variable_create",
            behavior::definition_ref(asset.into_raw(), definition_id),
            [
                ("behavior.name", text("Scratch")),
                ("behavior.type", text("integer")),
            ],
        );
        let created_receipt = accept(&session, &reverted, create, 1, 0).await;
        let created = session.current_open_document(asset).unwrap();
        assert_eq!(created.baseline, created_receipt.baseline);
        let created_program = decode_program(&created.working.encode()).unwrap();
        let variables = &created_program
            .attachment
            .inline_definition()
            .unwrap()
            .variables;
        let scratch = variables
            .iter()
            .find(|row| row.name == "Scratch")
            .unwrap()
            .id;
        assert_eq!(variables.len(), 2);
        assert!(semantic_changes(&created_receipt, asset).iter().any(|change| {
            matches!(change, SemanticChange::NodeAdded { node } if node.reference == member(scratch))
        }));

        let duplicate = edit(
            &created,
            asset,
            "behavior.variable_create",
            behavior::definition_ref(asset.into_raw(), definition_id),
            [
                ("behavior.name", text("Scratch")),
                ("behavior.type", text("integer")),
            ],
        );
        assert!(
            session
                .execute_document_command(created.baseline, duplicate)
                .await
                .is_err()
        );
        assert_eq!(
            session.current_open_document(asset).unwrap().baseline,
            created.baseline
        );

        let blocked = edit(
            &created,
            asset,
            "behavior.variable_delete",
            member(protected),
            [],
        );
        let blocked_error = session
            .execute_document_command(created.baseline, blocked)
            .await
            .err()
            .expect("referenced variable deletion must be rejected");
        assert!(
            blocked_error.provider_message().contains("NeedsRebind"),
            "{blocked_error}"
        );
        let after_failure = session.current_open_document(asset).unwrap();
        assert_eq!(after_failure.baseline, created.baseline);
        assert_eq!(after_failure.working.encode(), created.working.encode());
        assert_eq!(
            session.document_history(created.baseline).unwrap().undo_len,
            1
        );

        let set = edit(
            &created,
            asset,
            "behavior.variable_set",
            member(scratch),
            [
                ("behavior.name", text("Total")),
                ("behavior.type", text("number")),
                (
                    "behavior.value",
                    behavior::author_value_semantic(&AuthorValue::Number(8.5)),
                ),
            ],
        );
        let set_receipt = accept(&session, &created, set, 2, 0).await;
        assert!(
            semantic_changes(&set_receipt, asset)
                .iter()
                .any(|change| match change {
                    SemanticChange::NodeUpdated { before, after } => {
                        before.reference == member(scratch) && after.reference == member(scratch)
                    }
                    SemanticChange::PropertyChanged { target, .. } => target == &member(scratch),
                    _ => false,
                })
        );
        let updated = session.current_open_document(asset).unwrap();
        let updated_program = decode_program(&updated.working.encode()).unwrap();
        let definition = updated_program.attachment.inline_definition().unwrap();
        assert_eq!(
            definition.variables[1],
            VariableDeclaration {
                id: scratch,
                name: "Total".into(),
                data_type: PinType::Number,
                default: AuthorValue::Number(8.5),
            }
        );
        assert_eq!(
            definition.graph(graph),
            document
                .attachment
                .inline_definition()
                .unwrap()
                .graph(graph)
        );

        let stale = edit(
            &created,
            asset,
            "behavior.variable_set",
            member(scratch),
            [("behavior.name", text("Stale"))],
        );
        let stale_error = session
            .execute_document_command(created.baseline, stale)
            .await
            .err()
            .expect("stale command must be rejected");
        assert_eq!(
            stale_error.code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(
            session.current_open_document(asset).unwrap().baseline,
            updated.baseline
        );

        let noop = edit(
            &updated,
            asset,
            "behavior.variable_set",
            member(scratch),
            [("behavior.name", text("Total"))],
        );
        let noop = session
            .execute_document_command(updated.baseline, noop)
            .await
            .unwrap();
        assert_eq!(noop.baseline, updated.baseline);
        assert_eq!(noop.result.history.undo_len, 2);
        assert!(noop.result.diff.changes.is_empty());

        let delete = edit(
            &updated,
            asset,
            "behavior.variable_delete",
            member(scratch),
            [],
        );
        let deleted_receipt = accept(&session, &updated, delete, 3, 0).await;
        assert!(semantic_changes(&deleted_receipt, asset).iter().any(|change| {
            matches!(change, SemanticChange::NodeRemoved { target } if target == &member(scratch))
        }));
        let deleted = session.current_open_document(asset).unwrap();
        assert_eq!(deleted.working.encode(), initial.working.encode());
        accept(&session, &deleted, ProjectCommand::Undo, 2, 1).await;
        let undone = session.current_open_document(asset).unwrap();
        assert_eq!(undone.working.encode(), updated.working.encode());
        accept(&session, &undone, ProjectCommand::Undo, 1, 2).await;
        let create_only = session.current_open_document(asset).unwrap();
        assert_eq!(create_only.working.encode(), created.working.encode());
        accept(&session, &create_only, ProjectCommand::Undo, 0, 3).await;
        let all_undone = session.current_open_document(asset).unwrap();
        assert_eq!(all_undone.working.encode(), initial.working.encode());
        accept(&session, &all_undone, ProjectCommand::Redo, 1, 2).await;
        let created_again = session.current_open_document(asset).unwrap();
        assert_eq!(created_again.working.encode(), created.working.encode());
        accept(&session, &created_again, ProjectCommand::Redo, 2, 1).await;
        let updated_again = session.current_open_document(asset).unwrap();
        assert_eq!(updated_again.working.encode(), updated.working.encode());
        accept(&session, &updated_again, ProjectCommand::Redo, 3, 0).await;
        let deleted_again = session.current_open_document(asset).unwrap();
        assert_eq!(deleted_again.working.encode(), initial.working.encode());

        // Keep the edited declaration in the saved revision and delete it in a later revision.
        accept(&session, &deleted_again, ProjectCommand::Undo, 2, 1).await;
        let restored = session.current_open_document(asset).unwrap();
        let retype = edit(
            &restored,
            asset,
            "behavior.variable_set",
            member(protected),
            [("behavior.type", text("number"))],
        );
        accept(&session, &restored, retype, 3, 0).await;
        let to_save = session.current_open_document(asset).unwrap();
        let saved = session
            .save_document_project(to_save.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        let after_save = session.current_open_document(asset).unwrap();
        let delete = edit(
            &after_save,
            asset,
            "behavior.variable_delete",
            member(scratch),
            [],
        );
        accept(&session, &after_save, delete, 4, 0).await;
        let recovery = session.current_open_document(asset).unwrap();
        assert!(recovery.dirty);
        std::fs::write(location.join("saved.bp"), to_save.working.encode()).unwrap();
        std::fs::write(location.join("recovery.bp"), recovery.working.encode()).unwrap();
        drop(session);
        drop(provider);

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "standalone_variable_cold_open_child",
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
fn variable_access_creation_binds_current_declaration_in_one_v3_edit() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let location = std::env::temp_dir().join(format!("blueprint-variable-access-{asset}"));
        std::fs::create_dir_all(&location).unwrap();
        let behavior = behavior::deterministic_initial_behavior(asset.into_raw());
        let graph = behavior.definition.graphs[0].id;
        let document = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
            graph,
        );
        let store = provider(&location);
        let session = ProjectLifecycleCommands::trusted_local(&store)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Variables".into(),
                    locator: Some(locator(&location)),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Variables.bp").unwrap(),
                        display_name: "Variables".into(),
                        tags: Default::default(),
                        message: "variable access fixture".into(),
                        bytes: encode_program(&document).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let document = decode_program(&initial.working.encode()).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let graph = document.main_graph;
        let graph_target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let graph_ref = graph_semantic_ref(asset.into_raw(), graph_target);
        let declaration = edit(
            &initial,
            asset,
            "behavior.variable_create",
            behavior::definition_ref(asset.into_raw(), definition.id),
            [
                ("behavior.name", text("Counter")),
                ("behavior.type", text("integer")),
            ],
        );
        accept(&session, &initial, declaration, 1, 0).await;
        let declared = session.current_open_document(asset).unwrap();
        let declared_document = decode_program(&declared.working.encode()).unwrap();
        let declaration = &declared_document
            .attachment
            .inline_definition()
            .unwrap()
            .variables[0];
        let variable =
            behavior::member_ref(asset.into_raw(), definition.id, "variables", declaration.id);

        let create_access = |snapshot: &ProjectDocumentSnapshot, kind, reference| {
            edit(
                snapshot,
                asset,
                "blueprint.node_create",
                graph_ref.clone(),
                [
                    ("blueprint.node_kind", text(kind)),
                    (
                        "blueprint.variable",
                        SemanticValue::Reference(Box::new(reference)),
                    ),
                    ("blueprint.position_x", SemanticValue::Number(80.0)),
                    ("blueprint.position_y", SemanticValue::Number(120.0)),
                ],
            )
        };
        let mut wrong_kind = variable.clone();
        wrong_kind.kind = "blueprint.event".parse().unwrap();
        for (kind, reference) in [
            ("blueprint.program.get_variable", wrong_kind),
            (
                "blueprint.program.get_variable",
                behavior::member_ref(
                    SystemIdGenerator.generate::<AssetId>().into_raw(),
                    definition.id,
                    "variables",
                    declaration.id,
                ),
            ),
            (
                "blueprint.program.get_variable",
                behavior::member_ref(
                    asset.into_raw(),
                    SystemIdGenerator.generate(),
                    "variables",
                    declaration.id,
                ),
            ),
            (
                "blueprint.program.get_variable",
                behavior::member_ref(
                    asset.into_raw(),
                    definition.id,
                    "variables",
                    SystemIdGenerator.generate::<blueprint_editor::VariableId>(),
                ),
            ),
            ("blueprint.data.float", variable.clone()),
        ] {
            assert!(
                session
                    .execute_document_command(
                        declared.baseline,
                        create_access(&declared, kind, reference)
                    )
                    .await
                    .is_err()
            );
        }
        assert_eq!(
            session.current_open_document(asset).unwrap().baseline,
            declared.baseline
        );
        assert_eq!(
            session
                .document_history(declared.baseline)
                .unwrap()
                .undo_len,
            1
        );

        let editor = BlueprintEditor::from_graph_data(definition.graph(graph).unwrap()).unwrap();
        let plan = BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            graph_target,
            &editor,
            BlueprintEditKind::CreateVariableAccess {
                template: NodeTemplate::GetVariable,
                variable: variable.clone(),
                position: math::Vec2::new(80., 120.),
            },
        )
        .unwrap()
        .unwrap();
        let getter_command = create_access(
            &declared,
            "blueprint.program.get_variable",
            variable.clone(),
        );
        let ProjectCommand::ApplySemanticAction { request, .. } = &getter_command else {
            unreachable!();
        };
        assert_eq!(plan.operation, request.operation.as_str());
        assert_eq!(plan.arguments, request.arguments);
        assert_eq!(plan.target, request.target);
        let get_receipt = accept(&session, &declared, getter_command, 2, 0).await;
        let with_getter = session.current_open_document(asset).unwrap();
        let stale = create_access(
            &declared,
            "blueprint.program.set_variable",
            variable.clone(),
        );
        assert!(
            session
                .execute_document_command(declared.baseline, stale)
                .await
                .is_err()
        );
        let setter_command = create_access(
            &with_getter,
            "blueprint.program.set_variable",
            variable.clone(),
        );
        let set_receipt = accept(&session, &with_getter, setter_command, 3, 0).await;
        let with_nodes = session.current_open_document(asset).unwrap();
        let with_nodes_doc = decode_program(&with_nodes.working.encode()).unwrap();
        let graph_data = with_nodes_doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap();
        let by_template = |template| {
            graph_data
                .nodes
                .iter()
                .find(|node| node.template == template)
                .unwrap()
        };
        let getter = by_template(NodeTemplate::GetVariable);
        let setter = by_template(NodeTemplate::SetVariable);
        for (node, receipt) in [(getter, get_receipt), (setter, set_receipt)] {
            assert_eq!(node.property, NodeProperty::Variable(Some(declaration.id)));
            assert_eq!(
                graph_data.presentation.nodes[&node.id].position,
                [80., 120.]
            );
            let added = semantic_changes(&receipt, asset);
            assert!(added.iter().any(|change| matches!(change, SemanticChange::NodeAdded { node: row } if row.reference == blueprint_editor::node_semantic_ref(asset.into_raw(), graph_target, node.id))));
            for pin in &node.pins {
                let reference = pin_semantic_ref(asset.into_raw(), graph_target, node.id, *pin);
                assert!(added.iter().any(|change| matches!(change, SemanticChange::NodeAdded { node } if node.reference == reference)));
            }
        }
        assert_eq!(getter.pins.len(), 1);
        assert_eq!(getter.dynamic_pins[0].data_type, PinType::Integer);
        assert_eq!(getter.dynamic_pins[0].direction, PinDirection::Output);
        assert_eq!(setter.pins.len(), 4);
        let value_index = setter
            .dynamic_pins
            .iter()
            .position(|pin| pin.id.as_ref() == "value")
            .unwrap();
        assert_eq!(setter.dynamic_pins[value_index].data_type, PinType::Integer);
        assert_eq!(
            setter.dynamic_pins[value_index].direction,
            PinDirection::Input
        );

        let wire = edit(
            &with_nodes,
            asset,
            "blueprint.pin_connect",
            pin_semantic_ref(asset.into_raw(), graph_target, getter.id, getter.pins[0]),
            [(
                "blueprint.target_pin",
                SemanticValue::Reference(Box::new(pin_semantic_ref(
                    asset.into_raw(),
                    graph_target,
                    setter.id,
                    setter.pins[value_index],
                ))),
            )],
        );
        accept(&session, &with_nodes, wire, 4, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        let wired_document = decode_program(&wired.working.encode()).unwrap();
        let connections = &wired_document
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .connections;
        assert!(connections.iter().any(|edge| {
            edge.from_node == getter.id
                && edge.from_pin == getter.pins[0]
                && edge.to_node == setter.id
                && edge.to_pin == setter.pins[value_index]
        }));
        let deletion = edit(
            &wired,
            asset,
            "behavior.variable_delete",
            variable.clone(),
            [],
        );
        assert!(
            session
                .execute_document_command(wired.baseline, deletion)
                .await
                .is_err()
        );
        accept(&session, &wired, ProjectCommand::Undo, 3, 1).await;
        let without_wire = session.current_open_document(asset).unwrap();
        assert_eq!(without_wire.working.encode(), with_nodes.working.encode());
        accept(&session, &without_wire, ProjectCommand::Undo, 2, 2).await;
        let without_setter = session.current_open_document(asset).unwrap();
        assert_eq!(
            without_setter.working.encode(),
            with_getter.working.encode()
        );
        accept(&session, &without_setter, ProjectCommand::Redo, 3, 1).await;
        let restored_setter = session.current_open_document(asset).unwrap();
        assert_eq!(
            restored_setter.working.encode(),
            with_nodes.working.encode()
        );
        accept(&session, &restored_setter, ProjectCommand::Redo, 4, 0).await;
        let restored_wire = session.current_open_document(asset).unwrap();
        assert_eq!(restored_wire.working.encode(), wired.working.encode());
        let saved = session
            .save_document_project(restored_wire.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        drop(session);
        drop(store);

        let reopened = provider(&location)
            .open_document_project(locator(&location), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let saved_document = reopened.open_saved_document(asset).await.unwrap();
        assert_eq!(saved_document.working.encode(), wired.working.encode());
        let current = reopened.open_document(asset).await.unwrap();
        assert_eq!(current.working.encode(), wired.working.encode());
        assert_eq!(
            reopened
                .document_history(current.baseline)
                .unwrap()
                .undo_len,
            0
        );
        drop(reopened);
        std::fs::remove_dir_all(location).unwrap();
    });
}

#[test]
fn standalone_graph_locals_preserve_scope_bindings_history_and_saved_document() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let artifacts = Path::new("/Volumes/App/codex");
        let root = if artifacts.is_dir() {
            artifacts.join("blueprint-variable-viewer/tree-grid/integration")
        } else {
            std::env::temp_dir()
        };
        let location = root.join(format!("standalone-locals-{asset}"));
        std::fs::create_dir_all(&location).unwrap();

        let mut behavior = behavior::deterministic_initial_behavior(asset.into_raw());
        let definition = behavior.definition.id;
        let graph = behavior.definition.graphs[0].id;
        let other_graph = SystemIdGenerator.generate();
        let other_local = SystemIdGenerator.generate();
        let other_body = GraphDefinition {
            id: other_graph,
            name: "Other graph".into(),
            locals: vec![LocalVariableDeclaration {
                id: other_local,
                name: "Scratch".into(),
                data_type: PinType::Boolean,
                default: AuthorValue::Boolean(false),
            }],
            data: GraphData::default(),
        };
        behavior.definition.graphs.push(other_body.clone());
        let program = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
            graph,
        );
        let store = provider(&location);
        let session = ProjectLifecycleCommands::trusted_local(&store)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Locals".into(),
                    locator: Some(locator(&location)),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Locals.bp").unwrap(),
                        display_name: "Locals".into(),
                        tags: Default::default(),
                        message: "standalone graph locals fixture".into(),
                        bytes: encode_program(&program).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let graph_target = GraphTarget::Definition { definition, graph };
        let graph_ref = graph_semantic_ref(asset.into_raw(), graph_target);
        let other_ref =
            local_authoring::local_ref(asset.into_raw(), definition, other_graph, other_local);
        let create = |snapshot: &ProjectDocumentSnapshot, label| {
            edit(
                snapshot,
                asset,
                "behavior.local_create",
                graph_ref.clone(),
                [
                    ("behavior.name", text(label)),
                    ("behavior.type", text("integer")),
                    (
                        "behavior.value",
                        behavior::author_value_semantic(&AuthorValue::Integer(7)),
                    ),
                ],
            )
        };
        let cancelled = session
            .prepare_document_command(
                initial.baseline,
                SystemIdGenerator.generate(),
                create(&initial, "Cancelled"),
            )
            .await
            .unwrap();
        assert_eq!(cancelled.preview().affected_assets, vec![asset]);
        drop(cancelled);
        assert_eq!(
            session.current_open_document(asset).unwrap().baseline,
            initial.baseline
        );
        assert_eq!(
            session.document_history(initial.baseline).unwrap().undo_len,
            0
        );
        let creation = accept(&session, &initial, create(&initial, "Scratch"), 1, 0).await;
        let created = session.current_open_document(asset).unwrap();
        let snapshot = session
            .query_document(created.baseline, ProjectDomainQuery::new(asset))
            .await
            .unwrap()
            .snapshot;
        assert!(snapshot.nodes.iter().any(|node| {
            node.reference == graph_ref
                && node
                    .affordances
                    .iter()
                    .any(|operation| operation.operation.as_str() == "behavior.local_create")
        }));
        let local = snapshot
            .nodes
            .iter()
            .find(|node| node.kind.as_str() == "blueprint.local" && node.reference != other_ref)
            .unwrap();
        let reference = local.reference.clone();
        assert_eq!(local.label, "Scratch");
        assert!(
            local
                .relations
                .iter()
                .any(|relation| relation.target == graph_ref)
        );
        for operation in ["behavior.local_set", "behavior.local_delete"] {
            assert!(
                local
                    .affordances
                    .iter()
                    .any(|action| action.operation.as_str() == operation)
            );
        }
        let changes = semantic_changes(&creation, asset);
        assert!(changes.iter().any(|change| matches!(change, SemanticChange::NodeAdded { node } if node.reference == reference)));
        assert!(changes.iter().any(|change| matches!(change, SemanticChange::PropertyChanged { target, property, .. } if *target == reference && property.as_str() == "behavior.local_order_anchor")));

        let bind = |snapshot: &ProjectDocumentSnapshot, kind, target| {
            edit(
                snapshot,
                asset,
                "blueprint.node_create",
                graph_ref.clone(),
                [
                    ("blueprint.node_kind", text(kind)),
                    (
                        "blueprint.variable",
                        SemanticValue::Reference(Box::new(target)),
                    ),
                ],
            )
        };
        assert!(
            session
                .execute_document_command(
                    created.baseline,
                    bind(&created, "blueprint.program.get_local", other_ref)
                )
                .await
                .is_err()
        );
        accept(
            &session,
            &created,
            bind(&created, "blueprint.program.get_local", reference.clone()),
            2,
            0,
        )
        .await;
        let with_getter = session.current_open_document(asset).unwrap();
        accept(
            &session,
            &with_getter,
            bind(
                &with_getter,
                "blueprint.program.set_local",
                reference.clone(),
            ),
            3,
            0,
        )
        .await;
        let with_nodes = session.current_open_document(asset).unwrap();
        let encoded = decode_program(&with_nodes.working.encode()).unwrap();
        let body = &encoded.attachment.inline_definition().unwrap().graphs[0];
        let declaration = &body.locals[0];
        assert_eq!(declaration.default, AuthorValue::Integer(7));
        assert_eq!(
            reference,
            local_authoring::local_ref(asset.into_raw(), definition, graph, declaration.id)
        );
        let getter = body
            .data
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::GetLocal)
            .unwrap();
        let setter = body
            .data
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::SetLocal)
            .unwrap();
        let setter_value = setter
            .dynamic_pins
            .iter()
            .position(|pin| pin.id.as_ref() == "value")
            .unwrap();
        for node in [getter, setter] {
            assert_eq!(node.property, NodeProperty::Local(Some(declaration.id)));
        }
        let connect = edit(
            &with_nodes,
            asset,
            "blueprint.pin_connect",
            pin_semantic_ref(asset.into_raw(), graph_target, getter.id, getter.pins[0]),
            [(
                "blueprint.target_pin",
                SemanticValue::Reference(Box::new(pin_semantic_ref(
                    asset.into_raw(),
                    graph_target,
                    setter.id,
                    setter.pins[setter_value],
                ))),
            )],
        );
        accept(&session, &with_nodes, connect, 4, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        let set = |snapshot: &ProjectDocumentSnapshot| {
            edit(
                snapshot,
                asset,
                "behavior.local_set",
                reference.clone(),
                [
                    ("behavior.name", text("Step")),
                    ("behavior.type", text("number")),
                ],
            )
        };
        let retype = accept(&session, &wired, set(&wired), 5, 0).await;
        let retyped = session.current_open_document(asset).unwrap();
        let current = decode_program(&retyped.working.encode()).unwrap();
        let graphs = &current.attachment.inline_definition().unwrap().graphs;
        assert_eq!(graphs[1], other_body);
        assert_eq!(graphs[0].locals[0].id, declaration.id);
        assert_eq!(graphs[0].locals[0].name, "Step");
        assert_eq!(graphs[0].locals[0].default, AuthorValue::Number(7.));
        assert!(graphs[0].data.connections.iter().any(
            |edge| edge.from_pin == getter.pins[0] && edge.to_pin == setter.pins[setter_value]
        ));
        for (old, value) in [(getter, 0), (setter, setter_value)] {
            let updated = graphs[0]
                .data
                .nodes
                .iter()
                .find(|node| node.id == old.id)
                .unwrap();
            assert_eq!(old.pins, updated.pins);
            assert_eq!(updated.dynamic_pins[value].data_type, PinType::Number);
            let target = node_semantic_ref(asset.into_raw(), graph_target, old.id);
            assert!(semantic_changes(&retype, asset).iter().any(|change| matches!(change, SemanticChange::PropertyChanged { target: node, property, .. } if *node == target && property.as_str() == "behavior.node_record")));
        }
        let noop = session
            .prepare_document_command(
                retyped.baseline,
                SystemIdGenerator.generate(),
                set(&retyped),
            )
            .await
            .unwrap();
        assert!(noop.is_verified_domain_noop());
        drop(noop);
        let delete = |snapshot: &ProjectDocumentSnapshot, target| {
            edit(snapshot, asset, "behavior.local_delete", target, [])
        };
        assert!(
            session
                .execute_document_command(retyped.baseline, delete(&retyped, reference.clone()))
                .await
                .is_err()
        );
        assert_eq!(
            session.current_open_document(asset).unwrap().baseline,
            retyped.baseline
        );
        accept(&session, &retyped, ProjectCommand::Undo, 4, 1).await;
        let undone = session.current_open_document(asset).unwrap();
        assert_eq!(undone.working.encode(), wired.working.encode());
        accept(&session, &undone, ProjectCommand::Redo, 5, 0).await;
        let redone = session.current_open_document(asset).unwrap();
        assert_eq!(redone.working.encode(), retyped.working.encode());

        let saved = session
            .save_document_project(redone.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        let after_save = session.current_open_document(asset).unwrap();
        let unrelated_local =
            local_authoring::local_ref(asset.into_raw(), definition, other_graph, other_local);
        let deletion = accept(
            &session,
            &after_save,
            delete(&after_save, unrelated_local.clone()),
            6,
            0,
        )
        .await;
        assert!(semantic_changes(&deletion, asset).iter().any(|change| matches!(change, SemanticChange::NodeRemoved { target } if *target == unrelated_local)));
        let recovery = session.current_open_document(asset).unwrap();
        drop(session);
        drop(store);
        let reopened = provider(&location)
            .open_document_project(locator(&location), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let saved_document = reopened.open_saved_document(asset).await.unwrap();
        assert_eq!(saved_document.working.encode(), redone.working.encode());
        let saved_view = reopened
            .query_document(saved_document.baseline, ProjectDomainQuery::new(asset))
            .await
            .unwrap();
        assert!(saved_view.read_only);
        assert!(
            reopened
                .execute_document_command(saved_document.baseline, set(&saved_document))
                .await
                .is_err()
        );
        let current = reopened.open_document(asset).await.unwrap();
        assert!(current.dirty);
        assert_eq!(current.working.encode(), recovery.working.encode());
        assert_eq!(
            reopened
                .document_history(current.baseline)
                .unwrap()
                .undo_len,
            0
        );
        drop(reopened);
        std::fs::remove_dir_all(location).unwrap();
    });
}

#[test]
#[ignore = "subprocess entry used by the standalone variable integration test"]
fn standalone_variable_cold_open_child() {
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

#[test]
fn connected_creation_and_promotion_are_atomic_and_survive_reopen() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let location = std::env::temp_dir().join(format!("blueprint-connected-create-{asset}"));
        std::fs::create_dir_all(&location).unwrap();
        let behavior = behavior::deterministic_initial_behavior(asset.into_raw());
        let graph = behavior.definition.graphs[0].id;
        let document = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
            graph,
        );
        let store = provider(&location);
        let session = ProjectLifecycleCommands::trusted_local(&store)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Variables".into(),
                    locator: Some(locator(&location)),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Variables.bp").unwrap(),
                        display_name: "Variables".into(),
                        tags: Default::default(),
                        message: "variable access fixture".into(),
                        bytes: encode_program(&document).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let document = decode_program(&initial.working.encode()).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        let graph = document.main_graph;
        let graph_target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let command = |snapshot: &ProjectDocumentSnapshot, kind| {
            let current = decode_program(&snapshot.working.encode()).unwrap();
            let data = current
                .attachment
                .inline_definition()
                .unwrap()
                .graph(graph)
                .unwrap();
            let editor = BlueprintEditor::from_graph_data(data).unwrap();
            let plan = BlueprintAuthorPlan::from_kind_for_graph(asset, graph_target, &editor, kind)
                .unwrap()
                .unwrap();
            let mut command = edit(snapshot, asset, &plan.operation, plan.target, []);
            let ProjectCommand::ApplySemanticAction { request, .. } = &mut command else {
                unreachable!()
            };
            request.arguments = plan.arguments;
            command
        };
        let add = command(
            &initial,
            BlueprintEditKind::Create {
                template: NodeTemplate::Add,
                position: math::Vec2::ZERO,
            },
        );
        accept(&session, &initial, add, 1, 0).await;
        let first = session.current_open_document(asset).unwrap();
        let doc = decode_program(&first.working.encode()).unwrap();
        let data = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap();
        let add = data.nodes.last().unwrap();
        let create =
            |index: usize, template, value: Option<&str>| BlueprintEditKind::CreateConnected {
                template,
                node: add.id,
                pin: add.pins[index],
                position: math::Vec2::new(-280., 100. * index as f32),
                binding: value.map_or(ConnectedBinding::FirstCompatible, |s| {
                    ConnectedBinding::Literal(s.to_owned())
                }),
            };
        for invalid in [
            create(0, NodeTemplate::Float, Some("NaN")),
            create(0, NodeTemplate::Boolean, None),
        ] {
            assert!(
                session
                    .execute_document_command(first.baseline, command(&first, invalid))
                    .await
                    .is_err()
            );
        }
        accept(
            &session,
            &first,
            command(&first, create(0, NodeTemplate::Float, Some("24.5"))),
            2,
            0,
        )
        .await;
        let second = session.current_open_document(asset).unwrap();
        let doc = decode_program(&second.working.encode()).unwrap();
        let literal = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .nodes
            .last()
            .unwrap();
        assert_eq!(literal.property, NodeProperty::Float(24.5));
        let duplicate = command(&second, create(0, NodeTemplate::Float, Some("4")));
        assert!(
            session
                .execute_document_command(second.baseline, duplicate)
                .await
                .is_err()
        );
        let receipt = accept(
            &session,
            &second,
            command(&second, create(1, NodeTemplate::GetVariable, None)),
            3,
            0,
        )
        .await;
        assert!(semantic_changes(&receipt,asset).iter().any(|change| matches!(change, SemanticChange::NodeAdded { node } if node.reference.kind.as_str()=="blueprint.variable")));
        let third = session.current_open_document(asset).unwrap();
        accept(&session, &third, ProjectCommand::Undo, 2, 1).await;
        let undone = session.current_open_document(asset).unwrap();
        assert_eq!(undone.working.encode(), second.working.encode());
        accept(&session, &undone, ProjectCommand::Redo, 3, 0).await;
        let redone = session.current_open_document(asset).unwrap();
        assert_eq!(redone.working.encode(), third.working.encode());
        accept(
            &session,
            &redone,
            command(&redone, create(2, NodeTemplate::SetVariable, None)),
            4,
            0,
        )
        .await;
        let wired = session.current_open_document(asset).unwrap();
        let doc = decode_program(&wired.working.encode()).unwrap();
        let after = doc.attachment.inline_definition().unwrap();
        assert_eq!(after.variables.len(), definition.variables.len() + 2);
        let result = after.graph(graph).unwrap();
        assert_eq!(result.connections.len(), data.connections.len() + 3);
        assert_eq!(result.nodes.len(), data.nodes.len() + 3);
        assert_eq!(
            result.nodes.last().unwrap().property,
            NodeProperty::Variable(Some(after.variables.last().unwrap().id))
        );
        let print = |key: &str| {
            command(
                &wired,
                BlueprintEditKind::CreateConnected {
                    template: NodeTemplate::PrintString,
                    node: add.id,
                    pin: add.pins[2],
                    position: math::Vec2::new(300., 0.),
                    binding: ConnectedBinding::Pin(key.into()),
                },
            )
        };
        for key in ["missing", "exec", "then"] {
            assert!(
                session
                    .execute_document_command(wired.baseline, print(key))
                    .await
                    .is_err()
            );
        }
        accept(&session, &wired, print("duration"), 5, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        let doc = decode_program(&wired.working.encode()).unwrap();
        let data = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap();
        let target = data.nodes.last().unwrap();
        let edge = data.connections.last().unwrap();
        assert_eq!(edge.to_node, target.id);
        assert_eq!(
            target
                .pin(target.pin_index(edge.to_pin).unwrap())
                .unwrap()
                .id,
            "duration"
        );
        let variable = after.variables.last().unwrap().id;
        let reuse = command(
            &wired,
            BlueprintEditKind::CreateConnected {
                template: NodeTemplate::SetVariable,
                node: add.id,
                pin: add.pins[2],
                position: math::Vec2::new(520., 100.),
                binding: ConnectedBinding::Variable(behavior::member_ref(
                    asset.into_raw(),
                    after.id,
                    "variables",
                    variable,
                )),
            },
        );
        accept(&session, &wired, reuse, 6, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        let doc = decode_program(&wired.working.encode()).unwrap();
        let final_definition = doc.attachment.inline_definition().unwrap();
        assert_eq!(final_definition.variables, after.variables);
        let final_graph = final_definition.graph(graph).unwrap();
        let new_node = final_graph.nodes.last().unwrap();
        assert_eq!(new_node.property, NodeProperty::Variable(Some(variable)));
        assert_eq!(final_graph.connections.last().unwrap().to_node, new_node.id);
        // Replacing an occupied input with a bound variable creates one node,
        // removes exactly the displaced edge, and keeps the same declaration.
        let bound = BlueprintEditKind::CreateConnected {
            template: NodeTemplate::GetVariable,
            node: add.id,
            pin: add.pins[0],
            position: math::Vec2::new(-230., -120.),
            binding: ConnectedBinding::Variable(behavior::member_ref(
                asset.into_raw(),
                after.id,
                "variables",
                variable,
            )),
        };
        let receipt = accept(&session, &wired, command(&wired, bound), 7, 0).await;
        let wire_counts = |receipt: &ProjectDocumentCommandReceipt| {
            let changes = semantic_changes(receipt, asset);
            (changes.iter().filter(|c|matches!(c,SemanticChange::RelationRemoved {relation} if relation.kind.as_str()=="blueprint.connected_to")).count(),
             changes.iter().filter(|c|matches!(c,SemanticChange::RelationAdded {relation} if relation.kind.as_str()=="blueprint.connected_to")).count())
        };
        assert_eq!(wire_counts(&receipt), (1, 1));
        let replaced = session.current_open_document(asset).unwrap();
        let doc = decode_program(&replaced.working.encode()).unwrap();
        let graph_data = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap();
        assert_eq!(graph_data.connections.len(), final_graph.connections.len());
        let getter = graph_data.nodes.last().unwrap();
        assert_eq!(getter.property, NodeProperty::Variable(Some(variable)));
        accept(&session, &replaced, ProjectCommand::Undo, 6, 1).await;
        let undone = session.current_open_document(asset).unwrap();
        assert_eq!(undone.working.encode(), wired.working.encode());
        accept(&session, &undone, ProjectCommand::Redo, 7, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        assert_eq!(wired.working.encode(), replaced.working.encode());

        use blueprint_editor::author_commands::WireChange;
        let transfer = |index: usize| BlueprintEditKind::Rewire {
            from: (getter.id, getter.pins[0]),
            to: (add.id, add.pins[index]),
            change: WireChange::Transfer {
                previous: (add.id, add.pins[0]),
            },
        };
        // The second step fails after candidate disconnection. Nothing is published.
        assert!(
            session
                .execute_document_command(wired.baseline, command(&wired, transfer(2)))
                .await
                .is_err()
        );
        assert_eq!(
            session
                .current_open_document(asset)
                .unwrap()
                .working
                .encode(),
            wired.working.encode()
        );
        let receipt = accept(&session, &wired, command(&wired, transfer(1)), 8, 0).await;
        assert_eq!(wire_counts(&receipt), (2, 1));
        let moved = session.current_open_document(asset).unwrap();
        accept(&session, &moved, ProjectCommand::Undo, 7, 1).await;
        let undone = session.current_open_document(asset).unwrap();
        assert_eq!(undone.working.encode(), wired.working.encode());
        accept(&session, &undone, ProjectCommand::Redo, 8, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        assert_eq!(wired.working.encode(), moved.working.encode());
        let insert = command(
            &wired,
            BlueprintEditKind::Create {
                template: NodeTemplate::Add,
                position: math::Vec2::new(0., 300.),
            },
        );
        accept(&session, &wired, insert, 9, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        let doc = decode_program(&wired.working.encode()).unwrap();
        let data = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap();
        let inserted = data.nodes.last().unwrap();
        let split = BlueprintEditKind::Rewire {
            from: (getter.id, getter.pins[0]),
            to: (add.id, add.pins[1]),
            change: WireChange::Insert {
                node: inserted.id,
                input: inserted.pins[0],
                output: inserted.pins[2],
                position: math::Vec2::new(-120., 65.),
            },
        };
        let receipt = accept(&session, &wired, command(&wired, split), 10, 0).await;
        assert_eq!(wire_counts(&receipt), (1, 2));
        let split = session.current_open_document(asset).unwrap();
        let doc = decode_program(&split.working.encode()).unwrap();
        let data = doc
            .attachment
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap();
        assert!(
            data.connections
                .iter()
                .any(|e| e.from_node == getter.id && e.to_node == inserted.id)
        );
        assert!(
            data.connections
                .iter()
                .any(|e| e.from_node == inserted.id && e.to_node == add.id)
        );
        assert_eq!(data.presentation.nodes[&inserted.id].position, [-120., 65.]);
        accept(&session, &split, ProjectCommand::Undo, 9, 1).await;
        let undone = session.current_open_document(asset).unwrap();
        assert_eq!(undone.working.encode(), wired.working.encode());
        accept(&session, &undone, ProjectCommand::Redo, 10, 0).await;
        let wired = session.current_open_document(asset).unwrap();
        assert_eq!(wired.working.encode(), split.working.encode());
        session
            .save_document_project(wired.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        drop(session);
        drop(store);
        let reopened = provider(&location)
            .open_document_project(locator(&location), ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(
            reopened
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            wired.working.encode()
        );
        drop(reopened);
        std::fs::remove_dir_all(location).unwrap();
    });
}
