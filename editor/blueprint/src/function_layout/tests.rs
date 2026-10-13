use super::*;
use std::collections::BTreeMap;
fn source(owner: blueprint::SourceOwner) -> blueprint::DefinitionSourceKey {
    blueprint::DefinitionSourceKey {
        resource: blueprint::FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: blueprint::ResourceKind::Blueprint,
            version: blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [7; 32],
            },
        },
        definition: owner.definition,
    }
}
fn fixture() -> (BlueprintDefinition, ExportId, GraphId) {
    let mut ids = cell_id::SequenceIdGenerator::new(84_000_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let export = ids.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Echo".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "input".into(),
            data_type: PinType::Integer,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "result".into(),
            data_type: PinType::Integer,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Echo".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    initialize_function(&mut definition, export).unwrap();
    let nodes = &definition.graphs[0].data.nodes;
    let edge = ConnectionData {
        from_node: nodes[0].id,
        from_pin: nodes[0].pins[1],
        to_node: nodes[1].id,
        to_pin: nodes[1].pins[1],
    };
    definition.graphs[0].data.connections.push(edge);
    (definition, export, graph)
}
#[test]
fn new_function_has_unique_anchors_and_stable_port_rebinding() {
    let (mut definition, export, graph) = fixture();
    let before = definition.clone();
    rebind_function(&mut definition, export, &[]).unwrap();
    assert_eq!(definition, before);
    let data = definition.graph(graph).unwrap();
    assert_eq!(data.nodes.len(), 2);
    assert_eq!(data.nodes[0].template, NodeTemplate::FunctionEntry);
    assert_eq!(data.nodes[1].template, NodeTemplate::Return);
    assert_eq!(
        data.nodes[0].pin(1).unwrap().port,
        Some(definition.interfaces[0].inputs[0].id)
    );
    assert_eq!(
        data.nodes[1].pin(1).unwrap().port,
        Some(definition.interfaces[0].outputs[0].id)
    );
    assert!(initialize_function(&mut definition, export).is_err());
    assert_eq!(definition, before);
}
#[test]
fn entry_parameters_compile_to_invocation_inputs() {
    let (definition, export, graph) = fixture();
    let mut ids = cell_id::SequenceIdGenerator::new(85_000_000);
    let project: db::ProjectId = ids.generate();
    let resource: db::AssetId = ids.generate();
    let owner = blueprint::SourceOwner {
        project: project.into_raw(),
        resource: resource.into_raw(),
        definition: definition.id,
    };
    let program = crate::compile_definition(crate::CompileDefinitionInput {
        owner,
        source: source(owner),
        definition: &definition,
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[],
        module: crate::CompileModuleKind::Utility,
    })
    .unwrap();
    let entry = &program.entries[&blueprint::EntryKey::Function(export)];
    assert_eq!(entry.graph, graph);
    assert_eq!(entry.inputs.len(), 1);
    assert_eq!(entry.outputs.len(), 1);
    let author_entry = definition.graph(graph).unwrap().nodes[0].id;
    assert_eq!(
        program
            .debug_sites()
            .iter()
            .filter(|site| site.source.node == Some(author_entry))
            .count(),
        1
    );
    assert!(
        program
            .sources
            .debug_sources
            .values()
            .any(|kind| *kind == blueprint::DebugSourceKind::ParameterBinding)
    );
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
    rebind_function(&mut definition, export, &[]).unwrap();
    let data = definition.graph(graph).unwrap();
    assert!(data.node_presentation(&data.nodes[0]).size[1] >= 58. + 33. * 28. + 10.);
}
#[test]
fn old_event_entry_is_rejected_and_not_converted() {
    let (mut definition, export, _) = fixture();
    let node = &mut definition.graphs[0].data.nodes[0];
    node.template = NodeTemplate::BeginPlay;
    node.property = NodeProperty::None;
    node.dynamic_pins.clear();
    node.pins.truncate(1);
    definition.interfaces[0].inputs.clear();
    definition.graphs[0].data.connections.truncate(1);
    let mut ids = cell_id::SequenceIdGenerator::new(91_000_000);
    let value = NodeData::new(ids.generate(), NodeTemplate::Integer);
    let returned = definition.graphs[0].data.nodes[1].clone();
    definition.graphs[0].data.connections.push(ConnectionData {
        from_node: value.id,
        from_pin: value.pins[0],
        to_node: returned.id,
        to_pin: returned.pins[1],
    });
    definition.graphs[0].data.nodes.push(value);
    definition.validate(Default::default()).unwrap();
    let before = definition.clone();
    assert!(rebind_function(&mut definition, export, &[]).is_err());
    assert!(initialize_function(&mut definition, export).is_err());
    assert_eq!(definition, before);
    let project: db::ProjectId = ids.generate();
    let asset: db::AssetId = ids.generate();
    let owner = blueprint::SourceOwner {
        project: project.into_raw(),
        resource: asset.into_raw(),
        definition: definition.id,
    };
    let failure = crate::compile_definition(crate::CompileDefinitionInput {
        owner,
        source: source(owner),
        definition: &definition,
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &[],
        library_catalog: &[],
        module: crate::CompileModuleKind::Utility,
    })
    .unwrap_err();
    assert!(failure.message.contains("旧事件入口不受支持"));
}
