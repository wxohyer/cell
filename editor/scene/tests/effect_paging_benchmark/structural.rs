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
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let definition = inline(&mut attachment);
    let graph = &mut definition.graphs[0];
    let scope = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let data = &mut graph.data;
    let deleted = data.nodes[0].id;
    let last = data.nodes.last().unwrap().id;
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
    let project = ids.generate();
    let authority = ids.generate();
    let session = ids.generate();
    let mut source = source;
    let mut created = None;
    let mut created_ids = Vec::new();
    for (step, action) in [
        "delete", "move", "create", "move", "delete", "create", "move", "delete",
    ]
    .into_iter()
    .enumerate()
    {
        let revision = step as u64;
        let context = ProjectDomainPrepareContext::new(
            project,
            asset,
            authority,
            ProjectEditCursor {
                session,
                seq: revision + 1,
            },
        );
        let mut before_attachment = attachment.clone();
        let removed_edge = (step == 0)
            .then(|| inline(&mut before_attachment).graphs[0].data.connections[0].clone());
        let before = encode(attachment.clone());
        let node = match (action, created) {
            ("delete", _) if step == 0 => deleted,
            ("delete" | "move", Some(id)) => id,
            _ => last,
        };
        let node_ref = node_semantic_ref(asset.into_raw(), scope, node);
        let request = match action {
            "move" => move_request(ids, &node_ref, revision, step),
            "delete" => SemanticActionRequest {
                request_id: ids.generate(),
                target: node_ref,
                operation: n("blueprint.node_delete"),
                expected_revision: Some(revision),
                dry_run: false,
                arguments: BTreeMap::new(),
            },
            "create" => SemanticActionRequest {
                request_id: ids.generate(),
                target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
                operation: n("blueprint.node_create"),
                expected_revision: Some(revision),
                dry_run: false,
                arguments: BTreeMap::from([
                    (
                        n("blueprint.node_kind"),
                        SemanticValue::Text("blueprint.data.float".into()),
                    ),
                    (n("blueprint.position_x"), SemanticValue::Number(151.0)),
                    (n("blueprint.position_y"), SemanticValue::Number(275.0)),
                ]),
            },
            _ => unreachable!(),
        };
        let changes = adapter
            .prepare_document_page_changes(asset, revision, &source, &pages, &request, &context)
            .unwrap();
        let candidate = changes.candidate.encode();
        let data = &mut inline(&mut attachment).graphs[0].data;
        match action {
            "delete" => {
                data.nodes.retain(|record| record.id != node);
                data.presentation.nodes.remove(&node).unwrap();
                data.connections
                    .retain(|edge| edge.from_node != node && edge.to_node != node);
                created = None;
            }
            "move" => {
                data.presentation.nodes.get_mut(&node).unwrap().position =
                    [100.0 + step as f32 * 4.0, 200.0 + step as f32 * 2.0];
            }
            "create" => {
                let mut decoded = decode(&candidate);
                let id = inline(&mut decoded).graphs[0].data.nodes.last().unwrap().id;
                assert_ne!(id, deleted);
                assert!(!data.nodes.iter().any(|record| record.id == id));
                data.push_node(NodeData::new(id, NodeTemplate::Float), [151.0, 275.0]);
                assert!(!created_ids.contains(&id));
                created_ids.push(id);
                created = Some(id);
            }
            _ => unreachable!(),
        }
        let expected = encode(attachment.clone());
        assert!(candidate == expected, "{kind:?} step {step} working bytes");
        assert_eq!(changes.candidate.encoded_size_upper_bound(), expected.len());
        let before_snapshot = adapter
            .query_snapshot_with_project(project, asset, &before, revision)
            .unwrap();
        let after_snapshot = adapter
            .query_snapshot_with_project(project, asset, &expected, revision + 1)
            .unwrap();
        let forward = diff_complete_snapshots(&before_snapshot, &after_snapshot).unwrap();
        let reverse = diff_complete_snapshots(&after_snapshot, &before_snapshot).unwrap();
        for (actual, oracle, backward) in [
            (&changes.result.diff, forward, false),
            (&changes.result.reverse_diff, reverse, true),
        ] {
            for change in &actual.changes {
                if let SemanticChange::PropertyChanged { property, .. } = change {
                    assert!(
                        !matches!(
                            property.as_str(),
                            "behavior.attachment_record"
                                | "behavior.graph_record"
                                | "scene.attachment"
                                | "prefab.attachment"
                                | "effect.document"
                                | "behavior.node_order"
                        ),
                        "{kind:?} step {step} {action} reverse={backward}: full record {property}"
                    );
                }
            }
            if let Some(edge) = &removed_edge {
                let record = Some(SemanticValue::Text(serde_json::to_string(edge).unwrap()));
                let (before, after) = if backward {
                    (None, record)
                } else {
                    (record, None)
                };
                let target = blueprint_editor::graph_address::connection_record_semantic_ref(
                    asset.into_raw(),
                    scope,
                    edge,
                );
                assert!(
                    actual.changes.contains(&SemanticChange::PropertyChanged {
                        target,
                        property: n("behavior.connection_record"),
                        before,
                        after,
                    }),
                    "{kind:?} step {step} reverse={backward}: missing exact connection record"
                );
            }
            for expected_change in oracle.changes.iter().filter(|change| {
                !matches!(change, SemanticChange::PropertyChanged { property, .. } if matches!(
                    property.as_str(),
                    "behavior.omitted_large_values" | "behavior.graph_record_bytes"
                    | "effect.document" | "behavior.node_order"
                ))
            }) {
                if let SemanticChange::NodeAdded { node } = expected_change {
                    let mut expected_node = node.clone();
                    expected_node.relations.retain(|relation| {
                        if relation.kind.as_str() == "blueprint.connected_to" {
                            assert!(actual.changes.contains(&SemanticChange::RelationAdded {
                                relation: relation.clone(),
                            }));
                            false
                        } else {
                            true
                        }
                    });
                    let actual_node = actual
                        .changes
                        .iter()
                        .find_map(|change| match change {
                            SemanticChange::NodeAdded { node }
                                if node.reference == expected_node.reference =>
                            {
                                Some(node)
                            }
                            _ => None,
                        })
                        .expect("missing node or pin row");
                    let mut actual_node = actual_node.clone();
                    // Prefab query rows expose operation IDs as display labels.
                    for node in [&mut actual_node, &mut expected_node] {
                        for affordance in &mut node.affordances {
                            assert!(!affordance.label.is_empty());
                            affordance.label = affordance.operation.as_str().to_owned();
                            for parameter in &mut affordance.parameters {
                                assert!(!parameter.label.is_empty());
                                parameter.label = parameter.name.as_str().to_owned();
                            }
                        }
                    }
                    assert_eq!(
                        actual_node, expected_node,
                        "{kind:?} step {step} {action} reverse={backward}"
                    );
                    continue;
                }
                assert!(
                    actual.changes.contains(expected_change),
                    "{kind:?} step {step} {action} reverse={backward}: missing {expected_change:?}"
                );
            }
            if action != "move" {
                let (rows, affected, removed) = if action == "delete" {
                    (
                        &inline(&mut before_attachment).graphs[0].data.nodes,
                        node,
                        true,
                    )
                } else {
                    (
                        &inline(&mut attachment).graphs[0].data.nodes,
                        created.unwrap(),
                        false,
                    )
                };
                let index = rows.iter().position(|row| row.id == affected).unwrap();
                let previous = index.checked_sub(1).map(|i| rows[i].id);
                let next = rows.get(index + 1).map(|row| row.id);
                let anchor = Some(SemanticValue::Text(
                    serde_json::json!({"previous": previous, "next": next}).to_string(),
                ));
                let (before, after) = if removed != backward {
                    (anchor, None)
                } else {
                    (None, anchor)
                };
                assert!(
                    actual.changes.contains(&SemanticChange::PropertyChanged {
                        target: node_semantic_ref(asset.into_raw(), scope, affected),
                        property: n("behavior.node_order_anchor"),
                        before,
                        after,
                    }),
                    "{kind:?} step {step} reverse={backward}: missing exact order anchor"
                );
            }
            if action == "move" {
                let old = &inline(&mut before_attachment).graphs[0]
                    .data
                    .presentation
                    .nodes[&node];
                let new = &inline(&mut attachment).graphs[0].data.presentation.nodes[&node];
                let (from, to) = if backward { (new, old) } else { (old, new) };
                assert!(actual.changes.contains(&SemanticChange::PropertyChanged {
                    target: node_semantic_ref(asset.into_raw(), scope, node),
                    property: n("behavior.node_presentation"),
                    before: Some(SemanticValue::Text(serde_json::to_string(from).unwrap())),
                    after: Some(SemanticValue::Text(serde_json::to_string(to).unwrap())),
                }));
            }
        }
        apply_splices_to_pages(&mut pages, changes.splices);
        assert!(
            adapter
                .open_document_pages(asset, &kind, &pages)
                .unwrap()
                .encode()
                == expected,
            "{kind:?} step {step} reopened bytes"
        );
        source = changes.candidate;
        if step == 0 {
            assert!(
                unaffected.iter().all(|old| pages.groups.iter().any(|page| {
                    page.role == old.role
                        && page.first == old.first
                        && page.last == old.last
                        && page.chunks == old.chunks
                })),
                "deleting an early node rewrote later node pages"
            );
            let mut retry = request;
            retry.request_id = ids.generate();
            retry.expected_revision = Some(1);
            assert!(
                adapter
                    .prepare_document_page_changes(asset, 1, &source, &pages, &retry, &context)
                    .is_err()
            );
            assert!(source.encode() == expected);
        }
    }
}
