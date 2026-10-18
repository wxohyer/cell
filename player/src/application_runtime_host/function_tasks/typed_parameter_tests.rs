//! Real immutable author-demo package through the author compiler and original App ticket.
//! Child of typed_tests so its existing Host, pin compiler and receipt pump remain shared.
use super::*;

const AUTHOR_PACKAGE: &str =
    "sha256:b8cc6eeec859617060b094dd51e4dc2de36f04c8d733bd75797c85044858e91b";
const AUTHOR_MODULE: &str =
    "sha256:de00507f92bc471fb43f21ff60a5aed5ca37d9848b5abfde2f819abded81f03c";
const OVERRIDE_CAPTION: &str = "中文覆盖🦀\n保留复合参数";
const UNFINISHED: &str = "未完成";

#[derive(Clone, Copy)]
enum AuthorCase {
    Defaults,
    Overrides,
    RangeFailure,
}
struct AuthorRig {
    base: Rig,
    caption: VariableId,
    ready: VariantId,
}
fn local_type(import: LibraryImportId, namespace: cell_id::CellId, key: &str) -> PinType {
    PinType::LibraryType {
        import,
        type_id: cell_blueprint_function::derive_type_id(namespace, key).unwrap(),
    }
}
fn member(namespace: cell_id::CellId, ty: &str, key: &str) -> FieldId {
    cell_blueprint_function::derive_type_field_id(namespace, ty, key).unwrap()
}
fn author_samples(import: LibraryImportId, namespace: cell_id::CellId, gain: f64) -> AuthorValue {
    AuthorValue::Array {
        ty: local_type(import, namespace, "samples"),
        items: vec![AuthorValue::Struct {
            ty: local_type(import, namespace, "sample"),
            fields: [
                (
                    member(namespace, "sample", "count"),
                    AuthorValue::Integer(7),
                ),
                (
                    member(namespace, "sample", "gain"),
                    AuthorValue::Number(gain),
                ),
                (
                    member(namespace, "sample", "color"),
                    AuthorValue::Color([0.8, 0.7, 0.6, 1.]),
                ),
                (
                    member(namespace, "sample", "position"),
                    AuthorValue::Vector([3., 4., 5.]),
                ),
            ]
            .into(),
        }],
    }
}
fn author_settings(import: LibraryImportId, namespace: cell_id::CellId, scale: f64) -> AuthorValue {
    AuthorValue::Struct {
        ty: local_type(import, namespace, "settings"),
        fields: [
            (
                member(namespace, "settings", "scale"),
                AuthorValue::Number(scale),
            ),
            (
                member(namespace, "settings", "caption"),
                AuthorValue::String(OVERRIDE_CAPTION.into()),
            ),
            (
                member(namespace, "settings", "offset"),
                AuthorValue::Vector([1.5, -2., 0.25]),
            ),
            (
                member(namespace, "settings", "accent"),
                AuthorValue::Color([0.1, 0.2, 0.3, 1.]),
            ),
            (
                member(namespace, "settings", "mode"),
                AuthorValue::Enum {
                    ty: local_type(import, namespace, "state"),
                    variant: cell_blueprint_function::derive_type_variant_id(
                        namespace, "state", "done",
                    )
                    .unwrap(),
                },
            ),
        ]
        .into(),
    }
}

