use super::*;

#[test]
fn paging_rejects_scene_missing_entity_pages() {
    let mut ids = SequenceIdGenerator::new(918_000);
    let asset = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("Missing entity");
    scene.create_entity(&mut ids, None, "Root").unwrap();
    let mut pages = adapter
        .encode_document_pages(asset, &AssetKind::Scene, &adapter.encode(&scene).unwrap())
        .unwrap();
    pages.groups.retain(|group| group.role != 2);
    assert!(
        adapter
            .open_document_pages(asset, &AssetKind::Scene, &pages)
            .is_err()
    );
}

#[test]
fn paging_rejects_noncanonical_effect_shell_at_payload_limit() {
    use cell_3d::asset::MAX_DESCRIPTOR_BYTES;
    let asset = SequenceIdGenerator::new(919_000).generate();
    let adapter = EffectAdapter::new();
    let kind = effect_asset_kind();
    let mut pages = adapter
        .encode_document_pages(asset, &kind, CAMPFIRE)
        .unwrap();
    assert_eq!(pages.groups.len(), 1);
    let shell = &mut pages.groups[0];
    let mut payload = shell
        .decode_payload(asset, *b"CFXD", 1, MAX_DESCRIPTOR_BYTES)
        .unwrap()
        .into_owned();
    payload.resize(MAX_DESCRIPTOR_BYTES, b' ');
    *shell = ProjectDocumentPageGroup::encode_payload(
        asset,
        *b"CFXD",
        1,
        (shell.role, shell.first, shell.last),
        &payload,
        MAX_DESCRIPTOR_BYTES,
    )
    .unwrap();
    assert!(adapter.open_document_pages(asset, &kind, &pages).is_err());
}

fn prepare_context(ids: &mut SequenceIdGenerator, asset: AssetId) -> ProjectDomainPrepareContext {
    ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    )
}

fn replace_request(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    revision: u64,
    expected: &[u8],
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: ids.generate(),
        target: effect_root_ref(asset),
        operation: n("effect.replace_document"),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: BTreeMap::from([(
            n("effect.document"),
            SemanticValue::Text(String::from_utf8(expected.to_vec()).unwrap()),
        )]),
    }
}

#[test]
fn paging_effect_replacement_preserves_exact_attachment_bytes() {
    let mut ids = SequenceIdGenerator::new(920_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    let kind = effect_asset_kind();
    for count in [32, 33] {
        let (bytes, _) = build_effect_with_embedded_blueprint(&mut ids, asset, count);
        let mut pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
        let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
        let mut doc = AssetDocument::decode(&bytes).unwrap();
        let AssetData::Effect(effect) = &mut doc.data else {
            unreachable!()
        };
        effect.seed += 1;
        let BehaviorSource::Inline { definition } = &mut effect.attachment.as_mut().unwrap().source
        else {
            unreachable!()
        };
        let data = &mut definition.graphs[0].data;
        data.presentation
            .nodes
            .get_mut(&data.nodes[0].id)
            .unwrap()
            .position[0] = -0.0;
        let expected = doc.encode().unwrap();
        let request = replace_request(&mut ids, asset, 0, &expected);
        let changes = adapter
            .prepare_document_page_changes(
                asset,
                0,
                &source,
                &pages,
                &request,
                &prepare_context(&mut ids, asset),
            )
            .unwrap();
        assert!(changes.candidate.encode() == expected);
        apply_splices_to_pages(&mut pages, changes.splices);
        let reopened = adapter.open_document_pages(asset, &kind, &pages).unwrap();
        assert!(
            reopened.encode() == expected,
            "stored coordinate lost its sign at {count} nodes"
        );
    }
}

#[test]
fn paging_move_rejects_extra_arguments_and_exhausted_revision() {
    let mut ids = SequenceIdGenerator::new(921_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (bytes, target) = build_effect_with_embedded_blueprint(&mut ids, asset, 33);
    let pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    for revision in [0, 1, u64::MAX] {
        let mut req = move_request(&mut ids, &target, revision, 1);
        if revision == 1 {
            req.expected_revision = None;
        }
        if revision == 0 {
            req.arguments
                .insert(n("blueprint.unknown"), SemanticValue::Bool(true));
        }
        assert!(
            adapter
                .prepare_document_page_changes(
                    asset,
                    revision,
                    &source,
                    &pages,
                    &req,
                    &prepare_context(&mut ids, asset)
                )
                .is_err()
        );
        assert!(source.encode() == bytes);
    }
}

#[test]
fn paging_canonical_limit_is_checked_before_accepting_a_move() {
    use cell_3d::asset::MAX_DESCRIPTOR_BYTES;
    let mut ids = SequenceIdGenerator::new(922_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    let kind = effect_asset_kind();
    let (bytes, target) = build_effect_with_embedded_blueprint(&mut ids, asset, 512);
    let mut doc = AssetDocument::decode(&bytes).unwrap();
    let AssetData::Effect(effect) = &mut doc.data else {
        unreachable!()
    };
    let BehaviorSource::Inline { definition } = &mut effect.attachment.as_mut().unwrap().source
    else {
        unreachable!()
    };
    let nodes = &mut definition.graphs[0].data.nodes;
    let remaining = MAX_DESCRIPTOR_BYTES - bytes.len();
    let count = nodes.len();
    for (i, node) in nodes.iter_mut().enumerate() {
        node.title
            .push_str(&"x".repeat(remaining / count + usize::from(i < remaining % count)));
    }
    let bytes = doc.encode().unwrap();
    assert_eq!(bytes.len(), MAX_DESCRIPTOR_BYTES);
    let pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    assert_eq!(source.encoded_size_upper_bound(), bytes.len());
    let req = move_request(&mut ids, &target, 1, 1);
    let result = adapter.prepare_document_page_changes(
        asset,
        1,
        &source,
        &pages,
        &req,
        &prepare_context(&mut ids, asset),
    );
    assert!(matches!(result, Err(e) if e.code == ProjectErrorCode::BudgetExceeded));
    assert!(source.encode() == bytes);
}

#[test]
fn paging_batch_moves_only_touched_ranges_and_rejects_foreign_rows() {
    let mut ids = SequenceIdGenerator::new(923_000);
    let asset = ids.generate();
    let kind = effect_asset_kind();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let (bytes, first) = build_effect_with_embedded_blueprint(&mut ids, asset, 96);
    let mut pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let mut expected = AssetDocument::decode(&bytes).unwrap();
    let AssetData::Effect(effect) = &mut expected.data else {
        unreachable!()
    };
    let BehaviorSource::Inline { definition } = &mut effect.attachment.as_mut().unwrap().source
    else {
        unreachable!()
    };
    let graph = &mut definition.graphs[0];
    let scope = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let first_id = graph.data.nodes[0].id;
    let last_id = graph.data.nodes.last().unwrap().id;
    let last = node_semantic_ref(asset.into_raw(), scope, last_id);
    let point =
        |x, y| SemanticValue::List(vec![SemanticValue::Number(x), SemanticValue::Number(y)]);
    let mut req = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
        operation: n("blueprint.nodes_move"),
        expected_revision: Some(1),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                n("blueprint.nodes"),
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(first.clone())),
                    SemanticValue::Reference(Box::new(last)),
                ]),
            ),
            (
                n("blueprint.positions"),
                SemanticValue::List(vec![point(-20.5, 2.0), point(7.0, -0.0)]),
            ),
        ]),
    };
    let ctx = prepare_context(&mut ids, asset);
    let change = adapter
        .prepare_document_page_changes(asset, 1, &source, &pages, &req, &ctx)
        .unwrap();
    let changed = change
        .splices
        .iter()
        .flat_map(|splice| &splice.insert)
        .collect::<Vec<_>>();
    assert_eq!(changed.len(), 2);
    assert!(changed.iter().all(|group| group.role == 5));
    graph
        .data
        .presentation
        .nodes
        .get_mut(&first_id)
        .unwrap()
        .position = [-20.5, 2.0];
    graph
        .data
        .presentation
        .nodes
        .get_mut(&last_id)
        .unwrap()
        .position = [7.0, -0.0];
    let expected = expected.encode().unwrap();
    assert!(change.candidate.encode() == expected);
    assert_eq!(change.candidate.encoded_size_upper_bound(), expected.len());

    let foreign = node_semantic_ref(ids.generate::<AssetId>().into_raw(), scope, last_id);
    req.arguments.insert(
        n("blueprint.nodes"),
        SemanticValue::List(vec![
            SemanticValue::Reference(Box::new(first)),
            SemanticValue::Reference(Box::new(foreign)),
        ]),
    );
    assert!(
        adapter
            .prepare_document_page_changes(asset, 1, &source, &pages, &req, &ctx)
            .is_err()
    );
    assert!(source.encode() == bytes);
    apply_splices_to_pages(&mut pages, change.splices);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == expected
    );
}

