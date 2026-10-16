//! Runtime-owned projection of the original suspended task's two argument groups.
//! Pure registered catalog fixture; no external guest or App execution is claimed.
use crate::*;
use blueprint::*;
use blueprint_definition::{function_library::*, *};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[derive(Default)]
struct ParameterHost {
    candidate: Option<LibraryTypeClosureCandidate>,
    tickets: Vec<HostTaskHandle>,
    calls: usize,
    cancelled: usize,
    forced: Option<HostTaskHandle>,
}
impl HostDispatcher for ParameterHost {
    fn authorize_library_type_closure(
        &self,
        _: RunId,
        candidate: &LibraryTypeClosureCandidate,
    ) -> Result<(), LibraryCallError> {
        if self.candidate.as_ref().is_some_and(|actual| {
            actual.source == candidate.source && actual.library == candidate.library
        }) {
            Ok(())
        } else {
            Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "test.parameter.catalog",
                "not the actual immutable catalog",
            ))
        }
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        mut args: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        args.clear(); // Neither original Runtime argument group comes back from this callback.
        let ticket = self.forced.unwrap_or(HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        });
        self.tickets.push(ticket);
        Ok(ticket)
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
}

struct Template {
    host: ParameterHost,
    source: Arc<LibraryTypeSource>,
    call: Arc<CompiledLibraryCall>,
    program: CompiledProgram,
    code: DefinitionSourceKey,
    entry: EntryKey,
    idle: EntryKey,
    input: Option<PortId>,
    result: PortId,
    record: TypeId,
    count: FieldId,
    gain: FieldId,
    text: FieldId,
}
struct Fixture {
    run: RunSession,
    host: ParameterHost,
    source: Arc<LibraryTypeSource>,
    call: Arc<CompiledLibraryCall>,
    program: Arc<CompiledProgram>,
    instance: InstanceHandle,
    entry: EntryKey,
    idle: EntryKey,
    input: Option<PortId>,
    result: PortId,
    record: TypeId,
    count: FieldId,
    gain: FieldId,
    text: FieldId,
}
fn template(with_input: bool, text_bytes: usize) -> Template {
    let namespace = SystemIdGenerator.next_raw();
    let record = derive_type_id(namespace, "options").unwrap();
    let count = derive_type_field_id(namespace, "options", "count").unwrap();
    let gain = derive_type_field_id(namespace, "options", "gain").unwrap();
    let text = derive_type_field_id(namespace, "options", "text").unwrap();
    let options = AuthorValue::Struct {
        ty: PinType::NamedType(record),
        fields: [
            (count, AuthorValue::Integer(255)),
            (gain, AuthorValue::Number(0.1)),
            (text, AuthorValue::String("p".repeat(text_bytes))),
        ]
        .into(),
    };
    let library = Arc::new(LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.runtime_parameters".into(),
        namespace,
        version: "1.0.0".into(),
        name: "Runtime parameters".into(),
        description: String::new(),
        types: vec![TypeDeclaration {
            id: record,
            name: "Options".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        id: count,
                        name: "count".into(),
                        data_type: PinType::Integer,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Integer,
                            constraints: ScalarConstraints::Integer {
                                min: Some(1),
                                max: Some(255),
                            },
                        }),
                    },
                    StructFieldDeclaration {
                        id: gain,
                        name: "gain".into(),
                        data_type: PinType::Number,
                        numeric: Some(NumericContract {
                            value_type: ScalarType::Number32,
                            constraints: ScalarConstraints::Number {
                                min: Some(0.),
                                max: Some(2.),
                            },
                        }),
                    },
                    StructFieldDeclaration {
                        id: text,
                        name: "text".into(),
                        data_type: PinType::String,
                        numeric: None,
                    },
                ],
            },
        }],
        functions: vec![CallableSpec {
            id: "compute".into(),
            version: "1.0.0".into(),
            name: "Compute".into(),
            category: "Test".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: if with_input {
                vec![CallablePortSpec {
                    key: "probe".into(),
                    name: "Probe".into(),
                    value_type: ScalarType::Boolean,
                    default: None,
                    constraints: ScalarConstraints::None,
                }]
            } else {
                vec![]
            },
            parameters: vec![
                CallableParameterSpec {
                    key: "options".into(),
                    name: "Options".into(),
                    value_type: ScalarType::Named(record),
                    default: Some(options),
                    constraints: ScalarConstraints::None,
                },
                CallableParameterSpec {
                    key: "enabled".into(),
                    name: "Enabled".into(),
                    value_type: ScalarType::Boolean,
                    default: Some(AuthorValue::Boolean(true)),
                    constraints: ScalarConstraints::None,
                },
            ],
            outputs: vec![CallablePortSpec {
                key: "count".into(),
                name: "Count".into(),
                value_type: ScalarType::Integer,
                default: None,
                constraints: ScalarConstraints::None,
            }],
            capabilities: vec![],
            errors: vec![],
        }],
    });
    library.validate(Default::default()).unwrap();
    let package_digest = format!("sha256:{}", "b".repeat(64));
    let source = LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        cell_blueprint_function::library_type_contract_digest(&library).unwrap(),
        LibraryTypePublication::Wasm {
            package_digest: package_digest.clone(),
        },
        Some(LibraryPackageSource {
            project: SystemIdGenerator.next_raw(),
            asset: SystemIdGenerator.next_raw(),
            revision: SystemIdGenerator.next_raw(),
        }),
    )
    .unwrap();
    let digest = cell_blueprint_function::contract_digest(&library, "compute").unwrap();
    let call = Arc::new(
        CompiledLibraryCall::new_typed(
            ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: "compute".into(),
                    contract_version: "1.0.0".into(),
                    contract_digest: digest.clone(),
                },
                implementation: ImplementationRef::Wasm {
                    package_digest,
                    module_digest: format!("sha256:{}", "c".repeat(64)),
                    entry_key: 0,
                    abi_version: 1,
                    profile: TYPED_WASM_PROFILE.into(),
                },
            },
            &library,
            &digest,
            Default::default(),
            source.clone(),
        )
        .unwrap(),
    );
    let host = ParameterHost {
        candidate: Some(LibraryTypeClosureCandidate {
            source: source.clone(),
            library: library.clone(),
        }),
        ..Default::default()
    };
    // This is the Blueprint code identity. Nominal parameter types retain the
    // separate complete Library publication and pinned package provenance.
    let code = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: source.package_source().unwrap().project,
            resource: SystemIdGenerator.next_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator.next_raw(),
            },
        },
        definition: SystemIdGenerator.generate(),
    };
    let mut program = CompiledProgram::new_with_source(
        SourceOwner {
            project: code.resource.project,
            resource: code.resource.resource,
            definition: code.definition,
        },
        code,
    )
    .unwrap();
    program.types = compile_library_type_table(&source, &library.types).unwrap();
    program.required_library_calls.push(call.clone());
    let input: Option<PortId> = with_input.then(|| SystemIdGenerator.generate());
    let result: PortId = SystemIdGenerator.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "task",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    if let Some(input) = input {
        graph.add_node(Node::new(
            "input",
            NodeKind::Input {
                name: input.to_string(),
                ty: ValueType::Bool,
            },
        ));
        graph
            .connect(
                "input",
                "out",
                "task",
                &call.inputs().keys().next().unwrap().to_string(),
            )
            .unwrap();
    }
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: [(result.to_string(), ValueType::Int)].into(),
        },
    ));
    graph
        .connect(
            "task",
            &call.outputs().keys().next().unwrap().to_string(),
            "return",
            &result.to_string(),
        )
        .unwrap();
    graph.connect_execution("begin", "then", "task").unwrap();
    graph
        .connect_execution("task", "completed", "return")
        .unwrap();
    let graph_id = SystemIdGenerator.generate();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: input
                .map(|id| {
                    vec![EntryPort {
                        id,
                        name: "probe".into(),
                        ty: ValueType::Bool,
                    }]
                })
                .unwrap_or_default(),
            outputs: vec![EntryPort {
                id: result,
                name: "count".into(),
                ty: ValueType::Int,
            }],
        },
    );
    program.sources.nodes.insert(
        (graph_id, "task".into()),
        SourceLocation {
            owner: program.owner,
            graph: graph_id,
            node: Some(SystemIdGenerator.generate()),
            pin: None,
            port: None,
        },
    );
    let mut idle_graph = Graph::new();
    idle_graph.add_node(Node::new("idle", NodeKind::BeginPlay));
    let idle_graph_id = SystemIdGenerator.generate();
    let idle = EntryKey::Task(SystemIdGenerator.generate());
    program.graphs.insert(idle_graph_id, Arc::new(idle_graph));
    program.entries.insert(
        idle,
        CompiledEntry {
            graph: idle_graph_id,
            node: "idle".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    Template {
        host,
        source,
        call,
        program,
        code,
        entry,
        idle,
        input,
        result,
        record,
        count,
        gain,
        text,
    }
}
fn install(t: Template) -> Fixture {
    let mut host = t.host;
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.as_ref().unwrap().clone()], &host)
        .unwrap();
    run.freeze_resources(vec![t.code.resource]).unwrap();
    let program = Arc::new(t.program);
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let instance = run
        .register_instance(owner, program.clone(), Default::default(), &host)
        .unwrap();
    run.mount_owner(owner, &mut host).unwrap();
    Fixture {
        run,
        host,
        source: t.source,
        call: t.call,
        program,
        instance,
        entry: t.entry,
        idle: t.idle,
        input: t.input,
        result: t.result,
        record: t.record,
        count: t.count,
        gain: t.gain,
        text: t.text,
    }
}
fn args(f: &Fixture) -> NamedValues {
    f.input
        .map(|id| [(id, Value::Bool(false))].into())
        .unwrap_or_default()
}
fn enqueue(f: &mut Fixture) {
    f.run.start(f.instance, f.entry, args(f)).unwrap();
}
fn suspended(with_input: bool) -> Fixture {
    let mut f = install(template(with_input, 128));
    enqueue(&mut f);
    f.run.tick(Duration::ZERO, &mut f.host).unwrap();
    assert_eq!(f.host.calls, 1);
    assert_eq!(f.run.observe().waiting, 1);
    f
}
fn assert_parameters(f: &Fixture, parameters: &BTreeMap<String, AuthorValue>) {
    assert_eq!(parameters.len(), 2);
    assert_eq!(parameters["enabled"], AuthorValue::Boolean(true));
    let AuthorValue::Struct { ty, fields } = &parameters["options"] else {
        panic!("original nominal parameter");
    };
    assert_eq!(*ty, PinType::NamedType(f.record));
    assert_eq!(fields[&f.count], AuthorValue::Integer(255));
    assert_eq!(fields[&f.gain], AuthorValue::Number(f64::from(0.1f32)));
    assert_eq!(fields[&f.text], AuthorValue::String("p".repeat(128)));
    let id = derive_parameter_id(
        f.call.reference().identity.library.namespace,
        "compute",
        "options",
    )
    .unwrap();
    let Some(ValueType::Typed(key)) = f.call.parameter_value_type(&id) else {
        panic!("resolved parameter type");
    };
    assert_eq!(key.id, f.record);
    let TypeSource::Library(actual) = &key.source else {
        panic!("full library provenance");
    };
    assert!(Arc::ptr_eq(actual, &f.source));
}
fn output() -> BTreeMap<String, AuthorValue> {
    [("count".into(), AuthorValue::Integer(255))].into()
}
macro_rules! runtime_test { ($name:ident,$body:block) => { #[cfg_attr(target_arch="wasm32",wasm_bindgen_test::wasm_bindgen_test)] #[cfg_attr(not(target_arch="wasm32"),test)] fn $name() $body }; }

runtime_test!(
    equal_full_source_metadata_and_distinct_receiver_arc_capture_both_groups_and_resume,
    {
        let mut t = template(false, 128);
        let metadata_source = t.source.clone();
        let receiver_source = Arc::new((*metadata_source).clone());
        assert_eq!(metadata_source, receiver_source);
        assert!(!Arc::ptr_eq(&metadata_source, &receiver_source));
        t.program.types = compile_library_type_table(
            &receiver_source,
            &t.host.candidate.as_ref().unwrap().library.types,
        )
        .unwrap();
        let mut f = install(t);
        let id = derive_parameter_id(
            f.call.reference().identity.library.namespace,
            "compute",
            "options",
        )
        .unwrap();
        let Some(ValueType::Typed(metadata_key)) = f.call.parameter_value_type(&id) else {
            panic!("actual compiled parameter type")
        };
        let (receiver_key, _) = f.program.types.get_key_value(metadata_key).unwrap();
        let TypeSource::Library(actual_receiver) = &receiver_key.source else {
            panic!("actual receiver source")
        };
        assert!(Arc::ptr_eq(actual_receiver, &receiver_source));
        // This is exactly the old capture/take gate, invoked read-only without
        // reverting production. It remains correct for an actual noncanonical
        // runtime value, but must not be applied directly to compiled metadata.
        let old_rejection = f
            .run
            .library_types
            .validate_receiver_source(metadata_key, &f.program.types)
            .unwrap_err();
        assert_eq!(old_rejection.kind, RuntimeErrorKind::InvalidHandle);
        assert!(old_rejection.message.contains("not canonical"));
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!("old metadata gate repro: {}", old_rejection.message);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_test::console_log!("old metadata gate repro: {}", old_rejection.message);
        f.run
            .library_types
            .validate_receiver_source(receiver_key, &f.program.types)
            .unwrap();

        enqueue(&mut f);
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.host.calls, 1);
        let ticket = f.host.tickets[0];
        let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
        let (inputs, parameters) = f
            .run
            .take_library_task_typed_arguments(&mut permit)
            .unwrap();
        assert!(
            inputs.is_empty(),
            "only the parameter carries a nominal type"
        );
        assert_parameters(&f, &parameters);
        drop((inputs, parameters));
        f.run
            .stage_library_task_typed_outputs(&mut permit, &output())
            .unwrap();
        f.run.limits.ready_items = 1;
        f.run.start(f.instance, f.idle, Default::default()).unwrap();
        let baseline = f.run.bytes_observation();
        for _ in 0..3 {
            assert_eq!(
                f.run
                    .complete_staged_library_task_typed(&mut permit)
                    .unwrap(),
                LibraryTaskTypedCompletion::RetryableNotAccepted
            );
            assert_eq!(f.run.bytes_observation(), baseline);
            assert_eq!(
                f.run.scheduler.host_tickets.get(&ticket),
                Some(&permit.scope().task)
            );
        }
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.run.take_completed().len(), 1);
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::Accepted
        );
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        let completed = f.run.take_completed();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].values[&f.result], Value::Int(255));
        assert!(f.run.observe().diagnostics.is_empty());
        assert_eq!(f.host.calls, 1);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);

        // Full Source equality is still required. Equal TypeId/layout with a
        // different pinned package revision cannot acquire the approved source.
        let mut wrong = template(false, 128);
        let mut foreign_provenance = wrong.source.package_source().unwrap();
        foreign_provenance.revision = SystemIdGenerator.next_raw();
        let foreign_source = LibraryTypeSource::new(
            wrong.source.identity().clone(),
            wrong.source.contract_version().into(),
            wrong.source.contract_digest().into(),
            wrong.source.publication().clone(),
            Some(foreign_provenance),
        )
        .unwrap();
        assert_ne!(foreign_source, wrong.source);
        wrong.program.types = compile_library_type_table(
            &foreign_source,
            &wrong.host.candidate.as_ref().unwrap().library.types,
        )
        .unwrap();
        let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
        run.freeze_library_types(
            vec![wrong.host.candidate.as_ref().unwrap().clone()],
            &wrong.host,
        )
        .unwrap();
        run.freeze_resources(vec![wrong.code.resource]).unwrap();
        let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
        assert!(
            run.register_instance(
                owner,
                Arc::new(wrong.program),
                Default::default(),
                &wrong.host
            )
            .is_err()
        );
        assert_eq!(wrong.host.calls, 0);
        assert!(run.library_typed_inputs.is_empty());
        assert_eq!(run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    parameter_only_named_task_captures_and_resumes_with_actual_source,
    {
        let mut f = suspended(false);
        assert!(f.call.inputs().is_empty());
        assert!(
            f.call
                .outputs()
                .values()
                .all(|port| port.value_type == ScalarType::Integer)
        );
        let ticket = f.host.tickets[0];
        let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
        let (inputs, parameters) = f
            .run
            .take_library_task_typed_arguments(&mut permit)
            .unwrap();
        assert!(inputs.is_empty());
        assert_parameters(&f, &parameters);
        assert!(
            f.run
                .take_library_task_typed_arguments(&mut permit)
                .is_err()
        );
        assert!(f.run.take_library_task_typed_inputs(&mut permit).is_err());
        drop((inputs, parameters));
        f.run
            .stage_library_task_typed_outputs(&mut permit, &output())
            .unwrap();
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::Accepted
        );
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        let completed = f.run.take_completed();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].values[&f.result], Value::Int(255));
        assert!(f.run.observe().diagnostics.is_empty());
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    one_take_moves_original_inputs_and_parameters_after_dispatcher_discards_copy,
    {
        let mut f = suspended(true);
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        let (inputs, parameters) = f
            .run
            .take_library_task_typed_arguments(&mut permit)
            .unwrap();
        assert_eq!(
            inputs,
            [("probe".into(), AuthorValue::Boolean(false))].into()
        );
        assert_parameters(&f, &parameters);
        assert!(
            f.run
                .take_library_task_typed_arguments(&mut permit)
                .is_err()
        );
        assert!(f.run.take_library_task_typed_inputs(&mut permit).is_err());
        drop((inputs, parameters));
        f.run.stop(&mut f.host);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    legacy_input_take_also_consumes_parameter_group_without_second_claim,
    {
        let mut f = suspended(true);
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        let inputs = f.run.take_library_task_typed_inputs(&mut permit).unwrap();
        assert_eq!(inputs["probe"], AuthorValue::Boolean(false));
        assert!(
            f.run
                .take_library_task_typed_arguments(&mut permit)
                .is_err()
        );
        drop(inputs);
        f.run.stop(&mut f.host);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    parameter_only_missing_manifest_or_weakened_layout_cannot_capture,
    {
        for mode in 0..2 {
            let t = template(false, 128);
            let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
            let host = t.host;
            let mut program = t.program;
            if mode == 1 {
                run.freeze_library_types(vec![host.candidate.as_ref().unwrap().clone()], &host)
                    .unwrap();
                let key = TypeKey {
                    source: TypeSource::Library(t.source.clone()),
                    id: t.record,
                };
                let CompiledTypeDeclaration::Struct { fields } =
                    program.types.get_mut(&key).unwrap()
                else {
                    unreachable!()
                };
                fields.get_mut(&t.gain).unwrap().numeric = None;
            }
            run.freeze_resources(vec![t.code.resource]).unwrap();
            let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
            assert!(
                run.register_instance(owner, Arc::new(program), Default::default(), &host)
                    .is_err(),
                "parameter-only source must participate in registration, mode={mode}"
            );
            assert_eq!(host.calls, 0);
            assert!(run.library_typed_inputs.is_empty());
            assert_eq!(run.bytes_observation().copy_bytes, 0);
        }
    }
);

runtime_test!(
    parameter_only_expired_proof_fails_before_host_dispatch_or_capture_credit,
    {
        let mut f = install(template(false, 128));
        enqueue(&mut f);
        let proof = Arc::downgrade(&f.host.candidate.as_ref().unwrap().library);
        drop(f.host.candidate.take());
        assert!(proof.upgrade().is_none());
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.host.calls, 0);
        assert!(f.run.library_typed_inputs.is_empty());
        assert!(f.run.scheduler.host_tickets.is_empty());
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
        assert!(
            f.run
                .observe()
                .diagnostics
                .iter()
                .any(|error| error.message.contains("expired"))
        );
    }
);

