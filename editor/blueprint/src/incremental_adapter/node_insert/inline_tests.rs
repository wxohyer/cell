//! 节点插入载荷费用、引脚位置槽与参数消费者单元测试。

use super::*;

#[cfg(test)]
mod payload_fee_tests {
    use super::*;
    #[test]
    fn packed_payload_fee_is_layout_bounded_and_checked() {
        assert_eq!(
            std::mem::size_of::<NodeRecordMetrics>(),
            2 * std::mem::size_of::<u32>()
                + std::mem::size_of::<NodeBodyProjection>()
                + 3 * std::mem::size_of::<u32>()
        );
        assert!(std::mem::align_of::<NodeRecordMetrics>() <= std::mem::align_of::<u64>());
        assert_eq!(
            NodeRecordMetrics::checked(u32::MAX as u64, std::num::NonZeroU32::new(1).unwrap())
                .unwrap()
                .native,
            u32::MAX
        );
        assert_eq!(
            NodeRecordMetrics::checked(u32::MAX as u64 + 1, std::num::NonZeroU32::new(1).unwrap())
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
    }
}

#[cfg(test)]
mod pin_position_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn pin_positions_follow_real_changes_retirement_and_restore_with_owner_sizes() {
        let mut ids = SequenceIdGenerator::new(903_000_000);
        let graph: GraphId = ids.generate();
        let mut node = NodeData::new(ids.generate(), NodeTemplate::Add);
        let key = (graph, node.id);
        let empty = NodeIndexes::default();
        let first = empty.replaced(key, None, Some(&node), false).unwrap();
        for (index, pin) in node.pins.iter().enumerate() {
            assert_eq!(first.live_pin_position(key, *pin), Some(index));
        }
        let old = node.clone();
        node.pins.reverse();
        let changed = first.replaced(key, Some(&old), Some(&node), false).unwrap();
        for (index, pin) in node.pins.iter().enumerate() {
            assert_eq!(changed.live_pin_position(key, *pin), Some(index));
        }
        let retired = changed.replaced(key, Some(&node), None, false).unwrap();
        for pin in &node.pins {
            assert!(retired.live_pin_position(key, *pin).is_none());
        }
        let restored = retired.replaced(key, None, Some(&node), true).unwrap();
        for (index, pin) in node.pins.iter().enumerate() {
            assert_eq!(restored.live_pin_position(key, *pin), Some(index));
        }
        let other_graph: GraphId = ids.generate();
        assert!(
            restored
                .live_pin_position((other_graph, node.id), node.pins[0])
                .is_none()
        );
        assert_eq!(
            pin_position_slot_growth() as usize,
            std::mem::size_of::<PinIdentitySlot>() - std::mem::size_of::<IdentitySlot<NodeKey>>()
        );
        let upper = empty
            .insertion_paths_upper(graph, node.pins.len(), false, None, false)
            .unwrap();
        assert!(upper.branch_allocations >= first.edit_work().branch_nodes_created);
        assert!(upper.owned_value_allocations >= first.edit_work().payload_entries_replaced);
        // Identity indexes require a pre-existing graph count for a presentation.
        // The ordered member table (including the tail) lives on Working.
        assert!(
            empty
                .insertion_paths_upper(graph, node.pins.len(), true, None, false)
                .is_err()
        );
        let asset = ids.generate();
        let bytes = crate::program_adapter::empty(asset).unwrap();
        let main = decode_program(&bytes).unwrap().main_graph;
        let body = open_program(asset, &bytes).unwrap().unwrap();
        let source = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        source
            .node_insert_paths_upper(main, node.pins.len(), false, None, false)
            .unwrap();
        assert!(
            source
                .node_insert_paths_upper(graph, node.pins.len(), false, None, false)
                .is_err()
        );
        let pin_upper = empty.pins.insert_values_upper(node.pins.len()).unwrap();
        let mut pin_map = empty.pins.clone();
        let mut observed = CollectionEditStats::default();
        for (index, pin) in node.pins.iter().enumerate() {
            let (root, work) = pin_map.inserted(
                *pin,
                PinIdentitySlot {
                    owner: key,
                    live: true,
                    index,
                },
            );
            pin_map = root;
            observed = observed.checked_add(work).unwrap();
        }
        assert!(pin_upper.branch_allocations >= observed.branch_nodes_created);
        assert!(pin_upper.owned_value_allocations >= observed.payload_entries_replaced);
        println!(
            "PIN_POSITION_LAYOUT usize={} old_slot={} new_slot={} growth={} owner_insert_bytes={}",
            std::mem::size_of::<usize>(),
            std::mem::size_of::<IdentitySlot<NodeKey>>(),
            std::mem::size_of::<PinIdentitySlot>(),
            pin_position_slot_growth(),
            pin_upper.staged_shallow_bytes
        );
    }
}

