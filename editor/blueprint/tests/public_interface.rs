#[path = "support/current.rs"]
mod current;
use blueprint::{
    CompiledBindingRequirement, CompiledPublicSignature, FrozenResourceRef, ResourceKind,
    ResourceVersion, SourceOwner,
};
use blueprint_editor::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use current::*;
use std::collections::BTreeMap;

fn fixture() -> (
    BlueprintDefinition,
    BlueprintDefinition,
    FrozenResourceRef,
    BTreeMap<ImportId, CompiledPublicSignature>,
    BindingId,
    ImportId,
) {
    let mut ids = SequenceIdGenerator::new(7_000_000);
    let project = ids.next_raw();
    let asset = ids.next_raw();
    let mut target = BlueprintDefinition::new(ids.generate());
    let variable = ids.generate();
    target.variables.push(VariableDeclaration {
        id: variable,
        name: "phase".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    let export = ids.generate();
    target.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Phase".into(),
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Number,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let qualified = QualifiedInterface {
        project,
        owner_asset: asset,
        definition: target.id,
        export,
    };
    let signature = public_interface_signature(&target, qualified).unwrap();
    let resource = FrozenResourceRef {
        project,
        resource: asset,
        kind: ResourceKind::Prefab,
        version: ResourceVersion::Author {
            project_revision: 1,
            document_revision: 2,
            fingerprint: [4; 32],
        },
    };
    let mut caller = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let entry = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    caller.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "main".into(),
        data: GraphData {
            presentation: Default::default(),
            nodes: vec![entry],
            connections: vec![],
        },
    });
    let binding = ids.generate();
    caller.bindings.push(BindingDeclaration {
        id: binding,
        name: "Engine".into(),
        kind: BindingKind::Resource,
    });
    let import = ids.generate();
    caller.imports.push(InterfaceImport {
        id: import,
        name: "Engine Phase".into(),
        binding,
        signature,
    });
    let target_source = blueprint::DefinitionSourceKey {
        resource,
        definition: target.id,
    };
    let target_program = compile_definition(CompileDefinitionInput {
        library_catalog: &[],
        owner: SourceOwner {
            project,
            resource: asset,
            definition: target.id,
        },
        source: target_source,
        definition: &target,
        required_bindings: &BTreeMap::new(),
        imports: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Prefab,
    })
    .unwrap();
    let imports = BTreeMap::from([(import, target_program.public_signatures[&export].clone())]);
    (target, caller, resource, imports, binding, import)
}
#[test]
fn public_import_compilation_requires_typed_contract_and_full_port_source_identity() {
    let (_, mut caller, resource, imports, binding, import) = fixture();
    let graph = caller.graphs[0].id;
    let mut ids = SequenceIdGenerator::new(7_100_000);
    let node = ids.generate();
    caller.graphs[0]
        .data
        .nodes
        .push(NodeData::new(node, NodeTemplate::GetPublicProperty));
    author_signature::configure_node(
        &mut caller,
        graph,
        node,
        NodeProperty::PublicInterface(PublicInterfaceProperty {
            import: Some(import),
            event: None,
        }),
        &[],
    )
    .unwrap();
    let self_node = NodeData::new(ids.generate(), NodeTemplate::SelfValue);
    let self_id = self_node.id;
    let self_pin = self_node.pins[0];
    let target_pin = caller.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap()
        .pins[0];
    caller.graphs[0].data.nodes.push(self_node);
    caller.graphs[0].data.connections.push(ConnectionData {
        from_node: self_id,
        from_pin: self_pin,
        to_node: node,
        to_pin: target_pin,
    });
    let required = BTreeMap::from([(
        binding,
        CompiledBindingRequirement::Resource {
            resource_kind: resource.kind,
        },
    )]);
    let owner = SourceOwner {
        project: resource.project,
        resource: cell_id::CellId::from_bytes([9; 16]).unwrap(),
        definition: caller.id,
    };
    let compile = |imports: &BTreeMap<ImportId, CompiledPublicSignature>| {
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner,
            source: fixture_source(owner),
            definition: &caller,
            required_bindings: &required,
            imports,
            host_specs: &[],
            module: CompileModuleKind::Blueprint { main_graph: graph },
        })
    };
    assert!(compile(&BTreeMap::new()).is_err());
    let compiled = compile(&imports).unwrap();
    assert_eq!(
        compiled.import_signatures[&import]
            .definition_source
            .resource,
        resource
    );
    assert_eq!(compiled.import_templates[&import].binding, binding);
    assert!(
        compiled.imports.is_empty(),
        "compiled code must not retain a concrete endpoint"
    );
    assert_eq!(compiled.sources.public_ports.len(), 1);
    let (q, p) = compiled.sources.public_ports.values().next().unwrap();
    assert_eq!(*q, caller.imports[0].signature.qualified);
    assert_eq!(*p, caller.imports[0].signature.outputs[0].id);
    let mut mismatched = imports.clone();
    mismatched.get_mut(&import).unwrap().declaration.outputs[0].id = ids.generate();
    assert!(compile(&mismatched).is_err());
}
#[test]
fn public_signature_semantic_roundtrip_strict_fields_and_private_ports() {
    let (_, caller, _, _, _, _) = fixture();
    let signature = &caller.imports[0].signature;
    let value = public_interface::signature_value(signature);
    assert_eq!(
        public_interface::parse_signature_value(&value).unwrap(),
        *signature
    );
    let mut forged = value.clone();
    if let cell_semantics::SemanticValue::Object(ref mut o) = forged {
        o.insert(
            "behavior.script".parse().unwrap(),
            cell_semantics::SemanticValue::Text("no".into()),
        );
    }
    assert!(public_interface::parse_signature_value(&forged).is_err());
    for ty in [
        PinType::Object,
        PinType::Any,
        PinType::Resource,
        PinType::Flow,
    ] {
        let mut bad = signature.clone();
        bad.outputs[0].data_type = ty;
        assert!(bad.validate().is_err());
    }

    let json = serde_json::to_value(&caller).unwrap();
    let mut unknown = json;
    unknown["imports"][0]["runtimeHandle"] = serde_json::json!(1);
    assert!(serde_json::from_value::<BlueprintDefinition>(unknown).is_err());
}
#[test]
fn copied_foreign_ports_match_copied_export_and_nodes_keep_their_own_persistent_pins() {
    let (target, mut caller, _, _, binding, import) = fixture();
    let mut ids = SequenceIdGenerator::new(7_200_000);
    let graph = caller.graphs[0].id;
    let node = ids.generate();
    caller.graphs[0]
        .data
        .nodes
        .push(NodeData::new(node, NodeTemplate::GetPublicProperty));
    author_signature::configure_node(
        &mut caller,
        graph,
        node,
        NodeProperty::PublicInterface(PublicInterfaceProperty {
            import: Some(import),
            event: None,
        }),
        &[],
    )
    .unwrap();
    let target_asset = db::AssetId::from_raw(caller.imports[0].signature.qualified.owner_asset);
    let destination: db::AssetId = ids.generate();
    let destination_caller: db::AssetId = ids.generate();
    let project: db::ProjectId = ids.generate();
    let body: EmbeddedBehavior<cell_project::ProjectDomainAssetReference, NoLocalTarget> =
        EmbeddedBehavior {
            definition: caller.clone(),
            slot: BehaviorSlot {
                resources: [(
                    binding,
                    cell_project::ProjectDomainAssetReference {
                        asset: target_asset,
                        expected_kind: Some(db::AssetKind::Prefab),
                        pinned_revision: None,
                    },
                )]
                .into(),
                ..Default::default()
            },
        };
    let map = BehaviorIdentityMap::for_namespace(destination_caller.into_raw(), &caller).unwrap();
    let mut copied = map.apply(&body).unwrap();
    let identities = cell_project::ProjectDocumentIdentityMap {
        destination_project: Some(project),
        assets: [(target_asset, destination)].into(),
        revisions: BTreeMap::new(),
    };
    public_interface::remap_interface_imports(&mut copied.definition, &identities).unwrap();
    let target_map = BehaviorIdentityMap::for_namespace(destination.into_raw(), &target).unwrap();
    let signature = &copied.definition.imports[0].signature;
    assert_eq!(
        signature.qualified.definition,
        target_map.definitions[&target.id]
    );
    assert_eq!(
        signature.qualified.export,
        target_map.exports[&target.interfaces[0].id]
    );
    assert_eq!(
        signature.outputs[0].id,
        target_map.ports[&target.interfaces[0].outputs[0].id]
    );
    assert_eq!(signature.qualified.project, project.into_raw());
    let copied_node = copied.definition.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == map.nodes[&node])
        .unwrap();
    assert_eq!(
        copied_node.pin(1).unwrap().port,
        Some(signature.outputs[0].id)
    );
    assert_eq!(
        copied_node.pins,
        caller.graphs[0].data.nodes[1]
            .pins
            .iter()
            .map(|id| map.pins[id])
            .collect::<Vec<_>>()
    );
    let external = cell_project::ProjectDocumentIdentityMap {
        destination_project: Some(project),
        assets: BTreeMap::new(),
        revisions: BTreeMap::new(),
    };
    assert!(public_interface::remap_interface_imports(&mut caller, &external).is_err());
}

