use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainPrepareContext, ProjectEditCursor};
fn setup() -> (
    db::AssetId,
    EmbeddedBehavior<cell_project::ProjectDomainAssetReference, NoLocalTarget>,
    SemanticActionRequest,
    ProjectDomainPrepareContext,
) {
    let mut ids = SequenceIdGenerator::new(982_333_000);
    let asset: db::AssetId = ids.generate();
    let body = behavior::deterministic_initial_behavior(asset.into_raw());
    let graph = GraphTarget::Definition {
        definition: body.definition.id,
        graph: body.definition.main_event_graph.unwrap(),
    };
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: graph_semantic_ref(asset.into_raw(), graph),
        operation: OPERATION.parse().unwrap(),
        arguments: BTreeMap::new(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    );
    (asset, body, request, context)
}
fn obj(items: impl IntoIterator<Item = (&'static str, SemanticValue)>) -> SemanticValue {
    SemanticValue::Object(items.into_iter().map(|(k, v)| (key(k), v)).collect())
}
fn txt(v: &str) -> SemanticValue {
    SemanticValue::Text(v.into())
}
fn alias(name: &str, pin: Option<i64>) -> SemanticValue {
    let mut fields = BTreeMap::from([(key("behavior.node_alias"), txt(name))]);
    if let Some(pin) = pin {
        fields.insert(key("behavior.pin_index"), SemanticValue::Integer(pin));
    }
    SemanticValue::Object(fields)
}
fn step(
    operation: &str,
    arguments: SemanticValue,
    target: Option<SemanticValue>,
    name: Option<&str>,
) -> SemanticValue {
    let mut value = BTreeMap::from([
        (key("behavior.operation"), txt(operation)),
        (key("behavior.arguments"), arguments),
    ]);
    if let Some(target) = target {
        value.insert(key("behavior.target"), target);
    }
    if let Some(name) = name {
        value.insert(key("behavior.alias"), txt(name));
    }
    SemanticValue::Object(value)
}
fn create(template: NodeTemplate, name: &str) -> SemanticValue {
    let kind = BlueprintNodeRegistry::new()
        .definition(template)
        .kind
        .to_string();
    step(
        "blueprint.node_create",
        obj([("blueprint.node_kind", txt(&kind))]),
        None,
        Some(name),
    )
}
fn valid_actions() -> Vec<SemanticValue> {
    vec![
        create(NodeTemplate::Float, "a"),
        create(NodeTemplate::Float, "b"),
        create(NodeTemplate::Add, "sum"),
        step(
            "blueprint.property_set",
            obj([
                ("blueprint.property_name", txt("blueprint.title")),
                ("blueprint.property_value", txt("Coefficient a")),
            ]),
            Some(alias("a", None)),
            None,
        ),
        step(
            "blueprint.pin_connect",
            obj([("blueprint.target_pin", alias("sum", Some(0)))]),
            Some(alias("a", Some(0))),
            None,
        ),
        step(
            "blueprint.pin_connect",
            obj([("blueprint.target_pin", alias("sum", Some(1)))]),
            Some(alias("b", Some(0))),
            None,
        ),
    ]
}
fn run(
    asset: db::AssetId,
    body: &EmbeddedBehavior<cell_project::ProjectDomainAssetReference, NoLocalTarget>,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
) -> Result<
    behavior::BehaviorApplyResult<cell_project::ProjectDomainAssetReference, NoLocalTarget>,
    ProjectCommandError,
> {
    author_identity::with_confirmed_behavior_ids(asset, 0, request, context, || {
        behavior::apply_behavior_request(
            asset.into_raw(),
            0,
            Some(body),
            request,
            &StandaloneBehaviorHost,
        )
    })
}
#[test]
fn two_identical_creations_alias_wires_and_full_replay_are_exact() {
    let (asset, body, mut request, context) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let before = serde_json::to_vec(&body).unwrap();
    let one = run(asset, &body, &request, &context).unwrap();
    let two = run(asset, &body, &request, &context).unwrap();
    assert_eq!(
        serde_json::to_vec(&one.behavior).unwrap(),
        serde_json::to_vec(&two.behavior).unwrap()
    );
    assert_eq!(one.diff, two.diff);
    assert_eq!(one.reverse_diff, two.reverse_diff);
    assert_eq!(serde_json::to_vec(&body).unwrap(), before);
    let actual = one.behavior.unwrap();
    let data = actual
        .definition
        .graph(actual.definition.main_event_graph.unwrap())
        .unwrap();
    assert_eq!(data.nodes.len(), 3);
    assert_eq!(data.connections.len(), 2);
    assert_ne!(data.nodes[0].id, data.nodes[1].id);
    assert_eq!(data.nodes[0].title, "Coefficient a");
}
#[test]
fn whole_candidate_fails_atomically_on_forward_alias_nested_batch_or_raw_record() {
    let (asset, body, mut request, context) = setup();
    let original = serde_json::to_vec(&body).unwrap();
    for bad in [
        step(
            "blueprint.pin_connect",
            obj([("blueprint.target_pin", alias("later", Some(0)))]),
            Some(alias("a", Some(0))),
            None,
        ),
        step(
            OPERATION,
            obj([("behavior.actions", SemanticValue::List(valid_actions()))]),
            None,
            None,
        ),
        obj([
            ("behavior.operation", txt("blueprint.node_create")),
            ("behavior.arguments", obj([])),
            ("behavior.graph_data", obj([])),
        ]),
        step(
            "blueprint.node_create",
            obj([("blueprint.node_kind", txt("wrong.kind"))]),
            None,
            Some("a"),
        ),
    ] {
        let mut actions = vec![create(NodeTemplate::Float, "a")];
        actions.push(bad);
        request
            .arguments
            .insert(key("behavior.actions"), SemanticValue::List(actions));
        assert!(run(asset, &body, &request, &context).is_err());
        assert_eq!(serde_json::to_vec(&body).unwrap(), original);
        assert!(author_identity::current_context().is_none());
    }
}
#[test]
fn target_and_existing_aliases_cannot_cross_graphs_and_actions_are_bounded() {
    let (asset, body, mut request, context) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(vec![create(NodeTemplate::Float, "n"); MAX_ACTIONS + 1]),
    );
    assert!(run(asset, &body, &request, &context).is_err());
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let mut ids = SequenceIdGenerator::new(1_982_333_000);
    let foreign = graph_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: body.definition.id,
            graph: ids.generate(),
        },
    );
    request.arguments.insert(
        key("behavior.aliases"),
        SemanticValue::List(vec![obj([
            ("behavior.alias", txt("existing")),
            (
                "behavior.reference",
                SemanticValue::Reference(Box::new(foreign)),
            ),
        ])]),
    );
    assert!(run(asset, &body, &request, &context).is_err());
    request.arguments.remove(&key("behavior.aliases"));
    assert!(
        behavior::apply_behavior_request(
            asset.into_raw(),
            0,
            Some(&body),
            &request,
            &StandaloneBehaviorHost
        )
        .is_err()
    );
}

