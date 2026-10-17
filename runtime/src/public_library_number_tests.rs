//! Real SDK factory/poll/request -> Runtime target FIFO -> typed ack -> SDK Ready.
use super::*;
use cell_blueprint_function as sdk;
use sdk::definition::*;
use std::{collections::BTreeSet, time::Duration};

mod registered {
    use cell_blueprint_function::*;
    use std::cell::Cell;
    thread_local! { static FACTORIES: Cell<usize> = const { Cell::new(0) }; }
    #[blueprint_function(
        id = "write_number",
        version = "1.0.0",
        impure,
        call = "task",
        host_context = "ui_public_property_number",
        capabilities("ui.public_property.write"),
        inputs(value(id = "value"))
    )]
    fn write_number(context: OwnedTaskContext, value: f64) -> BlueprintTask<()> {
        FACTORIES.with(|value| value.set(value.get() + 1));
        context.public_number_write(value)
    }
    #[blueprint_function(
        id = "read_number",
        version = "1.0.0",
        pure,
        call = "function",
        reads = "host",
        host_context = "ui_public_property_number",
        capabilities("ui.public_property.read"),
        outputs(value(id = "value"))
    )]
    fn read_number(context: &QueryContext<'_>) -> NodeResult<f64> {
        f64::from_value(&context.get_bound_value()?)
    }
    #[blueprint_function(
        id = "read_number_task",
        version = "1.0.0",
        impure,
        call = "task",
        host_context = "ui_public_property_number",
        capabilities("ui.public_property.read"),
        outputs(value(id = "value"))
    )]
    fn read_number_task(context: OwnedTaskContext) -> BlueprintTask<f64> {
        context.public_number_read()
    }
    blueprint_library! {id:"test.runtime_public_number",namespace:"d2186049-790b-4a12-88d2-475c432aa7b1",version:"1.0.0",functions:[read_number,write_number,read_number_task]}
    pub(super) fn library() -> NativeLibrary {
        blueprint_library(
            "runtime-public-test-1",
            vec![LibraryTarget::Native, LibraryTarget::Web],
        )
        .unwrap()
    }
    pub(super) fn factories() -> usize {
        FACTORIES.with(Cell::get)
    }
}
struct Host {
    library: sdk::NativeLibrary,
    ticket: Option<HostTaskHandle>,
    task: Option<sdk::NativeTask>,
    deny: bool,
    cancelled: usize,
    reads: Vec<(InstanceHandle, f64, u64)>,
}
impl Host {
    fn new() -> Self {
        Self {
            library: registered::library(),
            ticket: None,
            task: None,
            deny: false,
            cancelled: 0,
            reads: vec![],
        }
    }
}
fn sdk_error(error: sdk::NodeError) -> LibraryCallError {
    let kind = match error.kind() {
        sdk::NodeErrorKind::PermissionDenied => LibraryCallErrorKind::Permission,
        sdk::NodeErrorKind::BudgetExceeded => LibraryCallErrorKind::Budget,
        sdk::NodeErrorKind::Cancelled => LibraryCallErrorKind::Cancelled,
        _ => LibraryCallErrorKind::Protocol,
    };
    LibraryCallError::new(kind, "test.sdk.public_number", error.to_string())
}
struct Query<'a>(&'a LibraryPublicNumberContext<'a>);
impl sdk::BoundScalarQuery for Query<'_> {
    fn get_bound_value(&self) -> sdk::NodeResult<sdk::ScalarValue> {
        Ok(sdk::ScalarValue::Number(self.0.number()))
    }
    fn state_epoch(&self) -> u64 {
        self.0.state_epoch()
    }
    fn read_capability(&self) -> &str {
        "ui.public_property.read"
    }
}
impl HostDispatcher for Host {
    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if self.deny {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "test.public.revoked",
                "revoked",
            ));
        }
        if self
            .library
            .exact_ref(&binding.spec().id)
            .map_err(sdk_error)?
            != *binding.reference()
            || self
                .library
                .spec()
                .functions
                .iter()
                .find(|f| f.id == binding.spec().id)
                != Some(binding.spec())
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "test.public.identity",
                "wrong exact release",
            ));
        }
        Ok(())
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        binding: &CompiledLibraryCall,
        args: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        let inputs = args
            .into_iter()
            .map(|(id, value)| {
                let Value::Float(value) = value else {
                    panic!("Number input")
                };
                (
                    binding.inputs()[&id].key.clone(),
                    sdk::ScalarValue::Number(value),
                )
            })
            .collect();
        self.task = Some(
            self.library
                .start_task_exact(
                    binding.reference(),
                    sdk::CallArguments {
                        inputs,
                        parameters: Default::default(),
                    },
                    &binding
                        .spec()
                        .capabilities
                        .iter()
                        .cloned()
                        .collect::<BTreeSet<_>>(),
                    Default::default(),
                    sdk::TaskCancellation::new(),
                )
                .map_err(sdk_error)?,
        );
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.ticket = Some(ticket);
        Ok(ticket)
    }
    fn library_public_number_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        _: NamedValues,
        context: &LibraryPublicNumberContext<'_>,
    ) -> Result<NamedValues, LibraryCallError> {
        assert_eq!(context.scope(), *scope);
        assert_eq!(context.call(), call);
        assert_eq!(context.binding(), binding);
        self.reads
            .push((context.target(), context.number(), context.state_epoch()));
        let query = Query(context);
        let caps = BTreeSet::from(["ui.public_property.read".into()]);
        let output = self
            .library
            .invoke_exact(
                binding.reference(),
                Default::default(),
                sdk::NativeCallContext::Query {
                    host: &query,
                    capabilities: &caps,
                },
                Default::default(),
            )
            .map_err(sdk_error)?
            .into_values();
        Ok(binding
            .outputs()
            .iter()
            .map(|(id, port)| {
                let sdk::ScalarValue::Number(value) = output[&port.key] else {
                    panic!("Number output")
                };
                (*id, Value::Float(value))
            })
            .collect())
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
        self.task.take();
    }
}
fn fixture(write: bool) -> (Fixture, Host, EntryKey) {
    fixture_mode(write, false)
}
fn fixture_mode(write: bool, read_task: bool) -> (Fixture, Host, EntryKey) {
    let host = Host::new();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    let f = fixture_configured(!read_task, |program, import, target, _| {
        let reference = host
            .library
            .exact_ref(if read_task {
                "read_number_task"
            } else if write {
                "write_number"
            } else {
                "read_number"
            })
            .unwrap();
        let call = Arc::new(
            CompiledLibraryCall::new_public_property(
                reference.clone(),
                host.library.spec(),
                &reference.identity.contract_digest,
                Default::default(),
                import,
            )
            .unwrap(),
        );
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin", NodeKind::BeginPlay));
        graph.add_node(Node::new(
            "target",
            NodeKind::Const {
                value: Value::Handle(RuntimeHandle::Owner(target.owner)),
            },
        ));
        graph.add_node(Node::new(
            "call",
            if write || read_task {
                NodeKind::LibraryTask { call: call.clone() }
            } else {
                NodeKind::LibraryFunction { call: call.clone() }
            },
        ));
        graph
            .connect("target", "out", "call", "public_target")
            .unwrap();
        let mut entry_outputs = vec![];
        if write {
            graph.add_node(Node::new(
                "value",
                NodeKind::Const {
                    value: Value::Float(42.0),
                },
            ));
            graph
                .connect(
                    "value",
                    "out",
                    "call",
                    &call.inputs().keys().next().unwrap().to_string(),
                )
                .unwrap();
            graph.connect_execution("begin", "then", "call").unwrap();
        } else {
            let result: blueprint_definition::PortId = SystemIdGenerator.generate();
            entry_outputs.push(EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Float,
            });
            graph.add_node(Node::new(
                "return",
                NodeKind::Return {
                    outputs: [(result.to_string(), ValueType::Float)].into(),
                },
            ));
            graph
                .connect(
                    "call",
                    &call.outputs().keys().next().unwrap().to_string(),
                    "return",
                    &result.to_string(),
                )
                .unwrap();
            if read_task {
                graph.connect_execution("begin", "then", "call").unwrap();
                graph
                    .connect_execution("call", "completed", "return")
                    .unwrap();
            } else {
                graph.connect_execution("begin", "then", "return").unwrap();
            }
        }
        let graph_id = SystemIdGenerator.generate();
        program.sources.nodes.insert(
            (graph_id, "call".into()),
            SourceLocation {
                owner: program.owner,
                graph: graph_id,
                node: Some(SystemIdGenerator.generate()),
                pin: None,
                port: None,
            },
        );
        program.graphs.insert(graph_id, Arc::new(graph));
        program.entries.insert(
            entry,
            CompiledEntry {
                graph: graph_id,
                node: "begin".into(),
                inputs: vec![],
                outputs: entry_outputs,
            },
        );
        program.required_library_calls.push(call);
    });
    (f, host, entry)
}
fn started() -> (Fixture, Host, LibraryPublicNumberTaskPermit, usize) {
    let before = registered::factories();
    let (mut f, mut host, entry) = fixture(true);
    f.run.start(f.caller, entry, Default::default()).unwrap();
    f.run.tick(Duration::ZERO, &mut host).unwrap();
    let ticket = host.ticket.expect("real SDK factory was called by VM");
    let permit = f
        .run
        .prepare_library_public_number_task(ticket, &host)
        .unwrap();
    assert_eq!(registered::factories(), before + 1);
    assert!(matches!(
        host.task.as_mut().unwrap().poll(1),
        sdk::NativeTaskPoll::Pending { work_units: 1 }
    ));
    let number = host
        .task
        .as_mut()
        .unwrap()
        .take_public_number_write_request()
        .unwrap();
    assert_eq!(number, 42.0);
    f.run
        .submit_library_public_number_write(&permit, number, &host)
        .unwrap();
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(3.25)
    );
    (f, host, permit, before)
}
fn finish_sdk(
    host: &mut Host,
    ack: Result<(), LibraryCallError>,
) -> Result<HostValues, LibraryCallError> {
    let task = host.task.as_mut().unwrap();
    match ack {
        Ok(()) => task.complete_public_number_write(Ok(())).unwrap(),
        Err(error) => {
            let failure = match error.kind {
                LibraryCallErrorKind::Permission => sdk::PublicNumberWriteFailure::PermissionDenied,
                LibraryCallErrorKind::Budget => sdk::PublicNumberWriteFailure::BudgetExceeded,
                LibraryCallErrorKind::Cancelled => sdk::PublicNumberWriteFailure::Cancelled,
                _ => sdk::PublicNumberWriteFailure::Protocol,
            };
            let _ = task.reject_public_number_write(failure);
        }
    }
    let sdk::NativeTaskPoll::Ready { result, .. } = task.poll(1) else {
        panic!("original SDK Task must be terminal only after ack")
    };
    result
        .map(|output| {
            assert!(output.values().is_empty());
            HostValues::new()
        })
        .map_err(sdk_error)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn true_write_task_uses_factory_target_fifo_sdk_ack_and_original_completion_once() {
    let (mut f, mut host, mut permit, before) = started();
    let ticket = permit.ticket();
    assert_eq!(
        f.run
            .complete_library_task(ticket, Ok(Default::default()))
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Protocol
    );
    assert!(
        f.run
            .submit_library_public_number_write(&permit, 43.0, &host)
            .is_err()
    );
    f.run.tick(Duration::from_millis(1), &mut host).unwrap();
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(42.0)
    );
    assert_eq!(
        f.run.variable(f.other, f.variable).unwrap(),
        Value::Float(8.5)
    );
    let ack = f
        .run
        .take_library_public_number_write_ack(&mut permit, &host)
        .unwrap()
        .unwrap();
    let output = finish_sdk(&mut host, ack);
    assert!(
        f.run
            .take_library_public_number_write_ack(&mut permit, &host)
            .is_err()
    );
    f.run.limits.ready_items = 1;
    f.run.scheduler.enqueue(
        f.caller.owner.owner,
        ReadyWork {
            task: SystemIdGenerator.generate(),
            resume: None,
        },
    );
    assert_eq!(
        f.run
            .complete_library_task(ticket, output.clone())
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert!(f.run.scheduler.host_tickets.contains_key(&ticket));
    f.run.scheduler.ready.clear();
    f.run.scheduler.fair.clear();
    f.run.scheduler.scheduled.clear();
    f.run.complete_library_task(ticket, output).unwrap();
    f.run.tick(Duration::from_millis(2), &mut host).unwrap();
    assert!(!f.run.public.library_number_tasks.contains_key(&ticket));
    assert_eq!(registered::factories(), before + 1);
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(42.0)
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn true_write_task_rechecks_revoke_and_preserves_typed_failure_without_effect() {
    let (mut f, mut host, mut permit, _) = started();
    host.deny = true;
    f.run.tick(Duration::from_millis(1), &mut host).unwrap();
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(3.25)
    );
    let ack = f
        .run
        .take_library_public_number_write_ack(&mut permit, &host)
        .unwrap()
        .unwrap();
    assert_eq!(
        ack.as_ref().unwrap_err().kind,
        LibraryCallErrorKind::Permission
    );
    let output = finish_sdk(&mut host, ack);
    assert_eq!(
        output.as_ref().unwrap_err().kind,
        LibraryCallErrorKind::Permission
    );
    f.run
        .complete_library_task(permit.ticket(), output)
        .unwrap();
    f.run.tick(Duration::from_millis(2), &mut host).unwrap();
    assert_eq!(
        f.run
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
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn true_write_task_budget_failure_is_typed_and_paused_queue_does_not_execute() {
    let (mut f, mut host, mut permit, _) = started();
    f.run.pause().unwrap();
    f.run.tick(Duration::from_millis(1), &mut host).unwrap();
    assert!(
        f.run
            .revalidate_library_public_number_task(&permit, &host)
            .is_err()
    );
    assert!(
        f.run
            .take_library_public_number_write_ack(&mut permit, &host)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(3.25)
    );
    f.run.resume().unwrap();
    f.run
        .instances
        .get_mut(&f.target.instance)
        .unwrap()
        .state_epoch = u64::MAX;
    f.run.tick(Duration::from_millis(2), &mut host).unwrap();
    let ack = f
        .run
        .take_library_public_number_write_ack(&mut permit, &host)
        .unwrap()
        .unwrap();
    assert_eq!(ack.as_ref().unwrap_err().kind, LibraryCallErrorKind::Budget);
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(3.25)
    );
    let output = finish_sdk(&mut host, ack);
    assert_eq!(
        output.as_ref().unwrap_err().kind,
        LibraryCallErrorKind::Budget
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sdk_terminal_failure_cancels_unexecuted_setter_even_when_completion_fifo_is_full() {
    let (mut f, mut host, permit, _) = started();
    f.run.limits.ready_items = 1;
    // The queued target item already fills the FIFO. Failure retires it before
    // final admission, so a later scheduler tick cannot perform the old write.
    let failure = LibraryCallError::new(
        LibraryCallErrorKind::Cancelled,
        "test.sdk.cancelled",
        "cancelled",
    );
    let _ = f.run.complete_library_task(permit.ticket(), Err(failure));
    f.run.tick(Duration::from_millis(1), &mut host).unwrap();
    assert_eq!(
        f.run.variable(f.target, f.variable).unwrap(),
        Value::Float(3.25)
    );
    assert!(f.run.public.requests.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn true_public_query_borrows_runtime_number_and_uses_sdk_query_context() {
    let (mut f, mut host, entry) = fixture(false);
    f.run.start(f.caller, entry, Default::default()).unwrap();
    f.run.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.reads.len(), 1);
    assert_eq!(host.reads[0].0, f.target);
    assert_eq!(host.reads[0].1, 3.25);
    assert!(
        f.run.observe().diagnostics.is_empty(),
        "{:?}",
        f.run.observe().diagnostics
    );
    assert!(host.ticket.is_none());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn queued_public_writer_stop_and_caller_retirement_remove_authority_without_effect() {
    for stop in [false, true] {
        let (mut f, mut host, mut permit, _) = started();
        if stop {
            f.run.stop(&mut host);
        } else {
            f.run.destroy_owner(f.caller.owner, &mut host).unwrap();
        }
        assert!(f.run.public.library_number_tasks.is_empty());
        assert!(f.run.public.requests.is_empty());
        assert!(
            f.run
                .take_library_public_number_write_ack(&mut permit, &host)
                .is_err()
        );
        assert!(host.cancelled > 0);
        if !stop {
            assert_eq!(
                f.run.variable(f.target, f.variable).unwrap(),
                Value::Float(3.25)
            );
        }
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn queued_target_retirement_delivers_typed_failure_to_original_sdk_task() {
    let (mut f, mut host, mut permit, _) = started();
    f.run.destroy_owner(f.target.owner, &mut host).unwrap();
    let ack = f
        .run
        .take_library_public_number_write_ack(&mut permit, &host)
        .unwrap()
        .unwrap();
    assert!(ack.is_err());
    let output = finish_sdk(&mut host, ack);
    assert!(output.is_err());
    f.run
        .complete_library_task(permit.ticket(), output)
        .unwrap();
    f.run.tick(Duration::from_millis(1), &mut host).unwrap();
    assert!(f.run.public.library_number_tasks.is_empty());
}

#[test]
fn true_read_task_uses_original_readonly_public_variable_once_and_requires_current_grant() {
    for revoked in [false, true] {
        let (mut f, mut host, entry) = fixture_mode(false, true);
        f.run.start(f.caller, entry, Default::default()).unwrap();
        f.run.tick(Duration::ZERO, &mut host).unwrap();
        let ticket = host.ticket.unwrap();
        let permit = f
            .run
            .prepare_library_public_number_task(ticket, &host)
            .unwrap();
        let task = host.task.as_mut().unwrap();
        assert!(matches!(task.poll(1), sdk::NativeTaskPoll::Pending { .. }));
        assert!(task.take_public_number_read_request());
        assert!(!task.take_public_number_read_request());
        host.deny = revoked;
        if revoked {
            assert_eq!(
                f.run
                    .read_library_public_number_task(&permit, &host)
                    .unwrap_err()
                    .kind,
                LibraryCallErrorKind::Permission
            );
            assert_eq!(
                f.run.variable(f.target, f.variable).unwrap(),
                Value::Float(3.25)
            );
            continue;
        }
        let value = f
            .run
            .read_library_public_number_task(&permit, &host)
            .unwrap();
        assert_eq!(value, 3.25);
        assert!(
            f.run
                .read_library_public_number_task(&permit, &host)
                .is_err()
        );
        assert!(
            f.run
                .submit_library_public_number_write(&permit, 99.0, &host)
                .is_err()
        );
        let task = host.task.as_mut().unwrap();
        task.complete_public_number_read(value).unwrap();
        let sdk::NativeTaskPoll::Ready {
            result: Ok(output), ..
        } = task.poll(1)
        else {
            panic!()
        };
        assert_eq!(output.values()["value"], sdk::ScalarValue::Number(3.25));
        assert_eq!(
            f.run.variable(f.target, f.variable).unwrap(),
            Value::Float(3.25)
        );
    }
}
