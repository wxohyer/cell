use super::*;
use cell_id::{CellId, IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};

fn fixture() -> BlueprintDefinition {
    let mut ids = SequenceIdGenerator::new(1_701_000);
    let library: LibrarySpec = serde_json::from_str(include_str!(
        "../../fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest:
                "sha256:d4a803c0bf91afbee47166d1f02571fefa4b58306183216c436432983e53996b".into(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "uninstalled-math-release".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let mut definition = BlueprintDefinition::new(ids.generate());
    let import_id = ids.generate();
    definition.library_imports.push(LibraryImport {
        id: import_id,
        library,
        callables: vec![reference],
    });
    let graph = ids.generate();
    let mut node = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    node.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import_id),
        function_id: "lerp".into(),
        ..Default::default()
    });
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    node.dynamic_pins = node_signature(&definition, graph, &node, &[]).unwrap();
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*node.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    definition.graphs[0].data.push_node(node, [30.0, 40.0]);
    definition
}

fn refresh(definition: &mut BlueprintDefinition) {
    let graph = definition.graphs[0].id;
    let mut node = definition.graphs[0].data.nodes[0].clone();
    node.dynamic_pins = node_signature(definition, graph, &node, &[]).unwrap();
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| NamespacedIdGenerator::new(*node.id.as_raw()).derive(format!("pin/{}", pin.id)))
        .collect();
    definition.graphs[0].data.nodes[0] = node;
}

#[test]
fn retained_contract_is_saveable_without_an_installed_implementation() {
    let definition = fixture();
    definition.validate(Default::default()).unwrap();
    let bytes = serde_json::to_vec(&definition).unwrap();
    let reopened: BlueprintDefinition = serde_json::from_slice(&bytes).unwrap();
    reopened.validate(Default::default()).unwrap();
    assert_eq!(reopened, definition);
    let node = &definition.graphs[0].data.nodes[0];
    assert_eq!(node.pins.len(), 4);
    assert!(
        node.dynamic_pins
            .iter()
            .all(|pin| pin.port.is_some() && pin.data_type == PinType::Number)
    );
    assert_eq!(
        node_semantics(&definition, node).unwrap(),
        NodeSemantics {
            has_external_effect: false,
            may_suspend: false
        }
    );
    assert!(
        NodeTemplate::LibraryCall.has_external_effect(),
        "template-only queries must be conservative"
    );
}

#[test]
fn an_unselected_node_is_structural_but_has_no_executable_semantics() {
    let mut definition = fixture();
    let id = definition.graphs[0].data.nodes[0].id;
    definition.graphs[0].data.nodes[0] = NodeData::new(id, NodeTemplate::LibraryCall);
    definition.library_imports.clear();
    definition.validate(Default::default()).unwrap();
    let node = &definition.graphs[0].data.nodes[0];
    assert!(
        node_signature(&definition, definition.graphs[0].id, node, &[])
            .unwrap()
            .is_empty()
    );
    assert!(node_semantics(&definition, node).is_err());
    let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    property.function_id = "lerp".into();
    assert!(definition.validate(Default::default()).is_err());
}

#[test]
fn callable_effect_and_waiting_control_flow_pins_independently() {
    let mut definition = fixture();
    definition.library_imports[0].library.functions[0].call_kind = CallableKind::Task;
    refresh(&mut definition);
    definition.validate(Default::default()).unwrap();
    let node = &definition.graphs[0].data.nodes[0];
    let flows: Vec<_> = node
        .dynamic_pins
        .iter()
        .filter(|pin| pin.data_type == PinType::Flow)
        .map(|pin| pin.id.as_ref())
        .collect();
    assert_eq!(flows, ["exec", "completed"]);
    assert_eq!(
        node_semantics(&definition, node).unwrap(),
        NodeSemantics {
            has_external_effect: false,
            may_suspend: true
        }
    );
    let spec = &mut definition.library_imports[0].library.functions[0];
    spec.call_kind = CallableKind::Function;
    spec.effect = CallableEffect::Write;
    spec.determinism = CallableDeterminism::Unspecified;
    spec.capabilities = vec!["cell.bound_scalar.write".into()];
    refresh(&mut definition);
    definition.validate(Default::default()).unwrap();
    let node = &definition.graphs[0].data.nodes[0];
    assert_eq!(
        node.dynamic_pins
            .iter()
            .filter(|pin| pin.data_type == PinType::Flow)
            .map(|pin| pin.id.as_ref())
            .collect::<Vec<_>>(),
        ["exec", "then"]
    );
    assert_eq!(
        node_semantics(&definition, node).unwrap(),
        NodeSemantics {
            has_external_effect: true,
            may_suspend: false
        }
    );
    let spec = &mut definition.library_imports[0].library.functions[0];
    spec.effect = CallableEffect::Query;
    spec.query_epoch = QueryEpoch::HostEpoch;
    spec.capabilities = vec!["cell.bound_scalar.read".into()];
    refresh(&mut definition);
    definition.validate(Default::default()).unwrap();
    assert_eq!(definition.graphs[0].data.nodes[0].pin_count(), 4);
}

