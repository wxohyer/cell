//! Real VM and immutable InstanceBindingPlan/object registry; Host model is a
//! controlled scalar test double, not an application/Widget acceptance claim.
use super::*;
use blueprint::*;
use blueprint_definition::function_library::*;
use blueprint_definition::{BindingId, PortId};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
#[derive(Default)]
struct BoundHost {
    values: BTreeMap<RuntimeObjectHandle, f64>,
    seen: Vec<(RuntimeObjectHandle, OwnerLocalSource, u64, EffectCallId)>,
    fail_write: bool,
    deny: bool,
    plain: usize,
    aliases: BTreeMap<RuntimeObjectHandle, RuntimeObjectHandle>,
    commands: Vec<HostOperation>,
    fail_command: bool,
    animator_tickets: Vec<HostTaskHandle>,
}
impl HostDispatcher for BoundHost {
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.animator_tickets.push(ticket);
        Ok(ticket)
    }
    fn library_animator_task_operation(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        operation: LibraryAnimatorTaskOperation,
        context: &LibraryObjectContext<'_>,
    ) -> Result<f64, LibraryCallError> {
        assert_eq!(context.scope(), *scope);
        assert_eq!(context.call(), call);
        assert_eq!(context.binding(), binding);
        self.seen.push((
            context.object(),
            context.source(),
            context.state_epoch(),
            call.clone(),
        ));
        match operation {
            LibraryAnimatorTaskOperation::ReadSeconds => Ok(self.values[&context.object()]),
            LibraryAnimatorTaskOperation::SeekSeconds(value) => {
                if !(0.0..=1.0).contains(&value) {
                    return Err(LibraryCallError::new(
                        LibraryCallErrorKind::Input,
                        "test.animator.range",
                        "range",
                    ));
                }
                *self.values.get_mut(&context.object()).unwrap() = value;
                if self.fail_write {
                    Err(LibraryCallError::new(
                        LibraryCallErrorKind::Unavailable,
                        "test.animator.after_write",
                        "changed then failed",
                    ))
                } else {
                    Ok(0.0)
                }
            }
        }
    }

    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        _: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if self.deny {
            Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "test.denied",
                "denied",
            ))
        } else {
            Ok(())
        }
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == operation)
    }
    fn command(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        let Value::Handle(RuntimeHandle::Object(handle)) = args["target"] else {
            panic!("expected typed Animator target")
        };
        let actual = self.aliases.get(&handle).copied().unwrap_or(handle);
        self.commands.push(operation);
        *self.values.get_mut(&actual).unwrap() = 0.5;
        if self.fail_command {
            Err("model changed before failure".into())
        } else {
            Ok(Default::default())
        }
    }
    fn library_function(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
        _: LibraryHostPolicy,
    ) -> Result<NamedValues, LibraryCallError> {
        self.plain += 1;
        Err(LibraryCallError::unavailable())
    }
    fn library_bound_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        args: NamedValues,
        context: &LibraryObjectContext<'_>,
        _: LibraryHostPolicy,
    ) -> Result<NamedValues, LibraryCallError> {
        assert_eq!(context.scope(), *scope);
        assert_eq!(context.call(), call);
        assert_eq!(context.binding(), binding);
        assert_eq!(context.binding_id(), binding.context_target().unwrap());
        assert_eq!(context.source().owner, context.binding_owner());
        assert_eq!(context.object().owner, scope.owner);
        assert_eq!(
            context.object().kind,
            binding
                .spec()
                .host_context
                .unwrap()
                .bound_object_kind()
                .unwrap()
        );
        assert_eq!(context.source().kind, context.object().kind);
        assert_eq!(
            context.endpoint_source().project,
            context.binding_owner().project
        );
        assert_eq!(
            context.endpoint_source().resource,
            context.binding_owner().asset
        );
        assert_eq!(
            context.definition_source().resource.project,
            context.binding_owner().project
        );
        self.seen.push((
            context.object(),
            context.source(),
            context.state_epoch(),
            call.clone(),
        ));
        let actual = self
            .aliases
            .get(&context.object())
            .copied()
            .unwrap_or(context.object());
        let value = self
            .values
            .get_mut(&actual)
            .expect("proof selects the exact registered scalar model");
        if binding.is_write() {
            let Value::Float(number) = args.values().next().unwrap() else {
                panic!("expected Number")
            };
            *value = *number;
            if self.fail_write {
                return Err(LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "test.after_write",
                    "effect happened before failure",
                ));
            }
            Ok(Default::default())
        } else {
            Ok(BTreeMap::from([(
                *binding.outputs().keys().next().unwrap(),
                Value::Float(*value),
            )]))
        }
    }
}
struct Fixture {
    library: LibrarySpec,
    session: RunSession,
    host: BoundHost,
    instance: InstanceHandle,
    peer: Option<InstanceHandle>,
    binding: BindingId,
    target: RuntimeObjectHandle,
    other: RuntimeObjectHandle,
    source: OwnerLocalSource,
    read: Arc<CompiledLibraryCall>,
    query: EntryKey,
    effect: EntryKey,
    result: PortId,
}
fn resource(project: cell_id::CellId, kind: ResourceKind) -> FrozenResourceRef {
    FrozenResourceRef {
        project,
        resource: SystemIdGenerator.next_raw(),
        kind,
        version: ResourceVersion::Published {
            revision: SystemIdGenerator.next_raw(),
        },
    }
}
fn fixture() -> Fixture {
    fixture_with_sum(false)
}
fn fixture_with_sum(sum: bool) -> Fixture {
    fixture_for_context(
        sum,
        HostContextObjectKind::UiWidget,
        OwnerKind::Ui,
        ResourceKind::Ui,
    )
}
fn animator_fixture(sum: bool) -> Fixture {
    fixture_for_context(
        sum,
        HostContextObjectKind::Animator,
        OwnerKind::Scene,
        ResourceKind::Scene,
    )
}
fn fixture_for_context(
    sum: bool,
    context_kind: HostContextObjectKind,
    owner_kind: OwnerKind,
    endpoint_kind: ResourceKind,
) -> Fixture {
    fixture_model(sum, context_kind, owner_kind, endpoint_kind, None, false)
}
fn animator_command_fixture(operation: HostOperation) -> Fixture {
    fixture_model(
        false,
        HostContextObjectKind::Animator,
        OwnerKind::Scene,
        ResourceKind::Scene,
        Some(operation),
        true,
    )
}
fn fixture_model(
    sum: bool,
    context_kind: HostContextObjectKind,
    owner_kind: OwnerKind,
    endpoint_kind: ResourceKind,
    command: Option<HostOperation>,
    shared: bool,
) -> Fixture {
    fixture_model_async(
        sum,
        context_kind,
        owner_kind,
        endpoint_kind,
        command,
        shared,
        false,
    )
}
fn fixture_model_async(
    sum: bool,
    context_kind: HostContextObjectKind,
    owner_kind: OwnerKind,
    endpoint_kind: ResourceKind,
    command: Option<HostOperation>,
    shared: bool,
    asynchronous: bool,
) -> Fixture {
    let mut ids = SystemIdGenerator;
    let project = ids.next_raw();
    let code = resource(project, ResourceKind::BlueprintLibrary);
    let endpoint = resource(project, endpoint_kind);
    let definition_source = DefinitionSourceKey {
        resource: code,
        definition: ids.generate(),
    };
    let owner_source = SourceOwner {
        project,
        resource: code.resource,
        definition: definition_source.definition,
    };
    let binding: BindingId = ids.generate();
    let field = |key: &str| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let spec = |id: &str, effect: CallableEffect| CallableSpec {
        id: id.into(),
        version: "1.0.0".into(),
        name: "same name".into(),
        category: "test".into(),
        description: String::new(),
        effect: if asynchronous {
            CallableEffect::Write
        } else {
            effect
        },
        call_kind: if asynchronous {
            CallableKind::Task
        } else {
            CallableKind::Function
        },
        determinism: CallableDeterminism::Unspecified,
        query_epoch: if !asynchronous && effect == CallableEffect::Query {
            QueryEpoch::HostEpoch
        } else {
            QueryEpoch::None
        },
        state_model: CallableStateModel::Invocation,
        host_context: Some(HostContextSpec::BoundObject {
            object_kind: context_kind,
        }),
        inputs: if effect == CallableEffect::Write {
            vec![field("value")]
        } else {
            vec![]
        },
        outputs: if effect == CallableEffect::Query {
            vec![field("value")]
        } else {
            vec![]
        },
        parameters: vec![],
        capabilities: vec![
            match (context_kind, effect) {
                (HostContextObjectKind::UiWidget, CallableEffect::Query) => "ui.get_value",
                (HostContextObjectKind::UiWidget, _) => "ui.set_value",
                (HostContextObjectKind::Animator, CallableEffect::Query) => "animator.get_phase",
                (HostContextObjectKind::Animator, _) => "animator.seek",
            }
            .into(),
        ],
        errors: vec![],
    };
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: if context_kind == HostContextObjectKind::Animator {
            "test.bound_animator".into()
        } else {
            "test.bound_ui".into()
        },
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: if context_kind == HostContextObjectKind::Animator {
            "Bound Animator".into()
        } else {
            "Bound UI".into()
        },
        description: String::new(),
        types: vec![],
        functions: vec![
            spec("read", CallableEffect::Query),
            spec("write", CallableEffect::Write),
        ],
    };
    let call = |id: &str| {
        let digest = cell_blueprint_function::contract_digest(&library, id).unwrap();
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: id.into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest.clone(),
            },
            implementation: if asynchronous {
                ImplementationRef::Wasm {
                    package_digest: format!("sha256:{}", "c".repeat(64)),
                    module_digest: format!("sha256:{}", "d".repeat(64)),
                    entry_key: if id == "read" { 0 } else { 1 },
                    abi_version: 1,
                    profile: ANIMATOR_TASK_WASM_PROFILE.into(),
                }
            } else {
                ImplementationRef::Builtin {
                    implementation_release: "bound-runtime-test-1".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                }
            },
        };
        Arc::new(
            CompiledLibraryCall::new_bound(
                reference,
                &library,
                &digest,
                Default::default(),
                binding,
            )
            .unwrap(),
        )
    };
    let read = call("read");
    let write = call("write");
    let mut program = CompiledProgram::new_with_source(owner_source, definition_source).unwrap();
    program.required_bindings.insert(
        binding,
        CompiledBindingRequirement::Local {
            object_kind: context_kind.object_kind(),
        },
    );
    program.required_library_calls = vec![read.clone(), write.clone()];
    let graph_id = ids.generate();
    let result: PortId = ids.generate();
    let query = EntryKey::Task(ids.generate());
    let effect = EntryKey::Task(ids.generate());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin_read", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "read",
        if asynchronous {
            NodeKind::LibraryTask { call: read.clone() }
        } else {
            NodeKind::LibraryFunction { call: read.clone() }
        },
    ));
    graph.add_node(Node::new(
        "return_read",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Float)]),
        },
    ));
    if asynchronous {
        graph
            .connect_execution("begin_read", "then", "read")
            .unwrap();
        graph
            .connect_execution("read", "completed", "return_read")
            .unwrap();
    } else {
        graph
            .connect_execution("begin_read", "then", "return_read")
            .unwrap();
    }
    if sum {
        graph.add_node(Node::new("sum", NodeKind::Add));
        let output = read.outputs().keys().next().unwrap().to_string();
        graph.connect("read", &output, "sum", "lhs").unwrap();
        graph.connect("read", &output, "sum", "rhs").unwrap();
        graph
            .connect("sum", "sum", "return_read", &result.to_string())
            .unwrap();
    } else {
        graph
            .connect(
                "read",
                &read.outputs().keys().next().unwrap().to_string(),
                "return_read",
                &result.to_string(),
            )
            .unwrap();
    }
    graph.add_node(Node::new("begin_write", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "write",
        if asynchronous {
            NodeKind::LibraryTask {
                call: write.clone(),
            }
        } else {
            NodeKind::LibraryFunction {
                call: write.clone(),
            }
        },
    ));
    graph.add_node(Node::new(
        "input",
        NodeKind::Const {
            value: Value::Float(if context_kind == HostContextObjectKind::Animator {
                0.5
            } else {
                19.
            }),
        },
    ));
    graph.add_node(Node::new(
        "return_write",
        NodeKind::Return {
            outputs: Default::default(),
        },
    ));
    graph
        .connect_execution("begin_write", "then", "write")
        .unwrap();
    graph
        .connect_execution(
            "write",
            if asynchronous { "completed" } else { "then" },
            "return_write",
        )
        .unwrap();
    graph
        .connect(
            "input",
            "out",
            "write",
            &write.inputs().keys().next().unwrap().to_string(),
        )
        .unwrap();
    if let Some(operation) = command {
        let spec = builtin_operation_specs()
            .into_iter()
            .find(|spec| spec.operation == operation)
            .unwrap();
        let mut node = Node::new(
            "write",
            NodeKind::HostCommand {
                operation,
                inputs: spec
                    .inputs
                    .iter()
                    .map(|port| (port.name.clone(), port.ty.clone()))
                    .collect(),
                outputs: Default::default(),
            },
        );
        node.execution_outputs
            .insert("then".into(), "return_write".into());
        graph.nodes.insert("write".into(), node);
        graph.add_node(Node::new(
            "animator",
            NodeKind::GetBinding {
                binding,
                ty: ValueType::Handle,
            },
        ));
        graph.connect("animator", "out", "write", "target").unwrap();
        for port in &spec.inputs {
            if port.name == "target" {
                continue;
            }
            let value = match port.ty {
                ValueType::Float => Value::Float(0.5),
                ValueType::Bool => Value::Bool(false),
                ValueType::Name => Value::Name("clip".into()),
                _ => panic!("unexpected Animator command field"),
            };
            let name = format!("command_{}", port.name);
            graph.add_node(Node::new(name.clone(), NodeKind::Const { value }));
            graph.connect(&name, "out", "write", &port.name).unwrap();
        }
        program.required_specs.push(spec);
    }
    for node in ["read", "write"] {
        program.sources.nodes.insert(
            (graph_id, node.into()),
            SourceLocation {
                owner: owner_source,
                graph: graph_id,
                node: Some(ids.generate()),
                pin: None,
                port: None,
            },
        );
    }
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        query,
        CompiledEntry {
            graph: graph_id,
            node: "begin_read".into(),
            inputs: vec![],
            outputs: vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Float,
            }],
        },
    );
    program.entries.insert(
        effect,
        CompiledEntry {
            graph: graph_id,
            node: "begin_write".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    session.freeze_resources(vec![code, endpoint]).unwrap();
    let owner = session.create_owner(owner_kind, None).unwrap();
    let site = BindingOwner {
        project,
        asset: endpoint.resource,
        slot: ids.generate(),
    };
    let source = OwnerLocalSource {
        owner: site,
        kind: context_kind.object_kind(),
        object: ids.next_raw(),
    };
    let other_source = OwnerLocalSource {
        object: ids.next_raw(),
        ..source
    };
    let target = session.register_binding_object(owner, source).unwrap();
    let other = session
        .register_binding_object(owner, other_source)
        .unwrap();
    let plan = InstanceBindingPlan {
        binding_owner: site,
        endpoint_source: endpoint,
        definition_source,
        bindings: BTreeMap::from([(binding, ResolvedBinding::Local(source))]),
        initial_values: Default::default(),
        variable_bindings: Default::default(),
        imports: Default::default(),
    };
    let mut host = BoundHost {
        values: BTreeMap::from([
            (
                target,
                if context_kind == HostContextObjectKind::Animator {
                    0.25
                } else {
                    4.
                },
            ),
            (other, 88.),
        ]),
        ..Default::default()
    };
    let instance = session
        .register_instance_plan(owner, Arc::new(program), plan, &host)
        .unwrap();
    let peer = if shared {
        let record = session.instance(instance).unwrap();
        let program = record.program.clone();
        let mut plan = record.binding_plan.clone().unwrap();
        plan.binding_owner.slot = ids.generate();
        let peer_source = OwnerLocalSource {
            owner: plan.binding_owner,
            ..source
        };
        plan.bindings
            .insert(binding, ResolvedBinding::Local(peer_source));
        let peer_target = session.register_binding_object(owner, peer_source).unwrap();
        host.aliases.insert(peer_target, target);
        Some(
            session
                .register_instance_plan(owner, program, plan, &host)
                .unwrap(),
        )
    } else {
        None
    };
    session.mount_owner(owner, &mut host).unwrap();
    Fixture {
        library,
        session,
        host,
        instance,
        peer,
        binding,
        target,
        other,
        source,
        read,
        query,
        effect,
        result,
    }
}
impl Fixture {
    fn start(&mut self, key: EntryKey) -> TaskId {
        self.session
            .start(self.instance, key, Default::default())
            .unwrap()
    }
    fn drain(&mut self) {
        for _ in 0..64 {
            self.session.tick(Duration::ZERO, &mut self.host).unwrap();
            if self.session.observe().tasks == 0 {
                return;
            }
        }
        panic!("real bound VM did not terminate");
    }
    fn scope(&self, task: TaskId) -> InvocationScope {
        self.session.scheduler.tasks[&task].scope
    }
    fn manual(
        &mut self,
        scope: InvocationScope,
        call: Arc<CompiledLibraryCall>,
    ) -> Result<NamedValues, LibraryCallError> {
        let effect = EffectCallId {
            invocation: scope.invocation,
            frame: SystemIdGenerator.generate(),
            node: "read".into(),
            ordinal: 1,
        };
        let mut bridge = crate::bridge::RuntimeHost {
            session: &mut self.session,
            dispatcher: &mut self.host,
        };
        Host::library_function(&mut bridge, &scope, &effect, &call, Default::default())
    }
}
#[test]
fn bound_object_real_vm_inflight_reads_exact_binding_and_write_uses_original_model() {
    let mut f = fixture();
    f.start(f.query);
    f.drain();
    assert_eq!(
        f.session.take_completed()[0].values[&f.result],
        Value::Float(4.)
    );
    assert_eq!(f.host.seen[0].0, f.target);
    assert_eq!(f.host.seen[0].1, f.source);
    assert_eq!(f.host.plain, 0);
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 19.);
    assert_eq!(f.host.values[&f.other], 88.);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
    assert_eq!(f.host.seen[1].2, 0);
    f.start(f.query);
    f.drain();
    assert_eq!(f.host.seen.last().unwrap().2, 1);
    assert_eq!(
        f.session.take_completed().last().unwrap().values[&f.result],
        Value::Float(19.)
    );
}
#[test]
fn bound_object_forged_external_scope_cannot_mint_proof() {
    let mut f = fixture();
    let fake = InvocationScope {
        run: f.session.run_id(),
        owner: f.instance.owner,
        instance: f.instance,
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    };
    assert_eq!(
        f.manual(fake, f.read.clone()).unwrap_err().kind,
        LibraryCallErrorKind::Protocol
    );
    assert!(f.host.seen.is_empty());
}
#[test]
fn bound_object_current_plan_registry_and_generations_are_not_substitutable() {
    for case in 0..12 {
        let mut f = fixture();
        let task = f.start(f.query);
        let scope = f.scope(task);
        match case {
            0 => {
                f.session
                    .objects
                    .get_mut(&f.target.object)
                    .unwrap()
                    .handle
                    .generation += 1
            }
            1 => {
                f.session
                    .objects
                    .get_mut(&f.target.object)
                    .unwrap()
                    .binding_source = Some(OwnerLocalSource {
                    object: SystemIdGenerator.next_raw(),
                    ..f.source
                })
            }
            2 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .binding_owner
                    .slot = SystemIdGenerator.generate()
            }
            3 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .endpoint_source
                    .version = ResourceVersion::Published {
                    revision: SystemIdGenerator.next_raw(),
                }
            }
            4 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(f.binding, Value::Handle(RuntimeHandle::Object(f.other)));
            }
            5 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .remove(&f.binding);
            }
            6 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan = None
            }
            7 => {
                f.session
                    .objects
                    .get_mut(&f.target.object)
                    .unwrap()
                    .handle
                    .kind = ObjectKind::Entity;
            }
            8 => {
                let owner = f.session.create_owner(OwnerKind::Ui, None).unwrap();
                let foreign = f.session.register_binding_object(owner, f.source).unwrap();
                f.session.mount_owner(owner, &mut f.host).unwrap();
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(f.binding, Value::Handle(RuntimeHandle::Object(foreign)));
            }
            9 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .bindings
                    .remove(&f.binding);
            }
            10 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .definition_source
                    .resource
                    .version = ResourceVersion::Published {
                    revision: SystemIdGenerator.next_raw(),
                };
            }
            11 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(f.binding, Value::Handle(RuntimeHandle::Owner(scope.owner)));
            }
            _ => unreachable!(),
        }
        assert!(f.manual(scope, f.read.clone()).is_err(), "case {case}");
        assert!(f.host.seen.is_empty(), "case {case}");
    }
}
#[test]
fn bound_object_lifecycle_paused_cleanup_and_foreign_scope_reject_before_host() {
    for case in 0..6 {
        let mut f = fixture();
        let task = f.start(f.query);
        let mut scope = f.scope(task);
        match case {
            0 => {
                f.session.pause().unwrap();
            }
            1 => f.session.cleanup_owner = Some(scope.owner),
            2 => {
                f.session
                    .owners
                    .records
                    .get_mut(&scope.owner.owner)
                    .unwrap()
                    .state = OwnerState::Preparing
            }
            3 => {
                f.session
                    .owners
                    .records
                    .get_mut(&scope.owner.owner)
                    .unwrap()
                    .state = OwnerState::Closing
            }
            4 => scope.instance.generation += 1,
            5 => scope.run = SystemIdGenerator.generate(),
            _ => unreachable!(),
        }
        assert!(f.manual(scope, f.read.clone()).is_err());
        assert!(f.host.seen.is_empty());
    }
}
#[test]
fn bound_object_write_failure_still_invalidates_and_overflow_precedes_effect() {
    let mut f = fixture();
    f.host.fail_write = true;
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 19.);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
    let mut f = fixture();
    f.session.query_epoch = u64::MAX;
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 4.);
    assert!(f.host.seen.is_empty());
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
}
#[test]
fn bound_object_real_debug_step_is_the_only_paused_execution_exception() {
    let mut f = fixture();
    let task = f.start(f.query);
    let target = f
        .session
        .debug_targets(16)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == task)
        .unwrap();
    let mut lease = f.session.debug_pause(target.task, 0).unwrap();
    let mut completed = false;
    for _ in 0..64 {
        let report = if lease.core_pause_generation.is_some() {
            f.session
                .debug_control(&lease, DebugCommand::StepInto, &mut f.host)
        } else {
            f.session.debug_advance(&lease, &mut f.host)
        }
        .unwrap();
        if matches!(report.state, DebugTargetState::Completed) {
            completed = true;
            break;
        }
        lease = report.lease.expect("nonterminal debug lease");
    }
    assert!(completed, "selected real debug VM must complete");
    assert_eq!(f.host.seen.len(), 1);
    assert_eq!(f.host.seen[0].0, f.target);
    assert_eq!(f.host.plain, 0);
}

