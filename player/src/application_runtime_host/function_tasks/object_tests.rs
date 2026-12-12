//! Artifact-gated end-to-end graph. Same compiler, real process/Worker and VM.
use super::super::test_host::Host;
use super::*;
use cell_blueprint_function::{CallablePortRole as Role, derive_port_id};

struct Graph {
    session: RunSession,
    host: Host,
    instance: InstanceHandle,
    entry: EntryKey,
    angle: VariableId,
    events: VariableId,
    cycles: VariableId,
    grant: FunctionExecutionGrant,
}

fn graph(bytes: &[u8]) -> Graph {
    graph_with_limits(bytes, RunLimits::default())
}

fn graph_with_limits(bytes: &[u8], limits: RunLimits) -> Graph {
    let package = package::read_zip(bytes).unwrap();
    let module = Arc::new(package.modules().values().next().unwrap().clone());
    let library = Arc::new(package.library().clone());
    let mut ids = SequenceIdGenerator::new(81_001);
    let project = ids.next_raw();
    let asset = ids.next_raw();
    let source = LibraryPackageSource {
        project,
        asset: ids.next_raw(),
        revision: ids.next_raw(),
    };
    let catalog = library
        .functions
        .iter()
        .map(|spec| LibraryCatalogEntry {
            library: library.clone(),
            package_source: Some(source),
            reference: package.callable_ref(&spec.id).unwrap(),
        })
        .collect::<Vec<_>>();
    let grant = FunctionExecutionGrant::approved();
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
    let start = begin.id;
    def.main_event_graph = Some(graph);
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "Engine".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![begin],
            ..Default::default()
        },
    });
    let event = ids.generate();
    let handler = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: "drive".into(),
        parameters: vec![],
        host_event: None,
        entry: Some(start),
    });
    def.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph,
        entry: start,
        target: None,
        host_event: "object.drive".into(),
    });
    configure(&mut def, graph, start);
    let port =
        |name: &str, role, key: &str| derive_port_id(library.namespace, name, role, key).unwrap();
    let mut previous = start;
    let mut nodes = BTreeMap::new();
    for (name, args) in [
        (
            "create",
            vec![
                ("input_angle", AuthorValue::Number(710.)),
                ("input_cycles", AuthorValue::Integer(9007199254740993)),
            ],
        ),
        ("advance", vec![("input_delta", AuthorValue::Number(20.))]),
        ("read_angle", vec![]),
    ] {
        let item = catalog
            .iter()
            .find(|item| item.reference.identity.function_id == name)
            .unwrap()
            .clone();
        let node =
            crate::application_runtime_host::fixture::create_call(&mut def, graph, item, [0., 0.])
                .unwrap();
        let NodeProperty::LibraryCall(call) =
            &mut def.graphs[0].data.nodes.last_mut().unwrap().property
        else {
            unreachable!()
        };
        for (key, value) in args {
            call.input_overrides
                .insert(port(name, Role::Input, key), value);
        }
        connect(
            &mut def,
            graph,
            previous,
            if previous == start {
                "then"
            } else {
                "completed"
            },
            node,
            "exec",
        );
        nodes.insert(name, node);
        previous = node;
    }
    let angle = ids.generate();
    let cycles = ids.generate();
    let events = ids.generate();
    for (id, method, key, ty, default) in [
        (
            angle,
            "read_angle",
            "output_result",
            PinType::Number,
            AuthorValue::Number(-1.),
        ),
        (
            cycles,
            "advance",
            "state_cycles",
            PinType::Integer,
            AuthorValue::Integer(-1),
        ),
        (
            events,
            "advance",
            "event_cycle_completed",
            PinType::Integer,
            AuthorValue::Integer(-1),
        ),
    ] {
        def.variables.push(VariableDeclaration {
            id,
            name: key.into(),
            data_type: ty,
            default,
        });
        let mut setter = NodeData::new(ids.generate(), NodeTemplate::SetVariable);
        setter.property = NodeProperty::Variable(Some(id));
        let set = setter.id;
        def.graphs[0].data.nodes.push(setter);
        configure(&mut def, graph, set);
        connect(
            &mut def,
            graph,
            previous,
            if previous == nodes["read_angle"] {
                "completed"
            } else {
                "then"
            },
            set,
            "exec",
        );
        connect(
            &mut def,
            graph,
            nodes[method],
            &port(method, Role::Output, key).to_string(),
            set,
            "value",
        );
        previous = set;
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
                fingerprint: [8; 32],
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
    let mut host = Host {
        tasks: crate::application_runtime_host::fixture::task_host(Arc::new(
            PreparedFunctionLibraries { implementations },
        )),
        calls: 0,
    };
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    session.freeze_resources(vec![source.resource]).unwrap();

    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, program, Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    host.tasks.synchronize_gate(RunState::Running);
    let entry = EntryKey::Handler(handler);
    session.start(instance, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    Graph {
        session,
        host,
        instance,
        entry,
        angle,
        cycles,
        events,
        grant,
    }
}
impl Graph {
    fn pump(&mut self) -> bool {
        self.host.tasks.drain(&mut self.session).unwrap();
        self.session.tick(Duration::ZERO, &mut self.host).unwrap();
        self.host.tasks.len() == 0 && self.session.observe().tasks == 0
    }
    fn revoke_before_commit(&mut self) {
        self.session
            .start(self.instance, self.entry, Default::default())
            .unwrap();
        self.session.tick(Duration::ZERO, &mut self.host).unwrap();
        self.host.tasks.drain(&mut self.session).unwrap();
        self.grant.revoke();
        self.host.tasks.drain(&mut self.session).unwrap();
        assert_eq!(self.host.tasks.len(), 0);
        assert_eq!(self.host.calls, 4);
        assert_eq!(
            self.session.variable(self.instance, self.angle).unwrap(),
            Value::Float(10.)
        );
    }
    fn check(&self) {
        assert_eq!(self.host.calls, 3);
        assert_eq!(
            self.session.variable(self.instance, self.angle).unwrap(),
            Value::Float(10.)
        );
        assert_eq!(
            self.session.variable(self.instance, self.cycles).unwrap(),
            Value::Int(9007199254740994)
        );
        assert_eq!(
            self.session.variable(self.instance, self.events).unwrap(),
            Value::Int(1)
        );
    }
}
#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
#[test]
#[ignore = "CELL_OBJECT_GUESTS containing rust.cellfn and c.cellfn and pinned helper"]
fn real_object_graph() {
    for name in ["rust", "c"] {
        let bytes = std::fs::read(
            std::path::Path::new(&std::env::var("CELL_OBJECT_GUESTS").unwrap())
                .join(format!("{name}.cellfn")),
        )
        .unwrap();
        let mut rig = graph(&bytes);
        until(|| rig.pump());
        rig.check();
        rig.revoke_before_commit();
    }
}

#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
#[test]
#[ignore = "CELL_OBJECT_GUESTS containing c.cellfn and pinned helper"]
fn real_object_graph_full_fifo_rolls_back_and_rechecks_permission() {
    let bytes = std::fs::read(
        std::path::Path::new(&std::env::var("CELL_OBJECT_GUESTS").unwrap()).join("c.cellfn"),
    )
    .unwrap();
    let mut rig = graph_with_limits(
        &bytes,
        RunLimits {
            objects: 1,
            ready_items: 1,
            ..Default::default()
        },
    );
    // Leave a second activation in the only ready position while the first
    // constructor finishes. Repeated admission must not consume the only slot.
    rig.session
        .start(rig.instance, rig.entry, Default::default())
        .unwrap();
    assert_eq!(rig.session.observe().ready_items, 1);
    let ticket = *rig.host.tasks.pending.keys().next().unwrap();
    until(|| {
        rig.host.tasks.drain(&mut rig.session).unwrap();
        matches!(rig.host.tasks.pending[&ticket].completed, Some(Ok(_)))
    });
    rig.host.tasks.drain(&mut rig.session).unwrap();
    let probe = rig
        .session
        .install_snapshot(rig.instance, Box::default(), Default::default())
        .unwrap();
    rig.session.release_snapshot(&probe).unwrap();
    rig.grant.revoke();
    rig.host.tasks.drain(&mut rig.session).unwrap();
    let result = rig.host.tasks.pending[&ticket].completed.as_ref().unwrap();
    assert_eq!(
        result.as_ref().unwrap_err().kind,
        LibraryCallErrorKind::Permission
    );
    assert_eq!(rig.host.calls, 1);
    assert_eq!(
        rig.session.variable(rig.instance, rig.angle).unwrap(),
        Value::Float(-1.)
    );
}

#[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
#[test]
#[ignore = "CELL_OBJECT_GUESTS containing rust.cellfn and pinned helper"]
fn real_object_graph_same_slot_serializes_interleaved_activations() {
    let bytes = std::fs::read(
        std::path::Path::new(&std::env::var("CELL_OBJECT_GUESTS").unwrap()).join("rust.cellfn"),
    )
    .unwrap();
    let mut rig = graph(&bytes);
    rig.session
        .start(rig.instance, rig.entry, Default::default())
        .unwrap();
    rig.session.tick(Duration::ZERO, &mut rig.host).unwrap();
    assert_eq!(rig.host.tasks.len(), 2);
    until(|| rig.pump());
    // Two constructors, then two advances. If both advances read 710, the
    // second would overwrite the first and both reads would return 10.
    assert_eq!(rig.host.calls, 6);
    assert_eq!(
        rig.session.variable(rig.instance, rig.angle).unwrap(),
        Value::Float(30.)
    );
    assert_eq!(
        rig.session.variable(rig.instance, rig.cycles).unwrap(),
        Value::Int(9007199254740994)
    );
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
#[ignore = "serve rust.cellfn and c.cellfn with the production Worker"]
async fn real_object_worker_graph() {
    use wasm_bindgen_futures::JsFuture;
    for name in ["rust", "c"] {
        let bytes = JsFuture::from(web::web_task_tests::load_module(&format!("{name}.cellfn")))
            .await
            .unwrap();
        let mut rig = graph(&js_sys::Uint8Array::new(&bytes).to_vec());
        for _ in 0..4000 {
            if rig.pump() {
                break;
            }
            JsFuture::from(web::web_task_tests::yield_browser())
                .await
                .unwrap();
        }
        rig.check();
        rig.revoke_before_commit();
    }
}
