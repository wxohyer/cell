use super::*;

fn fixture() -> (BlueprintDefinition, ExportId, GraphId) {
    let mut ids = cell_id::SequenceIdGenerator::new(84_000_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let export = ids.generate();
    let input = PortDeclaration {
        id: ids.generate(),
        name: "input".into(),
        data_type: PinType::Integer,
    };
    let output = PortDeclaration {
        id: ids.generate(),
        name: "result".into(),
        data_type: PinType::Integer,
    };
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Echo".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![input.clone()],
        outputs: vec![output],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let entry = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let mut parameter = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
    parameter.property = NodeProperty::Parameter(Some(input.id));
    let mut returned = NodeData::new(ids.generate(), NodeTemplate::Return);
    returned.property = NodeProperty::Export(Some(export));
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Echo".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![entry, parameter, returned],
            ..Default::default()
        },
    });
    for index in [1, 2] {
        let node = definition.graphs[0].data.nodes[index].clone();
        let signature =
            blueprint_definition::node_signature(&definition, graph, &node, &[]).unwrap();
        let node = &mut definition.graphs[0].data.nodes[index];
        node.pins = signature.iter().map(|_| ids.generate()).collect();
        node.dynamic_pins = signature;
    }
    let nodes = &definition.graphs[0].data.nodes;
    definition.graphs[0].data.connections = vec![
        ConnectionData {
            from_node: nodes[0].id,
            from_pin: nodes[0].pins[0],
            to_node: nodes[2].id,
            to_pin: nodes[2].pins[0],
        },
        ConnectionData {
            from_node: nodes[1].id,
            from_pin: nodes[1].pins[0],
            to_node: nodes[2].id,
            to_pin: nodes[2].pins[1],
        },
    ];
    definition.validate(Default::default()).unwrap();
    (definition, export, graph)
}

#[test]
fn migration_rewires_parameters_and_preserves_interface_identity() {
    let (mut definition, export, graph) = fixture();
    let original = definition.clone();
    normalize_function(&mut definition, export, &[]).unwrap();
    let data = definition.graph(graph).unwrap();
    assert_eq!(data.nodes.len(), 2);
    let entry = data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::FunctionEntry)
        .unwrap();
    let returned = data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::Return)
        .unwrap();
    assert_eq!(entry.id, original.graph(graph).unwrap().nodes[0].id);
    assert_eq!(returned.id, original.graph(graph).unwrap().nodes[2].id);
    assert_eq!(
        entry.pins[0],
        original.graph(graph).unwrap().nodes[0].pins[0]
    );
    assert_eq!(definition.interfaces, original.interfaces);
    assert_eq!(data.connections.len(), 2);
    assert!(
        data.connections
            .iter()
            .all(|edge| edge.from_node == entry.id && edge.to_node == returned.id)
    );
    let once = definition.clone();
    normalize_function(&mut definition, export, &[]).unwrap();
    assert_eq!(definition, once);
}

#[test]
fn migrated_entry_parameters_compile_to_invocation_inputs() {
    let (mut definition, export, graph) = fixture();
    normalize_function(&mut definition, export, &[]).unwrap();
    let mut ids = cell_id::SequenceIdGenerator::new(85_000_000);
    let project: db::ProjectId = ids.generate();
    let resource: db::AssetId = ids.generate();
    let program = crate::compile_program(crate::CompileProgramInput {
        owner: blueprint::SourceOwner {
            project: project.into_raw(),
            resource: resource.into_raw(),
            definition: definition.id,
        },
        definition: &definition,
        initial_values: &BTreeMap::new(),
        bindings: &BTreeMap::new(),
        host_specs: &[],
        module: crate::CompileModuleKind::Utility,
    })
    .unwrap();
    let entry = &program.entries[&blueprint::EntryKey::Function(export)];
    assert_eq!(entry.graph, graph);
    assert_eq!(entry.inputs.len(), 1);
    assert_eq!(entry.outputs.len(), 1);
    assert!(
        program.graphs[&graph]
            .nodes
            .values()
            .any(|node| matches!(node.kind, blueprint::NodeKind::Input { .. }))
    );
}

#[test]
fn many_parameters_fit_the_actual_canvas_pin_spacing() {
    let (mut definition, export, graph) = fixture();
    let mut ids = cell_id::SequenceIdGenerator::new(88_000_000);
    for index in 0..32 {
        definition.interfaces[0].inputs.push(PortDeclaration {
            id: ids.generate(),
            name: format!("extra{index}"),
            data_type: PinType::Integer,
        });
    }
    normalize_function(&mut definition, export, &[]).unwrap();
    let data = definition.graph(graph).unwrap();
    let entry = data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::FunctionEntry)
        .unwrap();
    let height = data.node_presentation(entry).size[1];
    assert!(height >= 58. + 33. * 28. + 10.);
}

#[test]
fn multiple_returns_are_rejected_without_partial_migration() {
    let (mut definition, export, _) = fixture();
    let mut ids = cell_id::SequenceIdGenerator::new(86_000_000);
    let mut returned = definition.graphs[0].data.nodes[2].clone();
    returned.id = ids.generate();
    returned.pins = returned.pins.iter().map(|_| ids.generate()).collect();
    definition.graphs[0].data.nodes.push(returned);
    let before = definition.clone();
    assert!(normalize_function(&mut definition, export, &[]).is_err());
    assert_eq!(definition, before);
}
