use super::*;
use crate::{
    CompiledLibraryCall, CompiledPublicSignature, DefinitionSourceKey, LibraryCallError,
    LibraryCallErrorKind,
};
use blueprint_definition::function_library::*;

#[path = "invocation_library_capture_tests.rs"]
mod capture_tests;
#[path = "invocation_library_sync_capture_tests.rs"]
mod sync_capture_tests;

fn binding(effect: CallableEffect, kind: CallableKind) -> Arc<CompiledLibraryCall> {
    binding_with_input_key(effect, kind, "input")
}
fn binding_with_input_key(
    effect: CallableEffect,
    kind: CallableKind,
    input_key: &str,
) -> Arc<CompiledLibraryCall> {
    let field = |key: &str| CallablePortSpec {
        key: key.into(),
        name: key.into(),
        value_type: ScalarType::Integer,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let lib = LibrarySpec {
        types: Default::default(),
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.library".into(),
        namespace: cell_id::SystemIdGenerator.next_raw(),
        version: "1.0.0".into(),
        name: "test".into(),
        description: String::new(),
        functions: vec![CallableSpec {
            id: "calculate".into(),
            version: "1.0.0".into(),
            name: "calculate".into(),
            category: "test".into(),
            description: String::new(),
            effect,
            call_kind: kind,
            determinism: if effect == CallableEffect::Compute {
                CallableDeterminism::InputDeterministic
            } else {
                CallableDeterminism::Unspecified
            },
            query_epoch: if effect == CallableEffect::Query && kind == CallableKind::Function {
                QueryEpoch::HostEpoch
            } else {
                QueryEpoch::None
            },
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![field(input_key)],
            parameters: vec![],
            outputs: vec![field("first"), field("second")],
            capabilities: if effect == CallableEffect::Compute {
                vec![]
            } else {
                vec!["test.value".into()]
            },
            errors: vec![CallableErrorSpec {
                code: "test.library.rejected".into(),
                name: "rejected".into(),
                description: String::new(),
                retryable: false,
            }],
        }],
    };
    let digest = format!("sha256:{}", "a".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: lib.identity(),
            function_id: "calculate".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "test-1".into(),
            targets: vec![LibraryTarget::Native],
        },
    };
    Arc::new(CompiledLibraryCall::new(reference, &lib, &digest, Default::default()).unwrap())
}
fn port(call: &CompiledLibraryCall, key: &str) -> String {
    call.inputs()
        .iter()
        .chain(call.outputs())
        .find(|(_, p)| p.key == key)
        .unwrap()
        .0
        .to_string()
}
fn calculate(value: i64) -> (i64, i64) {
    (value + 1, value * 2)
}
#[derive(Default)]
struct LibraryHost {
    calls: usize,
    tasks: usize,
    epoch: u64,
    corrupt: bool,
    fail: bool,
    boundary: bool,
    cancelled: usize,
    public_calls: usize,
    sync_unmetered: bool,
    sync_error: Option<LibraryCallError>,
    sync_mask_meter_failure: bool,
}
impl Host for LibraryHost {
    fn variable_get(&mut self, _: &InvocationScope, _: VariableId) -> Result<Value, String> {
        Err("unused".into())
    }
    fn variable_set(&mut self, _: &InvocationScope, _: VariableId, _: Value) -> Result<(), String> {
        Err("unused".into())
    }
    fn self_value(&mut self, _: &InvocationScope) -> Result<Value, String> {
        Err("unused".into())
    }
    fn state_epoch(&self, _: &InvocationScope) -> u64 {
        self.epoch
    }
    fn operation_spec(&self, _: HostOperation) -> Option<HostOperationSpec> {
        None
    }
    fn query(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostValues, String> {
        Err("unused".into())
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
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
    fn safe_point_required(&self) -> bool {
        self.boundary && self.calls > 0
    }
    fn library_sync_number(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        input: f64,
        meter: crate::LibrarySyncMeter,
    ) -> Result<f64, LibraryCallError> {
        self.calls += 1;
        if !self.sync_unmetered {
            meter.initialize(100)?;
            meter.reserve_output(8)?;
            for _ in 0..6 {
                meter.charge(1)?;
            }
        }
        if self.sync_mask_meter_failure {
            let _ = meter.charge(2);
        }
        if let Some(error) = &self.sync_error {
            return Err(error.clone());
        }
        Ok(input * 2.0 + 1.0)
    }
    fn library_function(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        binding: &CompiledLibraryCall,
        args: NamedValues,
    ) -> Result<NamedValues, LibraryCallError> {
        self.calls += 1;
        if self.fail {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Business,
                "test.library.rejected",
                "algorithm rejected input",
            ));
        }
        let Value::Int(input) = args.values().next().unwrap() else {
            panic!()
        };
        let (first, second) = calculate(*input + self.epoch as i64);
        let mut output = NamedValues::new();
        for (id, p) in binding.outputs() {
            output.insert(
                *id,
                Value::Int(if p.key == "first" { first } else { second }),
            );
        }
        if self.corrupt {
            output.pop_first();
        }
        if binding.is_write() {
            self.epoch += 1;
        }
        Ok(output)
    }
    fn library_public_function(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        binding: &CompiledLibraryCall,
        target: RuntimeHandle,
        args: NamedValues,
    ) -> Result<NamedValues, LibraryCallError> {
        assert_eq!(target, RuntimeHandle::Owner(scope.owner));
        assert!(
            args.is_empty(),
            "receiver must never enter business arguments"
        );
        self.public_calls += 1;
        Ok(binding
            .outputs()
            .keys()
            .map(|id| (*id, Value::Float(4.0)))
            .collect())
    }
    fn begin_library_public_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        target: RuntimeHandle,
        args: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        assert_eq!(target, RuntimeHandle::Owner(scope.owner));
        assert_eq!(
            args.len(),
            1,
            "only Number business input may cross the SDK boundary"
        );
        assert_eq!(args.values().next(), Some(&Value::Float(7.0)));
        self.public_calls += 1;
        self.begin_library_task(scope, call, binding, args)
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        _: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.tasks += 1;
        Ok(HostTaskHandle {
            instance: scope.instance,
            task: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        })
    }
}
fn fixture(call: Arc<CompiledLibraryCall>) -> (CompiledProgram, EntryKey, PortId) {
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "call",
        if call.is_task() {
            NodeKind::LibraryTask { call: call.clone() }
        } else {
            NodeKind::LibraryFunction { call: call.clone() }
        },
    ));
    constant(&mut graph, "input", Value::Int(5));
    graph
        .connect("input", "out", "call", &port(&call, "input"))
        .unwrap();
    graph.add_node(Node::new("sum", NodeKind::Add));
    graph
        .connect("call", &port(&call, "first"), "sum", "lhs")
        .unwrap();
    graph
        .connect("call", &port(&call, "second"), "sum", "rhs")
        .unwrap();
    let result: PortId = cell_id::SystemIdGenerator.generate();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(result.to_string(), ValueType::Int)]),
        },
    ));
    graph
        .connect("sum", "sum", "return", &result.to_string())
        .unwrap();
    if call.is_task() || call.is_write() {
        graph.connect_execution("start", "then", "call").unwrap();
        graph
            .connect_execution(
                "call",
                if call.is_task() { "completed" } else { "then" },
                "return",
            )
            .unwrap();
    } else {
        graph.connect_execution("start", "then", "return").unwrap();
    }
    let (mut program, key) = program(
        graph,
        "start",
        vec![EntryPort {
            id: result,
            name: "result".into(),
            ty: ValueType::Int,
        }],
    );
    let graph = program.entries[&key].graph;
    program.sources.nodes.insert(
        (graph, "call".into()),
        SourceLocation {
            owner: program.owner,
            graph,
            node: Some(cell_id::SystemIdGenerator.generate()),
            pin: None,
            port: None,
        },
    );
    program.required_library_calls.push(call);
    (program, key, result)
}
fn vm(program: CompiledProgram, key: EntryKey) -> ProgramInvocation {
    ProgramInvocation::new(
        Arc::new(program),
        key,
        scope(),
        Default::default(),
        Default::default(),
    )
    .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m4b_library_task_resume_freezes_actual_receiver_source_before_cache() {
    let id = cell_id::SystemIdGenerator.generate();
    let field = cell_id::SystemIdGenerator.generate();
    let digest = format!("sha256:{}", "a".repeat(64));
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.task_canonical".into(),
        namespace: cell_id::SystemIdGenerator.next_raw(),
        version: "1.0.0".into(),
        name: "typed task".into(),
        description: String::new(),
        types: vec![blueprint_definition::TypeDeclaration {
            id,
            name: "Record".into(),
            body: blueprint_definition::TypeDeclarationKind::Struct {
                fields: vec![blueprint_definition::StructFieldDeclaration {
                    numeric: None,
                    id: field,
                    name: "text".into(),
                    data_type: blueprint_definition::PinType::String,
                }],
            },
        }],
        functions: vec![CallableSpec {
            id: "read".into(),
            version: "1.0.0".into(),
            name: "read".into(),
            category: "test".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![],
            parameters: vec![],
            outputs: vec![CallablePortSpec {
                key: "result".into(),
                name: "result".into(),
                value_type: ScalarType::Named(id),
                default: None,
                constraints: ScalarConstraints::None,
            }],
            capabilities: vec![],
            errors: vec![],
        }],
    };
    let make_source = || {
        crate::LibraryTypeSource::new(
            library.identity(),
            "1".into(),
            digest.clone(),
            crate::LibraryTypePublication::Builtin {
                release: "typed-task-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
            None,
        )
        .unwrap()
    };
    let receiver = make_source();
    let sender = make_source();
    assert_eq!(receiver, sender);
    assert!(!Arc::ptr_eq(&receiver, &sender));
    let table = crate::compile_library_type_table(&receiver, &library.types).unwrap();
    let sender_table = crate::compile_library_type_table(&sender, &library.types).unwrap();
    let value = Value::Struct(
        crate::TypedStructValue::new(
            &sender_table,
            crate::TypeKey {
                source: crate::TypeSource::Library(sender.clone()),
                id,
            },
            BTreeMap::from([(field, Value::Str("shared".repeat(1024)))]),
        )
        .unwrap(),
    );
    let call = Arc::new(
        CompiledLibraryCall::new_typed(
            ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: "read".into(),
                    contract_version: "1.0.0".into(),
                    contract_digest: digest.clone(),
                },
                implementation: ImplementationRef::Builtin {
                    implementation_release: "typed-task-1".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                },
            },
            &library,
            &digest,
            Default::default(),
            receiver.clone(),
        )
        .unwrap(),
    );
    let output = *call.outputs().keys().next().unwrap();
    let ty = ValueType::Typed(crate::TypeKey {
        source: crate::TypeSource::Library(receiver.clone()),
        id,
    });
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "task",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ty.clone())]),
        },
    ));
    graph.connect_execution("start", "then", "task").unwrap();
    graph
        .connect_execution("task", "completed", "return")
        .unwrap();
    graph
        .connect("task", &output.to_string(), "return", &output.to_string())
        .unwrap();
    let (mut p, key) = program(
        graph,
        "start",
        vec![EntryPort {
            id: output,
            name: "result".into(),
            ty,
        }],
    );
    p.definition_source = Some(crate::DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: p.owner.project,
            resource: p.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [9; 32],
            },
        },
        definition: p.owner.definition,
    });
    p.types = table;
    p.required_library_calls.push(call);
    let mut invocation = vm(p, key);
    let mut host = LibraryHost::default();
    let InvocationState::Suspended(Suspension::HostTask { ticket }) =
        complete(&mut invocation, &mut host, 3)
    else {
        panic!("not awaiting typed library task")
    };
    invocation
        .resume(ResumePayload::LibraryTask {
            ticket,
            result: Ok(BTreeMap::from([(output.to_string(), value.clone())])),
        })
        .unwrap();
    let InvocationState::Completed(values) = complete(&mut invocation, &mut host, 3) else {
        panic!("typed library task did not complete")
    };
    let Value::Struct(result) = &values[&output] else {
        panic!("typed task lost record")
    };
    let crate::TypeSource::Library(actual) = &result.ty().source else {
        panic!("typed task lost source")
    };
    assert!(Arc::ptr_eq(actual, &receiver));
    let Value::Struct(original) = &value else {
        unreachable!()
    };
    let crate::TypeSource::Library(actual) = &original.ty().source else {
        unreachable!()
    };
    assert!(Arc::ptr_eq(actual, &sender));
    assert_eq!(result.fields(), original.fields());
    assert_eq!(host.tasks, 1);
}

