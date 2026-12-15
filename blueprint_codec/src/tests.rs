use super::*;
use bp::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use def::GraphId;
fn fixture() -> CompiledProgram {
    let mut ids = SequenceIdGenerator::new(98_600_000);
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    };
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: ids.next_raw(),
            },
        },
        definition: owner.definition,
    };
    let mut p = CompiledProgram::new_with_source(owner, source).unwrap();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "constant",
        NodeKind::Const {
            value: Value::Str("release codec VM".into()),
        },
    ));
    graph.add_node(Node::new("print", NodeKind::ConsoleLog { prefix: None }));
    graph.connect("constant", "out", "print", "in").unwrap();
    graph.connect_execution("begin", "then", "print").unwrap();
    let graph_id: GraphId = ids.generate();
    let key = EntryKey::Handler(ids.generate());
    p.graphs.insert(graph_id, Arc::new(graph));
    p.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    p.startup.push(key);
    p
}
fn roundtrip(p: &CompiledProgram) -> Arc<CompiledProgram> {
    let bytes = encode_program(p, ProgramEncodeContext::default(), Default::default()).unwrap();
    assert!(
        !std::str::from_utf8(&bytes)
            .unwrap()
            .contains("presentation")
    );
    decode_program(&bytes, Default::default()).unwrap()
}
#[derive(Default)]
struct CaptureHost {
    console_messages: Vec<String>,
}
impl Host for CaptureHost {
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        0
    }
    fn variable_get(
        &mut self,
        _: &InvocationScope,
        _: blueprint_definition::VariableId,
    ) -> Result<Value, String> {
        Err("unused".into())
    }
    fn variable_set(
        &mut self,
        _: &InvocationScope,
        _: blueprint_definition::VariableId,
        _: Value,
    ) -> Result<(), String> {
        Err("unused".into())
    }
    fn self_value(&mut self, _: &InvocationScope) -> Result<Value, String> {
        Err("unused".into())
    }
    fn operation_spec(&self, _: HostOperation) -> Option<HostOperationSpec> {
        None
    }
    fn emit_event(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: blueprint_definition::EventId,
        _: InstanceHandle,
        _: NamedValues,
    ) -> Result<(), String> {
        Err("unused".into())
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unused".into())
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unused".into())
    }
    fn begin_task(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("unused".into())
    }
    fn publish_messages(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        for message in messages {
            if matches!(message.channel, RuntimeMessageChannel::Console) {
                self.console_messages.push(message.text);
            }
        }
        Ok(())
    }
}