#[test]
fn paging_effect_distinguishes_import_content_from_unframed_author_pages() {
    let asset = SequenceIdGenerator::new(924_000).generate();
    let adapter = EffectAdapter::new();
    let kind = effect_asset_kind();
    let canonical = adapter.decode(CAMPFIRE).unwrap().encode().unwrap();
    let imported = adapter
        .encode_document_pages(asset, &kind, &canonical)
        .unwrap();
    assert!(
        adapter
            .open_document_pages(asset, &kind, &imported)
            .unwrap()
            .encode()
            == canonical
    );
    // Unframed role 1 from before CFXD must never be treated as a trusted shell.
    let unframed = ProjectDocumentPages {
        groups: vec![ProjectDocumentPageGroup {
            role: 1,
            first: [0; 16],
            last: [0; 16],
            chunks: canonical
                .chunks(PROJECT_DOCUMENT_PAGE_MAX_BYTES)
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
                .into(),
        }],
    };
    assert!(
        adapter
            .open_document_pages(asset, &kind, &unframed)
            .is_err()
    );
}

#[test]
fn paging_effect_replacement_keeps_promoted_layout_across_threshold() {
    let mut ids = SequenceIdGenerator::new(970_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (bytes, _) = build_effect_with_embedded_blueprint(&mut ids, asset, 32);
    let mut pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
    let mut source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let mut doc = AssetDocument::decode(&bytes).unwrap();
    assert_eq!(pages.groups.len(), 2);
    for revision in 0..4 {
        let AssetData::Effect(effect) = &mut doc.data else {
            unreachable!()
        };
        let BehaviorSource::Inline { definition } = &mut effect.attachment.as_mut().unwrap().source
        else {
            unreachable!()
        };
        let data = &mut definition.graphs[0].data;
        let split = revision % 2 == 0;
        if split {
            data.push_node(
                NodeData::new(ids.generate(), NodeTemplate::Float),
                [-0.0, 2.0],
            );
        } else {
            let removed = data.nodes.pop().unwrap();
            data.presentation.nodes.remove(&removed.id);
        }
        let expected = doc.encode().unwrap();
        let request = replace_request(&mut ids, asset, revision, &expected);
        let changes = adapter
            .prepare_document_page_changes(
                asset,
                revision,
                &source,
                &pages,
                &request,
                &prepare_context(&mut ids, asset),
            )
            .unwrap();
        assert!(changes.candidate.encode() == expected);
        apply_splices_to_pages(&mut pages, changes.splices);
        assert!(pages.groups.iter().any(|page| page.role == 5));
        source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
        assert!(source.encode() == expected);
    }
}

#[test]
fn paging_shared_node_page_preserves_graph_ownership_and_missing_presentation() {
    let mut ids = SequenceIdGenerator::new(980_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (initial, first_target) = build_effect_with_embedded_blueprint(&mut ids, asset, 8);
    let (mut extra, _) = build_inline_definition(&mut ids, asset, 25);
    let mut doc = AssetDocument::decode(&initial).unwrap();
    let AssetData::Effect(effect) = &mut doc.data else {
        unreachable!()
    };
    let BehaviorSource::Inline { definition } = &mut effect.attachment.as_mut().unwrap().source
    else {
        unreachable!()
    };
    let first = &mut definition.graphs[0].data;
    let first_id = first.nodes[0].id;
    first.presentation.nodes.remove(&first_id);
    let second = extra.graphs.remove(0);
    let second_id = second.data.nodes[0].id;
    let second_target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: definition.id,
            graph: second.id,
        },
        second_id,
    );
    definition.graphs.push(second);
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &doc.encode().unwrap())
        .unwrap();
    assert!(pages.groups.iter().any(|page| page.role == 5
        && page.first <= first_id.to_bytes()
        && second_id.to_bytes() <= page.last));
    let mut source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    // Insert the missing record, then replace each graph's record in the same group.
    for (step, target) in [&first_target, &second_target, &first_target]
        .into_iter()
        .enumerate()
    {
        let request = move_request(&mut ids, target, step as u64, step);
        let changes = adapter
            .prepare_document_page_changes(
                asset,
                step as u64,
                &source,
                &pages,
                &request,
                &prepare_context(&mut ids, asset),
            )
            .unwrap();
        let AssetData::Effect(effect) = &mut doc.data else {
            unreachable!()
        };
        let BehaviorSource::Inline { definition } = &mut effect.attachment.as_mut().unwrap().source
        else {
            unreachable!()
        };
        let data = &mut definition.graphs[step % 2].data;
        let node = &data.nodes[0];
        let position = [100.0 + step as f32 * 4.0, 200.0 + step as f32 * 2.0];
        data.presentation.nodes.insert(
            node.id,
            blueprint_definition::NodePresentation::for_node(node, position),
        );
        let expected = doc.encode().unwrap();
        assert!(changes.candidate.encode() == expected);
        assert_eq!(changes.splices.len(), 1);
        apply_splices_to_pages(&mut pages, changes.splices);
        source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
        assert!(source.encode() == expected);
        assert_eq!(source.encoded_size_upper_bound(), expected.len());
    }
}