#[test]
fn bound_call_atomic_constructor_rejects_missing_or_extraneous_target() {
    let f = fixture();
    assert!(
        CompiledLibraryCall::new(
            f.read.reference().clone(),
            &f.library,
            &f.read.reference().identity.contract_digest,
            Default::default()
        )
        .is_err()
    );
    let mut unbound = f.library.clone();
    unbound.functions[0].host_context = None;
    let digest = cell_blueprint_function::contract_digest(&unbound, "read").unwrap();
    let mut reference = f.read.reference().clone();
    reference.identity.contract_digest = digest.clone();
    assert!(
        CompiledLibraryCall::new(reference.clone(), &unbound, &digest, Default::default()).is_ok()
    );
    assert!(
        CompiledLibraryCall::new_bound(reference, &unbound, &digest, Default::default(), f.binding)
            .is_err()
    );
    assert_eq!(f.read.context_target(), Some(f.binding));
}
#[test]
fn bound_object_default_hook_and_central_denial_remain_closed() {
    struct DefaultDeny;
    impl HostDispatcher for DefaultDeny {
        fn authorize_library_call(
            &self,
            _: &InvocationScope,
            _: &CompiledLibraryCall,
        ) -> Result<(), LibraryCallError> {
            Ok(())
        }
    }
    let mut f = fixture();
    f.start(f.query);
    for _ in 0..32 {
        f.session.tick(Duration::ZERO, &mut DefaultDeny).unwrap();
        if f.session.observe().tasks == 0 {
            break;
        }
    }
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Permission
    );
    let mut f = fixture();
    f.host.deny = true;
    f.start(f.query);
    f.drain();
    assert!(f.host.seen.is_empty());
    assert_eq!(f.host.plain, 0);
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Permission
    );
}
#[test]
fn bound_object_retired_owner_and_wrong_frozen_call_cannot_reuse_a_scope() {
    let mut f = fixture();
    let task = f.start(f.query);
    let scope = f.scope(task);
    let mut wrong = f.library.clone();
    wrong.functions[0].name = "other presentation".into();
    let invalid = Arc::new(
        CompiledLibraryCall::new_bound(
            f.read.reference().clone(),
            &wrong,
            &f.read.reference().identity.contract_digest,
            Default::default(),
            f.binding,
        )
        .unwrap(),
    );
    assert!(f.manual(scope, invalid).is_err());
    assert!(f.host.seen.is_empty());
    f.session
        .destroy_owner(f.instance.owner, &mut f.host)
        .unwrap();
    assert!(f.manual(scope, f.read.clone()).is_err());
    assert!(f.host.seen.is_empty());
}