#[test]
fn input_and_parameter_overrides_use_correct_external_ids_and_constraints() {
    let mut definition = fixture();
    let namespace = definition.library_imports[0].library.namespace;
    definition.library_imports[0].library.functions[0]
        .parameters
        .push(CallableParameterSpec {
            key: "level".into(),
            name: "Level".into(),
            value_type: ScalarType::Integer,
            default: Some(ScalarValue::Integer(1)),
            constraints: ScalarConstraints::Integer {
                min: Some(0),
                max: Some(9),
            },
        });
    let input = derive_port_id(namespace, "lerp", CallablePortRole::Input, "a").unwrap();
    let parameter = derive_parameter_id(namespace, "lerp", "level").unwrap();
    let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    property
        .input_overrides
        .insert(input, ScalarValue::Number(4.0));
    property
        .parameter_overrides
        .insert(parameter, ScalarValue::Integer(6));
    definition.validate(Default::default()).unwrap();
    assert_eq!(
        definition.graphs[0].data.nodes[0].pins.len(),
        4,
        "parameters never become pin inventory"
    );
    let mut bad = definition.clone();
    let NodeProperty::LibraryCall(property) = &mut bad.graphs[0].data.nodes[0].property else {
        panic!()
    };
    property
        .parameter_overrides
        .insert(parameter, ScalarValue::Integer(10));
    assert!(bad.validate(Default::default()).is_err());
    let mut bad = definition.clone();
    let NodeProperty::LibraryCall(property) = &mut bad.graphs[0].data.nodes[0].property else {
        panic!()
    };
    property
        .input_overrides
        .insert(input, ScalarValue::Integer(4));
    assert!(bad.validate(Default::default()).is_err());
    let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    property.input_overrides.insert(
        derive_port_id(namespace, "lerp", CallablePortRole::Output, "result").unwrap(),
        ScalarValue::Number(1.0),
    );
    assert!(definition.validate(Default::default()).is_err());
}

#[test]
fn missing_import_wrong_identity_and_stale_pin_snapshots_are_rejected() {
    let mut definition = fixture();
    definition.library_imports.clear();
    assert!(definition.validate(Default::default()).is_err());
    let mut definition = fixture();
    definition.library_imports[0].callables[0]
        .identity
        .library
        .namespace = "667c8c84-f23e-4738-b8b1-6eb941ee9ae0".parse().unwrap();
    assert!(definition.validate(Default::default()).is_err());
    let mut definition = fixture();
    definition.library_imports[0].callables[0]
        .identity
        .contract_version = "2.0.0".into();
    assert!(definition.validate(Default::default()).is_err());
    let mut definition = fixture();
    definition.graphs[0].data.nodes[0].dynamic_pins[0].data_type = PinType::Integer;
    assert!(definition.validate(Default::default()).is_err());
    let mut definition = fixture();
    let duplicate = definition.library_imports[0].callables[0].clone();
    definition.library_imports[0].callables.push(duplicate);
    assert!(definition.validate(Default::default()).is_err());
}

#[test]
fn whole_definition_copy_remaps_owned_ids_and_preserves_external_contract_ids() {
    let mut definition = fixture();
    let namespace = definition.library_imports[0].library.namespace;
    let input = derive_port_id(namespace, "lerp", CallablePortRole::Input, "a").unwrap();
    let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
    else {
        panic!()
    };
    property
        .input_overrides
        .insert(input, ScalarValue::Number(2.0));
    let embedded: EmbeddedBehavior<(), ()> = EmbeddedBehavior {
        definition: definition.clone(),
        slot: BehaviorSlot::default(),
    };
    let copy_namespace: CellId = "c889a11c-c90c-4ab4-99ae-6d1984eb189f".parse().unwrap();
    let identities = BehaviorIdentityMap::for_namespace(copy_namespace, &definition).unwrap();
    let copied = identities.apply(&embedded).unwrap();
    assert_ne!(copied.definition.id, definition.id);
    assert_ne!(
        copied.definition.library_imports[0].id,
        definition.library_imports[0].id
    );
    assert_eq!(
        copied.definition.library_imports[0].library,
        definition.library_imports[0].library
    );
    assert_eq!(
        copied.definition.library_imports[0].callables,
        definition.library_imports[0].callables
    );
    let old = &definition.graphs[0].data.nodes[0];
    let new = &copied.definition.graphs[0].data.nodes[0];
    assert_ne!(old.id, new.id);
    assert_ne!(old.pins, new.pins);
    assert_eq!(old.dynamic_pins, new.dynamic_pins);
    let NodeProperty::LibraryCall(property) = &new.property else {
        panic!()
    };
    assert_eq!(
        property.import,
        Some(copied.definition.library_imports[0].id)
    );
    assert_eq!(property.input_overrides[&input], ScalarValue::Number(2.0));
    assert_eq!(
        identities.semantic_paths()[&format!(
            "behavior/{}/library_imports/{}",
            definition.id, definition.library_imports[0].id
        )],
        format!(
            "behavior/{}/library_imports/{}",
            copied.definition.id, copied.definition.library_imports[0].id
        )
    );
}