#[test]
fn paging_batch_delete_keeps_inventory_below_threshold() {
    let mut ids = SequenceIdGenerator::new(994_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (initial, first) = build_effect_with_embedded_blueprint(&mut ids, asset, 97);
    let (_, scope, _) = blueprint_editor::parse_node_target(&first).unwrap();
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let frozen = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let mut current = frozen.clone();
    let mut expected = AssetDocument::decode(&initial).unwrap();
    for (revision, indices) in [(0, vec![96, 1, 0, 1]), (1, (0..62).collect())] {
        let AssetData::Effect(effect) = &mut expected.data else {
            unreachable!()
        };
        let data = &mut effect
            .attachment
            .as_mut()
            .unwrap()
            .inline_definition_mut()
            .unwrap()
            .graphs[0]
            .data;
        let original_order: Vec<_> = data.nodes.iter().map(|row| row.id).collect();
        let removed = indices
            .iter()
            .map(|&i| data.nodes[i].id)
            .collect::<Vec<_>>();
        let selection = removed
            .iter()
            .map(|&node| {
                SemanticValue::Reference(Box::new(node_semantic_ref(asset.into_raw(), scope, node)))
            })
            .collect();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
            operation: n("blueprint.nodes_delete"),
            expected_revision: Some(revision),
            dry_run: false,
            arguments: BTreeMap::from([(n("blueprint.nodes"), SemanticValue::List(selection))]),
        };
        let change = adapter
            .prepare_document_page_changes(
                asset,
                revision,
                &current,
                &pages,
                &request,
                &prepare_context(&mut ids, asset),
            )
            .unwrap();
        data.nodes.retain(|node| !removed.contains(&node.id));
        data.presentation
            .nodes
            .retain(|id, _| !removed.contains(id));
        let reference = expected.encode().unwrap();
        let old_pages = pages.clone();
        apply_splices_to_pages(&mut pages, change.splices);
        if revision == 0 {
            // The middle two ranges were not touched by either removal run.
            for page in old_pages
                .groups
                .iter()
                .filter(|p| p.role == 5)
                .skip(1)
                .take(2)
            {
                assert!(
                    pages
                        .groups
                        .iter()
                        .any(|p| Arc::ptr_eq(&p.chunks, &page.chunks))
                );
            }
            // A deletion changes the anchors of the removed nodes AND the
            // surviving neighbours of each run. Repeated selection is idempotent.
            for (diff, reverse) in [
                (&change.result.diff, false),
                (&change.result.reverse_diff, true),
            ] {
                let mut anchors = Vec::new();
                for change in &diff.changes {
                    if let SemanticChange::PropertyChanged {
                        target,
                        property,
                        before,
                        after,
                    } = change
                        && property.as_str() == "behavior.node_order_anchor"
                    {
                        let (owner, graph, node) =
                            blueprint_editor::parse_node_target(target).unwrap();
                        assert_eq!((owner, graph), (asset.into_raw(), scope));
                        let (old, new) = if reverse {
                            (after, before)
                        } else {
                            (before, after)
                        };
                        assert!(old.is_some());
                        assert_eq!(new.is_none(), removed.contains(&node));
                        anchors.push(node);
                    }
                }
                anchors.sort();
                assert_eq!(anchors, [0, 1, 2, 95, 96].map(|i| original_order[i]));
            }
        } else {
            assert!(pages.groups.iter().any(|page| page.role == 5));
            for (before, after) in old_pages.groups.iter().zip(&pages.groups).take(3) {
                assert!(Arc::ptr_eq(&before.chunks, &after.chunks));
            }
        }
        current = change.candidate;
        assert_eq!(current.encoded_size_upper_bound(), reference.len());
        assert!(current.encode() == reference);
        assert!(
            adapter
                .open_document_pages(asset, &kind, &pages)
                .unwrap()
                .encode()
                == reference
        );
    }
    assert!(frozen.encode() == initial);
}