#[test]
fn import_recreation_never_reuses_identity_and_refresh_rebinds_all_unconnected_users_atomically() {
    use blueprint_editor::behavior::*;
    use cell_semantics::*;
    struct Host;
    impl BehaviorHost<cell_project::ProjectDomainAssetReference, NoLocalTarget> for Host {
        fn local_from_reference(
            &self,
            _: &SemanticRef,
        ) -> Result<NoLocalTarget, cell_project::ProjectCommandError> {
            unreachable!()
        }
        fn event_schema(
            &self,
            _: &str,
            _: Option<&NoLocalTarget>,
        ) -> Result<Vec<EventParameterSpec>, cell_project::ProjectCommandError> {
            unreachable!()
        }
        fn resource_from_value(
            &self,
            v: &SemanticValue,
        ) -> Result<cell_project::ProjectDomainAssetReference, cell_project::ProjectCommandError>
        {
            parse_resource_reference(v)
        }
        fn validate_resource(
            &self,
            _: &cell_project::ProjectDomainAssetReference,
        ) -> Result<(), cell_project::ProjectCommandError> {
            Ok(())
        }
        fn validate_local(
            &self,
            t: &NoLocalTarget,
        ) -> Result<(), cell_project::ProjectCommandError> {
            match *t {}
        }
    }
    let (_, mut definition, resource, _, binding, import) = fixture();
    let mut ids = SequenceIdGenerator::new(8_800_000);
    let document = ids.next_raw();
    let graph = definition.graphs[0].id;
    for _ in 0..2 {
        let node = ids.generate();
        definition.graphs[0]
            .data
            .nodes
            .push(NodeData::new(node, NodeTemplate::GetPublicProperty));
        author_signature::configure_node(
            &mut definition,
            graph,
            node,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(import),
                event: None,
            }),
            &[],
        )
        .unwrap();
    }
    let mut body = EmbeddedBehavior {
        definition,
        slot: BehaviorSlot {
            resources: [(
                binding,
                cell_project::ProjectDomainAssetReference {
                    asset: db::AssetId::from_raw(resource.resource),
                    expected_kind: None,
                    pinned_revision: None,
                },
            )]
            .into(),
            ..Default::default()
        },
    };
    let mut signature = body.definition.imports[0].signature.clone();
    signature.outputs[0].name = "updated".into();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: member_ref(document, body.definition.id, "imports", import),
        operation: "behavior.import_refresh".parse().unwrap(),
        arguments: [(
            "behavior.signature".parse().unwrap(),
            public_interface::signature_value(&signature),
        )]
        .into(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let result = apply_behavior_request(document, 0, Some(&body), &request, &Host).unwrap();
    body = result.behavior.unwrap();
    assert!(
        body.definition.graphs[0]
            .data
            .nodes
            .iter()
            .filter(|n| n.template == NodeTemplate::GetPublicProperty)
            .all(|n| n.pin(1).unwrap().label == "updated")
    );
    for n in &mut body.definition.graphs[0].data.nodes {
        if n.template == NodeTemplate::GetPublicProperty {
            n.property = NodeProperty::PublicInterface(Default::default());
            n.dynamic_pins.clear();
            n.pins.clear();
        }
    }
    let old = member_ref(document, body.definition.id, "imports", import);
    let remove = SemanticActionRequest {
        request_id: ids.generate(),
        target: old.clone(),
        operation: "behavior.import_remove".parse().unwrap(),
        arguments: BTreeMap::new(),
        expected_revision: Some(1),
        dry_run: false,
    };
    body = apply_behavior_request(document, 1, Some(&body), &remove, &Host)
        .unwrap()
        .behavior
        .unwrap();
    let create = SemanticActionRequest {
        request_id: ids.generate(),
        target: definition_ref(document, body.definition.id),
        operation: "behavior.import_create".parse().unwrap(),
        arguments: [
            (
                "behavior.name".parse().unwrap(),
                SemanticValue::Text("Engine Phase".into()),
            ),
            (
                "behavior.binding".parse().unwrap(),
                SemanticValue::Reference(Box::new(member_ref(
                    document,
                    body.definition.id,
                    "bindings",
                    binding,
                ))),
            ),
            (
                "behavior.signature".parse().unwrap(),
                public_interface::signature_value(&signature),
            ),
        ]
        .into(),
        expected_revision: Some(2),
        dry_run: false,
    };
    body = apply_behavior_request(document, 2, Some(&body), &create, &Host)
        .unwrap()
        .behavior
        .unwrap();
    assert_ne!(body.definition.imports[0].id, import);
    let mut stale = request;
    stale.expected_revision = Some(3);
    stale.target = old;
    assert!(apply_behavior_request(document, 3, Some(&body), &stale, &Host).is_err());
}

