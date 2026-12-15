use super::*;
use blueprint_definition::{BlueprintDefinition, ConnectionData};

#[test]
fn paging_effect_structure_preserves_unaffected_node_pages() {
    let mut ids = SequenceIdGenerator::new(990_000);
    let asset = ids.generate();
    let (bytes, _) = build_effect_with_embedded_blueprint(&mut ids, asset, 96);
    let doc = AssetDocument::decode(&bytes).unwrap();
    let AssetData::Effect(effect) = &doc.data else {
        unreachable!()
    };
    let attachment = effect.attachment.as_ref().unwrap().clone();
    exercise_structure(
        &mut ids,
        asset,
        &EffectAdapter::new(),
        effect_asset_kind(),
        attachment,
        |attachment| {
            let mut doc = doc.clone();
            let AssetData::Effect(effect) = &mut doc.data else {
                unreachable!()
            };
            effect.attachment = Some(attachment);
            doc.encode().unwrap()
        },
        |bytes| {
            let doc = AssetDocument::decode(bytes).unwrap();
            let AssetData::Effect(effect) = doc.data else {
                unreachable!()
            };
            effect.attachment.unwrap()
        },
    );
}

#[test]
fn paging_scene_structure_preserves_unaffected_node_pages() {
    let mut ids = SequenceIdGenerator::new(991_000);
    let asset = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let mut doc = SceneDocument::new("Structure");
    doc.create_entity(&mut ids, None, "Root").unwrap();
    let attachment = attachment(&mut ids, asset);
    exercise_structure(
        &mut ids,
        asset,
        &adapter,
        AssetKind::Scene,
        attachment,
        |attachment| {
            let mut doc = doc.clone();
            doc.attachment = Some(attachment);
            adapter.encode(&doc).unwrap()
        },
        |bytes| adapter.decode(bytes).unwrap().attachment.unwrap(),
    );
}

#[test]
fn paging_prefab_structure_preserves_unaffected_node_pages() {
    let mut ids = SequenceIdGenerator::new(992_000);
    let asset = ids.generate();
    let adapter = PrefabProjectAdapter::new();
    let mut scene = SceneDocument::new("Structure");
    let root = scene.create_entity(&mut ids, None, "Root").unwrap();
    let doc = PrefabDocument {
        schema_id: "cell.prefab".into(),
        schema_version: scene.schema_version,
        root,
        scene,
    };
    let attachment = attachment(&mut ids, asset);
    exercise_structure(
        &mut ids,
        asset,
        &adapter,
        AssetKind::Prefab,
        attachment,
        |attachment| {
            let mut doc = doc.clone();
            doc.scene.attachment = Some(attachment);
            adapter.encode(&doc).unwrap()
        },
        |bytes| adapter.decode(bytes).unwrap().scene.attachment.unwrap(),
    );
}

fn attachment<R, L>(ids: &mut SequenceIdGenerator, asset: AssetId) -> BehaviorAttachment<R, L> {
    let (definition, _) = build_inline_definition(ids, asset, 96);
    BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Inline {
            definition: Box::new(definition),
        },
        slot: BehaviorSlot::default(),
    }
}

fn inline<R, L>(attachment: &mut BehaviorAttachment<R, L>) -> &mut BlueprintDefinition {
    let BehaviorSource::Inline { definition } = &mut attachment.source else {
        unreachable!()
    };
    definition
}