#[test]
fn shared_projection_matches_each_original_mutator_and_eliminates_graph_clones() {
    let (asset, body, mut request, context) = setup();
    let mut actions = valid_actions();
    actions.push(step(
        "blueprint.node_move",
        obj([
            ("blueprint.position_x", SemanticValue::Number(150.)),
            ("blueprint.position_y", SemanticValue::Number(70.)),
        ]),
        Some(alias("b", None)),
        None,
    ));
    request
        .arguments
        .insert(key("behavior.actions"), SemanticValue::List(actions));
    let project = |reuse| {
        author_identity::with_confirmed_behavior_ids(asset, 0, &request, &context, || {
            let mut candidate = body.clone();
            let capture = BlueprintCodecWorkCapture::start();
            super::apply_projection(
                asset.into_raw(),
                &mut candidate,
                &request,
                &StandaloneBehaviorHost,
                &Default::default(),
                crate::property_pin_birth::PinIdentitySource::ProgramConfirmed(Some(
                    &crate::property_pin_birth::PropertyPinBirth::from_context(asset, &context)?,
                )),
                reuse,
            )?;
            capture.stop();
            behavior::validate_behavior(asset.into_raw(), &candidate, &StandaloneBehaviorHost)?;
            Ok((candidate, capture.snapshot().graph_projection_clones))
        })
        .unwrap()
    };
    let (fast, fast_clones) = project(true);
    let (oracle, oracle_clones) = project(false);
    assert_eq!(
        serde_json::to_vec(&fast).unwrap(),
        serde_json::to_vec(&oracle).unwrap()
    );
    assert_eq!(fast_clones, 0);
    assert!(oracle_clones > 0);
    let before = behavior::shared_behavior_snapshot(
        asset.into_raw(),
        0,
        Some(&body),
        &StandaloneBehaviorHost,
    )
    .unwrap();
    let a = behavior::shared_behavior_snapshot(
        asset.into_raw(),
        1,
        Some(&fast),
        &StandaloneBehaviorHost,
    )
    .unwrap();
    let b = behavior::shared_behavior_snapshot(
        asset.into_raw(),
        1,
        Some(&oracle),
        &StandaloneBehaviorHost,
    )
    .unwrap();
    assert_eq!(
        cell_semantics::diff_complete_snapshots(&before, &a).unwrap(),
        cell_semantics::diff_complete_snapshots(&before, &b).unwrap()
    );
}

