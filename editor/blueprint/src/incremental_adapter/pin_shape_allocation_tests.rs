//! Real producer allocations, using the original PinShape fixtures and the
//! independent author-record Diff interpreter from the parent test module.
use super::super::super::wire_patch::tests::noalloc_wire_hooks::{
    measured, measured_peak_retained_bytes,
};
use super::*;
use cell_project::{ProjectDomainAdapter, ProjectDomainTypedActionUpperBound};

fn graph_mut(document: &mut BlueprintProgramDocument) -> &mut GraphData {
    let graph = document.main_graph;
    &mut document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|candidate| candidate.id == graph)
        .unwrap()
        .data
}

fn scaled_fixture(
    count: usize,
) -> (
    AssetId,
    Arc<dyn ProjectDomainWorkingState>,
    SemanticActionRequest,
    ProjectDomainPrepareContext,
    NodeId,
) {
    let (asset, body, request, context, node) = fixture();
    let mut document = decode_program(&body.encode()).unwrap();
    let mut ids = SequenceIdGenerator::new(0x5049_4e41_1000);
    let data = graph_mut(&mut document);
    assert!(data.nodes.len() <= count);
    while data.nodes.len() < count {
        data.push_node(NodeData::new(ids.generate(), NodeTemplate::Float), [0., 0.]);
    }
    let body = open_program(asset, &encode_program(&document).unwrap())
        .unwrap()
        .unwrap();
    (asset, body, request, context, node)
}

fn set_arguments(request: &mut SemanticActionRequest, revision: u64, count: i64) {
    request.expected_revision = Some(revision);
    request.arguments.insert(
        name("blueprint.property_value"),
        SemanticValue::Integer(count),
    );
}

