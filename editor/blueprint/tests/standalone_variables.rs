#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{
    AuthorValue, BehaviorAttachment, BlueprintProgramDocument, BlueprintProjectAdapter, GraphData,
    GraphDefinition, NodeData, NodeProperty, NodeTemplate, PinType, VariableDeclaration,
    author_signature, behavior, decode_program, encode_program,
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