fn author_fixture(limits: RunLimits, case: AuthorCase) -> AuthorRig {
    let path = std::env::var("CELL_TYPED_PARAMETER_TASK_PACKAGE").expect(
        "set CELL_TYPED_PARAMETER_TASK_PACKAGE to frozen typed-author.cellfn; no synthetic fallback",
    );
    let package = package::read_zip(&std::fs::read(path).expect("read frozen real author package"))
        .expect("validate actual .cellfn byte closure");
    assert_eq!(package.digest(), AUTHOR_PACKAGE);
    assert_eq!(package.modules().len(), 1);
    let module = Arc::new(package.modules().values().next().unwrap().clone());
    assert_eq!(module.digest(), AUTHOR_MODULE);
    assert_eq!(module.section().profile, "cell.typed.v1");
    let library = Arc::new(package.library().clone());
    assert_eq!(library.id, "test.typed");
    let namespace = library.namespace;
    let mut ids = SequenceIdGenerator::new(99_000_000);
    let project = ids.next_raw();
    let asset = ids.next_raw();
    let package_source = LibraryPackageSource {
        project,
        asset: ids.next_raw(),
        revision: ids.next_raw(),
    };
    let grant = FunctionExecutionGrant::approved();
    let catalog: Vec<LibraryCatalogEntry> = module
        .section()
        .entries
        .iter()
        .map(|entry| LibraryCatalogEntry {
            library: library.clone(),
            package_source: Some(package_source),
            reference: ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: entry.function_id.clone(),
                    contract_version: entry.contract_version.clone(),
                    contract_digest: entry.contract_digest.clone(),
                },
                implementation: ImplementationRef::Wasm {
                    package_digest: package.digest().into(),
                    module_digest: module.digest().into(),
                    entry_key: entry.entry_key,
                    abi_version: 1,
                    profile: module.section().profile.clone(),
                },
            },
        })
        .collect();
    let entry = catalog
        .iter()
        .find(|entry| entry.reference.identity.function_id == "author_demo")
        .unwrap()
        .clone();
    entry.validate().unwrap();
    let implementations = catalog
        .iter()
        .map(|entry| PreparedFunctionImplementation {
            entry: entry.clone(),
            module: module.clone(),
            grant: grant.clone(),
        })
        .collect();
    let mut def = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let begin_id = begin.id;
    def.main_event_graph = Some(graph);
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "Compound author parameter task".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![begin],
            ..Default::default()
        },
    });
    let call =
        crate::application_runtime_host::fixture::create_call(&mut def, graph, entry, [200., 0.])
            .unwrap();
    let import = match &def.graphs[0]
        .data
        .nodes
        .iter()
        .find(|node| node.id == call)
        .unwrap()
        .property
    {
        NodeProperty::LibraryCall(property) => property.import.unwrap(),
        _ => unreachable!(),
    };
    if !matches!(case, AuthorCase::Defaults) {
        let input = cell_blueprint_function::derive_port_id(
            namespace,
            "author_demo",
            cell_blueprint_function::CallablePortRole::Input,
            "samples",
        )
        .unwrap();
        let parameter =
            cell_blueprint_function::derive_parameter_id(namespace, "author_demo", "settings")
                .unwrap();
        let (gain, scale) = if matches!(case, AuthorCase::RangeFailure) {
            (1.5, 2.)
        } else {
            (0.75, 1.5)
        };
        let NodeProperty::LibraryCall(property) = &mut def.graphs[0]
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == call)
            .unwrap()
            .property
        else {
            unreachable!()
        };
        property
            .input_overrides
            .insert(input, author_samples(import, namespace, gain));
        property
            .parameter_overrides
            .insert(parameter, author_settings(import, namespace, scale));
        // The author boundary must retain the local library owner, including nested enum tags.
        assert!(
            matches!(&property.parameter_overrides[&parameter], AuthorValue::Struct {
            ty: PinType::LibraryType { import: owner, .. }, ..
        } if *owner == import)
        );
    }
    let samples: VariableId = ids.generate();
    let state: VariableId = ids.generate();
    let maximum: VariableId = ids.generate();
    let caption: VariableId = ids.generate();
    let list_type = local_type(import, namespace, "samples");
    let state_type = local_type(import, namespace, "state");
    let ready =
        cell_blueprint_function::derive_type_variant_id(namespace, "state", "ready").unwrap();
    let done = cell_blueprint_function::derive_type_variant_id(namespace, "state", "done").unwrap();
    def.variables.extend([
        VariableDeclaration {
            id: samples,
            name: "result".into(),
            data_type: list_type,
            default: AuthorValue::Array {
                ty: list_type,
                items: vec![],
            },
        },
        VariableDeclaration {
            id: state,
            name: "state".into(),
            data_type: state_type,
            default: AuthorValue::Enum {
                ty: state_type,
                variant: ready,
            },
        },
        VariableDeclaration {
            id: maximum,
            name: "maximum".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(0),
        },
        VariableDeclaration {
            id: caption,
            name: "caption".into(),
            data_type: PinType::String,
            default: AuthorValue::String(UNFINISHED.into()),
        },
    ]);
    let event = ids.generate();
    let handler = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: "author demo".into(),
        parameters: vec![],
        host_event: None,
        entry: Some(begin_id),
    });
    def.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph,
        entry: begin_id,
        target: None,
        host_event: "typed.author_demo".into(),
    });
    let idle_node = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let idle_node_id = idle_node.id;
    let idle_event = ids.generate();
    let idle_handler = ids.generate();
    def.graphs[0].data.nodes.push(idle_node);
    def.events.push(EventDeclaration {
        id: idle_event,
        name: "idle".into(),
        parameters: vec![],
        host_event: None,
        entry: Some(idle_node_id),
    });
    def.handlers.push(EventHandlerDeclaration {
        id: idle_handler,
        event: idle_event,
        graph,
        entry: idle_node_id,
        target: None,
        host_event: "typed.author_idle".into(),
    });
    configure(&mut def, graph, idle_node_id);
    configure(&mut def, graph, begin_id);
    connect(&mut def, graph, begin_id, "then", call, "exec");
    let mut previous = call;
    let mut previous_exec = "completed";
    for (key, variable) in [
        ("result", samples),
        ("state", state),
        ("maximum", maximum),
        ("caption", caption),
    ] {
        let mut setter = NodeData::new(ids.generate(), NodeTemplate::SetVariable);
        setter.property = NodeProperty::Variable(Some(variable));
        let id = setter.id;
        def.graphs[0].data.nodes.push(setter);
        configure(&mut def, graph, id);
        connect(&mut def, graph, previous, previous_exec, id, "exec");
        let output = cell_blueprint_function::derive_port_id(
            namespace,
            "author_demo",
            cell_blueprint_function::CallablePortRole::Output,
            key,
        )
        .unwrap();
        connect(&mut def, graph, call, &output.to_string(), id, "value");
        previous = id;
        previous_exec = "then";
    }
    def.validate(Default::default()).unwrap();
    let source = DefinitionSourceKey {
        definition: def.id,
        resource: FrozenResourceRef {
            project,
            resource: asset,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [17; 32],
            },
        },
    };
    let program = Arc::new(
        blueprint_compiler::program_compiler::compile_definition(
            blueprint_compiler::program_compiler::CompileDefinitionInput {
                owner: SourceOwner {
                    project,
                    resource: asset,
                    definition: def.id,
                },
                source,
                definition: &def,
                required_bindings: &BTreeMap::new(),
                host_specs: &builtin_operation_specs(),
                library_catalog: &catalog,
                imports: &BTreeMap::new(),
                module: blueprint_compiler::CompileModuleKind::Utility,
            },
        )
        .unwrap(),
    );
    assert_eq!(program.required_library_calls.len(), 1);
    let frozen_source = program.required_library_calls[0]
        .type_source()
        .unwrap()
        .clone();
    assert_eq!(frozen_source.package_source(), Some(package_source));
    let closure = LibraryTypeClosureCandidate {
        source: frozen_source,
        library: library.clone(),
    };
    let mut host = Host {
        tasks: crate::application_runtime_host::fixture::task_host(Arc::new(
            PreparedFunctionLibraries { implementations },
        )),
        closure,
        calls: 0,
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    session.freeze_resources(vec![source.resource]).unwrap();
    session
        .freeze_library_types(vec![host.closure.clone()], &host)
        .unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, program, Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    host.tasks.synchronize_gate(RunState::Running);
    session
        .start(instance, EntryKey::Handler(handler), Default::default())
        .unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    assert_eq!(host.tasks.len(), 1);
    assert!(
        host.tasks.backend.is_none(),
        "author Task only queues until the actual Runtime ticket is suspended"
    );
    AuthorRig {
        base: Rig {
            captured: None,
            session,
            host,
            instance,
            idle: EntryKey::Handler(idle_handler),
            samples,
            state,
            maximum,
            count: member(namespace, "sample", "count"),
            gain: member(namespace, "sample", "gain"),
            color: member(namespace, "sample", "color"),
            position: member(namespace, "sample", "position"),
            done,
            grant,
        },
        caption,
        ready,
    }
}

