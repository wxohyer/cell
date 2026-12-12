#[path = "support/current.rs"]
mod current;
use blueprint::*;
use blueprint_definition::NodeId as AuthorNodeId;
use blueprint_definition::NodeTemplate as T;
use blueprint_editor::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use current::*;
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
    let node = NodeData::new(ids.generate(), t);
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
    let mut authored = def.clone();
    if let CompileModuleKind::Blueprint { main_graph } = module
        && authored.handlers.is_empty()
        && !authored
            .interfaces
            .iter()
            .any(|i| i.graph == Some(main_graph))
        && let Some(entry) = authored
            .graph(main_graph)
            .and_then(|g| g.nodes.iter().find(|n| n.template == T::BeginPlay))
            .map(|n| n.id)
    {
        let mut ids = SequenceIdGenerator::new(89_910_000);
        let event = ids.generate();
        authored.main_event_graph = Some(main_graph);
        authored.events.push(EventDeclaration {
            id: event,
            name: "Ready fixture".into(),
            parameters: vec![],
            host_event: Some("blueprint.ready".into()),
            entry: Some(entry),
        });
        authored.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph: main_graph,
            entry,
            target: None,
            host_event: "blueprint.ready".into(),
        });
    }
    compile_definition(CompileDefinitionInput {
        library_catalog: &[],
        owner,
        definition: &authored,
        source: fixture_source(owner),
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &builtin_operation_specs(),
        module,
    })
}
fn formal_widget_handler_fixture() -> (
    BlueprintDefinition,
    SourceOwner,
    DefinitionSourceKey,
    BindingId,
) {
    let (mut ids, mut definition, owner) = fixture();
    let graph = ids.generate();
    definition.graphs.push(GraphDefinition {
        locals: vec![],
        id: graph,
        name: "Widget handler".into(),
        data: GraphData::default(),
    });
    let entry = add(&mut ids, &mut definition, graph, T::BeginPlay);
    let binding = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "Widget target".into(),
        kind: BindingKind::LocalTarget,
    });
    let event = ids.generate();
    definition.events.push(EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: "Activate".into(),
        parameters: vec![],
    });
    definition.main_event_graph = Some(graph);
    definition.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph,
        entry,
        target: Some(binding),
        host_event: "ui.activate".into(),
    });
    let source = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: ResourceKind::Ui,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 0,
                fingerprint: [3; 32],
            },
        },
        definition: owner.definition,
    };
    (definition, owner, source, binding)
}

#[test]
fn formal_ui_targeted_handler_keeps_abstract_widget_contract_without_resolved_objects() {
    let (definition, owner, source, binding) = formal_widget_handler_fixture();
    let required = BTreeMap::from([(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::UiWidget,
        },
    )]);
    let program = compile_definition(CompileDefinitionInput {
        library_catalog: &[],
        owner,
        source,
        definition: &definition,
        required_bindings: &required,
        host_specs: &[],
        imports: &BTreeMap::new(),
        module: CompileModuleKind::Ui,
    })
    .unwrap();
    assert!(program.bindings.is_empty());
    assert_eq!(program.required_bindings, required);
    assert_eq!(program.definition_source, Some(source));
    assert_eq!(program.handlers[0].target, Some(binding));
    assert_eq!(program.handlers[0].host_event, "ui.activate");
    assert!(
        program
            .sources
            .nodes
            .values()
            .any(|location| location.owner == owner
                && location.graph == definition.handlers[0].graph
                && location.node == Some(definition.handlers[0].entry))
    );
    program.validate().unwrap();
}

#[test]
fn formal_ui_targeted_handler_rejects_missing_category_and_foreign_source_contracts() {
    let (definition, owner, source, binding) = formal_widget_handler_fixture();
    let compile = |source, required: &BTreeMap<BindingId, CompiledBindingRequirement>| {
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner,
            source,
            definition: &definition,
            required_bindings: required,
            host_specs: &[],
            imports: &BTreeMap::new(),
            module: CompileModuleKind::Ui,
        })
    };
    assert!(
        compile(source, &BTreeMap::new())
            .unwrap_err()
            .message
            .contains("static required binding set")
    );
    let mut ids = cell_id::SystemIdGenerator;
    let wrong_identity = BTreeMap::from([(
        ids.generate(),
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::UiWidget,
        },
    )]);
    assert!(
        compile(source, &wrong_identity)
            .unwrap_err()
            .message
            .contains("static binding contract missing")
    );
    let wrong_kind = BTreeMap::from([(
        binding,
        CompiledBindingRequirement::Resource {
            resource_kind: ResourceKind::Ui,
        },
    )]);
    assert!(
        compile(source, &wrong_kind)
            .unwrap_err()
            .message
            .contains("static binding contract kind mismatch")
    );
    for object_kind in [
        ObjectKind::Entity,
        ObjectKind::UiInstance,
        ObjectKind::Animator,
    ] {
        let wrong_category =
            BTreeMap::from([(binding, CompiledBindingRequirement::Local { object_kind })]);
        assert_eq!(
            compile(source, &wrong_category).unwrap_err().message,
            "handler target binding category mismatch"
        );
    }
    let required = BTreeMap::from([(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::UiWidget,
        },
    )]);
    for foreign in [
        DefinitionSourceKey {
            definition: ids.generate(),
            ..source
        },
        DefinitionSourceKey {
            resource: FrozenResourceRef {
                project: ids.next_raw(),
                ..source.resource
            },
            ..source
        },
        DefinitionSourceKey {
            resource: FrozenResourceRef {
                resource: ids.next_raw(),
                ..source.resource
            },
            ..source
        },
    ] {
        assert!(compile(foreign, &required).is_err());
    }
    let mut undeclared = definition.clone();
    undeclared.handlers[0].target = Some(ids.generate());
    assert!(
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner,
            source,
            definition: &undeclared,
            required_bindings: &required,
            host_specs: &[],
            imports: &BTreeMap::new(),
            module: CompileModuleKind::Ui,
        })
        .unwrap_err()
        .message
        .contains("invalid event handler references")
    );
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
    messages: Vec<RuntimeMessage>,
    transform: Option<[[f64; 3]; 3]>,
}

