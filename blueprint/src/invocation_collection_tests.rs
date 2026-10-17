use super::*;
use crate::*;
#[test]
fn imported_nominal_type_preserves_transitive_declaration_source() {
    use blueprint_definition::{
        DeclarationSource, ImportedTypeContract, InterfaceKind, PinType, PublicInterfaceSignature,
        QualifiedInterface, TypeDeclaration, TypeDeclarationKind,
    };
    let mut ids = cell_id::SystemIdGenerator;
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    let (mut program, _) = program(graph, "begin", vec![]);
    let source = |resource, definition, revision| DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: program.owner.project,
            resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published { revision },
        },
        definition,
    };
    let middle = source(ids.next_raw(), ids.generate(), ids.next_raw());
    let leaf = source(ids.next_raw(), ids.generate(), ids.next_raw());
    let ty = ids.generate();
    let import = ids.generate();
    let nested_import = ids.generate();
    let revision = match leaf.resource.version {
        ResourceVersion::Published { revision } => revision,
        _ => unreachable!(),
    };
    let declaration = PublicInterfaceSignature {
        required_library_types: Default::default(),
        qualified: QualifiedInterface {
            project: middle.resource.project,
            owner_asset: middle.resource.resource,
            definition: middle.definition,
            export: ids.generate(),
        },
        kind: InterfaceKind::Command,
        inputs: vec![],
        outputs: vec![],
        declaration_source: Some(DeclarationSource {
            project: middle.resource.project,
            asset: middle.resource.resource,
            definition: middle.definition,
            pinned_revision: None,
        }),
        required_types: vec![],
        required_import_types: vec![ImportedTypeContract {
            import: nested_import,
            source: DeclarationSource {
                project: leaf.resource.project,
                asset: leaf.resource.resource,
                definition: leaf.definition,
                pinned_revision: Some(revision),
            },
            types: vec![TypeDeclaration {
                id: ty,
                name: "LeafArray".into(),
                body: TypeDeclarationKind::Array {
                    element_numeric: None,
                    element: PinType::Integer,
                    max_items: 4,
                },
            }],
        }],
    };
    program.import_signatures.insert(
        import,
        CompiledPublicSignature {
            library_type_sources: Default::default(),
            declaration,
            definition_source: middle,
            inputs: vec![],
            outputs: vec![],
            type_sources: BTreeMap::from([(nested_import, leaf)]),
        },
    );
    let expected = TypeKey {
        source: leaf.into(),
        id: ty,
    };
    program.types.insert(
        expected.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 4,
        },
    );
    assert_eq!(
        program
            .resolve_pin_type(PinType::ImportedType {
                import,
                type_id: ty
            })
            .unwrap(),
        ValueType::Typed(expected)
    );
    let resolved = program.import_signatures.get_mut(&import).unwrap();
    let mut wrong = leaf;
    wrong.resource.version = ResourceVersion::Published {
        revision: ids.next_raw(),
    };
    resolved.type_sources.insert(nested_import, wrong);
    assert!(
        program
            .resolve_pin_type(PinType::ImportedType {
                import,
                type_id: ty
            })
            .is_err()
    );
}
fn foreach_fixture() -> (CompiledProgram, EntryKey, VariableId) {
    let mut ids = cell_id::SystemIdGenerator;
    let variable = ids.generate();
    let item: PortId = ids.generate();
    let index: PortId = ids.generate();
    let export = ids.generate();
    let body = EntryKey::Task(export);
    let mut root = Graph::new();
    root.add_node(Node::new("begin", NodeKind::BeginPlay));
    let (mut p, key) = program(root, "begin", vec![]);
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: p.owner.project,
            resource: p.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [3; 32],
            },
        },
        definition: p.owner.definition,
    };
    p.definition_source = Some(source);
    let ty = TypeKey {
        source: source.into(),
        id: ids.generate(),
    };
    p.types.insert(
        ty.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 4,
        },
    );
    let array = Value::Array(
        TypedArrayValue::new(
            &p.types,
            ty.clone(),
            vec![Value::Int(1), Value::Int(2), Value::Int(3)],
        )
        .unwrap(),
    );
    let graph = p.entries[&key].graph;
    let mut root = (*p.graphs[&graph]).clone();
    constant(&mut root, "array", array);
    root.add_node(Node::new("foreach", NodeKind::ForEach { ty, body }));
    root.connect("array", "out", "foreach", "array").unwrap();
    root.connect_execution("begin", "then", "foreach").unwrap();
    p.graphs.insert(graph, Arc::new(root));
    let body_graph = ids.generate();
    let mut body_graph_data = Graph::new();
    body_graph_data.add_node(Node::new("body", NodeKind::BeginPlay));
    constant(&mut body_graph_data, "duration", Value::Float(0.1));
    body_graph_data.add_node(Node::new("delay", NodeKind::Delay));
    body_graph_data
        .connect("duration", "out", "delay", "duration")
        .unwrap();
    body_graph_data
        .connect_execution("body", "then", "delay")
        .unwrap();
    body_graph_data.add_node(Node::new(
        "item",
        NodeKind::Input {
            name: item.to_string(),
            ty: ValueType::Int,
        },
    ));
    body_graph_data.add_node(Node::new(
        "current",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    body_graph_data.add_node(Node::new("add", NodeKind::Add));
    body_graph_data
        .connect("current", "out", "add", "lhs")
        .unwrap();
    body_graph_data
        .connect("item", "out", "add", "rhs")
        .unwrap();
    body_graph_data.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    body_graph_data
        .connect("add", "sum", "set", "value")
        .unwrap();
    body_graph_data
        .connect_execution("delay", "completed", "set")
        .unwrap();
    p.graphs.insert(body_graph, Arc::new(body_graph_data));
    p.entries.insert(
        body,
        CompiledEntry {
            graph: body_graph,
            node: "body".into(),
            inputs: vec![
                EntryPort {
                    id: item,
                    name: "item".into(),
                    ty: ValueType::Int,
                },
                EntryPort {
                    id: index,
                    name: "index".into(),
                    ty: ValueType::Int,
                },
            ],
            outputs: vec![],
        },
    );
    p.variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    (p, key, variable)
}
#[test]
fn foreach_retains_immutable_input_and_total_budget_across_body_delays() {
    let (p, key, var) = foreach_fixture();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    host.variables.insert(var, Value::Int(0));
    let mut previous_steps = 0;
    let mut previous_bytes = 0;
    for _ in 0..3 {
        assert!(matches!(
            complete(&mut vm, &mut host, 1),
            InvocationState::Suspended(Suspension::Delay(_))
        ));
        assert!(vm.steps_used() > previous_steps);
        assert!(vm.retained_bytes() > previous_bytes);
        previous_steps = vm.steps_used();
        previous_bytes = vm.retained_bytes();
        vm.resume(ResumePayload::DelayElapsed).unwrap();
    }
    assert!(matches!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(_)
    ));
    assert_eq!(host.variables[&var], Value::Int(6));
}
#[test]
fn foreach_body_wait_never_resets_invocation_step_budget() {
    let (p, key, var) = foreach_fixture();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        ExecutionLimits {
            steps: 30,
            ..Default::default()
        },
    )
    .unwrap();
    let mut host = FakeHost::default();
    host.variables.insert(var, Value::Int(0));
    let mut waits = 0;
    loop {
        match complete(&mut vm, &mut host, 1) {
            InvocationState::Suspended(Suspension::Delay(_)) => {
                waits += 1;
                vm.resume(ResumePayload::DelayElapsed).unwrap();
            }
            InvocationState::Faulted(message) => {
                assert!(message.contains("budget"));
                break;
            }
            state => panic!("unexpected {state:?}"),
        }
    }
    assert!(waits >= 1);
    assert_eq!(vm.steps_used(), 30);
}
#[test]
fn foreach_malformed_body_and_typed_node_contracts_reject_before_execution() {
    let (mut p, _, _) = foreach_fixture();
    let body = p
        .entries
        .values_mut()
        .find(|entry| entry.node == "body")
        .unwrap();
    body.inputs[1].ty = ValueType::Float;
    assert!(p.validate().is_err());
    let (mut p, _, _) = foreach_fixture();
    let ty = p.types.keys().next().unwrap().clone();
    let g = *p.graphs.keys().next().unwrap();
    let graph = Arc::make_mut(p.graphs.get_mut(&g).unwrap());
    graph.add_node(Node::new(
        "invalid",
        NodeKind::ArrayMake {
            ty,
            element: ValueType::Bool,
            count: 1,
        },
    ));
    assert!(p.validate().is_err());
}