fn assert_author_success(rig: &AuthorRig, overridden: bool) {
    let base = &rig.base;
    let Value::Array(list) = base.session.variable(base.instance, base.samples).unwrap() else {
        panic!("Samples output")
    };
    assert_eq!(list.items().len(), 1);
    assert_eq!(
        list.ty().source,
        TypeSource::Library(base.host.closure.source.clone())
    );
    let Value::Struct(sample) = &list.items()[0] else {
        panic!("Sample record")
    };
    assert_eq!(
        sample.fields()[&base.count],
        Value::Int(if overridden { 7 } else { 2 })
    );
    let Value::Float(gain) = sample.fields()[&base.gain] else {
        panic!("gain")
    };
    assert_eq!(
        gain.to_bits(),
        if overridden {
            1.125f64.to_bits()
        } else {
            f64::from(0.1f32).to_bits()
        }
    );
    assert_eq!(
        sample.fields()[&base.position],
        Value::Vector(if overridden {
            [4.5, 2., 5.25]
        } else {
            [0., 1.75, -2.]
        })
    );
    let Value::Color(color) = sample.fields()[&base.color] else {
        panic!("accent color")
    };
    assert_eq!(
        color,
        if overridden {
            [0.1, 0.2, 0.3, 1.]
        } else {
            [0.25, 0., 1.5, 1.]
        }
    );
    if !overridden {
        assert_eq!(color[1].to_bits(), 0.0f32.to_bits());
    }
    let Value::Enum(state) = base.session.variable(base.instance, base.state).unwrap() else {
        panic!("State")
    };
    assert_eq!(
        state.variant(),
        if overridden { base.done } else { rig.ready }
    );
    assert_eq!(
        base.session.variable(base.instance, base.maximum).unwrap(),
        Value::Int(i64::MAX)
    );
    assert_eq!(
        base.session.variable(base.instance, rig.caption).unwrap(),
        Value::Str(
            if overridden {
                OVERRIDE_CAPTION
            } else {
                "复合默认值"
            }
            .into()
        )
    );
    assert!(base.session.observe().diagnostics.is_empty());
    assert_eq!(base.host.calls, 1);
    assert_eq!(base.session.bytes_observation().copy_bytes, 0);
    assert_eq!(base.session.bytes_observation().pins, 0);
    assert_eq!(base.host.tasks.retained, 0);
}
fn assert_author_unchanged(rig: &AuthorRig) {
    assert_no_success(&rig.base);
    assert_eq!(
        rig.base
            .session
            .variable(rig.base.instance, rig.caption)
            .unwrap(),
        Value::Str(UNFINISHED.into())
    );
}

