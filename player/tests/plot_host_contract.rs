#![cfg(feature = "functions")]
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_player::functions::builtin::plot_types;

fn author() -> BlueprintDefinition {
    let mut definition = BlueprintDefinition::new(SystemIdGenerator.generate());
    let mut host = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::HostCommand);
    host.property = NodeProperty::HostCall(HostCallProperty {
        operation: Some(HostOperation::UiPlotSetAnnotations),
        ..Default::default()
    });
    definition.graphs.push(GraphDefinition {
        id: SystemIdGenerator.generate(),
        name: "Plot host contract".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![host],
            connections: vec![],
            presentation: Default::default(),
        },
    });
    definition
}
#[test]
fn actual_sdk_nominal_types_and_core_host_snapshot_contract_match() {
    let spec = plot_types::registered().spec();
    assert_eq!(spec.id, blueprint::plot_protocol::LIBRARY_ID);
    assert_eq!(spec.types.len(), 3);
    assert_eq!(
        cell_blueprint_function::library_type_contract_digest(spec).unwrap(),
        blueprint::plot_protocol::TYPE_DIGEST
    );
    let snapshot = blueprint::plot_protocol::type_key("annotations").unwrap();
    assert_eq!(
        snapshot.id.to_string(),
        "bptype:96db5a57-7f60-5237-bf91-c3d3d88063f6"
    );
    assert!(spec.types.iter().any(|t| t.id == snapshot.id));
    let stock = blueprint::builtin_operation_specs();
    let annotations = stock
        .iter()
        .find(|s| s.operation == HostOperation::UiPlotSetAnnotations)
        .unwrap();
    assert!(
        annotations
            .inputs
            .iter()
            .any(|p| p.ty == blueprint::plot_protocol::annotation_snapshot_type())
    );
}
#[test]
fn author_nominal_host_requires_an_exact_library_import_and_rejects_wrong_identity_or_digest() {
    let stock = blueprint::builtin_operation_specs();
    let mut definition = author();
    assert!(blueprint_compiler::host_signatures_for_definition(&definition, &stock).is_err());
    let import = LibraryImport {
        id: SystemIdGenerator.generate(),
        reference_owner: None,
        library: plot_types::registered().spec().clone(),
        callables: vec![],
        package_source: None,
    };
    definition.library_imports.push(import);
    assert!(blueprint_compiler::host_signatures_for_definition(&definition, &stock).is_ok());
    let exact = definition.clone();
    definition.library_imports[0].library.id = "org.cell.foreign".into();
    assert!(blueprint_compiler::host_signatures_for_definition(&definition, &stock).is_err());
    definition = exact;
    definition.library_imports[0].library.types[0]
        .name
        .push_str(" changed");
    assert!(blueprint_compiler::host_signatures_for_definition(&definition, &stock).is_err());
}