fn run(p: &CompiledProgram) -> Vec<String> {
    let mut ids = SequenceIdGenerator::new(88_000_000);
    let run = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    let scope = InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    };
    let entry = p.startup[0];
    let mut vm = ProgramInvocation::new(
        Arc::new(p.clone()),
        entry,
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = CaptureHost::default();
    let result = vm.step(&mut host, 1024);
    assert!(matches!(result.state, InvocationState::Completed(_)));
    host.console_messages
}
#[test]
fn independent_program_codec_executes_the_same_vm() {
    let p = fixture();
    let q = roundtrip(&p);
    assert_eq!(run(&p), run(&q));
    assert_eq!(run(&q), ["release codec VM"]);
    assert_eq!(p.definition_source, q.definition_source);
}
#[test]
fn rejects_author_sources_unknown_fields_duplicates_and_budgets() {
    let mut p = fixture();
    p.definition_source.as_mut().unwrap().resource.version = ResourceVersion::Author {
        project_revision: 1,
        document_revision: 1,
        fingerprint: [1; 32],
    };
    assert!(encode_program(&p, ProgramEncodeContext::default(), Default::default()).is_err());
    let bytes = encode_program(
        &fixture(),
        ProgramEncodeContext::default(),
        Default::default(),
    )
    .unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["editor_history"] = serde_json::json!([]);
    assert!(decode_program(&serde_json::to_vec(&json).unwrap(), Default::default()).is_err());
    let text = std::str::from_utf8(&bytes)
        .unwrap()
        .replacen("{", "{\"schema_version\":1,", 1);
    assert!(
        decode_program(text.as_bytes(), Default::default())
            .unwrap_err()
            .contains("duplicate")
    );
    assert!(
        decode_program(
            &bytes,
            ProgramCodecLimits {
                bytes: 10,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        decode_program(
            &bytes,
            ProgramCodecLimits {
                items: 10,
                ..Default::default()
            }
        )
        .is_err()
    );
}
#[test]
fn rejects_duplicate_graph_identity_and_forged_ports() {
    let p = fixture();
    let bytes = encode_program(&p, ProgramEncodeContext::default(), Default::default()).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let graphs = json["program"]["graphs"].as_array_mut().unwrap();
    graphs.push(graphs[0].clone());
    assert!(
        decode_program(&serde_json::to_vec(&json).unwrap(), Default::default())
            .unwrap_err()
            .contains("duplicate")
    );
    let mut p = fixture();
    let graph = Arc::make_mut(p.graphs.values_mut().next().unwrap());
    graph
        .nodes
        .get_mut("print")
        .unwrap()
        .input_types
        .insert("forged".into(), ValueType::Any);
    assert!(encode_program(&p, ProgramEncodeContext::default(), Default::default()).is_err());
}
#[test]
fn binding_plan_preserves_exact_resource_and_owner() {
    let p = fixture();
    let mut ids = SequenceIdGenerator::new(98_700_000);
    let plan = InstanceBindingPlan {
        binding_owner: BindingOwner {
            project: p.owner.project,
            asset: p.owner.resource,
            slot: ids.generate(),
        },
        endpoint_source: p.definition_source.unwrap().resource,
        definition_source: p.definition_source.unwrap(),
        bindings: BTreeMap::new(),
        initial_values: BTreeMap::new(),
        variable_bindings: BTreeMap::new(),
        imports: BTreeMap::new(),
    };
    let bytes = encode_binding_plan(&plan, &p, Default::default()).unwrap();
    let decoded = decode_binding_plan(&bytes, &p, Default::default()).unwrap();
    assert_eq!(decoded.binding_owner, plan.binding_owner);
    assert_eq!(decoded.endpoint_source, plan.endpoint_source);
    let mut foreign = plan.clone();
    foreign.binding_owner.asset = ids.next_raw();
    assert!(encode_binding_plan(&foreign, &p, Default::default()).is_err());
}
#[test]
fn generated_node_conversion_covers_every_existing_runtime_variant() {
    // Formal coverage is enforced by exhaustive matches in both directions.
    // Exercise non-author basic runtime variants with nested SubGraph and values.
    let mut p = fixture();
    let graph = Arc::make_mut(p.graphs.values_mut().next().unwrap());
    let mut sub = Graph::new();
    sub.add_node(Node::new(
        "constant",
        NodeKind::Const {
            value: Value::Int(7),
        },
    ));
    for (id, kind) in [
        (
            "event",
            NodeKind::Event {
                name: "tick".into(),
                ty: ValueType::Bool,
            },
        ),
        (
            "async",
            NodeKind::AsyncWait {
                key: "request".into(),
                ty: ValueType::Text,
            },
        ),
        ("loop", NodeKind::Loop),
        (
            "sub",
            NodeKind::SubGraph {
                graph: Arc::new(sub),
                entry: "constant".into(),
                output_pin: "out".into(),
                output_ty: ValueType::Int,
                input_map: Default::default(),
            },
        ),
    ] {
        graph.add_node(Node::new(id, kind));
    }
    let q = roundtrip(&p);
    assert_eq!(run(&p), run(&q));
    for (id, node) in &p.graphs.values().next().unwrap().nodes {
        assert_eq!(node.kind, q.graphs.values().next().unwrap().nodes[id].kind);
    }
}
#[test]
fn composite_values_and_nominal_types_reconstruct_through_checked_constructors() {
    let mut p = fixture();
    let mut ids = SequenceIdGenerator::new(98_800_000);
    let array = TypeKey {
        source: TypeSource::Definition(p.definition_source.unwrap()),
        id: ids.generate(),
    };
    p.types.insert(
        array.clone(),
        CompiledTypeDeclaration::Array {
            element: ValueType::Int,
            max_items: 4,
            element_numeric: None,
        },
    );
    let item = Value::Array(
        TypedArrayValue::new(&p.types, array.clone(), vec![Value::Int(4), Value::Int(8)]).unwrap(),
    );
    let variable = ids.generate();
    p.variables
        .insert(variable, (ValueType::Typed(array.clone()), item.clone()));
    Arc::make_mut(p.graphs.values_mut().next().unwrap())
        .add_node(Node::new("array_constant", NodeKind::Const { value: item }));
    let q = roundtrip(&p);
    assert_eq!(p.types, q.types);
    assert_eq!(p.variables, q.variables);
    let bytes = encode_program(&p, ProgramEncodeContext::default(), Default::default()).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["program"]["types"][0][1]["data"]["max_items"] = serde_json::json!(1);
    assert!(decode_program(&serde_json::to_vec(&json).unwrap(), Default::default()).is_err());
}
#[test]
fn exact_library_contract_and_arc_registration_survive_release() {
    use def::function_library::*;
    let mut p = fixture();
    let library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let digest = cell_blueprint_function::contract_digest(&library, "lerp").unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "codec-fixture".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let call = Arc::new(
        CompiledLibraryCall::new(reference.clone(), &library, &digest, BTreeMap::new()).unwrap(),
    );
    let graph = Arc::make_mut(p.graphs.values_mut().next().unwrap());
    graph.add_node(Node::new(
        "library",
        NodeKind::LibraryFunction { call: call.clone() },
    ));
    for (key, value) in [("a", 1.), ("b", 3.), ("t", 0.5)] {
        graph.add_node(Node::new(
            key,
            NodeKind::Const {
                value: Value::Float(value),
            },
        ));
        let port = derive_port_id(library.namespace, "lerp", CallablePortRole::Input, key).unwrap();
        graph
            .connect(key, "out", "library", &port.to_string())
            .unwrap();
    }
    p.required_library_calls.push(call);
    let catalog = [LibraryCatalogEntry {
        library: Arc::new(library),
        reference,
        package_source: None,
    }];
    let bytes = encode_program(
        &p,
        ProgramEncodeContext {
            library_catalog: &catalog,
        },
        Default::default(),
    )
    .unwrap();
    let q = decode_program(&bytes, Default::default()).unwrap();
    let NodeKind::LibraryFunction { call } =
        &q.graphs.values().next().unwrap().nodes["library"].kind
    else {
        unreachable!()
    };
    assert!(Arc::ptr_eq(call, &q.required_library_calls[0]));
    assert_eq!(run(&p), run(&q));
    let mut forged: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    forged["program"]["required_library_calls"][0]["reference"]["implementation"]["implementation_release"] =
        serde_json::json!("foreign-release");
    assert!(
        decode_program(&serde_json::to_vec(&forged).unwrap(), Default::default())
            .unwrap_err()
            .contains("exact catalog reference")
    );
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["libraries"][0]["library"]["functions"][0]["effect"] = serde_json::json!("query");
    assert!(decode_program(&serde_json::to_vec(&json).unwrap(), Default::default()).is_err());
}
#[test]
fn writer_is_deterministic_and_strips_only_optional_labels() {
    let mut p = fixture();
    Arc::make_mut(p.graphs.values_mut().next().unwrap())
        .nodes
        .get_mut("print")
        .unwrap()
        .label = Some("editor display name".into());
    let a = encode_program(&p, ProgramEncodeContext::default(), Default::default()).unwrap();
    let b = encode_program(&p, ProgramEncodeContext::default(), Default::default()).unwrap();
    assert_eq!(a, b);
    let q = decode_program(&a, Default::default()).unwrap();
    assert!(
        q.graphs.values().next().unwrap().nodes["print"]
            .label
            .is_none()
    );
    assert_eq!(run(&p), run(&q));
}
#[test]
fn lexical_string_and_nesting_limits_precede_serde_materialization() {
    let long = format!("{{\"{}\":0}}", "x".repeat(65537));
    assert!(
        decode_program(long.as_bytes(), Default::default())
            .unwrap_err()
            .contains("raw JSON string")
    );
    let deep = format!("{}0{}", "[".repeat(97), "]".repeat(97));
    assert!(
        decode_program(deep.as_bytes(), Default::default())
            .unwrap_err()
            .contains("nesting")
    );
}
#[test]
fn formal_compiler_output_is_the_oracle_for_release_execution_and_sources() {
    use def::*;
    let mut ids = SequenceIdGenerator::new(98_900_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let event = ids.generate();
    let begin = def::NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let mut print = def::NodeData::new(ids.generate(), NodeTemplate::PrintString);
    if let NodeProperty::PrintString(p) = &mut print.property {
        p.text = "compiled release oracle".into();
    }
    let edges = vec![ConnectionData {
        from_node: begin.id,
        from_pin: begin.pins[0],
        to_node: print.id,
        to_pin: print.pins[0],
    }];
    definition.main_event_graph = Some(graph);
    definition.events.push(EventDeclaration {
        id: event,
        name: "Ready".into(),
        host_event: Some("blueprint.ready".into()),
        entry: Some(begin.id),
        parameters: vec![],
    });
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry: begin.id,
        target: None,
        host_event: "blueprint.ready".into(),
    });
    definition.variables.push(VariableDeclaration {
        id: ids.generate(),
        name: "score".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(42),
    });
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: vec![LocalVariableDeclaration {
            id: ids.generate(),
            name: "local".into(),
            data_type: PinType::Boolean,
            default: AuthorValue::Boolean(true),
        }],
        data: def::GraphData {
            nodes: vec![begin, print],
            connections: edges,
            presentation: Default::default(),
        },
    });
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: definition.id,
    };
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: ids.next_raw(),
            },
        },
        definition: definition.id,
    };
    let original = definition.clone();
    let compiled =
        blueprint_compiler::compile_definition(blueprint_compiler::CompileDefinitionInput {
            owner,
            source,
            definition: &definition,
            required_bindings: &BTreeMap::new(),
            imports: &BTreeMap::new(),
            host_specs: &[],
            library_catalog: &[],
            module: blueprint_compiler::CompileModuleKind::Blueprint { main_graph: graph },
        })
        .unwrap();
    let released = roundtrip(&compiled);
    assert_eq!(definition, original);
    assert_eq!(run(&compiled), run(&released));
    assert_eq!(run(&released), ["compiled release oracle"]);
    assert_eq!(compiled.variables, released.variables);
    assert_eq!(compiled.locals, released.locals);
    assert_eq!(compiled.sources.nodes, released.sources.nodes);
    assert_eq!(compiled.sources.pins, released.sources.pins);
    assert_eq!(compiled.sources.public_ports, released.sources.public_ports);
    assert_eq!(
        compiled.sources.debug_sources,
        released.sources.debug_sources
    );
}
#[test]
fn source_only_library_metadata_checks_all_definition_anchors_and_cannot_execute() {
    let p = fixture();
    let mut ids = SequenceIdGenerator::new(99_000_000);
    let mut first = p.definition_source.unwrap();
    first.resource.kind = ResourceKind::BlueprintLibrary;
    let second = DefinitionSourceKey {
        definition: ids.generate(),
        ..first
    };
    let bytes = encode_source_metadata(&[first, second], Default::default()).unwrap();
    assert_eq!(
        decode_source_metadata(&bytes, first.resource, Default::default()).unwrap(),
        [first, second]
    );
    assert!(decode_program(&bytes, Default::default()).is_err());
    let mut foreign = first.resource;
    foreign.resource = ids.next_raw();
    assert!(decode_source_metadata(&bytes, foreign, Default::default()).is_err());
    let mut author = first;
    author.resource.version = ResourceVersion::Author {
        project_revision: 1,
        document_revision: 1,
        fingerprint: [2; 32],
    };
    assert!(encode_source_metadata(&[author], Default::default()).is_err());
    assert!(encode_source_metadata(&[first, first], Default::default()).is_err());
}

