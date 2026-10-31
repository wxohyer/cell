//! Serializer, fallback and prepaid-cache contracts for Program Float.title.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticChange, SemanticDiff, SemanticSnapshot};

struct Fixture {
    asset: AssetId,
    document: BlueprintProgramDocument,
    target: GraphTarget,
    node: NodeId,
}
fn fixture(title: &str, value: f64, enabled: bool, geometry: [f32; 4]) -> Fixture {
    let mut ids = SequenceIdGenerator::new(891_000_000);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = document.main_graph;
    let definition = document.attachment.inline_definition_mut().unwrap();
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
    let id = node.id;
    node.title = title.into();
    node.property = NodeProperty::Float(value);
    node.enabled = enabled;
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(node, [geometry[0], geometry[1]]);
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .presentation
        .nodes
        .get_mut(&id)
        .unwrap()
        .size = [geometry[2], geometry[3]];
    Fixture {
        asset,
        document,
        target,
        node: id,
    }
}
fn snapshot(f: &Fixture, document: &BlueprintProgramDocument, revision: u64) -> SemanticSnapshot {
    let definition = document.attachment.inline_definition().unwrap();
    let editor =
        BlueprintEditor::from_graph_data(definition.graph(document.main_graph).unwrap()).unwrap();
    let registry = BlueprintNodeRegistry::default();
    let mut snapshot = BlueprintSemanticAdapter::new_for_graph(
        f.asset.into_raw(),
        f.target,
        revision,
        &editor,
        &registry,
    )
    .complete_snapshot();
    for row in &mut snapshot.nodes {
        behavior::normalize_graph_node(row);
    }
    snapshot.canonicalize();
    snapshot
}
fn row<'a>(f: &Fixture, snapshot: &'a SemanticSnapshot) -> &'a SemanticNode {
    snapshot
        .nodes
        .iter()
        .find(|row| parse_node_target(&row.reference).is_some_and(|(_, _, id)| id == f.node))
        .unwrap()
}
fn node<'a>(f: &Fixture, document: &'a BlueprintProgramDocument) -> &'a NodeData {
    document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == f.node)
        .unwrap()
}
fn geometry(f: &Fixture, document: &BlueprintProgramDocument) -> [f32; 4] {
    let presentation = &document
        .attachment
        .inline_definition()
        .unwrap()
        .graph(document.main_graph)
        .unwrap()
        .presentation
        .nodes[&f.node];
    [
        presentation.position[0],
        presentation.position[1],
        presentation.size[0],
        presentation.size[1],
    ]
}
fn defaults() -> (Fixture, FloatTitleProfile) {
    let size = NodeTemplate::Float.default_size_array();
    let f = fixture(
        NodeTemplate::Float.title(),
        1.,
        true,
        [0., 0., size[0], size[1]],
    );
    let snapshot = snapshot(&f, &f.document, 0);
    let p = FloatTitleProfile::from_default(node(&f, &f.document), row(&f, &snapshot))
        .unwrap()
        .unwrap();
    (f, p)
}
fn request(f: &Fixture, title: &str, revision: u64) -> SemanticActionRequest {
    let mut ids = SequenceIdGenerator::new(892_000_000);
    SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(f.asset.into_raw(), f.target, f.node),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.title".into()),
            ),
            (
                name("blueprint.property_value"),
                SemanticValue::Text(title.into()),
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn proof(
    p: &FloatTitleProfile,
    f: &Fixture,
    request: &SemanticActionRequest,
) -> Option<FloatLocalProof> {
    let source =
        FloatTitleSource::from_node(node(f, &f.document), geometry(f, &f.document)).unwrap();
    p.prove(
        NonZeroU32::new(u32::try_from(json_len(node(f, &f.document))).unwrap()),
        source,
        request,
        json_len(request) as u64,
    )
    .unwrap()
}
fn witness(f: &Fixture, before: &str, after: &str) -> SemanticChange {
    SemanticChange::PropertyChanged {
        target: node_semantic_ref(f.asset.into_raw(), f.target, f.node),
        property: name("behavior.node_title"),
        before: Some(SemanticValue::Text(serde_json::to_string(before).unwrap())),
        after: Some(SemanticValue::Text(serde_json::to_string(after).unwrap())),
    }
}
fn without_witness(diff: &SemanticDiff, witness: &SemanticChange) -> SemanticDiff {
    assert_eq!(diff.changes.iter().filter(|c| *c == witness).count(), 1);
    SemanticDiff {
        changes: diff
            .changes
            .iter()
            .filter(|c| *c != witness)
            .cloned()
            .collect(),
    }
}

#[test]
fn title_real_serializers_producer_and_complete_snapshot_oracle() {
    let (_, p) = defaults();
    let cases = [
        (
            "浮点常量".to_owned(),
            "renamed".to_owned(),
            1.,
            true,
            [0., 0., 180., 120.],
        ),
        (
            String::new(),
            String::new(),
            0.,
            false,
            [17.5, -31.25, 201.25, 149.5],
        ),
        (
            "old".repeat(3000),
            "新标题🚀".into(),
            -0.,
            true,
            [-0., 1e6, 160., 100.],
        ),
        (
            "中🚀é".into(),
            "引用\"和\\反斜杠".into(),
            f64::MIN,
            false,
            [-11., 12., 320., 180.],
        ),
        (
            "\"\\\n\r\t\0\u{1f}".into(),
            "\0\u{8}\u{c}\"\\".into(),
            f64::MAX,
            true,
            [7., 8., 192., 128.],
        ),
        (
            "same\\\"字".into(),
            "same\\\"字".into(),
            f64::MIN_POSITIVE,
            true,
            [1., 2., 180., 120.],
        ),
    ];
    for (old, new, value, enabled, geometry) in cases {
        let f = fixture(&old, value, enabled, geometry);
        let action = request(&f, &new, 0);
        let proof = proof(&p, &f, &action).unwrap();
        assert!(proof.fits());
        let source_node = node(&f, &f.document);
        let before_snapshot = snapshot(&f, &f.document, 0);
        let before_row = row(&f, &before_snapshot);
        let mut after_document = f.document.clone();
        let main_graph = after_document.main_graph;
        after_document
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .iter_mut()
            .find(|g| g.id == main_graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == f.node)
            .unwrap()
            .title = new.clone();
        let after_snapshot = snapshot(&f, &after_document, 1);
        let after_row = row(&f, &after_snapshot);
        let qold = compact_count(old.as_str()).unwrap();
        let qnew = compact_count(new.as_str()).unwrap();
        assert!(compact_count(source_node).unwrap() >= qold);
        // Independently reconstruct Bnode from all dynamic leaves, using real DTOs.
        for (actual_row, q) in [(before_row, qold), (after_row, qnew)] {
            let g: u64 = geometry
                .into_iter()
                .map(|v| compact_count(&SemanticValue::Number(f64::from(v))).unwrap())
                .sum();
            assert_eq!(
                compact_count(actual_row).unwrap(),
                p.node_fixed
                    + 2 * q
                    + TEXT_VALUE_ENVELOPE
                    + compact_count(&enabled).unwrap()
                    + compact_count(&SemanticValue::Bool(enabled)).unwrap()
                    + compact_count(&SemanticValue::Number(value)).unwrap()
                    + g
            );
        }
        let delta = NodeDelta {
            schema_version: 1,
            asset: f.asset,
            target: action.target.clone(),
            edit: FieldDelta::Title {
                before: old.clone(),
                after: new.clone(),
            },
        };
        assert_eq!(
            json_len(&delta)
                - json_len(&f.asset)
                - json_len(&action.target)
                - qold as usize
                - qnew as usize,
            TITLE_DELTA_ENVELOPE as usize
        );
        assert_eq!(json_len(&f.asset), ASSET_BYTES as usize);
        assert!(json_len(&delta) <= proof.delta as usize);
        let update = SemanticChange::NodeUpdated {
            before: Box::new(before_row.clone()),
            after: Box::new(after_row.clone()),
        };
        assert_eq!(
            json_len(&update) - json_len(before_row) - json_len(after_row),
            NODE_UPDATE_ENVELOPE as usize
        );
        let rec = witness(&f, &old, &new);
        let hypothetical = SemanticDiff {
            changes: vec![update, rec.clone()],
        };
        assert!(2 * json_len(&hypothetical) <= proof.pair as usize);
        let request_wire = TITLE_REQUEST_ENVELOPE
            + compact_count(&action.request_id).unwrap()
            + compact_count(&action.target).unwrap()
            + compact_count(&0u64).unwrap()
            + TEXT_VALUE_ENVELOPE
            + qnew;
        assert_eq!(
            request_wire as usize,
            json_len(&action),
            "209-byte exact request wrapper golden"
        );
        let noop =
            serde_json::json!({"property_noop":{"revision":0,"request":action,"delta":delta}});
        assert!(json_len(&noop) <= proof.noop as usize);
        let bytes = encode_program(&f.document).unwrap();
        let body = open_program(f.asset, &bytes).unwrap().unwrap();
        let prepared = body.prepare_action(f.asset, 0, &action).unwrap().unwrap();
        assert!(prepared.delta.get("topology").is_none());
        assert!(json_len(&prepared.delta) <= proof.delta.max(proof.noop) as usize);
        assert!(json_len(&prepared.diff) + json_len(&prepared.reverse_diff) <= proof.pair as usize);
        if old == new {
            assert!(body.is_noop_action(f.asset, 0, &action, &prepared).unwrap());
            assert!(prepared.diff.changes.is_empty());
            assert!(prepared.reverse_diff.changes.is_empty());
        } else {
            // Complete graph oracle is separate from the local family producer.
            assert_eq!(
                without_witness(&prepared.diff, &rec),
                cell_semantics::diff_complete_snapshots(&before_snapshot, &after_snapshot).unwrap()
            );
            assert_eq!(
                without_witness(&prepared.reverse_diff, &witness(&f, &new, &old)),
                cell_semantics::diff_complete_snapshots(&after_snapshot, &before_snapshot).unwrap()
            );
            assert!(!prepared.diff.changes.iter().any(|c| matches!(c,
                SemanticChange::PropertyChanged { property, .. } if property.as_str() == "blueprint.title")));
            let next = body.transition(&prepared.delta, false).unwrap();
            assert_eq!(next.encode(), encode_program(&after_document).unwrap());
            assert_eq!(
                next.transition(&prepared.delta, true).unwrap().encode(),
                bytes
            );
        }
    }
}

#[test]
fn title_double_escape_bound_dominates_actual_without_old_string_in_proof_api() {
    for text in [
        "",
        "ascii",
        "字🚀",
        "\"",
        "\\",
        "\n",
        "\0",
        "\\\"\n字🚀",
        "\u{1f}\u{8}\u{c}",
    ] {
        let q = compact_count(text).unwrap();
        let bound = title_record_upper(q, text.len() as u64).unwrap();
        let actual =
            compact_count(&SemanticValue::Text(serde_json::to_string(text).unwrap())).unwrap();
        assert!(actual <= bound, "{text:?}: actual={actual} bound={bound}");
    }
    assert!(title_record_upper(1, 0).is_none());
    assert!(title_record_upper(u64::MAX, 0).is_none());
    assert!(title_record_upper(2, u64::MAX).is_none());
    assert_eq!(std::mem::size_of::<FloatTitleProfile>(), 8);
    assert_eq!(std::mem::size_of::<Option<FloatTitleProfile>>(), 16);
    // This is the interface guarantee: the constructed view owns only scalars.
    fn assert_copy<T: Copy>() {}
    assert_copy::<FloatTitleSource>();
    let (_, p) = defaults();
    let f = fixture("not passed into the proof", 1., true, [0., 0., 180., 120.]);
    let action = request(&f, "new", 0);
    let view =
        FloatTitleSource::from_node(node(&f, &f.document), geometry(&f, &f.document)).unwrap();
    let n = NonZeroU32::new(json_len(node(&f, &f.document)) as u32);
    assert!(
        p.prove(None, view, &action, json_len(&action) as u64)
            .unwrap()
            .is_none()
    );
    assert!(p.prove(n, view, &action, u64::MAX).unwrap().is_none());
    let corrupt = FloatTitleProfile {
        node_fixed: u64::MAX,
    };
    assert!(
        corrupt
            .prove(n, view, &action, json_len(&action) as u64)
            .unwrap()
            .is_none()
    );
}

#[test]
fn title_exact_source_16k_boundary_and_four_numeric_doors() {
    let (_, p) = defaults();
    let mut f = fixture("", 1., true, [0., 0., 180., 120.]);
    let fixed = json_len(node(&f, &f.document));
    let title = "x".repeat(NODE_LIMIT as usize - fixed);
    let main_graph = f.document.main_graph;
    f.document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == main_graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == f.node)
        .unwrap()
        .title = title;
    assert_eq!(json_len(node(&f, &f.document)), NODE_LIMIT as usize);
    let boundary = proof(&p, &f, &request(&f, "short", 0)).unwrap();
    assert_eq!(boundary.node, NODE_LIMIT);
    assert!(
        boundary.pair > MAX_DIFF_BYTES as u64,
        "the conservative numeric Pair door is independent of the source-node door"
    );
    assert!(!boundary.fits());
    f.document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == main_graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == f.node)
        .unwrap()
        .title
        .push('x');
    let over = proof(&p, &f, &request(&f, "short", 0)).unwrap();
    assert_eq!(over.node, NODE_LIMIT + 1);
    assert!(!over.fits());
    let at = FloatLocalProof {
        node: NODE_LIMIT,
        delta: MAX_DELTA_BYTES as u64,
        pair: MAX_DIFF_BYTES as u64,
        noop: MAX_DELTA_BYTES as u64,
    };
    assert!(at.fits());
    for over in [
        FloatLocalProof {
            node: at.node + 1,
            ..at
        },
        FloatLocalProof {
            delta: at.delta + 1,
            ..at
        },
        FloatLocalProof {
            pair: at.pair + 1,
            ..at
        },
        FloatLocalProof {
            noop: at.noop + 1,
            ..at
        },
    ] {
        assert!(!over.fits());
    }
    // A real reachable title crosses the paired-Diff door before 64K request.
    let f = fixture("short", 1., true, [0., 0., 180., 120.]);
    let mut low = 0;
    let mut high = 30_000;
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        let a = request(&f, &"x".repeat(middle), 0);
        if proof(&p, &f, &a).unwrap().pair <= MAX_DIFF_BYTES as u64 {
            low = middle;
        } else {
            high = middle;
        }
    }
    let previous = proof(&p, &f, &request(&f, &"x".repeat(low), 0)).unwrap();
    let current = proof(&p, &f, &request(&f, &"x".repeat(high), 0)).unwrap();
    assert!(previous.pair <= MAX_DIFF_BYTES as u64);
    assert!(current.pair > MAX_DIFF_BYTES as u64);
    assert!(current.delta <= MAX_DELTA_BYTES as u64 && current.noop <= MAX_DELTA_BYTES as u64);
}