struct TransformAuthorHost {
    document: cell_id::CellId,
    object: cell_id::CellId,
}
impl behavior::BehaviorHost<(), cell_id::CellId> for TransformAuthorHost {
    fn local_from_reference(
        &self,
        target: &cell_semantics::SemanticRef,
    ) -> Result<cell_id::CellId, cell_project::ProjectCommandError> {
        if target == &self.target() {
            Ok(self.object)
        } else {
            Err(cell_project::ProjectCommandError::new(
                cell_project::ProjectErrorCode::InvalidTarget,
                "foreign Entity",
            ))
        }
    }
    fn event_schema(
        &self,
        _: &str,
        _: Option<&cell_id::CellId>,
    ) -> Result<Vec<EventParameterSpec>, cell_project::ProjectCommandError> {
        Ok(vec![])
    }
    fn resource_from_value(
        &self,
        _: &cell_semantics::SemanticValue,
    ) -> Result<(), cell_project::ProjectCommandError> {
        Err(cell_project::ProjectCommandError::new(
            cell_project::ProjectErrorCode::Unsupported,
            "unused",
        ))
    }
    fn validate_resource(&self, _: &()) -> Result<(), cell_project::ProjectCommandError> {
        Ok(())
    }
    fn validate_local(
        &self,
        target: &cell_id::CellId,
    ) -> Result<(), cell_project::ProjectCommandError> {
        assert_eq!(*target, self.object);
        Ok(())
    }
    fn local_object_kind(
        &self,
        _: &cell_id::CellId,
    ) -> Result<ObjectKind, cell_project::ProjectCommandError> {
        Ok(ObjectKind::Entity)
    }
}
impl TransformAuthorHost {
    fn target(&self) -> cell_semantics::SemanticRef {
        cell_semantics::SemanticRef::document_path(
            "scene.entity".parse().unwrap(),
            self.document,
            cell_semantics::SemanticPath::new(format!("entities/{}", self.object)).unwrap(),
        )
    }
}