runtime_test!(
    parameter_proof_is_rechecked_at_take_and_both_groups_remain_unclaimed,
    {
        let mut f = suspended(true);
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        drop(f.host.candidate.take());
        let before = f.run.bytes_observation();
        assert_eq!(
            f.run
                .take_library_task_typed_arguments(&mut permit)
                .unwrap_err()
                .kind,
            RuntimeErrorKind::InvalidHandle
        );
        assert_eq!(f.run.bytes_observation(), before);
        assert_eq!(
            f.run
                .take_library_task_typed_inputs(&mut permit)
                .unwrap_err()
                .kind,
            RuntimeErrorKind::InvalidHandle
        );
        f.run.stop(&mut f.host);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    parameter_capture_credit_refusal_never_calls_dispatcher_or_retains_candidate,
    {
        let mut f = install(template(false, 32 * 1024));
        let full = f
            .call
            .preflight_task_projection(&f.program.types, &NamedValues::new(), Default::default())
            .unwrap();
        let inputs = f
            .call
            .preflight_input_projection(&f.program.types, &NamedValues::new(), Default::default())
            .unwrap();
        assert!(full.bytes >= 32 * 1024);
        assert!(
            full.bytes > inputs.bytes,
            "parameter capacity participates in the whole capture cost"
        );
        enqueue(&mut f);
        f.run.limits.live_bytes = f.run.live_bytes().saturating_add(full.bytes / 2);
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.host.calls, 0);
        assert!(f.run.library_typed_inputs.is_empty());
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
        let observation = f.run.observe();
        assert!(
            observation.diagnostics.iter().any(|error| {
                error.library_error.as_ref().is_some_and(|library| {
                    library.kind == LibraryCallErrorKind::Budget
                        && library.code == "cell.library.typed_preparation"
                        && library.message.contains("copy/control allocation")
                })
            }),
            "capture must refuse its actual parameter reservation before dispatch: {:?}",
            observation.diagnostics
        );
    }
);

