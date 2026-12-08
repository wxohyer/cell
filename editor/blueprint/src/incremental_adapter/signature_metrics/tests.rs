//! 签名度量与缓存记账单元测试。

use super::*;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn base(definition: BlueprintDefinition) -> Arc<Base> {
    let mut ids = SequenceIdGenerator::new(95_200_000);
    Arc::new(Base {
        asset: ids.generate(),
        document: Document::Definition(definition),
        original: super::super::OriginalBytes::Owned(Vec::new()),
        locations: BTreeMap::new(),
        initial_nodes: NodeTables::default(),
        initial_wires: None,
        required_enabled: BTreeSet::new(),
        references: Vec::new(),
        registry: Arc::new(BlueprintNodeRegistry::new()),
        environment: None,
        retained_native: 0,
        author_document_native: 0,
        create_profiles: node_budget::CreateProfiles::default(),
    })
}
fn fixture() -> (Arc<Base>, GraphId, NodeData) {
    let mut ids = SequenceIdGenerator::new(95_100_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let node = NodeData::new(ids.generate(), NodeTemplate::FormatText);
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: Vec::new(),
        data: GraphData::default(),
    });
    definition.graphs[0].data.push_node(node.clone(), [0., 0.]);
    (base(definition), graph, node)
}
fn build_cache(base: Arc<Base>) -> Arc<SignatureMetrics> {
    let hosts = ResolvedHostSignatures::from_prepared_catalog(
        base.clone(),
        blueprint::host_catalog::HostCatalogIdentity {
            namespace: "org.qa.signature-cache",
            generation: 8,
            schema: 1,
            rules: 1,
        },
        Arc::from(Vec::<blueprint::HostOperationSpec>::new()),
        Vec::new(),
        &mut |_| Ok(()),
    )
    .unwrap();
    SignatureMetrics::cold_from_base(base, hosts, &mut |_| Ok(())).unwrap()
}
fn assert_shape(cache: &SignatureMetrics, graph: GraphId, node: &NodeData) {
    let recipe = cache.recipe(graph, node.into()).unwrap();
    let pins = recipe.emit().unwrap();
    let shape = cache.shape(graph, node.into()).unwrap();
    assert_eq!(shape.pins, pins.len() as u64);
    assert_eq!(
        shape.id_bytes,
        pins.iter().map(|p| p.id.len() as u64).sum::<u64>()
    );
    assert_eq!(
        shape.label_bytes,
        pins.iter().map(|p| p.label.len() as u64).sum::<u64>()
    );
    assert_eq!(
        pins,
        blueprint_definition::node_pin_layout_recipe(
            cache.base.definition(),
            graph,
            node.into(),
            cache.hosts.as_ref()
        )
        .unwrap()
        .emit()
        .unwrap()
    );
}
#[test]
fn measured_ranges_cover_all_request_counts_without_business_budget_table() {
    let (base, graph, mut node) = fixture();
    let cache = build_cache(base);
    for count in 1..=8 {
        node.format_text_arguments = count;
        assert_shape(&cache, graph, &node);
    }
}
#[test]
fn cache_keeps_source_alive_without_a_base_cycle_and_rejects_other_host_root() {
    let (base, _, _) = fixture();
    let weak = Arc::downgrade(&base);
    let cache = build_cache(base.clone());
    drop(base);
    assert!(weak.upgrade().is_some());
    let (other, _, _) = fixture();
    assert!(!cache.matches_base(&other));
    assert!(
        SignatureMetrics::cold_from_base(other, cache.hosts.clone(), &mut |_| Ok(())).is_err()
    );
    drop(cache);
    assert!(weak.upgrade().is_none());
}
#[test]
fn failed_existing_preparation_reservation_stops_before_building_a_cache() {
    let (base, _, _) = fixture();
    let hosts = ResolvedHostSignatures::from_prepared_catalog(
        base.clone(),
        blueprint::host_catalog::HostCatalogIdentity {
            namespace: "org.qa.signature-cache",
            generation: 9,
            schema: 1,
            rules: 1,
        },
        Arc::from(Vec::<blueprint::HostOperationSpec>::new()),
        Vec::new(),
        &mut |_| Ok(()),
    )
    .unwrap();
    let mut calls = 0;
    let error = SignatureMetrics::cold_from_base(base, hosts, &mut |_| {
        calls += 1;
        Err(super::super::invalid(
            "original preparation budget rejected",
        ))
    });
    assert!(error.is_err());
    assert_eq!(calls, 1);
}
#[test]
fn entry_compatibility_and_first_parameter_order_come_from_actual_declarations() {
    let (old, graph, _) = fixture();
    let mut definition = old.document.definition().clone();
    let mut ids = SequenceIdGenerator::new(95_300_000);
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let event = ids.generate();
    let port = ids.generate();
    definition.graphs[0]
        .data
        .push_node(begin.clone(), [300., 0.]);
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: Some(begin.id),
        id: event,
        name: "Begin".into(),
        parameters: vec![PortDeclaration {
            id: port,
            name: "value".into(),
            data_type: PinType::Number,
        }],
    });
    let mut parameter = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
    parameter.property = NodeProperty::Parameter(Some(port));
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry: begin.id,
        target: None,
        host_event: "test.begin".into(),
    });
    let cache = build_cache(base(definition.clone()));
    assert_shape(&cache, graph, &begin);
    assert_shape(&cache, graph, &parameter);
    let mut incompatible = definition.events[0].clone();
    incompatible.id = ids.generate();
    incompatible.parameters[0].name = "different contract".into();
    definition.events.push(incompatible);
    let cache = build_cache(base(definition));
    assert!(cache.recipe(graph, (&begin).into()).is_err());
}
#[test]
fn current_entry_lookup_restores_cold_deleted_parameter_source_without_rebuilding_cache() {
    let (old, graph, _) = fixture();
    let mut definition = old.document.definition().clone();
    let mut ids = SequenceIdGenerator::new(95_310_000);
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let event = ids.generate();
    let port = ids.generate();
    // This is the canonical after-delete shape: declaration retained, both
    // old entry and handler removed. The cold cache must not invent membership.
    definition.events.push(EventDeclaration {
        host_event: Some("test.parameterized".into()),
        entry: None,
        id: event,
        name: "Parameterized".into(),
        parameters: vec![PortDeclaration {
            id: port,
            name: "value".into(),
            data_type: PinType::Number,
        }],
    });
    let cache = build_cache(base(definition));
    assert!(cache.entry_parameters(graph, begin.id).unwrap().is_none());
    let lookup = cache
        .with_current_entry_events(graph, begin.id, [event].into_iter())
        .unwrap();
    let pins = lookup
        .recipe(graph, (&begin).into())
        .unwrap()
        .emit()
        .unwrap();
    assert_eq!(pins.len(), 2);
    assert_eq!(pins[1].port, Some(port));
    assert_eq!(pins[1].data_type, PinType::Number);
    assert!(lookup.validate_node_signature(graph, &begin).is_err());
    let mut restored = begin.clone();
    restored.dynamic_pins = pins.clone();
    restored.pins.push(ids.generate());
    assert!(lookup.validate_node_signature(graph, &restored).is_ok());
    assert_eq!(lookup.shape(graph, (&begin).into()).unwrap().pins, 2);
    assert!(std::ptr::eq(
        lookup
            .entry_parameters(graph, begin.id)
            .unwrap()
            .unwrap()
            .as_ptr(),
        cache.event(event).unwrap().parameters.as_ptr(),
    ));
    assert!(
        cache.entry_parameters(graph, begin.id).unwrap().is_none(),
        "the temporary lookup must not mutate the cold cache"
    );
    let other = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    assert!(lookup.recipe(graph, (&other).into()).is_err());
}
#[test]
fn current_entry_lookup_rejects_missing_and_incompatible_current_event_contracts() {
    let (old, graph, _) = fixture();
    let mut definition = old.document.definition().clone();
    let mut ids = SequenceIdGenerator::new(95_320_000);
    let node = ids.generate();
    let first = ids.generate();
    let second = ids.generate();
    let port = ids.generate();
    for (id, ty) in [(first, PinType::Number), (second, PinType::String)] {
        definition.events.push(EventDeclaration {
            host_event: None,
            entry: None,
            id,
            name: id.to_string(),
            parameters: vec![PortDeclaration {
                id: port,
                name: "value".into(),
                data_type: ty,
            }],
        });
    }
    let cache = build_cache(base(definition));
    assert!(
        cache
            .with_current_entry_events(graph, node, [ids.generate()].into_iter())
            .is_err()
    );
    assert!(
        cache
            .with_current_entry_events(graph, node, [first, second].into_iter())
            .is_err()
    );
}
#[test]
fn current_parameter_lookup_compares_only_the_selected_symbol_across_affected_events() {
    let (old, graph, _) = fixture();
    let mut definition = old.document.definition().clone();
    let mut ids = SequenceIdGenerator::new(95_330_000);
    let mut parameter_node = NodeData::new(ids.generate(), NodeTemplate::EventParameter);
    let selected = ids.generate();
    parameter_node.property = NodeProperty::Parameter(Some(selected));
    let first = ids.generate();
    let second = ids.generate();
    let conflicting = ids.generate();
    for (id, ty, extra) in [
        (first, PinType::Number, false),
        (second, PinType::Number, true),
        (conflicting, PinType::String, false),
    ] {
        let mut parameters = vec![PortDeclaration {
            id: selected,
            name: "value".into(),
            data_type: ty,
        }];
        if extra {
            parameters.push(PortDeclaration {
                id: ids.generate(),
                name: "unrelated".into(),
                data_type: PinType::Boolean,
            });
        }
        definition.events.push(EventDeclaration {
            host_event: None,
            entry: None,
            id,
            name: id.to_string(),
            parameters,
        });
    }
    let cache = build_cache(base(definition));
    assert!(cache.parameter(graph, selected).is_none());
    assert!(
        cache
            .with_current_entry_events(graph, parameter_node.id, [first, second].into_iter())
            .is_err()
    );
    let lookup = cache
        .with_current_parameter_events(
            graph,
            parameter_node.id,
            selected,
            [first, second].into_iter(),
        )
        .unwrap();
    let pins = lookup
        .recipe(graph, (&parameter_node).into())
        .unwrap()
        .emit()
        .unwrap();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].port, Some(selected));
    assert_eq!(pins[0].data_type, PinType::Number);
    assert!(
        cache
            .with_current_parameter_events(
                graph,
                parameter_node.id,
                selected,
                [first, conflicting].into_iter(),
            )
            .is_err()
    );
}
#[test]
fn callable_and_struct_sources_use_resolved_declarations_with_exact_pin_order() {
    use blueprint_definition::function_library::*;
    let (old, graph, _) = fixture();
    let mut definition = old.document.definition().clone();
    let mut ids = SequenceIdGenerator::new(95_400_000);
    let library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let import = ids.generate();
    let function_id = library.functions[0].id.clone();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: function_id.clone(),
            contract_version: library.functions[0].version.clone(),
            contract_digest: format!("sha256:{}", "b".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "source-cache-test".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    definition.library_imports.push(LibraryImport {
        reference_owner: None,
        id: import,
        library,
        callables: vec![reference],
        package_source: None,
    });
    let mut callable = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
    callable.property = NodeProperty::LibraryCall(LibraryCallProperty {
        import: Some(import),
        function_id,
        ..Default::default()
    });
    let ty = ids.generate();
    definition.types.push(TypeDeclaration {
        id: ty,
        name: "Pair".into(),
        body: TypeDeclarationKind::Struct {
            fields: vec![
                StructFieldDeclaration {
                    id: ids.generate(),
                    name: "First".into(),
                    data_type: PinType::Number,
                    numeric: None,
                },
                StructFieldDeclaration {
                    id: ids.generate(),
                    name: "Second".into(),
                    data_type: PinType::Integer,
                    numeric: None,
                },
            ],
        },
    });
    let mut structure = NodeData::new(ids.generate(), NodeTemplate::StructMake);
    structure.property = NodeProperty::Collection(CollectionProperty {
        ty: Some(PinType::NamedType(ty)),
        field: None,
        variant: None,
        body: None,
        count: 0,
    });
    let cache = build_cache(base(definition));
    assert_shape(&cache, graph, &callable);
    assert_shape(&cache, graph, &structure);
}
#[test]
fn changed_actual_host_catalog_uses_cached_exact_signature_data() {
    let (base, graph, _) = fixture();
    let operation = blueprint_definition::HostOperation::UiGetText;
    let mut ids = SequenceIdGenerator::new(95_500_000);
    let mut node = NodeData::new(ids.generate(), NodeTemplate::HostQuery);
    node.property = NodeProperty::HostCall(HostCallProperty {
        operation: Some(operation),
        version: 19,
    });
    for outputs in [1, 5] {
        let specs: Arc<[blueprint::HostOperationSpec]> =
            Arc::from(vec![blueprint::HostOperationSpec {
                operation,
                version: 19,
                kind: operation.kind(),
                inputs: vec![blueprint::HostParameter {
                    name: "custom_receiver".into(),
                    ty: blueprint::ValueType::Handle,
                    object_kind: None,
                }],
                outputs: (0..outputs)
                    .map(|i| blueprint::HostParameter {
                        name: format!("custom_output_{i}"),
                        ty: blueprint::ValueType::Float,
                        object_kind: None,
                    })
                    .collect(),
            }]);
        let signatures = crate::program_compiler::host_signatures_for_definition(
            base.document.definition(),
            &specs,
        )
        .unwrap();
        let hosts = ResolvedHostSignatures::from_prepared_catalog(
            base.clone(),
            blueprint::host_catalog::HostCatalogIdentity {
                namespace: "org.qa.variable-host-catalog",
                generation: outputs,
                schema: 1,
                rules: 2,
            },
            specs,
            signatures,
            &mut |_| Ok(()),
        )
        .unwrap();
        let cache =
            SignatureMetrics::cold_from_base(base.clone(), hosts, &mut |_| Ok(())).unwrap();
        assert_shape(&cache, graph, &node);
        assert_eq!(
            cache.shape(graph, (&node).into()).unwrap().pins,
            1 + outputs
        );
    }
}
