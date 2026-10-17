//! Exact frozen code/endpoint plans; these are Runtime tests, not Widget/App acceptance.
use super::*;
use blueprint_definition::{BindingId, ExportId, VariableId};

struct Fixture {
    run: RunSession,
    caller: InstanceHandle,
    target: InstanceHandle,
    other: InstanceHandle,
    import: ImportId,
    export: ExportId,
    variable: VariableId,
    slot: RuntimePublicSlotHandle,
    object: RuntimeObjectHandle,
}
fn resource(project: cell_id::CellId, kind: ResourceKind) -> FrozenResourceRef {
    FrozenResourceRef {
        project,
        resource: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        kind,
        version: ResourceVersion::Published {
            revision: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        },
    }
}
fn program(source: DefinitionSourceKey) -> CompiledProgram {
    CompiledProgram::new_with_source(
        SourceOwner {
            project: source.resource.project,
            resource: source.resource.resource,
            definition: source.definition,
        },
        source,
    )
    .unwrap()
}
fn plan(source: DefinitionSourceKey, endpoint: FrozenResourceRef) -> InstanceBindingPlan {
    InstanceBindingPlan {
        binding_owner: BindingOwner {
            project: endpoint.project,
            asset: endpoint.resource,
            slot: SystemIdGenerator.generate(),
        },
        endpoint_source: endpoint,
        definition_source: source,
        bindings: Default::default(),
        initial_values: Default::default(),
        variable_bindings: Default::default(),
        imports: Default::default(),
    }
}
fn fixture(writable: bool) -> Fixture {
    fixture_configured(writable, |_, _, _, _| {})
}
fn fixture_configured(
    writable: bool,
    configure: impl FnOnce(&mut CompiledProgram, ImportId, InstanceHandle, InstanceHandle),
) -> Fixture {
    let project = SystemIdGenerator.generate::<OwnerId>().into_raw();
    let code = resource(project, ResourceKind::BlueprintLibrary);
    let endpoint = resource(project, ResourceKind::Ui);
    let caller_endpoint = resource(project, ResourceKind::Ui);
    let source = DefinitionSourceKey {
        resource: code,
        definition: SystemIdGenerator.generate(),
    };
    let export = SystemIdGenerator.generate();
    let variable = SystemIdGenerator.generate();
    let input = SystemIdGenerator.generate();
    let output = SystemIdGenerator.generate();
    let signature = PublicInterfaceSignature {
        qualified: blueprint_definition::QualifiedInterface {
            project,
            owner_asset: code.resource,
            definition: source.definition,
            export,
        },
        declaration_source: Some(blueprint_definition::DeclarationSource {
            project,
            asset: code.resource,
            definition: source.definition,
            pinned_revision: match code.version {
                ResourceVersion::Published { revision } => Some(revision),
                _ => None,
            },
        }),
        kind: InterfaceKind::Property,
        required_types: vec![],
        required_import_types: vec![],
        required_library_types: vec![],
        inputs: if writable {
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
    let compiled = CompiledPublicSignature {
        declaration: signature.clone(),
        definition_source: source,
        inputs: if writable {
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
    };
    let mut target_program = program(source);
    target_program
        .variables
        .insert(variable, (ValueType::Float, Value::Float(3.25)));
    target_program.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Property { variable },
        },
    );
    target_program
        .public_signatures
        .insert(export, compiled.clone());
    let target_program = Arc::new(target_program);
    let mut target_plan = plan(source, endpoint);
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_resources(vec![code, endpoint, caller_endpoint])
        .unwrap();
    let target_owner = run.create_owner(OwnerKind::Ui, None).unwrap();
    let slot_id = SystemIdGenerator.generate::<OwnerId>().into_raw();
    let slot = run
        .declare_public_slots(target_owner, endpoint, vec![slot_id])
        .unwrap()[0];
    let object = run
        .register_object(target_owner, ObjectKind::UiWidget)
        .unwrap();
    let target = run
        .register_instance_plan(
            target_owner,
            target_program.clone(),
            target_plan.clone(),
            &NullHost,
        )
        .unwrap();
    run.mount_owner(target_owner, &mut NullHost).unwrap();
    // Same code, same resource version, same export and binding slot; distinct real Owner.
    let other_owner = run.create_owner(OwnerKind::Ui, None).unwrap();
    target_plan
        .initial_values
        .insert(variable, Value::Float(8.5));
    let other = run
        .register_instance_plan(other_owner, target_program, target_plan.clone(), &NullHost)
        .unwrap();
    run.mount_owner(other_owner, &mut NullHost).unwrap();
    let caller_source = DefinitionSourceKey {
        definition: SystemIdGenerator.generate(),
        ..source
    };
    let mut caller_program = program(caller_source);
    let import = SystemIdGenerator.generate();
    let binding: BindingId = SystemIdGenerator.generate();
    caller_program.required_bindings.insert(
        binding,
        CompiledBindingRequirement::Resource {
            resource_kind: ResourceKind::Ui,
        },
    );
    caller_program.import_templates.insert(
        import,
        CompiledInterfaceImportTemplate { binding, signature },
    );
    caller_program
        .import_signatures
        .insert(import, compiled.clone());
    let caller_owner = run.create_owner(OwnerKind::Ui, None).unwrap();
    let mut caller_plan = plan(caller_source, caller_endpoint);
    caller_plan
        .bindings
        .insert(binding, ResolvedBinding::Resource(endpoint));
    caller_plan.imports.insert(
        import,
        ResolvedPublicImport {
            endpoint_source: endpoint,
            definition_source: source,
            qualified: blueprint_definition::QualifiedInterface {
                owner_asset: endpoint.resource,
                ..compiled.declaration.qualified
            },
            signature: compiled,
            binding_owner: target_plan.binding_owner,
        },
    );
    configure(&mut caller_program, import, target, other);
    let caller = run
        .register_instance_plan(
            caller_owner,
            Arc::new(caller_program),
            caller_plan,
            &NullHost,
        )
        .unwrap();
    run.mount_owner(caller_owner, &mut NullHost).unwrap();
    Fixture {
        run,
        caller,
        target,
        other,
        import,
        export,
        variable,
        slot,
        object,
    }
}
fn lease(f: &mut Fixture, target: InstanceHandle) -> PublicEndpointLease {
    f.run
        .resolve_public_endpoint(f.caller, f.import, RuntimeHandle::Instance(target))
        .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn number_reads_real_instance_without_copying_arbitrary_value() {
    let mut f = fixture(true);
    let first_target = f.target;
    let other_target = f.other;
    let first = lease(&mut f, first_target);
    let other = lease(&mut f, other_target);
    let before = f.run.bytes_observation();
    assert_eq!(f.run.public_ui_number(&first).unwrap(), 3.25);
    assert_eq!(f.run.public_ui_number(&other).unwrap(), 8.5);
    assert_eq!(f.run.bytes_observation(), before);
    // Corrupt only private fixture state after proper registration to prove the
    // getter inspects borrowed type before a potential large String clone.
    let text = Value::Str("x".repeat(1024 * 1024));
    f.run
        .instances
        .get_mut(&f.target.instance)
        .unwrap()
        .variables
        .insert(f.variable, text);
    assert_eq!(
        f.run.public_ui_number(&first).unwrap_err().kind,
        RuntimeErrorKind::TypeMismatch
    );
    assert_eq!(f.run.bytes_observation(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn number_rechecks_full_code_endpoint_slot_signature_and_generation() {
    for mutation in 0..6 {
        let mut f = fixture(true);
        let target = f.target;
        let lease = lease(&mut f, target);
        let record = f.run.instances.get_mut(&target.instance).unwrap();
        match mutation {
            0 => {
                record
                    .endpoints
                    .get_mut(&f.export)
                    .unwrap()
                    .endpoint_source
                    .version = ResourceVersion::Published {
                    revision: SystemIdGenerator.generate::<OwnerId>().into_raw(),
                };
            }
            1 => {
                record
                    .endpoints
                    .get_mut(&f.export)
                    .unwrap()
                    .binding_owner
                    .slot = SystemIdGenerator.generate();
            }
            2 => {
                record
                    .endpoints
                    .get_mut(&f.export)
                    .unwrap()
                    .definition_source
                    .definition = SystemIdGenerator.generate();
            }
            3 => {
                record
                    .endpoints
                    .get_mut(&f.export)
                    .unwrap()
                    .signature
                    .outputs[0]
                    .name = "other".into();
            }
            4 => {
                record.binding_plan.as_mut().unwrap().binding_owner.slot =
                    SystemIdGenerator.generate();
            }
            5 => {
                record.handle.generation += 1;
            }
            _ => unreachable!(),
        }
        assert!(
            f.run.public_ui_number(&lease).is_err(),
            "mutation {mutation}"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn number_rejects_object_public_slot_preparing_closing_and_nonfinite() {
    let mut f = fixture(true);
    for target in [
        RuntimeHandle::Object(f.object),
        RuntimeHandle::PublicSlot(f.slot),
    ] {
        assert!(
            f.run
                .resolve_public_endpoint(f.caller, f.import, target)
                .is_err()
        );
    }
    let target = f.target;
    let lease = lease(&mut f, target);
    for state in [OwnerState::Preparing, OwnerState::Closing] {
        f.run
            .owners
            .records
            .get_mut(&target.owner.owner)
            .unwrap()
            .state = state;
        assert!(f.run.public_ui_number(&lease).is_err());
    }
    f.run
        .owners
        .records
        .get_mut(&target.owner.owner)
        .unwrap()
        .state = OwnerState::Ready;
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        f.run
            .instances
            .get_mut(&target.instance)
            .unwrap()
            .variables
            .insert(f.variable, Value::Float(number));
        assert_eq!(
            f.run.public_ui_number(&lease).unwrap_err().kind,
            RuntimeErrorKind::TypeMismatch
        );
    }
    f.run.destroy_owner(target.owner, &mut NullHost).unwrap();
    assert!(f.run.public_ui_number(&lease).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn read_only_number_is_readable_but_never_a_writable_endpoint() {
    let mut f = fixture(false);
    let target = f.target;
    let lease = lease(&mut f, target);
    assert_eq!(f.run.public_ui_number(&lease).unwrap(), 3.25);
    assert!(f.run.public_ui_number_variable(&lease, true).is_err());
}

#[derive(Default)]
struct TaskHost {
    ticket: Option<HostTaskHandle>,
}
impl HostDispatcher for TaskHost {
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
        self.ticket = Some(ticket);
        Ok(ticket)
    }
}
fn waiting_task() -> (RunSession, TaskHost, HostTaskHandle) {
    use blueprint_definition::function_library::*;
    let spec = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id: "test.public_reply".into(),
        namespace: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        version: "1.0.0".into(),
        name: "Public reply".into(),
        description: String::new(),
        types: vec![],
        functions: vec![CallableSpec {
            id: "wait".into(),
            version: "1.0.0".into(),
            name: "wait".into(),
            category: "test".into(),
            description: String::new(),
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism: CallableDeterminism::InputDeterministic,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![],
            outputs: vec![],
            parameters: vec![],
            capabilities: vec![],
            errors: vec![],
        }],
    };
    let digest = cell_blueprint_function::contract_digest(&spec, "wait").unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: spec.identity(),
            function_id: "wait".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest.clone(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "public-reply-test-1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    let binding =
        Arc::new(CompiledLibraryCall::new(reference, &spec, &digest, Default::default()).unwrap());
    let source = SourceOwner {
        project: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        resource: SystemIdGenerator.generate::<OwnerId>().into_raw(),
        definition: SystemIdGenerator.generate(),
    };
    let mut program = CompiledProgram::new(source);
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "wait",
        NodeKind::LibraryTask {
            call: binding.clone(),
        },
    ));
    graph.connect_execution("begin", "then", "wait").unwrap();
    let graph_id = SystemIdGenerator.generate();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    program.required_library_calls.push(binding);
    let mut host = TaskHost::default();
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = run.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = run
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    run.mount_owner(owner, &mut host).unwrap();
    run.start(instance, entry, Default::default()).unwrap();
    run.tick(std::time::Duration::ZERO, &mut host).unwrap();
    let ticket = host.ticket.unwrap();
    run.public.tickets.insert(ticket, false);
    (run, host, ticket)
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_public_reply_retains_budget_and_permission_through_original_library_fifo() {
    for kind in [
        LibraryCallErrorKind::Budget,
        LibraryCallErrorKind::Permission,
    ] {
        let (mut run, mut host, ticket) = waiting_task();
        let scope = run.scheduler.tasks[&run.scheduler.host_tickets[&ticket]].scope;
        let mut error = RuntimeError::new(RuntimeErrorKind::Host, "typed public failure");
        error.library_error = Some(Box::new(LibraryCallError::new(
            kind,
            "test.public.denied",
            "typed public failure",
        )));
        run.queue_public_reply(ticket, Err(error));
        run.limits.ready_items = 1;
        run.scheduler.enqueue(
            scope.owner.owner,
            ReadyWork {
                task: SystemIdGenerator.generate(),
                resume: None,
            },
        );
        run.flush_public_replies();
        assert!(run.public.replies.contains_key(&ticket));
        assert!(run.scheduler.host_tickets.contains_key(&ticket));
        assert_eq!(
            run.public.replies[&ticket]
                .as_ref()
                .unwrap_err()
                .library_error
                .as_ref()
                .unwrap()
                .kind,
            kind
        );
        run.scheduler.ready.clear();
        run.scheduler.fair.clear();
        run.scheduler.scheduled.clear();
        run.flush_public_replies();
        assert!(!run.scheduler.host_tickets.contains_key(&ticket));
        let Some(ResumePayload::LibraryTask {
            result: Err(error), ..
        }) = &run.scheduler.ready[&scope.owner.owner][0].resume
        else {
            panic!("typed failure must use LibraryTask completion")
        };
        assert_eq!(error.kind, kind);
        assert_eq!(error.code, "test.public.denied");
        run.tick(std::time::Duration::from_millis(1), &mut host)
            .unwrap();
        assert!(run.public.tickets.is_empty());
        assert_eq!(
            run.observe()
                .diagnostics
                .last()
                .unwrap()
                .library_error
                .as_ref()
                .unwrap()
                .kind,
            kind
        );
    }
}

#[cfg(test)]
#[path = "public_library_number_tests.rs"]
mod library_tests;
