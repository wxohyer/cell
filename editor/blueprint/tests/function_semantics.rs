#[path = "support/current.rs"]
mod current;
use blueprint::{CompiledProgram, EntryKey, ProgramInvocation, SourceOwner};
use blueprint_definition::*;
use blueprint_editor::{
    CompileDefinitionInput, CompileModuleKind, author_signature, compile_definition,
};
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use current::fixture_source;
use std::collections::BTreeMap;

struct Fixture {
    ids: SequenceIdGenerator,
    definition: BlueprintDefinition,
    owner: SourceOwner,
    graph: GraphId,
    export: ExportId,
    output: PortId,
}

impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(98_000_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let owner = SourceOwner {
            project: ids.next_raw(),
            resource: ids.next_raw(),
            definition: definition.id,
        };
        let graph = ids.generate();
        let export = ids.generate();
        let output = ids.generate();
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "Function".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        definition.interfaces.push(InterfaceDeclaration {
            id: export,
            name: "Read".into(),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Pure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![],
            outputs: vec![PortDeclaration {
                id: output,
                name: "value".into(),
                data_type: PinType::Integer,
            }],
            graph: Some(graph),
            variable: None,
            event: None,
        });
        blueprint_editor::function_layout::initialize_function(&mut definition, export).unwrap();
        Self {
            ids,
            definition,
            owner,
            graph,
            export,
            output,
        }
    }
    fn add(&mut self, template: NodeTemplate, property: NodeProperty) -> NodeId {
        if let Some(export) = self
            .definition
            .interfaces
            .iter()
            .find(|export| {
                export.kind == InterfaceKind::Function && export.graph == Some(self.graph)
            })
            .map(|export| export.id)
        {
            if self.definition.graph(self.graph).unwrap().nodes.is_empty() {
                blueprint_editor::function_layout::initialize_function(
                    &mut self.definition,
                    export,
                )
                .unwrap();
            }
            if matches!(template, NodeTemplate::FunctionEntry | NodeTemplate::Return) {
                let actual = template;
                return self
                    .definition
                    .graph(self.graph)
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|node| node.template == actual)
                    .unwrap()
                    .id;
            }
        }
        let mut node = NodeData::new(self.ids.generate(), template);
        let id = node.id;
        if !template.has_dynamic_signature() {
            node.property = property.clone();
        }
        self.definition
            .graphs
            .iter_mut()
            .find(|g| g.id == self.graph)
            .unwrap()
            .data
            .push_node(node, [17., 29.]);
        if template.has_dynamic_signature() {
            author_signature::configure_node(
                &mut self.definition,
                self.graph,
                id,
                property,
                &blueprint::builtin_operation_specs(),
            )
            .unwrap();
        }
        id
    }
    fn wire(&mut self, from: NodeId, output: &str, to: NodeId, input: &str) {
        let pin = |id, key: &str| {
            let node = self
                .definition
                .graph(self.graph)
                .unwrap()
                .nodes
                .iter()
                .find(|n| n.id == id)
                .unwrap();
            (0..node.pin_count())
                .find(|index| node.pin(*index).unwrap().id.as_ref() == key)
                .map(|index| node.pins[index])
                .unwrap()
        };
        let edge = ConnectionData {
            from_node: from,
            from_pin: pin(from, output),
            to_node: to,
            to_pin: pin(to, input),
        };
        let data = &mut self
            .definition
            .graphs
            .iter_mut()
            .find(|g| g.id == self.graph)
            .unwrap()
            .data;
        data.connections.retain(|prior| {
            !(prior.from_node == edge.from_node && prior.from_pin == edge.from_pin)
        });
        data.connections.push(edge);
    }
    fn returning(&mut self) {
        let start = self.add(
            NodeTemplate::FunctionEntry,
            NodeProperty::Export(Some(self.export)),
        );
        let branch = self.add(NodeTemplate::Branch, NodeProperty::Boolean(true));
        let value = self.add(NodeTemplate::Integer, NodeProperty::Integer(23));
        let ret = self.add(
            NodeTemplate::Return,
            NodeProperty::Export(Some(self.export)),
        );
        self.wire(start, "then", branch, "exec");
        self.wire(branch, "true", ret, "exec");
        self.wire(branch, "false", ret, "exec");
        self.wire(value, "value", ret, &self.output.to_string());
    }
    fn compile(&self) -> Result<CompiledProgram, blueprint_editor::ProgramCompileError> {
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner: self.owner,
            definition: &self.definition,
            source: fixture_source(self.owner),
            imports: &BTreeMap::new(),
            required_bindings: &BTreeMap::new(),
            host_specs: &blueprint::builtin_operation_specs(),
            module: CompileModuleKind::Utility,
        })
    }
}