#[test]
fn paging_large_wire_edits_preserve_unrelated_pages() {
    let mut ids = SequenceIdGenerator::new(995_000);
    let asset = ids.generate();
    let (effect_bytes, _) = build_effect_with_embedded_blueprint(&mut ids, asset, 1);
    let effect_doc = AssetDocument::decode(&effect_bytes).unwrap();
    let scene_adapter = SceneProjectAdapter::new();
    let prefab_adapter = PrefabProjectAdapter::new();
    let mut scene = SceneDocument::new("Large wire graph");
    let root = scene.create_entity(&mut ids, None, "Root").unwrap();
    let slot_id = ids.generate();

    exercise_large_wire_edits(
        &mut ids,
        asset,
        &EffectAdapter::new(),
        effect_asset_kind(),
        6,
        |definition| {
            let mut doc = effect_doc.clone();
            let AssetData::Effect(effect) = &mut doc.data else {
                unreachable!()
            };
            effect.attachment.as_mut().unwrap().source = BehaviorSource::Inline {
                definition: Box::new(definition),
            };
            doc.encode().unwrap()
        },
    );
    exercise_large_wire_edits(
        &mut ids,
        asset,
        &scene_adapter,
        AssetKind::Scene,
        8,
        |definition| {
            let mut doc = scene.clone();
            doc.attachment = Some(BehaviorAttachment {
                slot_id,
                source: BehaviorSource::Inline {
                    definition: Box::new(definition),
                },
                slot: BehaviorSlot::default(),
            });
            scene_adapter.encode(&doc).unwrap()
        },
    );
    exercise_large_wire_edits(
        &mut ids,
        asset,
        &prefab_adapter,
        AssetKind::Prefab,
        8,
        |definition| {
            let mut scene = scene.clone();
            scene.attachment = Some(BehaviorAttachment {
                slot_id,
                source: BehaviorSource::Inline {
                    definition: Box::new(definition),
                },
                slot: BehaviorSlot::default(),
            });
            prefab_adapter
                .encode(&PrefabDocument {
                    schema_id: "cell.prefab".into(),
                    schema_version: scene.schema_version,
                    root,
                    scene,
                })
                .unwrap()
        },
    );
}