#[test]
fn symbol_selection_pays_its_family_and_preserves_exact_identity() {
    use crate::inspector_schema::{
        Field, ScopedSymbolKind, current_scoped_symbol_matches, current_signature_choices,
    };
    use cell_project::ProjectDomainPreparationBudget;
    use cell_semantics::{SemanticIdentity, SemanticPath};

    struct Quote;
    impl ProjectDomainPreparationBudget for Quote {
        fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
            Ok(())
        }
    }
    let environment = crate::BlueprintDefinitionEnvironment::default();
    environment.prepare(&mut Quote).unwrap();
    let mut ids = SequenceIdGenerator::new(0x5049_4e53_4300);
    let asset: AssetId = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let id = ids.generate();
    let variable = ids.generate();
    let mut data = GraphData::default();
    data.push_node(NodeData::new(id, NodeTemplate::GetVariable), [0., 0.]);
    definition
        .graphs
        .push(blueprint_definition::GraphDefinition {
            locals: Vec::new(),
            id: graph,
            name: "Graph".into(),
            data,
        });
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "Selected".into(),
        data_type: PinType::Number,
        default: blueprint_definition::AuthorValue::Number(0.),
    });
    let target = GraphTarget::Definition {
        definition: definition.id,
        graph,
    };
    let property = name("blueprint.property_value");
    let reference = |owner: AssetId| {
        SemanticValue::Reference(Box::new(crate::behavior::member_ref(
            owner.into_raw(),
            definition.id,
            "variables",
            variable,
        )))
    };
    let mut request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.symbol".into()),
            ),
            (property.clone(), reference(asset)),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    let open = |d: &BlueprintDefinition| {
        environment
            .open(asset, &serde_json::to_vec(d).unwrap())
            .unwrap()
    };
    let quote = |root: &crate::BlueprintWorkingDefinition, request: &SemanticActionRequest| {
        let wire = json_len(request) as u64;
        let (upper, allocations) = measured(|| root.prepare_with_candidate_upper(request, wire));
        assert_eq!(allocations, 0, "symbol quote borrows its source");
        upper.unwrap().unwrap()
    };
    let small = open(&definition);
    for event in 0..512 {
        definition.events.push(EventDeclaration {
            host_event: None,
            entry: None,
            id: ids.generate(),
            name: format!("Unrelated event {event}"),
            parameters: Vec::new(),
        });
    }
    let large = open(&definition);
    let current_graph = large.graph(target).unwrap();
    let view = current_graph.node_view(id).unwrap();
    let schema = large.state.schema_source();
    let choices =
        current_signature_choices(&view, Field::Symbol, schema, &[], &large, &current_graph);
    let selected = reference(asset);
    let SemanticValue::Reference(selected_ref) = &selected else {
        unreachable!()
    };
    let SemanticIdentity::DocumentPath { path, .. } = &selected_ref.identity else {
        unreachable!()
    };
    let member_path = path.as_str();
    let other: AssetId = ids.generate();
    let path_ref = |kind, path: String| {
        SemanticValue::Reference(Box::new(SemanticRef::document_path(
            name(kind),
            asset.into_raw(),
            SemanticPath::new(path).unwrap(),
        )))
    };
    let (scope, token) = member_path.rsplit_once('/').unwrap();
    for (value, expected) in [
        (selected.clone(), true),
        (SemanticValue::Null, true),
        (reference(other), false),
        (path_ref("blueprint.event", member_path.to_owned()), false),
        (
            path_ref(
                "blueprint.variable",
                format!("behavior/{other}/variables/{token}"),
            ),
            false,
        ),
        (
            path_ref("blueprint.variable", format!("{scope}/{token}/extra")),
            false,
        ),
        (
            path_ref(
                "blueprint.variable",
                format!("{scope}/{}", token.to_ascii_uppercase()),
            ),
            false,
        ),
        (SemanticValue::Text(member_path.to_owned()), false),
    ] {
        assert_eq!(choices.iter().any(|choice| choice.value == value), expected);
        let (matches, allocations) = measured(|| {
            current_scoped_symbol_matches(
                ScopedSymbolKind::Variable,
                view.template,
                schema,
                &large,
                &current_graph,
                &value,
            )
        });
        assert_eq!(matches, expected, "{value:?}");
        assert_eq!(allocations, 0, "{value:?}");
    }
    let upper = quote(&large, &request);
    assert!(
        upper.staged_bytes < quote(&small, &request).staged_bytes + 512 * 1024,
        "unrelated event rows add no variable choices"
    );
    let (accepted, peak, cumulative, _) =
        measured_peak_retained_bytes(|| large.prepare_with_candidate(0, &request, Some(&context)));
    let (prepared, expected) = accepted.unwrap().unwrap().into_parts();
    assert!(peak as u64 <= upper.resident_bytes && cumulative as u64 <= upper.staged_bytes);

    let check_transition = |source: &crate::BlueprintWorkingDefinition, reverse| {
        let upper = source
            .transition_upper(&prepared.delta, reverse, json_len(&prepared.delta) as u64)
            .unwrap()
            .unwrap();
        let (result, peak, allocation, retained) =
            measured_peak_retained_bytes(|| source.transition(&prepared.delta, reverse));
        assert!(allocation as u64 <= upper.peak.staged_bytes);
        assert!(peak as u64 <= upper.peak.resident_bytes);
        assert!(retained as u64 <= upper.retained_resident_bytes.unwrap());
        result.unwrap()
    };
    let next = check_transition(&large, false);
    assert_eq!(next.materialize(), expected.materialize());
    assert_eq!(check_transition(&next, true).materialize(), definition);
    request.arguments.insert(property, reference(other));
    let upper = quote(&large, &request);
    let (rejected, peak, cumulative, _) =
        measured_peak_retained_bytes(|| large.prepare_with_candidate(0, &request, Some(&context)));
    assert!(rejected.is_err(), "foreign symbol owner must reject");
    assert!(peak as u64 <= upper.resident_bytes && cumulative as u64 <= upper.staged_bytes);
    assert_eq!(large.materialize(), definition);
}

fn check_upper(label: &str, upper: ProjectDomainTypedActionUpperBound) {
    assert!(
        upper.work_units <= 256 << 20,
        "{label}: original Hot work cap"
    );
    assert!(
        upper.staged_bytes <= 64 << 20,
        "{label}: original Hot stage cap"
    );
    assert!(
        upper.resident_bytes <= 64 << 20,
        "{label}: original Hot resident cap"
    );
}

