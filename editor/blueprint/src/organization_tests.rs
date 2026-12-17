use super::*;
use crate::{NodeData, NodeTemplate};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fixture() -> (GraphData, Vec<NodeId>, PresentationId) {
    let mut ids = SequenceIdGenerator::new(781);
    let mut graph = GraphData::default();
    let nodes: Vec<_> = (0..3).map(|_| ids.generate::<NodeId>()).collect();
    for (i, id) in nodes.iter().enumerate() {
        graph.nodes.push(NodeData::new(*id, NodeTemplate::Float));
        graph.presentation.nodes.insert(
            *id,
            NodePresentation {
                position: [i as f32 * 300., i as f32 * 50.],
                size: [100., 100.],
            },
        );
    }
    (graph, nodes, ids.generate())
}
#[test]
fn align_and_distribute_touch_only_geometry_and_keep_endpoints() {
    let (mut graph, nodes, _) = fixture();
    let logic = graph.nodes.clone();
    let next = reduce_organization(
        &graph,
        &OrganizationOperation::Align {
            nodes: nodes.clone(),
            alignment: Alignment::Bottom,
        },
    )
    .unwrap();
    assert!(next.nodes.values().all(|n| n.position[1] == 100.));
    graph
        .presentation
        .nodes
        .get_mut(&nodes[1])
        .unwrap()
        .position[0] = 200.;
    let next = reduce_organization(
        &graph,
        &OrganizationOperation::Distribute {
            nodes: nodes.clone(),
            axis: OrganizationAxis::Horizontal,
        },
    )
    .unwrap();
    assert_eq!(next.nodes[&nodes[1]].position[0], 300.);
    assert_eq!(next.nodes[&nodes[0]], graph.presentation.nodes[&nodes[0]]);
    assert_eq!(next.nodes[&nodes[2]], graph.presentation.nodes[&nodes[2]]);
    assert_eq!(graph.nodes, logic);
    assert!(graph.connections.is_empty());
}
#[test]
fn collapse_expand_preserve_real_nodes_and_nested_group_identity() {
    let (mut graph, nodes, id) = fixture();
    let group = CollapsedGroup {
        id,
        title: "inner".into(),
        members: nodes[..2].to_vec(),
        parent: None,
        position: [0., 0.],
        size: [240., 100.],
    };
    graph.presentation =
        reduce_organization(&graph, &OrganizationOperation::Collapse { group }).unwrap();
    let outer = new_presentation_id();
    let group = CollapsedGroup {
        id: outer,
        title: "outer".into(),
        members: nodes.clone(),
        parent: None,
        position: [0., 0.],
        size: [240., 100.],
    };
    graph.presentation =
        reduce_organization(&graph, &OrganizationOperation::Collapse { group }).unwrap();
    assert_eq!(graph.presentation.groups[&id].parent, Some(outer));
    graph.presentation =
        reduce_organization(&graph, &OrganizationOperation::Expand { id: outer }).unwrap();
    assert_eq!(graph.presentation.groups[&id].parent, None);
    assert_eq!(graph.nodes.len(), 3);
}
#[test]
fn invalid_selection_and_nonfinite_comment_are_atomic() {
    let (graph, nodes, id) = fixture();
    let before = graph.clone();
    assert!(
        reduce_organization(
            &graph,
            &OrganizationOperation::Align {
                nodes: vec![nodes[0], nodes[0]],
                alignment: Alignment::Left
            }
        )
        .is_err()
    );
    let comment = CommentBox {
        id,
        title: "note".into(),
        position: [f32::NAN, 0.],
        size: [100., 100.],
        color: [0.2, 0.3, 0.5, 1.],
        members: nodes,
    };
    assert!(reduce_organization(&graph, &OrganizationOperation::PutComment { comment }).is_err());
    assert_eq!(graph, before);
}
#[test]
fn operation_roundtrip_rejects_unknown_fields() {
    let (_, nodes, _) = fixture();
    let operation = OrganizationOperation::Align {
        nodes,
        alignment: Alignment::Top,
    };
    assert_eq!(
        OrganizationOperation::from_semantic_value(&operation.to_semantic_value().unwrap())
            .unwrap(),
        operation
    );
    assert!(
        OrganizationOperation::from_semantic_value(&cell_semantics::SemanticValue::Text(
            "{\"op\":\"expand\",\"extra\":true}".into()
        ))
        .is_err()
    );
}
#[test]
fn routes_require_actual_connections_and_reject_duplicates_atomically() {
    let mut editor = crate::BlueprintEditor::new();
    let from = editor.add_node(NodeTemplate::Float, math::Vec2::ZERO);
    let to = editor.add_node(NodeTemplate::Add, math::Vec2::new(300., 100.));
    editor.connect(from, 0, to, 0).unwrap();
    let mut graph = editor.to_graph_data().unwrap();
    let edge = graph.connections[0].clone();
    let route = WireRoute {
        id: new_presentation_id(),
        connection: edge.clone(),
        points: vec![[200., 200.]],
        name: Some("result".into()),
    };
    graph.presentation = reduce_organization(
        &graph,
        &OrganizationOperation::PutRoute {
            route: route.clone(),
        },
    )
    .unwrap();
    let original = graph.clone();
    let mut duplicate = route.clone();
    duplicate.id = new_presentation_id();
    assert!(
        reduce_organization(
            &graph,
            &OrganizationOperation::PutRoute { route: duplicate }
        )
        .is_err()
    );
    let mut missing = route;
    missing.connection.to_node = from;
    assert!(
        reduce_organization(&graph, &OrganizationOperation::PutRoute { route: missing }).is_err()
    );
    assert_eq!(graph, original);
    assert_eq!(graph.connections, vec![edge]);
}
#[test]
fn malformed_group_parent_and_partial_peer_overlap_are_atomic() {
    let (mut graph, nodes, id) = fixture();
    let group = CollapsedGroup {
        id,
        title: "first".into(),
        members: nodes[..2].to_vec(),
        parent: None,
        position: [0., 0.],
        size: [240., 100.],
    };
    graph.presentation =
        reduce_organization(&graph, &OrganizationOperation::Collapse { group }).unwrap();
    let before = graph.clone();
    let overlapping = CollapsedGroup {
        id: new_presentation_id(),
        title: "partial".into(),
        members: nodes[1..].to_vec(),
        parent: None,
        position: [0., 0.],
        size: [240., 100.],
    };
    assert!(
        reduce_organization(
            &graph,
            &OrganizationOperation::Collapse { group: overlapping }
        )
        .is_err()
    );
    let mut cyclic = graph.presentation.groups[&id].clone();
    cyclic.parent = Some(id);
    assert!(
        reduce_organization(&graph, &OrganizationOperation::Collapse { group: cyclic }).is_err()
    );
    assert_eq!(graph, before);
}
#[test]
fn owner_wrapper_updates_geometry_only_after_complete_validation() {
    let mut editor = crate::BlueprintEditor::new();
    let a = editor.add_node(NodeTemplate::Float, math::Vec2::new(40., 0.));
    let b = editor.add_node(NodeTemplate::Float, math::Vec2::new(400., 200.));
    let before = editor.to_graph_data().unwrap();
    assert!(
        apply_organization(
            &mut editor,
            &OrganizationOperation::Align {
                nodes: vec![a, a],
                alignment: Alignment::Left
            }
        )
        .is_err()
    );
    assert_eq!(editor.to_graph_data().unwrap(), before);
    apply_organization(
        &mut editor,
        &OrganizationOperation::Align {
            nodes: vec![a, b],
            alignment: Alignment::Left,
        },
    )
    .unwrap();
    assert_eq!(
        editor.node(a).unwrap().position.x,
        editor.node(b).unwrap().position.x
    );
    assert_eq!(editor.to_graph_data().unwrap().nodes, before.nodes);
}