fn exercise_large_wire_edits(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    adapter: &dyn ProjectDomainAdapter,
    kind: AssetKind,
    wire_role: u8,
    encode: impl Fn(blueprint_definition::BlueprintDefinition) -> Vec<u8>,
) {
    use blueprint_definition::{ConnectionData, WireRoute};
    use blueprint_editor::{
        graph_address::{connection_record_semantic_ref, wire_route_record_semantic_ref},
        pin_semantic_ref,
    };

    const WIRES: usize = 337;
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let (mut definition, _) = build_inline_definition(ids, asset, 1);
    let scope = GraphTarget::Definition {
        definition: definition.id,
        graph: definition.graphs[0].id,
    };
    let data = &mut definition.graphs[0].data;
    for i in 0..WIRES {
        data.push_node(
            NodeData::new(ids.generate(), NodeTemplate::Add),
            [200.0, i as f32 * 20.0],
        );
    }
    let edges: Vec<_> = data.nodes[1..]
        .iter()
        .map(|input| ConnectionData {
            from_node: data.nodes[0].id,
            from_pin: data.nodes[0].pins[0],
            to_node: input.id,
            to_pin: input.pins[0],
        })
        .collect();
    // The persisted author order crosses stable-key page boundaries repeatedly.
    data.connections = (0..WIRES)
        .map(|i| edges[(i * 73 + 11) % WIRES].clone())
        .collect();
    for i in [11, 13, WIRES - 1] {
        let id = ids.generate();
        data.presentation.routes.insert(
            id,
            WireRoute {
                id,
                connection: edges[i].clone(),
                points: vec![[-0.0, 0.0], [150.0, 200.0]],
                name: Some(format!("Route {i}")),
            },
        );
    }
    let changed_edge = edges[11].clone();
    let removed_nodes = [edges[11].to_node, edges[13].to_node];
    let output = pin_semantic_ref(
        asset.into_raw(),
        scope,
        changed_edge.from_node,
        changed_edge.from_pin,
    );
    let input = pin_semantic_ref(
        asset.into_raw(),
        scope,
        changed_edge.to_node,
        changed_edge.to_pin,
    );
    let initial = encode(definition.clone());
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let frozen = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let mut current = frozen.clone();
    assert!(pages.groups.iter().filter(|p| p.role == wire_role).count() >= 6);
    let project = ids.generate();
    let authority = ids.generate();
    let session = ids.generate();
    for (revision, (operation, target, arguments, affected_edges)) in [
        (
            "blueprint.pin_disconnect",
            input.clone(),
            BTreeMap::new(),
            vec![changed_edge.clone()],
        ),
        (
            "blueprint.pin_connect",
            output,
            BTreeMap::from([(
                n("blueprint.target_pin"),
                SemanticValue::Reference(Box::new(input)),
            )]),
            vec![changed_edge],
        ),
        (
            "blueprint.nodes_delete",
            blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
            BTreeMap::from([(
                n("blueprint.nodes"),
                SemanticValue::List(
                    removed_nodes
                        .iter()
                        .map(|&node| {
                            SemanticValue::Reference(Box::new(node_semantic_ref(
                                asset.into_raw(),
                                scope,
                                node,
                            )))
                        })
                        .collect(),
                ),
            )]),
            vec![edges[11].clone(), edges[13].clone()],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = revision as u64;
        let context = ProjectDomainPrepareContext::new(
            project,
            asset,
            authority,
            ProjectEditCursor {
                session,
                seq: revision + 1,
            },
        );
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target,
            operation: n(operation),
            expected_revision: Some(revision),
            dry_run: false,
            arguments,
        };
        let change = adapter
            .prepare_document_page_changes(asset, revision, &current, &pages, &request, &context)
            .unwrap();
        let data = &mut definition.graphs[0].data;
        let adding = operation == "blueprint.pin_connect";
        let deleting = operation == "blueprint.nodes_delete";
        let mut removed_routes = Vec::new();
        if adding {
            data.connections.push(affected_edges[0].clone());
        } else {
            data.connections
                .retain(|edge| !affected_edges.contains(edge));
        }
        data.presentation.routes.retain(|_, route| {
            if affected_edges.contains(&route.connection) {
                removed_routes.push(route.clone());
                false
            } else {
                true
            }
        });
        if deleting {
            data.nodes.retain(|node| !removed_nodes.contains(&node.id));
            data.presentation
                .nodes
                .retain(|node, _| !removed_nodes.contains(node));
        }
        let reference = encode(definition.clone());
        assert_eq!(change.candidate.encoded_size_upper_bound(), reference.len());
        assert!(
            change.candidate.encode() == reference,
            "{kind:?} {operation}"
        );

        for (diff, reverse) in [
            (&change.result.diff, false),
            (&change.result.reverse_diff, true),
        ] {
            let records: Vec<_> = diff
                .changes
                .iter()
                .filter(|change| {
                    let SemanticChange::PropertyChanged { property, .. } = change else {
                        return false;
                    };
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
                        "{kind:?} {operation}: full record {property}"
                    );
                    property.as_str() == "behavior.connection_record"
                })
                .collect();
            assert_eq!(records.len(), affected_edges.len(), "{kind:?} {operation}");
            for edge in &affected_edges {
                let record = Some(SemanticValue::Text(serde_json::to_string(edge).unwrap()));
                let (before, after) = if adding != reverse {
                    (None, record)
                } else {
                    (record, None)
                };
                assert!(records.contains(&&SemanticChange::PropertyChanged {
                    target: connection_record_semantic_ref(asset.into_raw(), scope, edge),
                    property: n("behavior.connection_record"),
                    before,
                    after,
                }));
            }
            let route_records: Vec<_> = diff
                .changes
                .iter()
                .filter(|change| {
                    matches!(change, SemanticChange::PropertyChanged { property, .. }
                        if property.as_str() == "behavior.wire_route_record")
                })
                .collect();
            assert_eq!(route_records.len(), removed_routes.len());
            for route in &removed_routes {
                let record = Some(SemanticValue::Text(serde_json::to_string(route).unwrap()));
                let (before, after) = if reverse {
                    (None, record)
                } else {
                    (record, None)
                };
                assert!(route_records.contains(&&SemanticChange::PropertyChanged {
                    target: wire_route_record_semantic_ref(asset.into_raw(), scope, route.id),
                    property: n("behavior.wire_route_record"),
                    before,
                    after,
                }));
            }
        }

        let before = pages.clone();
        apply_splices_to_pages(&mut pages, change.splices);
        let replaced: Vec<_> = before
            .groups
            .iter()
            .filter(|old| {
                !pages.groups.iter().any(|new| {
                    old.role == new.role
                        && old.first == new.first
                        && old.last == new.last
                        && Arc::ptr_eq(&old.chunks, &new.chunks)
                })
            })
            .collect();
        let wire_replacements = replaced.iter().filter(|p| p.role == wire_role).count();
        assert!(
            (1..=2 * affected_edges.len() + removed_routes.len()).contains(&wire_replacements)
                && wire_replacements < before.groups.iter().filter(|p| p.role == wire_role).count(),
            "{kind:?} {operation}: replaced {wire_replacements} wire pages"
        );
        assert!(
            replaced.iter().all(|p| p.role == wire_role
                || p.role == wire_role - 2
                || (deleting && p.role == wire_role - 1)),
            "{kind:?} {operation}: rewrote an unrelated author page"
        );
        assert!(
            adapter
                .open_document_pages(asset, &kind, &pages)
                .unwrap()
                .encode()
                == reference,
            "{kind:?} {operation}: reopened bytes"
        );
        current = change.candidate;
    }
    // The public schema and the paged reducer must agree in all three hosts.
    // Two dependent moves of the same node have a single final page image.
    let node = definition.graphs[0].data.nodes[0].id;
    let target = node_semantic_ref(asset.into_raw(), scope, node);
    let steps = [1, 2].map(|step| {
        let movement = move_request(ids, &target, 3, step);
        SemanticValue::Object(
            [
                (
                    n("behavior.operation"),
                    SemanticValue::Text("blueprint.node_move".into()),
                ),
                (
                    n("behavior.target"),
                    SemanticValue::Reference(Box::new(target.clone())),
                ),
                (
                    n("behavior.arguments"),
                    SemanticValue::Object(movement.arguments),
                ),
            ]
            .into(),
        )
    });
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
        operation: n("behavior.graph_actions"),
        expected_revision: Some(3),
        dry_run: false,
        arguments: [(n("behavior.actions"), SemanticValue::List(steps.into()))].into(),
    };
    validate_domain_request(&adapter.document_operation_schema().unwrap(), &request).unwrap();
    let context = ProjectDomainPrepareContext::new(
        project,
        asset,
        authority,
        ProjectEditCursor { session, seq: 4 },
    );
    let change = adapter
        .prepare_document_page_changes(asset, 3, &current, &pages, &request, &context)
        .unwrap();
    assert_eq!(change.splices.len(), 1);
    assert_eq!(pages.groups[change.splices[0].start].role, wire_role - 1);
    assert!(change.result.diff.changes.len() < 32);
    definition.graphs[0]
        .data
        .presentation
        .nodes
        .get_mut(&node)
        .unwrap()
        .position = [108., 204.];
    let reference = encode(definition);
    assert!(change.candidate.encode() == reference);
    apply_splices_to_pages(&mut pages, change.splices);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == reference
    );
    assert!(frozen.encode() == initial);
}