#[test]
fn typed_collection_nodes_construct_read_update_and_match_declared_shapes() {
    let mut ids = cell_id::SystemIdGenerator;
    let mut graph = Graph::new();
    constant(&mut graph, "two", Value::Int(2));
    constant(&mut graph, "seven", Value::Int(7));
    constant(&mut graph, "eleven", Value::Int(11));
    constant(&mut graph, "index", Value::Int(0));
    let (mut p, key) = program(graph, "output", vec![]);
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: p.owner.project,
            resource: p.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [4; 32],
            },
        },
        definition: p.owner.definition,
    };
    p.definition_source = Some(source);
    let array = TypeKey {
        source: source.into(),
        id: ids.generate(),
    };
    let structure = TypeKey {
        source: source.into(),
        id: ids.generate(),
    };
    let enumeration = TypeKey {
        source: source.into(),
        id: ids.generate(),
    };
    let integer = ids.generate();
    let flag = ids.generate();
    let variant = ids.generate();
    let fields = BTreeMap::from([
        (
            integer,
            CompiledStructField {
                numeric: None,
                name: "number".into(),
                data_type: ValueType::Int,
            },
        ),
        (
            flag,
            CompiledStructField {
                numeric: None,
                name: "flag".into(),
                data_type: ValueType::Bool,
            },
        ),
    ]);
    p.types.insert(
        array.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 8,
        },
    );
    p.types.insert(
        structure.clone(),
        CompiledTypeDeclaration::Struct {
            fields: fields.clone(),
        },
    );
    p.types.insert(
        enumeration.clone(),
        CompiledTypeDeclaration::Enum {
            variants: BTreeMap::from([(variant, "enabled".into())]),
        },
    );
    let graph_id = p.entries[&key].graph;
    let mut graph = (*p.graphs[&graph_id]).clone();
    graph.add_node(Node::new(
        "array",
        NodeKind::ArrayMake {
            ty: array.clone(),
            element: ValueType::Int,
            count: 2,
        },
    ));
    graph.connect("two", "out", "array", "item0").unwrap();
    graph.connect("seven", "out", "array", "item1").unwrap();
    graph.add_node(Node::new(
        "updated",
        NodeKind::ArraySet {
            ty: array.clone(),
            element: ValueType::Int,
        },
    ));
    graph.connect("array", "out", "updated", "array").unwrap();
    graph.connect("index", "out", "updated", "index").unwrap();
    graph.connect("eleven", "out", "updated", "value").unwrap();
    graph.add_node(Node::new(
        "get",
        NodeKind::ArrayGet {
            ty: array,
            element: ValueType::Int,
        },
    ));
    graph.connect("updated", "out", "get", "array").unwrap();
    graph.connect("index", "out", "get", "index").unwrap();
    graph.add_node(Node::new(
        "enum",
        NodeKind::EnumConst {
            ty: enumeration.clone(),
            variant,
        },
    ));
    graph.add_node(Node::new(
        "is",
        NodeKind::EnumIs {
            ty: enumeration,
            variant,
        },
    ));
    graph.connect("enum", "out", "is", "in").unwrap();
    graph.add_node(Node::new(
        "record",
        NodeKind::StructMake {
            ty: structure.clone(),
            fields: fields
                .iter()
                .map(|(id, field)| (*id, field.data_type.clone()))
                .collect(),
        },
    ));
    graph
        .connect("get", "out", "record", &integer.to_string())
        .unwrap();
    graph
        .connect("is", "out", "record", &flag.to_string())
        .unwrap();
    graph.add_node(Node::new(
        "read",
        NodeKind::StructGet {
            ty: structure,
            field: integer,
            field_type: ValueType::Int,
        },
    ));
    graph.connect("record", "out", "read", "struct").unwrap();
    graph.add_node(Node::new(
        "output",
        NodeKind::Output {
            name: "result".into(),
            expected: ValueType::Int,
        },
    ));
    graph.connect("read", "out", "output", "in").unwrap();
    p.graphs.insert(graph_id, Arc::new(graph));
    let output: PortId = ids.generate();
    p.entries.get_mut(&key).unwrap().outputs.push(EntryPort {
        id: output,
        name: "result".into(),
        ty: ValueType::Int,
    });
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    assert!(
        matches!(complete(&mut vm,&mut FakeHost::default(),1),InvocationState::Completed(values) if values[&output]==Value::Int(11))
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_synthetic_library_record_list_enum_execute_through_real_core_vm() {
    use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget};
    let source = LibraryTypeSource::new(
        LibraryIdentity {
            id: "test.core_types".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
        },
        "1".into(),
        format!("sha256:{}", "a".repeat(64)),
        LibraryTypePublication::Builtin {
            release: "core-example-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
        None,
    )
    .unwrap();
    let source = TypeSource::Library(source);
    let state = TypeKey {
        source: source.clone(),
        id: cell_id::SystemIdGenerator.generate(),
    };
    let record = TypeKey {
        source: source.clone(),
        id: cell_id::SystemIdGenerator.generate(),
    };
    let list = TypeKey {
        source,
        id: cell_id::SystemIdGenerator.generate(),
    };
    let ready = cell_id::SystemIdGenerator.generate();
    let amount = cell_id::SystemIdGenerator.generate();
    let status = cell_id::SystemIdGenerator.generate();
    let output: PortId = cell_id::SystemIdGenerator.generate();
    let fields = BTreeMap::from([
        (
            amount,
            CompiledStructField {
                numeric: None,
                name: "amount".into(),
                data_type: ValueType::Float,
            },
        ),
        (
            status,
            CompiledStructField {
                numeric: None,
                name: "state".into(),
                data_type: ValueType::Typed(state.clone()),
            },
        ),
    ]);
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    constant(&mut graph, "amount", Value::Float(2.5));
    constant(&mut graph, "index", Value::Int(0));
    graph.add_node(Node::new(
        "ready",
        NodeKind::EnumConst {
            ty: state.clone(),
            variant: ready,
        },
    ));
    graph.add_node(Node::new(
        "record",
        NodeKind::StructMake {
            ty: record.clone(),
            fields: fields
                .iter()
                .map(|(id, f)| (*id, f.data_type.clone()))
                .collect(),
        },
    ));
    graph
        .connect("amount", "out", "record", &amount.to_string())
        .unwrap();
    graph
        .connect("ready", "out", "record", &status.to_string())
        .unwrap();
    graph.add_node(Node::new(
        "list",
        NodeKind::ArrayMake {
            ty: list.clone(),
            element: ValueType::Typed(record.clone()),
            count: 1,
        },
    ));
    graph.connect("record", "out", "list", "item0").unwrap();
    graph.add_node(Node::new(
        "get",
        NodeKind::ArrayGet {
            ty: list.clone(),
            element: ValueType::Typed(record.clone()),
        },
    ));
    graph.connect("list", "out", "get", "array").unwrap();
    graph.connect("index", "out", "get", "index").unwrap();
    graph.add_node(Node::new(
        "amount_out",
        NodeKind::StructGet {
            ty: record.clone(),
            field: amount,
            field_type: ValueType::Float,
        },
    ));
    graph.connect("get", "out", "amount_out", "struct").unwrap();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Float)]),
        },
    ));
    graph
        .connect("amount_out", "out", "return", &output.to_string())
        .unwrap();
    graph.connect_execution("start", "then", "return").unwrap();
    let (mut program, entry) = program(
        graph,
        "start",
        vec![EntryPort {
            id: output,
            name: "result".into(),
            ty: ValueType::Float,
        }],
    );
    program.definition_source = Some(DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: program.owner.project,
            resource: program.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [8; 32],
            },
        },
        definition: program.owner.definition,
    });
    let list_element = record.clone();
    program.types = TypeTable::from([
        (
            state,
            CompiledTypeDeclaration::Enum {
                variants: BTreeMap::from([(ready, "ready".into())]),
            },
        ),
        (record, CompiledTypeDeclaration::Struct { fields }),
        (
            list,
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Typed(list_element),
                max_items: 1,
            },
        ),
    ]);
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        scope(),
        NamedValues::new(),
        Default::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert_eq!(
        complete(&mut vm, &mut host, 7),
        InvocationState::Completed(BTreeMap::from([(output, Value::Float(2.5))]))
    );
    assert_eq!(host.commands, 0);
    assert_eq!(host.queries, 0);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4_vm_collection_rejects_copy_budget_before_input_cloning() {
    use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget};
    let source = LibraryTypeSource::new(
        LibraryIdentity {
            id: "test.copy_types".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
        },
        "1".into(),
        format!("sha256:{}", "a".repeat(64)),
        LibraryTypePublication::Builtin {
            release: "copy-1".into(),
            targets: vec![LibraryTarget::Native],
        },
        None,
    )
    .unwrap();
    let key = TypeKey {
        source: TypeSource::Library(source),
        id: cell_id::SystemIdGenerator.generate(),
    };
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    let (mut program, entry) = program(graph, "start", vec![]);
    program.definition_source = Some(DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: program.owner.project,
            resource: program.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [8; 32],
            },
        },
        definition: program.owner.definition,
    });
    program.types.insert(
        key.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Str,
            max_items: 1,
        },
    );
    let node = Node::new(
        "make",
        NodeKind::ArrayMake {
            ty: key,
            element: ValueType::Str,
            count: 1,
        },
    );
    let inputs = HashMap::from([("item0".into(), Value::Str("x".repeat(4096)))]);
    let mut vm = ProgramInvocation::new(
        Arc::new(program),
        entry,
        scope(),
        NamedValues::new(),
        Default::default(),
    )
    .unwrap();
    crate::controlled_value::reset_composite_copy_attempts();
    let saved = vm.budget.clone();
    vm.budget = crate::run_support::RunBudget::with_limits(ExecutionLimits {
        retained_bytes: 0,
        ..Default::default()
    });
    assert!(vm.compute_collection(&node, &inputs).is_err());
    assert_eq!(crate::controlled_value::composite_copy_attempts(), 0);
    assert_eq!(inputs["item0"], Value::Str("x".repeat(4096)));
    vm.budget = saved;
    let value = vm.compute_collection(&node, &inputs).unwrap();
    assert!(crate::controlled_value::composite_copy_attempts() > 0);
    let Value::Array(value) = value else {
        panic!("array")
    };
    assert_eq!(value.items()[0], inputs["item0"]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4b_direct_vm_host_const_event_and_task_resume_use_receiver_sources_before_cache() {
    use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget};
    let identity = LibraryIdentity {
        id: "test.vm_canonical".into(),
        namespace: cell_id::SystemIdGenerator.next_raw(),
        version: "1.0.0".into(),
    };
    let make = || {
        LibraryTypeSource::new(
            identity.clone(),
            "1".into(),
            format!("sha256:{}", "a".repeat(64)),
            LibraryTypePublication::Builtin {
                release: "vm-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
            None,
        )
        .unwrap()
    };
    let a = make();
    let b = make();
    let id = cell_id::SystemIdGenerator.generate();
    let field = cell_id::SystemIdGenerator.generate();
    let ka = TypeKey {
        source: TypeSource::Library(a.clone()),
        id,
    };
    let kb = TypeKey {
        source: TypeSource::Library(b),
        id,
    };
    let body = CompiledTypeDeclaration::Struct {
        fields: BTreeMap::from([(
            field,
            CompiledStructField {
                numeric: None,
                name: "text".into(),
                data_type: ValueType::Str,
            },
        )]),
    };
    let ta = TypeTable::from([(ka.clone(), body.clone())]);
    let tb = TypeTable::from([(kb.clone(), body)]);
    let input = Value::Struct(
        TypedStructValue::new(
            &tb,
            kb,
            BTreeMap::from([(field, Value::Str("body".repeat(256)))]),
        )
        .unwrap(),
    );
    for route in 0..4 {
        let from_host = route == 1;
        let from_event = route == 2;
        let from_task = route == 3;
        let event = cell_id::SystemIdGenerator.generate();
        let variable = cell_id::SystemIdGenerator.generate();
        let output: PortId = cell_id::SystemIdGenerator.generate();
        let mut graph = Graph::new();
        graph.add_node(Node::new("start", NodeKind::BeginPlay));
        if from_host {
            graph.add_node(Node::new(
                "value",
                NodeKind::GetVariable {
                    variable,
                    ty: ValueType::Typed(ka.clone()),
                },
            ));
        } else if from_event {
            graph.add_node(Node::new(
                "value",
                NodeKind::WaitEvent {
                    event,
                    outputs: BTreeMap::from([(output.to_string(), ValueType::Typed(ka.clone()))]),
                },
            ));
        } else if from_task {
            graph.add_node(Node::new(
                "value",
                NodeKind::HostTask {
                    operation: HostOperation::UiCreate,
                    inputs: BTreeMap::new(),
                    outputs: BTreeMap::from([(output.to_string(), ValueType::Typed(ka.clone()))]),
                },
            ));
        } else {
            constant(&mut graph, "value", input.clone());
        }
        graph.add_node(Node::new(
            "return",
            NodeKind::Return {
                outputs: BTreeMap::from([(output.to_string(), ValueType::Typed(ka.clone()))]),
            },
        ));
        let output_pin = output.to_string();
        graph
            .connect(
                "value",
                if from_event || from_task {
                    &output_pin
                } else {
                    "out"
                },
                "return",
                &output_pin,
            )
            .unwrap();
        if from_event || from_task {
            graph.connect_execution("start", "then", "value").unwrap();
            graph
                .connect_execution("value", "completed", "return")
                .unwrap();
        } else {
            graph.connect_execution("start", "then", "return").unwrap();
        }
        let (mut p, entry) = program(
            graph,
            "start",
            vec![EntryPort {
                id: output,
                name: "result".into(),
                ty: ValueType::Typed(ka.clone()),
            }],
        );
        p.definition_source = Some(DefinitionSourceKey {
            resource: FrozenResourceRef {
                project: p.owner.project,
                resource: p.owner.resource,
                kind: ResourceKind::Blueprint,
                version: ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [7; 32],
                },
            },
            definition: p.owner.definition,
        });
        p.types = ta.clone();
        if from_event {
            p.event_schemas.insert(
                event,
                vec![EntryPort {
                    id: output,
                    name: "result".into(),
                    ty: ValueType::Typed(ka.clone()),
                }],
            );
        }
        if from_host {
            p.variables.insert(
                variable,
                (
                    ValueType::Typed(ka.clone()),
                    Value::Struct(
                        TypedStructValue::new(
                            &ta,
                            ka.clone(),
                            BTreeMap::from([(field, Value::Str("initial".into()))]),
                        )
                        .unwrap(),
                    ),
                ),
            );
        }
        let mut host = FakeHost::default();
        if from_task {
            let spec = HostOperationSpec {
                operation: HostOperation::UiCreate,
                version: 1,
                kind: HostOperationKind::Task,
                inputs: vec![],
                outputs: vec![HostParameter {
                    name: output_pin.clone(),
                    ty: ValueType::Typed(ka.clone()),
                    object_kind: None,
                }],
            };
            p.required_specs.push(spec.clone());
            host.specs.push(spec);
        }
        host.variables.insert(variable, input.clone());
        let invocation_scope = scope();
        let p = Arc::new(p);
        let mut vm = ProgramInvocation::new(
            p.clone(),
            entry,
            invocation_scope,
            NamedValues::new(),
            Default::default(),
        )
        .unwrap();
        if from_event {
            assert!(matches!(
                complete(&mut vm, &mut host, 7),
                InvocationState::Suspended(Suspension::WaitEvent { .. })
            ));
            vm.resume(ResumePayload::Event {
                event,
                target: invocation_scope.instance,
                values: BTreeMap::from([(output, input.clone())]),
            })
            .unwrap();
        } else if from_task {
            let InvocationState::Suspended(Suspension::HostTask { ticket }) =
                complete(&mut vm, &mut host, 7)
            else {
                panic!("not awaiting task")
            };
            vm.resume(ResumePayload::HostTask {
                ticket,
                result: Ok(BTreeMap::from([(output_pin, input.clone())])),
            })
            .unwrap();

            // A rejected resume may borrow/check the body, but cannot start its
            // receiver-source rebuild or publish a partial cache.
            let expected = [ValueType::Typed(ka.clone())];
            let cost = estimate_canonical_cost(
                &p.types,
                std::iter::once((&expected[0], &input)),
                Default::default(),
                false,
            )
            .unwrap();
            let reservation_only = cost.copy_bytes + cost.temporary_bytes;
            let capacity_rejected = ProgramInvocation::new(
                p.clone(),
                entry,
                invocation_scope,
                NamedValues::new(),
                Default::default(),
            )
            .unwrap();
            capacity_rejected
                .budget
                .retain(capacity_rejected.budget.remaining_bytes() - reservation_only)
                .unwrap();
            reset_composite_copy_attempts();
            assert!(
                capacity_rejected
                    .canonical_owned_values(&expected, vec![input.clone()])
                    .is_err()
            );
            assert_eq!(composite_copy_attempts(), 0);
            assert_eq!(capacity_rejected.budget.remaining_bytes(), reservation_only);

            let mut rejected = ProgramInvocation::new(
                p,
                entry,
                invocation_scope,
                NamedValues::new(),
                Default::default(),
            )
            .unwrap();
            let InvocationState::Suspended(Suspension::HostTask { ticket }) =
                complete(&mut rejected, &mut host, 7)
            else {
                panic!("not awaiting task")
            };
            rejected
                .budget
                .retain(rejected.limits.retained_bytes - rejected.retained_bytes())
                .unwrap();
            reset_composite_copy_attempts();
            assert!(
                rejected
                    .resume(ResumePayload::HostTask {
                        ticket,
                        result: Ok(BTreeMap::from([(output.to_string(), input.clone())]))
                    })
                    .is_err()
            );
            assert_eq!(composite_copy_attempts(), 0);
            assert!(matches!(
                rejected.state(),
                InvocationState::Suspended(Suspension::HostTask { .. })
            ));
        }
        let InvocationState::Completed(values) = complete(&mut vm, &mut host, 7) else {
            panic!("not completed")
        };
        let Value::Struct(value) = &values[&output] else {
            unreachable!()
        };
        let TypeSource::Library(actual) = &value.ty().source else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(actual, &a));
        assert_eq!(value.fields()[&field], Value::Str("body".repeat(256)));
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4b_legacy_graph_only_context_rejects_library_even_without_collection_node() {
    use blueprint_definition::function_library::{LibraryIdentity, LibraryTarget};
    let source = LibraryTypeSource::new(
        LibraryIdentity {
            id: "test.legacy".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
        },
        "1".into(),
        format!("sha256:{}", "a".repeat(64)),
        LibraryTypePublication::Builtin {
            release: "legacy-1".into(),
            targets: vec![LibraryTarget::Native],
        },
        None,
    )
    .unwrap();
    let key = TypeKey {
        source: TypeSource::Library(source),
        id: cell_id::SystemIdGenerator.generate(),
    };
    let variant = cell_id::SystemIdGenerator.generate();
    let table = TypeTable::from([(
        key.clone(),
        CompiledTypeDeclaration::Enum {
            variants: BTreeMap::from([(variant, "tag".into())]),
        },
    )]);
    let value = Value::Enum(TypedEnumValue::new(&table, key.clone(), variant).unwrap());
    let mut graph = Graph::new();
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: "input".into(),
            ty: ValueType::Typed(key),
        },
    ));
    let mut ctx = ExecutionContext::new();
    ctx.inputs.insert("input".into(), value);
    let error = Executor::new(&graph)
        .eval_node(&"input".into(), &mut ctx)
        .unwrap_err();
    assert!(error.contains("Graph-only"));
    assert!(ctx.cache.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4c_vm_numeric_constructor_reserves_normalization_scratch_before_first_clone() {
    use blueprint_definition::{
        NumericContract,
        function_library::{ScalarConstraints, ScalarType},
    };
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    let (mut p, entry) = program(graph, "start", vec![]);
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: p.owner.project,
            resource: p.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [9; 32],
            },
        },
        definition: p.owner.definition,
    };
    p.definition_source = Some(source);
    let key = TypeKey {
        source: source.into(),
        id: cell_id::SystemIdGenerator.generate(),
    };
    p.types.insert(
        key.clone(),
        CompiledTypeDeclaration::Array {
            element: ValueType::Float,
            max_items: 1,
            element_numeric: Some(NumericContract {
                value_type: ScalarType::Number32,
                constraints: ScalarConstraints::None,
            }),
        },
    );
    let node = Node::new(
        "numeric-make",
        NodeKind::ArrayMake {
            ty: key.clone(),
            element: ValueType::Float,
            count: 1,
        },
    );
    let inputs = HashMap::from([("item0".into(), Value::Float(0.1))]);
    let cost = TypedArrayValue::preflight(&p.types, &key, &[&inputs["item0"]]).unwrap();
    let mut vm = ProgramInvocation::new(
        Arc::new(p),
        entry,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let normal = vm.budget.clone();
    vm.budget = crate::run_support::RunBudget::with_limits(ExecutionLimits {
        retained_bytes: cost.bytes
            + crate::run_support::private_rows_bytes::<&Value>(1, 0).unwrap()
            + node.id.len(),
        ..Default::default()
    });
    crate::controlled_value::reset_composite_copy_attempts();
    assert!(vm.compute_collection(&node, &inputs).is_err());
    assert_eq!(crate::controlled_value::composite_copy_attempts(), 0);
    vm.budget = normal;
    let Value::Array(value) = vm.compute_collection(&node, &inputs).unwrap() else {
        unreachable!()
    };
    assert_eq!(value.items()[0], Value::Float(f64::from(0.1f32)));
    assert_eq!(inputs["item0"], Value::Float(0.1));
}
