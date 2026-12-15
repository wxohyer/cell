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
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: effect_root_ref(asset),
            operation: n("effect.replace_document"),
            expected_revision: Some(0),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("effect.document"),
                SemanticValue::Text(String::from_utf8(expected.clone()).unwrap()),
            )]),
        };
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
