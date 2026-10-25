use super::*;

#[test]
fn whole_group_move_undo_redo_keeps_card_and_nodes_in_one_sparse_delta() {
    pollster::block_on(async {
        let (mut session, principal, asset, document, full_calls) = fixture(2048).await;
        let definition = document.attachment.inline_definition().unwrap();
        let graph = &definition.graphs[0];
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: graph.id,
        };
        let members = vec![graph.data.nodes[0].id, graph.data.nodes[1].id];
        let id = cell_id::SystemIdGenerator.generate();
        let group = CollapsedGroup {
            id,
            title: "pair".into(),
            members: members.clone(),
            parent: None,
            position: [50., 60.],
            size: [240., 100.],
        };
        let request = SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), target),
            operation: organization::ORGANIZATION_OPERATION.parse().unwrap(),
            arguments: BTreeMap::from([(
                organization::ORGANIZATION_ARGUMENT.parse().unwrap(),
                organization::OrganizationOperation::Collapse {
                    group: group.clone(),
                }
                .to_semantic_value()
                .unwrap(),
            )]),
            expected_revision: Some(session.state().working_copies[&asset].revision),
            dry_run: false,
        };
        accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await;
        let request = action(
            asset,
            &document,
            0,
            session.state().working_copies[&asset].revision,
            17.,
        );
        accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await;
        let before =
            project_working_graph(&session.state().working_copies[&asset].bytes, target).unwrap();
        let before_positions: Vec<_> = members
            .iter()
            .map(|id| before.node_presentation(*id).unwrap().position)
            .collect();
        reset_counts();
        full_calls.store(0, Ordering::SeqCst);
        session.storage().reads.store(0, Ordering::SeqCst);
        let request = SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), target),
            operation: "blueprint.nodes_move".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(
                        members
                            .iter()
                            .map(|id| {
                                SemanticValue::Reference(Box::new(node_semantic_ref(
                                    asset.into_raw(),
                                    target,
                                    *id,
                                )))
                            })
                            .collect(),
                    ),
                ),
                (
                    "blueprint.positions".parse().unwrap(),
                    SemanticValue::List(
                        before_positions
                            .iter()
                            .map(|position| {
                                SemanticValue::List(vec![
                                    SemanticValue::Number(f64::from(position[0] + 25.)),
                                    SemanticValue::Number(f64::from(position[1] + 40.)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
            expected_revision: Some(session.state().working_copies[&asset].revision),
            dry_run: false,
        };
        let moved = accept(
            &mut session,
            &principal,
            ProjectCommand::ApplySemanticAction { asset, request },
        )
        .await;
        assert!(moved.changes.iter().any(|change| matches!(change,
            ProjectChange::Semantic { diff, .. } if diff.changes.iter().any(|change| matches!(change,
                SemanticChange::PropertyChanged { property, .. } if property.as_str() == "behavior.group_presentation")))));
        let current =
            project_working_graph(&session.state().working_copies[&asset].bytes, target).unwrap();
        assert_eq!(current.group(id).unwrap().position, [75., 100.]);
        assert_eq!(
            before.group(id).unwrap().position,
            [50., 60.],
            "old immutable lease must not change"
        );
        assert!(
            !session.state().working_copies[&asset]
                .bytes
                .is_materialized()
        );
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        let undone =
            project_working_graph(&session.state().working_copies[&asset].bytes, target).unwrap();
        assert_eq!(undone.group(id), Some(&group));
        for (id, position) in members.iter().zip(&before_positions) {
            assert_eq!(undone.node_presentation(*id).unwrap().position, *position);
        }
        accept(&mut session, &principal, ProjectCommand::Redo).await;
        assert_eq!(
            project_working_graph(&session.state().working_copies[&asset].bytes, target)
                .unwrap()
                .group(id)
                .unwrap()
                .position,
            [75., 100.]
        );
        assert_eq!(
            counts(),
            (0, 0),
            "warm member moves/history must not decode or encode a document"
        );
        assert_eq!(
            full_calls.load(Ordering::SeqCst),
            0,
            "no full semantic snapshots"
        );
        assert_eq!(session.storage().reads.load(Ordering::SeqCst), 0);
        // Explicit materialization is allowed and must retain the same geometry.
        let encoded = session.state().working_copies[&asset].bytes.as_ref();
        let reopened = BlueprintProjectAdapter::new()
            .decode_graph(encoded, Some(target))
            .unwrap()
            .1;
        assert_eq!(reopened.presentation.groups[&id].position, [75., 100.]);
    });
}