#[test]
fn bound_object_same_kind_second_registered_target_never_falls_back_to_first() {
    let mut f = fixture();
    let source = f.session.objects[&f.other.object].binding_source.unwrap();
    let record = f.session.instances.get_mut(&f.instance.instance).unwrap();
    record
        .binding_plan
        .as_mut()
        .unwrap()
        .bindings
        .insert(f.binding, ResolvedBinding::Local(source));
    record
        .bindings
        .insert(f.binding, Value::Handle(RuntimeHandle::Object(f.other)));
    f.start(f.query);
    f.drain();
    assert_eq!(f.host.seen[0].0, f.other);
    assert_eq!(f.host.seen[0].1, source);
    assert_eq!(
        f.session.take_completed()[0].values[&f.result],
        Value::Float(88.)
    );
    assert_eq!(f.host.values[&f.target], 4.);
}
#[test]
fn bound_object_combined_epoch_rejects_public_mutation_before_any_change() {
    let mut f = fixture();
    f.session.query_epoch = u64::MAX - 1;
    f.session
        .instances
        .get_mut(&f.instance.instance)
        .unwrap()
        .state_epoch = 1;
    assert_eq!(f.session.checked_host_epoch(f.instance).unwrap(), u64::MAX);
    assert_eq!(
        f.session
            .invalidate_host_state(f.instance)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert_eq!(
        f.session.notify_library_query_changed().unwrap_err().kind,
        RuntimeErrorKind::Budget
    );
    assert_eq!(f.session.query_epoch, u64::MAX - 1);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
    f.start(f.effect);
    f.drain();
    assert!(f.host.seen.is_empty());
    assert_eq!(f.host.values[&f.target], 4.);
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
}
#[test]
fn bound_object_epoch_exhaustion_never_prevents_close_or_stop_retirement() {
    for stop in [false, true] {
        let mut f = fixture();
        f.start(f.query);
        f.session.query_epoch = u64::MAX;
        if stop {
            f.session.stop(&mut f.host);
        } else {
            f.session
                .close_owner(f.instance.owner, &mut f.host)
                .unwrap();
        }
        assert!(f.session.owners.records.is_empty());
        assert!(f.session.instances.is_empty());
        assert!(f.session.objects.is_empty());
        assert!(f.session.scheduler.tasks.is_empty());
        assert!(f.session.scheduler.host_tickets.is_empty());
        assert!(
            f.session
                .validate_handle(RuntimeHandle::Owner(f.instance.owner))
                .is_err()
        );
        assert!(f.host.seen.is_empty());
        assert!(
            f.session
                .observe()
                .diagnostics
                .iter()
                .any(|error| error.kind == RuntimeErrorKind::Budget)
        );
        if stop {
            assert_eq!(f.session.observe().state, RunState::Stopped);
        }
    }
}

#[test]
fn bound_object_cross_slice_real_model_change_invalidates_cached_query_epoch() {
    let mut f = fixture_with_sum(true);
    f.session.limits.frame_steps = 1;
    f.session.limits.owner_slice_steps = 1;
    f.start(f.query);
    for _ in 0..32 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if !f.host.seen.is_empty() {
            break;
        }
    }
    assert_eq!(f.host.seen.len(), 1);
    assert!(f.session.observe().tasks > 0);
    assert_eq!(f.host.seen[0].2, 0);
    f.host.values.insert(f.target, 12.);
    f.session.invalidate_host_state(f.instance).unwrap();
    f.drain();
    assert!(f.host.seen.len() >= 2);
    assert_eq!(f.host.seen.last().unwrap().2, 1);
    assert_eq!(
        f.session.take_completed()[0].values[&f.result],
        Value::Float(24.)
    );
}