#[test]
fn library_compute_runs_real_algorithm_and_shares_both_outputs_once() {
    let (p, key, result) = fixture(binding(CallableEffect::Compute, CallableKind::Function));
    let mut host = LibraryHost::default();
    assert_eq!(
        complete(&mut vm(p, key), &mut host, 1),
        InvocationState::Completed(BTreeMap::from([(result, Value::Int(16))]))
    );
    assert_eq!(host.calls, 1);
}
#[test]
fn library_write_outputs_do_not_repeat_effect_and_obey_safe_point() {
    let (p, key, result) = fixture(binding(CallableEffect::Write, CallableKind::Function));
    let mut vm = vm(p, key);
    let mut host = LibraryHost {
        boundary: true,
        ..Default::default()
    };
    assert_eq!(vm.step(&mut host, 100).state, InvocationState::Yielded);
    assert_eq!(host.calls, 1);
    host.boundary = false;
    assert_eq!(
        complete(&mut vm, &mut host, 1),
        InvocationState::Completed(BTreeMap::from([(result, Value::Int(16))]))
    );
    assert_eq!(host.calls, 1);
}
#[test]
fn library_missing_binding_wrong_kind_and_implicit_cast_are_rejected_before_calls() {
    let (mut p, key, _) = fixture(binding(CallableEffect::Compute, CallableKind::Function));
    p.required_library_calls.clear();
    assert!(
        ProgramInvocation::new(
            Arc::new(p),
            key,
            scope(),
            Default::default(),
            Default::default()
        )
        .is_err()
    );
    let (mut p, key, _) = fixture(binding(CallableEffect::Compute, CallableKind::Function));
    let graph = Arc::make_mut(p.graphs.values_mut().next().unwrap());
    graph.nodes.insert(
        "input".into(),
        Node::new(
            "input",
            NodeKind::Const {
                value: Value::Float(5.0),
            },
        ),
    );
    assert!(
        ProgramInvocation::new(
            Arc::new(p),
            key,
            scope(),
            Default::default(),
            Default::default()
        )
        .is_err()
    );
}
#[test]
fn library_business_error_retains_code_and_frozen_identity_without_default_result() {
    let (p, key, _) = fixture(binding(CallableEffect::Compute, CallableKind::Function));
    let mut vm = vm(p, key);
    let mut host = LibraryHost {
        fail: true,
        ..Default::default()
    };
    assert!(matches!(
        complete(&mut vm, &mut host, 10),
        InvocationState::Faulted(_)
    ));
    let error = vm.library_error().unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Business);
    assert_eq!(error.code, "test.library.rejected");
    assert!(error.source.as_ref().unwrap().node.is_some());
    assert_eq!(
        error.reference.as_ref().unwrap().identity.function_id,
        "calculate"
    );
}
#[test]
fn library_partial_output_never_completes() {
    let (p, key, _) = fixture(binding(CallableEffect::Compute, CallableKind::Function));
    let mut vm = vm(p, key);
    let mut host = LibraryHost {
        corrupt: true,
        ..Default::default()
    };
    assert!(matches!(
        complete(&mut vm, &mut host, 10),
        InvocationState::Faulted(_)
    ));
    assert_eq!(
        vm.library_error().unwrap().kind,
        LibraryCallErrorKind::Output
    );
}
#[test]
fn library_task_uses_original_ticket_and_complete_result_schema() {
    let call = binding(CallableEffect::Compute, CallableKind::Task);
    let (p, key, result) = fixture(call.clone());
    let mut vm = vm(p, key);
    let mut host = LibraryHost::default();
    let InvocationState::Suspended(Suspension::HostTask { ticket }) =
        complete(&mut vm, &mut host, 10)
    else {
        panic!()
    };
    assert_eq!(host.tasks, 1);
    let mut wrong = ticket;
    wrong.generation += 1;
    assert!(
        vm.resume(ResumePayload::LibraryTask {
            ticket: wrong,
            result: Ok(Default::default())
        })
        .is_err()
    );
    let (first, second) = calculate(5);
    vm.resume(ResumePayload::LibraryTask {
        ticket,
        result: Ok(BTreeMap::from([
            (port(&call, "first"), Value::Int(first)),
            (port(&call, "second"), Value::Int(second)),
        ])),
    })
    .unwrap();
    assert_eq!(
        complete(&mut vm, &mut host, 10),
        InvocationState::Completed(BTreeMap::from([(result, Value::Int(16))]))
    );
    assert!(
        vm.resume(ResumePayload::LibraryTask {
            ticket,
            result: Ok(Default::default())
        })
        .is_err()
    );
}
#[test]
fn library_cancel_retires_waiting_guest_via_host() {
    let (p, key, _) = fixture(binding(CallableEffect::Compute, CallableKind::Task));
    let mut vm = vm(p, key);
    let mut host = LibraryHost::default();
    complete(&mut vm, &mut host, 10);
    vm.cancel(&mut host);
    assert_eq!(host.cancelled, 1);
    assert_eq!(vm.state(), &InvocationState::Cancelled);
}
#[test]
fn pure_function_and_synchronous_function_reject_library_effect_or_wait_before_host() {
    let (mut p, key, _) = fixture(binding(CallableEffect::Write, CallableKind::Function));
    let export = cell_id::SystemIdGenerator.generate();
    let entry = p.entries.remove(&key).unwrap();
    p.entries.insert(EntryKey::Function(export), entry);
    p.function_purities.insert(export, FunctionPurity::Pure);
    assert!(p.validate().is_err());
    let (mut p, key, _) = fixture(binding(CallableEffect::Compute, CallableKind::Task));
    let export = cell_id::SystemIdGenerator.generate();
    let entry = p.entries.remove(&key).unwrap();
    p.entries.insert(EntryKey::Function(export), entry);
    p.function_purities.insert(export, FunctionPurity::Impure);
    let mut vm = vm(p, EntryKey::Function(export));
    let mut host = LibraryHost::default();
    assert!(matches!(
        complete(&mut vm, &mut host, 10),
        InvocationState::Faulted(_)
    ));
    assert_eq!(host.tasks, 0);
}