#[test]
fn title_shape_golden_and_conservative_rejection() {
    let (f, p) = defaults();
    let s = snapshot(&f, &f.document, 0);
    let r = row(&f, &s);
    assert_eq!(
        r.properties.keys().map(|k| k.as_str()).collect::<Vec<_>>(),
        [
            "blueprint.category",
            "blueprint.enabled",
            "blueprint.height",
            "blueprint.intent",
            "blueprint.position_x",
            "blueprint.position_y",
            "blueprint.requires_definition_context",
            "blueprint.title",
            "blueprint.value",
            "blueprint.width"
        ]
    );
    assert_eq!(
        r.affordances
            .iter()
            .map(|a| a.operation.as_str())
            .collect::<Vec<_>>(),
        [
            "blueprint.node_clone",
            "blueprint.node_delete",
            "blueprint.node_move",
            "blueprint.property_set"
        ]
    );
    // Serializer golden for exact field inventory and discriminants. No new
    // typed field can silently be absorbed into a newly measured fixed K.
    let j = serde_json::to_value(r).unwrap();
    assert_eq!(
        j.as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
        [
            "affordances",
            "description",
            "kind",
            "label",
            "origin",
            "properties",
            "reference",
            "relations",
            "state"
        ]
    );
    assert_eq!(
        j["origin"]
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
        ["document", "path", "source_kind", "span"]
    );
    assert_eq!(j["origin"]["source_kind"], "editor.blueprint_node");
    assert!(j["origin"]["span"].is_null());
    for a in &j["affordances"].as_array().unwrap()[..] {
        assert_eq!(
            a.as_object()
                .unwrap()
                .keys()
                .map(|k| k.as_str())
                .collect::<Vec<_>>(),
            [
                "description",
                "label",
                "operation",
                "parameters",
                "permission",
                "reversible",
                "risk"
            ]
        );
        assert_eq!(a["permission"], "project.domain.edit");
        for parameter in a["parameters"].as_array().unwrap() {
            assert_eq!(
                parameter
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>(),
                ["description", "label", "name", "schema"]
            );
            assert_eq!(
                parameter["schema"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>(),
                ["allowed", "item", "kind", "maximum", "minimum", "required"]
            );
        }
    }
    let n = node(&f, &f.document);
    let mut bad = n.clone();
    bad.template = NodeTemplate::Integer;
    assert!(FloatTitleSource::from_node(&bad, [0., 0., 1., 1.]).is_none());
    bad = n.clone();
    bad.property = NodeProperty::Float(f64::INFINITY);
    assert!(FloatTitleSource::from_node(&bad, [0., 0., 1., 1.]).is_none());
    bad = n.clone();
    bad.format_text_arguments = 2;
    assert!(FloatTitleSource::from_node(&bad, [0., 0., 1., 1.]).is_none());
    bad = n.clone();
    bad.property = NodeProperty::Integer(1);
    assert!(FloatTitleSource::from_node(&bad, [0., 0., 1., 1.]).is_none());
    bad = n.clone();
    bad.dynamic_pins.push(n.pin(0).unwrap().clone());
    assert!(FloatTitleSource::from_node(&bad, [0., 0., 1., 1.]).is_none());
    bad = n.clone();
    bad.pins.clear();
    assert!(FloatTitleSource::from_node(&bad, [0., 0., 1., 1.]).is_none());
    assert!(FloatTitleSource::from_node(n, [f32::NAN, 0., 0., 0.]).is_none());
    let mut changed = r.clone();
    changed.properties.insert(
        name("blueprint.future_dynamic"),
        r.properties.values().next().unwrap().clone(),
    );
    assert!(
        FloatTitleProfile::from_default(n, &changed)
            .unwrap()
            .is_none()
    );
    changed = r.clone();
    changed.affordances[0].parameters.clear();
    assert!(
        FloatTitleProfile::from_default(n, &changed)
            .unwrap()
            .is_none()
    );
    changed = r.clone();
    changed.origin.as_mut().unwrap().source_kind = name("editor.future");
    assert!(
        FloatTitleProfile::from_default(n, &changed)
            .unwrap()
            .is_none()
    );
    let view = FloatTitleSource::from_node(n, geometry(&f, &f.document)).unwrap();
    let cached = NonZeroU32::new(json_len(n) as u32);
    let action = request(&f, "new", 0);
    for changed in [
        {
            let mut a = action.clone();
            a.expected_revision = None;
            a
        },
        {
            let mut a = action.clone();
            a.dry_run = true;
            a
        },
        {
            let mut a = action.clone();
            a.arguments
                .insert(name("blueprint.extra"), SemanticValue::Bool(true));
            a
        },
        {
            let mut a = action.clone();
            a.arguments.insert(
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.enabled".into()),
            );
            a
        },
        {
            let mut a = action.clone();
            a.arguments
                .insert(name("blueprint.property_value"), SemanticValue::Number(2.));
            a
        },
    ] {
        assert!(
            p.prove(cached, view, &changed, json_len(&changed) as u64)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn title_max_revision_proof_leaves_true_change_and_noop_to_real_producer() {
    let (f, p) = defaults();
    let bytes = encode_program(&f.document).unwrap();
    let body = open_program(f.asset, &bytes).unwrap().unwrap();
    for new in [NodeTemplate::Float.title(), "actually changed"] {
        let action = request(&f, new, u64::MAX);
        let proof = proof(&p, &f, &action).unwrap();
        assert!(proof.fits());
        let result = body.prepare_action(f.asset, u64::MAX, &action);
        if new == NodeTemplate::Float.title() {
            let prepared = result.unwrap().unwrap();
            assert!(
                body.is_noop_action(f.asset, u64::MAX, &action, &prepared)
                    .unwrap()
            );
            assert!(prepared.diff.changes.is_empty());
            assert!(json_len(&prepared.delta) <= proof.noop as usize);
        } else {
            assert!(result.is_err(), "proof must not bypass revision overflow");
        }
    }
}

#[test]
fn title_scalar_and_layout_goldens_match_current_native_and_wasm_policy() {
    for value in [
        0.,
        -0.,
        f64::MIN,
        f64::MAX,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::from_bits(1),
        -f64::from_bits(1),
        1e-7,
        -1e-6,
        1e20,
        -1e21,
    ] {
        assert!(json_len(&value) as u64 <= NUMBER_BYTES_UPPER);
        assert_eq!(
            json_len(&SemanticValue::Number(value)),
            26 + json_len(&value)
        );
        assert!(json_len(&SemanticValue::Number(value)) as u64 <= SEMANTIC_NUMBER_UPPER);
    }
    assert_eq!(
        json_len(&SemanticValue::Bool(false)),
        SEMANTIC_BOOL_UPPER as usize
    );
    assert_eq!(json_len(&"behavior.node_title"), 21);
    // Original CreateProfile ends in u64; appending this Option adds its exact
    // width with no new alignment hole, on either pointer width.
    #[repr(C)]
    struct OldProfile {
        node: u64,
        family: u64,
        raw_family: u64,
        node_row: u64,
        pin_row: u64,
        pins: usize,
        wire: u64,
    }
    assert_eq!(
        size_of::<CreateProfile>(),
        size_of::<OldProfile>() + size_of::<Option<FloatTitleProfile>>()
    );
    let registry = BlueprintNodeRegistry::new();
    assert_eq!(registry.definitions().len(), NodeTemplate::ALL.len());
    assert_eq!(
        registry
            .definitions()
            .iter()
            .filter(|d| d.template == NodeTemplate::Float)
            .count(),
        1
    );
    let count = registry.definitions().len() as u64;
    assert_eq!(
        title_profile_layout_upper().unwrap(),
        (1 + (count - 1) / 5) * 11 * size_of::<Option<FloatTitleProfile>>() as u64
    );
    let construction = title_profile_construction_upper().unwrap();
    assert_eq!(
        construction.resident_bytes,
        title_profile_layout_upper().unwrap()
    );
    assert_eq!(
        construction.staged_bytes,
        construction.resident_bytes + COLD_STAGE_PER_FLOAT
    );
    assert_eq!(construction.work_units, COLD_WORK_PER_FLOAT);
}

#[test]
fn title_cache_refresh_counts_cow_and_prepaid_work_remain_two_one_zero() {
    let (f, _) = defaults();
    let bytes = encode_program(&f.document).unwrap();
    let body = open_program(f.asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let key = (f.document.main_graph, f.node);
    let action = request(&f, "x", 0);
    let prepared = body.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    let x = body.transition(&prepared.delta, false).unwrap();
    let before = x.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let original_fee = before.indexes().payload_fee(key).unwrap();
    let mut next_request = request(&f, "\n", 1);
    FLOAT_CACHE_REFRESHES.with(|c| c.set(0));
    let changed = x
        .prepare_action(f.asset, 1, &next_request)
        .unwrap()
        .unwrap();
    assert_eq!(FLOAT_CACHE_REFRESHES.with(|c| c.get()), 1);
    FLOAT_CACHE_REFRESHES.with(|c| c.set(0));
    let next = x.transition(&changed.delta, false).unwrap();
    assert_eq!(FLOAT_CACHE_REFRESHES.with(|c| c.get()), 1);
    let after = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let changed_fee = after.indexes().payload_fee(key).unwrap();
    assert_eq!(original_fee.native, changed_fee.native);
    assert_ne!(original_fee.float_compact, changed_fee.float_compact);
    assert_ne!(
        original_fee, changed_fee,
        "same native size must still COW the compact fee"
    );
    let undone = next.transition(&changed.delta, true).unwrap();
    assert_eq!(
        undone
            .as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap()
            .indexes()
            .payload_fee(key),
        Some(original_fee)
    );
    let redone = undone.transition(&changed.delta, false).unwrap();
    assert_eq!(
        redone
            .as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap()
            .indexes()
            .payload_fee(key),
        Some(changed_fee)
    );
    next_request.arguments.insert(
        name("blueprint.property_value"),
        SemanticValue::Text("x".into()),
    );
    FLOAT_CACHE_REFRESHES.with(|c| c.set(0));
    let noop = x
        .prepare_action(f.asset, 1, &next_request)
        .unwrap()
        .unwrap();
    assert!(x.is_noop_action(f.asset, 1, &next_request, &noop).unwrap());
    assert_eq!(FLOAT_CACHE_REFRESHES.with(|c| c.get()), 2);
    let wire = json_len(&next_request) as u64;
    let upper = prepare_upper(before, &next_request, wire).unwrap();
    assert_eq!(
        upper.work_units,
        upper.staged_bytes
            + 16 * wire
            + 2 * cache_refresh_work(before, &next_request, wire).unwrap()
    );
    let mut moved = next_request.clone();
    moved.operation = name("blueprint.node_move");
    moved.arguments = BTreeMap::from([
        (name("blueprint.position_x"), SemanticValue::Number(12.)),
        (name("blueprint.position_y"), SemanticValue::Number(23.)),
    ]);
    FLOAT_CACHE_REFRESHES.with(|c| c.set(0));
    let moving = x.prepare_action(f.asset, 1, &moved).unwrap().unwrap();
    x.transition(&moving.delta, false).unwrap();
    assert_eq!(FLOAT_CACHE_REFRESHES.with(|c| c.get()), 0);
    assert!(
        float_title_local_proof(state, &action, json_len(&action) as u64)
            .unwrap()
            .unwrap()
            .fits()
    );
    let mut non_program = state.clone();
    non_program.schema = LIBRARY_SCHEMA;
    assert!(
        float_title_local_proof(&non_program, &action, json_len(&action) as u64)
            .unwrap()
            .is_none()
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn title_formal_typed_preflight_has_no_allocations_or_json_output() {
    use cell_project::ProjectDomainAdapter;
    let (f, _) = defaults();
    let body = open_program(f.asset, &encode_program(&f.document).unwrap())
        .unwrap()
        .unwrap();
    let adapter = BlueprintProjectAdapter::new();
    for text in ["short".to_owned(), "\"\\\n中🚀".repeat(4000)] {
        let mut large_capacity = String::with_capacity(text.len() * 4 + 1000);
        large_capacity.push_str(&text);
        let mut action = request(&f, &large_capacity, 0);
        action.arguments.insert(
            name("blueprint.property_value"),
            SemanticValue::Text(large_capacity),
        );
        let wire = json_len(&action) as u64;
        assert!(
            request_native(&action).unwrap().unwrap() >= native(&action, true).unwrap(),
            "owning KV policy must dominate the unchanged borrowed-serializer native visitor"
        );
        reset_json_output_work();
        let (upper, allocations) =
            super::super::super::wire_patch::tests::noalloc_wire_hooks::measured(|| {
                adapter.typed_action_upper_bound(f.asset, body.as_ref(), 0, &action, wire)
            });
        assert!(upper.unwrap().is_some());
        assert_eq!(
            allocations, 0,
            "entire formal hook must stay borrowed, including fallback"
        );
        assert_eq!(
            json_output_work(),
            0,
            "numeric title proof must not invoke any JSON counter"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn title_cold_constructor_allocations_and_work_stay_inside_explicit_prepayment() {
    let (f, _) = defaults();
    let s = snapshot(&f, &f.document, 0);
    let r = row(&f, &s);
    let n = node(&f, &f.document);
    let SemanticIdentity::DocumentPath { path, .. } = &r.reference.identity else {
        unreachable!()
    };
    assert_eq!(path.as_str().len(), 160);
    let SemanticIdentity::DocumentPath { path, .. } = &r.relations[0].target.identity else {
        unreachable!()
    };
    assert_eq!(path.as_str().len(), 110);
    reset_json_output_work();
    let (result, allocations, bytes) =
        super::super::super::wire_patch::tests::noalloc_wire_hooks::measured_allocated_bytes(
            || FloatTitleProfile::from_default(n, r),
        );
    assert!(result.unwrap().is_some());
    assert!(
        bytes as u64 <= COLD_STAGE_PER_FLOAT,
        "cumulative allocation bytes={bytes}, calls={allocations}"
    );
    assert!(json_output_work() <= COLD_WORK_PER_FLOAT);
    println!(
        "TITLE_COLD_PROFILE allocations={allocations} cumulative_bytes={bytes} stage={} observed_json_work={} prepaid_work={}",
        COLD_STAGE_PER_FLOAT,
        json_output_work(),
        COLD_WORK_PER_FLOAT
    );
    let input = encode_program(&f.document).unwrap();
    reset_json_output_work();
    let upper = opening_bound_after_reservation(&input).unwrap();
    assert_eq!(
        json_output_work(),
        0,
        "new profile counting cannot run while computing its reservation"
    );
    let extra = title_profile_construction_upper().unwrap();
    assert!(upper.work_units >= extra.work_units);
    assert!(upper.staged_bytes >= extra.staged_bytes);
    assert!(upper.resident_bytes >= extra.resident_bytes);
}

#[test]
fn title_absent_presentation_uses_actual_float_default_geometry() {
    let (mut f, _) = defaults();
    let graph = f.document.main_graph;
    f.document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .presentation
        .nodes
        .remove(&f.node);
    let bytes = encode_program(&f.document).unwrap();
    let body = open_program(f.asset, &bytes).unwrap().unwrap();
    let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    assert!(
        state
            .node_tables
            .get(&graph)
            .unwrap()
            .get(&f.node)
            .unwrap()
            .presentation
            .is_none()
    );
    let action = request(&f, "renamed without an override", 0);
    let bound = float_title_local_proof(state, &action, json_len(&action) as u64)
        .unwrap()
        .unwrap();
    assert!(bound.fits());
    let prepared = body.prepare_action(f.asset, 0, &action).unwrap().unwrap();
    let pair = json_len(&prepared.diff) + json_len(&prepared.reverse_diff);
    assert!(pair as u64 <= bound.pair);
    let actual = prepared
        .diff
        .changes
        .iter()
        .find_map(|change| match change {
            SemanticChange::NodeUpdated { before, .. } => Some(before),
            _ => None,
        })
        .unwrap();
    let size = NodeTemplate::Float.default_size_array();
    assert_eq!(
        actual.properties[&name("blueprint.position_x")].value,
        SemanticValue::Number(0.)
    );
    assert_eq!(
        actual.properties[&name("blueprint.position_y")].value,
        SemanticValue::Number(0.)
    );
    assert_eq!(
        actual.properties[&name("blueprint.width")].value,
        SemanticValue::Number(f64::from(size[0]))
    );
    assert_eq!(
        actual.properties[&name("blueprint.height")].value,
        SemanticValue::Number(f64::from(size[1]))
    );
}