#[test]
fn animator_context_real_scene_vm_reads_seeks_and_preserves_second_target() {
    let mut f = animator_fixture(false);
    assert_eq!(f.target.kind, ObjectKind::Animator);
    f.start(f.query);
    f.drain();
    assert_eq!(
        f.session.take_completed()[0].values[&f.result],
        Value::Float(0.25)
    );
    assert_eq!(f.host.seen[0].0, f.target);
    assert_eq!(f.host.seen[0].1, f.source);
    assert_eq!(f.host.plain, 0);
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 0.5);
    assert_eq!(f.host.values[&f.other], 88.);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
    f.start(f.query);
    f.drain();
    assert_eq!(
        f.session.take_completed().last().unwrap().values[&f.result],
        Value::Float(0.5)
    );
    assert_eq!(f.host.seen.last().unwrap().2, 2);
}

#[test]
fn animator_context_scene_vm_rejects_plan_registry_owner_and_generation_substitution() {
    for case in 0..14 {
        let mut f = animator_fixture(false);
        f.start(f.query);
        match case {
            0 => {
                f.session
                    .objects
                    .get_mut(&f.target.object)
                    .unwrap()
                    .handle
                    .generation += 1
            }
            1 => {
                f.session
                    .objects
                    .get_mut(&f.target.object)
                    .unwrap()
                    .binding_source = Some(OwnerLocalSource {
                    object: SystemIdGenerator.next_raw(),
                    ..f.source
                })
            }
            2 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .binding_owner
                    .slot = SystemIdGenerator.generate()
            }
            3 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .endpoint_source
                    .version = ResourceVersion::Published {
                    revision: SystemIdGenerator.next_raw(),
                }
            }
            4 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(f.binding, Value::Handle(RuntimeHandle::Object(f.other)));
            }
            5 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .remove(&f.binding);
            }
            6 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan = None
            }
            7 => {
                f.session
                    .objects
                    .get_mut(&f.target.object)
                    .unwrap()
                    .handle
                    .kind = ObjectKind::Component
            }
            8 => {
                let owner = f.session.create_owner(OwnerKind::Scene, None).unwrap();
                let foreign = f.session.register_binding_object(owner, f.source).unwrap();
                f.session.mount_owner(owner, &mut f.host).unwrap();
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(f.binding, Value::Handle(RuntimeHandle::Object(foreign)));
            }
            9 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .bindings
                    .remove(&f.binding);
            }
            10 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .binding_plan
                    .as_mut()
                    .unwrap()
                    .definition_source
                    .resource
                    .version = ResourceVersion::Published {
                    revision: SystemIdGenerator.next_raw(),
                }
            }
            11 => {
                f.session
                    .instances
                    .get_mut(&f.instance.instance)
                    .unwrap()
                    .bindings
                    .insert(
                        f.binding,
                        Value::Handle(RuntimeHandle::Owner(f.instance.owner)),
                    );
            }
            12 => {
                f.session
                    .owners
                    .records
                    .get_mut(&f.instance.owner.owner)
                    .unwrap()
                    .kind = OwnerKind::Ui
            }
            13 => {
                let record = f.session.instances.get_mut(&f.instance.instance).unwrap();
                Arc::make_mut(&mut record.program).required_bindings.insert(
                    f.binding,
                    CompiledBindingRequirement::Local {
                        object_kind: ObjectKind::Component,
                    },
                );
            }
            _ => unreachable!(),
        }
        f.drain();
        assert!(f.host.seen.is_empty(), "case {case}");
        assert_eq!(f.host.plain, 0, "case {case}");
        assert_eq!(f.host.values[&f.target], 0.25, "case {case}");
        assert_eq!(
            f.session
                .observe()
                .diagnostics
                .last()
                .unwrap()
                .library_error
                .as_ref()
                .unwrap()
                .kind,
            LibraryCallErrorKind::Protocol,
            "case {case}"
        );
    }
}

