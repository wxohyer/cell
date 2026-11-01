//! Current reads, explicit canonical materialization and existing typed replay
//! observe the same Working roots. This is G3-current, not sparse NodeDelete.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use ordered_members::{MemberStatus, OrderedMembers};

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stable_identity_links_restore_middle_runs_from_fresh_canonical_order() {
    let mut ids = SequenceIdGenerator::new(0x33c001);
    let keys: Vec<NodeId> = (0..8).map(|_| ids.generate()).collect();
    let mut original = OrderedMembers::default();
    for (n, key) in keys.iter().enumerate() {
        original = original
            .append_new(*key, Arc::new(n as u64), MemberBudget::UNRESTRICTED)
            .unwrap()
            .0;
    }
    let mut cut = original.clone();
    for n in [1, 2, 4, 6] {
        cut = cut
            .retire_exact(&keys[n], &(n as u64), MemberBudget::UNRESTRICTED)
            .unwrap()
            .0;
    }
    assert_eq!(
        cut.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
        vec![keys[0], keys[3], keys[5], keys[7]]
    );
    assert_eq!(
        original.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
        keys
    );
    let canonical = serde_json::to_vec(
        &cut.iter()
            .map(|(key, value)| (*key, *value))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let values: Vec<(NodeId, u64)> = serde_json::from_slice(&canonical).unwrap();
    let mut cold = OrderedMembers::default();
    for (key, value) in values {
        cold = cold
            .append_new(key, Arc::new(value), MemberBudget::UNRESTRICTED)
            .unwrap()
            .0;
    }
    // The fresh root has no retired ordinal slots. Replay uses exact surviving
    // boundary identities; contiguous and disjoint runs share this kernel.
    assert_eq!(cold.status(&keys[1]), MemberStatus::Missing);
    for (n, previous, next) in [(1, 0, 3), (2, 1, 3), (4, 3, 5), (6, 5, 7)] {
        cold = cold
            .insert_between(
                keys[n],
                Arc::new(n as u64),
                Some(keys[previous]),
                Some(keys[next]),
                MemberBudget::UNRESTRICTED,
            )
            .unwrap()
            .0;
    }
    assert_eq!(cold.iter().map(|(key, _)| *key).collect::<Vec<_>>(), keys);
    assert!(
        cold.insert_between(
            keys[1],
            Arc::new(1),
            Some(keys[0]),
            Some(keys[2]),
            MemberBudget::UNRESTRICTED
        )
        .is_err()
    );
    assert!(
        cut.insert_between(
            keys[1],
            Arc::new(999),
            Some(keys[0]),
            Some(keys[3]),
            MemberBudget::UNRESTRICTED
        )
        .is_err()
    );
    assert!(
        cut.insert_between(
            keys[1],
            Arc::new(1),
            Some(keys[0]),
            Some(keys[5]),
            MemberBudget::UNRESTRICTED
        )
        .is_err()
    );
    let limited = MemberBudget {
        max_branch_nodes: 0,
        ..MemberBudget::UNRESTRICTED
    };
    assert!(original.retire_exact(&keys[2], &2, limited).is_err());
    assert_eq!(original.len(), 8);
    let old = original.clone();
    let (changed, work) = original
        .replace_exact(&keys[3], &3, Arc::new(33), MemberBudget::UNRESTRICTED)
        .unwrap();
    assert_eq!(
        work.payload_entries_replaced, 1,
        "one current row owns its links and value"
    );
    assert_eq!(old.get(&keys[3]), Some(&3));
    assert_eq!(changed.get(&keys[3]), Some(&33));
}

fn fixture() -> (
    AssetId,
    BlueprintProgramDocument,
    GraphTarget,
    NodeId,
    PresentationId,
    PresentationId,
    PresentationId,
) {
    let mut ids = SequenceIdGenerator::new(0x33c002);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = document.main_graph;
    let definition = document.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let ready = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .clone();
    data.push_node(
        NodeData::new(ids.generate(), NodeTemplate::Float),
        [200., 20.],
    );
    let comment = ids.generate();
    data.presentation.comments.insert(
        comment,
        CommentBox {
            id: comment,
            title: "current / \"注释\"".into(),
            position: [-0., 0.],
            size: [300., 200.],
            color: [0., 0., 0., 1.],
            members: vec![ready.id],
        },
    );
    let parent = ids.generate();
    let child = ids.generate();
    for (id, owner) in [(parent, None), (child, Some(parent))] {
        data.presentation.groups.insert(
            id,
            CollapsedGroup {
                id,
                title: "current group".into(),
                members: vec![ready.id],
                parent: owner,
                position: [0., 0.],
                size: [600., 400.],
            },
        );
    }
    data.presentation.group_pins.insert(
        child,
        vec![blueprint_definition::GroupPin {
            node: ready.id,
            pin: ready.pins[0],
        }],
    );
    (asset, document, target, ready.id, comment, parent, child)
}
fn state(body: &Arc<dyn ProjectDomainWorkingState>) -> &Working {
    body.as_any().unwrap().downcast_ref().unwrap()
}
fn assert_current(
    body: &Arc<dyn ProjectDomainWorkingState>,
    expected: &BlueprintProgramDocument,
    target: GraphTarget,
) {
    let lease = working_definition_from_state(body.as_ref()).unwrap();
    let definition = expected.attachment.inline_definition().unwrap();
    let GraphTarget::Definition { graph, .. } = target;
    let current = lease.graph(target).unwrap();
    let original = definition.graph(graph).unwrap();
    assert_eq!(current.nodes().cloned().collect::<Vec<_>>(), original.nodes);
    assert_eq!(
        current
            .comments()
            .map(|(id, value)| (id, value.clone()))
            .collect::<BTreeMap<_, _>>(),
        original.presentation.comments
    );
    assert_eq!(
        current
            .group_pins()
            .map(|(id, value)| (id, value.clone()))
            .collect::<BTreeMap<_, _>>(),
        original.presentation.group_pins
    );
    assert_eq!(
        lease.events().cloned().collect::<Vec<_>>(),
        definition.events
    );
    assert_eq!(
        lease.handlers().cloned().collect::<Vec<_>>(),
        definition.handlers
    );
    assert_eq!(lease.materialize(), *definition);
    assert_eq!(body.encode(), encode_program(expected).unwrap());
    let mut installed = GraphData::default();
    state(body).install_current_graph(graph, &mut installed);
    assert_eq!(installed.nodes, original.nodes);
    assert_eq!(
        installed.presentation.comments,
        original.presentation.comments
    );
    assert_eq!(
        installed.presentation.group_pins,
        original.presentation.group_pins
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_attachments_reverse_locators_and_existing_delete_replay_share_roots() {
    let (asset, document, target, ready, comment, parent, child) = fixture();
    let before = encode_program(&document).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    assert_current(&body, &document, target);
    let GraphTarget::Definition { graph, .. } = target;
    let definition = document.attachment.inline_definition().unwrap();
    let refs = &state(&body).current_members.references;
    let locations = refs.node_refs((graph, ready)).unwrap();
    assert!(
        locations
            .get(&node_indexes::AttachmentRef::Comment(comment))
            .is_some()
    );
    assert!(
        locations
            .get(&node_indexes::AttachmentRef::Group(parent))
            .is_some()
    );
    assert!(
        locations
            .get(&node_indexes::AttachmentRef::Group(child))
            .is_some()
    );
    for handler in &definition.handlers {
        assert!(
            locations
                .get(&node_indexes::AttachmentRef::Handler(handler.id))
                .is_some()
        );
    }
    for event in definition
        .events
        .iter()
        .filter(|event| event.entry == Some(ready))
    {
        assert!(
            locations
                .get(&node_indexes::AttachmentRef::EventEntry(event.id))
                .is_some()
        );
    }
    let pin = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == ready)
        .unwrap()
        .pins[0];
    assert!(
        refs.pin_refs(graph, ready, pin)
            .unwrap()
            .get(&child)
            .is_some()
    );
    assert!(
        refs.group_children(graph, parent)
            .unwrap()
            .get(&child)
            .is_some()
    );
    let retained = working_definition_from_state(body.as_ref()).unwrap();
    let action = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, ready),
        operation: name("blueprint.node_delete"),
        arguments: BTreeMap::new(),
        expected_revision: Some(0),
        dry_run: false,
    };
    // This phase deliberately retains the original bounded full-topology delete
    // producer. The new current roots must follow its actual accepted result.
    let prepared = body.prepare_action(asset, 0, &action).unwrap().unwrap();
    let deleted = body.transition(&prepared.delta, false).unwrap();
    let after = decode_program(&deleted.encode()).unwrap();
    assert_current(&deleted, &after, target);
    assert!(
        state(&deleted)
            .current_members
            .references
            .node_refs((graph, ready))
            .is_none()
    );
    assert_eq!(
        retained.graph(target).unwrap().node(ready).unwrap().id,
        ready
    );
    assert_eq!(retained.materialize(), *definition);
    let cold = open_program(asset, &deleted.encode()).unwrap().unwrap();
    assert_current(&cold, &after, target);
    let undone = cold.transition(&prepared.delta, true).unwrap();
    assert_current(&undone, &document, target);
    let redone = undone.transition(&prepared.delta, false).unwrap();
    assert_current(&redone, &after, target);
    let upper = node_budget::opening_analysis(
        &before,
        state(&body).base.environment.as_ref().unwrap(),
        |_| Ok(()),
    )
    .unwrap()
    .0;
    assert!(upper.resident_bytes >= state(&body).retained_native);
}
