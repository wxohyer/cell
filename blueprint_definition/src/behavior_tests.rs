use crate::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

#[test]
fn all_behavior_identities_and_literal_references_remap_deterministically() {
    let mut ids = SequenceIdGenerator::new(120_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let node = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let entry = node.id;
    let pin = node.pins[0];
    definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "main".into(),
        data: GraphData {
            presentation: Default::default(),
            nodes: vec![node],
            connections: vec![],
        },
    });
    let resource = ids.generate();
    let local = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: resource,
        name: "resource".into(),
        kind: BindingKind::Resource,
    });
    definition.bindings.push(BindingDeclaration {
        id: local,
        name: "target".into(),
        kind: BindingKind::LocalTarget,
    });
    let variable = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "object".into(),
        data_type: PinType::Object,
        default: AuthorValue::Binding(resource),
    });
    let event = ids.generate();
    let port = ids.generate();
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: "Ready".into(),
        parameters: vec![PortDeclaration {
            id: port,
            name: "value".into(),
            data_type: PinType::Number,
        }],
    });
    let export = ids.generate();
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Object".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![],
        variable: Some(variable),
        graph: None,
        event: None,
    });
    let handler = ids.generate();
    definition.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph,
        entry,
        target: Some(local),
        host_event: "host.ready".into(),
    });
    definition.main_event_graph = Some(graph);
    let source = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot {
            initial_values: [(variable, AuthorValue::Binding(local))].into(),
            resources: [(resource, 91u64)].into(),
            targets: [(local, 7u64)].into(),
        },
    };
    source.validate(Default::default()).unwrap();
    let namespace = ids.next_raw();
    let mapping = BehaviorIdentityMap::for_namespace(namespace, &source.definition).unwrap();
    let same = BehaviorIdentityMap::for_namespace(namespace, &source.definition).unwrap();
    let copied = mapping.apply(&source).unwrap();
    assert_eq!(copied, same.apply(&source).unwrap());
    assert_ne!(copied.definition.id, source.definition.id);
    assert_ne!(copied.definition.handlers[0].id, handler);
    assert_eq!(copied.definition.handlers[0].entry, mapping.nodes[&entry]);
    assert_eq!(
        copied.definition.handlers[0].target,
        Some(mapping.bindings[&local])
    );
    assert_eq!(
        copied.definition.interfaces[0].variable,
        Some(mapping.variables[&variable])
    );
    assert_eq!(
        copied.definition.variables[0].default,
        AuthorValue::Binding(mapping.bindings[&resource])
    );
    assert_eq!(
        copied.slot.initial_values[&mapping.variables[&variable]],
        AuthorValue::Binding(mapping.bindings[&local])
    );
    assert_eq!(copied.slot.resources[&mapping.bindings[&resource]], 91);
    assert_eq!(copied.slot.targets[&mapping.bindings[&local]], 7);
    let old = GraphTarget::Definition {
        definition: source.definition.id,
        graph,
    };
    let new = GraphTarget::Definition {
        definition: copied.definition.id,
        graph: mapping.graphs[&graph],
    };
    let paths = mapping.semantic_paths();
    assert_eq!(
        paths[&old.node_path(entry)],
        new.node_path(mapping.nodes[&entry])
    );
    assert_eq!(
        paths[&old.pin_path(entry, pin)],
        new.pin_path(mapping.nodes[&entry], mapping.pins[&pin])
    );
    assert!(paths.contains_key(&format!(
        "behavior/{}/events/{event}/ports/{port}",
        source.definition.id
    )));
    assert_eq!(source.slot.targets[&local], 7);
}

#[test]
fn declarations_slots_and_graphs_share_cumulative_text_and_identity_limits() {
    let mut ids = SequenceIdGenerator::new(121_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let variable = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "text".into(),
        data_type: PinType::Text,
        default: AuthorValue::Text("a".repeat(16)),
    });
    let mut behavior: EmbeddedBehavior<u64, u64> = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot::default(),
    };
    behavior
        .slot
        .initial_values
        .insert(variable, AuthorValue::Text("b".repeat(16)));
    assert_eq!(
        behavior.validate(DefinitionLimits {
            text_bytes: 31,
            ..Default::default()
        }),
        Err(DefinitionError::Budget)
    );
    behavior.slot.initial_values.clear();
    behavior.definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: EventId::from_raw(*variable.as_raw()),
        name: "reuse".into(),
        parameters: vec![],
    });
    assert_eq!(
        behavior.validate(Default::default()),
        Err(DefinitionError::DuplicateIdentity)
    );
}

#[test]
fn dangling_interface_handler_and_wrong_binding_categories_never_pass_structure_validation() {
    let mut ids = SequenceIdGenerator::new(122_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    definition.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "unfinished".into(),
        data: GraphData::default(),
    });
    assert!(definition.validate(Default::default()).is_ok());
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: ids.generate(),
        name: "missing".into(),
        kind: InterfaceKind::Property,
        inputs: vec![],
        outputs: vec![],
        graph: None,
        variable: Some(ids.generate()),
        event: None,
    });
    assert!(definition.validate(Default::default()).is_err());
    definition.interfaces.clear();
    let local = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: local,
        name: "local".into(),
        kind: BindingKind::LocalTarget,
    });
    let behavior: EmbeddedBehavior<u64, u64> = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot {
            initial_values: Default::default(),
            resources: [(local, 1u64)].into(),
            targets: Default::default(),
        },
    };
    assert_eq!(
        behavior.validate(Default::default()),
        Err(DefinitionError::InvalidBinding)
    );
}