runtime_test!(
    parameter_permit_owner_close_and_run_stop_retire_both_groups,
    {
        for owner_close in [true, false] {
            let mut f = suspended(true);
            let ticket = f.host.tickets[0];
            let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
            assert!(f.run.bytes_observation().copy_bytes > 0);
            if owner_close {
                f.run.close_owner(f.instance.owner, &mut f.host).unwrap();
            } else {
                f.run.stop(&mut f.host);
            }
            assert!(
                f.run
                    .take_library_task_typed_arguments(&mut permit)
                    .is_err()
            );
            assert!(
                f.run
                    .stage_library_task_typed_outputs(&mut permit, &output())
                    .is_err()
            );
            assert!(f.run.prepare_library_task_typed(ticket).is_err());
            assert!(f.run.library_typed_inputs.is_empty());
            assert!(f.run.scheduler.host_tickets.is_empty());
            assert!(
                f.run.bytes_observation().copy_bytes > 0,
                "external permit still owns captured parameter lifetime"
            );
            drop(permit);
            assert_eq!(f.run.bytes_observation().copy_bytes, 0);
            assert!(f.run.take_completed().is_empty());
        }
    }
);

runtime_test!(
    duplicate_task_ticket_cannot_replace_frozen_parameter_groups,
    {
        let mut f = suspended(true);
        let ticket = f.host.tickets[0];
        let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
        let original = permit.scope();
        f.host.forced = Some(ticket);
        enqueue(&mut f);
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.host.calls, 2);
        assert_eq!(
            f.run.scheduler.host_tickets.get(&ticket),
            Some(&original.task)
        );
        let (inputs, parameters) = f
            .run
            .take_library_task_typed_arguments(&mut permit)
            .unwrap();
        assert_eq!(inputs["probe"], AuthorValue::Boolean(false));
        assert_parameters(&f, &parameters);
        drop((inputs, parameters));
        f.run.stop(&mut f.host);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    parameter_permit_and_staged_completion_survive_full_fifo_once,
    {
        let mut f = suspended(true);
        let ticket = f.host.tickets[0];
        let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
        let (inputs, parameters) = f
            .run
            .take_library_task_typed_arguments(&mut permit)
            .unwrap();
        assert_parameters(&f, &parameters);
        drop((inputs, parameters));
        f.run
            .stage_library_task_typed_outputs(&mut permit, &output())
            .unwrap();
        f.run.limits.ready_items = 1;
        f.run.start(f.instance, f.idle, Default::default()).unwrap();
        let baseline = f.run.bytes_observation();
        for _ in 0..4 {
            assert_eq!(
                f.run
                    .complete_staged_library_task_typed(&mut permit)
                    .unwrap(),
                LibraryTaskTypedCompletion::RetryableNotAccepted
            );
            assert!(permit.is_staged());
            assert_eq!(f.run.bytes_observation(), baseline);
            assert_eq!(
                f.run.scheduler.host_tickets.get(&ticket),
                Some(&permit.scope().task)
            );
        }
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(
            f.run.take_completed().len(),
            1,
            "actual idle task freed the FIFO"
        );
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::Accepted
        );
        assert!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .is_err()
        );
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        let completed = f.run.take_completed();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].values[&f.result], Value::Int(255));
        assert_eq!(f.host.calls, 1);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);