#[test]
fn materialized_node_and_pin_expansion_is_bounded_across_graphs() {
    use crate::convert::Codec;
    let mut graph = Graph::new();
    graph.add_node(Node::new("one", NodeKind::FormatText { arguments: 4 }));
    let mut encode = crate::context(&[], Default::default());
    let data = Arc::new(graph.clone()).encode(&mut encode).unwrap();
    let mut decode = crate::decode_context(Default::default());
    decode.remaining_pins = 2;
    assert!(
        <Arc<Graph> as Codec>::decode(data, &mut decode)
            .err()
            .unwrap()
            .contains("materialized pin budget")
    );
    let mut encode = crate::context(&[], Default::default());
    let data = Arc::new(graph.clone()).encode(&mut encode).unwrap();
    let mut decode = crate::decode_context(Default::default());
    decode.remaining_nodes = 1;
    <Arc<Graph> as Codec>::decode(data, &mut decode).unwrap();
    let mut encode = crate::context(&[], Default::default());
    let data = Arc::new(graph).encode(&mut encode).unwrap();
    assert!(
        <Arc<Graph> as Codec>::decode(data, &mut decode)
            .err()
            .unwrap()
            .contains("materialized node budget")
    );
}

#[test]
fn graph_budget_counts_each_nested_occurrence_during_encode_and_candidate_decode() {
    let mut program = fixture();
    let graph_id = *program.graphs.keys().next().unwrap();
    let mut subgraph = Graph::new();
    subgraph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    let subgraph = Arc::new(subgraph);
    let nested_node = |index| {
        Node::new(
            &format!("sub-{index}"),
            NodeKind::SubGraph {
                graph: subgraph.clone(),
                entry: "value".into(),
                output_pin: "out".into(),
                output_ty: ValueType::Int,
                input_map: Default::default(),
            },
        )
    };
    let limits = ProgramCodecLimits::default();
    let graph_limit = def::DefinitionLimits::default().graphs;
    let graph = Arc::make_mut(program.graphs.get_mut(&graph_id).unwrap());
    for index in 0..graph_limit - 1 {
        graph.add_node(nested_node(index));
    }
    let bytes = encode_program(&program, Default::default(), limits).unwrap();
    assert_eq!(
        decode_program(&bytes, limits).unwrap().graphs,
        program.graphs
    );

    Arc::make_mut(program.graphs.get_mut(&graph_id).unwrap())
        .add_node(nested_node(graph_limit - 1));
    let error = encode_program(&program, Default::default(), limits).unwrap_err();
    assert_eq!(error, "program graph budget exceeded");

    // Simulate an over-budget payload from an older writer.
    let mut writer_context = crate::context(&[], limits);
    writer_context.remaining_graphs += 1;
    let bytes = serde_json::to_vec(&ProgramEnvelope {
        schema_id: PROGRAM_SCHEMA_ID.into(),
        schema_version: SCHEMA_VERSION,
        program_abi: PROGRAM_ABI,
        libraries: vec![],
        program: program.encode(&mut writer_context).unwrap(),
    })
    .unwrap();
    let error = decode_program_candidate(&bytes, limits).err().unwrap();
    assert!(error.contains("graph budget exceeded before materialization"));
}

