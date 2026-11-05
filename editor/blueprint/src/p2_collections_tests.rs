use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stable_node_table_preserves_business_order_old_lease_and_p1_wire() {
    for count in [32, 256, 1024] {
        let mut ids = SequenceIdGenerator::new(906_000_000);
        let asset: AssetId = ids.generate();
        let mut initial = behavior::deterministic_initial_behavior(asset.into_raw());
        assert!(initial.definition.graphs[0].data.nodes.is_empty());
        let node_ids: Vec<NodeId> = (0..count).map(|_| ids.generate()).collect();
        for id in node_ids.iter().rev() {
            initial.definition.graphs[0]
                .data
                .push_node(NodeData::new(*id, NodeTemplate::Float), [0., 8.]);
        }
        let graph = initial.definition.graphs[0].id;
        let definition = initial.definition.id;
        let document = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(ids.generate(), initial),
            graph,
        );
        let bytes = encode_program(&document).unwrap();
        let body = open_program(asset, &bytes).unwrap().unwrap();
        let original = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let target_id = node_ids[count / 2];
        let target = node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition { definition, graph },
            target_id,
        );
        let delta = NodeDelta {
            schema_version: 1,
            asset,
            target: target.clone(),
            edit: FieldDelta::Property {
                before: NodeProperty::Float(1.),
                after: NodeProperty::Float(-12.5),
            },
        };
        let value = serde_json::to_value(&delta).unwrap();
        COUNTS.with(|c| c.set((0, 0)));
        let next = body.transition(&value, false).unwrap();
        let undone = next.transition(&value, true).unwrap();
        let current = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let old_members = original.node_tables.get(&graph).unwrap();
        let members = current.node_tables.get(&graph).unwrap();
        assert_eq!(COUNTS.with(|c| c.get()), (0, 0));
        assert_eq!(
            old_members.get(&target_id).unwrap().node.property,
            NodeProperty::Float(1.)
        );
        assert_eq!(
            members.get(&target_id).unwrap().node.property,
            NodeProperty::Float(-12.5)
        );
        let untouched = node_ids[0];
        assert!(Arc::ptr_eq(
            old_members.get_arc(&untouched).unwrap(),
            members.get_arc(&untouched).unwrap()
        ));
        assert!(Arc::ptr_eq(&original.base, &current.base));
        assert_eq!(
            old_members.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            members.iter().map(|(id, _)| *id).collect::<Vec<_>>()
        );
        assert_eq!(members.len(), count);
        assert_eq!(
            members.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            node_ids.iter().rev().copied().collect::<Vec<_>>()
        );
        assert!(
            current.collection_edit_stats.branch_nodes_created
                < 12 * (usize::BITS - count.leading_zeros()) as usize
        );
        let old_fee = original.indexes().payload_fee((graph, target_id)).unwrap();
        let new_fee = current.indexes().payload_fee((graph, target_id)).unwrap();
        assert_eq!(old_fee.native, new_fee.native);
        assert_ne!(old_fee.compact_bytes, new_fee.compact_bytes);
        assert!(!original.indexes().shares_payload_root(current.indexes()));
        // Five local map writes: current linked slot, graph root, dirty root,
        // compact/native record metrics, then the actual changed row projection.
        // These last two write the same payload map in this owning operation.
        assert_eq!(current.collection_edit_stats.payload_entries_replaced, 5);
        let same_length = NodeDelta {
            edit: FieldDelta::Property {
                before: NodeProperty::Float(1.),
                after: NodeProperty::Float(2.),
            },
            ..delta.clone()
        };
        let same_body = body
            .transition(&serde_json::to_value(&same_length).unwrap(), false)
            .unwrap();
        let same_state = same_body
            .as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap();
        assert_eq!(
            original.indexes().payload_fee((graph, target_id)),
            same_state.indexes().payload_fee((graph, target_id))
        );
        assert!(original.indexes().shares_payload_root(same_state.indexes()));
        // Equal final raw and row metrics preserve the payload root. Only the
        // current linked slot, graph root and dirty root need new values.
        assert_eq!(same_state.collection_edit_stats.payload_entries_replaced, 3);
        let upper = node_budget::transition_upper(original, &value, json_len(&delta) as u64, false)
            .unwrap();
        assert!(
            upper.peak.resident_bytes
                >= current
                    .retained_native
                    .saturating_sub(original.retained_native)
        );
        let mut expected = document.clone();
        let BehaviorSource::Inline {
            definition: expected_definition,
        } = &mut expected.attachment.source
        else {
            panic!("inline fixture");
        };
        expected_definition.graphs[0]
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == target_id)
            .unwrap()
            .property = NodeProperty::Float(-12.5);
        let expected_bytes = encode_program(&expected).unwrap();
        assert_eq!(next.encode(), expected_bytes);
        // Independently rebuild the actual owning document/row source. Keeping
        // a previous projection until measurement must not publish it as the
        // changed record's final projection.
        let cold = open_program(asset, &expected_bytes).unwrap().unwrap();
        let cold = cold.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let cold_fee = cold.indexes().payload_fee((graph, target_id)).unwrap();
        assert_ne!(old_fee.projection, new_fee.projection);
        assert_eq!(new_fee.projection, cold_fee.projection);
        assert_eq!(undone.encode(), bytes);
        assert!(next.transition(&value, false).is_err());
        let mut foreign = delta.clone();
        let foreign_asset: AssetId = ids.generate();
        foreign.target = node_semantic_ref(
            foreign_asset.into_raw(),
            GraphTarget::Definition { definition, graph },
            target_id,
        );
        assert!(
            body.transition(&serde_json::to_value(foreign).unwrap(), false)
                .is_err()
        );
        let retained = BlueprintWorkingDefinition {
            state: Arc::new(original.clone()),
        };
        assert_eq!(
            retained
                .graph(GraphTarget::Definition { definition, graph })
                .unwrap()
                .node(target_id)
                .unwrap()
                .property,
            NodeProperty::Float(1.)
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn embedded_group_only_residue_is_canonical_and_undo_restores_original_bytes() {
    // The normal group reducer adds f32 member translations. An out-and-back
    // node move can leave a rounded group position while the node is exactly
    // back at its cold value: (0.1f32 + 1_000_000.) - 1_000_000. == 0.125.
    // This exercises the original-byte fast path without inventing a delta.
    struct Host {
        definition: BlueprintDefinition,
    }
    impl EmbeddedBlueprintHost for Host {
        fn schema(&self) -> &'static str {
            "test.embedded.group-encode.v1"
        }
        fn max_document_bytes(&self) -> usize {
            MAX_BODY_BYTES
        }
        fn validate_locations(
            &self,
            definitions: &[BlueprintDefinition],
        ) -> Result<(), ProjectCommandError> {
            if definitions == std::slice::from_ref(&self.definition) {
                Ok(())
            } else {
                Err(invalid("host exact location differs"))
            }
        }
        fn validate_action(
            &self,
            definition: DefinitionId,
            _: &SemanticActionRequest,
        ) -> Result<(), ProjectCommandError> {
            if definition == self.definition.id {
                Ok(())
            } else {
                Err(invalid("host owner/slot differs"))
            }
        }
        fn validate_delta(
            &self,
            definition: DefinitionId,
            _: &serde_json::Value,
        ) -> Result<(), ProjectCommandError> {
            if definition == self.definition.id {
                Ok(())
            } else {
                Err(invalid("host binding differs"))
            }
        }
        fn encode_with_definitions(&self, definitions: &[BlueprintDefinition]) -> Vec<u8> {
            serde_json::to_vec_pretty(&serde_json::json!({
                "host_name":"keep host", "binding":"exact-owning-slot", "definition":definitions[0]
            }))
            .unwrap()
        }
    }
    let mut ids = SequenceIdGenerator::new(907_000_000);
    let asset: AssetId = ids.generate();
    let mut initial = behavior::deterministic_initial_behavior::<(), ()>(asset.into_raw());
    let graph = initial.definition.graphs[0].id;
    let node = ids.generate();
    let group = ids.generate();
    initial.definition.graphs[0]
        .data
        .push_node(NodeData::new(node, NodeTemplate::Float), [0., 0.]);
    let original_group = CollapsedGroup {
        id: group,
        title: "one member".into(),
        members: vec![node],
        parent: None,
        position: [0.1, 0.1],
        size: [240., 100.],
    };
    initial.definition.graphs[0]
        .data
        .presentation
        .groups
        .insert(group, original_group.clone());
    let definition = initial.definition;
    definition.validate(DefinitionLimits::default()).unwrap();
    let host = Arc::new(Host {
        definition: definition.clone(),
    });
    let original_bytes = host.encode_with_definitions(std::slice::from_ref(&definition));
    let root = open_embedded_blueprint_working_state(
        asset,
        &original_bytes,
        vec![definition.clone()],
        Vec::new(),
        host.clone(),
    )
    .unwrap()
    .unwrap();
    let old_lease = working_definition_from_state(root.as_ref()).unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let request =
        |revision, x| SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: graph_semantic_ref(asset.into_raw(), target),
            operation: "blueprint.nodes_move".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    name("blueprint.nodes"),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                        node_semantic_ref(asset.into_raw(), target, node),
                    ))]),
                ),
                (
                    name("blueprint.positions"),
                    SemanticValue::List(vec![SemanticValue::List(vec![
                        SemanticValue::Number(x),
                        SemanticValue::Number(0.),
                    ])]),
                ),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        };
    let outward = root
        .prepare_action(asset, 0, &request(0, 1_000_000.))
        .unwrap()
        .unwrap();
    let moved = root.transition(&outward.delta, false).unwrap();
    let returning = moved
        .prepare_action(asset, 1, &request(1, 0.))
        .unwrap()
        .unwrap();
    let group_only = moved.transition(&returning.delta, false).unwrap();
    let embedded = group_only
        .as_any()
        .unwrap()
        .downcast_ref::<embedded::EmbeddedWorking>()
        .unwrap();
    let current = &embedded.definitions[&definition.id];
    assert!(
        current.changed_nodes.is_empty(),
        "both official moves return every node image to its exact cold value"
    );
    assert_eq!(
        current.group_table(0).get(&group).unwrap().position,
        [0.125, 0.1]
    );
    assert!(
        !current.is_original(),
        "group-only residue must prevent returning stale host bytes"
    );
    assert_eq!(
        old_lease.graph(target).unwrap().group(group),
        Some(&original_group)
    );
    assert_eq!(
        root.encode(),
        original_bytes,
        "the retained root still returns original bytes"
    );

    // An independent flat editor/reducer trajectory supplies the canonical oracle.
    let mut oracle = definition.clone();
    let mut flat = BlueprintEditor::from_graph_data(&oracle.graphs[0].data).unwrap();
    for x in [1_000_000., 0.] {
        organization::apply_member_move(&mut flat, &[(node, math::Vec2::new(x, 0.))]).unwrap();
    }
    oracle.graphs[0].data = flat.to_graph_data().unwrap();
    assert_eq!(oracle.graphs[0].data.nodes, definition.graphs[0].data.nodes);
    assert_eq!(
        oracle.graphs[0].data.presentation.nodes,
        definition.graphs[0].data.presentation.nodes
    );
    assert_ne!(
        oracle.graphs[0].data.presentation.groups,
        definition.graphs[0].data.presentation.groups
    );
    let encoded = group_only.encode();
    assert_ne!(encoded, original_bytes);
    assert_eq!(
        encoded,
        host.encode_with_definitions(std::slice::from_ref(&oracle))
    );
    let decoded_host: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded_host["host_name"], "keep host");
    assert_eq!(decoded_host["binding"], "exact-owning-slot");
    let reopened: BlueprintDefinition =
        serde_json::from_value(decoded_host["definition"].clone()).unwrap();
    reopened.validate(DefinitionLimits::default()).unwrap();
    assert_eq!(reopened, oracle);

    let undo_return = group_only.transition(&returning.delta, true).unwrap();
    assert_eq!(undo_return.encode(), moved.encode());
    let undone = undo_return.transition(&outward.delta, true).unwrap();
    assert_eq!(
        undone.encode(),
        original_bytes,
        "Undo restores recorded group images, not reverse float arithmetic"
    );
    assert_eq!(root.encode(), original_bytes);
}
