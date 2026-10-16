//! Actual suspended VM tickets and Runtime-owned typed completion candidates.
use crate::*;
use blueprint::*;
use blueprint_definition::{function_library::*, *};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[derive(Default)]
struct TypedHost {
    candidate: Option<LibraryTypeClosureCandidate>,
    tickets: Vec<HostTaskHandle>,
    calls: usize,
    cancelled: usize,
    forced_ticket: Option<HostTaskHandle>,
    foreign: bool,
}
impl HostDispatcher for TypedHost {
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
                "test.runtime_typed.catalog",
                "not the actual immutable catalog",
            ))
        }
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: &CompiledLibraryCall,
        mut arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        // The external dispatcher discards its copy. The permit must still
        // deliver the original VM DTO captured before this callback.
        arguments.clear();
        let mut ticket = self.forced_ticket.unwrap_or(HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        });
        if self.foreign {
            ticket.instance.generation += 1;
        }
        self.tickets.push(ticket);
        Ok(ticket)
    }
    fn cancel_task(&mut self, _: &InvocationScope, _: HostTaskHandle) {
        self.cancelled += 1;
    }
}
struct Fixture {
    run: RunSession,
    host: TypedHost,
    program: Arc<CompiledProgram>,
    instance: InstanceHandle,
    entry: EntryKey,
    idle: EntryKey,
    input: PortId,
    record: TypeId,
    count: FieldId,
    gain: FieldId,
    text: FieldId,
    source: Arc<LibraryTypeSource>,
    result: PortId,
}
fn catalog() -> (TypedHost, Arc<LibraryTypeSource>, Arc<CompiledLibraryCall>) {
    let namespace = SystemIdGenerator.next_raw();
    let record = derive_type_id(namespace, "sample").unwrap();
    let member = |key: &str, data_type, numeric| StructFieldDeclaration {
        id: derive_type_field_id(namespace, "sample", key).unwrap(),
        name: key.into(),
        data_type,
        numeric,
    };
    let library = Arc::new(LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.runtime_typed".into(),
        namespace,
        version: "1.0.0".into(),
        name: "Typed Runtime".into(),
        description: String::new(),
        types: vec![TypeDeclaration {
            id: record,
            name: "Sample".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    member(
                        "count",
                        PinType::Integer,
                        Some(NumericContract {
                            value_type: ScalarType::Integer,
                            constraints: ScalarConstraints::Integer {
                                min: Some(0),
                                max: Some(255),
                            },
                        }),
                    ),
                    member(
                        "gain",
                        PinType::Number,
                        Some(NumericContract {
                            value_type: ScalarType::Number32,
                            constraints: ScalarConstraints::Number {
                                min: Some(0.0),
                                max: Some(2.0),
                            },
                        }),
                    ),
                    member("text", PinType::String, None),
                ],
            },
        }],
        functions: vec![CallableSpec {
            id: "transform".into(),
            version: "1.0.0".into(),
            name: "Transform".into(),
            category: "Test".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![CallablePortSpec {
                key: "input".into(),
                name: "Input".into(),
                value_type: ScalarType::Named(record),
                default: None,
                constraints: ScalarConstraints::None,
            }],
            parameters: vec![],
            outputs: vec![
                CallablePortSpec {
                    key: "record".into(),
                    name: "Record".into(),
                    value_type: ScalarType::Named(record),
                    default: None,
                    constraints: ScalarConstraints::None,
                },
                CallablePortSpec {
                    key: "count".into(),
                    name: "Count".into(),
                    value_type: ScalarType::Integer,
                    default: None,
                    constraints: ScalarConstraints::None,
                },
            ],
            capabilities: vec![],
            errors: vec![CallableErrorSpec {
                code: "test.runtime_typed.rejected".into(),
                name: "Rejected".into(),
                description: String::new(),
                retryable: false,
            }],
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
    let digest = cell_blueprint_function::contract_digest(&library, "transform").unwrap();
    let call = Arc::new(
        CompiledLibraryCall::new_typed(
            ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: "transform".into(),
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
    (
        TypedHost {
            candidate: Some(LibraryTypeClosureCandidate {
                source: source.clone(),
                library,
            }),
            ..Default::default()
        },
        source,
        call,
    )
}
fn fixture_with(foreign: bool) -> Fixture {
    let (mut host, source, call) = catalog();
    host.foreign = foreign;
    let library = &host.candidate.as_ref().unwrap().library;
    let record = library.types[0].id;
    let count = derive_type_field_id(library.namespace, "sample", "count").unwrap();
    let gain = derive_type_field_id(library.namespace, "sample", "gain").unwrap();
    let text = derive_type_field_id(library.namespace, "sample", "text").unwrap();
    // The code source is a real published Blueprint fixture, never a forged
    // DefinitionSourceKey for the Library's nominal types.
    let definition = DefinitionSourceKey {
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
    let mut p = CompiledProgram::new_with_source(
        SourceOwner {
            project: definition.resource.project,
            resource: definition.resource.resource,
            definition: definition.definition,
        },
        definition,
    )
    .unwrap();
    p.types = compile_library_type_table(&source, &library.types).unwrap();
    p.required_library_calls.push(call.clone());
    let ty = ValueType::Typed(TypeKey {
        source: TypeSource::Library(source.clone()),
        id: record,
    });
    let input: PortId = SystemIdGenerator.generate();
    let result = *call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == "record")
        .unwrap()
        .0;
    let count_output = *call
        .outputs()
        .iter()
        .find(|(_, p)| p.key == "count")
        .unwrap()
        .0;
    let library_input = *call.inputs().keys().next().unwrap();
    let mut graph = Graph::new();
    graph.add_node(Node::new("start", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "input",
        NodeKind::Input {
            name: input.to_string(),
            ty: ty.clone(),
        },
    ));
    graph.add_node(Node::new(
        "task",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: [
                (result.to_string(), ty.clone()),
                (count_output.to_string(), ValueType::Int),
            ]
            .into(),
        },
    ));
    graph
        .connect("input", "out", "task", &library_input.to_string())
        .unwrap();
    for output in [result, count_output] {
        graph
            .connect("task", &output.to_string(), "return", &output.to_string())
            .unwrap();
    }
    graph.connect_execution("start", "then", "task").unwrap();
    graph
        .connect_execution("task", "completed", "return")
        .unwrap();
    let graph_id = SystemIdGenerator.generate();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    p.graphs.insert(graph_id, Arc::new(graph));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "start".into(),
            inputs: vec![EntryPort {
                id: input,
                name: "payload".into(),
                ty: ty.clone(),
            }],
            outputs: vec![
                EntryPort {
                    id: result,
                    name: "record".into(),
                    ty: ty.clone(),
                },
                EntryPort {
                    id: count_output,
                    name: "count".into(),
                    ty: ValueType::Int,
                },
            ],
        },
    );
    p.sources.nodes.insert(
        (graph_id, "task".into()),
        SourceLocation {
            owner: p.owner,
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
    p.graphs.insert(idle_graph_id, Arc::new(idle_graph));
    p.entries.insert(
        idle,
        CompiledEntry {
            graph: idle_graph_id,
            node: "idle".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let program = Arc::new(p);
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.as_ref().unwrap().clone()], &host)
        .unwrap();
    run.freeze_resources(vec![definition.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let instance = run
        .register_instance(owner, program.clone(), Default::default(), &host)
        .unwrap();
    run.mount_owner(owner, &mut host).unwrap();
    let payload = Value::Struct(
        TypedStructValue::new(
            &program.types,
            TypeKey {
                source: TypeSource::Library(source.clone()),
                id: record,
            },
            [
                (count, Value::Int(7)),
                (gain, Value::Float(0.1)),
                (text, Value::Str("original VM input".into())),
            ]
            .into(),
        )
        .unwrap(),
    );
    run.start(instance, entry, [(input, payload)].into())
        .unwrap();
    run.tick(Duration::ZERO, &mut host).unwrap();
    Fixture {
        run,
        host,
        program,
        instance,
        entry,
        idle,
        input,
        record,
        count,
        gain,
        text,
        source,
        result,
    }
}
fn fixture() -> Fixture {
    fixture_with(false)
}
fn outputs(f: &Fixture, count: i64, gain: f64) -> BTreeMap<String, AuthorValue> {
    [
        (
            "record".into(),
            AuthorValue::Struct {
                ty: PinType::NamedType(f.record),
                fields: [
                    (f.count, AuthorValue::Integer(count)),
                    (f.gain, AuthorValue::Number(gain)),
                    (f.text, AuthorValue::String("algorithm result".into())),
                ]
                .into(),
            },
        ),
        ("count".into(), AuthorValue::Integer(count)),
    ]
    .into()
}
fn start_again(f: &mut Fixture) {
    let payload = Value::Struct(
        TypedStructValue::new(
            &f.program.types,
            TypeKey {
                source: TypeSource::Library(f.source.clone()),
                id: f.record,
            },
            [
                (f.count, Value::Int(9)),
                (f.gain, Value::Float(0.2)),
                (f.text, Value::Str("second VM".into())),
            ]
            .into(),
        )
        .unwrap(),
    );
    f.run
        .start(f.instance, f.entry, [(f.input, payload)].into())
        .unwrap();
    f.run.tick(Duration::ZERO, &mut f.host).unwrap();
}
macro_rules! runtime_test { ($name:ident,$body:block) => { #[cfg_attr(target_arch="wasm32",wasm_bindgen_test::wasm_bindgen_test)] #[cfg_attr(not(target_arch="wasm32"),test)] fn $name() $body }; }

runtime_test!(
    typed_permit_captures_original_vm_once_and_resumes_canonical_result,
    {
        let mut f = fixture();
        assert_eq!(f.host.calls, 1);
        assert_eq!(f.run.observe().waiting, 1);
        let ticket = f.host.tickets[0];
        let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
        assert!(f.run.prepare_library_task_typed(ticket).is_err());
        let captured = f.run.take_library_task_typed_inputs(&mut permit).unwrap();
        assert!(f.run.take_library_task_typed_inputs(&mut permit).is_err());
        let AuthorValue::Struct { ty, fields } = &captured["input"] else {
            panic!("not the original nominal DTO")
        };
        assert_eq!(*ty, PinType::NamedType(f.record));
        assert_eq!(fields[&f.count], AuthorValue::Integer(7));
        assert_eq!(
            fields[&f.text],
            AuthorValue::String("original VM input".into())
        );
        assert_eq!(fields[&f.gain], AuthorValue::Number(f64::from(0.1f32)));
        let values = outputs(&f, 255, 0.2);
        f.run
            .stage_library_task_typed_outputs(&mut permit, &values)
            .unwrap();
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
        assert!(f.run.prepare_library_task_typed(ticket).is_err());
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        let completed = f.run.take_completed();
        assert_eq!(completed.len(), 1);
        let Value::Struct(value) = &completed[0].values[&f.result] else {
            panic!("VM did not resume typed output")
        };
        assert_eq!(value.fields()[&f.gain], Value::Float(f64::from(0.2f32)));
        let TypeSource::Library(actual) = &value.ty().source else {
            panic!("lost full Library source")
        };
        assert!(Arc::ptr_eq(actual, &f.source));
        assert!(
            f.run.bytes_observation().copy_bytes > 0,
            "actual external lifetime still holds permit credit"
        );
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
        assert_eq!(f.host.calls, 1);
    }
);

runtime_test!(
    typed_permit_rejects_bad_foreign_and_late_tickets_without_claiming_inputs,
    {
        let mut f = fixture();
        let ticket = f.host.tickets[0];
        let before = f.run.bytes_observation();
        let mut bad = ticket;
        bad.generation += 1;
        assert!(f.run.prepare_library_task_typed(bad).is_err());
        bad = ticket;
        bad.instance.generation += 1;
        assert!(f.run.prepare_library_task_typed(bad).is_err());
        bad = ticket;
        bad.task = SystemIdGenerator.generate();
        assert!(f.run.prepare_library_task_typed(bad).is_err());
        assert_eq!(f.run.bytes_observation(), before);
        let old_limit = f.run.limits.live_bytes;
        f.run.limits.live_bytes = f.run.live_bytes();
        assert_eq!(
            f.run.prepare_library_task_typed(ticket).err().unwrap().kind,
            RuntimeErrorKind::Budget
        );
        assert_eq!(f.run.bytes_observation(), before);
        assert!(f.run.library_typed_inputs.contains_key(&ticket));
        f.run.limits.live_bytes = old_limit;
        let mut permit = f.run.prepare_library_task_typed(ticket).unwrap();
        f.run.close_owner(f.instance.owner, &mut f.host).unwrap();
        assert!(f.run.take_library_task_typed_inputs(&mut permit).is_err());
        assert!(
            f.run
                .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 7, 0.1))
                .is_err()
        );
        assert!(f.run.prepare_library_task_typed(ticket).is_err());
        assert!(f.run.bytes_observation().copy_bytes > 0);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    typed_host_foreign_ticket_discards_capture_before_vm_wait_registration,
    {
        let f = fixture_with(true);
        assert_eq!(f.host.calls, 1);
        assert_eq!(f.host.cancelled, 1);
        assert!(f.run.scheduler.host_tickets.is_empty());
        assert!(f.run.library_typed_inputs.is_empty());
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
        assert!(
            f.run
                .observe()
                .diagnostics
                .iter()
                .any(|d| d.message.contains("foreign"))
        );
    }
);

runtime_test!(
    typed_host_duplicate_live_ticket_cannot_replace_the_first_permit,
    {
        let mut f = fixture();
        let first = f.host.tickets[0];
        let mut permit = f.run.prepare_library_task_typed(first).unwrap();
        let original = permit.scope();
        f.host.forced_ticket = Some(first);
        start_again(&mut f);
        assert_eq!(f.host.calls, 2);
        assert_eq!(
            f.run.scheduler.host_tickets.get(&first),
            Some(&original.task)
        );
        let captured = f.run.take_library_task_typed_inputs(&mut permit).unwrap();
        let AuthorValue::Struct { fields, .. } = &captured["input"] else {
            unreachable!()
        };
        assert_eq!(fields[&f.count], AuthorValue::Integer(7));
        f.run
            .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 8, 0.1))
            .unwrap();
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::Accepted
        );
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    typed_stage_invalid_tuple_numeric_or_foreign_nominal_has_no_candidate_or_credit,
    {
        let mut f = fixture();
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        let baseline = f.run.bytes_observation();
        let mut incomplete = outputs(&f, 7, 0.1);
        incomplete.remove("count");
        let mut unknown = outputs(&f, 7, 0.1);
        unknown.insert("foreign".into(), AuthorValue::Integer(0));
        let mut foreign = outputs(&f, 7, 0.1);
        let AuthorValue::Struct { ty, .. } = foreign.get_mut("record").unwrap() else {
            unreachable!()
        };
        *ty = PinType::NamedType(SystemIdGenerator.generate());
        let mut sourced = outputs(&f, 7, 0.1);
        let AuthorValue::Struct { ty, .. } = sourced.get_mut("record").unwrap() else {
            unreachable!()
        };
        *ty = PinType::LibraryType {
            import: SystemIdGenerator.generate(),
            type_id: f.record,
        };
        for values in [
            incomplete,
            unknown,
            foreign,
            sourced,
            outputs(&f, 256, 0.1),
            outputs(&f, 7, f64::MAX),
        ] {
            assert!(
                f.run
                    .stage_library_task_typed_outputs(&mut permit, &values)
                    .is_err()
            );
            assert!(!permit.is_staged());
            assert_eq!(f.run.bytes_observation(), baseline);
        }
        f.run
            .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 7, 0.1))
            .unwrap();
        assert!(permit.is_staged());
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    typed_stage_budget_rejects_before_freezing_and_stop_keeps_only_external_credit,
    {
        let mut f = fixture();
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        let limits = f.run.limits.live_bytes;
        f.run.limits.live_bytes = f.run.live_bytes();
        let before = f.run.bytes_observation();
        let error = f
            .run
            .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 7, 0.1))
            .unwrap_err();
        assert_eq!(error.kind, RuntimeErrorKind::Budget);
        assert!(!permit.is_staged());
        assert_eq!(f.run.bytes_observation(), before);
        f.run.limits.live_bytes = limits;
        f.run
            .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 7, 0.1))
            .unwrap();
        f.run.stop(&mut f.host);
        assert!(f.run.scheduler.host_tickets.is_empty());
        assert!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .is_err()
        );
        assert!(
            f.run.bytes_observation().copy_bytes > 0,
            "background lifetime still owns its credit"
        );
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    typed_fifo_backpressure_keeps_one_frozen_candidate_and_never_reruns_builder,
    {
        let mut f = fixture();
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        let builds = std::cell::Cell::new(0);
        let mut values = {
            builds.set(builds.get() + 1);
            outputs(&f, 255, 0.1)
        };
        f.run
            .stage_library_task_typed_outputs(&mut permit, &values)
            .unwrap();
        let AuthorValue::Struct { fields, .. } = values.get_mut("record").unwrap() else {
            unreachable!()
        };
        fields.insert(f.count, AuthorValue::Integer(1));
        fields.insert(
            f.text,
            AuthorValue::String("external DTO changed after stage".into()),
        );
        let original_limit = f.run.limits.ready_items;
        f.run.limits.ready_items = 1;
        f.run.start(f.instance, f.idle, Default::default()).unwrap();
        let before = f.run.bytes_observation();
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::RetryableNotAccepted
        );
        assert!(permit.is_staged());
        assert_eq!(f.run.bytes_observation(), before);
        assert_eq!(builds.get(), 1);
        assert_eq!(f.host.calls, 1);
        assert!(
            f.run
                .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 1, 0.2))
                .is_err()
        );
        assert_eq!(f.run.bytes_observation(), before);
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.run.take_completed().len(), 1);
        f.run.limits.ready_items = original_limit;
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::Accepted
        );
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        let completed = f.run.take_completed();
        assert_eq!(completed.len(), 1);
        let Value::Struct(value) = &completed[0].values[&f.result] else {
            unreachable!()
        };
        assert_eq!(value.fields()[&f.count], Value::Int(255));
        assert_eq!(
            value.fields()[&f.text],
            Value::Str("algorithm result".into())
        );
        assert_eq!(builds.get(), 1);
        assert_eq!(f.host.calls, 1);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    typed_stage_expired_manifest_cannot_publish_but_can_deliver_original_failure,
    {
        let mut f = fixture();
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        let before = f.run.bytes_observation();
        drop(f.host.candidate.take());
        let error = f
            .run
            .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 7, 0.1))
            .unwrap_err();
        assert_eq!(error.kind, RuntimeErrorKind::InvalidHandle);
        assert!(error.message.contains("expired"));
        assert!(!permit.is_staged());
        assert_eq!(f.run.bytes_observation(), before);
        f.run
            .stage_library_task_typed_error(
                &mut permit,
                LibraryCallError::new(
                    LibraryCallErrorKind::Business,
                    "test.runtime_typed.rejected",
                    "real backend failed",
                ),
            )
            .unwrap();
        assert_eq!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .unwrap(),
            LibraryTaskTypedCompletion::Accepted
        );
        f.run.tick(Duration::ZERO, &mut f.host).unwrap();
        assert!(f.run.observe().diagnostics.iter().any(|d| {
            d.library_error
                .as_ref()
                .is_some_and(|e| e.code == "test.runtime_typed.rejected" && e.source.is_some())
        }));
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);

