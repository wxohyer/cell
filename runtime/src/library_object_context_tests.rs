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
}
impl HostDispatcher for BoundHost {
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
        self.seen.push((
            context.object(),
            context.source(),
            context.state_epoch(),
            call.clone(),
        ));
        let value = self
            .values
            .get_mut(&context.object())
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
    let mut ids = SystemIdGenerator;
    let project = ids.next_raw();
    let code = resource(project, ResourceKind::BlueprintLibrary);
    let endpoint = resource(project, ResourceKind::Ui);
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
        effect,
        call_kind: CallableKind::Function,
        determinism: CallableDeterminism::Unspecified,
        query_epoch: if effect == CallableEffect::Query {
            QueryEpoch::HostEpoch
        } else {
            QueryEpoch::None
        },
        state_model: CallableStateModel::Invocation,
        host_context: Some(HostContextSpec::BoundObject {
            object_kind: HostContextObjectKind::UiWidget,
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
            if effect == CallableEffect::Query {
                "ui.get_value"
            } else {
                "ui.set_value"
            }
            .into(),
        ],
        errors: vec![],
    };
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.bound_ui".into(),
        namespace: ids.next_raw(),
        version: "1.0.0".into(),
        name: "Bound UI".into(),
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
            implementation: ImplementationRef::Builtin {
                implementation_release: "bound-runtime-test-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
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
            object_kind: ObjectKind::UiWidget,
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
        NodeKind::LibraryFunction { call: read.clone() },
    ));
    graph.add_node(Node::new(
        "return_read",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Float)]),
        },
    ));
    graph
        .connect_execution("begin_read", "then", "return_read")
        .unwrap();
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
        NodeKind::LibraryFunction {
            call: write.clone(),
        },
    ));
    graph.add_node(Node::new(
        "input",
        NodeKind::Const {
            value: Value::Float(19.),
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
        .connect_execution("write", "then", "return_write")
        .unwrap();
    graph
        .connect(
            "input",
            "out",
            "write",
            &write.inputs().keys().next().unwrap().to_string(),
        )
        .unwrap();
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
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let site = BindingOwner {
        project,
        asset: endpoint.resource,
        slot: ids.generate(),
    };
    let source = OwnerLocalSource {
        owner: site,
        kind: ObjectKind::UiWidget,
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
        values: BTreeMap::from([(target, 4.), (other, 88.)]),
        ..Default::default()
    };
    let instance = session
        .register_instance_plan(owner, Arc::new(program), plan, &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    Fixture {
        library,
        session,
        host,
        instance,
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