fn exercise_structure<R: Clone, L: Clone>(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    adapter: &dyn ProjectDomainAdapter,
    kind: AssetKind,
    mut attachment: BehaviorAttachment<R, L>,
    encode: impl Fn(BehaviorAttachment<R, L>) -> Vec<u8>,
    decode: impl Fn(&[u8]) -> BehaviorAttachment<R, L>,
) {
    let definition = inline(&mut attachment);
    let graph = &mut definition.graphs[0];
    let scope = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let data = &mut graph.data;
    let deleted = data.nodes[0].id;
    let last = data.nodes.last().unwrap().id;
    let target = node_semantic_ref(asset.into_raw(), scope, deleted);
    let add_id = data.nodes[2].id;
    data.nodes[2] = NodeData::new(add_id, NodeTemplate::Add);
    for from_node in &data.nodes[..2] {
        data.connections.push(ConnectionData {
            from_node: from_node.id,
            from_pin: from_node.pins[0],
            to_node: add_id,
            to_pin: data.nodes[2].pins[data.connections.len()],
        });
    }
    data.presentation.nodes.get_mut(&last).unwrap().position[0] = -0.0;

    let initial = encode(attachment.clone());
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let node_role = if kind == effect_asset_kind() { 5 } else { 7 };

    let unaffected: Vec<_> = pages
        .groups
        .iter()
        .filter(|group| group.role == node_role && group.first > deleted.to_bytes())
        .cloned()
        .collect();
    assert!(unaffected.len() >= 2);
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    );
    let mut request = SemanticActionRequest {
        request_id: ids.generate(),
        target,
        operation: n("blueprint.node_delete"),
        expected_revision: Some(0),
        dry_run: false,
        arguments: BTreeMap::new(),
    };
    let changes = adapter
        .prepare_document_page_changes(asset, 0, &source, &pages, &request, &context)
        .unwrap();
    let data = &mut inline(&mut attachment).graphs[0].data;
    data.nodes.remove(0);
    data.presentation.nodes.remove(&deleted);
    data.connections.remove(0);
    let expected = encode(attachment.clone());
    assert!(changes.candidate.encode() == expected);
    assert!(changes.candidate.encoded_size_upper_bound() >= expected.len());
    apply_splices_to_pages(&mut pages, changes.splices);
    let stable = unaffected
        .iter()
        .filter(|old| {
            pages.groups.iter().any(|page| {
                page.role == old.role
                    && page.first == old.first
                    && page.last == old.last
                    && page.chunks == old.chunks
            })
        })
        .count();

    request.request_id = ids.generate();
    request.expected_revision = Some(1);
    let source = changes.candidate;
    assert!(
        adapter
            .prepare_document_page_changes(asset, 1, &source, &pages, &request, &context,)
            .is_err()
    );
    assert!(source.encode() == expected);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == expected
    );

    request.request_id = ids.generate();
    request.target = blueprint_editor::graph_semantic_ref(asset.into_raw(), scope);
    request.operation = n("blueprint.node_create");
    request.arguments = BTreeMap::from([
        (
            n("blueprint.node_kind"),
            SemanticValue::Text("blueprint.data.float".into()),
        ),
        (n("blueprint.position_x"), SemanticValue::Number(151.0)),
        (n("blueprint.position_y"), SemanticValue::Number(275.0)),
    ]);
    let changes = adapter
        .prepare_document_page_changes(asset, 1, &source, &pages, &request, &context)
        .unwrap();
    let mut decoded = decode(&changes.candidate.encode());
    let appended = inline(&mut decoded).graphs[0].data.nodes.last().unwrap().id;
    assert_ne!(appended, deleted);
    assert_ne!(appended, last);
    inline(&mut attachment).graphs[0]
        .data
        .push_node(NodeData::new(appended, NodeTemplate::Float), [151.0, 275.0]);
    let expected = encode(attachment.clone());
    assert!(changes.candidate.encode() == expected);
    apply_splices_to_pages(&mut pages, changes.splices);

    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    assert!(source.encode() == expected);
    let target = node_semantic_ref(asset.into_raw(), scope, appended);
    let request = move_request(ids, &target, 2, 0);
    let changes = adapter
        .prepare_document_page_changes(asset, 2, &source, &pages, &request, &context)
        .unwrap();
    inline(&mut attachment).graphs[0]
        .data
        .presentation
        .nodes
        .get_mut(&appended)
        .unwrap()
        .position = [100.0, 200.0];
    let expected = encode(attachment);
    assert!(changes.candidate.encode() == expected);
    assert!(changes.candidate.encoded_size_upper_bound() >= expected.len());
    apply_splices_to_pages(&mut pages, changes.splices);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == expected
    );

    assert_eq!(
        stable,
        unaffected.len(),
        "deleting an early node rewrote later node pages"
    );
}
