use crate::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

#[test]
fn main_event_graph_is_explicit_validated_and_remapped_with_its_definition() {
    let mut ids = SequenceIdGenerator::new(910_000);
    let graph = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Events".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    definition.main_event_graph = Some(graph);
    definition.validate(Default::default()).unwrap();
    let source = EmbeddedBehavior::<(), ()> {
        definition,
        slot: Default::default(),
    };
    let map = BehaviorIdentityMap::for_namespace(ids.next_raw(), &source.definition).unwrap();
    let copy = map.apply(&source).unwrap();
    assert_eq!(copy.definition.main_event_graph, Some(map.graphs[&graph]));
    assert_ne!(
        copy.definition.main_event_graph,
        source.definition.main_event_graph
    );
    let mut invalid = source.clone();
    invalid.definition.main_event_graph = Some(ids.generate());
    assert!(invalid.validate(Default::default()).is_err());
}

#[test]
fn main_event_graph_keeps_handlers_together_and_callable_scope_separate() {
    let mut ids = SequenceIdGenerator::new(920_000);
    let main = ids.generate();
    let other = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    for graph in [main, other] {
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: graph.to_string(),
            locals: Vec::new(),
            data: GraphData::default(),
        });
    }
    definition.main_event_graph = Some(main);
    let event = ids.generate();
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: "Click".into(),
        parameters: Vec::new(),
    });
    let node = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph: other,
        entry: node.id,
        target: None,
        host_event: "behavior.custom".into(),
    });
    definition.graphs[1].data.nodes.push(node);
    assert!(definition.validate(Default::default()).is_err());
    // Removing the explicit main graph cannot revive a multi-graph event representation.
    definition.main_event_graph = None;
    assert!(definition.validate(Default::default()).is_err());
    definition.handlers.clear();
    definition.main_event_graph = Some(main);
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: ids.generate(),
        name: "Fn".into(),
        kind: InterfaceKind::Function,
        inputs: Vec::new(),
        outputs: Vec::new(),
        graph: Some(main),
        variable: None,
        event: None,
    });
    assert!(definition.validate(Default::default()).is_err());
    definition.interfaces[0].graph = Some(other);
    definition.validate(Default::default()).unwrap();
}

#[test]
fn graph_paths_are_typed_canonical_and_reject_unqualified_addresses() {
    let mut ids = SequenceIdGenerator::new(80000);
    let graph = GraphTarget::Definition {
        definition: ids.generate(),
        graph: ids.generate(),
    };
    let node = ids.generate();
    let pin = ids.generate();
    assert_eq!(
        GraphTarget::parse_graph_path(&graph.graph_path()),
        Some(graph)
    );
    assert_eq!(
        GraphTarget::parse_node_path(&graph.node_path(node)),
        Some((graph, node))
    );
    assert_eq!(
        GraphTarget::parse_pin_path(&graph.pin_path(node, pin)),
        Some((graph, node, pin))
    );
    assert!(GraphTarget::parse_graph_path("graph/main").is_none());
    assert!(GraphTarget::parse_node_path(&format!("graph/main/node/{node}")).is_none());
    assert!(GraphTarget::parse_node_path(&format!("{}/node/{node}", graph.graph_path())).is_none());
    assert!(GraphTarget::parse_pin_path(&format!("{}/extra", graph.pin_path(node, pin))).is_none());
}

#[test]
fn pure_definition_enforces_global_persistent_identity_and_cumulative_budgets() {
    let mut ids = SequenceIdGenerator::new(81000);
    let node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
    let graph = GraphData {
        presentation: Default::default(),
        nodes: vec![node],
        connections: vec![],
    };
    let mut definition = BlueprintDefinition {
        main_event_graph: None,
        types: vec![],
        variables: vec![],
        events: vec![],
        interfaces: vec![],
        handlers: vec![],
        bindings: vec![],
        imports: vec![],
        library_imports: vec![],
        id: ids.generate(),
        graphs: vec![
            GraphDefinition {
                locals: Vec::new(),
                id: ids.generate(),
                name: "A".into(),
                data: graph.clone(),
            },
            GraphDefinition {
                locals: Vec::new(),
                id: ids.generate(),
                name: "B".into(),
                data: graph.clone(),
            },
        ],
    };
    assert_eq!(
        definition.validate(DefinitionLimits::default()),
        Err(DefinitionError::DuplicateIdentity)
    );
    definition.graphs[1].data.nodes[0] = NodeData::new(ids.generate(), NodeTemplate::FormatText);
    assert!(definition.validate(DefinitionLimits::default()).is_ok());
    assert_eq!(
        definition.validate(DefinitionLimits {
            nodes: 1,
            ..Default::default()
        }),
        Err(DefinitionError::Budget)
    );
    assert_eq!(
        definition.validate(DefinitionLimits {
            graphs: 1,
            ..Default::default()
        }),
        Err(DefinitionError::Budget)
    );
    let id = definition.graphs[0].data.nodes[0].id;
    definition.graphs[0].data.nodes[0].format_text_arguments = 9;
    assert_eq!(
        definition.validate(DefinitionLimits::default()),
        Err(DefinitionError::InvalidNode(id))
    );
}

#[test]
fn missing_duplicate_and_mistyped_connections_are_rejected_without_executable_validation() {
    let mut ids = SequenceIdGenerator::new(82000);
    let from = NodeData::new(ids.generate(), NodeTemplate::Float);
    let to = NodeData::new(ids.generate(), NodeTemplate::Add);
    let edge = ConnectionData {
        from_node: from.id,
        from_pin: from.pins[0],
        to_node: to.id,
        to_pin: to.pins[0],
    };
    let mut graph = GraphData {
        presentation: Default::default(),
        nodes: vec![from, to],
        connections: vec![edge.clone()],
    };
    assert!(graph.validate(Default::default()).is_ok()); // No BeginPlay is required for author data.
    graph.connections.push(edge);
    assert_eq!(
        graph.validate(Default::default()),
        Err(DefinitionError::InvalidConnection)
    );
    graph.connections.pop();
    graph.connections[0].to_pin = ids.generate();
    assert_eq!(
        graph.validate(Default::default()),
        Err(DefinitionError::InvalidConnection)
    );
}

#[test]
fn generic_binding_configuration_does_not_require_host_or_db_types() {
    struct Resource;
    struct Target;
    let _: BehaviorSlot<Resource, Target> = BehaviorSlot::default();
    let _: GraphAddress<&str, u32> = GraphAddress {
        project: "test",
        owner: 7,
        target: GraphTarget::Definition {
            definition: SequenceIdGenerator::new(700).generate(),
            graph: SequenceIdGenerator::new(701).generate(),
        },
    };
}