#[test]
fn animator_context_prefab_owner_or_endpoint_is_explicitly_closed() {
    // This is a real, mounted Prefab plan with Animator bindings. Its general
    // binding validity does not authorize the first Scene-only library slice.
    let mut prefab = fixture_for_context(
        false,
        HostContextObjectKind::Animator,
        OwnerKind::Prefab,
        ResourceKind::Prefab,
    );
    prefab.start(prefab.query);
    prefab.drain();
    assert!(prefab.host.seen.is_empty());
    assert_eq!(prefab.host.plain, 0);
    assert_eq!(
        prefab
            .session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Protocol
    );
    // Independently test endpoint identity, with an otherwise Ready Scene Owner
    // and a frozen Prefab endpoint, so neither stale-resource nor Owner rejection
    // can stand in for the exact endpoint-kind check.
    let mut f = animator_fixture(false);
    f.start(f.query);
    let record = f.session.instances.get_mut(&f.instance.instance).unwrap();
    let mut endpoint = record.binding_plan.as_ref().unwrap().endpoint_source;
    endpoint.kind = ResourceKind::Prefab;
    record.binding_plan.as_mut().unwrap().endpoint_source = endpoint;
    record.source_resource = Some(endpoint);
    f.session.resources.insert(endpoint);
    f.drain();
    assert!(f.host.seen.is_empty());
    assert_eq!(f.host.values[&f.target], 0.25);
}

