//! Regression fixtures use only pure definitions and the runtime, never an editor.
use super::*;
use blueprint::{DefinitionSourceKey, FrozenResourceRef, ResourceVersion, SourceOwner};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use std::collections::BTreeMap;

const PRINT_COLOR: [f32; 4] = [0.25, 0.5, 0.75, 0.375];

fn fixture() -> (BlueprintDefinition, SourceOwner, DefinitionSourceKey) {
    let mut ids = SequenceIdGenerator::new(98_100_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let event = ids.generate();
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let mut print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    if let NodeProperty::PrintString(settings) = &mut print.property {
        settings.text = "pure compiler output".into();
        settings.color = blueprint_definition::PrintStringColor::Rgba(PRINT_COLOR);
    }
    let edge = ConnectionData {
        from_node: begin.id,
        from_pin: begin.pins[0],
        to_node: print.id,
        to_pin: print.pins[0],
    };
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
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![begin, print],
            connections: vec![edge],
            presentation: Default::default(),
        },
    });
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: definition.id,
    };
    let source = DefinitionSourceKey {
        definition: definition.id,
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: blueprint::ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [3; 32],
            },
        },
    };
    (definition, owner, source)
}

fn compile(
    definition: &BlueprintDefinition,
    owner: SourceOwner,
    source: DefinitionSourceKey,
) -> Result<blueprint::CompiledProgram, ProgramCompileError> {
    compile_definition(CompileDefinitionInput {
        owner,
        source,
        definition,
        module: CompileModuleKind::Blueprint {
            main_graph: definition.main_event_graph.unwrap(),
        },
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[],
    })
}

#[test]
fn pure_compiler_emits_executable_startup_without_author_mutation() {
    use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus, Value};
    let (definition, owner, source) = fixture();
    let original = definition.clone();
    let program = compile(&definition, owner, source).unwrap();
    assert_eq!(definition, original);
    assert_eq!(program.startup.len(), 1);
    let entry = &program.entries[&program.startup[0]];
    let mut context = ExecutionContext::default();
    let result = Executor::new(&program.graphs[&entry.graph])
        .advance_flow(
            &mut FlowExecution::new(&entry.node),
            &mut context,
            std::time::Duration::ZERO,
        )
        .unwrap();
    assert_eq!(
        result,
        FlowStatus::Complete(Value::Str("pure compiler output".into()))
    );
    assert_eq!(context.console_messages, ["pure compiler output"]);
    assert_eq!(context.screen_messages[0].color, PRINT_COLOR);
}

#[test]
fn full_and_trial_execution_use_defaults_when_a_connected_source_is_disabled() {
    use blueprint::{ExecutionContext, Executor, FlowExecution};

    let (mut definition, owner, source) = fixture();
    let graph = definition.main_event_graph.unwrap();
    let mut ids = SequenceIdGenerator::new(98_400_000);
    let mut literal = NodeData::new(ids.generate(), NodeTemplate::String);
    literal.property = NodeProperty::Text("wired input".into());
    let data = &mut definition.graphs[0].data;
    let print = &data.nodes[1];
    data.connections.push(ConnectionData {
        from_node: literal.id,
        from_pin: literal.pins[0],
        to_node: print.id,
        to_pin: print.pins[1],
    });
    data.nodes.push(literal);

    for (enabled, expected) in [(true, "wired input"), (false, "pure compiler output")] {
        definition.graphs[0].data.nodes.last_mut().unwrap().enabled = enabled;
        let trial = trial_definition(&definition, graph, None).unwrap();
        for (mode, input) in [("full", &definition), ("trial", &trial)] {
            let program = compile(input, owner, source).unwrap();
            let entry = &program.entries[&program.startup[0]];
            let mut context = ExecutionContext::default();
            Executor::new(&program.graphs[&entry.graph])
                .advance_flow(
                    &mut FlowExecution::new(&entry.node),
                    &mut context,
                    std::time::Duration::ZERO,
                )
                .unwrap();
            assert_eq!(
                context.console_messages,
                [expected],
                "{mode}, enabled={enabled}"
            );
        }
    }
}

