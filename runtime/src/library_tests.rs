//! Real SDK adapters through RunSession and RuntimeHost; no author formats or guest backend.
use super::*;
use cell_blueprint_function as sdk;
use cell_id::IdGenerator;
use sdk::definition::*;
use std::collections::BTreeSet;

fn double(value: i64) -> sdk::NodeResult<(i64, i64)> {
    if value < 0 {
        return Err(sdk::NodeError::business(
            "test.runtime.negative",
            "negative value",
        ));
    }
    Ok((value + 1, value * 2))
}
fn compute(args: &sdk::PreparedInputs) -> sdk::NodeResult<sdk::OwnedOutputs> {
    sdk::OwnedOutputs::from_return(double(args.get("value")?)?, &["first", "second"])
}
fn query(
    _: &sdk::PreparedInputs,
    ctx: &sdk::QueryContext<'_>,
) -> sdk::NodeResult<sdk::OwnedOutputs> {
    let ScalarValue::Integer(value) = ctx.get_bound_value()? else {
        return Err(sdk::NodeError::invalid_output("not integer"));
    };
    sdk::OwnedOutputs::from_return(value, &["result"])
}
fn write(
    args: &sdk::PreparedInputs,
    ctx: &mut sdk::EffectContext<'_>,
) -> sdk::NodeResult<sdk::OwnedOutputs> {
    let value = args.get::<i64>("value")?;
    ctx.set_bound_value(ScalarValue::Integer(value))?;
    sdk::OwnedOutputs::from_return(value, &["result"])
}
fn library() -> sdk::NativeLibrary {
    let field = |key: &str| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Integer,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let function = |id: &str,
                    effect,
                    inputs: Vec<CallablePortSpec>,
                    outputs: Vec<CallablePortSpec>,
                    capabilities| CallableSpec {
        id: id.into(),
        version: "1.0.0".into(),
        name: id.into(),
        category: "test".into(),
        description: String::new(),
        effect,
        call_kind: CallableKind::Function,
        determinism: if effect == CallableEffect::Compute {
            CallableDeterminism::InputDeterministic
        } else {
            CallableDeterminism::Unspecified
        },
        query_epoch: if effect == CallableEffect::Query {
            QueryEpoch::HostEpoch
        } else {
            QueryEpoch::None
        },
        state_model: CallableStateModel::Invocation,
        host_context: None,
        inputs,
        parameters: vec![],
        outputs,
        capabilities,
        errors: vec![CallableErrorSpec {
            code: "test.runtime.negative".into(),
            name: "negative".into(),
            description: String::new(),
            retryable: false,
        }],
    };
    sdk::NativeLibrary::new(
        LibraryIdentity {
            id: "test.runtime".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
        },
        "Runtime test".into(),
        String::new(),
        vec![
            sdk::NativeCallable::new(
                function(
                    "double",
                    CallableEffect::Compute,
                    vec![field("value")],
                    vec![field("first"), field("second")],
                    vec![],
                ),
                sdk::NativeInvoker::Compute(compute),
            ),
            sdk::NativeCallable::new(
                function(
                    "query",
                    CallableEffect::Query,
                    vec![],
                    vec![field("result")],
                    vec!["cell.bound_scalar.read".into()],
                ),
                sdk::NativeInvoker::Query(query),
            ),
            sdk::NativeCallable::new(
                function(
                    "write",
                    CallableEffect::Write,
                    vec![field("value")],
                    vec![field("result")],
                    vec!["cell.bound_scalar.write".into()],
                ),
                sdk::NativeInvoker::Effect(write),
            ),
        ],
        "test-1".into(),
        vec![LibraryTarget::Native, LibraryTarget::Web],
    )
    .unwrap()
}
#[derive(Default)]
struct ScalarState {
    value: i64,
    epoch: u64,
}
impl sdk::BoundScalarQuery for ScalarState {
    fn get_bound_value(&self) -> sdk::NodeResult<ScalarValue> {
        Ok(ScalarValue::Integer(self.value))
    }
    fn state_epoch(&self) -> u64 {
        self.epoch
    }
}
impl sdk::BoundScalarEffect for ScalarState {
    fn set_bound_value(&mut self, value: ScalarValue) -> sdk::NodeResult<()> {
        let ScalarValue::Integer(value) = value else {
            return Err(sdk::NodeError::invalid_input("not integer"));
        };
        self.value = value;
        self.epoch += 1;
        Ok(())
    }
}
struct SdkHost {
    library: sdk::NativeLibrary,
    state: ScalarState,
    grants: BTreeSet<String>,
    calls: BTreeMap<String, usize>,
    allowed: Option<OwnerHandle>,
}
impl SdkHost {
    fn new() -> Self {
        Self {
            library: library(),
            state: Default::default(),
            grants: BTreeSet::from([
                "cell.bound_scalar.read".into(),
                "cell.bound_scalar.write".into(),
            ]),
            calls: Default::default(),
            allowed: None,
        }
    }
}
fn sdk_error(error: sdk::NodeError) -> LibraryCallError {
    let kind = match error.kind() {
        sdk::NodeErrorKind::Business => LibraryCallErrorKind::Business,
        sdk::NodeErrorKind::InvalidInput => LibraryCallErrorKind::Input,
        sdk::NodeErrorKind::InvalidOutput => LibraryCallErrorKind::Output,
        sdk::NodeErrorKind::BudgetExceeded => LibraryCallErrorKind::Budget,
        sdk::NodeErrorKind::PermissionDenied => LibraryCallErrorKind::Permission,
        _ => LibraryCallErrorKind::Protocol,
    };
    let mut result = LibraryCallError::new(kind, error.code(), error.message());
    result.field = error.field().map(str::to_owned);
    result
}
impl HostDispatcher for SdkHost {
    fn authorize_library_call(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if self.allowed != Some(scope.owner)
            || binding
                .spec()
                .capabilities
                .iter()
                .any(|c| !self.grants.contains(c))
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.denied",
                "scope/capability not granted",
            ));
        }
        if self
            .library
            .exact_ref(&binding.spec().id)
            .map_err(sdk_error)?
            != *binding.reference()
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.identity",
                "wrong implementation",
            ));
        }
        Ok(())
    }
    fn library_function(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
        _policy: LibraryHostPolicy,
    ) -> Result<NamedValues, LibraryCallError> {
        *self.calls.entry(binding.spec().id.clone()).or_default() += 1;
        let inputs = arguments
            .into_iter()
            .map(|(id, value)| Ok((binding.inputs()[&id].key.clone(), scalar_from_value(value)?)))
            .collect::<Result<_, LibraryCallError>>()?;
        let parameters = binding
            .spec()
            .parameters
            .iter()
            .map(|p| {
                let id = derive_parameter_id(
                    binding.reference().identity.library.namespace,
                    &binding.spec().id,
                    &p.key,
                )
                .unwrap();
                (p.key.clone(), binding.scalar_parameter(&id).unwrap())
            })
            .collect();
        let context = match binding.spec().effect {
            CallableEffect::Compute => sdk::NativeCallContext::None,
            CallableEffect::Query => sdk::NativeCallContext::Query {
                host: &self.state,
                capabilities: &self.grants,
            },
            CallableEffect::Write => sdk::NativeCallContext::Effect {
                host: &mut self.state,
                capabilities: &self.grants,
            },
        };
        let outputs = self
            .library
            .invoke_exact(
                binding.reference(),
                sdk::CallArguments { inputs, parameters },
                context,
                Default::default(),
            )
            .map_err(sdk_error)?
            .into_values();
        Ok(binding
            .outputs()
            .iter()
            .map(|(id, p)| (*id, value_from_scalar(outputs[&p.key].clone())))
            .collect())
    }
}
fn binding(host: &SdkHost, id: &str) -> Arc<CompiledLibraryCall> {
    let reference = host.library.exact_ref(id).unwrap();
    Arc::new(
        CompiledLibraryCall::new(
            reference.clone(),
            host.library.spec(),
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap(),
    )
}
fn pin(call: &CompiledLibraryCall, key: &str) -> String {
    call.inputs()
        .iter()
        .chain(call.outputs())
        .find(|(_, p)| p.key == key)
        .unwrap()
        .0
        .to_string()
}
fn program_with_library(
    host: &SdkHost,
    write_first: bool,
    input: i64,
) -> (Arc<CompiledProgram>, EntryKey, PortId) {
    let mut ids = SequenceIdGenerator::new(85_000_000);
    let mut program = CompiledProgram::new(owner(&mut ids));
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    let compute = binding(host, "double");
    let query = binding(host, "query");
    let write = binding(host, "write");
    for (name, call) in [
        ("compute", compute.clone()),
        ("query", query.clone()),
        ("write", write.clone()),
    ] {
        graph.add_node(Node::new(name, NodeKind::LibraryFunction { call }));
    }
    graph.add_node(Node::new(
        "input",
        NodeKind::Const {
            value: Value::Int(input),
        },
    ));
    graph
        .connect("input", "out", "compute", &pin(&compute, "value"))
        .unwrap();
    graph
        .connect("input", "out", "write", &pin(&write, "value"))
        .unwrap();
    graph.add_node(Node::new("sum", NodeKind::Add));
    graph
        .connect("compute", &pin(&compute, "first"), "sum", "lhs")
        .unwrap();
    graph
        .connect("compute", &pin(&compute, "second"), "sum", "rhs")
        .unwrap();
    graph.add_node(Node::new("query_sum", NodeKind::Add));
    graph
        .connect("query", &pin(&query, "result"), "query_sum", "lhs")
        .unwrap();
    graph
        .connect("query", &pin(&query, "result"), "query_sum", "rhs")
        .unwrap();
    graph.add_node(Node::new("all", NodeKind::Add));
    graph.connect("sum", "sum", "all", "lhs").unwrap();
    graph.connect("query_sum", "sum", "all", "rhs").unwrap();
    let result: PortId = ids.generate();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect("all", "sum", "return", &result.to_string())
        .unwrap();
    if write_first {
        graph.connect_execution("start", "then", "write").unwrap();
        graph.connect_execution("write", "then", "return").unwrap();
    } else {
        graph.connect_execution("start", "then", "return").unwrap();
    }
    let key = entry(&mut ids, &mut program, graph, "start");
    program.entries.get_mut(&key).unwrap().outputs = vec![EntryPort {
        id: result,
        name: "result".into(),
        ty: ValueType::Int,
    }];
    program.required_library_calls = vec![compute, query, write];
    let graph = program.entries[&key].graph;
    for node in ["compute", "query", "write"] {
        program.sources.nodes.insert(
            (graph, node.into()),
            SourceLocation {
                owner: program.owner,
                graph,
                node: Some(ids.generate()),
                pin: None,
                port: None,
            },
        );
    }
    (Arc::new(program), key, result)
}
#[test]
fn real_sdk_compute_query_and_write_execute_through_runtime_bridge() {
    let mut host = SdkHost::new();
    let (program, key, result) = program_with_library(&host, true, 5);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    host.allowed = Some(instance.owner);
    session.start(instance, key, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert!(
        session.observe().diagnostics.is_empty(),
        "{:?}",
        session.observe().diagnostics
    );
    assert_eq!(
        session.scheduler.completed.back().unwrap().values[&result],
        Value::Int(26)
    );
    assert_eq!(
        host.calls,
        BTreeMap::from([
            ("double".into(), 1),
            ("query".into(), 1),
            ("write".into(), 1)
        ])
    );
}
#[test]
fn sdk_query_epoch_invalidates_partially_evaluated_parent_after_cpu_yield() {
    let mut host = SdkHost::new();
    let (program, key, result) = program_with_library(&host, false, 5);
    let limits = RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    host.allowed = Some(instance.owner);
    session.start(instance, key, Default::default()).unwrap();
    for _ in 0..200 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if host.calls.get("query") == Some(&1) {
            break;
        }
    }
    assert_eq!(host.calls.get("query"), Some(&1));
    host.state.value = 10;
    host.state.epoch += 1;
    session.notify_library_query_changed().unwrap();
    drain(&mut session, &mut host);
    // A parent must not retain one operand from the old epoch and one from the new.
    assert_eq!(
        session.scheduler.completed.back().unwrap().values[&result],
        Value::Int(36)
    );
    assert!(host.calls["query"] >= 2);
}
#[test]
fn sdk_query_inside_pure_blueprint_function_restarts_with_new_epoch() {
    let mut host = SdkHost::new();
    let (mut program, key, result) = program_with_library(&host, false, 5);
    let p = Arc::make_mut(&mut program);
    let mut ids = SequenceIdGenerator::new(86_000_000);
    let export = ids.generate();
    let graph_id = ids.generate();
    let query = binding(&host, "query");
    // Reuse the registered immutable call rather than building a second authority.
    let query = p
        .required_library_calls
        .iter()
        .find(|c| c.reference() == query.reference())
        .unwrap()
        .clone();
    let mut body = Graph::new();
    body.add_node(Node::new(
        "query",
        NodeKind::LibraryFunction {
            call: query.clone(),
        },
    ));
    p.graphs.insert(graph_id, Arc::new(body));
    p.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph: graph_id,
            node: "query".into(),
            inputs: vec![],
            outputs: query
                .outputs()
                .iter()
                .map(|(id, field)| EntryPort {
                    id: *id,
                    name: field.name.clone(),
                    ty: ValueType::Int,
                })
                .collect(),
        },
    );
    p.function_purities.insert(export, FunctionPurity::Pure);
    let root = p.entries[&key].graph;
    Arc::make_mut(p.graphs.get_mut(&root).unwrap())
        .nodes
        .insert(
            "query".into(),
            Node::new(
                "query",
                NodeKind::CallFunction {
                    export,
                    purity: FunctionPurity::Pure,
                    inputs: Default::default(),
                    outputs: query.output_types(),
                },
            ),
        );
    let mut session = RunSession::new(
        RunLimits {
            frame_steps: 1,
            owner_slice_steps: 1,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    host.allowed = Some(instance.owner);
    session.start(instance, key, Default::default()).unwrap();
    for _ in 0..200 {
        session.tick(Duration::ZERO, &mut host).unwrap();
        if host.calls.get("query") == Some(&1) {
            break;
        }
    }
    assert_eq!(host.calls.get("query"), Some(&1));
    host.state.value = 10;
    host.state.epoch += 1;
    session.notify_library_query_changed().unwrap();
    drain(&mut session, &mut host);
    assert!(
        session.observe().diagnostics.is_empty(),
        "{:?}",
        session.observe().diagnostics
    );
    assert_eq!(
        session.scheduler.completed.back().unwrap().values[&result],
        Value::Int(36)
    );
    assert_eq!(host.calls["query"], 2);
}
#[test]
fn sdk_business_failure_keeps_structured_code_and_call_identity_in_runtime_diagnostic() {
    let mut host = SdkHost::new();
    let (program, key, _) = program_with_library(&host, false, -1);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    host.allowed = Some(instance.owner);
    session.start(instance, key, Default::default()).unwrap();
    drain(&mut session, &mut host);
    let snapshot = session.observe();
    let error = snapshot
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.code, "test.runtime.negative");
    assert!(error.source.as_ref().unwrap().node.is_some());
    assert_eq!(error.kind, LibraryCallErrorKind::Business);
    assert_eq!(
        error.reference.as_ref().unwrap().identity.function_id,
        "double"
    );
    assert!(session.scheduler.completed.is_empty());
}
#[test]
fn library_capability_denial_happens_before_sdk_effect() {
    let mut host = SdkHost::new();
    let (program, key, _) = program_with_library(&host, true, 5);
    host.grants.clear();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, program);
    host.allowed = Some(instance.owner);
    session.start(instance, key, Default::default()).unwrap();
    drain(&mut session, &mut host);
    assert!(host.calls.is_empty());
    assert_eq!(host.state.value, 0);
    assert_eq!(
        session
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

#[derive(Default)]
struct TaskProtocolHost {
    ticket: Option<HostTaskHandle>,
    calls: usize,
    cancelled: usize,
}
impl HostDispatcher for TaskProtocolHost {
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        self.ticket = Some(ticket);
        Ok(ticket)
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
}
fn waiting_library_task() -> (
    RunSession,
    TaskProtocolHost,
    HostTaskHandle,
    Arc<CompiledLibraryCall>,
    PortId,
) {
    let sdk = library();
    let mut spec = sdk.spec().clone();
    spec.functions.retain(|f| f.id == "double");
    spec.functions[0].call_kind = CallableKind::Task;
    let mut reference = sdk.exact_ref("double").unwrap();
    reference.identity.contract_digest = sdk::contract_digest(&spec, "double").unwrap();
    let call = Arc::new(
        CompiledLibraryCall::new(
            reference.clone(),
            &spec,
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap(),
    );
    let mut ids = SequenceIdGenerator::new(87_000_000);
    let mut p = CompiledProgram::new(owner(&mut ids));
    let result: PortId = ids.generate();
    let mut g = Graph::new();
    g.add_node(Node::new("start", NodeKind::BeginPlay));
    g.add_node(Node::new(
        "task",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    g.add_node(Node::new(
        "input",
        NodeKind::Const {
            value: Value::Int(5),
        },
    ));
    g.connect("input", "out", "task", &pin(&call, "value"))
        .unwrap();
    g.connect_execution("start", "then", "task").unwrap();
    g.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    g.connect("task", &pin(&call, "first"), "return", &result.to_string())
        .unwrap();
    g.connect_execution("task", "completed", "return").unwrap();
    let key = entry(&mut ids, &mut p, g, "start");
    p.entries.get_mut(&key).unwrap().outputs = vec![EntryPort {
        id: result,
        name: "result".into(),
        ty: ValueType::Int,
    }];
    p.required_library_calls.push(call.clone());
    let mut host = TaskProtocolHost::default();
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let instance = instance(&mut session, &mut host, OwnerKind::Ui, Arc::new(p));
    session.start(instance, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.ticket.unwrap();
    (session, host, ticket, call, result)
}
fn task_result(call: &CompiledLibraryCall) -> HostValues {
    // Explicit controlled protocol completion, not a production background executor.
    let (first, second) = double(5).unwrap();
    BTreeMap::from([
        (pin(call, "first"), Value::Int(first)),
        (pin(call, "second"), Value::Int(second)),
    ])
}
#[test]
fn library_completion_gate_retires_bad_output_with_typed_error_once() {
    for extra in [false, true] {
        let (mut session, mut host, ticket, call, _) = waiting_library_task();
        let mut values = task_result(&call);
        if extra {
            values.insert(
                cell_id::SystemIdGenerator.generate::<PortId>().to_string(),
                Value::Int(99),
            );
        } else {
            values.insert(pin(&call, "second"), Value::Float(10.0));
        }
        session.complete_library_task(ticket, Ok(values)).unwrap();
        assert!(!session.scheduler.host_tickets.contains_key(&ticket));
        assert!(
            session
                .complete_library_task(ticket, Ok(task_result(&call)))
                .is_err()
        );
        drain(&mut session, &mut host);
        assert_eq!(session.observe().tasks, 0);
        assert!(session.scheduler.completed.is_empty());
        let snapshot = session.observe();
        let error = snapshot
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap();
        assert_eq!(error.kind, LibraryCallErrorKind::Output);
        assert_eq!(error.reference.as_ref().unwrap(), call.reference());
        assert_eq!(host.calls, 1);
    }
}
#[test]
fn paused_library_completion_does_not_advance_vm_and_stop_retires_queued_result() {
    let (mut session, mut host, ticket, call, result) = waiting_library_task();
    session.pause().unwrap();
    session
        .complete_library_task(ticket, Ok(task_result(&call)))
        .unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert!(session.scheduler.completed.is_empty());
    session.resume().unwrap();
    drain(&mut session, &mut host);
    assert_eq!(
        session.scheduler.completed.back().unwrap().values[&result],
        Value::Int(6)
    );
    let (mut session, mut host, ticket, call, _) = waiting_library_task();
    session.pause().unwrap();
    session
        .complete_library_task(ticket, Ok(task_result(&call)))
        .unwrap();
    session.stop(&mut host);
    assert!(session.scheduler.completed.is_empty());
    assert!(
        session
            .complete_library_task(ticket, Ok(task_result(&call)))
            .is_err()
    );
    assert_eq!(session.observe().tasks, 0);
}
#[test]
fn cancelled_library_ticket_cannot_revive_retired_owner() {
    let (mut session, mut host, ticket, call, _) = waiting_library_task();
    session
        .destroy_owner(ticket.instance.owner, &mut host)
        .unwrap();
    assert_eq!(host.cancelled, 1);
    assert!(
        session
            .complete_library_task(ticket, Ok(task_result(&call)))
            .is_err()
    );
    assert_eq!(session.observe().tasks, 0);
}