#[test]
fn animator_context_plain_pause_never_dispatches_and_retired_scopes_cannot_return() {
    for stop in [false, true] {
        let mut f = animator_fixture(false);
        let task = f.start(f.query);
        let scope = f.scope(task);
        f.session.pause().unwrap();
        for _ in 0..3 {
            f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        }
        assert!(f.host.seen.is_empty());
        assert_eq!(f.session.observe().tasks, 1);
        assert!(f.manual(scope, f.read.clone()).is_err());
        if stop {
            f.session.stop(&mut f.host);
        } else {
            f.session
                .destroy_owner(f.instance.owner, &mut f.host)
                .unwrap();
        }
        assert!(f.manual(scope, f.read.clone()).is_err());
        assert!(f.host.seen.is_empty());
        assert_eq!(f.host.values[&f.target], 0.25);
    }
}

#[test]
fn animator_context_selected_debug_vm_is_the_only_paused_exception() {
    let mut f = animator_fixture(false);
    let selected = f.start(f.query);
    let other = f.start(f.query);
    let other_scope = f.scope(other);
    let target = f
        .session
        .debug_targets(16)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == selected)
        .unwrap();
    let mut lease = f.session.debug_pause(target.task, 0).unwrap();
    assert!(f.manual(other_scope, f.read.clone()).is_err());
    let mut completed = false;
    for _ in 0..64 {
        let report = if lease.core_pause_generation.is_some() {
            f.session
                .debug_control(&lease, DebugCommand::StepInto, &mut f.host)
        } else {
            f.session.debug_advance(&lease, &mut f.host)
        }
        .unwrap();
        if matches!(report.state, DebugTargetState::Completed) {
            completed = true;
            break;
        }
        lease = report.lease.expect("nonterminal Animator debug lease");
    }
    assert!(completed);
    assert_eq!(f.host.seen.len(), 1);
    assert_eq!(f.host.seen[0].0, f.target);
    assert_eq!(f.session.observe().tasks, 1);
    assert!(f.manual(other_scope, f.read.clone()).is_err());
}