#[test]
fn paging_effect_entry_delete_updates_declarations_and_preserves_untouched_groups() {
    use blueprint_editor::behavior::{behavior_owner_ref, member_ref};

    let mut ids = SequenceIdGenerator::new(997_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (bytes, _) = build_effect_with_embedded_blueprint(&mut ids, asset, 96);
    let mut doc = AssetDocument::decode(&bytes).unwrap();
    let AssetData::Effect(effect) = &mut doc.data else {
        unreachable!()
    };
    let definition = effect
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    definition.main_event_graph = Some(definition.graphs[0].id);
    let fixture = adapter
        .apply_action(
            asset,
            &doc.encode().unwrap(),
            0,
            &SemanticActionRequest {
                request_id: ids.generate(),
                target: behavior_owner_ref(asset.into_raw()),
                operation: n("behavior.event_handler_ensure"),
                expected_revision: Some(0),
                dry_run: false,
                arguments: BTreeMap::from([(
                    n("behavior.host_event"),
                    SemanticValue::Text("effect.ready".into()),
                )]),
            },
        )
        .unwrap();
    let with_handler = AssetDocument::decode(&fixture.bytes).unwrap();
    let AssetData::Effect(effect) = &with_handler.data else {
        unreachable!()
    };
    let definition = effect
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let handler = &definition.handlers[0];
    let event = &definition.events[0];
    let scope = GraphTarget::Definition {
        definition: definition.id,
        graph: definition.graphs[0].id,
    };
    assert!(
        definition.graphs[0]
            .data
            .nodes
            .iter()
            .any(|node| node.id == handler.entry)
    );
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), scope, handler.entry),
        operation: n("blueprint.node_delete"),
        expected_revision: Some(1),
        dry_run: false,
        arguments: BTreeMap::new(),
    };
    let full = adapter
        .apply_action(asset, &fixture.bytes, 1, &request)
        .unwrap();
    let expected = AssetDocument::decode(&full.bytes).unwrap();
    let AssetData::Effect(effect) = &expected.data else {
        unreachable!()
    };
    let after = effect
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert!(after.handlers.is_empty());
    assert_eq!(after.events[0].id, event.id);
    assert_eq!(after.events[0].entry, None);

    let mut pages = adapter
        .encode_document_pages(asset, &kind, &fixture.bytes)
        .unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let change = adapter
        .prepare_document_page_changes(
            asset,
            1,
            &source,
            &pages,
            &request,
            &prepare_context(&mut ids, asset),
        )
        .unwrap();
    assert!(change.candidate.encode() == full.bytes);
    assert_eq!(
        change.candidate.encoded_size_upper_bound(),
        full.bytes.len()
    );
    let old_pages = pages.clone();
    apply_splices_to_pages(&mut pages, change.splices);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == full.bytes
    );
    for old in old_pages.groups.iter().filter(|old| {
        old.role == 1
            || (old.role == 5 && !(old.first..=old.last).contains(&handler.entry.to_bytes()))
    }) {
        assert!(
            pages
                .groups
                .iter()
                .any(|new| Arc::ptr_eq(&old.chunks, &new.chunks))
        );
    }

    for (actual, oracle, reverse) in [
        (&change.result.diff, &full.diff, false),
        (&change.result.reverse_diff, &full.reverse_diff, true),
    ] {
        for change in oracle.changes.iter().filter(|change| {
            !matches!(
                change,
                SemanticChange::PropertyChanged { property, .. }
                    if matches!(property.as_str(),
                        "effect.document" | "behavior.attachment_record" | "behavior.graph_record"
                    | "behavior.node_order" | "behavior.graph_record_bytes"
                        | "behavior.omitted_large_values")
            )
        }) {
            assert!(
                actual.changes.contains(change),
                "reverse={reverse}: missing {change:?}"
            );
        }
        for (target, property, old, new) in [
            (
                member_ref(asset.into_raw(), definition.id, "events", event.id),
                n("behavior.event_record"),
                Some(SemanticValue::Text(serde_json::to_string(event).unwrap())),
                Some(SemanticValue::Text(
                    serde_json::to_string(&after.events[0]).unwrap(),
                )),
            ),
            (
                member_ref(asset.into_raw(), definition.id, "handlers", handler.id),
                n("behavior.handler_record"),
                Some(SemanticValue::Text(serde_json::to_string(handler).unwrap())),
                None,
            ),
        ] {
            let (before, after) = if reverse { (new, old) } else { (old, new) };
            assert!(
                actual.changes.contains(&SemanticChange::PropertyChanged {
                    target,
                    property,
                    before,
                    after
                }),
                "reverse={reverse}: missing exact declaration record"
            );
        }
    }
}

#[test]
fn paging_effect_title_updates_only_one_node_group() {
    let mut ids = SequenceIdGenerator::new(998_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (initial, target) = build_effect_with_embedded_blueprint(&mut ids, asset, 96);
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: target.clone(),
        operation: n("blueprint.property_set"),
        expected_revision: Some(0),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                n("blueprint.property_name"),
                SemanticValue::Text("blueprint.title".into()),
            ),
            (
                n("blueprint.property_value"),
                SemanticValue::Text("分页标题 \"quoted\"".into()),
            ),
        ]),
    };
    let full = adapter.apply_action(asset, &initial, 0, &request).unwrap();
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let change = adapter
        .prepare_document_page_changes(
            asset,
            0,
            &source,
            &pages,
            &request,
            &prepare_context(&mut ids, asset),
        )
        .unwrap();
    assert!(change.candidate.encode() == full.bytes);
    assert_eq!(
        change.candidate.encoded_size_upper_bound(),
        full.bytes.len()
    );
    for (actual, oracle) in [
        (&change.result.diff, &full.diff),
        (&change.result.reverse_diff, &full.reverse_diff),
    ] {
        for change in oracle.changes.iter().filter(|change| {
            !matches!(change, SemanticChange::PropertyChanged { property, .. }
                if matches!(property.as_str(), "effect.document" | "behavior.attachment_record"
                    | "behavior.graph_record" | "behavior.graph_record_bytes"))
        }) {
            assert!(actual.changes.contains(change), "missing {change:?}");
        }
    }
    let old = pages.clone();
    apply_splices_to_pages(&mut pages, change.splices);
    let replaced = old
        .groups
        .iter()
        .filter(|old| {
            !pages
                .groups
                .iter()
                .any(|new| Arc::ptr_eq(&old.chunks, &new.chunks))
        })
        .collect::<Vec<_>>();
    let (_, _, node) = blueprint_editor::parse_node_target(&target).unwrap();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].role, 5);
    assert!((replaced[0].first..=replaced[0].last).contains(&node.to_bytes()));
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == full.bytes
    );
}