#[test]
fn public_sync_signature_rejects_transitive_yield_and_structural_host_boundary() {
    let mut ids = SequenceIdGenerator::new(8_900_000);
    let mut d = BlueprintDefinition::new(ids.generate());
    let a = ids.generate();
    let b = ids.generate();
    let ga = ids.generate();
    let gb = ids.generate();
    let mut call = NodeData::new(ids.generate(), NodeTemplate::CallFunction);
    call.property = NodeProperty::Export(Some(b));
    d.graphs = vec![
        GraphDefinition {
            locals: Vec::new(),
            id: ga,
            name: "A".into(),
            data: GraphData {
                presentation: Default::default(),
                nodes: vec![call],
                connections: vec![],
            },
        },
        GraphDefinition {
            locals: Vec::new(),
            id: gb,
            name: "B".into(),
            data: GraphData {
                presentation: Default::default(),
                nodes: vec![NodeData::new(ids.generate(), NodeTemplate::Yield)],
                connections: vec![],
            },
        },
    ];
    for (id, graph, name) in [(a, ga, "A"), (b, gb, "B")] {
        d.interfaces.push(InterfaceDeclaration {
            purity: Default::default(),
            visibility: Default::default(),
            id,
            name: name.into(),
            kind: InterfaceKind::Function,
            inputs: vec![],
            outputs: vec![],
            graph: Some(graph),
            variable: None,
            event: None,
        });
    }
    let q = QualifiedInterface {
        project: ids.next_raw(),
        owner_asset: ids.next_raw(),
        definition: d.id,
        export: a,
    };
    assert!(public_interface_signature(&d, q).is_err());
    let mut structural = NodeData::new(ids.generate(), NodeTemplate::HostCommand);
    structural.property = NodeProperty::HostCall(HostCallProperty {
        operation: Some(HostOperation::UiClose),
        version: 1,
    });
    d.graphs[1].data.nodes = vec![structural];
    assert!(public_interface_signature(&d, q).is_err());
}