#[test]
fn animator_context_combined_epoch_refusal_precedes_seek_and_close_still_retires() {
    let mut f = animator_fixture(false);
    f.session.query_epoch = u64::MAX - 1;
    f.session
        .instances
        .get_mut(&f.instance.instance)
        .unwrap()
        .state_epoch = 1;
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 0.25);
    assert!(f.host.seen.is_empty());
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
    f.session
        .close_owner(f.instance.owner, &mut f.host)
        .unwrap();
    assert!(f.session.owners.records.is_empty());
    assert!(f.session.instances.is_empty());
    assert!(f.session.objects.is_empty());
}

#[test]
fn animator_context_cross_slice_external_invalidation_recomputes_both_operands() {
    let mut f = animator_fixture(true);
    f.session.limits.frame_steps = 1;
    f.session.limits.owner_slice_steps = 1;
    f.start(f.query);
    for _ in 0..32 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if !f.host.seen.is_empty() {
            break;
        }
    }
    assert_eq!(f.host.seen.len(), 1);
    assert!(f.session.observe().tasks > 0);
    assert_eq!(f.host.seen[0].2, 0);
    f.host.values.insert(f.target, 0.5);
    f.session.notify_library_query_changed().unwrap();
    f.drain();
    assert!(f.host.seen.len() >= 2);
    assert_eq!(f.host.seen.last().unwrap().2, 1);
    assert_eq!(
        f.session.take_completed()[0].values[&f.result],
        Value::Float(1.0)
    );
}

#[test]
fn animator_context_constructor_and_program_require_exact_local_kind() {
    let f = animator_fixture(false);
    assert!(
        CompiledLibraryCall::new(
            f.read.reference().clone(),
            &f.library,
            &f.read.reference().identity.contract_digest,
            Default::default()
        )
        .is_err()
    );
    let mut program = (*f.session.instance(f.instance).unwrap().program).clone();
    program.validate().unwrap();
    program.required_bindings.insert(
        f.binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::UiWidget,
        },
    );
    assert!(
        program
            .validate()
            .unwrap_err()
            .contains("required local object kind")
    );
    program.required_bindings.insert(
        f.binding,
        CompiledBindingRequirement::Local {
            object_kind: ObjectKind::Component,
        },
    );
    assert!(program.validate().is_err());
}

#[test]
fn animator_context_scope_cleanup_and_current_authorization_cannot_be_forged() {
    for case in 0..8 {
        let mut f = animator_fixture(false);
        let task = f.start(f.query);
        let mut scope = f.scope(task);
        match case {
            0 => scope.run = SystemIdGenerator.generate(),
            1 => scope.owner.generation += 1,
            2 => scope.instance.generation += 1,
            3 => scope.invocation = SystemIdGenerator.generate(),
            4 => scope.task = SystemIdGenerator.generate(),
            5 => f.session.cleanup_owner = Some(scope.owner),
            6 => {
                f.session
                    .owners
                    .records
                    .get_mut(&scope.owner.owner)
                    .unwrap()
                    .state = OwnerState::Closing
            }
            7 => f.host.deny = true,
            _ => unreachable!(),
        }
        assert!(f.manual(scope, f.read.clone()).is_err(), "case {case}");
        assert!(f.host.seen.is_empty(), "case {case}");
        assert_eq!(f.host.values[&f.target], 0.25);
    }
    // The Runtime bridge's default bound-function hook remains deny-by-default
    // even for a real Animator plan that passed exact library authorization.
    struct DefaultDeny;
    impl HostDispatcher for DefaultDeny {
        fn authorize_library_call(
            &self,
            _: &InvocationScope,
            _: &CompiledLibraryCall,
        ) -> Result<(), LibraryCallError> {
            Ok(())
        }
    }
    let mut f = animator_fixture(false);
    f.start(f.query);
    for _ in 0..32 {
        f.session.tick(Duration::ZERO, &mut DefaultDeny).unwrap();
        if f.session.observe().tasks == 0 {
            break;
        }
    }
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Permission
    );
}

#[test]
fn animator_context_failed_write_keeps_checked_epoch_invalidation() {
    let mut f = animator_fixture(false);
    f.host.fail_write = true;
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 0.5);
    assert_eq!(f.host.values[&f.other], 88.);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
}

fn animator_peer(f: &Fixture) -> InstanceHandle {
    f.peer.expect("peer installed before Scene Owner mount")
}

fn debug_finish_selected(f: &mut Fixture, task: TaskId) {
    let target = f
        .session
        .debug_targets(16)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == task)
        .unwrap();
    let mut lease = f.session.debug_pause(target.task, 0).unwrap();
    for _ in 0..64 {
        let report = if lease.core_pause_generation.is_some() {
            f.session
                .debug_control(&lease, DebugCommand::StepInto, &mut f.host)
        } else {
            f.session.debug_advance(&lease, &mut f.host)
        }
        .unwrap();
        if matches!(report.state, DebugTargetState::Completed) {
            return;
        }
        lease = report.lease.expect("nonterminal shared Animator lease");
    }
    panic!("selected shared Animator writer did not complete");
}

