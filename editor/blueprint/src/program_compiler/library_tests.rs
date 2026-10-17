use super::*;
use blueprint_definition::function_library::*;
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};

pub(crate) fn fixture() -> (BlueprintDefinition, crate::LibraryCatalogEntry, NodeId) {
    let library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "test-frozen-release".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let entry = crate::LibraryCatalogEntry {
        package_source: None,
        library: Arc::new(library),
        reference,
    };
    let mut definition = BlueprintDefinition::new(SystemIdGenerator.generate());
    let graph = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Library".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let node =
        crate::function_library::create_call(&mut definition, graph, entry.clone(), [30., 40.])
            .unwrap();
    (definition, entry, node)
}

fn compile(
    definition: &BlueprintDefinition,
    catalog: &[crate::LibraryCatalogEntry],
) -> Result<CompiledProgram, ProgramCompileError> {
    let owner = SourceOwner {
        project: SystemIdGenerator.next_raw(),
        resource: SystemIdGenerator.next_raw(),
        definition: definition.id,
    };
    compile_definition(CompileDefinitionInput {
        owner,
        definition,
        library_catalog: catalog,
        source: blueprint::DefinitionSourceKey {
            definition: definition.id,
            resource: blueprint::FrozenResourceRef {
                project: owner.project,
                resource: owner.resource,
                kind: blueprint::ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: [1; 32],
                },
            },
        },
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Utility,
    })
}

#[test]
fn library_compile_preserves_sources_and_default_override_connection_precedence() {
    let (mut definition, entry, call_id) = fixture();
    let graph_id = definition.graphs[0].id;
    let a = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    let NodeProperty::LibraryCall(property) = &mut definition.graphs[0].data.nodes[0].property
    else {
        unreachable!()
    };
    property
        .input_overrides
        .insert(a, blueprint_definition::AuthorValue::Number(7.));
    let program = compile(&definition, &[entry.clone()]).unwrap();
    let graph = &program.graphs[&graph_id];
    let call_key = runtime_id(call_id);
    let call = &graph.nodes[&call_key];
    let (source, _) = &call.inputs[&a.to_string()];
    assert!(matches!(
        graph.nodes[source].kind,
        NodeKind::Const {
            value: Value::Float(7.)
        }
    ));
    assert_eq!(
        program.sources.debug_sources[&(graph_id, call_key.clone())],
        blueprint::DebugSourceKind::Authored
    );
    assert_eq!(
        program.sources.debug_sources[&(graph_id, source.clone())],
        blueprint::DebugSourceKind::GeneratedDefault
    );
    let location = &program.sources.pins[&(graph_id, call_key.clone(), a.to_string())];
    assert_eq!(location.node, Some(call_id));
    assert_eq!(location.port, Some(a));
    assert!(location.pin.is_some());
    blueprint::PreparedProgram::prepare(Arc::new(program)).unwrap();

    let constant = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Float);
    let constant_id = constant.id;
    let output = constant.pins[0];
    let input = definition.graphs[0].data.nodes[0].pins[0];
    definition.graphs[0].data.nodes.push(constant);
    definition.graphs[0].data.connections.push(ConnectionData {
        from_node: constant_id,
        from_pin: output,
        to_node: call_id,
        to_pin: input,
    });
    let program = compile(&definition, &[entry]).unwrap();
    assert_eq!(
        program.graphs[&graph_id].nodes[&call_key].inputs[&a.to_string()].0,
        runtime_id(constant_id)
    );
    assert!(
        !program.graphs[&graph_id]
            .nodes
            .contains_key(&format!("{call_key}_{a}_default"))
    );
}

#[test]
fn retained_contract_can_save_but_missing_changed_or_ambiguous_real_catalog_cannot_compile() {
    let (definition, entry, node) = fixture();
    let bytes = serde_json::to_vec(&definition).unwrap();
    let reopened: BlueprintDefinition = serde_json::from_slice(&bytes).unwrap();
    reopened.validate(Default::default()).unwrap();
    let missing = compile(&reopened, &[]).unwrap_err();
    assert_eq!(missing.node, Some(node));
    assert!(missing.message.contains("精确实现不可用"));
    assert!(
        compile(&reopened, &[entry.clone(), entry.clone()])
            .unwrap_err()
            .message
            .contains("ambiguous")
    );
    let mut changed = entry.clone();
    Arc::make_mut(&mut changed.library).functions[0].inputs[0].value_type = ScalarType::Integer;
    Arc::make_mut(&mut changed.library).functions[0].inputs[0].default =
        Some(blueprint_definition::AuthorValue::Integer(0));
    assert!(
        compile(&reopened, &[changed])
            .unwrap_err()
            .message
            .contains("重新绑定")
    );
    assert!(compile(&reopened, &[entry]).is_ok());
}