fn prepare(
    label: &str,
    asset: AssetId,
    body: &Arc<dyn ProjectDomainWorkingState>,
    revision: u64,
    request: &SemanticActionRequest,
    context: Option<&ProjectDomainPrepareContext>,
    expected_noop: bool,
) -> ProjectDomainDeltaResult {
    let adapter = BlueprintProjectAdapter::new();
    let wire = json_len(request) as u64;
    let (upper, allocations) = measured(|| {
        adapter.typed_action_upper_bound(asset, body.as_ref(), revision, request, wire)
    });
    let upper = upper.unwrap().unwrap();
    assert_eq!(allocations, 0, "{label}: borrowed typed budget hook");
    check_upper(label, upper);
    let shell = cell_project::project_domain_delta_shell_upper_bound(
        "cell.blueprint",
        PROGRAM_SCHEMA,
        4096,
    )
    .unwrap();
    // Both the source and original context predate the window. The returned
    // Delta/Diffs remain alive while is_noop_action may repeat preparation.
    let (result, peak, cumulative, retained) = measured_peak_retained_bytes(|| {
        let result = body
            .prepare_action_with_context(asset, revision, request, context)?
            .ok_or_else(|| invalid("PinShape fixture lost its real producer"))?;
        let noop = body.is_noop_action(asset, revision, request, &result)?;
        Ok::<_, ProjectCommandError>((result, noop))
    });
    let (prepared, noop) = result.unwrap();
    println!(
        "PIN_SHAPE_ALLOCATION {label} peak={peak} cumulative={cumulative} retained={retained} shell={shell} noop={noop} upper={upper:?}"
    );
    assert!(
        peak > 0 && retained > 0,
        "{label}: actual allocator observation"
    );
    assert!(
        peak as u64 + shell <= upper.staged_bytes,
        "{label}: actual peak plus Core shell"
    );
    assert!(
        retained as u64 + shell <= upper.resident_bytes,
        "{label}: live output plus Core shell"
    );
    assert_eq!(
        noop, expected_noop,
        "{label}: exact producer no-op decision"
    );
    assert!(json_len(&prepared.delta) <= MAX_MOVE_DELTA_BYTES);
    assert!(json_len(&prepared.diff) + json_len(&prepared.reverse_diff) <= MAX_MOVE_DIFF_BYTES);
    if noop {
        assert!(prepared.delta["property_noop"].get("pin_shape").is_some());
        assert!(prepared.delta["property_noop"]["pin_shape"]["birth"].is_null());
        assert!(prepared.diff.changes.is_empty() && prepared.reverse_diff.changes.is_empty());
        assert!(body.transition(&prepared.delta, false).is_err());
    } else {
        assert!(prepared.delta.get("pin_shape").is_some());
        assert!(prepared.delta.get("property_topology").is_none());
        validate_persisted(asset, &prepared.delta).unwrap();
    }
    prepared
}

fn transition(
    label: &str,
    body: &Arc<dyn ProjectDomainWorkingState>,
    delta: &serde_json::Value,
    reverse: bool,
) -> Arc<dyn ProjectDomainWorkingState> {
    let budget = body
        .transition_budget_upper_bound(delta, reverse, json_len(delta) as u64)
        .unwrap()
        .unwrap();
    let upper = budget.peak;
    let retained_upper = budget.retained_resident_bytes.unwrap();
    check_upper(label, upper);
    let (result, peak, cumulative, retained) =
        measured_peak_retained_bytes(|| body.transition(delta, reverse));
    let result = result.unwrap();
    println!(
        "PIN_SHAPE_TRANSITION {label} reverse={reverse} peak={peak} cumulative={cumulative} retained={retained} upper={upper:?} retained_upper={retained_upper}"
    );
    assert!(peak > 0 && retained > 0);
    assert!(
        peak as u64 <= upper.staged_bytes && cumulative as u64 <= upper.staged_bytes,
        "{label}: transition peak and cumulative staging"
    );
    assert!(
        retained as u64 <= retained_upper && retained_upper <= upper.resident_bytes,
        "{label}: transition live root"
    );
    result
}

fn changed(
    label: &str,
    asset: AssetId,
    body: &Arc<dyn ProjectDomainWorkingState>,
    revision: u64,
    request: &SemanticActionRequest,
    context: Option<&ProjectDomainPrepareContext>,
) -> Arc<dyn ProjectDomainWorkingState> {
    let before = body.encode();
    let prepared = prepare(label, asset, body, revision, request, context, false);
    let next = transition(label, body, &prepared.delta, false);
    let after = next.encode();
    // Use the original command context, not a birth copied from the returned
    // Delta, as the full adapter's independent Pin-identity authority.
    let birth = context.map(|value| PropertyPinBirth::from_context(asset, value).unwrap());
    let full = crate::program_adapter::apply_with_pin_identity(
        asset,
        &before,
        revision,
        request,
        &Default::default(),
        PinIdentitySource::ProgramConfirmed(birth.as_ref()),
    )
    .unwrap();
    assert_eq!(
        after, full.bytes,
        "{label}: independent full author reducer"
    );
    assert_eq!(
        apply_pin_records(&before, &prepared.diff),
        after,
        "{label}: complete forward author Diff"
    );
    assert_eq!(
        apply_pin_records(&after, &prepared.reverse_diff),
        before,
        "{label}: complete reverse author Diff"
    );
    let inverse = transition(label, &next, &prepared.delta, true);
    assert_eq!(
        inverse.encode(),
        before,
        "{label}: exact inverse author bytes"
    );
    assert_eq!(
        inverse.transition(&prepared.delta, false).unwrap().encode(),
        after,
        "{label}: exact redo"
    );
    assert_eq!(
        body.encode(),
        before,
        "{label}: borrowed source remains immutable"
    );
    // The trait promises a conservative encoding upper; complete author bytes
    // are checked independently above against the full reducer and both Diffs.
    assert!(next.encoded_size_upper_bound() >= after.len());
    next
}