#[test]
fn animator_context_same_owner_reader_blocks_debug_seek_until_sync_segment_completes() {
    let mut f = fixture_model(
        true,
        HostContextObjectKind::Animator,
        OwnerKind::Scene,
        ResourceKind::Scene,
        None,
        true,
    );
    let peer = animator_peer(&mut f);
    f.session.limits.frame_steps = 1;
    f.session.limits.owner_slice_steps = 1;
    let reader = f.session.start(peer, f.query, Default::default()).unwrap();
    for _ in 0..32 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if !f.host.seen.is_empty() {
            break;
        }
    }
    assert_eq!(f.host.seen.len(), 1);
    assert!(f.session.scheduler.tasks.contains_key(&reader));
    let writer = f.start(f.effect);
    let writer_target = f
        .session
        .debug_targets(16)
        .unwrap()
        .into_iter()
        .find(|target| target.scope.task == writer)
        .unwrap();
    // CPU Yield preserves this reader's synchronous demand and cached query.
    // Debug selection cannot insert another invocation, even when its distinct
    // instance aliases the same Animator model under this Scene Owner.
    let error = f.session.debug_pause(writer_target.task, 0).unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::NotReady);
    assert!(error.message.contains("active synchronous segment"));
    assert_eq!(f.session.observe().state, RunState::Running);
    assert_eq!(
        f.session.scheduler.active.get(&peer.owner.owner),
        Some(&reader)
    );
    assert_eq!(f.host.seen.len(), 1);
    assert!(f.host.commands.is_empty());
    assert_eq!(f.host.values[&f.target], 0.25);
    assert_eq!(f.session.query_epoch, 0);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 0);
    assert_eq!(f.session.instance(peer).unwrap().state_epoch, 0);

    // Complete the active reader through the ordinary scheduler. With one step
    // per tick, the queued writer cannot execute in the reader's final tick.
    for _ in 0..32 {
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        if !f.session.scheduler.tasks.contains_key(&reader) {
            break;
        }
    }
    let completed = f.session.take_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].scope.task, reader);
    assert_eq!(completed[0].values[&f.result], Value::Float(0.5));
    assert!(f.session.scheduler.tasks.contains_key(&writer));
    assert_eq!(f.host.seen.len(), 1);
    assert_eq!(f.host.values[&f.target], 0.25);
    assert_eq!(f.session.query_epoch, 0);

    // Once the synchronous segment has ended, selecting the FIFO writer is a
    // legal real-VM debug flow. Its mutation invalidates the peer's host stamp.
    debug_finish_selected(&mut f, writer);
    assert_eq!(f.host.values[&f.target], 0.5);
    assert_eq!(f.session.query_epoch, 1);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
    assert_eq!(f.session.instance(peer).unwrap().state_epoch, 0);
    assert_eq!(f.session.checked_host_epoch(peer).unwrap(), 1);
    assert_eq!(f.host.seen.len(), 2);
    f.session.resume().unwrap();
    let successor = f.session.start(peer, f.query, Default::default()).unwrap();
    f.drain();
    let completed = f.session.take_completed();
    assert_eq!(
        completed
            .iter()
            .find(|done| done.scope.task == successor)
            .unwrap()
            .values[&f.result],
        Value::Float(1.0)
    );
    assert_eq!(f.host.seen.len(), 3);
    assert_eq!(f.host.seen.last().unwrap().2, 1);
    assert!(f.session.observe().diagnostics.is_empty());
}

#[test]
fn animator_context_all_original_mutations_invalidate_globally_and_precheck_combined_stamp() {
    for operation in [
        HostOperation::AnimatorPlay,
        HostOperation::AnimatorPause,
        HostOperation::AnimatorResume,
        HostOperation::AnimatorStop,
        HostOperation::AnimatorSeek,
        HostOperation::AnimatorSetSpeed,
        HostOperation::AnimatorSetLoop,
    ] {
        let mut f = animator_command_fixture(operation);
        let peer = animator_peer(&mut f);
        f.start(f.effect);
        f.drain();
        assert_eq!(f.host.commands, vec![operation]);
        assert_eq!(f.session.query_epoch, 1);
        assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 1);
        assert_eq!(f.session.checked_host_epoch(peer).unwrap(), 1);
        assert!(f.session.observe().diagnostics.is_empty());
        let mut f = animator_command_fixture(operation);
        // Either increment separately fits, their resulting combined stamp does
        // not. Refusal must precede the actual Host/model effect.
        f.session.query_epoch = u64::MAX - 1;
        f.start(f.effect);
        f.drain();
        assert!(f.host.commands.is_empty(), "{operation:?}");
        assert_eq!(f.host.values[&f.target], 0.25);
        assert_eq!(f.session.query_epoch, u64::MAX - 1);
    }
    let mut f = animator_command_fixture(HostOperation::AnimatorSeek);
    f.host.fail_command = true;
    f.start(f.effect);
    f.drain();
    assert_eq!(f.host.values[&f.target], 0.5);
    assert_eq!(f.session.query_epoch, 1);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 0);
}

#[test]
fn animator_context_shared_bound_stamp_is_reserved_as_a_combined_pair() {
    let mut f = animator_fixture(false);
    f.session.query_epoch = u64::MAX - 1;
    f.start(f.effect);
    f.drain();
    assert!(f.host.seen.is_empty());
    assert_eq!(f.host.values[&f.target], 0.25);
    assert_eq!(f.session.query_epoch, u64::MAX - 1);
    assert_eq!(f.session.instance(f.instance).unwrap().state_epoch, 0);
    assert_eq!(
        f.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
}

#[path = "library_animator_task_tests.rs"]
mod animator_task_tests;