#[test]
fn business_error_field_is_validated_before_diagnostic_truncation() {
    let key = "a".repeat(64);
    let binding = binding_with_input_key(CallableEffect::Compute, CallableKind::Function, &key);
    let mut error = LibraryCallError::new(
        LibraryCallErrorKind::Business,
        "test.library.rejected",
        "rejected",
    );
    error.field = Some(key.clone());
    assert_eq!(
        error.clone().attributed(&binding, None).kind,
        LibraryCallErrorKind::Business
    );
    error.field = Some(format!("{key}x"));
    let error = error.attributed(&binding, None);
    assert_eq!(error.kind, LibraryCallErrorKind::Protocol);
    assert_eq!(error.code, "cell.library.undeclared_error");
    assert_eq!(error.field, None);
}

fn public_number_fixture(write: bool) -> (CompiledProgram, EntryKey, PortId) {
    use blueprint_definition::{
        ImportId, InterfaceKind, PinType, PortDeclaration, PublicInterfaceSignature,
        QualifiedInterface,
    };
    let mut ids = cell_id::SystemIdGenerator;
    let import: ImportId = ids.generate();
    let port = CallablePortSpec {
        key: "value".into(),
        name: "Value".into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    };
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "org.cell.ui_public_property".into(),
        namespace: "687ec3d2-3de6-4ea6-927f-0d2310deef29".parse().unwrap(),
        version: "1.0.0".into(),
        name: "Public Number".into(),
        description: String::new(),
        types: vec![],
        functions: vec![CallableSpec {
            id: if write { "write_number" } else { "read_number" }.into(),
            version: "1.0.0".into(),
            name: "Number".into(),
            category: "UI".into(),
            description: String::new(),
            effect: if write {
                CallableEffect::Write
            } else {
                CallableEffect::Query
            },
            call_kind: if write {
                CallableKind::Task
            } else {
                CallableKind::Function
            },
            determinism: CallableDeterminism::Unspecified,
            query_epoch: if write {
                QueryEpoch::None
            } else {
                QueryEpoch::HostEpoch
            },
            state_model: CallableStateModel::Invocation,
            host_context: Some(HostContextSpec::UiPublicPropertyNumber),
            inputs: if write { vec![port.clone()] } else { vec![] },
            outputs: if write { vec![] } else { vec![port] },
            parameters: vec![],
            errors: vec![],
            capabilities: vec![
                if write {
                    "ui.public_property.write"
                } else {
                    "ui.public_property.read"
                }
                .into(),
            ],
        }],
    };
    let digest = format!("sha256:{}", "a".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: library.functions[0].id.clone(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "cell-ui-public-property-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    assert!(
        CompiledLibraryCall::new(reference.clone(), &library, &digest, Default::default()).is_err()
    );
    let call = Arc::new(
        CompiledLibraryCall::new_public_property(
            reference,
            &library,
            &digest,
            Default::default(),
            import,
        )
        .unwrap(),
    );
    assert_eq!(call.public_context_import(), Some(import));
    assert_eq!(
        call.input_types().get("public_target"),
        Some(&ValueType::Handle)
    );
    assert_eq!(call.inputs().len(), usize::from(write));
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new("receiver", NodeKind::OwnerValue));
    graph.add_node(Node::new(
        "call",
        if write {
            NodeKind::LibraryTask { call: call.clone() }
        } else {
            NodeKind::LibraryFunction { call: call.clone() }
        },
    ));
    graph
        .connect("receiver", "out", "call", "public_target")
        .unwrap();
    let result: PortId = ids.generate();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: if write {
                BTreeMap::new()
            } else {
                BTreeMap::from([(result.to_string(), ValueType::Float)])
            },
        },
    ));
    if write {
        constant(&mut graph, "number", Value::Float(7.0));
        graph
            .connect(
                "number",
                "out",
                "call",
                &call.inputs().keys().next().unwrap().to_string(),
            )
            .unwrap();
        graph.connect_execution("start", "then", "call").unwrap();
        graph
            .connect_execution("call", "completed", "return")
            .unwrap();
    } else {
        graph
            .connect(
                "call",
                &call.outputs().keys().next().unwrap().to_string(),
                "return",
                &result.to_string(),
            )
            .unwrap();
        graph.connect_execution("start", "then", "return").unwrap();
    }
    let (mut p, key) = program(
        graph,
        "start",
        if write {
            vec![]
        } else {
            vec![EntryPort {
                id: result,
                name: "result".into(),
                ty: ValueType::Float,
            }]
        },
    );
    let definition = ids.generate();
    let resource = ids.next_raw();
    let input: PortId = ids.generate();
    let output: PortId = ids.generate();
    let raw = PublicInterfaceSignature {
        required_library_types: vec![],
        required_import_types: vec![],
        required_types: vec![],
        declaration_source: None,
        qualified: QualifiedInterface {
            project: p.owner.project,
            owner_asset: resource,
            definition,
            export: ids.generate(),
        },
        kind: InterfaceKind::Property,
        inputs: if write {
            vec![PortDeclaration {
                id: input,
                name: "value".into(),
                data_type: PinType::Number,
            }]
        } else {
            vec![]
        },
        outputs: vec![PortDeclaration {
            id: output,
            name: "value".into(),
            data_type: PinType::Number,
        }],
    };
    let frozen = FrozenResourceRef {
        project: p.owner.project,
        resource,
        kind: ResourceKind::Ui,
        version: ResourceVersion::Published {
            revision: ids.next_raw(),
        },
    };
    p.imports.insert(
        import,
        CompiledInterfaceImport {
            resource: frozen,
            signature: raw.clone(),
        },
    );
    p.import_signatures.insert(
        import,
        CompiledPublicSignature {
            declaration: raw,
            definition_source: DefinitionSourceKey {
                resource: frozen,
                definition,
            },
            inputs: if write {
                vec![EntryPort {
                    id: input,
                    name: "value".into(),
                    ty: ValueType::Float,
                }]
            } else {
                vec![]
            },
            outputs: vec![EntryPort {
                id: output,
                name: "value".into(),
                ty: ValueType::Float,
            }],
            type_sources: Default::default(),
            library_type_sources: Default::default(),
        },
    );
    p.required_library_calls.push(call);
    (p, key, result)
}
#[test]
fn public_library_receiver_is_host_only_and_import_signature_is_required() {
    let (p, key, result) = public_number_fixture(false);
    assert!(p.validate().is_ok());
    let mut host = LibraryHost::default();
    let mut invocation = vm(p.clone(), key);
    assert_eq!(
        complete(&mut invocation, &mut host, 3),
        InvocationState::Completed(BTreeMap::from([(result, Value::Float(4.0))]))
    );
    assert_eq!(host.public_calls, 1);
    assert_eq!(host.calls, 0);
    let mut bad = p.clone();
    bad.import_signatures.clear();
    assert!(bad.validate().is_err());
    let mut bad = p;
    bad.import_signatures.values_mut().next().unwrap().outputs[0].ty = ValueType::Str;
    assert!(bad.validate().is_err());
}
#[test]
fn public_library_writer_uses_distinct_task_hook_and_waits_for_typed_resume() {
    let (p, key, _) = public_number_fixture(true);
    assert!(p.validate().is_ok());
    let mut host = LibraryHost::default();
    let mut invocation = vm(p, key);
    let InvocationState::Suspended(Suspension::HostTask { ticket }) =
        complete(&mut invocation, &mut host, 3)
    else {
        panic!("writer must wait")
    };
    assert_eq!(host.public_calls, 1);
    assert_eq!(host.tasks, 1);
    assert_eq!(host.calls, 0);
    invocation
        .resume(ResumePayload::LibraryTask {
            ticket,
            result: Ok(Default::default()),
        })
        .unwrap();
    assert_eq!(
        complete(&mut invocation, &mut host, 3),
        InvocationState::Completed(Default::default())
    );
}