#[test]
fn foreach_body_participates_in_synchronous_function_cycle_validation() {
    let (mut definition, owner, source) = fixture();
    let mut ids = SequenceIdGenerator::new(98_500_000);
    let graph = ids.generate();
    let export = ids.generate();
    let ty = ids.generate();
    definition.types.push(TypeDeclaration {
        id: ty,
        name: "Numbers".into(),
        body: TypeDeclarationKind::Array {
            element: PinType::Number,
            max_items: 1,
            element_numeric: None,
        },
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Iterate".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![
            PortDeclaration {
                id: ids.generate(),
                name: "item".into(),
                data_type: PinType::Number,
            },
            PortDeclaration {
                id: ids.generate(),
                name: "index".into(),
                data_type: PinType::Integer,
            },
        ],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let mut entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
    entry.property = NodeProperty::Export(Some(export));
    let mut array = NodeData::new(ids.generate(), NodeTemplate::ArrayMake);
    array.property = NodeProperty::Collection(CollectionProperty {
        ty: Some(PinType::NamedType(ty)),
        count: 1,
        ..Default::default()
    });
    let mut each = NodeData::new(ids.generate(), NodeTemplate::ForEach);
    each.property = NodeProperty::Collection(CollectionProperty {
        ty: Some(PinType::NamedType(ty)),
        body: Some(export),
        ..Default::default()
    });
    let mut return_node = NodeData::new(ids.generate(), NodeTemplate::Return);
    return_node.property = NodeProperty::Export(Some(export));
    for node in [&mut entry, &mut array, &mut each, &mut return_node] {
        node.dynamic_pins = node_signature(&definition, graph, node, &[]).unwrap();
        node.pins = node.dynamic_pins.iter().map(|_| ids.generate()).collect();
    }
    let value = NodeData::new(ids.generate(), NodeTemplate::Float);
    let pin = |node: &NodeData, name: &str| {
        let index = (0..node.pin_count())
            .find(|&i| node.pin(i).unwrap().id.as_ref() == name)
            .unwrap();
        node.pins[index]
    };
    let edge = |from: &NodeData, output, to: &NodeData, input| ConnectionData {
        from_node: from.id,
        from_pin: pin(from, output),
        to_node: to.id,
        to_pin: pin(to, input),
    };
    let connections = vec![
        edge(&entry, "then", &each, "exec"),
        edge(&each, "completed", &return_node, "exec"),
        edge(&value, "value", &array, "item0"),
        edge(&array, "out", &each, "array"),
    ];
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Iterate".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![entry, return_node, array, value, each],
            connections,
            presentation: Default::default(),
        },
    });

    let error = compile(&definition, owner, source).unwrap_err();
    assert_eq!(error.message, "recursive synchronous function cycle");
    definition.graphs[1].data.nodes.last_mut().unwrap().enabled = false;
    compile(&definition, owner, source).unwrap();
}

#[test]
fn presentation_does_not_change_executable_logic_or_exact_source() {
    let (mut definition, owner, source) = fixture();
    let baseline = compile(&definition, owner, source).unwrap();
    let node = definition.graphs[0].data.nodes[1].id;
    definition.graphs[0].data.presentation.nodes.insert(
        node,
        NodePresentation {
            position: [1345., -20.],
            size: [260., 170.],
        },
    );
    let changed = compile(&definition, owner, source).unwrap();
    // Graph/Node PartialEq compares keyed contents rather than randomized map order.
    assert_eq!(baseline.graphs, changed.graphs);
    assert_eq!(baseline.startup, changed.startup);
    assert_eq!(baseline.definition_source, changed.definition_source);
}

#[test]
fn ordinary_invalid_property_keeps_its_node_identity() {
    let mut ids = SequenceIdGenerator::new(98_200_000);
    let mut node = NodeData::new(ids.generate(), NodeTemplate::Integer);
    node.property = NodeProperty::Boolean(true);
    assert_eq!(
        node_lowering::runtime_kind_for_node(&node).unwrap_err(),
        node_lowering::CompileError::InvalidProperty(node.id),
    );
}

#[test]
fn nominal_types_still_require_exact_frozen_source_context() {
    let mut ids = SequenceIdGenerator::new(98_300_000);
    assert!(program_compiler::runtime_type(PinType::NamedType(ids.generate())).is_err());
    let (definition, mut owner, source) = fixture();
    owner.definition = ids.generate();
    assert_eq!(
        compile(&definition, owner, source).unwrap_err().message,
        "source owner definition mismatch"
    );
}