#[test]
fn opaque_candidate_rejects_large_implicit_arity_before_node_materialization() {
    let bytes = encode_program(&fixture(), Default::default(), Default::default()).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    json["program"]["graphs"][0][1]["nodes"]=serde_json::Value::Array((0..64).map(|i|serde_json::json!([format!("format-{i}"),{"id":format!("format-{i}"),"kind":{"kind":"format_text","data":{"arguments":256}},"inputs":[],"execution_outputs":[]}])).collect());
    let malformed = serde_json::to_vec(&json).unwrap();
    assert!(
        decode_program_candidate(&malformed, Default::default())
            .err()
            .unwrap()
            .contains("before materialization")
    );
    let candidate = decode_program_candidate(&bytes, Default::default()).unwrap();
    let cost = candidate.cost();
    assert_eq!(cost.nodes, 3);
    assert!(
        candidate
            .into_program(cost.derived_credits - 1)
            .err()
            .unwrap()
            .contains("before materialization")
    );
}
#[test]
fn long_library_port_metadata_is_measured_before_executable_node_materialization() {
    use def::function_library::*;
    let mut p = fixture();
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs[0].name = "Long library port display name ".repeat(4);
    let digest = cell_blueprint_function::contract_digest(&library, "lerp").unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "candidate-long-port".into(),
            targets: vec![LibraryTarget::Native],
        },
    };
    let call = Arc::new(
        CompiledLibraryCall::new(reference.clone(), &library, &digest, BTreeMap::new()).unwrap(),
    );
    Arc::make_mut(p.graphs.values_mut().next().unwrap()).add_node(Node::new(
        "library",
        NodeKind::LibraryFunction { call: call.clone() },
    ));
    p.required_library_calls.push(call);
    let catalog = [LibraryCatalogEntry {
        library: Arc::new(library),
        reference,
        package_source: None,
    }];
    let bytes = encode_program(
        &p,
        ProgramEncodeContext {
            library_catalog: &catalog,
        },
        Default::default(),
    )
    .unwrap();
    let candidate = decode_program_candidate(&bytes, Default::default()).unwrap();
    let cost = candidate.cost();
    assert_eq!(cost.library_nodes, 1);
    assert!(cost.derived_credits > bytes.len() as u64 * 2);
    assert!(
        candidate
            .into_program(cost.derived_credits - 1)
            .err()
            .unwrap()
            .contains("before materialization")
    );
    let released = decode_program(&bytes, Default::default()).unwrap();
    assert_eq!(run(&p), run(&released));
}