#[test]
fn paging_effect_node_commands_cross_inline_threshold_in_both_directions() {
    let mut ids = SequenceIdGenerator::new(999_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (initial, first) = build_effect_with_embedded_blueprint(&mut ids, asset, 32);
    let (_, scope, _) = blueprint_editor::parse_node_target(&first).unwrap();
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    assert_eq!(
        pages
            .groups
            .iter()
            .map(|group| group.role)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let compact = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let context = prepare_context(&mut ids, asset);
    let create_request = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
        operation: n("blueprint.node_create"),
        expected_revision: Some(0),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                n("blueprint.node_kind"),
                SemanticValue::Text("blueprint.data.float".into()),
            ),
            (n("blueprint.position_x"), SemanticValue::Number(151.0)),
            (n("blueprint.position_y"), SemanticValue::Number(275.0)),
        ]),
    };
    let create = adapter
        .prepare_document_page_changes(asset, 0, &compact, &pages, &create_request, &context)
        .unwrap();
    let created = create
        .result
        .diff
        .changes
        .iter()
        .find_map(|change| {
            let SemanticChange::NodeAdded { node } = change else {
                return None;
            };
            let (owner, node_scope, id) = blueprint_editor::parse_node_target(&node.reference)?;
            assert_eq!((owner, node_scope), (asset.into_raw(), scope));
            Some(id)
        })
        .unwrap();
    let mut expected = AssetDocument::decode(&initial).unwrap();
    let AssetData::Effect(effect) = &mut expected.data else {
        unreachable!()
    };
    let data = &mut effect
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap()
        .graphs[0]
        .data;
    assert!(!data.nodes.iter().any(|node| node.id == created));
    data.push_node(NodeData::new(created, NodeTemplate::Float), [151.0, 275.0]);
    let expected = expected.encode().unwrap();

    let shell = pages.groups[0].chunks.clone();
    apply_splices_to_pages(&mut pages, create.splices);
    assert!(Arc::ptr_eq(&pages.groups[0].chunks, &shell));
    assert!(pages.groups.iter().any(|group| group.role == 5));
    assert!(!pages.groups.iter().any(|group| group.role == 2));
    assert_eq!(create.candidate.encoded_size_upper_bound(), expected.len());
    assert!(create.candidate.encode() == expected);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == expected
    );

    let target = node_semantic_ref(asset.into_raw(), scope, created);
    let delete_request = SemanticActionRequest {
        request_id: ids.generate(),
        target: target.clone(),
        operation: n("blueprint.node_delete"),
        expected_revision: Some(1),
        dry_run: false,
        arguments: BTreeMap::new(),
    };
    let delete = adapter
        .prepare_document_page_changes(
            asset,
            1,
            &create.candidate,
            &pages,
            &delete_request,
            &context,
        )
        .unwrap();
    // Only the range containing the newly appended node is touched on shrink.
    let promoted = pages.clone();
    assert_eq!(delete.splices.len(), 1);
    let affected = delete.splices[0].start;
    assert_eq!(pages.groups[affected].role, 5);
    apply_splices_to_pages(&mut pages, delete.splices);
    for (i, old) in promoted.groups.iter().enumerate() {
        if i != affected {
            assert!(
                pages
                    .groups
                    .iter()
                    .any(|p| Arc::ptr_eq(&p.chunks, &old.chunks))
            );
        }
    }
    assert!(Arc::ptr_eq(&pages.groups[0].chunks, &shell));
    assert_eq!(delete.candidate.encoded_size_upper_bound(), initial.len());
    assert!(delete.candidate.encode() == initial);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == initial
    );
    assert!(compact.encode() == initial);
    assert!(create.candidate.encode() == expected);

    for diff in [&create.result.diff, &delete.result.reverse_diff] {
        assert!(diff.changes.iter().any(|change| {
            matches!(change, SemanticChange::NodeAdded { node } if node.reference == target)
        }));
    }
    for diff in [&create.result.reverse_diff, &delete.result.diff] {
        assert!(diff.changes.contains(&SemanticChange::NodeRemoved {
            target: target.clone()
        }));
    }
    for diff in [
        &create.result.diff,
        &create.result.reverse_diff,
        &delete.result.diff,
        &delete.result.reverse_diff,
    ] {
        assert!(diff.changes.len() < 32);
        assert!(diff.changes.iter().all(|change| {
            !matches!(change, SemanticChange::PropertyChanged { property, .. } if matches!(
                property.as_str(),
                "effect.document" | "behavior.attachment_record" | "behavior.graph_record"
                    | "behavior.node_order"
            ))
        }));
    }
}

#[test]
fn paging_effect_graph_actions_create_and_wire_aliases_atomically() {
    exercise_effect_graph_actions(337, false);
}

#[test]
fn paging_effect_graph_actions_split_inline_attachment() {
    exercise_effect_graph_actions(31, true);
}

