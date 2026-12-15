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
