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
fn paging_effect_splits_and_merges_at_the_inline_threshold() {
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
        assert_eq!(pages.groups.len() > 2, split);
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
fn paging_batch_delete_spans_groups_then_collapses_to_one_attachment() {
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
            assert_eq!(pages.groups.len(), 2);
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