#[test]
fn auxiliary_routes_keep_original_disconnect_reconnect_retirement() {
    let (asset, body, mut request, context) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let mut source = run(asset, &body, &request, &context)
        .unwrap()
        .behavior
        .unwrap();
    let GraphTarget::Definition { graph, .. } = parse_graph_target(&request.target).unwrap().1;
    let edge = source.definition.graph(graph).unwrap().connections[0].clone();
    let mut ids = SequenceIdGenerator::new(7_982_333_000);
    let route = ids.generate();
    source
        .definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .presentation
        .routes
        .insert(
            route,
            crate::WireRoute {
                id: route,
                connection: edge.clone(),
                points: vec![[4., 8.]],
                name: None,
            },
        );
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(vec![
            step(
                "blueprint.pin_disconnect",
                obj([]),
                Some(SemanticValue::Reference(Box::new(pin_semantic_ref(
                    asset.into_raw(),
                    parse_graph_target(&request.target).unwrap().1,
                    edge.from_node,
                    edge.from_pin,
                )))),
                None,
            ),
            step(
                "blueprint.pin_connect",
                obj([(
                    "blueprint.target_pin",
                    SemanticValue::Reference(Box::new(pin_semantic_ref(
                        asset.into_raw(),
                        parse_graph_target(&request.target).unwrap().1,
                        edge.to_node,
                        edge.to_pin,
                    ))),
                )]),
                Some(SemanticValue::Reference(Box::new(pin_semantic_ref(
                    asset.into_raw(),
                    parse_graph_target(&request.target).unwrap().1,
                    edge.from_node,
                    edge.from_pin,
                )))),
                None,
            ),
        ]),
    );
    let run_mode = |reuse| {
        author_identity::with_confirmed_behavior_ids(asset, 0, &request, &context, || {
            let mut candidate = source.clone();
            super::apply_projection(
                asset.into_raw(),
                &mut candidate,
                &request,
                &StandaloneBehaviorHost,
                &Default::default(),
                crate::property_pin_birth::PinIdentitySource::Unconfirmed,
                reuse,
            )?;
            Ok(candidate)
        })
        .unwrap()
    };
    let fast = run_mode(true);
    let slow = run_mode(false);
    assert_eq!(fast, slow);
    assert!(
        !fast
            .definition
            .graph(graph)
            .unwrap()
            .presentation
            .routes
            .contains_key(&route)
    );
}