#[test]
fn existing_declarations_default_to_impure_public_and_protected_is_rejected() {
    let fixture = Fixture::new();
    let mut json = serde_json::to_value(&fixture.definition.interfaces[0]).unwrap();
    json.as_object_mut().unwrap().remove("purity");
    json.as_object_mut().unwrap().remove("visibility");
    let declaration: InterfaceDeclaration = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(declaration.purity, FunctionPurity::Impure);
    assert_eq!(declaration.visibility, InterfaceVisibility::Public);
    json["visibility"] = "protected".into();
    assert!(serde_json::from_value::<InterfaceDeclaration>(json).is_err());
    let text = serde_json::to_string(&fixture.definition.interfaces[0]).unwrap();
    assert_eq!(
        serde_json::from_str::<InterfaceDeclaration>(&text).unwrap(),
        fixture.definition.interfaces[0]
    );
}

#[test]
fn pure_call_has_only_data_pins_while_return_preserves_execution_input() {
    let mut fixture = Fixture::new();
    let call = fixture.add(
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(fixture.export)),
    );
    let ret = fixture.add(
        NodeTemplate::Return,
        NodeProperty::Export(Some(fixture.export)),
    );
    let graph = fixture.definition.graph(fixture.graph).unwrap();
    let call = graph.nodes.iter().find(|n| n.id == call).unwrap();
    assert_eq!(call.pin_count(), 1);
    assert_eq!(call.pin(0).unwrap().port, Some(fixture.output));
    assert_ne!(call.pin(0).unwrap().data_type, PinType::Flow);
    let ret = graph.nodes.iter().find(|n| n.id == ret).unwrap();
    assert_eq!(ret.pin(0).unwrap().id, "exec");
    assert_eq!(ret.pin(0).unwrap().data_type, PinType::Flow);
    let call_id = call.id;
    fixture.definition.interfaces[0].purity = FunctionPurity::Impure;
    author_signature::configure_node(
        &mut fixture.definition,
        fixture.graph,
        call_id,
        NodeProperty::Export(Some(fixture.export)),
        &[],
    )
    .unwrap();
    let call = fixture
        .definition
        .graph(fixture.graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == call_id)
        .unwrap();
    assert_eq!(call.pin_count(), 3);
    assert_eq!(call.pin(0).unwrap().id, "exec");
    assert_eq!(call.pin(1).unwrap().id, "then");
}

#[test]
fn compiled_pure_function_runs_branch_return_and_keeps_private_entry_local() {
    let mut fixture = Fixture::new();
    fixture.returning();
    let program = fixture.compile().unwrap();
    assert_eq!(
        program.function_purity(fixture.export),
        FunctionPurity::Pure
    );
    assert!(
        program
            .entries
            .contains_key(&EntryKey::Function(fixture.export))
    );
    assert!(!program.public_interfaces.contains_key(&fixture.export));
    assert!(!program.public_signatures.contains_key(&fixture.export));
    let mut host = TestHost;
    let mut vm = ProgramInvocation::new(
        std::sync::Arc::new(program),
        EntryKey::Function(fixture.export),
        scope(),
        BTreeMap::new(),
        Default::default(),
    )
    .unwrap();
    loop {
        match vm.step(&mut host, 1).state {
            blueprint::InvocationState::Ready | blueprint::InvocationState::Yielded => continue,
            blueprint::InvocationState::Completed(values) => {
                assert_eq!(values[&fixture.output], blueprint::Value::Int(23));
                break;
            }
            state => panic!("unexpected invocation state {state:?}"),
        }
    }
}