runtime_test!(
    typed_program_missing_manifest_forged_layout_or_full_source_cannot_register,
    {
        let f = fixture();
        for mode in 0..3 {
            let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
            let mut program = (*f.program).clone();
            if mode != 0 {
                run.freeze_library_types(vec![f.host.candidate.as_ref().unwrap().clone()], &f.host)
                    .unwrap();
            }
            if mode == 1 {
                let key = TypeKey {
                    source: TypeSource::Library(f.source.clone()),
                    id: f.record,
                };
                let CompiledTypeDeclaration::Struct { fields } =
                    program.types.get_mut(&key).unwrap()
                else {
                    unreachable!()
                };
                fields.get_mut(&f.gain).unwrap().numeric = None;
            }
            if mode == 2 {
                let library = &f.host.candidate.as_ref().unwrap().library;
                let mut provenance = f.source.package_source().unwrap();
                provenance.revision = SystemIdGenerator.next_raw();
                let alien = LibraryTypeSource::new(
                    library.identity(),
                    "1".into(),
                    f.source.contract_digest().into(),
                    f.source.publication().clone(),
                    Some(provenance),
                )
                .unwrap();
                program
                    .library_type_sources
                    .insert(SystemIdGenerator.generate(), alien);
            }
            run.freeze_resources(vec![program.definition_source.unwrap().resource])
                .unwrap();
            let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
            let error = run
                .register_instance(owner, Arc::new(program), Default::default(), &f.host)
                .unwrap_err();
            assert_eq!(error.kind, RuntimeErrorKind::InvalidHandle);
            assert!(run.instances.is_empty());
            assert!(run.prepared_programs.is_empty());
            assert_eq!(run.bytes_observation().copy_bytes, 0);
        }
    }
);

runtime_test!(
    typed_final_admission_rechecks_manifest_and_preserves_candidate_on_rejection,
    {
        let mut f = fixture();
        let mut permit = f.run.prepare_library_task_typed(f.host.tickets[0]).unwrap();
        f.run
            .stage_library_task_typed_outputs(&mut permit, &outputs(&f, 7, 0.1))
            .unwrap();
        let baseline = f.run.bytes_observation();
        drop(f.host.candidate.take());
        assert!(
            f.run
                .complete_staged_library_task_typed(&mut permit)
                .is_err()
        );
        assert!(permit.is_staged());
        assert_eq!(f.run.bytes_observation(), baseline);
        assert!(
            f.run
                .scheduler
                .host_tickets
                .contains_key(&f.host.tickets[0])
        );
        assert_eq!(f.run.scheduler.ready_count(), 0);
        drop(permit);
        assert_eq!(f.run.bytes_observation().copy_bytes, 0);
    }
);
