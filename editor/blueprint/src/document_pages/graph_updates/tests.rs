use super::*;
use crate::{ConnectionData, NodeProperty, NodeTemplate};

fn raw(byte: u8) -> cell_id::CellId {
    cell_id::CellId::from_bytes([byte; 16]).unwrap()
}

fn node(id: u8) -> NodeData {
    let mut value = NodeData::new(NodeId::from_raw(raw(id)), NodeTemplate::Float);
    value.property = NodeProperty::Float(0.);
    value
}

// Interleave the two graphs' keys so all node groups have multiple owners.
fn fixture() -> (AssetId, Vec<GraphDefinition>, Vec<ProjectDocumentPageGroup>) {
    let asset = AssetId::from_raw(raw(250));
    let graphs: Vec<_> = [2, 1]
        .into_iter()
        .map(|seed| {
            let mut data = GraphData::default();
            for i in 0..40 {
                let id = seed + i * 2;
                let record = if id == 1 {
                    NodeData::new(NodeId::from_raw(raw(id)), NodeTemplate::Add)
                } else {
                    node(id)
                };
                data.push_node(record, [i as f32, 0.]);
            }
            GraphDefinition {
                id: GraphId::from_raw(raw(100 + seed)),
                name: format!("graph {seed}"),
                locals: vec![],
                data,
            }
        })
        .collect();
    let pages = encode_definition_graph_pages(asset, graphs.clone(), &[]).unwrap();
    (asset, graphs, pages)
}

fn update(
    asset: AssetId,
    before: &[GraphDefinition],
    after: &[GraphDefinition],
    pages: &[ProjectDocumentPageGroup],
) -> Vec<ProjectDocumentPageGroup> {
    let updated = update_definition_graph_pages(asset, before, after, pages).unwrap();
    let order = after.iter().map(|g| g.id).collect();
    let reopened = decode_definition_graph_pages(asset, order, &updated).unwrap();
    assert_eq!(
        serde_json::to_vec(&reopened).unwrap(),
        serde_json::to_vec(after).unwrap()
    );
    updated
}

fn shared(before: &[ProjectDocumentPageGroup], after: &[ProjectDocumentPageGroup]) -> usize {
    before
        .iter()
        .filter(|old| {
            after
                .iter()
                .any(|new| Arc::ptr_eq(&old.chunks, &new.chunks))
        })
        .count()
}

#[test]
fn signed_zero_changes_only_the_owning_page_and_stale_before_is_rejected() {
    let (asset, before, pages) = fixture();
    let mut after = before.clone();
    after[0].data.nodes[0].property = NodeProperty::Float(-0.);
    assert_eq!(before, after);
    let changed = update(asset, &before, &after, &pages);
    assert_eq!(shared(&pages, &changed), pages.len() - 1);
    assert!(update_definition_graph_pages(asset, &after, &before, &pages).is_err());

    let mut moved = after.clone();
    let id = moved[1].data.nodes[0].id;
    moved[1]
        .data
        .presentation
        .nodes
        .get_mut(&id)
        .unwrap()
        .position[0] = -0.;
    let updated = update(asset, &after, &moved, &changed);
    assert_eq!(shared(&changed, &updated), changed.len() - 1);
}

#[test]
fn deleting_a_row_then_appending_preserves_gaps_and_neighbouring_pages() {
    let (asset, before, pages) = fixture();
    let mut deleted = before.clone();
    let id = deleted[0].data.nodes.remove(0).id;
    deleted[0].data.presentation.nodes.remove(&id);
    let sparse = update(asset, &before, &deleted, &pages);
    assert_eq!(shared(&pages, &sparse), pages.len() - 1);

    let mut added = deleted.clone();
    added[0].data.nodes.push(node(200));
    let appended = update(asset, &deleted, &added, &sparse);
    assert_eq!(shared(&sparse, &appended), sparse.len() - 1);
    let rows = decode_nodes(asset, appended.last().unwrap()).unwrap();
    assert_eq!(rows.last().unwrap().ordinal, 40);
}

#[test]
fn topology_change_shares_all_node_groups_including_across_inventory_reorder() {
    let (asset, before, pages) = fixture();
    let mut after = before.clone();
    let data = &mut after[1].data;
    data.connections.push(ConnectionData {
        from_node: data.nodes[1].id,
        from_pin: data.nodes[1].pins[0],
        to_node: data.nodes[0].id,
        to_pin: data.nodes[0].pins[0],
    });
    data.validate(DefinitionLimits::default()).unwrap();
    after.reverse();
    let updated = update(asset, &before, &after, &pages);
    assert_eq!(shared(&pages, &updated), pages.len() - 1);
    assert!(
        updated
            .iter()
            .zip(&pages)
            .all(|(a, b)| a.role != NODE || Arc::ptr_eq(&a.chunks, &b.chunks))
    );
}