#[test]
fn private_functions_have_no_cross_definition_import_contract_but_public_can_call_them() {
    let mut fixture = Fixture::new();
    fixture.returning();
    let qualified = QualifiedInterface {
        project: fixture.owner.project,
        owner_asset: fixture.owner.resource,
        definition: fixture.definition.id,
        export: fixture.export,
    };
    assert!(
        public_interface_signature(&fixture.definition, qualified)
            .unwrap_err()
            .to_string()
            .contains("private interface")
    );
    fixture.definition.interfaces[0].visibility = InterfaceVisibility::Public;
    assert!(public_interface_signature(&fixture.definition, qualified).is_ok());
    assert!(
        fixture
            .compile()
            .unwrap()
            .public_interfaces
            .contains_key(&fixture.export)
    );
}

#[test]
fn compiler_rejects_external_effects_and_waiting_in_pure_functions_with_source() {
    for (template, property, expected) in [
        (
            NodeTemplate::PrintString,
            NodeProperty::for_template(NodeTemplate::PrintString),
            "external effects",
        ),
        (
            NodeTemplate::Delay,
            NodeProperty::Duration(0.),
            "cannot suspend",
        ),
    ] {
        let mut fixture = Fixture::new();
        fixture.returning();
        let bad = fixture.add(template, property);
        let failure = fixture.compile().unwrap_err();
        assert!(failure.message.contains(expected), "{failure}");
        if template == NodeTemplate::PrintString {
            assert_eq!(failure.graph, Some(fixture.graph));
            assert_eq!(failure.node, Some(bad));
        }
    }
}

#[test]
fn compiler_rejects_transitively_impure_calls_and_stale_call_pin_inventory() {
    let mut fixture = Fixture::new();
    fixture.returning();
    let inner = fixture.ids.generate();
    let graph = fixture.ids.generate();
    let mut declaration = fixture.definition.interfaces[0].clone();
    declaration.id = inner;
    declaration.name = "Impure".into();
    declaration.purity = FunctionPurity::Impure;
    declaration.graph = Some(graph);
    declaration.outputs.clear();
    fixture.definition.interfaces.push(declaration);
    fixture.definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Inner".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    blueprint_editor::function_layout::initialize_function(&mut fixture.definition, inner).unwrap();
    let bad = fixture.add(
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(inner)),
    );
    let failure = fixture.compile().unwrap_err();
    assert!(failure.message.contains("impure function"), "{failure}");
    assert_eq!(failure.graph, Some(fixture.graph));
    assert_eq!(failure.node, Some(bad));
    fixture.definition.interfaces[1].purity = FunctionPurity::Pure;
    assert!(
        fixture
            .compile()
            .unwrap_err()
            .message
            .contains("NeedsRebind")
    );
    author_signature::configure_node(
        &mut fixture.definition,
        fixture.graph,
        bad,
        NodeProperty::Export(Some(inner)),
        &[],
    )
    .unwrap();
    fixture.compile().unwrap();
}

#[test]
fn pure_call_lowering_and_demand_execution_work_through_the_real_compiler() {
    let mut fixture = Fixture::new();
    fixture.returning();
    let callee = fixture.export;
    let callee_output = fixture.output;
    let graph = fixture.ids.generate();
    let export = fixture.ids.generate();
    let output = fixture.ids.generate();
    let mut declaration = fixture.definition.interfaces[0].clone();
    declaration.id = export;
    declaration.name = "Caller".into();
    declaration.graph = Some(graph);
    declaration.purity = FunctionPurity::Impure;
    declaration.visibility = InterfaceVisibility::Public;
    declaration.outputs[0].id = output;
    fixture.definition.interfaces.push(declaration);
    fixture.definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Caller".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    fixture.graph = graph;
    fixture.export = export;
    fixture.output = output;
    let start = fixture.add(
        NodeTemplate::FunctionEntry,
        NodeProperty::Export(Some(export)),
    );
    let call = fixture.add(
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(callee)),
    );
    let ret = fixture.add(NodeTemplate::Return, NodeProperty::Export(Some(export)));
    fixture.wire(start, "then", ret, "exec");
    fixture.wire(call, &callee_output.to_string(), ret, &output.to_string());
    let program = fixture.compile().unwrap();
    assert!(program.public_interfaces.contains_key(&export));
    assert!(!program.public_interfaces.contains_key(&callee));
    let runtime = &program.graphs[&graph];
    let call = runtime.nodes.values().find(|node| matches!(node.kind,
        blueprint::NodeKind::CallFunction { export, purity: FunctionPurity::Pure, .. } if export == callee)).unwrap();
    assert!(!call.kind.has_execution_input());
    assert!(!call.kind.has_execution_output("then"));
    let mut vm = ProgramInvocation::new(
        std::sync::Arc::new(program),
        EntryKey::Function(export),
        scope(),
        BTreeMap::new(),
        Default::default(),
    )
    .unwrap();
    let mut host = TestHost;
    for _ in 0..1000 {
        match vm.step(&mut host, 1).state {
            blueprint::InvocationState::Ready | blueprint::InvocationState::Yielded => continue,
            blueprint::InvocationState::Completed(values) => {
                assert_eq!(values[&output], blueprint::Value::Int(23));
                return;
            }
            state => panic!("unexpected state {state:?}"),
        }
    }
    panic!("compiled invocation did not complete within its bounded slice count");
}