#[test]
fn partial_transform_presets_create_one_candidate_and_preserve_live_other_components() {
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    for (index, component) in ["translation", "rotation_euler_degrees", "scale"]
        .into_iter()
        .enumerate()
    {
        let (mut ids, mut definition, owner) = fixture();
        let graph = ids.generate();
        definition.graphs.push(GraphDefinition {
            locals: vec![],
            id: graph,
            name: "partial".into(),
            data: GraphData::default(),
        });
        let entry = add(&mut ids, &mut definition, graph, T::BeginPlay);
        let body = EmbeddedBehavior::<(), cell_id::CellId> {
            definition,
            slot: Default::default(),
        };
        let author = TransformAuthorHost {
            document: owner.resource,
            object: ids.next_raw(),
        };
        let mut request = SemanticActionRequest {
            request_id: ids.generate(),
            target: graph_semantic_ref(
                owner.resource,
                GraphTarget::Definition {
                    definition: body.definition.id,
                    graph,
                },
            ),
            operation: "behavior.host_node_create".parse().unwrap(),
            expected_revision: Some(0),
            dry_run: false,
            arguments: [
                (
                    "behavior.operation".parse().unwrap(),
                    SemanticValue::Text("scene.set_transform".into()),
                ),
                (
                    "behavior.transform_component".parse().unwrap(),
                    SemanticValue::Text(component.into()),
                ),
                (
                    "behavior.target".parse().unwrap(),
                    SemanticValue::Reference(Box::new(author.target())),
                ),
            ]
            .into(),
        };
        let result =
            behavior::apply_behavior_request(owner.resource, 0, Some(&body), &request, &author)
                .unwrap();
        let mut next = result.behavior.unwrap();
        assert_eq!(next.definition.graphs[0].data.nodes.len(), 5);
        assert_eq!(next.definition.graphs[0].data.connections.len(), 5);
        assert_eq!(next.definition.bindings.len(), 1);
        let binding = next.definition.bindings[0].id;
        assert_eq!(next.slot.targets[&binding], author.object);
        let setter = next.definition.graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| n.template == T::HostCommand)
            .unwrap()
            .id;
        let value = next.definition.graphs[0]
            .data
            .nodes
            .iter_mut()
            .find(|n| n.template == T::Vector)
            .unwrap();
        value.property = NodeProperty::Vector([10., 20., 30.]);
        wire(&mut next.definition, graph, entry, "then", setter, "exec");
        let event = ids.generate();
        next.definition.main_event_graph = Some(graph);
        next.definition.events.push(EventDeclaration {
            id: event,
            name: "Ready".into(),
            parameters: vec![],
            host_event: Some("blueprint.ready".into()),
            entry: Some(entry),
        });
        next.definition.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry,
            target: None,
            host_event: "blueprint.ready".into(),
        });
        let program = Arc::new(
            compile_definition(CompileDefinitionInput {
                library_catalog: &[],
                owner,
                definition: &next.definition,
                source: fixture_source(owner),
                imports: &BTreeMap::new(),
                required_bindings: &BTreeMap::from([(
                    binding,
                    CompiledBindingRequirement::Local {
                        object_kind: ObjectKind::Entity,
                    },
                )]),
                host_specs: &builtin_operation_specs(),
                module: CompileModuleKind::Blueprint { main_graph: graph },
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
                object: author.object,
                generation: 1,
            })),
        );
        for preserved in [
            [[1., 2., 3.], [4., 5., 6.], [7., 8., 9.]],
            [[11., 12., 13.], [14., 15., 16.], [17., 18., 19.]],
        ] {
            host.transform = Some(preserved);
            let mut invocation = ProgramInvocation::new(
                program.clone(),
                program.startup[0],
                scope,
                NamedValues::new(),
                ExecutionLimits::default(),
            )
            .unwrap();
            assert!(
                matches!(
                    invocation.step(&mut host, 1024).state,
                    InvocationState::Completed(_)
                ),
                "{:?}",
                invocation.state()
            );
            let mut expected = preserved;
            expected[index] = [10., 20., 30.];
            assert_eq!(host.transform, Some(expected));
        }
        assert_eq!(host.queries, 2, "each Set reads its live target once");
        request.arguments.insert(
            "behavior.transform_component".parse().unwrap(),
            SemanticValue::Text("unknown".into()),
        );
        assert!(
            behavior::apply_behavior_request(owner.resource, 0, Some(&body), &request, &author)
                .is_err()
        );
        request.arguments.insert(
            "behavior.transform_component".parse().unwrap(),
            SemanticValue::Text(component.into()),
        );
        let foreign = TransformAuthorHost {
            document: ids.next_raw(),
            object: author.object,
        };
        request.arguments.insert(
            "behavior.target".parse().unwrap(),
            SemanticValue::Reference(Box::new(foreign.target())),
        );
        assert!(
            behavior::apply_behavior_request(owner.resource, 0, Some(&body), &request, &author)
                .is_err()
        );
        assert_eq!(
            body.definition.graphs[0].data.nodes.len(),
            1,
            "failed candidates never mutate the input"
        );
    }
}
impl Host for FakeHost {
    fn publish_messages(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        self.messages.extend(messages);
        Ok(())
    }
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
        let values = self
            .transform
            .unwrap_or([[1., 2., 3.], [4., 5., 6.], [7., 8., 9.]]);
        Ok(["translation", "rotation_euler_degrees", "scale"]
            .into_iter()
            .zip(values)
            .map(|(name, value)| (name.into(), Value::Vector(value)))
            .collect())
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        if operation == HostOperation::SceneSetTransform {
            let mut values = [[0.; 3]; 3];
            for (index, name) in ["translation", "rotation_euler_degrees", "scale"]
                .into_iter()
                .enumerate()
            {
                let Value::Vector(value) = args[name] else {
                    return Err("vector required".into());
                };
                values[index] = value;
            }
            self.transform = Some(values);
            self.epoch += 1;
            return Ok(BTreeMap::new());
        }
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
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: vec![],
        id: g,
        name: "Events".into(),
        data: GraphData::default(),
    });
    def.main_event_graph = Some(g);
    for index in 0..2 {
        /* def.graphs.push(GraphDefinition {
            locals: Vec::new(),
            id: g,
            name: format!("event{index}"),
            data: GraphData::default(),
        }); */
        let event = ids.generate();
        def.events.push(EventDeclaration {
            host_event: None,
            entry: None,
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
        def.main_event_graph = Some(g);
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
        locals: Vec::new(),
        id: g,
        name: "main".into(),
        data: GraphData::default(),
    });
    let event = ids.generate();
    let p = ids.generate();
    def.events.push(EventDeclaration {
        host_event: None,
        entry: None,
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

fn shared_event_parameter_fixture() -> (
    SequenceIdGenerator,
    BlueprintDefinition,
    SourceOwner,
    GraphId,
    PortId,
    VariableId,
) {
    let (mut ids, mut def, owner) = fixture();
    let graph = ids.generate();
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "Main events".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let variable = ids.generate();
    def.variables.push(VariableDeclaration {
        id: variable,
        name: "value".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    def.main_event_graph = Some(graph);
    let port = ids.generate();
    for index in 0..2 {
        let event = ids.generate();
        def.events.push(EventDeclaration {
            host_event: None,
            entry: None,
            id: event,
            name: if index == 0 { "Click" } else { "ValueChanged" }.into(),
            parameters: if index == 0 {
                vec![]
            } else {
                vec![PortDeclaration {
                    id: port,
                    name: "value".into(),
                    data_type: PinType::Number,
                }]
            },
        });
        let entry = add(&mut ids, &mut def, graph, T::BeginPlay);
        let set = add(&mut ids, &mut def, graph, T::SetVariable);
        author_signature::configure_node(
            &mut def,
            graph,
            set,
            NodeProperty::Variable(Some(variable)),
            &[],
        )
        .unwrap();
        wire(&mut def, graph, entry, "then", set, "exec");
        def.handlers.push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry,
            target: None,
            host_event: "behavior.custom".into(),
        });
        let value = if index == 0 {
            add(&mut ids, &mut def, graph, T::Float)
        } else {
            let parameter = add(&mut ids, &mut def, graph, T::EventParameter);
            author_signature::configure_node(
                &mut def,
                graph,
                parameter,
                NodeProperty::Parameter(Some(port)),
                &[],
            )
            .unwrap();
            let sum = add(&mut ids, &mut def, graph, T::Add);
            let one = add(&mut ids, &mut def, graph, T::Float);
            wire(&mut def, graph, parameter, "out", sum, "a");
            wire(&mut def, graph, one, "value", sum, "b");
            wire(&mut def, graph, sum, "result", set, "value");
            continue;
        };
        wire(&mut def, graph, value, "value", set, "value");
    }
    (ids, def, owner, graph, port, variable)
}

#[test]
fn shared_graph_event_parameters_compile_and_execute_only_their_own_entry() {
    let (mut ids, def, owner, graph, port, variable) = shared_event_parameter_fixture();
    let before = def.clone();
    let program = Arc::new(compile(&def, owner, CompileModuleKind::Ui).unwrap());
    assert_eq!(program.graphs.len(), 1);
    assert!(program.entries.values().all(|entry| entry.graph == graph));
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Float(0.));
    for (handler, arguments, expected) in [
        (def.handlers[0].id, BTreeMap::new(), 1.),
        (
            def.handlers[1].id,
            BTreeMap::from([(port, Value::Float(12.5))]),
            13.5,
        ),
        (def.handlers[0].id, BTreeMap::new(), 1.),
    ] {
        let mut invocation = ProgramInvocation::new(
            program.clone(),
            EntryKey::Handler(handler),
            scope(&mut ids),
            arguments,
            ExecutionLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            invocation.step(&mut host, 1024).state,
            InvocationState::Completed(_)
        ));
        assert_eq!(host.variables[&variable], Value::Float(expected));
    }
    assert_eq!(host.epoch, 3, "each event performs exactly its own write");
    assert_eq!(
        def, before,
        "compilation and execution do not edit author data"
    );
}

#[test]
fn shared_graph_rejects_another_events_parameter_through_transitive_data_dependencies() {
    let (_, mut def, owner, graph, _, _) = shared_event_parameter_fixture();
    let sum = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == T::Add)
        .unwrap()
        .id;
    let sets: Vec<_> = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|n| n.template == T::SetVariable)
        .map(|n| n.id)
        .collect();
    let input = pin(&def, graph, sets[0], "value");
    def.graphs[0]
        .data
        .connections
        .retain(|edge| edge.to_pin != input);
    wire(&mut def, graph, sum, "result", sets[0], "value");
    let parameter = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == T::EventParameter)
        .unwrap()
        .id;
    let error = compile(&def, owner, CompileModuleKind::Ui).unwrap_err();
    assert_eq!(error.graph, Some(graph));
    assert_eq!(error.node, Some(parameter));
    assert!(error.message.contains("this execution entry"));
}