#[test]
fn graph_add_remove_and_middle_insert_reopen_in_author_order() {
    let (asset, before, pages) = fixture();
    let mut after = before.clone();
    after.remove(0);
    after[0].data.nodes.insert(1, node(201));
    after[0].data.nodes.swap(2, 35);
    let updated = update(asset, &before, &after, &pages);
    let restored = update(asset, &after, &before, &updated);
    let unchanged = update(asset, &before, &before, &restored);
    assert_eq!(shared(&restored, &unchanged), restored.len());
}

#[test]
fn transfer_delete_and_append_across_graphs_preserves_shared_page_owners() {
    let (asset, before, pages) = fixture();
    let mut after = before.clone();
    // The receiving graph has the lower GraphId and is visited first.
    let source = &mut after[0].data;
    let mut moved = source.nodes.remove(0);
    let position = source.presentation.nodes.remove(&moved.id).unwrap();
    moved.title = "transferred".into();
    let deleted = source.nodes.remove(0);
    source.presentation.nodes.remove(&deleted.id);
    source.nodes.push(node(202));
    let destination = &mut after[1].data;
    destination.presentation.nodes.insert(moved.id, position);
    destination.nodes.push(moved);
    let updated = update(asset, &before, &after, &pages);
    assert_eq!(shared(&pages, &updated), pages.len() - 2);
    // Reverse the direction with both deletions and a middle insertion.
    update(asset, &after, &before, &updated);
}

