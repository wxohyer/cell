use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn declarations(count: usize) -> (AssetId, BlueprintProgramDocument) {
    let mut ids = SequenceIdGenerator::new(909_000_000);
    let asset: AssetId = ids.generate();
    let mut body = behavior::deterministic_initial_behavior(asset.into_raw());
    let variables: Vec<VariableId> = (0..count).map(|_| ids.generate()).collect();
    for (index, id) in variables.iter().enumerate().rev() {
        body.definition.variables.push(VariableDeclaration {
            id: *id,
            name: format!("v{index}"),
            data_type: PinType::Number,
            default: AuthorValue::Number(index as f64),
        });
    }
    let interfaces: Vec<blueprint_definition::ExportId> =
        (0..count).map(|_| ids.generate()).collect();
    for (index, id) in interfaces.iter().enumerate().rev() {
        body.definition.interfaces.push(InterfaceDeclaration {
            id: *id,
            name: format!("i{index}"),
            kind: InterfaceKind::Function,
            purity: blueprint_definition::FunctionPurity::Impure,
            visibility: blueprint_definition::InterfaceVisibility::Public,
            inputs: vec![PortDeclaration {
                id: ids.generate(),
                name: "amount".into(),
                data_type: PinType::Number,
            }],
            outputs: Vec::new(),
            graph: None,
            variable: None,
            event: None,
        });
    }
    let graph = body.definition.graphs[0].id;
    (
        asset,
        BlueprintProgramDocument::new(BehaviorAttachment::from_inline(ids.generate(), body), graph),
    )
}
fn member_request(
    asset: AssetId,
    definition: DefinitionId,
    id: impl std::fmt::Display,
    is_interface: bool,
    spelling: &str,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: behavior::member_ref(
            asset.into_raw(),
            definition,
            if is_interface {
                "interfaces"
            } else {
                "variables"
            },
            id,
        ),
        operation: name(if is_interface {
            "behavior.interface_set"
        } else {
            "behavior.variable_set"
        }),
        arguments: BTreeMap::from([(name("behavior.name"), SemanticValue::Text(spelling.into()))]),
        expected_revision: Some(0),
        dry_run: false,
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn declaration_field_updates_share_payloads_preserve_order_and_canonical() {
    for count in [32, 256, 1024] {
        for is_interface in [false, true] {
            let (asset, doc) = declarations(count);
            let bytes = encode_program(&doc).unwrap();
            let definition = doc.attachment.inline_definition().unwrap();
            let body = open_program(asset, &bytes).unwrap().unwrap();
            let old = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let request = if is_interface {
                member_request(
                    asset,
                    definition.id,
                    definition.interfaces[count / 2].id,
                    true,
                    " Changed Interface ",
                )
            } else {
                member_request(
                    asset,
                    definition.id,
                    definition.variables[count / 2].id,
                    false,
                    " Changed Variable ",
                )
            };
            let mut expected = doc.clone();
            let BehaviorSource::Inline {
                definition: expected_definition,
            } = &mut expected.attachment.source
            else {
                panic!("inline fixture")
            };
            if is_interface {
                expected_definition.interfaces[count / 2].name = " Changed Interface ".into();
            } else {
                expected_definition.variables[count / 2].name = " Changed Variable ".into();
            }
            COUNTS.with(|c| c.set((0, 0)));
            let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
            let next = body.transition(&prepared.delta, false).unwrap();
            let undone = next.transition(&prepared.delta, true).unwrap();
            let current = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
            assert_eq!(
                COUNTS.with(|c| c.get()),
                (0, 0),
                "member path never runs a whole-body codec"
            );
            assert!(Arc::ptr_eq(&old.base, &current.base));
            assert_eq!(
                old.variables.iter().map(|v| v.id).collect::<Vec<_>>(),
                current.variables.iter().map(|v| v.id).collect::<Vec<_>>()
            );
            assert_eq!(
                old.interfaces.iter().map(|v| v.id).collect::<Vec<_>>(),
                current.interfaces.iter().map(|v| v.id).collect::<Vec<_>>()
            );
            assert_eq!(
                old.variables.iter().map(|v| v.id).collect::<Vec<_>>(),
                definition
                    .variables
                    .iter()
                    .map(|v| v.id)
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                old.interfaces.iter().map(|v| v.id).collect::<Vec<_>>(),
                definition
                    .interfaces
                    .iter()
                    .map(|v| v.id)
                    .collect::<Vec<_>>()
            );
            let other_variable = definition.variables[0].id;
            let other_interface = definition.interfaces[0].id;
            assert!(std::ptr::eq(
                old.variables.get(&other_variable).unwrap(),
                current.variables.get(&other_variable).unwrap()
            ));
            assert!(std::ptr::eq(
                old.interfaces.get(&other_interface).unwrap(),
                current.interfaces.get(&other_interface).unwrap()
            ));
            // One stable member replacement and removal/addition in the name
            // index are three actual payload edits; no ordinal table is rebuilt.
            assert_eq!(current.collection_edit_stats.payload_entries_replaced, 3);
            assert!(
                current.collection_edit_stats.branch_nodes_created
                    < 24 * (usize::BITS - count.leading_zeros()) as usize
            );
            assert_eq!(next.encode(), encode_program(&expected).unwrap());
            assert_eq!(undone.encode(), bytes);
            assert_eq!(body.encode(), bytes);
            assert!(
                next.transition(&prepared.delta, false).is_err(),
                "exact old declaration is required"
            );
            // A persisted P1 payload cannot bypass the name index via transition.
            let mut collision = prepared.delta.clone();
            collision["after"]["name"] = serde_json::json!(if is_interface {
                &definition.interfaces[0].name
            } else {
                &definition.variables[0].name
            });
            assert!(body.transition(&collision, false).is_err());
            assert_eq!(body.encode(), bytes);
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn declaration_namespace_scope_and_name_retirement_follow_current_root() {
    let (asset, doc) = declarations(4);
    let initial = doc.attachment.inline_definition().unwrap();
    let bytes = encode_program(&doc).unwrap();
    let body = open_program(asset, &bytes).unwrap().unwrap();
    // Variable and interface names are independent namespaces.
    let request = member_request(
        asset,
        initial.id,
        initial.variables[1].id,
        false,
        &initial.interfaces[0].name,
    );
    let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
    let next = body.transition(&prepared.delta, false).unwrap();
    assert_eq!(
        working_definition_from_state(next.as_ref())
            .unwrap()
            .variable(initial.variables[1].id)
            .unwrap()
            .name,
        initial.interfaces[0].name
    );
    let mut ids = SequenceIdGenerator::new(910_000_000);
    let foreign_asset: AssetId = ids.generate();
    let mut foreign = request.clone();
    foreign.target = behavior::member_ref(
        foreign_asset.into_raw(),
        initial.id,
        "variables",
        initial.variables[1].id,
    );
    assert!(body.prepare_action(asset, 0, &foreign).is_err());
    let mut wrong_definition = request.clone();
    wrong_definition.target = behavior::member_ref(
        asset.into_raw(),
        ids.generate::<DefinitionId>(),
        "variables",
        initial.variables[1].id,
    );
    assert!(body.prepare_action(asset, 0, &wrong_definition).is_err());
    let mut wrong_kind = request.clone();
    wrong_kind.target = behavior::member_ref(
        asset.into_raw(),
        initial.id,
        "interfaces",
        initial.variables[1].id,
    );
    assert!(body.prepare_action(asset, 0, &wrong_kind).is_err());
    let mut missing = request.clone();
    missing.target = behavior::member_ref(
        asset.into_raw(),
        initial.id,
        "variables",
        ids.generate::<VariableId>(),
    );
    assert!(body.prepare_action(asset, 0, &missing).is_err());
    assert_eq!(
        next.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn group_field_updates_share_other_groups_and_graphs_in_both_history_directions() {
    for count in [32, 256, 1024] {
        let mut ids = SequenceIdGenerator::new(911_000_000);
        let asset: AssetId = ids.generate();
        let mut initial = behavior::deterministic_initial_behavior(asset.into_raw());
        for index in 0..count {
            let node = ids.generate();
            let group = ids.generate();
            initial.definition.graphs[0]
                .data
                .push_node(NodeData::new(node, NodeTemplate::Float), [index as f32, 0.]);
            initial.definition.graphs[0]
                .data
                .presentation
                .groups
                .insert(
                    group,
                    CollapsedGroup {
                        id: group,
                        title: format!("g{index}"),
                        members: vec![node],
                        parent: None,
                        position: [index as f32, 20.],
                        size: [240., 100.],
                    },
                );
        }
        let first_graph = initial.definition.graphs[0].id;
        let second_graph = ids.generate();
        initial
            .definition
            .graphs
            .push(blueprint_definition::GraphDefinition {
                id: second_graph,
                name: "other".into(),
                locals: Vec::new(),
                data: GraphData::default(),
            });
        let target = GraphTarget::Definition {
            definition: initial.definition.id,
            graph: first_graph,
        };
        let node = initial.definition.graphs[0].data.nodes[count / 2].id;
        let group = initial.definition.graphs[0]
            .data
            .presentation
            .groups
            .values()
            .find(|g| g.members == [node])
            .unwrap()
            .id;
        let other_group = *initial.definition.graphs[0]
            .data
            .presentation
            .groups
            .keys()
            .find(|id| **id != group)
            .unwrap();
        let doc = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(ids.generate(), initial),
            first_graph,
        );
        let bytes = encode_program(&doc).unwrap();
        let body = open_program(asset, &bytes).unwrap().unwrap();
        let old = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset.into_raw(), target, node),
            operation: name("blueprint.node_move"),
            arguments: BTreeMap::from([
                (name("blueprint.position_x"), SemanticValue::Number(4000.)),
                (name("blueprint.position_y"), SemanticValue::Number(50.)),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        COUNTS.with(|c| c.set((0, 0)));
        let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
        let next = body.transition(&prepared.delta, false).unwrap();
        let undone = next.transition(&prepared.delta, true).unwrap();
        let current = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let restored = undone.as_any().unwrap().downcast_ref::<Working>().unwrap();
        assert_eq!(COUNTS.with(|c| c.get()), (0, 0));
        assert!(std::ptr::eq(
            old.group_table(0).get(&other_group).unwrap(),
            current.group_table(0).get(&other_group).unwrap()
        ));
        assert!(Arc::ptr_eq(
            old.groups.get_arc(&second_graph).unwrap(),
            current.groups.get_arc(&second_graph).unwrap()
        ));
        assert_ne!(
            old.group_table(0).get(&group).unwrap(),
            current.group_table(0).get(&group).unwrap()
        );
        assert!(
            current.collection_edit_stats.branch_nodes_created
                < 24 * (usize::BITS - count.leading_zeros()) as usize
        );
        assert!(
            restored.collection_edit_stats.branch_nodes_created
                < 32 * (usize::BITS - count.leading_zeros()) as usize,
            "reverse scratch and installed paths both remain bounded"
        );
        assert!(
            restored.collection_edit_stats.payload_entries_replaced
                > current.collection_edit_stats.payload_entries_replaced,
            "reverse validation scratch group update is included"
        );
        let mut expected = doc.clone();
        let BehaviorSource::Inline { definition } = &mut expected.attachment.source else {
            panic!("inline")
        };
        let mut flat = BlueprintEditor::from_graph_data(&definition.graphs[0].data).unwrap();
        organization::apply_member_move(&mut flat, &[(node, math::Vec2::new(4000., 50.))]).unwrap();
        definition.graphs[0].data = flat.to_graph_data().unwrap();
        assert_eq!(next.encode(), encode_program(&expected).unwrap());
        assert_eq!(undone.encode(), bytes);
        assert_eq!(body.encode(), bytes);
    }
}