#[test]
fn typed_host_author_signature_compiles_and_release_codec_retains_exact_nominal_source() {
    use blueprint::{DefinitionSourceKey, FrozenResourceRef, ResourceVersion, SourceOwner};
    use std::collections::BTreeMap;
    let mut definition = author();
    definition.library_imports.push(LibraryImport {
        id: SystemIdGenerator.generate(),
        reference_owner: None,
        library: plot_types::registered().spec().clone(),
        callables: cell_player::functions::builtin::catalog()
            .iter()
            .filter(|entry| entry.library.id == "org.cell.plot")
            .map(|entry| entry.reference.clone())
            .collect(),
        package_source: None,
    });
    let stock = blueprint::builtin_operation_specs();
    let signatures =
        blueprint_compiler::host_signatures_for_definition(&definition, &stock).unwrap();
    let graph = definition.graphs[0].id;
    let function = SystemIdGenerator.generate();
    let target_port = SystemIdGenerator.generate();
    let items_port = SystemIdGenerator.generate();
    let revision_port = SystemIdGenerator.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: function,
        name: "Apply Plot annotations".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![
            PortDeclaration {
                id: revision_port,
                name: "expected_parameter_revision".into(),
                data_type: PinType::Integer,
            },
            PortDeclaration {
                id: target_port,
                name: "target".into(),
                data_type: PinType::Handle,
            },
            PortDeclaration {
                id: items_port,
                name: "items".into(),
                data_type: PinType::LibraryType {
                    import: definition.library_imports[0].id,
                    type_id: blueprint::plot_protocol::type_key("annotations")
                        .unwrap()
                        .id,
                },
            },
        ],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let mut host = definition.graphs[0].data.nodes[0].clone();
    host.dynamic_pins = node_signature(&definition, graph, &host, &signatures).unwrap();
    let namespace = cell_id::NamespacedIdGenerator::new(*host.id.as_raw());
    host.pins = host
        .dynamic_pins
        .iter()
        .map(|p| namespace.derive(format!("pin/{}", p.id)))
        .collect();
    let mut entry = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::FunctionEntry);
    entry.property = NodeProperty::Export(Some(function));
    let mut ret = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Return);
    ret.property = NodeProperty::Export(Some(function));
    for node in [&mut entry, &mut ret] {
        node.dynamic_pins = node_signature(&definition, graph, node, &signatures).unwrap();
        let namespace = cell_id::NamespacedIdGenerator::new(*node.id.as_raw());
        node.pins = node
            .dynamic_pins
            .iter()
            .map(|p| namespace.derive(format!("pin/{}", p.id)))
            .collect();
    }
    let port_pin = |node: &NodeData, port| {
        node.pins[node
            .dynamic_pins
            .iter()
            .position(|p| p.port == Some(port))
            .unwrap()]
    };
    let named_pin = |node: &NodeData, key: &str| {
        node.pins[node.dynamic_pins.iter().position(|p| p.id == key).unwrap()]
    };
    definition.graphs[0].data.connections = vec![
        ConnectionData {
            from_node: entry.id,
            from_pin: port_pin(&entry, revision_port),
            to_node: host.id,
            to_pin: named_pin(&host, "expected_parameter_revision"),
        },
        ConnectionData {
            from_node: entry.id,
            from_pin: named_pin(&entry, "then"),
            to_node: host.id,
            to_pin: named_pin(&host, "exec"),
        },
        ConnectionData {
            from_node: entry.id,
            from_pin: port_pin(&entry, target_port),
            to_node: host.id,
            to_pin: named_pin(&host, "target"),
        },
        ConnectionData {
            from_node: entry.id,
            from_pin: port_pin(&entry, items_port),
            to_node: host.id,
            to_pin: named_pin(&host, "items"),
        },
        ConnectionData {
            from_node: host.id,
            from_pin: named_pin(&host, "then"),
            to_node: ret.id,
            to_pin: named_pin(&ret, "exec"),
        },
    ];
    definition.graphs[0].data.nodes = vec![entry, host, ret];
    let before = serde_json::to_vec(&definition).unwrap();
    let owner = SourceOwner {
        project: SystemIdGenerator
            .generate::<blueprint::OwnerId>()
            .into_raw(),
        resource: SystemIdGenerator
            .generate::<blueprint::OwnerId>()
            .into_raw(),
        definition: definition.id,
    };
    let source = DefinitionSourceKey {
        definition: definition.id,
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: blueprint::ResourceKind::BlueprintLibrary,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator
                    .generate::<blueprint::OwnerId>()
                    .into_raw(),
            },
        },
    };
    let catalog = cell_player::functions::builtin::catalog();
    let program =
        blueprint_compiler::compile_definition(blueprint_compiler::CompileDefinitionInput {
            owner,
            source,
            definition: &definition,
            required_bindings: &BTreeMap::new(),
            host_specs: &stock,
            library_catalog: catalog,
            imports: &BTreeMap::new(),
            module: blueprint_compiler::CompileModuleKind::Utility,
        })
        .unwrap();
    assert_eq!(serde_json::to_vec(&definition).unwrap(), before);
    let expected = stock
        .iter()
        .find(|s| s.operation == HostOperation::UiPlotSetAnnotations)
        .unwrap();
    assert_eq!(program.required_specs, vec![expected.clone()]);
    let bytes = blueprint_program_codec::encode_program(
        &program,
        blueprint_program_codec::ProgramEncodeContext {
            library_catalog: catalog,
        },
        Default::default(),
    )
    .unwrap();
    let decoded = blueprint_program_codec::decode_program(&bytes, Default::default()).unwrap();
    assert_eq!(decoded.required_specs, program.required_specs);
    assert_eq!(decoded.library_type_sources, program.library_type_sources);
    assert_eq!(
        blueprint_program_codec::encode_program(
            &decoded,
            blueprint_program_codec::ProgramEncodeContext {
                library_catalog: catalog
            },
            Default::default()
        )
        .unwrap(),
        bytes
    );
}
