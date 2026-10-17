//! Definition-only numeric signals use one exact frozen declaration at every
//! receiver. Failure is a complete fanout budget boundary, never a forged second
//! interpretation of the same Definition source.
use crate::*;
use blueprint::*;
use blueprint_definition::{
    function_library::{ScalarConstraints, ScalarType},
    *,
};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

struct Fixture {
    run: RunSession,
    sender: InstanceHandle,
    receivers: [InstanceHandle; 2],
    source_event: EventId,
    unrelated_event: EventId,
    receiver_event: EventId,
    fault_event: EventId,
    import: ImportId,
    resource: FrozenResourceRef,
    sender_program: Arc<CompiledProgram>,
    source_ports: [PortId; 2],
    receiver_ports: [PortId; 2],
    variables: [VariableId; 2],
    zero: FieldId,
    fraction: FieldId,
    values: NamedValues,
}

fn source_owner(ids: &mut SequenceIdGenerator, project: cell_id::CellId) -> SourceOwner {
    SourceOwner {
        project,
        resource: ids.next_raw(),
        definition: ids.generate(),
    }
}

fn fixture(subscribers: usize) -> Fixture {
    let mut ids = SequenceIdGenerator::new(74_900_000);
    let project = ids.next_raw();
    let owner = source_owner(&mut ids, project);
    let resource = FrozenResourceRef {
        project,
        resource: owner.resource,
        kind: ResourceKind::Scene,
        version: ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    };
    let source = DefinitionSourceKey {
        resource,
        definition: owner.definition,
    };
    let ty = TypeKey {
        source: TypeSource::Definition(source),
        id: ids.generate(),
    };
    let zero = ids.generate();
    let fraction = ids.generate();
    let numeric = NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::None,
    };
    let declaration = TypeDeclaration {
        id: ty.id,
        name: "NumericPair".into(),
        body: TypeDeclarationKind::Struct {
            fields: [zero, fraction]
                .into_iter()
                .zip(["zero", "fraction"])
                .map(|(id, name)| StructFieldDeclaration {
                    id,
                    name: name.into(),
                    data_type: PinType::Number,
                    numeric: Some(numeric.clone()),
                })
                .collect(),
        },
    };
    let table = BTreeMap::from([(
        ty.clone(),
        CompiledTypeDeclaration::Struct {
            fields: [zero, fraction]
                .into_iter()
                .zip(["zero", "fraction"])
                .map(|(id, name)| {
                    (
                        id,
                        CompiledStructField {
                            name: name.into(),
                            data_type: ValueType::Float,
                            numeric: Some(numeric.clone()),
                        },
                    )
                })
                .collect(),
        },
    )]);
    let value = |fraction_value| {
        Value::Struct(
            TypedStructValue::new(
                &table,
                ty.clone(),
                BTreeMap::from([
                    (zero, Value::Float(-0.0)),
                    (fraction, Value::Float(fraction_value)),
                ]),
            )
            .unwrap(),
        )
    };
    let source_ports = [ids.generate(), ids.generate()];
    let public_ports = [ids.generate(), ids.generate()];
    let receiver_ports = [ids.generate(), ids.generate()];
    let variables = [ids.generate(), ids.generate()];
    let source_event = ids.generate();
    let unrelated_event = ids.generate();
    let receiver_event = ids.generate();
    let export = ids.generate();
    let import = ids.generate();
    let signature = PublicInterfaceSignature {
        declaration_source: Some(DeclarationSource {
            project,
            asset: resource.resource,
            definition: source.definition,
            pinned_revision: match resource.version {
                ResourceVersion::Published { revision } => Some(revision),
                _ => unreachable!(),
            },
        }),
        required_types: vec![declaration],
        required_import_types: vec![],
        required_library_types: vec![],
        qualified: QualifiedInterface {
            project,
            owner_asset: resource.resource,
            definition: source.definition,
            export,
        },
        kind: InterfaceKind::Event,
        inputs: public_ports
            .into_iter()
            .zip(["left", "right"])
            .map(|(id, name)| PortDeclaration {
                id,
                name: name.into(),
                data_type: PinType::NamedType(ty.id),
            })
            .collect(),
        outputs: vec![],
    };
    signature.validate().unwrap();
    let ports = |ids: [PortId; 2]| {
        ids.into_iter()
            .zip(["left", "right"])
            .map(|(id, name)| EntryPort {
                id,
                name: name.into(),
                ty: ValueType::Typed(ty.clone()),
            })
            .collect::<Vec<_>>()
    };
    let compiled = CompiledPublicSignature {
        declaration: signature.clone(),
        definition_source: source,
        inputs: ports(public_ports),
        outputs: vec![],
        type_sources: Default::default(),
        library_type_sources: Default::default(),
    };
    let mut sender = CompiledProgram::new(owner);
    sender.definition_source = Some(source);
    sender.types = table.clone();
    sender
        .event_schemas
        .insert(source_event, ports(source_ports));
    sender.event_schemas.insert(unrelated_event, vec![]);
    sender.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Event {
                event: source_event,
                port_map: public_ports.into_iter().zip(source_ports).collect(),
            },
        },
    );
    sender.public_signatures.insert(export, compiled.clone());
    let mut receiver = CompiledProgram::new(source_owner(&mut ids, project));
    let receiver_resource = FrozenResourceRef {
        project,
        resource: receiver.owner.resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    };
    receiver.definition_source = Some(DefinitionSourceKey {
        resource: receiver_resource,
        definition: receiver.owner.definition,
    });
    receiver.types = table.clone();
    receiver.imports.insert(
        import,
        CompiledInterfaceImport {
            resource,
            signature,
        },
    );
    receiver.import_signatures.insert(import, compiled);
    receiver
        .event_schemas
        .insert(receiver_event, ports(receiver_ports));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    for index in 0..2 {
        receiver
            .variables
            .insert(variables[index], (ValueType::Typed(ty.clone()), value(0.0)));
        let input = format!("input{index}");
        let set = format!("set{index}");
        graph.add_node(Node::new(
            &input,
            NodeKind::Input {
                name: receiver_ports[index].to_string(),
                ty: ValueType::Typed(ty.clone()),
            },
        ));
        graph.add_node(Node::new(
            &set,
            NodeKind::SetVariable {
                variable: variables[index],
                ty: ValueType::Typed(ty.clone()),
            },
        ));
        graph.connect(&input, "out", &set, "value").unwrap();
        graph
            .connect_execution(if index == 0 { "begin" } else { "set0" }, "then", &set)
            .unwrap();
    }
    let graph_id = ids.generate();
    let entry = EntryKey::Task(ids.generate());
    receiver.graphs.insert(graph_id, Arc::new(graph));
    receiver.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: ports(receiver_ports),
            outputs: vec![],
        },
    );
    receiver.handlers.push(CompiledHandler {
        event: receiver_event,
        entry,
        order: 0,
        host_event: "numeric.signal".into(),
        target: None,
    });
    assert!(type_requires_numeric(&sender.types, &ty));
    assert_eq!(
        sender.types, receiver.types,
        "all receivers borrow exactly the exported Definition numeric contract"
    );
    assert!(sender.library_type_sources.is_empty() && receiver.library_type_sources.is_empty());
    let values = BTreeMap::from([(source_ports[0], value(0.1)), (source_ports[1], value(0.2))]);
    assert!(values_require_numeric(&sender.types, values.values()));
    // A distinct local handler produces a real VM division fault. It changes no
    // numeric declaration and is never a public subscription's target event.
    let fault_event = ids.generate();
    let fault_variable = ids.generate();
    receiver
        .variables
        .insert(fault_variable, (ValueType::Int, Value::Int(0)));
    receiver.event_schemas.insert(fault_event, vec![]);
    let mut fault = Graph::new();
    fault.add_node(Node::new("begin", NodeKind::BeginPlay));
    fault.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    fault.add_node(Node::new(
        "zero",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    fault.add_node(Node::new("divide", NodeKind::Divide));
    fault.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable: fault_variable,
            ty: ValueType::Int,
        },
    ));
    fault.connect("one", "out", "divide", "lhs").unwrap();
    fault.connect("zero", "out", "divide", "rhs").unwrap();
    fault.connect("divide", "out", "set", "value").unwrap();
    fault.connect_execution("begin", "then", "set").unwrap();
    let fault_graph = ids.generate();
    let fault_entry = EntryKey::Task(ids.generate());
    receiver.graphs.insert(fault_graph, Arc::new(fault));
    receiver.entries.insert(
        fault_entry,
        CompiledEntry {
            graph: fault_graph,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    receiver.handlers.push(CompiledHandler {
        event: fault_event,
        entry: fault_entry,
        order: 0,
        host_event: "numeric.fault".into(),
        target: None,
    });
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_resources(vec![resource, receiver_resource])
        .unwrap();
    let mut host = NullHost;
    let owner = run.create_owner(OwnerKind::Scene, None).unwrap();
    let sender_program = Arc::new(sender);
    let sender = run
        .register_instance(owner, sender_program.clone(), Default::default(), &host)
        .unwrap();
    run.attach_source_resource(sender, resource).unwrap();
    run.mount_owner(owner, &mut host).unwrap();
    let receiver = Arc::new(receiver);
    let receivers = std::array::from_fn(|_| {
        let owner = run.create_owner(OwnerKind::Ui, None).unwrap();
        let instance = run
            .register_instance(owner, receiver.clone(), Default::default(), &host)
            .unwrap();
        run.mount_owner(owner, &mut host).unwrap();
        instance
    });
    for instance in receivers.iter().take(subscribers) {
        let lease = run
            .resolve_public_endpoint(*instance, import, RuntimeHandle::Owner(sender.owner))
            .unwrap();
        run.subscribe_public_signal(lease, receiver_event).unwrap();
    }
    Fixture {
        run,
        sender,
        receivers,
        source_event,
        unrelated_event,
        receiver_event,
        fault_event,
        import,
        resource,
        sender_program,
        source_ports,
        receiver_ports,
        variables,
        zero,
        fraction,
        values,
    }
}

fn assert_pair(f: &Fixture, value: &Value, expected_fraction: f64) {
    let Value::Struct(value) = value else {
        panic!("numeric pair")
    };
    assert!(matches!(value.ty().source, TypeSource::Definition(_)));
    let Value::Float(zero) = value.fields()[&f.zero] else {
        panic!("zero")
    };
    let Value::Float(fraction) = value.fields()[&f.fraction] else {
        panic!("fraction")
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    assert_eq!(
        fraction.to_bits(),
        (expected_fraction as f32 as f64).to_bits()
    );
}

fn assert_queue_unchanged(
    run: &RunSession,
    before: &[crate::events::QueuedEvent],
    sequence: u64,
    bytes: usize,
) {
    assert_eq!(run.events.last_sequence, sequence);
    assert_eq!(run.events.bytes, bytes);
    assert_eq!(run.events.events.len(), before.len());
    for (actual, original) in run.events.events.iter().zip(before) {
        assert_eq!(
            (
                actual.sequence,
                actual.target,
                actual.event,
                actual.bytes,
                &actual.entry_filter,
                actual.group_last
            ),
            (
                original.sequence,
                original.target,
                original.event,
                original.bytes,
                &original.entry_filter,
                original.group_last
            )
        );
        assert!(
            Arc::ptr_eq(&actual.values, &original.values),
            "existing complete queue backing must survive refusal"
        );
        assert_eq!(actual.values, original.values);
    }
}

// Calibrate the public fanout's aggregate budget rather than copying its private
// accounting formula. All probes use real subscribers and exact same declarations.
fn full_fanout_headroom() -> usize {
    let mut low = 0;
    let mut high = 128 * 1024;
    while low < high {
        let middle = low + (high - low) / 2;
        let mut f = fixture(2);
        f.run
            .emit_local(f.sender, f.source_event, f.values.clone())
            .unwrap();
        let baseline = f.run.live_bytes();
        f.run.limits.live_bytes = baseline + middle;
        if f.run
            .forward_public_signal(f.sender, f.source_event, &f.values)
            .is_ok()
        {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    assert!(low > 0 && low < 128 * 1024);
    low
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn definition_numeric_public_signal_complete_fanout_late_budget_refusal_keeps_queue_and_credits() {
    let headroom = full_fanout_headroom();
    let mut f = fixture(2);
    f.run
        .emit_local(f.sender, f.source_event, f.values.clone())
        .unwrap();
    let before = f.run.events.events.iter().cloned().collect::<Vec<_>>();
    let sequence = f.run.events.last_sequence;
    let bytes = f.run.events.bytes;
    let credits = f.run.bytes_observation();
    let live = f.run.live_bytes();
    f.run.limits.live_bytes = live + headroom - 1;
    let error = f
        .run
        .forward_public_signal(f.sender, f.source_event, &f.values)
        .unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(
        error.message, "public signal fanout payload exceeds capacity",
        "failure must reach the complete canonical fanout capacity check, after both receiver candidates"
    );
    assert_queue_unchanged(&f.run, &before, sequence, bytes);
    assert_eq!(
        f.run.bytes_observation(),
        credits,
        "every temporary copy/control reservation must roll back"
    );
    assert_eq!(f.run.live_bytes(), live);
    assert_eq!(f.run.observe().tasks, 0);
    assert!(f.run.observe().diagnostics.is_empty());
    for receiver in f.receivers {
        for variable in f.variables {
            assert_pair(&f, &f.run.variable(receiver, variable).unwrap(), 0.0);
        }
    }

    // The same margin fits a single real receiver. The complete second delivery
    // causes refusal; no divergent numeric authority or receiver table is injected.
    let mut single = fixture(1);
    single
        .run
        .emit_local(single.sender, single.source_event, single.values.clone())
        .unwrap();
    single.run.limits.live_bytes = single.run.live_bytes() + headroom - 1;
    single
        .run
        .forward_public_signal(single.sender, single.source_event, &single.values)
        .unwrap();
    assert_eq!(single.run.events.events.len(), 2);

    // Also cover the external public emit transaction, including its source-event rollback.
    let mut external = fixture(2);
    let credits = external.run.bytes_observation();
    let live = external.run.live_bytes();
    let payload = crate::events::values_bytes(&external.values).unwrap();
    external.run.limits.live_bytes = live + payload + headroom - 1;
    assert_eq!(
        external
            .run
            .emit(
                external.sender,
                external.source_event,
                external.values.clone()
            )
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert!(external.run.events.events.is_empty());
    assert_eq!(external.run.events.last_sequence, 0);
    assert_eq!(external.run.events.bytes, 0);
    assert_eq!(external.run.bytes_observation(), credits);
    assert_eq!(external.run.live_bytes(), live);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn definition_numeric_public_signal_two_receivers_keep_complete_canonical_tuple_through_vm() {
    let mut f = fixture(2);
    for (index, fraction) in [0.1, 0.2].into_iter().enumerate() {
        assert_pair(&f, &f.values[&f.source_ports[index]], fraction);
    }
    let credits = f.run.bytes_observation();
    f.run
        .emit(f.sender, f.source_event, f.values.clone())
        .unwrap();
    assert_eq!(f.run.events.events.len(), 3);
    for (receiver, event) in f
        .receivers
        .into_iter()
        .zip(f.run.events.events.iter().skip(1))
    {
        assert_eq!(event.target, receiver);
        assert_eq!(event.event, f.receiver_event);
        assert_eq!(event.values.len(), 2);
        for (index, fraction) in [0.1, 0.2].into_iter().enumerate() {
            assert_pair(&f, &event.values[&f.receiver_ports[index]], fraction);
        }
    }
    assert_eq!(f.run.bytes_observation(), credits);
    let mut host = NullHost;
    for _ in 0..100 {
        f.run.tick(Duration::ZERO, &mut host).unwrap();
        if f.run.observe().tasks == 0 && f.run.observe().queued_events == 0 {
            break;
        }
    }
    assert_eq!(f.run.observe().tasks, 0);
    assert_eq!(f.run.observe().queued_events, 0);
    for receiver in f.receivers {
        for (index, fraction) in [0.1, 0.2].into_iter().enumerate() {
            assert_pair(
                &f,
                &f.run.variable(receiver, f.variables[index]).unwrap(),
                fraction,
            );
        }
    }
    assert_eq!(f.run.take_completed().len(), 2);
    assert!(f.run.observe().diagnostics.is_empty());
    assert_eq!(
        f.run.bytes_observation(),
        credits,
        "completed handlers release temporary credits while real subscriptions retain their original endpoint lease credits"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn definition_numeric_signal_skips_real_faulted_or_retired_subscriptions_and_unrelated_source_event()
 {
    for retire in [false, true] {
        let mut f = fixture(2);
        let mut host = NullHost;
        // Another real instance of the same frozen source is a distinct target;
        // it does not introduce a conflicting TypeTable or publication.
        let owner = f.run.create_owner(OwnerKind::Scene, None).unwrap();
        let other = f
            .run
            .register_instance(owner, f.sender_program.clone(), Default::default(), &host)
            .unwrap();
        f.run.attach_source_resource(other, f.resource).unwrap();
        f.run.mount_owner(owner, &mut host).unwrap();
        let other_lease = f
            .run
            .resolve_public_endpoint(f.receivers[0], f.import, RuntimeHandle::Owner(owner))
            .unwrap();
        f.run
            .subscribe_public_signal(other_lease.clone(), f.receiver_event)
            .unwrap();

        f.run.limits.instance_faults = 1;
        f.run
            .emit_local(f.receivers[0], f.fault_event, NamedValues::new())
            .unwrap();
        for _ in 0..100 {
            f.run.tick(Duration::ZERO, &mut host).unwrap();
            if f.run.observe().tasks == 0 && f.run.observe().queued_events == 0 {
                break;
            }
        }
        assert!(
            f.run.instances[&f.receivers[0].instance].faulted,
            "real VM fault must retire eligibility before testing retained subscriptions"
        );
        assert_eq!(f.run.observe().faulted_instances, 1);
        let diagnostics = f.run.observe().diagnostics_total;
        assert!(
            f.run
                .observe()
                .diagnostics
                .iter()
                .any(|error| error.message.contains("division by zero"))
        );
        if retire {
            f.run
                .destroy_owner(f.receivers[0].owner, &mut host)
                .unwrap();
            assert!(!f.run.instances.contains_key(&f.receivers[0].instance));
        }
        assert!(
            f.run
                .subscribe_public_signal(other_lease.clone(), f.receiver_event)
                .is_err(),
            "faulted or retired caller cannot reauthorize its old lease"
        );
        drop(other_lease);

        // A different event on the other source has no subscribed receiver.
        // Retained faulted subscriptions must not make its numeric scan fail.
        let credits = f.run.bytes_observation();
        f.run
            .emit(other, f.unrelated_event, NamedValues::new())
            .unwrap();
        assert_eq!(f.run.events.events.len(), 1);
        assert_eq!(f.run.events.events[0].target, other);
        assert_eq!(f.run.events.events[0].event, f.unrelated_event);
        assert!(f.run.events.events[0].values.is_empty());
        assert_eq!(f.run.bytes_observation(), credits);

        f.run
            .emit(f.sender, f.source_event, f.values.clone())
            .unwrap();
        // Other source event + source event + exactly one still-live receiver.
        assert_eq!(f.run.events.events.len(), 3);
        let delivered = f.run.events.events.back().unwrap();
        assert_eq!(delivered.target, f.receivers[1]);
        assert_eq!(delivered.event, f.receiver_event);
        for (index, fraction) in [0.1, 0.2].into_iter().enumerate() {
            assert_pair(&f, &delivered.values[&f.receiver_ports[index]], fraction);
        }
        assert!(
            !f.run
                .events
                .events
                .iter()
                .any(|event| event.target == f.receivers[0])
        );
        assert_eq!(f.run.bytes_observation(), credits);
        assert_eq!(f.run.observe().diagnostics_total, diagnostics);
    }
}