#[test]
fn shared_graph_rejects_parameter_leak_when_event_flows_join() {
    let (_, mut def, owner, graph, _, _) = shared_event_parameter_fixture();
    let sets: Vec<_> = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|n| n.template == T::SetVariable)
        .map(|n| n.id)
        .collect();
    let click = def.handlers[0].entry;
    let output = pin(&def, graph, click, "then");
    def.graphs[0]
        .data
        .connections
        .retain(|edge| edge.from_pin != output);
    wire(&mut def, graph, click, "then", sets[1], "exec");
    assert!(
        compile(&def, owner, CompileModuleKind::Ui)
            .unwrap_err()
            .message
            .contains("this execution entry")
    );
}

#[test]
fn shared_graph_parameter_remains_valid_after_an_async_delay() {
    let (mut ids, mut def, owner, graph, port, variable) = shared_event_parameter_fixture();
    let changed = def.handlers[1].entry;
    let set = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|n| n.template == T::SetVariable)
        .nth(1)
        .unwrap()
        .id;
    let output = pin(&def, graph, changed, "then");
    def.graphs[0]
        .data
        .connections
        .retain(|edge| edge.from_pin != output);
    let delay = add(&mut ids, &mut def, graph, T::Delay);
    wire(&mut def, graph, changed, "then", delay, "exec");
    wire(&mut def, graph, delay, "completed", set, "exec");
    let program = Arc::new(compile(&def, owner, CompileModuleKind::Ui).unwrap());
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Float(0.));
    let mut invocation = ProgramInvocation::new(
        program,
        EntryKey::Handler(def.handlers[1].id),
        scope(&mut ids),
        BTreeMap::from([(port, Value::Float(5.))]),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        invocation.step(&mut host, 1024).state,
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    assert_eq!(host.variables[&variable], Value::Float(0.));
    invocation.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(
        invocation.step(&mut host, 1024).state,
        InvocationState::Completed(_)
    ));
    assert_eq!(host.variables[&variable], Value::Float(6.));
}

#[test]
fn shared_graph_unconnected_parameter_does_not_block_an_unrelated_event() {
    let (_, mut def, owner, graph, _, _) = shared_event_parameter_fixture();
    let parameter = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == T::EventParameter)
        .unwrap()
        .id;
    let output = pin(&def, graph, parameter, "out");
    def.graphs[0]
        .data
        .connections
        .retain(|edge| edge.from_pin != output);
    // Add uses the existing scalar default for this now-unconnected input.
    let before = def.clone();
    assert_eq!(
        compile(&def, owner, CompileModuleKind::Ui)
            .unwrap()
            .entries
            .len(),
        2
    );
    assert_eq!(def, before);
}
#[test]
fn incomplete_program_is_saveable_but_not_executable() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: g,
        name: "main".into(),
        data: GraphData::default(),
    });
    add(&mut ids, &mut def, g, T::BeginPlay);
    let node = add(&mut ids, &mut def, g, T::GetVariable);
    def.validate(Default::default()).unwrap();

    assert!(
        compile(&def, owner, CompileModuleKind::Blueprint { main_graph: g })
            .unwrap_err()
            .message
            .contains("no selected")
    );
    let document = AuthorProgramFixture {
        slot_id: cell_id::SystemIdGenerator.generate(),
        schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
        behavior: EmbeddedBehavior {
            definition: def.clone(),
            slot: BehaviorSlot::default(),
        },
        main_graph: g,
    };
    let bytes = fixture_encode(&document).unwrap();
    assert_eq!(fixture_decode(&bytes).unwrap(), document);

    def.graphs[0].data.nodes.retain(|n| n.id != node);
}

