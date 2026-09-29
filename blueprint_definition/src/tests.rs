use crate::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn graph_paths_are_typed_canonical_and_never_alias_legacy_main() {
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
    assert_ne!(
        graph.node_path(node),
        GraphTarget::LegacyMain.node_path(node)
    );
    assert!(GraphTarget::parse_node_path(&format!("{}/node/{node}", graph.graph_path())).is_none());
    assert!(GraphTarget::parse_pin_path(&format!("{}/extra", graph.pin_path(node, pin))).is_none());
}

#[test]
fn pure_definition_enforces_global_persistent_identity_and_cumulative_budgets() {
    let mut ids = SequenceIdGenerator::new(81000);
    let node = NodeData::new(ids.generate(), NodeTemplate::FormatText, [0., 0.]);
    let graph = GraphData {
        nodes: vec![node],
        connections: vec![],
    };
    let mut definition = BlueprintDefinition {
        types: vec![],
        variables: vec![],
        events: vec![],
        interfaces: vec![],
        handlers: vec![],
        bindings: vec![],
        imports: vec![],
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
    definition.graphs[1].data.nodes[0] =
        NodeData::new(ids.generate(), NodeTemplate::FormatText, [0., 0.]);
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
    let from = NodeData::new(ids.generate(), NodeTemplate::Float, [0., 0.]);
    let to = NodeData::new(ids.generate(), NodeTemplate::Add, [300., 0.]);
    let edge = ConnectionData {
        from_node: from.id,
        from_pin: from.pins[0],
        to_node: to.id,
        to_pin: to.pins[0],
    };
    let mut graph = GraphData {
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
        target: GraphTarget::LegacyMain,
    };
}