#[test]
fn format_grow_and_shrink_fit_actual_allocations_at_100_600_800() {
    for count in [100usize, 600, 800] {
        let (asset, body, mut request, context, node) = scaled_fixture(count);
        let before = body.encode();
        let old = pins(body.as_ref(), node);
        assert_eq!(old.len(), 3);
        set_arguments(&mut request, 0, 2);
        assert!(body.prepare_action(asset, 0, &request).is_err());
        let next = changed(
            &format!("FormatText {count} grow 1->2"),
            asset,
            &body,
            0,
            &request,
            Some(&context),
        );
        let grown = pins(next.as_ref(), node);
        assert_eq!(grown.len(), 4);
        assert_eq!(&grown[..2], &old[..2]);
        assert_eq!(grown[3], old[2]);
        set_arguments(&mut request, 1, 1);
        let shrunk = changed(
            &format!("FormatText {count} shrink 2->1"),
            asset,
            &next,
            1,
            &request,
            None,
        );
        assert_eq!(pins(shrunk.as_ref(), node), old);
        assert_eq!(shrunk.encode(), before);
    }
}

#[test]
fn maximum_format_pins_long_payload_and_exact_noop_keep_real_outputs_bounded() {
    let (asset, body, mut request, context, node) = scaled_fixture(800);
    let mut document = decode_program(&body.encode()).unwrap();
    let selected = graph_mut(&mut document)
        .nodes
        .iter_mut()
        .find(|n| n.id == node)
        .unwrap();
    selected.title = "T".repeat(30 * 1024);
    selected.property = NodeProperty::Text(format!("Value: {{0}} {}", "v".repeat(30 * 1024)));
    let before = encode_program(&document).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    set_arguments(&mut request, 0, 8);
    let grown = changed(
        "FormatText long grow 1->8",
        asset,
        &body,
        0,
        &request,
        Some(&context),
    );
    assert_eq!(pins(grown.as_ref(), node).len(), 10);
    let grown_bytes = grown.encode();
    set_arguments(&mut request, u64::MAX, 8);
    prepare(
        "FormatText long 8 noop at revision ceiling",
        asset,
        &grown,
        u64::MAX,
        &request,
        None,
        true,
    );
    assert_eq!(grown.encode(), grown_bytes);
    set_arguments(&mut request, 1, 1);
    let shrunk = changed(
        "FormatText long shrink 8->1",
        asset,
        &grown,
        1,
        &request,
        None,
    );
    assert_eq!(shrunk.encode(), before);
    set_arguments(&mut request, 2, 1);
    prepare(
        "FormatText long 1 noop",
        asset,
        &shrunk,
        2,
        &request,
        None,
        true,
    );
    assert_eq!(shrunk.encode(), before);
}

#[test]
fn retired_edges_routes_and_group_pins_are_metered_and_independently_reversible() {
    let (asset, body, mut request, _, target) = scaled_fixture(797);
    let mut document = decode_program(&body.encode()).unwrap();
    let mut ids = SequenceIdGenerator::new(0x5049_4e41_2000);
    let data = graph_mut(&mut document);
    let format = data.nodes.iter_mut().find(|n| n.id == target).unwrap();
    let output = format.pins.pop().unwrap();
    format.format_text_arguments = 3;
    format.pins.extend([ids.generate(), ids.generate(), output]);
    let old_pins = format.pins.clone();
    data.presentation.nodes.get_mut(&target).unwrap().size[1] += 56.;
    let mut edges = Vec::new();
    for slot in [2usize, 1, 3] {
        let source = NodeData::new(ids.generate(), NodeTemplate::Float);
        edges.push(ConnectionData {
            from_node: source.id,
            from_pin: source.pins[0],
            to_node: target,
            to_pin: old_pins[slot],
        });
        data.push_node(source, [0., 0.]);
    }
    data.connections = edges.clone();
    let route = ids.generate();
    data.presentation.routes.insert(
        route,
        WireRoute {
            id: route,
            connection: edges[0].clone(),
            points: vec![[-0., 0.], [8., -0.]],
            name: Some("retired route".into()),
        },
    );
    let parent = ids.generate();
    let child = ids.generate();
    for (id, owner) in [(parent, None), (child, Some(parent))] {
        data.presentation.groups.insert(
            id,
            CollapsedGroup {
                id,
                title: "retired interface".into(),
                members: vec![target],
                parent: owner,
                position: [0., 0.],
                size: [500., 300.],
            },
        );
    }
    let exposed = |pin| blueprint_definition::GroupPin { node: target, pin };
    data.presentation
        .group_pins
        .insert(parent, vec![exposed(old_pins[2]), exposed(old_pins[1])]);
    data.presentation
        .group_pins
        .insert(child, vec![exposed(old_pins[3])]);
    let before = encode_program(&document).unwrap();
    let body = open_program(asset, &before).unwrap().unwrap();
    set_arguments(&mut request, 0, 1);
    let next = changed(
        "FormatText 800 retired attachment closure",
        asset,
        &body,
        0,
        &request,
        None,
    );
    let mut after = decode_program(&next.encode()).unwrap();
    let data = graph_mut(&mut after);
    assert_eq!(data.nodes.len(), 800);
    assert_eq!(data.connections, vec![edges[1].clone()]);
    assert!(!data.presentation.routes.contains_key(&route));
    assert_eq!(
        data.presentation.group_pins[&parent],
        vec![exposed(old_pins[1])]
    );
    assert!(!data.presentation.group_pins.contains_key(&child));
    assert_eq!(
        pins(next.as_ref(), target),
        vec![old_pins[0], old_pins[1], output]
    );
}