#[test]
fn auto_arrange_is_deterministic_selection_scoped_and_logic_preserving() {
    let (graph, nodes, _) = fixture();
    let operation = OrganizationOperation::AutoArrange {
        nodes: vec![],
        axis: OrganizationAxis::Horizontal,
        spacing: [100., 60.],
    };
    let a = reduce_organization(&graph, &operation).unwrap();
    let b = reduce_organization(&graph, &operation).unwrap();
    assert_eq!(a, b);
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(
        a.nodes[&nodes[0]].position[0],
        a.nodes[&nodes[1]].position[0]
    );
    let selected = reduce_organization(
        &graph,
        &OrganizationOperation::AutoArrange {
            nodes: nodes[..2].to_vec(),
            axis: OrganizationAxis::Horizontal,
            spacing: [100., 60.],
        },
    )
    .unwrap();
    assert_eq!(
        selected.nodes[&nodes[2]],
        graph.presentation.nodes[&nodes[2]]
    );
}

#[test]
fn member_move_translates_nested_cards_and_keeps_real_connections() {
    let mut editor = crate::BlueprintEditor::new();
    let a = editor.add_node(NodeTemplate::Float, math::Vec2::new(40., 80.));
    let b = editor.add_node(NodeTemplate::Add, math::Vec2::new(420., 240.));
    editor.connect(a, 0, b, 0).unwrap();
    let id = new_presentation_id();
    apply_organization(
        &mut editor,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "unit".into(),
                members: vec![a, b],
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let before = editor.to_graph_data().unwrap();
    apply_member_move(
        &mut editor,
        &[
            (a, math::Vec2::new(70., 100.)),
            (b, math::Vec2::new(450., 260.)),
        ],
    )
    .unwrap();
    assert_eq!(editor.presentation.groups[&id].position, [70., 100.]);
    assert_eq!(editor.to_graph_data().unwrap().nodes, before.nodes);
    assert_eq!(
        editor.to_graph_data().unwrap().connections,
        before.connections
    );
}

#[test]
fn member_move_supports_omitted_presentation_rows() {
    for omit_member in [true, false] {
        let (mut graph, nodes, group) = fixture();
        graph.presentation.groups.insert(
            group,
            CollapsedGroup {
                id: group,
                title: "unit".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        );
        if omit_member {
            graph.presentation.nodes.remove(&nodes[0]);
        }
        graph.presentation.nodes.remove(&nodes[2]);
        let mut editor = crate::BlueprintEditor::from_graph_data(&graph).unwrap();
        assert_eq!(editor.to_graph_data().unwrap(), graph);

        apply_member_move(
            &mut editor,
            &[
                (nodes[0], math::Vec2::ZERO),
                (nodes[1], math::Vec2::new(300., 50.)),
                (nodes[2], math::Vec2::ZERO),
            ],
        )
        .unwrap();
        assert_eq!(editor.to_graph_data().unwrap(), graph);

        apply_member_move(
            &mut editor,
            &[
                (nodes[0], math::Vec2::new(30., 20.)),
                (nodes[1], math::Vec2::new(330., 70.)),
            ],
        )
        .unwrap();

        let after = editor.to_graph_data().unwrap();
        assert_eq!(after.presentation.groups[&group].position, [70., 100.]);
        for (index, position) in [[30., 20.], [330., 70.]].into_iter().enumerate() {
            let mut expected = graph.node_presentation(&graph.nodes[index]);
            expected.position = position;
            assert_eq!(after.presentation.nodes[&nodes[index]], expected);
        }
        assert!(!after.presentation.nodes.contains_key(&nodes[2]));
        assert_eq!(
            after.node_presentation(&after.nodes[2]),
            graph.node_presentation(&graph.nodes[2])
        );
        assert_eq!(after.nodes, graph.nodes);
        assert_eq!(after.connections, graph.connections);
    }
}

#[test]
fn comment_member_movement_is_explicit_and_atomic() {
    let (mut graph, nodes, id) = fixture();
    graph.presentation.comments.insert(
        id,
        CommentBox {
            id,
            title: "note".into(),
            position: [0., 0.],
            size: [300., 400.],
            color: [0.2, 0.4, 0.5, 0.2],
            members: vec![nodes[0]],
        },
    );
    let frame = reduce_organization(
        &graph,
        &OrganizationOperation::TranslateComment {
            id,
            delta: [30., 20.],
            move_members: false,
        },
    )
    .unwrap();
    assert_eq!(frame.nodes, graph.presentation.nodes);
    assert_eq!(frame.comments[&id].position, [30., 20.]);
    let members = reduce_organization(
        &graph,
        &OrganizationOperation::TranslateComment {
            id,
            delta: [30., 20.],
            move_members: true,
        },
    )
    .unwrap();
    assert_eq!(members.nodes[&nodes[0]].position, [30., 20.]);
    assert_eq!(
        members.nodes[&nodes[1]],
        graph.presentation.nodes[&nodes[1]]
    );
}

fn routed_comment() -> (GraphData, PresentationId, PresentationId) {
    let mut editor = crate::BlueprintEditor::new();
    let source = editor.add_node(NodeTemplate::Float, math::Vec2::new(-300., 0.));
    let a = editor.add_node(NodeTemplate::Add, math::Vec2::new(20., 0.));
    let b = editor.add_node(NodeTemplate::Add, math::Vec2::new(300., 0.));
    let sink = editor.add_node(NodeTemplate::Add, math::Vec2::new(600., 0.));
    editor.connect(source, 0, a, 0).unwrap();
    editor.connect(a, 2, b, 0).unwrap();
    editor.connect(b, 2, sink, 0).unwrap();
    let mut graph = editor.to_graph_data().unwrap();
    let id = new_presentation_id();
    graph.presentation.comments.insert(
        id,
        CommentBox {
            id,
            title: "pair".into(),
            position: [-10., -10.],
            size: [550., 200.],
            color: [0.2, 0.4, 0.5, 0.2],
            members: vec![a, b],
        },
    );
    let internal = new_presentation_id();
    for edge in &graph.connections {
        let id = if edge.from_node == a {
            internal
        } else {
            new_presentation_id()
        };
        graph.presentation.routes.insert(
            id,
            WireRoute {
                id,
                connection: edge.clone(),
                // All routes have one bend inside and one outside the comment.
                points: vec![[220., 100.], [260., 240.]],
                name: Some("bend".into()),
            },
        );
    }
    (graph, id, internal)
}

#[test]
fn comment_translation_moves_only_internal_routes_in_both_diff_directions() {
    use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticValue};
    let (graph, id, internal) = routed_comment();
    let operation = |move_members| OrganizationOperation::TranslateComment {
        id,
        delta: [30., -20.],
        move_members,
    };
    let frame_only = reduce_organization(&graph, &operation(false)).unwrap();
    assert_eq!(frame_only.routes, graph.presentation.routes);
    let mut expected = graph.clone();
    expected
        .presentation
        .comments
        .get_mut(&id)
        .unwrap()
        .position = [20., -30.];
    for member in &graph.presentation.comments[&id].members {
        let node = expected.presentation.nodes.get_mut(member).unwrap();
        node.position = [node.position[0] + 30., -20.];
    }
    expected
        .presentation
        .routes
        .get_mut(&internal)
        .unwrap()
        .points = vec![[250., 80.], [290., 220.]];

    let asset: db::AssetId = SystemIdGenerator.generate();
    let mut body = crate::behavior::deterministic_initial_behavior(asset.into_raw());
    let main = body.definition.graphs[0].id;
    body.definition.graphs[0].data = graph.clone();
    let target = crate::GraphTarget::Definition {
        definition: body.definition.id,
        graph: main,
    };
    let program = crate::BlueprintProgramDocument::new(
        crate::BehaviorAttachment::from_inline(SystemIdGenerator.generate(), body),
        main,
    );
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: crate::graph_semantic_ref(asset.into_raw(), target),
        operation: ORGANIZATION_OPERATION.parse().unwrap(),
        arguments: BTreeMap::from([(
            ORGANIZATION_ARGUMENT.parse().unwrap(),
            operation(true).to_semantic_value().unwrap(),
        )]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let bytes = crate::encode_program(&program).unwrap();
    let result =
        crate::program_adapter::apply(asset, &bytes, 0, &request, &Default::default()).unwrap();
    let reopened = crate::decode_program(&result.bytes).unwrap();
    assert_eq!(
        reopened.attachment.inline_definition().unwrap().graph(main),
        Some(&expected)
    );
    for (diff, before, after) in [
        (&result.diff, &graph, &expected),
        (&result.reverse_diff, &expected, &graph),
    ] {
        assert!(diff.changes.contains(&SemanticChange::PropertyChanged {
            target: request.target.clone(),
            property: "behavior.graph_record".parse().unwrap(),
            before: Some(SemanticValue::Text(serde_json::to_string(before).unwrap())),
            after: Some(SemanticValue::Text(serde_json::to_string(after).unwrap())),
        }));
    }
}

#[test]
fn comment_translation_rejects_out_of_bounds_route_atomically() {
    let (mut graph, id, internal) = routed_comment();
    graph.presentation.routes.get_mut(&internal).unwrap().points[1][0] = MAX_COORDINATE;
    let mut editor = crate::BlueprintEditor::from_graph_data(&graph).unwrap();
    let operation = OrganizationOperation::TranslateComment {
        id,
        delta: [30., 0.],
        move_members: true,
    };
    assert!(apply_organization(&mut editor, &operation).is_err());
    assert_eq!(editor.to_graph_data().unwrap(), graph);
}

#[test]
fn group_pin_exposure_is_atomic_and_does_not_change_logic() {
    let mut editor = crate::BlueprintEditor::new();
    let node = editor.add_node(NodeTemplate::PrintString, math::Vec2::ZERO);
    let group = new_presentation_id();
    apply_organization(
        &mut editor,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id: group,
                title: "ports".into(),
                members: vec![node],
                parent: None,
                position: [0., 0.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let before = editor.to_graph_data().unwrap();
    for index in [0, 1, 7] {
        let pin = blueprint_definition::GroupPin {
            node,
            pin: editor.node(node).unwrap().pin_id(index).unwrap(),
        };
        let operation = OrganizationOperation::SetGroupPin {
            group,
            pin,
            exposed: true,
        };
        apply_organization(&mut editor, &operation).unwrap();
        apply_organization(&mut editor, &operation).unwrap();
    }
    let after = editor.to_graph_data().unwrap();
    assert_eq!(after.nodes, before.nodes);
    assert_eq!(after.connections, before.connections);
    assert_eq!(after.presentation.nodes, before.presentation.nodes);
    assert_eq!(after.presentation.group_pins[&group].len(), 3);
    assert_eq!(
        serde_json::from_slice::<GraphData>(&serde_json::to_vec(&after).unwrap()).unwrap(),
        after
    );
    let invalid = OrganizationOperation::SetGroupPin {
        group,
        pin: blueprint_definition::GroupPin {
            node,
            pin: cell_id::SystemIdGenerator.generate(),
        },
        exposed: true,
    };
    assert!(apply_organization(&mut editor, &invalid).is_err());
    assert_eq!(editor.to_graph_data().unwrap(), after);
}

#[test]
fn group_pin_exposure_rejects_foreign_members_and_is_bounded() {
    let (mut graph, nodes, group) = fixture();
    graph.presentation = reduce_organization(
        &graph,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id: group,
                title: "ports".into(),
                members: vec![nodes[0]],
                parent: None,
                position: [0., 0.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let foreign = blueprint_definition::GroupPin {
        node: nodes[1],
        pin: graph.nodes[1].pins[0],
    };
    assert!(
        reduce_organization(
            &graph,
            &OrganizationOperation::SetGroupPin {
                group,
                pin: foreign,
                exposed: true,
            }
        )
        .is_err()
    );
    let valid = blueprint_definition::GroupPin {
        node: nodes[0],
        pin: graph.nodes[0].pins[0],
    };
    graph.presentation = reduce_organization(
        &graph,
        &OrganizationOperation::SetGroupPin {
            group,
            pin: valid,
            exposed: true,
        },
    )
    .unwrap();
    assert!(!graph.presentation.validate_group_pins(&graph, 0));
    assert!(graph.presentation.validate_group_pins(&graph, 1));
    graph
        .presentation
        .group_pins
        .get_mut(&group)
        .unwrap()
        .push(valid);
    assert!(!graph.presentation.validate_group_pins(&graph, 2));
}

#[test]
fn group_pin_removal_expand_and_retention_clear_only_references() {
    let (mut graph, nodes, group) = fixture();
    graph.presentation = reduce_organization(
        &graph,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id: group,
                title: "ports".into(),
                members: nodes.clone(),
                parent: None,
                position: [0., 0.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let pin = blueprint_definition::GroupPin {
        node: nodes[0],
        pin: graph.nodes[0].pins[0],
    };
    graph.presentation = reduce_organization(
        &graph,
        &OrganizationOperation::SetGroupPin {
            group,
            pin,
            exposed: true,
        },
    )
    .unwrap();
    let removed = reduce_organization(
        &graph,
        &OrganizationOperation::SetGroupPin {
            group,
            pin,
            exposed: false,
        },
    )
    .unwrap();
    assert!(!removed.group_pins.contains_key(&group));
    let expanded =
        reduce_organization(&graph, &OrganizationOperation::Expand { id: group }).unwrap();
    assert!(!expanded.group_pins.contains_key(&group));
    assert!(!expanded.groups.contains_key(&group));
    graph.nodes.remove(0);
    graph
        .presentation
        .retain_graph(&graph.nodes, &graph.connections);
    assert!(!graph.presentation.group_pins.contains_key(&group));
    assert!(graph.presentation.validate_group_pins(&graph, 16384));
}