#[test]
fn library_integer_to_number_connection_requires_explicit_conversion() {
    let (mut definition, entry, call) = fixture();
    let integer = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Integer);
    let input = definition.graphs[0].data.nodes[0].pins[0];
    definition.graphs[0].data.connections.push(ConnectionData {
        from_node: integer.id,
        from_pin: integer.pins[0],
        to_node: call,
        to_pin: input,
    });
    definition.graphs[0].data.nodes.push(integer);
    let error = compile(&definition, &[entry]).unwrap_err();
    assert_eq!(error.node, Some(call));
    assert!(error.message.contains("精确类型"));
}

#[test]
fn library_semantic_gate_rejects_task_in_function_and_write_in_pure_function() {
    let (mut definition, _, node) = fixture();
    definition.interfaces.push(InterfaceDeclaration {
        id: SystemIdGenerator.generate(),
        name: "Caller".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![],
        graph: Some(definition.graphs[0].id),
        variable: None,
        event: None,
    });
    assert!(validate_sync_entries(&definition).is_ok());
    definition.library_imports[0].library.functions[0].call_kind = CallableKind::Task;
    let error = validate_sync_entries(&definition).unwrap_err();
    assert_eq!(error.node, Some(node));
    assert!(error.message.contains("cannot suspend"));
    definition.library_imports[0].library.functions[0].call_kind = CallableKind::Function;
    definition.library_imports[0].library.functions[0].effect = CallableEffect::Write;
    assert!(
        validate_sync_entries(&definition)
            .unwrap_err()
            .message
            .contains("external effects")
    );
    definition.interfaces[0].purity = FunctionPurity::Impure;
    assert!(validate_sync_entries(&definition).is_ok());
}

#[test]
fn wasm_resolution_requires_same_exact_author_package_source() {
    let (_, mut entry, _) = fixture();
    Arc::make_mut(&mut entry.library).functions[0].call_kind = CallableKind::Task;
    entry.reference.implementation = ImplementationRef::Wasm {
        package_digest: format!("sha256:{}", "b".repeat(64)),
        module_digest: format!("sha256:{}", "c".repeat(64)),
        entry_key: 1,
        abi_version: 1,
        profile: "cell.scalar.v1".into(),
    };
    let mut definition = BlueprintDefinition::new(SystemIdGenerator.generate());
    let graph = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Main".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let id = crate::function_library::create_call(&mut definition, graph, entry.clone(), [1., 2.])
        .unwrap();
    let node = definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap()
        .clone();
    definition.validate(Default::default()).unwrap();
    assert!(
        crate::function_library::resolve_call(
            &definition,
            &node,
            &[entry.clone()],
            &BTreeMap::new()
        )
        .unwrap_err()
        .contains("尚未绑定")
    );
    let source = blueprint_definition::LibraryPackageSource {
        project: SystemIdGenerator.next_raw(),
        asset: SystemIdGenerator.next_raw(),
        revision: SystemIdGenerator.next_raw(),
    };
    definition.library_imports[0].package_source = Some(source);
    entry.package_source = Some(source);
    assert!(
        crate::function_library::resolve_call(
            &definition,
            &node,
            &[entry.clone()],
            &BTreeMap::new()
        )
        .is_ok()
    );
    let payload =
        crate::fragment::copy_blueprint_fragment_for_definition(&definition, graph, &[id]).unwrap();
    let same_project = crate::fragment::package_context_payload(
        &payload,
        Some(db::ProjectId::from_raw(source.project)),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&same_project).unwrap()["library_imports"][0]["package_source"],
        serde_json::to_value(source).unwrap()
    );
    let foreign =
        crate::fragment::package_context_payload(&payload, Some(SystemIdGenerator.generate()))
            .unwrap();
    let foreign: serde_json::Value = serde_json::from_str(&foreign).unwrap();
    assert!(foreign["library_imports"][0]["package_source"].is_null());
    assert_eq!(
        foreign["nodes"],
        serde_json::from_str::<serde_json::Value>(&payload).unwrap()["nodes"]
    );
    entry.package_source.as_mut().unwrap().revision = SystemIdGenerator.next_raw();
    assert!(
        crate::function_library::resolve_call(&definition, &node, &[entry], &BTreeMap::new())
            .is_err()
    );
}