#[test]
fn released_flow_nodes_preserve_order_roles_and_named_control_inputs() {
    let mut p = fixture();
    let graph = Arc::make_mut(p.graphs.values_mut().next().unwrap());
    let controls = [
        (
            "int",
            FlowControl::SwitchOnInt {
                start_index: -3,
                has_default: false,
                cases: vec!["case_7".into()],
            },
        ),
        (
            "string",
            FlowControl::SwitchOnString {
                has_default: true,
                case_sensitive: true,
                cases: vec![("case_9".into(), "设置".into())],
            },
        ),
        ("once", FlowControl::DoOnce),
        ("times", FlowControl::DoN),
        ("alternate", FlowControl::FlipFlop),
        ("count", FlowControl::ForLoop),
        ("breakable", FlowControl::ForLoopWithBreak),
        ("gate", FlowControl::Gate),
        (
            "multi",
            FlowControl::MultiGate {
                outputs: vec!["out_4".into()],
            },
        ),
        (
            "seq",
            FlowControl::Sequence {
                outputs: vec!["out_8".into(), "out_2".into()],
            },
        ),
        ("while", FlowControl::WhileLoop),
    ];
    for (id, flow) in &controls {
        graph.add_node(Node::new(*id, NodeKind::FlowControl(flow.clone())));
    }
    graph.connect_execution("begin", "then", "seq").unwrap();
    graph
        .connect_execution_pin("seq", "out_8", "gate", "open")
        .unwrap();
    graph.connect_execution("seq", "out_2", "gate").unwrap();
    graph.connect_execution("gate", "exit", "print").unwrap();
    let restored = roundtrip(&p);
    let graph = restored.graphs.values().next().unwrap();
    for (id, expected) in controls {
        assert!(matches!(&graph.nodes[id].kind, NodeKind::FlowControl(flow) if flow == &expected));
    }
    assert_eq!(graph.nodes["seq"].execution_input_pins["out_8"], "open");
    assert_eq!(run(&restored), ["release codec VM"]);
}

