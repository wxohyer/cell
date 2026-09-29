use blueprint::*;
use blueprint_definition::NodeId as AuthorNodeId;
use blueprint_definition::NodeTemplate as T;
use blueprint_editor::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use std::{collections::BTreeMap, sync::Arc};
fn fixture() -> (SequenceIdGenerator, BlueprintDefinition, SourceOwner) {
    let mut ids = SequenceIdGenerator::new(810_000);
    let definition = BlueprintDefinition::new(ids.generate());
    let owner = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: definition.id,
    };
    (ids, definition, owner)
}
fn add(
    ids: &mut SequenceIdGenerator,
    def: &mut BlueprintDefinition,
    g: GraphId,
    t: T,
) -> AuthorNodeId {
    let node = NodeData::new(ids.generate(), t, [0., 0.]);
    let id = node.id;
    def.graphs
        .iter_mut()
        .find(|x| x.id == g)
        .unwrap()
        .data
        .nodes
        .push(node);
    id
}
fn pin(def: &BlueprintDefinition, g: GraphId, n: AuthorNodeId, key: &str) -> BlueprintPinId {
    let node = def
        .graph(g)
        .unwrap()
        .nodes
        .iter()
        .find(|x| x.id == n)
        .unwrap();
    (0..node.pin_count())
        .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
        .map(|i| node.pins[i])
        .unwrap()
}
fn wire(
    def: &mut BlueprintDefinition,
    g: GraphId,
    a: AuthorNodeId,
    out: &str,
    b: AuthorNodeId,
    input: &str,
) {
    let edge = ConnectionData {
        from_node: a,
        from_pin: pin(def, g, a, out),
        to_node: b,
        to_pin: pin(def, g, b, input),
    };
    def.graphs
        .iter_mut()
        .find(|x| x.id == g)
        .unwrap()
        .data
        .connections
        .push(edge);
}
fn compile(
    def: &BlueprintDefinition,
    owner: SourceOwner,
    module: CompileModuleKind,
) -> Result<CompiledProgram, ProgramCompileError> {
    compile_program(CompileProgramInput {
        owner,
        definition: def,
        initial_values: &BTreeMap::new(),
        bindings: &BTreeMap::new(),
        host_specs: &builtin_operation_specs(),
        module,
    })
}
fn scope(ids: &mut SequenceIdGenerator) -> InvocationScope {
    let run = ids.generate();
    let owner = OwnerHandle {
        run,
        owner: ids.generate(),
        generation: 1,
    };
    InvocationScope {
        run,
        owner,
        instance: InstanceHandle {
            owner,
            instance: ids.generate(),
            generation: 1,
        },
        invocation: ids.generate(),
        task: ids.generate(),
    }
}
#[derive(Default)]
struct FakeHost {
    variables: BTreeMap<VariableId, Value>,
    bindings: BTreeMap<BindingId, Value>,
    queries: usize,
    epoch: u64,
}
impl Host for FakeHost {
    fn variable_get(&mut self, _: &InvocationScope, id: VariableId) -> Result<Value, String> {
        self.variables
            .get(&id)
            .cloned()
            .ok_or_else(|| "missing".into())
    }
    fn variable_set(
        &mut self,
        _: &InvocationScope,
        id: VariableId,
        value: Value,
    ) -> Result<(), String> {
        self.variables.insert(id, value);
        self.epoch += 1;
        Ok(())
    }
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Instance(scope.instance)))
    }
    fn binding_get(&mut self, _: &InvocationScope, id: BindingId) -> Result<Value, String> {
        self.bindings
            .get(&id)
            .cloned()
            .ok_or_else(|| "missing binding".into())
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        builtin_operation_specs()
            .into_iter()
            .find(|s| s.operation == operation)
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        self.epoch
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        if operation != HostOperation::SceneGetTransform {
            return Err("unused".into());
        }
        self.queries += 1;
        Ok(BTreeMap::from([
            ("translation".into(), Value::Vector([1., 2., 3.])),
            ("rotation_euler_degrees".into(), Value::Vector([4., 5., 6.])),
            ("scale".into(), Value::Vector([7., 8., 9.])),
        ]))
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unused".into())
    }
    fn begin_task(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("unused".into())
    }
}
#[test]
fn two_event_entries_compile_and_execute_shared_instance_counter_with_full_sources() {
    let (mut ids, mut def, owner) = fixture();
    let variable = ids.generate();
    def.variables.push(VariableDeclaration {
        id: variable,
        name: "counter".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    for index in 0..2 {
        let g = ids.generate();
        def.graphs.push(GraphDefinition {
            id: g,
            name: format!("event{index}"),
            data: GraphData::default(),
        });
        let event = ids.generate();
        def.events.push(EventDeclaration {
            id: event,
            name: format!("event{index}"),
            parameters: Vec::new(),
        });
        let entry = add(&mut ids, &mut def, g, T::BeginPlay);
        let get = add(&mut ids, &mut def, g, T::GetVariable);
        let set = add(&mut ids, &mut def, g, T::SetVariable);
        let add_node = add(&mut ids, &mut def, g, T::Add);
        let one = add(&mut ids, &mut def, g, T::Float);
        author_signature::configure_node(
            &mut def,
            g,
            get,
            NodeProperty::Variable(Some(variable)),
            &[],
        )
        .unwrap();
        author_signature::configure_node(
            &mut def,
            g,
            set,
            NodeProperty::Variable(Some(variable)),
            &[],
        )
        .unwrap();
        wire(&mut def, g, entry, "then", set, "exec");
        wire(&mut def, g, get, "out", add_node, "a");
        wire(&mut def, g, one, "value", add_node, "b");
        wire(&mut def, g, add_node, "result", set, "value");
        def.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph: g,
            entry,
            target: None,
            host_event: "behavior.custom".into(),
        });
    }
    let before = def.clone();
    let program = Arc::new(compile(&def, owner, CompileModuleKind::Ui).unwrap());
    assert_eq!(program.entries.len(), 2);
    assert_eq!(program.handlers.len(), 2);
    assert!(program.startup.is_empty());
    assert_eq!(program.sources.nodes.len(), 10);
    assert_eq!(program.sources.pins.len(), 20);
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Float(0.));
    for key in program.entries.keys() {
        let mut invocation = ProgramInvocation::new(
            program.clone(),
            *key,
            scope(&mut ids),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            invocation.step(&mut host, 1024).state,
            InvocationState::Completed(_)
        ));
    }
    assert_eq!(host.variables[&variable], Value::Float(2.));
    assert_eq!(def, before);
    let behavior = EmbeddedBehavior::<(), ()> {
        definition: def,
        slot: BehaviorSlot::default(),
    };
    let map = BehaviorIdentityMap::for_namespace(ids.next_raw(), &behavior.definition).unwrap();
    let copy = map.apply(&behavior).unwrap();
    assert_ne!(copy.definition.id, behavior.definition.id);
    let copied_var = map.variables[&variable];
    assert!(
        copy.definition
            .graphs
            .iter()
            .flat_map(|g| &g.data.nodes)
            .filter(|n| matches!(n.property, NodeProperty::Variable(_)))
            .all(|n| n.property == NodeProperty::Variable(Some(copied_var)))
    );
    copy.validate(Default::default()).unwrap();
}
#[test]
fn typed_signature_changes_reject_connected_removed_pin_and_stale_symbol() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "main".into(),
        data: GraphData::default(),
    });
    let event = ids.generate();
    let p = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: "event".into(),
        parameters: vec![PortDeclaration {
            id: p,
            name: "text".into(),
            data_type: PinType::String,
        }],
    });
    let emit = add(&mut ids, &mut def, g, T::EmitEvent);
    let text = add(&mut ids, &mut def, g, T::String);
    author_signature::configure_node(&mut def, g, emit, NodeProperty::Event(Some(event)), &[])
        .unwrap();
    wire(&mut def, g, text, "value", emit, &p.to_string());
    let before = def.clone();
    assert!(
        author_signature::configure_node(&mut def, g, emit, NodeProperty::Event(None), &[])
            .unwrap_err()
            .message
            .contains("NeedsRebind")
    );
    assert_eq!(def, before);
    def.events.clear();
    assert!(def.validate(Default::default()).is_err());
    assert!(compile(&def, owner, CompileModuleKind::Ui).is_err());
}
#[test]
fn incomplete_program_is_saveable_but_not_executable_and_new_floor_is_nine() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "main".into(),
        data: GraphData::default(),
    });
    add(&mut ids, &mut def, g, T::BeginPlay);
    let node = add(&mut ids, &mut def, g, T::GetVariable);
    def.validate(Default::default()).unwrap();
    assert_eq!(required_behavior_epoch(&def), 9);
    assert!(
        compile(&def, owner, CompileModuleKind::Blueprint { main_graph: g })
            .unwrap_err()
            .message
            .contains("no selected")
    );
    let document = StandaloneBlueprintDocument {
        schema_version: 3,
        behavior: EmbeddedBehavior {
            definition: def.clone(),
            slot: BehaviorSlot::default(),
        },
        main_graph: g,
        legacy_view: None,
    };
    let bytes = encode_definition(&document).unwrap();
    assert_eq!(decode_definition(&bytes).unwrap(), document);
    assert_eq!(
        BlueprintProjectAdapter::definition_authoring().minimum_project_epoch(),
        9
    );
    def.graphs[0].data.nodes.retain(|n| n.id != node);
    assert_eq!(required_behavior_epoch(&def), 8);
}
#[test]
fn old_schema_and_legacy_startup_labels_preserve_author_bytes() {
    let (mut ids, _, owner) = fixture();
    let adapter = BlueprintProjectAdapter::new();
    let asset = db::AssetId::from_raw(owner.resource);
    let bytes = adapter.create_document(asset).unwrap();
    let mut editor = adapter.decode(&bytes).unwrap();
    editor.add_node(T::BeginPlay, math::Vec2::ZERO);
    let before = adapter.encode(&editor).unwrap();
    let program = compile_legacy_program(owner.project, owner.resource, &editor).unwrap();
    assert_eq!(program.startup.len(), 1);
    assert_eq!(adapter.encode(&editor).unwrap(), before);
    assert!(
        NodeTemplate::LEGACY_ALL
            .iter()
            .all(|t| !t.requires_definition_context())
    );
    let _: cell_id::CellId = ids.next_raw();
}
#[test]
fn functions_reject_transitive_waits_and_recursive_calls() {
    let (mut ids, mut def, owner) = fixture();
    let a = ids.generate();
    let b = ids.generate();
    for g in [a, b] {
        def.graphs.push(GraphDefinition {
            id: g,
            name: g.to_string(),
            data: GraphData::default(),
        });
        add(&mut ids, &mut def, g, T::BeginPlay);
    }
    let ea = ids.generate();
    let eb = ids.generate();
    for (id, g) in [(ea, a), (eb, b)] {
        def.interfaces.push(InterfaceDeclaration {
            id,
            name: id.to_string(),
            kind: InterfaceKind::Function,
            inputs: vec![],
            outputs: vec![],
            graph: Some(g),
            variable: None,
            event: None,
        });
    }
    let call = add(&mut ids, &mut def, a, T::CallFunction);
    author_signature::configure_node(&mut def, a, call, NodeProperty::Export(Some(eb)), &[])
        .unwrap();
    let delay = add(&mut ids, &mut def, b, T::Delay);
    assert!(
        compile(&def, owner, CompileModuleKind::Ui)
            .unwrap_err()
            .message
            .contains("cannot suspend")
    );
    def.graphs
        .iter_mut()
        .find(|g| g.id == b)
        .unwrap()
        .data
        .nodes
        .retain(|n| n.id != delay);
    let recursive = add(&mut ids, &mut def, b, T::CallFunction);
    author_signature::configure_node(&mut def, b, recursive, NodeProperty::Export(Some(ea)), &[])
        .unwrap();
    assert!(
        compile(&def, owner, CompileModuleKind::Ui)
            .unwrap_err()
            .message
            .contains("recursive")
    );
}
#[test]
fn host_catalog_is_typed_and_dynamic_geometry_scales_to_actual_ports() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "host".into(),
        data: GraphData::default(),
    });
    let host = add(&mut ids, &mut def, g, T::HostQuery);
    let spec = HostOperationSpec {
        operation: HostOperation::UiGetText,
        kind: HostOperationKind::Query,
        version: 2,
        inputs: vec![],
        outputs: (0..24)
            .map(|i| HostParameter {
                name: format!("output_{i}"),
                ty: ValueType::Str,
                object_kind: None,
            })
            .collect(),
    };
    author_signature::configure_node(
        &mut def,
        g,
        host,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(spec.operation),
            version: 2,
        }),
        &[spec.clone()],
    )
    .unwrap();
    let node = &def.graph(g).unwrap().nodes[0];
    assert_eq!(node.dynamic_pins.len(), 24);
    assert!(node.size[1] >= 70. + 24. * 26.);
    assert!(
        compile(&def, owner, CompileModuleKind::Ui)
            .unwrap_err()
            .message
            .contains("unavailable")
    );
    let program = compile_program(CompileProgramInput {
        owner,
        definition: &def,
        initial_values: &BTreeMap::new(),
        bindings: &BTreeMap::new(),
        host_specs: &[spec.clone()],
        module: CompileModuleKind::Ui,
    })
    .unwrap();
    assert_eq!(program.required_specs, vec![spec]);
    let runtime = program.graphs[&g].nodes.values().next().unwrap();
    assert_eq!(runtime.outputs.len(), 24);
    assert_eq!(program.sources.pins.len(), 24);
}
use cell_project::ProjectDomainAdapter;
#[test]
fn function_returns_all_named_outputs_and_maps_parameter_and_defaults_to_author_ports() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "function".into(),
        data: GraphData::default(),
    });
    let export = ids.generate();
    let input = ids.generate();
    let output_a = ids.generate();
    let output_b = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "function".into(),
        kind: InterfaceKind::Function,
        inputs: vec![PortDeclaration {
            id: input,
            name: "input".into(),
            data_type: PinType::String,
        }],
        outputs: vec![
            PortDeclaration {
                id: output_a,
                name: "first".into(),
                data_type: PinType::String,
            },
            PortDeclaration {
                id: output_b,
                name: "second".into(),
                data_type: PinType::String,
            },
        ],
        graph: Some(g),
        variable: None,
        event: None,
    });
    let entry = add(&mut ids, &mut def, g, T::BeginPlay);
    let parameter = add(&mut ids, &mut def, g, T::EventParameter);
    let ret = add(&mut ids, &mut def, g, T::Return);
    let text = add(&mut ids, &mut def, g, T::String);
    author_signature::configure_node(
        &mut def,
        g,
        parameter,
        NodeProperty::Parameter(Some(input)),
        &[],
    )
    .unwrap();
    author_signature::configure_node(&mut def, g, ret, NodeProperty::Export(Some(export)), &[])
        .unwrap();
    wire(&mut def, g, entry, "then", ret, "exec");
    wire(&mut def, g, parameter, "out", ret, &output_a.to_string());
    wire(&mut def, g, text, "value", ret, &output_b.to_string());
    let program = Arc::new(compile(&def, owner, CompileModuleKind::Ui).unwrap());
    let source = &program.sources.pins[&(g, format!("editor_{parameter}"), "out".into())];
    assert_eq!(source.port, Some(input));
    assert_eq!(source.pin, Some(pin(&def, g, parameter, "out")));
    let mut invocation = ProgramInvocation::new(
        program,
        EntryKey::Function(export),
        scope(&mut ids),
        BTreeMap::from([(input, Value::Str("input-value".into()))]),
        ExecutionLimits::default(),
    )
    .unwrap();
    let InvocationState::Completed(outputs) = invocation.step(&mut FakeHost::default(), 1024).state
    else {
        panic!("function did not return");
    };
    assert_eq!(outputs[&output_a], Value::Str("input-value".into()));
    assert_eq!(outputs[&output_b], Value::Str("Hello Cell".into()));
}
#[test]
fn legacy_writer_and_fragment_reject_implicit_program_symbol_transfer() {
    let (mut ids, mut def, _) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "symbols".into(),
        data: GraphData::default(),
    });
    let variable = ids.generate();
    def.variables.push(VariableDeclaration {
        id: variable,
        name: "v".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    let get = add(&mut ids, &mut def, g, T::GetVariable);
    author_signature::configure_node(
        &mut def,
        g,
        get,
        NodeProperty::Variable(Some(variable)),
        &[],
    )
    .unwrap();
    let editor = BlueprintEditor::from_graph_data(def.graph(g).unwrap()).unwrap();
    assert!(BlueprintProjectAdapter::new().encode(&editor).is_err());
    assert!(
        copy_blueprint_fragment(&editor, &[get])
            .unwrap_err()
            .message
            .contains("closure copy")
    );
    let ctx = inspector_schema::InspectorContext {
        document: ids.next_raw(),
        graph: GraphTarget::Definition {
            definition: def.id,
            graph: g,
        },
        definition: Arc::new(def),
        host_specs: vec![],
    };
    let choice = inspector_schema::choices(&editor.nodes[0], inspector_schema::Field::Symbol, &ctx)
        .pop()
        .unwrap();
    assert_eq!(
        inspector_schema::field_value(&editor.nodes[0], inspector_schema::Field::Symbol, &ctx),
        Some(choice.value.clone())
    );
    assert!(
        inspector_schema::parse_field(
            &editor.nodes[0],
            inspector_schema::Field::Symbol,
            &variable.to_string()
        )
        .is_err()
    );
    assert!(
        inspector_schema::parse_typed_field(
            &editor.nodes[0],
            inspector_schema::Field::Symbol,
            &choice.value,
            &ctx
        )
        .is_ok()
    );
    let mut foreign = ctx;
    foreign.document = ids.next_raw();
    assert!(
        inspector_schema::parse_typed_field(
            &editor.nodes[0],
            inspector_schema::Field::Symbol,
            &choice.value,
            &foreign
        )
        .is_err()
    );
}
#[test]
fn all_templates_roundtrip_as_definition_preserving_legacy_static_pin_encoding() {
    let (mut ids, mut def, _) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "templates".into(),
        data: GraphData::default(),
    });
    for template in T::ALL {
        add(&mut ids, &mut def, g, template);
    }
    let document = StandaloneBlueprintDocument {
        schema_version: 3,
        behavior: EmbeddedBehavior {
            definition: def,
            slot: BehaviorSlot::default(),
        },
        main_graph: g,
        legacy_view: None,
    };
    let bytes = encode_definition(&document).unwrap();
    assert_eq!(decode_definition(&bytes).unwrap(), document);
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let nodes = json["behavior"]["definition"]["graphs"][0]["data"]["nodes"]
        .as_array()
        .unwrap();
    for n in nodes.iter().take(17) {
        assert!(n.get("dynamic_pins").is_none());
    }
    assert_eq!(
        BlueprintProjectAdapter::definition_authoring()
            .minimum_document_epoch(&bytes)
            .unwrap(),
        10
    );
}
#[test]
fn actual_host_three_outputs_reuse_one_query_and_bindings_keep_owner_identity() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "query".into(),
        data: GraphData::default(),
    });
    let binding = ids.generate();
    let object = ids.next_raw();
    def.bindings.push(BindingDeclaration {
        id: binding,
        name: "entity".into(),
        kind: BindingKind::LocalTarget,
    });
    let export = ids.generate();
    let out_ids: [PortId; 3] = [ids.generate(), ids.generate(), ids.generate()];
    let names = ["translation", "rotation_euler_degrees", "scale"];
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "query".into(),
        kind: InterfaceKind::Function,
        inputs: vec![],
        outputs: out_ids
            .iter()
            .zip(names)
            .map(|(id, name)| PortDeclaration {
                id: *id,
                name: name.into(),
                data_type: PinType::Vector,
            })
            .collect(),
        graph: Some(g),
        variable: None,
        event: None,
    });
    let entry = add(&mut ids, &mut def, g, T::BeginPlay);
    let get = add(&mut ids, &mut def, g, T::GetBinding);
    let query = add(&mut ids, &mut def, g, T::HostQuery);
    let ret = add(&mut ids, &mut def, g, T::Return);
    let specs = builtin_operation_specs();
    author_signature::configure_node(
        &mut def,
        g,
        get,
        NodeProperty::Binding(Some(binding)),
        &specs,
    )
    .unwrap();
    author_signature::configure_node(
        &mut def,
        g,
        query,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(HostOperation::SceneGetTransform),
            version: 1,
        }),
        &specs,
    )
    .unwrap();
    author_signature::configure_node(&mut def, g, ret, NodeProperty::Export(Some(export)), &specs)
        .unwrap();
    wire(&mut def, g, entry, "then", ret, "exec");
    wire(&mut def, g, get, "out", query, "target");
    for (id, name) in out_ids.iter().zip(names) {
        wire(&mut def, g, query, name, ret, &id.to_string());
    }
    let bindings = BTreeMap::from([(
        binding,
        CompiledBinding::Local(LocalSource {
            owner,
            kind: ObjectKind::Entity,
            object,
        }),
    )]);
    let program = Arc::new(
        compile_program(CompileProgramInput {
            owner,
            definition: &def,
            initial_values: &BTreeMap::new(),
            bindings: &bindings,
            host_specs: &specs,
            module: CompileModuleKind::Scene,
        })
        .unwrap(),
    );
    let scope = scope(&mut ids);
    let mut host = FakeHost::default();
    host.bindings.insert(
        binding,
        Value::Handle(RuntimeHandle::Object(RuntimeObjectHandle {
            owner: scope.owner,
            kind: ObjectKind::Entity,
            object,
            generation: 1,
        })),
    );
    let mut invocation = ProgramInvocation::new(
        program.clone(),
        EntryKey::Function(export),
        scope,
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let InvocationState::Completed(outputs) = invocation.step(&mut host, 1024).state else {
        panic!("query function failed: {:?}", invocation.state());
    };
    assert_eq!(outputs.len(), 3);
    assert_eq!(outputs[&out_ids[2]], Value::Vector([7., 8., 9.]));
    assert_eq!(host.queries, 1);
    assert_eq!(program.required_specs.len(), 1);
    for name in names {
        assert_eq!(
            program.sources.pins[&(g, format!("editor_{query}"), name.into())].pin,
            Some(pin(&def, g, query, name))
        );
    }
    let mut foreign = bindings;
    let CompiledBinding::Local(source) = foreign.get_mut(&binding).unwrap() else {
        unreachable!()
    };
    source.owner.resource = ids.next_raw();
    assert!(
        compile_program(CompileProgramInput {
            owner,
            definition: &def,
            initial_values: &BTreeMap::new(),
            bindings: &foreign,
            host_specs: &specs,
            module: CompileModuleKind::Scene
        })
        .unwrap_err()
        .message
        .contains("source owner")
    );
}
#[test]
fn explicit_ready_in_other_graph_supersedes_empty_legacy_main_startup() {
    let (mut ids, mut def, owner) = fixture();
    let main = ids.generate();
    let ready = ids.generate();
    for g in [main, ready] {
        def.graphs.push(GraphDefinition {
            id: g,
            name: g.to_string(),
            data: GraphData::default(),
        });
    }
    let event = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: "ready".into(),
        parameters: vec![],
    });
    let entry = add(&mut ids, &mut def, ready, T::BeginPlay);
    let handler = ids.generate();
    def.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph: ready,
        entry,
        target: None,
        host_event: "blueprint.ready".into(),
    });
    let program = compile(
        &def,
        owner,
        CompileModuleKind::Blueprint { main_graph: main },
    )
    .unwrap();
    assert_eq!(program.startup, vec![EntryKey::Handler(handler)]);
    def.handlers.clear();
    assert!(
        compile(
            &def,
            owner,
            CompileModuleKind::Blueprint { main_graph: main }
        )
        .unwrap_err()
        .message
        .contains("exactly one BeginPlay")
    );
}
#[test]
fn maximum_interface_signature_supports_both_256_port_groups_and_rejects_clipped_geometry() {
    let (mut ids, mut def, _) = fixture();
    let callee = ids.generate();
    let caller = ids.generate();
    for g in [callee, caller] {
        def.graphs.push(GraphDefinition {
            id: g,
            name: g.to_string(),
            data: GraphData::default(),
        });
    }
    let export = ids.generate();
    let make = |ids: &mut SequenceIdGenerator, prefix: &str| {
        (0..256)
            .map(|i| PortDeclaration {
                id: ids.generate(),
                name: format!("{prefix}{i}"),
                data_type: PinType::Number,
            })
            .collect()
    };
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "large".into(),
        kind: InterfaceKind::Function,
        inputs: make(&mut ids, "input"),
        outputs: make(&mut ids, "output"),
        graph: Some(callee),
        variable: None,
        event: None,
    });
    let node = add(&mut ids, &mut def, caller, T::CallFunction);
    author_signature::configure_node(
        &mut def,
        caller,
        node,
        NodeProperty::Export(Some(export)),
        &[],
    )
    .unwrap();
    let data = def.graph(caller).unwrap();
    assert_eq!(data.nodes[0].dynamic_pins.len(), 514);
    assert_eq!(data.nodes[0].pins.len(), 514);
    let mut bad = data.nodes[0].clone();
    bad.size[1] = 152.;
    assert!(bad.validate().is_err());
}
#[test]
fn nullable_handle_resource_defaults_roundtrip_without_minting_objects_and_allow_typed_binding_override()
 {
    for ty in [PinType::Handle, PinType::Resource] {
        let (mut ids, mut def, owner) = fixture();
        let g = ids.generate();
        def.graphs.push(GraphDefinition {
            id: g,
            name: "nullable".into(),
            data: GraphData::default(),
        });
        add(&mut ids, &mut def, g, T::BeginPlay);
        let variable = ids.generate();
        let binding = ids.generate();
        let kind = if ty == PinType::Handle {
            BindingKind::LocalTarget
        } else {
            BindingKind::Resource
        };
        def.variables.push(VariableDeclaration {
            id: variable,
            name: "pending".into(),
            data_type: ty,
            default: AuthorValue::None,
        });
        def.bindings.push(BindingDeclaration {
            id: binding,
            name: "source".into(),
            kind,
        });
        def.validate(Default::default()).unwrap();
        let document = StandaloneBlueprintDocument {
            schema_version: 3,
            behavior: EmbeddedBehavior {
                definition: def.clone(),
                slot: BehaviorSlot::default(),
            },
            main_graph: g,
            legacy_view: None,
        };
        let bytes = encode_definition(&document).unwrap();
        assert_eq!(decode_definition(&bytes).unwrap(), document);
        assert_eq!(required_behavior_epoch(&def), 9);
        let program = compile(&def, owner, CompileModuleKind::Blueprint { main_graph: g }).unwrap();
        let runtime_ty = if ty == PinType::Handle {
            ValueType::Handle
        } else {
            ValueType::Resource
        };
        assert_eq!(program.variables[&variable], (runtime_ty, Value::None));
        assert!(program.variable_bindings.is_empty());
        assert!(program.bindings.is_empty());
        let resolved = if ty == PinType::Handle {
            CompiledBinding::Local(LocalSource {
                owner,
                kind: ObjectKind::UiWidget,
                object: ids.next_raw(),
            })
        } else {
            CompiledBinding::Resource(FrozenResourceRef {
                project: owner.project,
                resource: ids.next_raw(),
                kind: ResourceKind::Texture,
                version: ResourceVersion::Published {
                    revision: ids.next_raw(),
                },
            })
        };
        let bindings = BTreeMap::from([(binding, resolved.clone())]);
        let initial = BTreeMap::from([(variable, AuthorValue::Binding(binding))]);
        let overridden = compile_program(CompileProgramInput {
            owner,
            definition: &def,
            initial_values: &initial,
            bindings: &bindings,
            host_specs: &[],
            module: CompileModuleKind::Blueprint { main_graph: g },
        })
        .unwrap();
        assert_eq!(overridden.variables[&variable], (runtime_ty, Value::None));
        assert_eq!(overridden.variable_bindings[&variable], binding);
        assert_eq!(overridden.bindings[&binding], resolved);
        assert!(
            Value::Object("fake-id".into())
                .cast_to(runtime_ty)
                .is_none()
        );
    }
}
#[test]
fn copied_maximum_signature_remaps_port_text_and_symbols_then_reopens_without_needs_rebind() {
    let (mut ids, mut def, _) = fixture();
    let callee = ids.generate();
    let caller = ids.generate();
    for g in [callee, caller] {
        def.graphs.push(GraphDefinition {
            id: g,
            name: g.to_string(),
            data: GraphData::default(),
        });
    }
    let export = ids.generate();
    let make = |ids: &mut SequenceIdGenerator, prefix: &str| {
        (0..256)
            .map(|i| PortDeclaration {
                id: ids.generate(),
                name: format!("{prefix}{i}"),
                data_type: PinType::Number,
            })
            .collect()
    };
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "large".into(),
        kind: InterfaceKind::Function,
        inputs: make(&mut ids, "input"),
        outputs: make(&mut ids, "output"),
        graph: Some(callee),
        variable: None,
        event: None,
    });
    let node = add(&mut ids, &mut def, caller, T::CallFunction);
    author_signature::configure_node(
        &mut def,
        caller,
        node,
        NodeProperty::Export(Some(export)),
        &[],
    )
    .unwrap();
    let original = EmbeddedBehavior::<(), ()> {
        definition: def,
        slot: BehaviorSlot::default(),
    };
    let map = BehaviorIdentityMap::for_namespace(ids.next_raw(), &original.definition).unwrap();
    let copied = map.apply(&original).unwrap();
    let copy_node = &copied.definition.graph(map.graphs[&caller]).unwrap().nodes[0];
    assert_eq!(
        copy_node.property,
        NodeProperty::Export(Some(map.exports[&export]))
    );
    assert_eq!(copy_node.dynamic_pins.len(), 514);
    for pin in &copy_node.dynamic_pins {
        if let Some(port) = pin.port {
            assert_eq!(pin.id.as_ref(), port.to_string());
            assert!(!map.ports.contains_key(&port));
        }
    }
    let doc = StandaloneBlueprintDocument {
        schema_version: 3,
        behavior: EmbeddedBehavior {
            definition: copied.definition,
            slot: BehaviorSlot::default(),
        },
        main_graph: map.graphs[&caller],
        legacy_view: None,
    };
    assert_eq!(
        decode_definition(&encode_definition(&doc).unwrap()).unwrap(),
        doc
    );
}
#[test]
fn compile_initial_value_aggregate_is_checked_before_materializing_runtime_defaults() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "budget".into(),
        data: GraphData::default(),
    });
    add(&mut ids, &mut def, g, T::BeginPlay);
    let mut initial = BTreeMap::new();
    for i in 0..17 {
        let variable = ids.generate();
        def.variables.push(VariableDeclaration {
            id: variable,
            name: format!("value{i}"),
            data_type: PinType::String,
            default: AuthorValue::String(String::new()),
        });
        initial.insert(variable, AuthorValue::String("x".repeat(1024 * 1024)));
    }
    let error = compile_program(CompileProgramInput {
        owner,
        definition: &def,
        initial_values: &initial,
        bindings: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Blueprint { main_graph: g },
    })
    .unwrap_err();
    assert!(error.message.contains("aggregate"));
}
#[test]
fn synthetic_property_defaults_have_exact_author_node_and_pin_sources() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "defaults".into(),
        data: GraphData::default(),
    });
    let entry = add(&mut ids, &mut def, g, T::BeginPlay);
    let print = add(&mut ids, &mut def, g, T::PrintString);
    wire(&mut def, g, entry, "then", print, "exec");
    let program = compile(&def, owner, CompileModuleKind::Blueprint { main_graph: g }).unwrap();
    let id = format!("editor_{print}_duration_default");
    let source = &program.sources.nodes[&(g, id.clone())];
    assert_eq!(source.owner, owner);
    assert_eq!(source.graph, g);
    assert_eq!(source.node, Some(print));
    assert_eq!(source.pin, Some(pin(&def, g, print, "duration")));
    assert_eq!(program.sources.pins[&(g, id, "out".into())], *source);
    assert_eq!(program.sources.nodes.len(), 8);
}