#[test]
fn functions_reject_transitive_waits_and_recursive_calls() {
    let (mut ids, mut def, owner) = fixture();
    let a = ids.generate();
    let b = ids.generate();
    for g in [a, b] {
        def.graphs.push(GraphDefinition {
            locals: Vec::new(),
            id: g,
            name: g.to_string(),
            data: GraphData::default(),
        });
    }
    let ea = ids.generate();
    let eb = ids.generate();
    for (id, g) in [(ea, a), (eb, b)] {
        def.interfaces.push(InterfaceDeclaration {
            purity: Default::default(),
            visibility: Default::default(),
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
    for export in [ea, eb] {
        blueprint_editor::function_layout::initialize_function(&mut def, export).unwrap();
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
    let cycle = compile(&def, owner, CompileModuleKind::Ui).unwrap_err();
    assert_eq!(cycle.graph, Some(b));
    assert_eq!(cycle.node, Some(recursive));
    assert!(cycle.message.contains(&format!("{eb} → {ea}")));
    def.graphs
        .iter_mut()
        .find(|g| g.id == b)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == recursive)
        .unwrap()
        .enabled = false;
    compile(&def, owner, CompileModuleKind::Ui).unwrap();
}
#[test]
fn host_catalog_is_typed_and_dynamic_geometry_scales_to_actual_ports() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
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
        std::slice::from_ref(&spec),
    )
    .unwrap();
    let node = &def.graph(g).unwrap().nodes[0];
    assert_eq!(node.dynamic_pins.len(), 24);
    assert!(def.graph(g).unwrap().node_presentation(node).size[1] >= 70. + 24. * 26.);
    assert!(
        compile(&def, owner, CompileModuleKind::Ui)
            .unwrap_err()
            .message
            .contains("unavailable")
    );
    let program = compile_definition(CompileDefinitionInput {
        library_catalog: &[],
        owner,
        definition: &def,
        source: fixture_source(owner),
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: std::slice::from_ref(&spec),
        module: CompileModuleKind::Ui,
    })
    .unwrap();
    assert_eq!(program.required_specs, vec![spec]);
    let runtime = program.graphs[&g].nodes.values().next().unwrap();
    assert_eq!(runtime.outputs.len(), 24);
    assert_eq!(program.sources.pins.len(), 24);
}
#[test]
fn function_returns_all_named_outputs_and_maps_parameter_and_defaults_to_author_ports() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: g,
        name: "function".into(),
        data: GraphData::default(),
    });
    let export = ids.generate();
    let input = ids.generate();
    let output_a = ids.generate();
    let output_b = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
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
    blueprint_editor::function_layout::initialize_function(&mut def, export).unwrap();
    let entry = def
        .graph(g)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == T::FunctionEntry)
        .unwrap()
        .id;
    let ret = def
        .graph(g)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == T::Return)
        .unwrap()
        .id;
    let text = add(&mut ids, &mut def, g, T::String);
    author_signature::configure_node(&mut def, g, ret, NodeProperty::Export(Some(export)), &[])
        .unwrap();
    wire(
        &mut def,
        g,
        entry,
        &input.to_string(),
        ret,
        &output_a.to_string(),
    );
    wire(&mut def, g, text, "value", ret, &output_b.to_string());
    let program = Arc::new(compile(&def, owner, CompileModuleKind::Ui).unwrap());
    let source = &program.sources.pins[&(g, format!("editor_{entry}_event_{input}"), "out".into())];
    assert_eq!(source.node, Some(entry));
    assert_eq!(source.port, Some(input));
    assert_eq!(source.pin, Some(pin(&def, g, entry, &input.to_string())));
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
fn current_program_and_fragment_reject_incomplete_symbol_transfer() {
    let (mut ids, mut def, _) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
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
        library_bindings: None,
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
fn current_program_roundtrips_all_templates_and_static_pin_inventory() {
    let (mut ids, mut def, _) = fixture();
    let g = ids.generate();
    def.main_event_graph = Some(g);
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: g,
        name: "templates".into(),
        data: GraphData::default(),
    });
    for template in T::ALL {
        if template == T::FunctionEntry {
            continue;
        }
        let entry = add(&mut ids, &mut def, g, template);
        if template == T::InputEvent {
            for phase in [BlueprintInputPhase::Pressed, BlueprintInputPhase::Released] {
                let edge = BlueprintInputEvent {
                    input: BlueprintInput::Keyboard(BlueprintKey::Enter),
                    phase,
                    modifiers: Default::default(),
                };
                let event = ids.generate();
                def.events.push(EventDeclaration {
                    id: event,
                    name: edge.label(),
                    parameters: vec![],
                    host_event: Some(edge.host_event()),
                    entry: Some(entry),
                });
                def.handlers.push(EventHandlerDeclaration {
                    id: ids.generate(),
                    graph: g,
                    event,
                    entry,
                    target: None,
                    host_event: edge.host_event(),
                });
            }
        }
    }
    let callable = ids.generate();
    let export = ids.generate();
    def.graphs.push(GraphDefinition {
        id: callable,
        name: "Declared function".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Declared function".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![],
        graph: Some(callable),
        variable: None,
        event: None,
    });
    blueprint_editor::function_layout::initialize_function(&mut def, export).unwrap();
    let program = BlueprintProgramDocument {
        schema_id: "cell.blueprint_program".into(),
        schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
        attachment: BehaviorAttachment {
            slot_id: ids.generate(),
            source: BehaviorSource::Inline {
                definition: Box::new(def),
            },
            slot: BehaviorSlot::default(),
        },
        main_graph: g,
    };
    let bytes = encode_program(&program).unwrap();
    assert_eq!(decode_program(&bytes).unwrap(), program);
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        json["attachment"]["source"],
        serde_json::json!({
            "kind": "inline",
            "definition": program.attachment.inline_definition().unwrap(),
        }),
        "indirect definition storage must preserve the inline source wire shape",
    );
    let nodes = json["attachment"]["source"]["definition"]["graphs"][0]["data"]["nodes"]
        .as_array()
        .unwrap();
    assert_eq!(nodes.len(), T::ALL.len() - 1);
    assert!(
        program
            .attachment
            .inline_definition()
            .unwrap()
            .graph(callable)
            .unwrap()
            .nodes
            .iter()
            .any(|node| node.template == T::FunctionEntry)
    );
    for template in T::BASIC_ALL {
        let tag = serde_json::to_value(template).unwrap();
        let node = nodes
            .iter()
            .find(|node| node["template"] == tag)
            .unwrap_or_else(|| panic!("缺少模板 {template:?}"));
        let expected = (template.has_editable_flow_outputs()
            || matches!(template, T::Timeline | T::MathExpression))
        .then(|| serde_json::to_value(template.pins()).unwrap());
        assert_eq!(node.get("dynamic_pins"), expected.as_ref(), "{template:?}");
    }
}