#[test]
fn timeline_curve_survives_runtime_package_roundtrip() {
    let mut program = fixture();
    let graph = Arc::make_mut(program.graphs.values_mut().next().unwrap());
    let timeline = def::TimelineDefinition::parse(
        "fcurve;2;0,0,1,0|F:track_0:Alpha:\
         0,1,L,A,-0.3,1,C,0.3,1,C;1,3,L,A,0.7,3,C,1.3,3,C;2,5,L,A,1.7,5,C,2.3,5,C\
         |E:track_1:OnHalf:1",
    )
    .unwrap();
    graph.add_node(Node::new(
        "timeline",
        NodeKind::Timeline(Arc::new(timeline.clone())),
    ));
    let decoded = roundtrip(&program);
    let graph = decoded.graphs.values().next().unwrap();
    let NodeKind::Timeline(restored) = &graph.nodes["timeline"].kind else {
        panic!("Timeline package kind lost");
    };
    assert_eq!(restored.as_ref(), &timeline);
    assert_eq!(restored.tracks[0].sample_float(0.5), Some(2.0));
    assert!(restored.has_event_track("track_1"));
}

#[test]
fn math_expression_survives_runtime_package_roundtrip_and_executes() {
    for (source, inputs, expected) in [
        ("(1 + x) * 2 + y", [("x", 3.0), ("y", 4.5)], "12.5"),
        ("y=2(x-x_1)(x+1)", [("x", 3.0), ("x_1", 1.0)], "16"),
    ] {
        let mut program = fixture();
        let graph = Arc::make_mut(program.graphs.values_mut().next().unwrap());
        let expr = def::MathExpression::parse(source).unwrap();
        graph.add_node(Node::new(
            "math",
            NodeKind::MathExpression(Arc::new(expr.clone())),
        ));
        for (name, value) in inputs {
            let node = format!("{name}_val");
            graph.add_node(Node::new(
                &node,
                NodeKind::Const {
                    value: Value::Float(value),
                },
            ));
            graph.connect(&node, "out", "math", name).unwrap();
        }
        graph.connect("math", "result", "print", "in").unwrap();
        let decoded = roundtrip(&program);
        let restored_graph = decoded.graphs.values().next().unwrap();
        let NodeKind::MathExpression(restored) = &restored_graph.nodes["math"].kind else {
            panic!("MathExpression package kind lost");
        };
        assert_eq!(restored.as_ref(), &expr);
        assert_eq!(run(&program), run(&decoded));
        assert_eq!(run(&decoded), [expected]);
    }
}

#[test]
fn released_string_switch_requires_its_matching_policy() {
    let mut wire = serde_json::to_value(NodeKindData::SwitchOnString {
        has_default: false,
        case_sensitive: false,
        cases: vec![],
    })
    .unwrap();
    serde_json::from_value::<NodeKindData>(wire.clone()).unwrap();
    wire["data"]
        .as_object_mut()
        .unwrap()
        .remove("case_sensitive")
        .unwrap();
    assert!(serde_json::from_value::<NodeKindData>(wire).is_err());
}