#[cfg(test)]
mod parameter_consumer_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn consumers(index: &NodeIndexes, graph: GraphId, port: crate::PortId) -> Vec<NodeId> {
        let mut found = Vec::new();
        index
            .visit_parameter_consumers(graph, port, |node| {
                found.push(node);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            index.parameter_consumer_summary(graph, port).unwrap().count,
            found.len() as u64
        );
        found
    }

    #[test]
    fn parameter_reference_role_index_follows_cold_fast_change_retirement_and_inverse() {
        let mut ids = SequenceIdGenerator::new(97_640_000);
        let asset = ids.generate();
        let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        let graph = document.main_graph;
        let first_port = ids.generate();
        let second_port = ids.generate();
        let definition = document.attachment.inline_definition_mut().unwrap();
        definition.events[0].host_event = None;
        definition.handlers[0].host_event = "behavior.custom".into();
        definition.events[0].parameters = [(first_port, "first"), (second_port, "second")]
            .into_iter()
            .map(|(id, label)| crate::PortDeclaration {
                id,
                name: label.into(),
                data_type: PinType::Number,
            })
            .collect();
        let entry_id = definition.handlers[0].entry;
        let mut entry = definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.id == entry_id)
            .unwrap()
            .clone();
        entry.dynamic_pins =
            blueprint_definition::node_signature(definition, graph, &entry, &[]).unwrap();
        while entry.pins.len() < entry.dynamic_pins.len() {
            entry.pins.push(ids.generate());
        }
        *definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == entry_id)
            .unwrap() = entry;
        let mut parameter = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
        parameter.property = NodeProperty::Parameter(Some(first_port));
        parameter.dynamic_pins =
            blueprint_definition::node_signature(definition, graph, &parameter, &[]).unwrap();
        while parameter.pins.len() < parameter.dynamic_pins.len() {
            parameter.pins.push(ids.generate());
        }
        definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .push_node(parameter.clone(), [500., 50.]);
        // Build the cold index from an actually valid owning definition, rather
        // than inventing a template-based consumer list.
        let encoded = encode_program(&document).unwrap();
        let decoded = decode_program(&encoded).unwrap();
        let cold = NodeIndexes::cold(decoded.attachment.inline_definition().unwrap()).unwrap();
        assert_eq!(consumers(&cold, graph, first_port), vec![parameter.id]);
        assert!(consumers(&cold, graph, second_port).is_empty());
        let foreign_graph = ids.generate();
        assert!(consumers(&cold, foreign_graph, first_port).is_empty());

        let key = (graph, parameter.id);
        let mut changed = parameter.clone();
        changed.property = NodeProperty::Parameter(Some(second_port));
        changed.dynamic_pins = blueprint_definition::node_signature(
            decoded.attachment.inline_definition().unwrap(),
            graph,
            &changed,
            &[],
        )
        .unwrap();
        assert_eq!(
            changed.pins, parameter.pins,
            "this must exercise the same-id/pins fast branch"
        );
        let upper = cold.parameter_consumer_paths_upper(2).unwrap();
        let moved = cold
            .replaced(key, Some(&parameter), Some(&changed), false)
            .unwrap();
        assert!(consumers(&moved, graph, first_port).is_empty());
        assert_eq!(consumers(&moved, graph, second_port), vec![parameter.id]);
        let mut role_only = cold.clone();
        role_only.work = Default::default();
        role_only
            .replace_parameter_reference_role(key, Some(first_port), Some(second_port))
            .unwrap();
        assert!(upper.branch_allocations >= role_only.edit_work().branch_nodes_created);
        assert!(upper.owned_value_allocations >= role_only.edit_work().payload_entries_replaced);
        assert_eq!(
            consumers(&cold, graph, first_port),
            vec![parameter.id],
            "old immutable root remains intact"
        );

        let mut unbound = changed.clone();
        unbound.property = NodeProperty::Parameter(None);
        unbound.dynamic_pins = blueprint_definition::node_signature(
            decoded.attachment.inline_definition().unwrap(),
            graph,
            &unbound,
            &[],
        )
        .unwrap();
        let no_role = moved
            .replaced(key, Some(&changed), Some(&unbound), false)
            .unwrap();
        assert!(consumers(&no_role, graph, second_port).is_empty());
        let rebound = no_role
            .replaced(key, Some(&unbound), Some(&changed), false)
            .unwrap();
        assert_eq!(consumers(&rebound, graph, second_port), vec![parameter.id]);
        let deleted = rebound.replaced(key, Some(&changed), None, false).unwrap();
        assert!(consumers(&deleted, graph, second_port).is_empty());
        let restored = deleted.replaced(key, None, Some(&changed), true).unwrap();
        assert_eq!(consumers(&restored, graph, second_port), vec![parameter.id]);
        assert!(
            deleted.replaced(key, None, Some(&changed), false).is_err(),
            "known retired identity cannot become a fresh consumer"
        );
        let fresh = NodeIndexes::default()
            .replaced(key, None, Some(&changed), false)
            .unwrap();
        assert_eq!(consumers(&fresh, graph, second_port), vec![parameter.id]);
    }
}