fn exercise_effect_graph_actions(initial_nodes: usize, split_inline: bool) {
    let mut ids = SequenceIdGenerator::new(1_005_000);
    let asset = ids.generate();
    let adapter = EffectAdapter::new();
    adapter.prepare_environment(&mut FixtureBudget).unwrap();
    let kind = effect_asset_kind();
    let (initial, first) = build_effect_with_embedded_blueprint(&mut ids, asset, initial_nodes);
    let (_, scope, _) = blueprint_editor::parse_node_target(&first).unwrap();
    let pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let source = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let context = prepare_context(&mut ids, asset);

    let object = |fields: &[(&str, SemanticValue)]| {
        SemanticValue::Object(
            fields
                .iter()
                .map(|(key, value)| (n(key), value.clone()))
                .collect(),
        )
    };
    let text = |value: &str| SemanticValue::Text(value.into());
    let create = |kind: &str, alias: &str| {
        object(&[
            ("behavior.operation", text("blueprint.node_create")),
            (
                "behavior.arguments",
                object(&[("blueprint.node_kind", text(kind))]),
            ),
            ("behavior.alias", text(alias)),
        ])
    };
    let pin = |alias: &str| {
        object(&[
            ("behavior.node_alias", text(alias)),
            ("behavior.pin_index", SemanticValue::Integer(0)),
        ])
    };
    let actions = |destination: &str| {
        SemanticValue::List(vec![
            create("blueprint.data.float", "source"),
            create("blueprint.math.add", "sum"),
            object(&[
                ("behavior.operation", text("blueprint.pin_connect")),
                ("behavior.target", pin("source")),
                (
                    "behavior.arguments",
                    object(&[("blueprint.target_pin", pin(destination))]),
                ),
            ]),
        ])
    };
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
        operation: n("behavior.graph_actions"),
        expected_revision: Some(0),
        dry_run: false,
        arguments: BTreeMap::from([(n("behavior.actions"), actions("sum"))]),
    };
    let full = blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
        asset,
        0,
        &request,
        &context,
        || adapter.apply_action(asset, &initial, 0, &request),
    )
    .unwrap();
    let change = adapter
        .prepare_document_page_changes(asset, 0, &source, &pages, &request, &context)
        .unwrap();
    assert!(change.candidate.encode() == full.bytes);
    for diff in [&change.result.diff, &change.result.reverse_diff] {
        assert!(diff.changes.iter().all(|change| !matches!(change,
            SemanticChange::PropertyChanged { property, .. } if matches!(property.as_str(),
                "effect.document" | "behavior.attachment_record" | "behavior.graph_record" | "behavior.node_order"))));
    }
    assert_eq!(
        change.candidate.encoded_size_upper_bound(),
        full.bytes.len()
    );

    let document = AssetDocument::decode(&full.bytes).unwrap();
    let AssetData::Effect(effect) = &document.data else {
        unreachable!()
    };
    let graph = &effect
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .graphs[0]
        .data;
    let [edge] = graph.connections.as_slice() else {
        panic!("expected exactly one new wire")
    };
    assert_eq!(graph.nodes.len(), initial_nodes + 2);
    assert_eq!(edge.from_node, graph.nodes[initial_nodes].id);
    assert_eq!(edge.from_pin, graph.nodes[initial_nodes].pins[0]);
    assert_eq!(edge.to_node, graph.nodes[initial_nodes + 1].id);
    assert_eq!(edge.to_pin, graph.nodes[initial_nodes + 1].pins[0]);
    for node in &graph.nodes[initial_nodes..] {
        let target = node_semantic_ref(asset.into_raw(), scope, node.id);
        assert!(change.result.diff.changes.iter().any(|change| {
            matches!(change, SemanticChange::NodeAdded { node } if node.reference == target)
        }));
        assert!(
            change
                .result
                .reverse_diff
                .changes
                .contains(&SemanticChange::NodeRemoved { target })
        );
    }
    let relation = SemanticRelation {
        kind: n("blueprint.connected_to"),
        source: blueprint_editor::pin_semantic_ref(
            asset.into_raw(),
            scope,
            edge.from_node,
            edge.from_pin,
        ),
        target: blueprint_editor::pin_semantic_ref(
            asset.into_raw(),
            scope,
            edge.to_node,
            edge.to_pin,
        ),
        label: None,
    };
    assert!(
        change
            .result
            .diff
            .changes
            .contains(&SemanticChange::RelationAdded {
                relation: relation.clone(),
            })
    );
    assert!(
        change
            .result
            .reverse_diff
            .changes
            .contains(&SemanticChange::RelationRemoved { relation })
    );

    let mut updated = pages.clone();
    apply_splices_to_pages(&mut updated, change.splices);
    assert!(Arc::ptr_eq(
        &pages.groups[0].chunks,
        &updated.groups[0].chunks
    ));
    if split_inline {
        assert_eq!(
            pages
                .groups
                .iter()
                .map(|page| page.role)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(updated.groups.iter().all(|page| page.role != 2));
        assert!(updated.groups.iter().any(|page| page.role == 5));
        assert!(updated.groups.iter().any(|page| page.role == 4));
        assert!(updated.groups.iter().all(|page| page.role != 6));
    } else {
        let (shared, replaced): (Vec<_>, Vec<_>) = pages
            .groups
            .iter()
            .filter(|page| page.role == 5)
            .partition(|old| {
                updated
                    .groups
                    .iter()
                    .any(|new| new.role == old.role && Arc::ptr_eq(&old.chunks, &new.chunks))
            });
        assert!(shared.len() >= 2);
        assert!(replaced.len() <= 2);
    }
    assert!(
        adapter
            .open_document_pages(asset, &kind, &updated)
            .unwrap()
            .encode()
            == full.bytes
    );

    let rejected = SemanticActionRequest {
        request_id: ids.generate(),
        arguments: BTreeMap::from([(n("behavior.actions"), actions("missing"))]),
        ..request
    };
    assert!(
        adapter
            .prepare_document_page_changes(asset, 0, &source, &pages, &rejected, &context)
            .is_err()
    );
    assert!(source.encode() == initial);
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == initial
    );
}
