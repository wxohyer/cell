//! Actual native Provider: semantic request identity is not a persistent birth identity.
use super::*;
use std::collections::BTreeSet;
fn next_revision(command: &mut ProjectCommand, s: &ProjectSessionHandle, asset: AssetId) {
    let ProjectCommand::ApplySemanticAction { request, .. } = command else {
        unreachable!()
    };
    request.expected_revision = Some(lease(s, asset).author_revision());
}
#[test]
fn new_project_cid_after_undo_reusing_semantic_request_never_reuses_ui_or_blueprint_births() {
    pollster::block_on(async {
        let run = directory("request-id-is-not-birth");
        let (_provider, s, asset) = create(&run, Arc::new(UiProjectAdapter::new())).await;
        let (before_bytes, before) = author(&s, asset).await;
        let mut command = semantic(
            &s,
            asset,
            crate::widget_ref(asset, before.root),
            "ui.widget_create",
            vec![
                ("ui.widget_kind", SemanticValue::Text("Label".into())),
                (
                    "ui.name",
                    SemanticValue::Text("Same request fresh birth".into()),
                ),
            ],
        );
        println!(
            "birth_scope_step=first_create operation={:?} cursor={:?}",
            match &command {
                ProjectCommand::ApplySemanticAction { request, .. } => request.operation.as_str(),
                _ => "unexpected",
            },
            s.edit_cursor().unwrap()
        );
        let first = execute(&s, command.clone()).await;
        let (_, after) = author(&s, asset).await;
        let one = *after
            .nodes
            .keys()
            .find(|id| !before.nodes.contains_key(id))
            .unwrap();
        println!(
            "birth_scope_step=Undo cursor={:?}",
            s.edit_cursor().unwrap()
        );
        execute(&s, ProjectCommand::Undo).await;
        assert_eq!(author(&s, asset).await.0, before_bytes);
        let original_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => request.request_id,
            _ => unreachable!(),
        };
        next_revision(&mut command, &s, asset);
        assert!(
            matches!(&command,ProjectCommand::ApplySemanticAction{request,..} if request.request_id==original_request)
        );
        let second = execute(&s, command).await;
        assert_ne!(first.command_id, second.command_id);
        let ui_command_ids = [first.command_id, second.command_id];
        let ui_request_id = original_request;
        let (_, fresh) = author(&s, asset).await;
        let two = *fresh
            .nodes
            .keys()
            .find(|id| !before.nodes.contains_key(id))
            .unwrap();
        assert_ne!(
            one, two,
            "same request ID with a new original Project CID cannot reuse the undone birth"
        );

        action(
            &s,
            asset,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.ensure",
            vec![],
        )
        .await;
        let (before_bytes, before) = author(&s, asset).await;
        let definition = before
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap();
        let graph = definition.main_event_graph.unwrap();
        let target = blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let known: BTreeSet<_> = definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        let mut command = semantic(
            &s,
            asset,
            blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
            "blueprint.node_create",
            vec![
                (
                    "blueprint.node_kind",
                    SemanticValue::Text(
                        blueprint_editor::BlueprintNodeRegistry::new()
                            .definition(blueprint_definition::NodeTemplate::FormatText)
                            .kind
                            .to_string(),
                    ),
                ),
                ("blueprint.position_x", SemanticValue::Number(80.)),
                ("blueprint.position_y", SemanticValue::Number(120.)),
            ],
        );
        println!(
            "birth_scope_step=first_create operation={:?} cursor={:?}",
            match &command {
                ProjectCommand::ApplySemanticAction { request, .. } => request.operation.as_str(),
                _ => "unexpected",
            },
            s.edit_cursor().unwrap()
        );
        let first = execute(&s, command.clone()).await;
        let (_, after) = author(&s, asset).await;
        let node = after
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| !known.contains(&n.id))
            .unwrap();
        let id = node.id;
        let pins: BTreeSet<_> = node.pins.iter().copied().collect();
        assert!(!pins.is_empty());
        println!(
            "birth_scope_step=Undo cursor={:?}",
            s.edit_cursor().unwrap()
        );
        execute(&s, ProjectCommand::Undo).await;
        assert_eq!(author(&s, asset).await.0, before_bytes);
        let original_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => request.request_id,
            _ => unreachable!(),
        };
        next_revision(&mut command, &s, asset);
        assert!(
            matches!(&command,ProjectCommand::ApplySemanticAction{request,..} if request.request_id==original_request)
        );
        println!(
            "birth_scope_step=second_blueprint_create cursor={:?}",
            s.edit_cursor().unwrap()
        );
        let expected = s.edit_cursor().unwrap();
        let expected_history = s.history_state().unwrap();
        let revision = s.current_project_revision().unwrap();
        let cid = SystemIdGenerator.generate();
        let second = s
            .accept_session_edit(
                cid,
                command,
                "Reference regression".into(),
                revision,
                expected,
            )
            .await
            .unwrap();
        assert_ne!(first.command_id, second.command_id);
        let fresh_birth = match second.status {
            ProjectSessionEditStatus::AcceptedInSession => {
                assert_eq!(second.from, expected);
                assert_eq!(second.to.seq, expected.seq + 1);
                let (_, after) = author(&s, asset).await;
                let node = after
                    .attachment
                    .as_ref()
                    .unwrap()
                    .inline_definition()
                    .unwrap()
                    .graph(graph)
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|n| !known.contains(&n.id))
                    .unwrap();
                assert_ne!(node.id, id);
                assert_eq!(node.pins.len(), pins.len());
                assert!(
                    node.pins.iter().all(|pin| !pins.contains(pin)),
                    "accepted birth may not reuse any old Node/Pin identity"
                );
                Some((node.id, node.pins.clone()))
            }
            ProjectSessionEditStatus::Rejected => {
                assert!(
                    second
                        .diagnostics
                        .iter()
                        .any(|d| d.code == ProjectErrorCode::InvalidRequest
                            && d.message == "create request identity already known"),
                    "only the existing exact known-identity contract is an allowed rejection: {:?}",
                    second.diagnostics
                );
                assert_eq!(s.edit_cursor().unwrap(), expected);
                assert_eq!(s.history_state().unwrap(), expected_history);
                assert_eq!(s.current_project_revision().unwrap(), revision);
                assert_eq!(author(&s, asset).await.0, before_bytes);
                None
            }
            _ => panic!(
                "new CID is neither a fresh accepted birth nor the exact atomic known-identity rejection: {:?}",
                second.status
            ),
        };
        let evidence = serde_json::json!({"project":s.manifest().project_id,"asset":asset,"native_pid":std::process::id(),"ui":{"semantic_request_id":ui_request_id,"project_command_ids":ui_command_ids,"undone_node":one,"fresh_node":two},"blueprint":{"semantic_request_id":original_request,"project_command_ids":[first.command_id,second.command_id],"undone_node":id,"undone_pins":pins,"new_birth":fresh_birth,"second_status":second.status},"cursor":s.edit_cursor().unwrap(),"history":s.history_state().unwrap(),"scope":"Actual Provider new birth after Undo; no claim of durable retired ID enumeration"});
        std::fs::write(
            run.join("birth-scope-result.json"),
            serde_json::to_vec_pretty(&evidence).unwrap(),
        )
        .unwrap();
        println!(
            "birth_scope_evidence={}",
            run.join("birth-scope-result.json").display()
        );
        s.flush_session_recovery().await.unwrap();
    });
}