#[test]
fn destroy_prefab_typed_spec_is_discoverable_and_compiles() {
    let mut ids = SequenceIdGenerator::new(9_600_000);
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    };
    let graph = ids.generate();
    let mut d = BlueprintDefinition::new(owner.definition);
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let self_node = NodeData::new(ids.generate(), NodeTemplate::OwnerValue);
    let node = NodeData::new(ids.generate(), NodeTemplate::HostCommand);
    let node_id = node.id;
    d.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "Destroy child".into(),
        data: GraphData {
            presentation: Default::default(),
            nodes: vec![begin.clone(), self_node.clone(), node],
            connections: vec![],
        },
    });
    let specs = blueprint::builtin_operation_specs();
    let spec = specs
        .iter()
        .find(|s| s.operation == HostOperation::SceneDestroyPrefab)
        .unwrap();
    assert_eq!(spec.kind, blueprint::HostOperationKind::Command);
    assert_eq!(spec.inputs.len(), 1);
    assert_eq!(spec.inputs[0].name, "target");
    assert_eq!(spec.inputs[0].ty, blueprint::ValueType::Handle);
    assert_eq!(spec.inputs[0].object_kind, None);
    assert!(spec.outputs.is_empty());
    assert_eq!(
        "scene.destroy_prefab".parse::<HostOperation>().unwrap(),
        HostOperation::SceneDestroyPrefab
    );
    author_signature::configure_node(
        &mut d,
        graph,
        node_id,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(HostOperation::SceneDestroyPrefab),
            version: 1,
        }),
        &specs,
    )
    .unwrap();
    let n = &d.graphs[0].data.nodes[2];
    let exec = n.pins[0];
    let target = n.pins[1];
    d.graphs[0].data.connections = vec![
        ConnectionData {
            from_node: begin.id,
            from_pin: begin.pins[0],
            to_node: node_id,
            to_pin: exec,
        },
        ConnectionData {
            from_node: self_node.id,
            from_pin: self_node.pins[0],
            to_node: node_id,
            to_pin: target,
        },
    ];
    let program = compile_definition(CompileDefinitionInput {
        library_catalog: &[],
        owner,
        definition: &d,
        source: fixture_source(owner),
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &specs,
        module: CompileModuleKind::Blueprint { main_graph: graph },
    })
    .unwrap();
    assert!(program.required_specs.contains(spec));

    let export = ids.generate();
    d.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "Destroy".into(),
        kind: InterfaceKind::Command,
        inputs: vec![],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    assert!(
        public_interface_signature(
            &d,
            QualifiedInterface {
                project: owner.project,
                owner_asset: owner.resource,
                definition: owner.definition,
                export
            }
        )
        .is_err(),
        "structural close cannot be public synchronous callee"
    );
    let doc = AuthorProgramFixture {
        slot_id: cell_id::SystemIdGenerator.generate(),
        schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
        behavior: EmbeddedBehavior::<cell_project::ProjectDomainAssetReference, NoLocalTarget> {
            definition: d,
            slot: BehaviorSlot::default(),
        },
        main_graph: graph,
    };
    let bytes = fixture_encode(&doc).unwrap();
    assert_eq!(fixture_decode(&bytes).unwrap(), doc);

    let inventory = behavior::host_operation_inventory(&specs).unwrap();
    assert!(
        serde_json::to_string(&inventory)
            .unwrap()
            .contains("scene.destroy_prefab")
    );
}