struct Meter;
impl HostPricing for Meter {
    fn local_shape(&self) -> crate::BlueprintDefinitionWitnessShape {
        Default::default()
    }
    fn local_key(&self, _: &SemanticRef) -> Option<CellId> {
        None
    }
    fn callback_upper(
        &self,
        _: CellId,
        _: u64,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
        Err(fail("standalone has no local callbacks"))
    }
}
impl cell_project::ProjectDomainPreparationBudget for Meter {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

#[test]
fn indexed_sequence_alias_receipt_roundtrips_and_rechecks_original_intent_on_retired_root() {
    let (asset, body, mut request, ctx) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let env = crate::BlueprintDefinitionEnvironment::default();
    env.prepare(&mut Meter).unwrap();
    let raw = serde_json::to_vec_pretty(&body.definition).unwrap();
    let d = env.open(asset, &raw).unwrap();
    let a = crate::attachment_working::AttachmentWorking::from_inline(
        SequenceIdGenerator::new(9009).generate(),
        d.clone(),
        body.slot,
        |l: &NoLocalTarget| match *l {},
    )
    .unwrap();
    let input = serde_json::to_vec(&request).unwrap().len() as u64;
    let upper = prepare_indexed_upper(&d, &request, input).unwrap();
    println!("graph_actions indexed A {upper:?} input={input}");
    let (delta, slot, next) =
        author_identity::with_confirmed_behavior_ids(asset, 0, &request, &ctx, || {
            prepare_indexed(
                &a,
                0,
                &request,
                &ctx,
                &StandaloneBehaviorHost,
                &Default::default(),
                &Meter,
            )?
            .ok_or_else(|| fail("missing sequence"))
        })
        .unwrap();
    assert!(slot.records().is_empty());
    validate_sequence(asset, &delta).unwrap();
    let end = next.working_definition().unwrap();
    let wire = serde_json::to_vec(&delta).unwrap().len() as u64;
    let t = transition_sequence_upper(end, &delta, true, wire).unwrap();
    println!("graph_actions indexed reverse T {t:?} wire={wire}");
    let reverted = a
        .with_definition(transition_sequence(end, &delta, true).unwrap())
        .unwrap();
    let checked = author_identity::with_confirmed_behavior_ids(asset, 0, &request, &ctx, || {
        verifies_replayed_intent(
            &reverted,
            0,
            &request,
            &ctx,
            &StandaloneBehaviorHost,
            &Default::default(),
            &delta,
            None,
            &Meter,
        )?
        .ok_or_else(|| fail("missing verified sequence"))
    })
    .unwrap();
    let final_body = checked.materialize();
    assert_eq!(
        serde_json::to_value(final_body).unwrap(),
        serde_json::to_value(next.materialize()).unwrap()
    );
    let graph = end
        .graph(parse_graph_target(&request.target).unwrap().1)
        .unwrap();
    assert_eq!(graph.node_count(), 3);
    assert_eq!(graph.connection_count(), 2);
    assert_eq!(
        serde_json::to_value(reverted.materialize().inline_definition().unwrap()).unwrap(),
        serde_json::to_value(body.definition).unwrap()
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn indexed_sequence_born_scalar_retains_a_directional_step_budget() {
    use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_retained_bytes;

    let (asset, body, mut request, ctx) = setup();
    let mut actions = Vec::new();
    for (name, template) in [("number", NodeTemplate::Float), ("sum", NodeTemplate::Add)] {
        actions.push(create(template, name));
        actions.push(step(
            "blueprint.property_set",
            obj([
                ("blueprint.property_name", txt("blueprint.title")),
                (
                    "blueprint.property_value",
                    txt(&format!("Title for {name}")),
                ),
            ]),
            Some(alias(name, None)),
            None,
        ));
    }
    request
        .arguments
        .insert(key("behavior.actions"), SemanticValue::List(actions));
    let env = crate::BlueprintDefinitionEnvironment::default();
    env.prepare(&mut Meter).unwrap();
    let source = env
        .open(asset, &serde_json::to_vec_pretty(&body.definition).unwrap())
        .unwrap();
    let attachment = crate::attachment_working::AttachmentWorking::from_inline(
        SequenceIdGenerator::new(9009).generate(),
        source.clone(),
        body.slot,
        |local: &NoLocalTarget| match *local {},
    )
    .unwrap();
    let (delta, slot, expected) =
        author_identity::with_confirmed_behavior_ids(asset, 0, &request, &ctx, || {
            prepare_indexed(
                &attachment,
                0,
                &request,
                &ctx,
                &StandaloneBehaviorHost,
                &Default::default(),
                &Meter,
            )?
            .ok_or_else(|| fail("missing titled insert sequence"))
        })
        .unwrap();
    assert!(slot.records().is_empty());
    let wire = serde_json::to_vec(&delta).unwrap().len() as u64;
    let end = expected.working_definition().unwrap();
    let replay = |source, reverse| {
        let upper = transition_sequence_upper(source, &delta, reverse, wire).unwrap();
        let additive =
            receipt_budget::transition_sequence_quote(source, &delta, reverse, wire, false)
                .unwrap();
        assert_eq!(upper.peak.staged_bytes, additive.peak.staged_bytes);
        assert_eq!(upper.peak.work_units, additive.peak.work_units);
        assert_eq!(
            upper.retained_resident_bytes,
            additive.retained_resident_bytes
        );
        assert!(
            upper.peak.resident_bytes < additive.peak.resident_bytes,
            "reverse={reverse}: sequential={upper:?}, additive={additive:?}",
        );
        let quoted_retained = upper
            .retained_resident_bytes
            .expect("directional COW retention");
        let (result, peak, allocated, retained) =
            measured_peak_retained_bytes(|| transition_sequence(source, &delta, reverse));
        assert!(
            peak as u64 <= upper.peak.resident_bytes
                && allocated as u64 <= upper.peak.staged_bytes
                && retained as u64 <= quoted_retained,
            "reverse={reverse}: actual peak={peak}, allocated={allocated}, retained={retained}, quote={upper:?}",
        );
        assert!(retained > 0 && quoted_retained <= upper.peak.resident_bytes);
        result.unwrap()
    };
    let forward = attachment.with_definition(replay(&source, false)).unwrap();
    assert_eq!(
        serde_json::to_value(forward.materialize()).unwrap(),
        serde_json::to_value(expected.materialize()).unwrap(),
    );
    let restored = attachment.with_definition(replay(end, true)).unwrap();
    assert_eq!(
        serde_json::to_value(restored.materialize()).unwrap(),
        serde_json::to_value(attachment.materialize()).unwrap(),
    );
    for (source, direction, input) in [
        (&attachment, false, &attachment),
        (&expected, true, &restored),
    ] {
        let proof = verification_window(
            source.working_definition().unwrap(),
            &delta,
            direction,
            wire,
            &request,
        )
        .unwrap()
        .with_host_pricing(source, &Meter)
        .unwrap();
        assert!(proof.uses_sequential_resident());
        let upper = proof.upper();
        let (checked, peak, allocated, _) = measured_peak_retained_bytes(|| {
            author_identity::with_confirmed_behavior_ids(asset, 0, &request, &ctx, || {
                verifies_replayed_intent_in_window(
                    input,
                    0,
                    &request,
                    &ctx,
                    &StandaloneBehaviorHost,
                    &Default::default(),
                    &delta,
                    None,
                    proof,
                    &Meter,
                )?
                .ok_or_else(|| fail("missing verified titled insert sequence"))
            })
        });
        let checked = checked.unwrap();
        assert!(
            peak as u64 <= upper.resident_bytes && allocated as u64 <= upper.staged_bytes,
            "reverse={direction}: verification peak={peak}, allocated={allocated}, quote={upper:?}",
        );
        assert_eq!(
            serde_json::to_value(checked.materialize()).unwrap(),
            serde_json::to_value(expected.materialize()).unwrap(),
        );
    }
}

#[test]
fn borrowed_sequence_profile_rejects_malformed_extent_before_alias_or_request_decoding() {
    let (_, _, mut request, _) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let raw = serde_json::to_value(&request).unwrap();
    let wire = serde_json::to_vec(&request).unwrap().len() as u64;
    assert_eq!(validate_raw_request_extent(&raw).unwrap(), wire);
    assert_eq!(validate_request_extent(&request).unwrap(), wire);

    let mut invalid = raw.clone();
    invalid["arguments"]["behavior.actions"]["value"] =
        serde_json::Value::Array(vec![serde_json::Value::Null; MAX_ACTIONS + 1]);
    assert!(validate_raw_request_extent(&invalid).is_err());

    let mut invalid = raw.clone();
    invalid["arguments"]["behavior.actions"]["value"][0]["value"]["behavior.arguments"]["value"]
        ["payload"] = serde_json::json!({"kind":"text","value":"x".repeat(256*1024)});
    assert!(validate_raw_request_extent(&invalid).is_err());
    let mut nested = serde_json::json!({"kind":"null"});
    for _ in 0..34 {
        nested = serde_json::json!({"kind":"list","value":[nested]})
    }
    let mut invalid = raw.clone();
    invalid["arguments"]["behavior.actions"]["value"][0]["value"]["behavior.arguments"]["value"]
        ["nested"] = nested;
    assert!(validate_raw_request_extent(&invalid).is_err());
    let mut ambiguous = raw;
    ambiguous["arguments"]["behavior.actions"]["value"][4]["value"]["behavior.target"]["value"]["behavior.pin_key"] =
        serde_json::json!({"kind":"text","value":"wrong"});
    assert!(validate_raw_request_extent(&ambiguous).is_err());
}

#[test]
fn inline_sequence_matches_full_alias_creation_and_reverses_in_dependency_order() {
    use cell_semantics::SemanticChange;
    let (asset, body, mut request, context) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let env = crate::BlueprintDefinitionEnvironment::default();
    env.prepare(&mut Meter).unwrap();
    let before = env
        .open(asset, &serde_json::to_vec_pretty(&body.definition).unwrap())
        .unwrap();
    let full = run(asset, &body, &request, &context)
        .unwrap()
        .behavior
        .unwrap();
    let (result, next) =
        author_identity::with_confirmed_behavior_ids(asset, 0, &request, &context, || {
            before.prepare_inline_sequence(0, &request, &context)
        })
        .unwrap()
        .unwrap();
    assert_eq!(next.materialize(), full.definition);
    let keys = before.changed_record_keys(&result.delta).unwrap();
    use crate::BlueprintDefinitionRecordKey as K;
    assert_eq!(
        keys.iter().filter(|key| matches!(key, K::Node(..))).count(),
        3
    );
    assert_eq!(
        keys.iter().filter(|key| matches!(key, K::Wire(..))).count(),
        2
    );
    let counts = |diff: &cell_semantics::SemanticDiff| {
        diff.changes
            .iter()
            .filter_map(|change| match change {
                SemanticChange::PropertyChanged {
                    property,
                    before: Some(SemanticValue::Integer(a)),
                    after: Some(SemanticValue::Integer(b)),
                    ..
                } if property.as_str() == "blueprint.node_count" => Some((*a, *b)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(counts(&result.diff), [(0, 1), (1, 2), (2, 3)]);
    assert_eq!(counts(&result.reverse_diff), [(3, 2), (2, 1), (1, 0)]);
    let reverse = &result.reverse_diff.changes;
    let disconnect = reverse.iter().rposition(|change| matches!(change, SemanticChange::RelationRemoved { relation } if relation.kind.as_str() == "blueprint.connected_to")).unwrap();
    let remove = reverse
        .iter()
        .position(|change| matches!(change, SemanticChange::NodeRemoved { .. }))
        .unwrap();
    assert!(disconnect < remove);
    assert_eq!(
        transition_sequence(&next, &result.delta, true)
            .unwrap()
            .materialize(),
        body.definition
    );
}

#[test]
fn inline_sequence_existing_alias_net_noop_and_failed_tail_leave_source_intact() {
    let (asset, body, mut request, context) = setup();
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(valid_actions()),
    );
    let source = run(asset, &body, &request, &context)
        .unwrap()
        .behavior
        .unwrap();
    let env = crate::BlueprintDefinitionEnvironment::default();
    env.prepare(&mut Meter).unwrap();
    let before = env
        .open(
            asset,
            &serde_json::to_vec_pretty(&source.definition).unwrap(),
        )
        .unwrap();
    let graph = parse_graph_target(&request.target).unwrap().1;
    let node = &source
        .definition
        .graph(source.definition.main_event_graph.unwrap())
        .unwrap()
        .nodes[0];
    let rename = |title: &str| {
        step(
            "blueprint.property_set",
            obj([
                ("blueprint.property_name", txt("blueprint.title")),
                ("blueprint.property_value", txt(title)),
            ]),
            Some(alias("existing", None)),
            None,
        )
    };
    request.arguments.insert(
        key("behavior.aliases"),
        SemanticValue::List(vec![obj([
            ("behavior.alias", txt("existing")),
            (
                "behavior.reference",
                SemanticValue::Reference(Box::new(node_semantic_ref(
                    asset.into_raw(),
                    graph,
                    node.id,
                ))),
            ),
        ])]),
    );
    let apply = |request: &SemanticActionRequest| {
        author_identity::with_confirmed_behavior_ids(asset, 0, request, &context, || {
            before.prepare_inline_sequence(0, request, &context)
        })
    };
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(vec![rename("temporary"), rename(&node.title)]),
    );
    let (result, next) = apply(&request).unwrap().unwrap();
    assert!(result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty());
    assert_eq!(next.materialize(), source.definition);
    request.arguments.insert(
        key("behavior.actions"),
        SemanticValue::List(vec![
            rename("temporary"),
            step(
                "blueprint.pin_disconnect",
                obj([]),
                Some(alias("existing", Some(999))),
                None,
            ),
        ]),
    );
    assert!(apply(&request).is_err());
    assert_eq!(before.materialize(), source.definition);
}
