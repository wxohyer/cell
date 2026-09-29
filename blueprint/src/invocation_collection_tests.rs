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
                    element: PinType::Integer,
                    max_items: 4,
                },
            }],
        }],
    };
    program.import_signatures.insert(
        import,
        CompiledPublicSignature {
            declaration,
            definition_source: middle,
            inputs: vec![],
            outputs: vec![],
            type_sources: BTreeMap::from([(nested_import, leaf)]),
        },
    );
    let expected = TypeKey {
        source: leaf,
        id: ty,
    };
    program.types.insert(
        expected,
        CompiledTypeDeclaration::Array {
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
        source,
        id: ids.generate(),
    };
    p.types.insert(
        ty,
        CompiledTypeDeclaration::Array {
            element: ValueType::Int,
            max_items: 4,
        },
    );
    let array = Value::Array(
        TypedArrayValue::new(
            &p.types,
            ty,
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
    let ty = *p.types.keys().next().unwrap();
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
        source,
        id: ids.generate(),
    };
    let structure = TypeKey {
        source,
        id: ids.generate(),
    };
    let enumeration = TypeKey {
        source,
        id: ids.generate(),
    };
    let integer = ids.generate();
    let flag = ids.generate();
    let variant = ids.generate();
    let fields = BTreeMap::from([
        (
            integer,
            CompiledStructField {
                name: "number".into(),
                data_type: ValueType::Int,
            },
        ),
        (
            flag,
            CompiledStructField {
                name: "flag".into(),
                data_type: ValueType::Bool,
            },
        ),
    ]);
    p.types.insert(
        array,
        CompiledTypeDeclaration::Array {
            element: ValueType::Int,
            max_items: 8,
        },
    );
    p.types.insert(
        structure,
        CompiledTypeDeclaration::Struct {
            fields: fields.clone(),
        },
    );
    p.types.insert(
        enumeration,
        CompiledTypeDeclaration::Enum {
            variants: BTreeMap::from([(variant, "enabled".into())]),
        },
    );
    let graph_id = p.entries[&key].graph;
    let mut graph = (*p.graphs[&graph_id]).clone();
    graph.add_node(Node::new(
        "array",
        NodeKind::ArrayMake {
            ty: array,
            element: ValueType::Int,
            count: 2,
        },
    ));
    graph.connect("two", "out", "array", "item0").unwrap();
    graph.connect("seven", "out", "array", "item1").unwrap();
    graph.add_node(Node::new(
        "updated",
        NodeKind::ArraySet {
            ty: array,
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
            ty: enumeration,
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
            ty: structure,
            fields: fields
                .iter()
                .map(|(id, field)| (*id, field.data_type))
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