#[test]
fn library_imports_participate_in_global_identity_and_aggregate_budgets() {
    let mut definition = fixture();
    definition.library_imports[0].id = LibraryImportId::from_raw(*definition.graphs[0].id.as_raw());
    assert_eq!(
        definition.validate(Default::default()),
        Err(DefinitionError::DuplicateIdentity)
    );
    let definition = fixture();
    assert_eq!(
        definition.validate(DefinitionLimits {
            declarations: 1,
            ..Default::default()
        }),
        Err(DefinitionError::Budget)
    );
    assert_eq!(
        definition.validate(DefinitionLimits {
            ports: 7,
            ..Default::default()
        }),
        Err(DefinitionError::Budget)
    );
    let mut definition = fixture();
    definition.library_imports[0].library.description = "x".repeat(1024);
    assert_eq!(
        definition.validate(DefinitionLimits {
            text_bytes: 1023,
            ..Default::default()
        }),
        Err(DefinitionError::Budget)
    );
    let mut duplicate = fixture();
    let mut import = duplicate.library_imports[0].clone();
    import.id = LibraryImportId::from_raw("667c8c84-f23e-4738-b8b1-6eb941ee9ae0".parse().unwrap());
    duplicate.library_imports.push(import);
    assert!(duplicate.validate(Default::default()).is_err());
}

#[test]
fn imported_author_dtos_reject_array_unknown_fields_and_duplicate_override_keys() {
    assert!(serde_json::from_str::<LibraryCallProperty>(r#"[null,"",{},{}]"#).is_err());
    assert!(serde_json::from_str::<LibraryCallProperty>(r#"{"import":null,"function_id":"","input_overrides":{},"parameter_overrides":{},"unknown":0}"#).is_err());
    let definition = fixture();
    let NodeProperty::LibraryCall(property) = &definition.graphs[0].data.nodes[0].property else {
        panic!()
    };
    let mut property = property.clone();
    let input = derive_port_id(
        definition.library_imports[0].library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    property
        .input_overrides
        .insert(input, ScalarValue::Number(1.0));
    let raw = serde_json::to_string(&property).unwrap();
    let key = serde_json::to_string(&input).unwrap();
    let repeated=raw.replace(&format!("{key}:{{\"kind\":\"number\",\"value\":1.0}}"),&format!("{key}:{{\"kind\":\"number\",\"value\":1.0}},{key}:{{\"kind\":\"number\",\"value\":2.0}}"));
    assert_ne!(raw, repeated);
    assert!(serde_json::from_str::<LibraryCallProperty>(&repeated).is_err());
    let raw = serde_json::to_string(&definition.library_imports[0]).unwrap();
    let id = serde_json::to_string(&definition.library_imports[0].id).unwrap();
    assert!(
        serde_json::from_str::<LibraryImport>(&format!(
            "[{id},{},[]]",
            serde_json::to_string(&definition.library_imports[0].library).unwrap()
        ))
        .is_err()
    );
    assert!(serde_json::from_str::<LibraryImport>(&raw).is_ok());
}

#[test]
fn blueprint_library_current_schema_rejects_schema_two_and_utility_host_calls() {
    let definition = fixture();
    let mut document: BlueprintLibraryDocument<()> = BlueprintLibraryDocument::new(
        definition,
        LibraryRequirements {
            host_kind: LibraryHostKind::Utility,
            bindings: BTreeMap::new(),
        },
    );
    assert_eq!(document.schema_version, 1);
    document.validate(Default::default()).unwrap();
    document.schema_version = 2;
    assert!(document.validate(Default::default()).is_err());
    document.schema_version = 1;
    let spec = &mut document.definition.library_imports[0].library.functions[0];
    spec.effect = CallableEffect::Query;
    spec.query_epoch = QueryEpoch::HostEpoch;
    spec.determinism = CallableDeterminism::Unspecified;
    spec.capabilities = vec!["cell.bound_scalar.read".into()];
    refresh(&mut document.definition);
    assert!(document.validate(Default::default()).is_err());
    document.requirements.host_kind = LibraryHostKind::Ui;
    document.validate(Default::default()).unwrap();
}