#[test]
fn stale_public_projection_cannot_import_a_now_private_authorized_declaration() {
    let mut fixture = Fixture::new();
    fixture.returning();
    fixture.definition.interfaces[0].visibility = InterfaceVisibility::Public;
    let qualified = QualifiedInterface {
        project: fixture.owner.project,
        owner_asset: fixture.owner.resource,
        definition: fixture.definition.id,
        export: fixture.export,
    };
    let old_signature = public_interface_signature(&fixture.definition, qualified).unwrap();
    let binding = fixture.ids.generate();
    let import = fixture.ids.generate();
    let mut caller = BlueprintDefinition::new(fixture.ids.generate());
    caller.bindings.push(BindingDeclaration {
        id: binding,
        name: "Code".into(),
        kind: BindingKind::Resource,
    });
    caller.imports.push(InterfaceImport {
        id: import,
        name: "Read".into(),
        binding,
        signature: old_signature,
    });
    let resource = blueprint::FrozenResourceRef {
        project: fixture.owner.project,
        resource: fixture.owner.resource,
        kind: blueprint::ResourceKind::Prefab,
        version: blueprint::ResourceVersion::Author {
            project_revision: 1,
            document_revision: 2,
            fingerprint: [17; 32],
        },
    };
    let owner = SourceOwner {
        project: fixture.owner.project,
        resource: fixture.ids.next_raw(),
        definition: caller.id,
    };
    let bindings = BTreeMap::from([(
        binding,
        blueprint::CompiledBindingRequirement::Resource {
            resource_kind: resource.kind,
        },
    )]);
    let freeze_catalog = |definition: &BlueprintDefinition| {
        let program = compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner: fixture.owner,
            source: blueprint::DefinitionSourceKey {
                resource,
                definition: definition.id,
            },
            definition,
            required_bindings: &BTreeMap::new(),
            imports: &BTreeMap::new(),
            host_specs: &[],
            module: CompileModuleKind::Utility,
        })
        .unwrap();
        program
            .public_signatures
            .get(&qualified.export)
            .cloned()
            .map(|signature| BTreeMap::from([(import, signature)]))
            .unwrap_or_default()
    };
    let compile_caller = |imports: &BTreeMap<ImportId, blueprint::CompiledPublicSignature>| {
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner,
            source: fixture_source(owner),
            definition: &caller,
            required_bindings: &bindings,
            imports,
            host_specs: &[],
            module: CompileModuleKind::Utility,
        })
    };
    compile_caller(&freeze_catalog(&fixture.definition)).unwrap();
    fixture.definition.interfaces[0].visibility = InterfaceVisibility::Private;
    let catalog = freeze_catalog(&fixture.definition);
    assert!(!catalog.contains_key(&import));
    let failure = compile_caller(&catalog).unwrap_err();
    assert!(
        failure
            .message
            .contains("resolved code import contract missing"),
        "{failure}"
    );
}