#[test]
fn real_sdk_error_mode_growth_shrink_and_noop_include_current_context_allocations() {
    for count in [100usize, 800] {
        let (asset, body, _, context, _) = scaled_fixture(count - 1);
        let mut document = decode_program(&body.encode()).unwrap();
        let graph = document.main_graph;
        let definition = document.attachment.inline_definition_mut().unwrap();
        let node =
            crate::function_library::create_call(definition, graph, error_sdk::entry(), [0., 0.])
                .unwrap();
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph,
        };
        let mut ids = SequenceIdGenerator::new(0x5049_4e41_3000);
        let before = encode_program(&document).unwrap();
        let body = open_program(asset, &before).unwrap().unwrap();
        let old = pins(body.as_ref(), node);
        let mut request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset.into_raw(), target, node),
            operation: name("blueprint.library_error_mode"),
            arguments: BTreeMap::from([(
                name("blueprint.error_mode"),
                SemanticValue::Text("capture_business".into()),
            )]),
            expected_revision: Some(0),
            dry_run: false,
        };
        assert!(body.prepare_action(asset, 0, &request).is_err());
        let grown = changed(
            &format!("SDK {count} capture_business"),
            asset,
            &body,
            0,
            &request,
            Some(&context),
        );
        let new = pins(grown.as_ref(), node);
        assert!(new.len() > old.len());
        assert!(old.iter().all(|pin| new.contains(pin)));
        request.expected_revision = Some(1);
        let grown_bytes = grown.encode();
        prepare(
            &format!("SDK {count} exact capture noop"),
            asset,
            &grown,
            1,
            &request,
            None,
            true,
        );
        assert_eq!(grown.encode(), grown_bytes);
        request.arguments.insert(
            name("blueprint.error_mode"),
            SemanticValue::Text("propagate".into()),
        );
        let shrunk = changed(
            &format!("SDK {count} propagate"),
            asset,
            &grown,
            1,
            &request,
            None,
        );
        assert_eq!(pins(shrunk.as_ref(), node), old);
        // Changing error mode preserves an already expanded presentation height.
        // This second forward command restores the original Pins, not the
        // original geometry; changed() checks each command's real Undo/Redo.
        let mut grown_document = decode_program(&grown_bytes).unwrap();
        let grown_height = graph_mut(&mut grown_document).presentation.nodes[&node].size[1];
        let mut expected = decode_program(&before).unwrap();
        let presentation = graph_mut(&mut expected)
            .presentation
            .nodes
            .get_mut(&node)
            .unwrap();
        assert!(grown_height >= presentation.size[1]);
        presentation.size[1] = grown_height;
        let shrunk_bytes = shrunk.encode();
        assert_eq!(
            shrunk_bytes,
            encode_program(&expected).unwrap(),
            "mode round trip preserves only the expanded height"
        );
        assert_eq!(
            body.encode(),
            before,
            "original SDK source remains immutable"
        );
        request.expected_revision = Some(2);
        prepare(
            &format!("SDK {count} exact propagate noop"),
            asset,
            &shrunk,
            2,
            &request,
            None,
            true,
        );
        assert_eq!(shrunk.encode(), shrunk_bytes);
    }
}