#[test]
#[ignore = "requires frozen CELL_TYPED_PARAMETER_TASK_PACKAGE artifact"]
fn real_app_author_demo_uses_compound_samples_and_settings_defaults() {
    let mut rig = author_fixture(Default::default(), AuthorCase::Defaults);
    finished(&mut rig.base);
    assert_author_success(&rig, false);
}
#[test]
#[ignore = "requires frozen CELL_TYPED_PARAMETER_TASK_PACKAGE artifact"]
fn real_app_author_demo_resolves_owner_qualified_compound_overrides() {
    let mut rig = author_fixture(Default::default(), AuthorCase::Overrides);
    finished(&mut rig.base);
    assert_author_success(&rig, true);
}
#[test]
#[ignore = "requires frozen CELL_TYPED_PARAMETER_TASK_PACKAGE artifact"]
fn real_app_author_demo_business_range_rejects_entire_output_tuple() {
    let mut rig = author_fixture(Default::default(), AuthorCase::RangeFailure);
    finished(&mut rig.base);
    assert_author_unchanged(&rig);
    let observation = rig.base.session.observe();
    let error = observation
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Business);
    assert_eq!(error.code, "test.typed.range");
    assert!(error.reference.is_some());
    assert!(error.source.is_some());
    assert_eq!(rig.base.host.calls, 1);
    assert_eq!(rig.base.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.base.host.tasks.retained, 0);
}
#[test]
#[ignore = "requires frozen CELL_TYPED_PARAMETER_TASK_PACKAGE artifact"]
fn real_app_author_demo_expired_source_fails_original_staged_ticket() {
    let mut rig = author_fixture(
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        AuthorCase::Overrides,
    );
    rig.base
        .session
        .start(rig.base.instance, rig.base.idle, Default::default())
        .unwrap();
    staged(&mut rig.base);
    assert_author_unchanged(&rig);
    let (&ticket, pending) = rig.base.host.tasks.pending.iter().next().unwrap();
    let original_scope = pending.scope;
    let original = Arc::downgrade(&rig.base.host.closure.library);
    let replacement = Arc::new((*rig.base.host.closure.library).clone());
    replacement.validate(Default::default()).unwrap();
    let implementations = rig
        .base
        .host
        .tasks
        .libraries
        .implementations
        .iter()
        .map(|implementation| {
            let mut image = implementation.clone();
            image.entry.library = replacement.clone();
            image.entry.validate().unwrap();
            image
        })
        .collect();
    rig.base.host.tasks.libraries = Arc::new(PreparedFunctionLibraries { implementations });
    rig.base.host.closure.library = replacement;
    assert!(
        original.upgrade().is_none(),
        "actual approved catalog owner allocation must expire"
    );
    assert!(rig.base.grant.is_active());
    finished(&mut rig.base);
    let observation = rig.base.session.observe();
    let error = observation
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Unavailable);
    assert_eq!(error.code, "cell.wasm.typed_source");
    assert!(error.message.contains("frozen proof expired"));
    assert!(error.reference.is_some());
    assert!(error.source.is_some());
    assert_eq!(
        rig.base
            .session
            .variable(rig.base.instance, rig.base.samples)
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidHandle
    );
    assert_eq!(
        rig.base
            .session
            .variable(rig.base.instance, rig.base.maximum)
            .unwrap(),
        Value::Int(0)
    );
    assert_eq!(
        rig.base
            .session
            .variable(rig.base.instance, rig.caption)
            .unwrap(),
        Value::Str(UNFINISHED.into())
    );
    assert!(
        rig.base
            .session
            .take_completed()
            .iter()
            .all(|item| item.scope != original_scope)
    );
    assert_eq!(
        rig.base
            .session
            .complete_library_task(ticket, Err(LibraryCallError::unavailable()))
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidHandle
    );
    assert_eq!(rig.base.host.calls, 1);
    assert_eq!(rig.base.host.tasks.retained, 0);
    assert_eq!(rig.base.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.base.session.bytes_observation().pins, 0);
}
#[test]
#[ignore = "requires frozen CELL_TYPED_PARAMETER_TASK_PACKAGE artifact"]
fn real_app_author_demo_cancel_and_stop_release_actual_backend_leases() {
    for close_owner in [true, false] {
        let mut rig = author_fixture(Default::default(), AuthorCase::Overrides);
        assert_author_unchanged(&rig);
        rig.base.host.tasks.drain(&mut rig.base.session).unwrap();
        assert!(rig.base.session.bytes_observation().copy_bytes >= PEAK);
        assert!(rig.base.host.tasks.backend.is_some());
        if close_owner {
            rig.base
                .session
                .close_owner(rig.base.instance.owner, &mut rig.base.host)
                .unwrap();
        } else {
            rig.base.session.stop(&mut rig.base.host);
            rig.base.host.tasks.synchronize_gate(RunState::Stopped);
        }
        // This finite real algorithm may be queued, preparing or running at cancellation.
        // No claim is made that the short author-demo guest was observed in an infinite loop.
        until(|| {
            rig.base.host.tasks.drain(&mut rig.base.session).unwrap();
            rig.base.host.tasks.len() == 0 && rig.base.session.bytes_observation().copy_bytes == 0
        });
        assert_eq!(rig.base.host.calls, 1);
        assert_eq!(rig.base.session.observe().tasks, 0);
        assert!(rig.base.session.take_completed().is_empty());
        assert_eq!(rig.base.session.bytes_observation().pins, 0);
        assert_eq!(rig.base.host.tasks.retained, 0);
    }
}