#[test]
fn standalone_wire_edits_reopen_in_order_and_share_unaffected_topology_pages() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectDomainAdapter, ProjectEditCursor};

    const TOPOLOGY_ROLE: u8 = 4;

    struct FixtureBudget;
    impl ProjectDomainPreparationBudget for FixtureBudget {
        fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<()> {
            Ok(())
        }
    }

    let mut ids = SequenceIdGenerator::new(53_927_000);
    let asset: AssetId = ids.generate();
    let mut document =
        crate::decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
        unreachable!()
    };
    let graph = GraphTarget::Definition {
        definition: definition.id,
        graph: document.main_graph,
    };
    let data = &mut definition.graphs[0].data;
    for ordinal in 0..256 {
        let source = NodeData::new(ids.generate(), NodeTemplate::Float);
        let sink = NodeData::new(ids.generate(), NodeTemplate::Add);
        let wire = ConnectionData {
            from_node: source.id,
            from_pin: source.pins[0],
            to_node: sink.id,
            to_pin: sink.pins[0],
        };
        data.push_node(source, [0., ordinal as f32]);
        data.push_node(sink, [100., ordinal as f32]);
        data.connections.push(wire);
    }
    // Order is part of the author document, independently of the page keys.
    data.connections.reverse();
    let original = data.connections.clone();
    let selected = original[59].clone();
    let retired_route = ids.generate();
    let surviving_route = ids.generate();
    for (id, connection) in [
        (retired_route, selected.clone()),
        (surviving_route, original[15].clone()),
    ] {
        data.presentation.routes.insert(
            id,
            crate::WireRoute {
                id,
                connection,
                points: vec![[16., 32.], [48., 64.]],
                name: None,
            },
        );
    }
    let original_nodes: Vec<_> = data.nodes.iter().map(|node| node.id).collect();
    let surviving_routes = BTreeMap::from([(
        surviving_route,
        data.presentation.routes[&surviving_route].clone(),
    )]);
    let adapter = crate::BlueprintProjectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = AssetKind::Blueprint;
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &crate::encode_program(&document).unwrap())
        .unwrap();
    let mut tampered = pages.clone();
    let group = tampered
        .groups
        .iter_mut()
        .find(|group| group.role == TOPOLOGY_ROLE && group.first < group.last)
        .unwrap();
    // Keep the inventory sorted and the payload valid, but misstate its key range.
    group.last = group.first;
    tampered.validate_payload_extent(MAX_BODY).unwrap();
    assert!(
        adapter
            .open_document_pages(asset, &kind, &tampered)
            .is_err()
    );

    let mut incomplete = pages.clone();
    let missing = incomplete
        .groups
        .iter()
        .position(|group| group.role == TOPOLOGY_ROLE)
        .unwrap();
    incomplete.groups.remove(missing);
    incomplete.validate_payload_extent(MAX_BODY).unwrap();
    assert!(
        adapter
            .open_document_pages(asset, &kind, &incomplete)
            .is_err()
    );

    // The terminal wire has no successor, so giving it its own key as a
    // predecessor creates a cycle without duplicating another predecessor.
    let tail = original.last().unwrap();
    let tail_json = serde_json::to_value(tail).unwrap();
    let identity = crate::BlueprintDefinitionRecordKey::Wire(
        document.main_graph,
        tail.from_node,
        tail.from_pin,
        tail.to_node,
        tail.to_pin,
    );
    let identity = serde_json::to_vec(&identity).unwrap();
    let digest = db::BlobId::for_bytes(&identity);
    let own_key = &digest.as_bytes()[..16];
    let mut cyclic = pages.clone();
    let (page, mut bytes, old_previous) = cyclic
        .groups
        .iter_mut()
        .filter(|page| page.role == TOPOLOGY_ROLE)
        .find_map(|page| {
            let bytes = page
                .decode_payload(asset, FORMAT, VERSION, MAX_BODY)
                .unwrap();
            let rows: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
            let wire = rows
                .iter()
                .map(|row| &row["value"]["wire"])
                .find(|wire| wire["edge"] == tail_json)?;
            let old_previous = format!(r#""previous":{}"#, wire["previous"]);
            let bytes = bytes.into_owned();
            Some((page, bytes, old_previous))
        })
        .unwrap();
    // Replace just this value to preserve the exact canonical JSON field order.
    let start = bytes
        .windows(old_previous.len())
        .position(|window| window == old_previous.as_bytes())
        .unwrap();
    let new_previous = format!(r#""previous":{}"#, serde_json::to_string(own_key).unwrap());
    bytes.splice(start..start + old_previous.len(), new_previous.bytes());
    *page = ProjectDocumentPageGroup::encode_payload(
        asset,
        FORMAT,
        VERSION,
        (page.role, page.first, page.last),
        &bytes,
        MAX_BODY,
    )
    .unwrap();
    cyclic.validate_payload_extent(MAX_BODY).unwrap();
    let error = adapter
        .open_document_pages(asset, &kind, &cyclic)
        .err()
        .expect("an isolated wire cycle must prevent opening the Program");
    assert_eq!(error.message, "incomplete or cyclic topology");

    let mut working = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let source_pin = crate::pin_semantic_ref(
        asset.into_raw(),
        graph,
        selected.from_node,
        selected.from_pin,
    );
    let sink_pin =
        crate::pin_semantic_ref(asset.into_raw(), graph, selected.to_node, selected.to_pin);
    let project = ids.generate();
    let session = ids.generate();

    let mut expected = original;
    expected.remove(59);
    for (revision, (operation, target, arguments)) in [
        (
            "blueprint.pin_disconnect",
            sink_pin.clone(),
            BTreeMap::new(),
        ),
        (
            "blueprint.pin_connect",
            source_pin,
            BTreeMap::from([(
                "blueprint.target_pin".parse().unwrap(),
                SemanticValue::Reference(Box::new(sink_pin)),
            )]),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = revision as u64;
        let before = pages.clone();
        let context = ProjectDomainPrepareContext::new(
            project,
            asset,
            ids.generate(),
            ProjectEditCursor {
                session,
                seq: revision + 1,
            },
        );
        let edit = adapter
            .prepare_document_page_changes(
                asset,
                revision,
                &working,
                &pages,
                &SemanticActionRequest {
                    request_id: ids.generate(),
                    operation: operation.parse().unwrap(),
                    target,
                    arguments,
                    expected_revision: Some(revision),
                    dry_run: false,
                },
                &context,
            )
            .unwrap();
        assert!(!edit.result.diff.changes.is_empty());
        assert!(!edit.result.reverse_diff.changes.is_empty());
        for splice in edit.splices.into_iter().rev() {
            assert!(
                pages.groups[splice.start..splice.start + splice.remove]
                    .iter()
                    .chain(&splice.insert)
                    .all(|group| matches!(group.role, GRAPH | TOPOLOGY_ROLE))
            );
            pages
                .groups
                .splice(splice.start..splice.start + splice.remove, splice.insert);
        }
        let topology: Vec<_> = before
            .groups
            .iter()
            .filter(|group| group.role == TOPOLOGY_ROLE)
            .cloned()
            .collect();
        assert!(topology.len() >= 6);
        let shared_topology = shared(&topology, &pages.groups);
        assert!(shared_topology < topology.len());
        assert!(shared_topology >= topology.len() - 3);
        let stable: Vec<_> = before
            .groups
            .iter()
            .filter(|group| matches!(group.role, SHELL | NODE))
            .cloned()
            .collect();
        assert!(stable.iter().any(|group| group.role == NODE));
        assert_eq!(shared(&stable, &pages.groups), stable.len());
        let old_header = before
            .groups
            .iter()
            .find(|group| group.role == GRAPH)
            .unwrap();
        let new_header = pages
            .groups
            .iter()
            .find(|group| group.role == GRAPH)
            .unwrap();
        assert_ne!(old_header.chunks, new_header.chunks);

        working = adapter.open_document_pages(asset, &kind, &pages).unwrap();
        assert_eq!(working.encode(), edit.candidate.encode());
        if revision == 1 {
            expected.push(selected.clone());
        }
        let reopened = crate::decode_program(&working.encode()).unwrap();
        let data = reopened
            .attachment
            .inline_definition()
            .unwrap()
            .graph(reopened.main_graph)
            .unwrap();
        assert_eq!(data.connections, expected);
        assert_eq!(data.presentation.routes, surviving_routes);
        assert!(
            data.nodes
                .iter()
                .map(|node| node.id)
                .eq(original_nodes.iter().copied())
        );
    }
}

fn graph_with_wires_and_comment() -> GraphDefinition {
    let mut data = GraphData::default();
    for index in 0..64 {
        let source = node(1 + index * 2);
        let sink = NodeData::new(NodeId::from_raw(raw(2 + index * 2)), NodeTemplate::Add);
        data.connections.push(ConnectionData {
            from_node: source.id,
            from_pin: source.pins[0],
            to_node: sink.id,
            to_pin: sink.pins[0],
        });
        data.push_node(source, [0., f32::from(index) * 24.]);
        data.push_node(sink, [80., f32::from(index) * 24.]);
    }
    data.connections.reverse();
    let comment = crate::PresentationId::from_raw(raw(230));
    data.presentation.comments.insert(
        comment,
        crate::CommentBox {
            id: comment,
            title: "Inputs".into(),
            position: [-24., -24.],
            size: [300., 200.],
            color: [0.1, 0.2, 0.3, 1.],
            members: vec![data.nodes[1].id, data.nodes[0].id],
        },
    );
    GraphDefinition {
        id: GraphId::from_raw(raw(240)),
        name: "Ordered connections".into(),
        locals: Vec::new(),
        data,
    }
}

#[test]
fn topology_keeps_ranges_when_crossing_back_below_threshold() {
    let asset = AssetId::from_raw(raw(250));
    let mut small = graph_with_wires_and_comment();
    let added = small.data.connections[31].clone();
    small.data.connections.truncate(31);
    let mut large = small.clone();
    large.data.connections.push(added);
    for graph in [&small, &large] {
        graph.data.validate(DefinitionLimits::default()).unwrap();
    }
    let small = [small];
    let large = [large];
    let original = encode_definition_graph_pages(asset, small.to_vec(), &[]).unwrap();
    assert!(!original.iter().any(|page| page.role == topology::ROLE));

    let promoted = update(asset, &small, &large, &original);
    assert!(promoted.iter().any(|page| page.role == topology::ROLE));
    assert_eq!(shared(&original, &promoted), original.len() - 1);

    let shrunk = update(asset, &large, &small, &promoted);
    assert!(shrunk.iter().any(|page| page.role == topology::ROLE));
    assert_eq!(shared(&original, &shrunk), original.len() - 1);
    let regrown = update(asset, &small, &large, &shrunk);
    assert_eq!(regrown[0].chunks, promoted[0].chunks);
    assert_eq!(shared(&original, &regrown), original.len() - 1);
}

#[test]
fn first_edit_promotes_legacy_large_topology_and_preserves_author_order() {
    let asset = AssetId::from_raw(raw(250));
    let graph = graph_with_wires_and_comment();
    graph.data.validate(DefinitionLimits::default()).unwrap();

    let mut legacy = vec![topology_group(asset, &graph).unwrap()];
    legacy.extend(
        encode_definition_graph_pages(asset, vec![graph.clone()], &[])
            .unwrap()
            .into_iter()
            .filter(|page| page.role == NODE),
    );
    let reopened = decode_definition_graph_pages(asset, vec![graph.id], &legacy).unwrap();
    assert_eq!(reopened, vec![graph.clone()]);

    let mut edited = graph.clone();
    edited.data.connections.remove(27);
    edited.data.validate(DefinitionLimits::default()).unwrap();
    let paged = update(asset, &[graph], &[edited], &legacy);
    assert_eq!(
        paged
            .iter()
            .filter(|page| page.role == topology::ROLE)
            .count(),
        2,
    );
    assert_eq!(shared(&legacy, &paged), legacy.len() - 1);
}