#[test]
fn sync_number_direct_entry_caches_aliases_and_requires_actual_vm_meter_accounting() {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].inputs.truncate(1);
    let digest = format!("sha256:{}", "a".repeat(64));
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "lerp".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Wasm {
            package_digest: format!("sha256:{}", "b".repeat(64)),
            module_digest: format!("sha256:{}", "c".repeat(64)),
            abi_version: 1,
            profile: SYNC_NUMBER_WASM_PROFILE.into(),
            entry_key: 0,
        },
    };
    let call = Arc::new(
        CompiledLibraryCall::new(reference, &library, &digest, Default::default()).unwrap(),
    );
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "call",
        NodeKind::LibraryFunction { call: call.clone() },
    ));
    constant(&mut graph, "input", Value::Float(3.0));
    graph
        .connect("input", "out", "call", &port(&call, "a"))
        .unwrap();
    graph.add_node(Node::new("sum", NodeKind::Add));
    graph
        .connect("call", &port(&call, "result"), "sum", "lhs")
        .unwrap();
    graph
        .connect("call", &port(&call, "result"), "sum", "rhs")
        .unwrap();
    let output: PortId = cell_id::SystemIdGenerator.generate();
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(output.to_string(), ValueType::Float)]),
        },
    ));
    graph
        .connect("sum", "sum", "return", &output.to_string())
        .unwrap();
    graph.connect_execution("start", "then", "return").unwrap();
    let (mut program, key) = program(
        graph,
        "start",
        vec![EntryPort {
            id: output,
            name: "result".into(),
            ty: ValueType::Float,
        }],
    );
    program.required_library_calls.push(call);
    let mut invocation = vm(program.clone(), key.clone());
    let mut host = LibraryHost::default();
    let mut reported = 0u64;
    for _ in 0..100 {
        if invocation.is_terminal() {
            break;
        }
        let result = invocation.step(&mut host, 1000);
        assert!(result.steps_consumed <= 1000);
        reported += u64::from(result.steps_consumed);
    }
    assert_eq!(
        reported,
        invocation.steps_used(),
        "scheduler report includes actual sync dispatch/output/gas instructions"
    );
    assert_eq!(
        host.calls, 1,
        "two aliases must use the original Pure frame cache"
    );
    assert_eq!(
        invocation.state(),
        &InvocationState::Completed(BTreeMap::from([(output, Value::Float(14.0))]))
    );
    assert!(invocation.steps_used() >= 8);
    let mut tiny = vm(program.clone(), key.clone());
    let mut tiny_host = LibraryHost::default();
    for _ in 0..100 {
        if tiny.is_terminal() {
            break;
        }
        let result = tiny.step(&mut tiny_host, 2);
        assert!(result.steps_consumed <= 2);
    }
    assert_eq!(
        tiny.library_error().unwrap().kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(
        tiny.library_error().unwrap().code,
        "cell.library.sync_slice_budget"
    );
    assert_eq!(
        tiny_host.calls, 1,
        "slice refusal must not restart or complete the guest"
    );
    let mut invocation = vm(program, key);
    let mut host = LibraryHost {
        sync_unmetered: true,
        ..Default::default()
    };
    for _ in 0..100 {
        if invocation.is_terminal() {
            break;
        }
        invocation.step(&mut host, 1000);
    }
    assert_eq!(
        invocation.library_error().unwrap().code,
        "cell.library.sync_meter"
    );
}
