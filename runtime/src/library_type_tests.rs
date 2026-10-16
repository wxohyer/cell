use crate::*;
use blueprint::*;
use blueprint_definition::{
    PinType, TypeDeclaration, TypeDeclarationKind,
    function_library::{
        FUNCTION_LIBRARY_SCHEMA_ID, FUNCTION_LIBRARY_SCHEMA_VERSION, LibrarySpec, LibraryTarget,
    },
};
use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
#[derive(Clone)]
struct CatalogHost {
    candidate: LibraryTypeClosureCandidate,
}
impl HostDispatcher for CatalogHost {
    fn authorize_library_type_closure(
        &self,
        _: RunId,
        candidate: &LibraryTypeClosureCandidate,
    ) -> Result<(), LibraryCallError> {
        if candidate.source == self.candidate.source && candidate.library == self.candidate.library
        {
            Ok(())
        } else {
            Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "test.library.types",
                "candidate differs from actual frozen catalog",
            ))
        }
    }
}
fn fixture() -> (CatalogHost, TypeKey, DefinitionSourceKey) {
    let id = SystemIdGenerator.generate();
    let library = Arc::new(LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
        id: "test.runtime_types".into(),
        namespace: SystemIdGenerator.next_raw(),
        version: "1.0.0".into(),
        name: "Runtime types".into(),
        description: String::new(),
        functions: vec![blueprint_definition::function_library::CallableSpec {
            id: "unused".into(),
            version: "1.0.0".into(),
            name: "Unused".into(),
            category: "Test".into(),
            description: String::new(),
            effect: blueprint_definition::function_library::CallableEffect::Compute,
            call_kind: blueprint_definition::function_library::CallableKind::Function,
            determinism:
                blueprint_definition::function_library::CallableDeterminism::InputDeterministic,
            query_epoch: blueprint_definition::function_library::QueryEpoch::None,
            state_model: blueprint_definition::function_library::CallableStateModel::Invocation,
            host_context: None,
            inputs: vec![],
            parameters: vec![],
            outputs: vec![],
            capabilities: vec![],
            errors: vec![],
        }],
        types: vec![TypeDeclaration {
            id,
            name: "Numbers".into(),
            body: TypeDeclarationKind::Array {
                element_numeric: None,
                element: PinType::Number,
                max_items: 4,
            },
        }],
    });
    let digest = cell_blueprint_function::library_type_contract_digest(&library).unwrap();
    let source = LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        digest,
        LibraryTypePublication::Builtin {
            release: "test-types-1".into(),
            targets: vec![LibraryTarget::Native],
        },
        None,
    )
    .unwrap();
    let key = TypeKey {
        source: TypeSource::Library(source.clone()),
        id,
    };
    let def = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: SystemIdGenerator.next_raw(),
            resource: SystemIdGenerator.next_raw(),
            kind: ResourceKind::BlueprintLibrary,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator.next_raw(),
            },
        },
        definition: SystemIdGenerator.generate(),
    };
    (
        CatalogHost {
            candidate: LibraryTypeClosureCandidate { source, library },
        },
        key,
        def,
    )
}
fn program(source: DefinitionSourceKey, key: TypeKey) -> CompiledProgram {
    let mut p = CompiledProgram::new_with_source(
        SourceOwner {
            project: source.resource.project,
            resource: source.resource.resource,
            definition: source.definition,
        },
        source,
    )
    .unwrap();
    p.types.insert(
        key,
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Float,
            max_items: 4,
        },
    );
    p
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn ordinary_metadata_never_self_approves_and_freeze_is_atomic_once() {
    let (host, key, source) = fixture();
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    let before = run.bytes_observation();
    let error = run
        .freeze_library_types(vec![host.candidate.clone()], &NullHost)
        .unwrap_err();
    assert_eq!(
        error.library_error.as_ref().unwrap().kind,
        LibraryCallErrorKind::Permission
    );
    assert!(!run.library_types.frozen);
    assert_eq!(run.library_types.bytes, 0);
    assert_eq!(run.bytes_observation(), before);
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    assert!(run.library_types.bytes > 0);
    assert!(run.freeze_library_types(vec![], &host).is_err());
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    run.register_instance(
        owner,
        Arc::new(program(source, key)),
        Default::default(),
        &host,
    )
    .unwrap();
    assert!(
        run.freeze_library_types(vec![host.candidate.clone()], &host)
            .is_err()
    );
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn approved_source_cannot_authorize_forged_layout_or_expired_weak_proof() {
    let (host, key, source) = fixture();
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let mut bad = program(source, key.clone());
    bad.types.get_mut(&key).map(|body| {
        *body = CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Int,
            max_items: 100,
        }
    });
    assert!(
        run.register_instance(owner, Arc::new(bad), Default::default(), &host)
            .unwrap_err()
            .message
            .contains("layout differs")
    );
    assert!(run.instances.is_empty());
    assert!(run.prepared_programs.is_empty());
    let p = Arc::new(program(source, key));
    drop(host);
    assert!(
        run.register_instance(owner, p, Default::default(), &NullHost)
            .unwrap_err()
            .message
            .contains("proof expired")
    );
    assert!(run.instances.is_empty());
    assert!(run.prepared_programs.is_empty());
}
fn independent(key: &TypeKey) -> TypeKey {
    let TypeSource::Library(source) = &key.source else {
        unreachable!()
    };
    TypeKey {
        source: TypeSource::Library(Arc::new((**source).clone())),
        id: key.id,
    }
}
fn array(p: &CompiledProgram, key: &TypeKey) -> Value {
    Value::Array(TypedArrayValue::new(&p.types, key.clone(), vec![Value::Float(2.5)]).unwrap())
}
fn assert_source(value: &Value, key: &TypeKey) {
    let (Value::Array(value), TypeSource::Library(expected)) = (value, &key.source) else {
        unreachable!()
    };
    let TypeSource::Library(actual) = &value.ty().source else {
        unreachable!()
    };
    assert!(Arc::ptr_eq(actual, expected));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn equivalent_program_sources_canonicalize_to_each_receiver_without_repeated_backing_fee() {
    let (mut host, key, source) = fixture();
    let second = independent(&key);
    assert_eq!(key, second);
    let variable = SystemIdGenerator.generate();
    let mut a = program(source, key.clone());
    a.variables
        .insert(variable, (ValueType::Typed(key.clone()), array(&a, &key)));
    let mut b = program(source, second.clone());
    b.variables.insert(
        variable,
        (ValueType::Typed(second.clone()), array(&b, &second)),
    );
    let a = Arc::new(a);
    let b = Arc::new(b);
    let foreign = array(&b, &second);
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let first = run
        .register_instance(
            owner,
            a.clone(),
            [(variable, foreign.clone())].into(),
            &host,
        )
        .unwrap();
    let second_instance = run
        .register_instance(
            owner,
            b.clone(),
            [(variable, array(&a, &key))].into(),
            &host,
        )
        .unwrap();
    run.mount_owner(owner, &mut host).unwrap();
    assert_source(&run.variable(first, variable).unwrap(), &key);
    assert_source(&run.variable(second_instance, variable).unwrap(), &second);
    let persistent = run.live_bytes();
    let prepared = run.prepared_index_bytes;
    for _ in 0..20 {
        run.set_variable(first, variable, foreign.clone()).unwrap();
        run.set_variable(second_instance, variable, array(&a, &key))
            .unwrap();
        assert_source(&run.variable(first, variable).unwrap(), &key);
        assert_source(&run.variable(second_instance, variable).unwrap(), &second);
        assert_eq!(run.live_bytes(), persistent);
        assert_eq!(run.prepared_index_bytes, prepared);
        assert_eq!(run.bytes_observation().copy_bytes, 0);
    }
    run.stop(&mut host);
    assert_eq!(run.library_types.bytes, 0);
    assert!(run.prepared_programs.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn canonical_copy_peak_refusal_precedes_materialization_and_preserves_variable() {
    let (host, key, source) = fixture();
    let other = independent(&key);
    let variable = SystemIdGenerator.generate();
    let mut p = program(source, key.clone());
    p.variables
        .insert(variable, (ValueType::Typed(key.clone()), array(&p, &key)));
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let instance = run
        .register_instance(owner, Arc::new(p), Default::default(), &host)
        .unwrap();
    let incoming = array(&program(source, other.clone()), &other);
    let before = run.variable(instance, variable).unwrap();
    let stats = run.bytes_observation();
    run.limits.live_bytes = run.live_bytes();
    let error = run.set_variable(instance, variable, incoming).unwrap_err();
    assert_eq!(error.kind, RuntimeErrorKind::Budget);
    assert_eq!(run.variable(instance, variable).unwrap(), before);
    assert_source(&run.variable(instance, variable).unwrap(), &key);
    assert_eq!(run.bytes_observation(), stats);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn approved_layout_does_not_approve_other_complete_identity_or_public_source_map() {
    let (host, key, source) = fixture();
    let (other, other_key, _) = fixture();
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let mut p = program(source, key);
    p.library_type_sources
        .insert(SystemIdGenerator.generate(), other.candidate.source.clone());
    assert!(
        run.register_instance(owner, Arc::new(p), Default::default(), &host)
            .is_err()
    );
    assert!(
        run.register_instance(
            owner,
            Arc::new(program(source, other_key)),
            Default::default(),
            &host
        )
        .is_err()
    );
    assert!(run.instances.is_empty());
    assert!(run.prepared_programs.is_empty());
}
struct CompoundTasks {
    catalog: CatalogHost,
    key: TypeKey,
    tickets: Vec<HostTaskHandle>,
}
impl CompoundTasks {
    fn spec(&self) -> HostOperationSpec {
        HostOperationSpec {
            operation: HostOperation::UiCreate,
            version: 1,
            kind: HostOperationKind::Task,
            inputs: vec![],
            outputs: vec![HostParameter {
                name: "value".into(),
                ty: ValueType::Typed(self.key.clone()),
                object_kind: None,
            }],
        }
    }
}
impl HostDispatcher for CompoundTasks {
    fn authorize_library_type_closure(
        &self,
        run: RunId,
        candidate: &LibraryTypeClosureCandidate,
    ) -> Result<(), LibraryCallError> {
        self.catalog.authorize_library_type_closure(run, candidate)
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        (operation == HostOperation::UiCreate).then(|| self.spec())
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        _: HostOperation,
        _: HostValues,
    ) -> Result<HostTaskHandle, String> {
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.tickets.push(ticket);
        Ok(ticket)
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_suspended_task_completion_normalizes_before_fifo_and_resumes_once() {
    let (catalog, key, source) = fixture();
    let foreign = independent(&key);
    let mut host = CompoundTasks {
        catalog,
        key: key.clone(),
        tickets: vec![],
    };
    let mut p = program(source, key.clone());
    let variable = SystemIdGenerator.generate();
    p.variables
        .insert(variable, (ValueType::Typed(key.clone()), array(&p, &key)));
    p.required_specs.push(host.spec());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "host",
        NodeKind::HostTask {
            operation: HostOperation::UiCreate,
            inputs: Default::default(),
            outputs: [("value".into(), ValueType::Typed(key.clone()))].into(),
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Typed(key.clone()),
        },
    ));
    graph.connect_execution("begin", "then", "host").unwrap();
    graph.connect_execution("host", "completed", "set").unwrap();
    graph.connect("host", "value", "set", "value").unwrap();
    let graph_id = SystemIdGenerator.generate();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    p.graphs.insert(graph_id, Arc::new(graph));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let p = Arc::new(p);
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.catalog.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let instance = run
        .register_instance(owner, p, Default::default(), &host)
        .unwrap();
    run.mount_owner(owner, &mut host).unwrap();
    run.start(instance, entry, Default::default()).unwrap();
    run.tick(std::time::Duration::ZERO, &mut host).unwrap();
    assert_eq!(run.observe().waiting, 1);
    let ticket = host.tickets[0];
    let incoming = array(&program(source, foreign.clone()), &foreign);
    run.pause().unwrap();
    run.limits.ready_items = 1;
    // An unrelated ready item occupies the real Owner FIFO; admission must keep
    // the original ticket alive and must not execute the Host again.
    let dummy = SystemIdGenerator.generate();
    run.scheduler.enqueue(
        owner.owner,
        crate::scheduler::ReadyWork {
            task: dummy,
            resume: None,
        },
    );
    let error = run
        .complete_host_task(ticket, Ok([("value".into(), incoming.clone())].into()))
        .unwrap_err();
    assert_eq!(error.message, "host completion queue full");
    assert!(run.scheduler.host_tickets.contains_key(&ticket));
    assert_eq!(host.tickets.len(), 1);
    run.scheduler
        .ready
        .get_mut(&owner.owner)
        .unwrap()
        .pop_front()
        .unwrap();
    run.complete_host_task(ticket, Ok([("value".into(), incoming)].into()))
        .unwrap();
    assert!(!run.scheduler.host_tickets.contains_key(&ticket));
    assert!(
        run.complete_host_task(ticket, Ok(Default::default()))
            .is_err()
    );
    let payload = run.scheduler.ready[&owner.owner]
        .front()
        .unwrap()
        .resume
        .as_ref()
        .unwrap();
    let ResumePayload::HostTask {
        result: Ok(values), ..
    } = payload
    else {
        unreachable!()
    };
    assert_source(&values["value"], &key);
    run.resume().unwrap();
    for _ in 0..20 {
        run.tick(std::time::Duration::ZERO, &mut host).unwrap();
        if run.observe().tasks == 0 {
            break;
        }
    }
    assert_eq!(run.observe().tasks, 0);
    assert_source(&run.variable(instance, variable).unwrap(), &key);
    assert!(run.observe().diagnostics.is_empty());
    assert_eq!(host.tickets.len(), 1);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn independent_sources_in_static_defaults_and_definition_wrappers_are_normalized_recursively() {
    let (host, key, source) = fixture();
    let foreign = independent(&key);
    let variable = SystemIdGenerator.generate();
    let event = SystemIdGenerator.generate();
    let port = SystemIdGenerator.generate();
    let outer = TypeKey {
        source: TypeSource::Definition(source),
        id: SystemIdGenerator.generate(),
    };
    let mut p = program(source, key.clone());
    p.types.insert(
        outer.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Typed(key.clone()),
            max_items: 2,
        },
    );
    let mut external = program(source, foreign.clone());
    external.types.insert(
        outer.clone(),
        CompiledTypeDeclaration::Array {
            element_numeric: None,
            element: ValueType::Typed(foreign.clone()),
            max_items: 2,
        },
    );
    let nested = Value::Array(
        TypedArrayValue::new(
            &external.types,
            outer.clone(),
            vec![array(&external, &foreign)],
        )
        .unwrap(),
    );
    p.variables
        .insert(variable, (ValueType::Typed(outer.clone()), nested.clone()));
    p.event_schemas.insert(
        event,
        vec![EntryPort {
            id: port,
            name: "value".into(),
            ty: ValueType::Typed(outer),
        }],
    );
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let instance = run
        .register_instance(owner, Arc::new(p), Default::default(), &host)
        .unwrap();
    let Value::Array(default) = run.variable(instance, variable).unwrap() else {
        unreachable!()
    };
    assert_source(&default.items()[0], &key);
    let mut host = host;
    run.mount_owner(owner, &mut host).unwrap();
    run.emit(instance, event, [(port, nested)].into()).unwrap();
    let envelope = run.events.events.front().unwrap();
    let Value::Array(value) = &envelope.values[&port] else {
        unreachable!()
    };
    assert_source(&value.items()[0], &key);
    run.pause().unwrap();
    let before = run.bytes_observation();
    assert_eq!(
        run.emit(instance, event, [(port, Value::Array(default))].into())
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Paused
    );
    assert_eq!(run.bytes_observation(), before);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn public_property_receiver_canonicalization_and_last_lease_drop_credit() {
    use blueprint_definition::{
        DeclarationSource, InterfaceKind, LibraryImport, PinType, PortDeclaration,
        PublicInterfaceSignature, QualifiedInterface,
    };
    let (mut host, key, mut source) = fixture();
    source.resource.kind = ResourceKind::Blueprint;
    let other_key = independent(&key);
    let library_import = SystemIdGenerator.generate();
    let import = SystemIdGenerator.generate();
    let export = SystemIdGenerator.generate();
    let variable = SystemIdGenerator.generate();
    let input = SystemIdGenerator.generate();
    let output = SystemIdGenerator.generate();
    let declaration_source = DeclarationSource {
        project: source.resource.project,
        asset: source.resource.resource,
        definition: source.definition,
        pinned_revision: match source.resource.version {
            ResourceVersion::Published { revision } => Some(revision),
            _ => None,
        },
    };
    let signature = PublicInterfaceSignature {
        declaration_source: Some(declaration_source),
        required_types: vec![],
        required_import_types: vec![],
        required_library_types: vec![LibraryImport {
            reference_owner: Some(declaration_source),
            id: library_import,
            library: (*host.candidate.library).clone(),
            callables: vec![blueprint_definition::function_library::ExactCallableRef {
                identity: blueprint_definition::function_library::CallableIdentity {
                    library: host.candidate.library.identity(),
                    function_id: "unused".into(),
                    contract_version: "1.0.0".into(),
                    contract_digest: cell_blueprint_function::contract_digest(
                        &host.candidate.library,
                        "unused",
                    )
                    .unwrap(),
                },
                implementation:
                    blueprint_definition::function_library::ImplementationRef::Builtin {
                        implementation_release: "test-types-1".into(),
                        targets: vec![LibraryTarget::Native],
                    },
            }],
            package_source: None,
        }],
        qualified: QualifiedInterface {
            project: source.resource.project,
            owner_asset: source.resource.resource,
            definition: source.definition,
            export,
        },
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: input,
            name: "value".into(),
            data_type: PinType::LibraryType {
                import: library_import,
                type_id: key.id,
            },
        }],
        outputs: vec![PortDeclaration {
            id: output,
            name: "value".into(),
            data_type: PinType::LibraryType {
                import: library_import,
                type_id: key.id,
            },
        }],
    };
    let compiled = |key: &TypeKey| CompiledPublicSignature {
        declaration: signature.clone(),
        definition_source: source,
        inputs: vec![EntryPort {
            id: input,
            name: "value".into(),
            ty: ValueType::Typed(key.clone()),
        }],
        outputs: vec![EntryPort {
            id: output,
            name: "value".into(),
            ty: ValueType::Typed(key.clone()),
        }],
        type_sources: Default::default(),
        library_type_sources: [(library_import, key.source.library().unwrap().clone())].into(),
    };
    let mut target_program = program(source, key.clone());
    target_program
        .library_type_sources
        .insert(library_import, host.candidate.source.clone());
    target_program.variables.insert(
        variable,
        (ValueType::Typed(key.clone()), array(&target_program, &key)),
    );
    target_program.public_interfaces.insert(
        export,
        CompiledPublicInterface {
            signature: signature.clone(),
            implementation: CompiledPublicImplementation::Property { variable },
        },
    );
    target_program
        .public_signatures
        .insert(export, compiled(&key));
    let mut caller_program = program(source, other_key.clone());
    caller_program
        .library_type_sources
        .insert(library_import, other_key.source.library().unwrap().clone());
    caller_program.imports.insert(
        import,
        CompiledInterfaceImport {
            resource: source.resource,
            signature: signature.clone(),
        },
    );
    caller_program
        .import_signatures
        .insert(import, compiled(&other_key));
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let target_owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let target = run
        .register_instance(
            target_owner,
            Arc::new(target_program),
            Default::default(),
            &host,
        )
        .unwrap();
    run.attach_source_resource(target, source.resource).unwrap();
    run.mount_owner(target_owner, &mut host).unwrap();
    let caller_owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let caller = run
        .register_instance(
            caller_owner,
            Arc::new(caller_program),
            Default::default(),
            &host,
        )
        .unwrap();
    run.mount_owner(caller_owner, &mut host).unwrap();
    let baseline = run.bytes_observation();
    let limit = run.limits.live_bytes;
    run.limits.live_bytes = run.live_bytes();
    assert!(
        run.resolve_public_endpoint(caller, import, RuntimeHandle::Instance(target))
            .is_err()
    );
    assert_eq!(run.public_signature_clone_attempts, 0);
    assert_eq!(run.bytes_observation(), baseline);
    run.limits.live_bytes = limit;
    let lease = run
        .resolve_public_endpoint(caller, import, RuntimeHandle::Instance(target))
        .unwrap();
    assert_eq!(run.public_signature_clone_attempts, 1);
    assert_source(&run.get_public_property(&lease).unwrap(), &other_key);
    let retained = run.bytes_observation();
    assert!(retained.copy_bytes > baseline.copy_bytes);
    let aliases = vec![lease.clone(); 20];
    assert_eq!(run.public_signature_clone_attempts, 1);
    assert_eq!(run.bytes_observation(), retained);
    run.destroy_owner(caller_owner, &mut host).unwrap();
    assert!(run.get_public_property(&lease).is_err());
    assert_eq!(run.bytes_observation().copy_bytes, retained.copy_bytes);
    drop(lease);
    assert_eq!(run.bytes_observation().copy_bytes, retained.copy_bytes);
    drop(aliases);
    assert_eq!(run.bytes_observation().copy_bytes, baseline.copy_bytes);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn type_only_constructor_requires_manifest_and_preprepare_credit_then_executes() {
    let (mut host, key, source) = fixture();
    let variable = SystemIdGenerator.generate();
    let graph_id = SystemIdGenerator.generate();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    let mut p = program(source, key.clone());
    p.variables
        .insert(variable, (ValueType::Typed(key.clone()), array(&p, &key)));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "number",
        NodeKind::Const {
            value: Value::Float(9.5),
        },
    ));
    graph.add_node(Node::new(
        "make",
        NodeKind::ArrayMake {
            ty: key.clone(),
            element: ValueType::Float,
            count: 1,
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Typed(key.clone()),
        },
    ));
    graph.connect("number", "out", "make", "item0").unwrap();
    graph.connect("make", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "set").unwrap();
    p.graphs.insert(graph_id, Arc::new(graph));
    p.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    assert!(p.required_library_calls.is_empty());
    let p = Arc::new(p);
    let mut no_manifest = RunSession::new(Default::default(), Default::default()).unwrap();
    no_manifest.freeze_resources(vec![source.resource]).unwrap();
    let denied_owner = no_manifest
        .create_owner(OwnerKind::Blueprint, None)
        .unwrap();
    assert!(
        no_manifest
            .register_instance(denied_owner, p.clone(), Default::default(), &host)
            .is_err()
    );
    assert_eq!(no_manifest.prepared_candidate_build_attempts, 0);
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let limit = run.limits.live_bytes;
    run.limits.live_bytes = run.live_bytes();
    let stats = run.bytes_observation();
    assert_eq!(
        run.register_instance(owner, p.clone(), Default::default(), &host)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::Budget
    );
    assert_eq!(run.prepared_candidate_build_attempts, 0);
    assert_eq!(run.bytes_observation(), stats);
    assert!(run.prepared_programs.is_empty());
    run.limits.live_bytes = limit;
    let instance = run
        .register_instance(owner, p.clone(), Default::default(), &host)
        .unwrap();
    assert_eq!(run.prepared_candidate_build_attempts, 1);
    let peer = run
        .register_instance(owner, p, Default::default(), &host)
        .unwrap();
    assert_eq!(run.prepared_candidate_build_attempts, 1);
    run.mount_owner(owner, &mut host).unwrap();
    run.start(instance, entry, Default::default()).unwrap();
    for _ in 0..20 {
        run.tick(std::time::Duration::ZERO, &mut host).unwrap();
        if run.observe().tasks == 0 {
            break;
        }
    }
    let result = run.variable(instance, variable).unwrap();
    assert_source(&result, &key);
    let Value::Array(result) = result else {
        unreachable!()
    };
    assert_eq!(result.items(), &[Value::Float(9.5)]);
    assert_eq!(
        run.variable(peer, variable).unwrap(),
        array(&program(source, key.clone()), &key)
    );
    assert_eq!(run.bytes_observation().copy_bytes, 0);
    assert!(run.observe().diagnostics.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn frozen_numeric_contract_cannot_be_removed_or_widened_in_compiled_layout() {
    use blueprint_definition::{
        NumericContract,
        function_library::{ScalarConstraints, ScalarType},
    };
    let (mut host, mut key, source) = fixture();
    let numeric = NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::Number {
            min: Some(0.0),
            max: Some(1.0),
        },
    };
    let library = Arc::make_mut(&mut host.candidate.library);
    let TypeDeclarationKind::Array {
        element_numeric, ..
    } = &mut library.types[0].body
    else {
        unreachable!()
    };
    *element_numeric = Some(numeric.clone());
    let digest = cell_blueprint_function::library_type_contract_digest(library).unwrap();
    host.candidate.source = LibraryTypeSource::new(
        library.identity(),
        "1".into(),
        digest,
        LibraryTypePublication::Builtin {
            release: "test-types-1".into(),
            targets: vec![LibraryTarget::Native],
        },
        None,
    )
    .unwrap();
    key.source = TypeSource::Library(host.candidate.source.clone());
    let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
    run.freeze_library_types(vec![host.candidate.clone()], &host)
        .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    for contract in [
        None,
        Some(NumericContract {
            value_type: ScalarType::Number,
            constraints: ScalarConstraints::None,
        }),
    ] {
        let mut bad = program(source, key.clone());
        let CompiledTypeDeclaration::Array {
            element_numeric, ..
        } = bad.types.get_mut(&key).unwrap()
        else {
            unreachable!()
        };
        *element_numeric = contract;
        assert!(
            run.register_instance(owner, Arc::new(bad), Default::default(), &host)
                .unwrap_err()
                .message
                .contains("layout differs")
        );
        assert!(run.instances.is_empty());
        assert!(run.prepared_programs.is_empty());
    }
    let mut accepted = program(source, key.clone());
    let CompiledTypeDeclaration::Array {
        element_numeric, ..
    } = accepted.types.get_mut(&key).unwrap()
    else {
        unreachable!()
    };
    *element_numeric = Some(numeric);
    run.register_instance(owner, Arc::new(accepted), Default::default(), &host)
        .unwrap();
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn unused_numeric_declaration_does_not_reduce_plain_variable_capacity_or_normalize_none_leaves() {
    use blueprint_definition::{
        NumericContract,
        function_library::{ScalarConstraints, ScalarType},
    };
    let (_, _, source) = fixture();
    let key = TypeKey {
        source: source.into(),
        id: SystemIdGenerator.generate(),
    };
    let mut p = program(source, key.clone());
    let CompiledTypeDeclaration::Array {
        element_numeric, ..
    } = p.types.get_mut(&key).unwrap()
    else {
        unreachable!()
    };
    *element_numeric = Some(NumericContract {
        value_type: ScalarType::Number32,
        constraints: ScalarConstraints::None,
    });
    let mut selected = None;
    for index in 0..300 {
        let id = SystemIdGenerator.generate();
        if index == 0 {
            selected = Some(id);
        }
        p.variables
            .insert(id, (ValueType::Float, Value::Float(-0.0)));
    }
    let mut run = RunSession::new(
        RunLimits {
            variables_per_instance: 512,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    run.freeze_resources(vec![source.resource]).unwrap();
    let owner = run.create_owner(OwnerKind::Blueprint, None).unwrap();
    let instance = run
        .register_instance(owner, Arc::new(p), Default::default(), &NullHost)
        .unwrap();
    let Value::Float(value) = run.variable(instance, selected.unwrap()).unwrap() else {
        unreachable!()
    };
    assert_eq!(value.to_bits(), (-0.0f64).to_bits());
    assert_eq!(run.instance(instance).unwrap().variables.len(), 300);
}