struct TestHost;
impl blueprint::Host for TestHost {
    fn variable_get(
        &mut self,
        _: &blueprint::InvocationScope,
        _: VariableId,
    ) -> Result<blueprint::Value, String> {
        Err("no variable".into())
    }
    fn variable_set(
        &mut self,
        _: &blueprint::InvocationScope,
        _: VariableId,
        _: blueprint::Value,
    ) -> Result<(), String> {
        panic!("pure function wrote external state")
    }
    fn self_value(
        &mut self,
        scope: &blueprint::InvocationScope,
    ) -> Result<blueprint::Value, String> {
        Ok(blueprint::Value::Handle(
            blueprint::RuntimeHandle::Instance(scope.instance),
        ))
    }
    fn operation_spec(&self, _: HostOperation) -> Option<blueprint::HostOperationSpec> {
        None
    }
    fn state_epoch(&self, _: &blueprint::InvocationScope) -> u64 {
        0
    }
    fn query(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        Err("no query".into())
    }
    fn command(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostValues, String> {
        panic!("pure function invoked Host command")
    }
    fn begin_task(
        &mut self,
        _: &blueprint::InvocationScope,
        _: &blueprint::EffectCallId,
        _: HostOperation,
        _: blueprint::HostValues,
    ) -> Result<blueprint::HostTaskHandle, String> {
        panic!("pure function started task")
    }
}
fn scope() -> blueprint::InvocationScope {
    let mut ids = cell_id::SystemIdGenerator;
    let run = ids.generate();
    let owner = blueprint::OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    let instance = blueprint::InstanceHandle {
        owner,
        instance: ids.generate(),
        generation: 1,
    };
    blueprint::InvocationScope {
        run,
        owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    }
}

#[test]
fn public_pure_recursion_keeps_its_signature_and_shares_invocation_limits() {
    let mut fixture = Fixture::new();
    fixture.definition.interfaces[0].visibility = InterfaceVisibility::Public;
    let export = fixture.export;
    let call = fixture.add(
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(export)),
    );
    let ret = fixture.add(NodeTemplate::Return, NodeProperty::Export(Some(export)));
    let output = fixture.output.to_string();
    fixture.wire(call, &output, ret, &output);
    let program = std::sync::Arc::new(fixture.compile().unwrap());
    assert!(program.public_signatures.contains_key(&export));
    assert!(program.public_interfaces.contains_key(&export));

    for (depth, steps, expected) in [
        (4, 1_000, "execution call depth exhausted"),
        (64, 20, "execution step budget exhausted"),
    ] {
        let mut vm = ProgramInvocation::new(
            program.clone(),
            EntryKey::Function(export),
            scope(),
            Default::default(),
            blueprint::ExecutionLimits {
                depth,
                steps,
                ..Default::default()
            },
        )
        .unwrap();
        vm.set_debug_capture_policy(blueprint::DebugCapturePolicy::editor())
            .unwrap();
        let mut host = TestHost;
        let mut stopped = false;
        for _ in 0..=steps {
            match vm.step(&mut host, 1).state {
                blueprint::InvocationState::Ready | blueprint::InvocationState::Yielded => continue,
                blueprint::InvocationState::Faulted(message) => {
                    assert_eq!(message, expected);
                    let snapshot = vm
                        .debug_failure_snapshot(&message, Default::default())
                        .unwrap();
                    assert!(!snapshot.frames.is_empty());
                    if depth == 4 {
                        assert_eq!(snapshot.frames.len(), depth);
                        assert_eq!(snapshot.source.unwrap().node, Some(call));
                    }
                    stopped = true;
                    break;
                }
                other => panic!("unexpected recursive invocation state {other:?}"),
            }
        }
        assert!(stopped);
    }

    // Reaching a back edge must not skip validation of later nodes.
    fixture.add(
        NodeTemplate::Delay,
        NodeProperty::for_template(NodeTemplate::Delay),
    );
    let qualified = QualifiedInterface {
        project: fixture.owner.project,
        owner_asset: fixture.owner.resource,
        definition: fixture.definition.id,
        export,
    };
    assert!(public_interface_signature(&fixture.definition, qualified).is_err());
    assert!(fixture.compile().is_err());
}