#[test]
fn actual_host_three_outputs_reuse_one_query_and_code_keeps_abstract_binding() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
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
        purity: Default::default(),
        visibility: Default::default(),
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
    blueprint_editor::function_layout::initialize_function(&mut def, export).unwrap();
    let get = add(&mut ids, &mut def, g, T::GetBinding);
    let query = add(&mut ids, &mut def, g, T::HostQuery);
    let ret = def
        .graph(g)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == T::Return)
        .unwrap()
        .id;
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
    wire(&mut def, g, get, "out", query, "target");
    for (id, name) in out_ids.iter().zip(names) {
        wire(&mut def, g, query, name, ret, &id.to_string());
    }
    let required_bindings = BTreeMap::from([(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::Entity,
        },
    )]);
    let program = Arc::new(
        compile_definition(CompileDefinitionInput {
            library_catalog: &[],
            owner,
            definition: &def,
            source: fixture_source(owner),
            imports: &BTreeMap::new(),
            required_bindings: &required_bindings,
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
    assert_eq!(program.required_bindings, required_bindings);
    assert!(program.bindings.is_empty());
    for name in names {
        assert_eq!(
            program.sources.pins[&(g, format!("editor_{query}"), name.into())].pin,
            Some(pin(&def, g, query, name))
        );
    }
}
#[test]
fn maximum_interface_signature_supports_both_256_port_groups_independently_of_geometry() {
    let (mut ids, mut def, _) = fixture();
    let callee = ids.generate();
    let caller = ids.generate();
    for g in [callee, caller] {
        def.graphs.push(GraphDefinition {
            locals: Vec::new(),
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
        purity: Default::default(),
        visibility: Default::default(),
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
    let id = data.nodes[0].id;
    let mut layout = data.node_presentation(&data.nodes[0]);
    assert!(layout.size[1] >= 70. + 257. * 26.);
    layout.size[1] = 152.;
    let mut small = data.clone();
    small.presentation.nodes.insert(id, layout);
    small.nodes[0].validate().unwrap();
    small.validate(Default::default()).unwrap();
    small.presentation.nodes.get_mut(&id).unwrap().size[1] = f32::NAN;
    small.nodes[0].validate().unwrap();
    assert!(small.validate(Default::default()).is_err());
}
#[test]
fn nullable_handle_resource_defaults_roundtrip_and_require_abstract_binding_contracts() {
    for ty in [PinType::Handle, PinType::Resource] {
        let (mut ids, mut def, owner) = fixture();
        let g = ids.generate();
        def.graphs.push(GraphDefinition {
            locals: Vec::new(),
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
        let document = AuthorProgramFixture {
            slot_id: cell_id::SystemIdGenerator.generate(),
            schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
            behavior: EmbeddedBehavior {
                definition: def.clone(),
                slot: BehaviorSlot::default(),
            },
            main_graph: g,
        };
        let bytes = fixture_encode(&document).unwrap();
        assert_eq!(fixture_decode(&bytes).unwrap(), document);

        let runtime_ty = if ty == PinType::Handle {
            ValueType::Handle
        } else {
            ValueType::Resource
        };
        let requirement = if ty == PinType::Handle {
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            }
        } else {
            CompiledBindingRequirement::Resource {
                resource_kind: ResourceKind::Texture,
            }
        };
        let required = BTreeMap::from([(binding, requirement)]);
        let compile_defaults = |definition: &BlueprintDefinition| {
            compile_definition(CompileDefinitionInput {
                library_catalog: &[],
                owner,
                source: fixture_source(owner),
                definition,
                required_bindings: &required,
                imports: &BTreeMap::new(),
                host_specs: &[],
                module: CompileModuleKind::Blueprint { main_graph: g },
            })
            .unwrap()
        };
        let program = compile_defaults(&def);
        assert_eq!(
            program.variables[&variable],
            (runtime_ty.clone(), Value::None)
        );
        assert!(program.variable_bindings.is_empty());
        assert!(program.bindings.is_empty());
        assert_eq!(program.required_bindings, required);
        def.variables[0].default = AuthorValue::Binding(binding);
        let bound_default = compile_defaults(&def);
        assert_eq!(
            bound_default.variables[&variable],
            (runtime_ty.clone(), Value::None)
        );
        assert_eq!(bound_default.variable_bindings[&variable], binding);
        assert!(
            bound_default.bindings.is_empty(),
            "code must not carry concrete objects"
        );
        assert!(
            Value::Object("fake-id".into())
                .cast_to(&runtime_ty)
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
            locals: Vec::new(),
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
        purity: Default::default(),
        visibility: Default::default(),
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
    let doc = AuthorProgramFixture {
        slot_id: cell_id::SystemIdGenerator.generate(),
        schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
        behavior: EmbeddedBehavior {
            definition: copied.definition,
            slot: BehaviorSlot::default(),
        },
        main_graph: map.graphs[&caller],
    };
    assert_eq!(fixture_decode(&fixture_encode(&doc).unwrap()).unwrap(), doc);
}
#[test]
fn slot_initial_value_aggregate_is_checked_at_the_current_attachment_boundary() {
    let (mut ids, mut def, _) = fixture();
    let mut slot = BehaviorSlot::<(), ()>::default();
    for i in 0..17 {
        let variable = ids.generate();
        def.variables.push(VariableDeclaration {
            id: variable,
            name: format!("value{i}"),
            data_type: PinType::String,
            default: AuthorValue::String(String::new()),
        });
        slot.initial_values
            .insert(variable, AuthorValue::String("x".repeat(1024 * 1024)));
    }
    let attachment = BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition: def,
            slot,
        },
    );
    assert_eq!(
        attachment.validate_resolved(attachment.inline_definition().unwrap(), Default::default()),
        Err(DefinitionError::Budget)
    );
}

#[test]
fn compile_author_default_aggregate_is_checked_before_materializing_runtime_defaults() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
        id: g,
        name: "budget".into(),
        data: GraphData::default(),
    });
    add(&mut ids, &mut def, g, T::BeginPlay);
    for i in 0..17 {
        let variable = ids.generate();
        def.variables.push(VariableDeclaration {
            id: variable,
            name: format!("value{i}"),
            data_type: PinType::String,
            default: AuthorValue::String("x".repeat(1024 * 1024)),
        });
    }
    let error = compile_definition(CompileDefinitionInput {
        library_catalog: &[],
        owner,
        definition: &def,
        source: fixture_source(owner),
        imports: &BTreeMap::new(),
        required_bindings: &BTreeMap::new(),
        host_specs: &[],
        module: CompileModuleKind::Blueprint { main_graph: g },
    })
    .unwrap_err();
    assert_eq!(error.message, DefinitionError::Budget.to_string());
}
#[test]
fn synthetic_property_defaults_have_exact_author_node_and_pin_sources() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: Vec::new(),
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

#[test]
fn branch_fan_in_and_delay_back_edge_compile_and_suspend_each_cycle() {
    let (mut ids, mut def, owner) = fixture();
    let g = ids.generate();
    def.graphs.push(GraphDefinition {
        id: g,
        name: "Cycle".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let begin = add(&mut ids, &mut def, g, T::BeginPlay);
    let branch = add(&mut ids, &mut def, g, T::Branch);
    let a = add(&mut ids, &mut def, g, T::PrintString);
    let b = add(&mut ids, &mut def, g, T::PrintString);
    let delay = add(&mut ids, &mut def, g, T::Delay);
    wire(&mut def, g, begin, "then", branch, "exec");
    wire(&mut def, g, branch, "true", a, "exec");
    wire(&mut def, g, branch, "false", b, "exec");
    wire(&mut def, g, a, "then", delay, "exec");
    wire(&mut def, g, b, "then", delay, "exec");
    wire(&mut def, g, delay, "completed", branch, "exec");
    for condition in [false, true] {
        def.graphs[0]
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == branch)
            .unwrap()
            .property = NodeProperty::Boolean(condition);
        let program =
            Arc::new(compile(&def, owner, CompileModuleKind::Blueprint { main_graph: g }).unwrap());
        let mut invocation = ProgramInvocation::new(
            program.clone(),
            program.startup[0],
            scope(&mut ids),
            NamedValues::new(),
            ExecutionLimits::default(),
        )
        .unwrap();
        let mut host = FakeHost::default();
        for _ in 0..3 {
            assert!(matches!(
                invocation.step(&mut host, 1024).state,
                InvocationState::Suspended(Suspension::Delay(_))
            ));
            invocation.resume(ResumePayload::DelayElapsed).unwrap();
        }
        let executed = if condition { a } else { b };
        assert!(!host.messages.is_empty());
        assert!(
            host.messages
                .iter()
                .all(|message| message.source.node == Some(executed))
        );
        assert_eq!(
            host.messages
                .iter()
                .filter(|m| m.channel == RuntimeMessageChannel::Screen)
                .count(),
            3
        );
    }
}

fn direct_event_output_fixture() -> (
    SequenceIdGenerator,
    BlueprintDefinition,
    SourceOwner,
    GraphId,
    PortId,
    VariableId,
) {
    let (ids, mut def, owner, graph, port, variable) = shared_event_parameter_fixture();
    let entry = def.handlers[1].entry;
    let then_pin = pin(&def, graph, entry, "then");
    let edges = def.graph(graph).unwrap().connections.clone();
    blueprint_editor::author_signature::configure_node(
        &mut def,
        graph,
        entry,
        NodeProperty::None,
        &[],
    )
    .unwrap();
    assert_eq!(pin(&def, graph, entry, "then"), then_pin);
    assert_eq!(def.graph(graph).unwrap().connections, edges);
    let parameter = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == T::EventParameter)
        .unwrap()
        .id;
    let output = pin(&def, graph, entry, &port.to_string());
    let data = &mut def.graphs[0].data;
    for edge in &mut data.connections {
        if edge.from_node == parameter {
            edge.from_node = entry;
            edge.from_pin = output;
        }
    }
    data.nodes.retain(|node| node.id != parameter);
    data.presentation.nodes.remove(&parameter);

    def.validate(Default::default()).unwrap();
    (ids, def, owner, graph, port, variable)
}
#[test]
fn direct_event_output_preserves_identity_executes_payload_and_maps_source() {
    let (mut ids, def, owner, graph, port, variable) = direct_event_output_fixture();
    let entry = def.handlers[1].entry;
    let compiled = compile(&def, owner, CompileModuleKind::Ui).unwrap();
    let source = compiled
        .sources
        .nodes
        .iter()
        .find(|((_, runtime), _)| runtime.ends_with(&format!("_event_{port}")))
        .unwrap()
        .1;
    assert_eq!(source.node, Some(entry));
    assert_eq!(source.pin, Some(pin(&def, graph, entry, &port.to_string())));
    assert_eq!(source.port, Some(port));
    let program = Arc::new(compiled);
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Float(0.));
    for (handler, args, expected) in [
        (
            def.handlers[1].id,
            BTreeMap::from([(port, Value::Float(12.5))]),
            13.5,
        ),
        (def.handlers[0].id, BTreeMap::new(), 1.),
    ] {
        let mut invocation = ProgramInvocation::new(
            program.clone(),
            EntryKey::Handler(handler),
            scope(&mut ids),
            args,
            ExecutionLimits::default(),
        )
        .unwrap();
        assert!(matches!(
            invocation.step(&mut host, 1024).state,
            InvocationState::Completed(_)
        ));
        assert_eq!(host.variables[&variable], Value::Float(expected));
    }
    let behavior = EmbeddedBehavior::<(), ()> {
        definition: def.clone(),
        slot: BehaviorSlot::default(),
    };
    let remapped = BehaviorIdentityMap::for_namespace(ids.next_raw(), &def)
        .unwrap()
        .apply(&behavior)
        .unwrap();
    remapped.definition.validate(Default::default()).unwrap();
    let roundtrip: BlueprintDefinition =
        serde_json::from_slice(&serde_json::to_vec(&def).unwrap()).unwrap();
    assert_eq!(roundtrip, def);
}
#[test]
fn direct_event_output_rejects_other_entry_and_keeps_payload_through_delay() {
    let (mut ids, mut def, owner, graph, port, variable) = direct_event_output_fixture();
    let sum = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == T::Add)
        .unwrap()
        .id;
    let sets: Vec<_> = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .filter(|node| node.template == T::SetVariable)
        .map(|node| node.id)
        .collect();
    let mut invalid = def.clone();
    let input = pin(&invalid, graph, sets[0], "value");
    invalid.graphs[0]
        .data
        .connections
        .retain(|edge| edge.to_pin != input);
    wire(&mut invalid, graph, sum, "result", sets[0], "value");
    assert!(
        compile(&invalid, owner, CompileModuleKind::Ui)
            .unwrap_err()
            .message
            .contains("this execution entry")
    );
    let entry = def.handlers[1].entry;
    let output = pin(&def, graph, entry, "then");
    def.graphs[0]
        .data
        .connections
        .retain(|edge| edge.from_pin != output);
    let delay = add(&mut ids, &mut def, graph, T::Delay);
    wire(&mut def, graph, entry, "then", delay, "exec");
    wire(&mut def, graph, delay, "completed", sets[1], "exec");
    let mut host = FakeHost::default();
    host.variables.insert(variable, Value::Float(0.));
    let mut invocation = ProgramInvocation::new(
        Arc::new(compile(&def, owner, CompileModuleKind::Ui).unwrap()),
        EntryKey::Handler(def.handlers[1].id),
        scope(&mut ids),
        BTreeMap::from([(port, Value::Float(5.))]),
        ExecutionLimits::default(),
    )
    .unwrap();
    assert!(matches!(
        invocation.step(&mut host, 1024).state,
        InvocationState::Suspended(Suspension::Delay(_))
    ));
    invocation.resume(ResumePayload::DelayElapsed).unwrap();
    assert!(matches!(
        invocation.step(&mut host, 1024).state,
        InvocationState::Completed(_)
    ));
    assert_eq!(host.variables[&variable], Value::Float(6.));
}

#[test]
fn generic_signature_refresh_keeps_parameterless_start_inventory() {
    let (mut ids, mut def, _) = fixture();
    let graph = ids.generate();
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "Parameterless entry".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let entry = add(&mut ids, &mut def, graph, T::BeginPlay);
    let before = def.clone();
    author_signature::configure_node(&mut def, graph, entry, NodeProperty::None, &[]).unwrap();
    assert_eq!(def, before);
}

#[test]
fn direct_event_value_prints_numeric_payload_through_host_message_channel() {
    let (mut ids, mut definition, owner) = fixture();
    let graph = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Value event".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    let port = ids.generate();
    let event = ids.generate();
    let begin = add(&mut ids, &mut definition, graph, T::BeginPlay);
    let print = add(&mut ids, &mut definition, graph, T::PrintString);
    let handler = ids.generate();
    definition.events.push(EventDeclaration {
        id: event,
        name: "ValueChanged".into(),
        host_event: None,
        entry: None,
        parameters: vec![PortDeclaration {
            id: port,
            name: "value".into(),
            data_type: PinType::Number,
        }],
    });
    definition.main_event_graph = Some(graph);
    definition.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph,
        entry: begin,
        target: None,
        host_event: "behavior.custom".into(),
    });
    blueprint_editor::author_signature::configure_node(
        &mut definition,
        graph,
        begin,
        NodeProperty::None,
        &[],
    )
    .unwrap();
    wire(&mut definition, graph, begin, "then", print, "exec");
    wire(
        &mut definition,
        graph,
        begin,
        &port.to_string(),
        print,
        "value",
    );
    let program = Arc::new(compile(&definition, owner, CompileModuleKind::Ui).unwrap());
    let mut invocation = ProgramInvocation::new(
        program,
        EntryKey::Handler(handler),
        scope(&mut ids),
        BTreeMap::from([(port, Value::Float(0.375))]),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        invocation.step(&mut host, 1024).state,
        InvocationState::Completed(_)
    ));
    assert!(
        host.messages
            .iter()
            .any(|message| message.channel == RuntimeMessageChannel::Screen
                && message.text == "0.375"
                && message.source.node == Some(print))
    );
}

#[test]
fn empty_public_inventory_and_zero_port_interface_are_valid_typed_programs() {
    let (mut ids, mut definition, owner) = fixture();
    let empty = compile(&definition, owner, CompileModuleKind::Ui).unwrap();
    assert!(empty.public_signatures.is_empty());
    assert_eq!(empty.definition_source, Some(fixture_source(owner)));
    let graph = ids.generate();
    definition.graphs.push(GraphDefinition {
        locals: vec![],
        id: graph,
        name: "No arguments".into(),
        data: GraphData::default(),
    });
    add(&mut ids, &mut definition, graph, T::BeginPlay);
    let export = ids.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Invoke".into(),
        kind: InterfaceKind::Command,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let program = compile(&definition, owner, CompileModuleKind::Ui).unwrap();
    assert!(program.public_interfaces.contains_key(&export));
    let signature = &program.public_signatures[&export];
    assert!(signature.inputs.is_empty());
    assert!(signature.outputs.is_empty());
    assert_eq!(signature.definition_source, fixture_source(owner));
    program.validate().unwrap();
}
