//! Frozen real .cellfn -> author compiler -> Runtime manifest -> App typed Task.
//! These artifact-gated tests never silently substitute a synthetic guest.
use super::*;
use crate::functions::PreparedFunctionImplementation;
use blueprint_compiler::{NodeId, *};
use cell_blueprint_function::{CallableIdentity, ExactCallableRef};
use cell_blueprint_function_wasm::{ValidatedModule, package};
use cell_id::{IdGenerator, SequenceIdGenerator};
use cell_runtime::{HostDispatcher, LibraryTypeClosureCandidate, OwnerKind, RunLimits};
use std::time::{Duration, Instant};

const PACKAGE: &str = "sha256:568d513b9ea4ff8b2fef021a493bd4bd4df530ae2db955f618825447eafb79af";
const MODULE: &str = "sha256:914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470";
const PEAK: usize = cell_blueprint_function::typed::wire::HOST_STAGING_BYTES;

struct Host {
    tasks: FunctionTaskHost,
    closure: LibraryTypeClosureCandidate,
    calls: usize,
}
impl HostDispatcher for Host {
    fn authorize_library_type_closure(
        &self,
        _: RunId,
        candidate: &LibraryTypeClosureCandidate,
    ) -> Result<(), LibraryCallError> {
        if candidate.source == self.closure.source && candidate.library == self.closure.library {
            Ok(())
        } else {
            Err(failure(
                LibraryCallErrorKind::Permission,
                "typed_catalog",
                "candidate differs from the real immutable package catalog",
            ))
        }
    }
    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        self.tasks.authorize(binding)
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        args: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        self.tasks.begin(scope, call, binding, args)
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.tasks
            .cancel(scope, ticket, CancelDisposition::CancelWork);
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.tasks.retire_owner(owner);
    }
}

pub(super) struct Rig {
    session: RunSession,
    host: Host,
    instance: InstanceHandle,
    idle: EntryKey,
    samples: VariableId,
    state: VariableId,
    maximum: VariableId,
    count: FieldId,
    gain: FieldId,
    color: FieldId,
    position: FieldId,
    done: VariantId,
    grant: FunctionExecutionGrant,
    captured: Option<[VariableId; 3]>,
}

fn pin(node: &NodeData, key: &str) -> BlueprintPinId {
    (0..node.pin_count())
        .find(|index| {
            node.pin(*index).is_some_and(|pin| {
                pin.id == key || pin.port.is_some_and(|port| port.to_string() == key)
            })
        })
        .and_then(|index| node.pins.get(index).copied())
        .expect("formal author pin")
}
fn connect(
    def: &mut BlueprintDefinition,
    graph: GraphId,
    from: NodeId,
    output: &str,
    to: NodeId,
    input: &str,
) {
    let image = def.graph(graph).unwrap();
    let from_pin = pin(
        image.nodes.iter().find(|node| node.id == from).unwrap(),
        output,
    );
    let to_pin = pin(
        image.nodes.iter().find(|node| node.id == to).unwrap(),
        input,
    );
    def.graphs
        .iter_mut()
        .find(|item| item.id == graph)
        .unwrap()
        .data
        .connections
        .push(ConnectionData {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        });
}
fn configure(def: &mut BlueprintDefinition, graph: GraphId, id: NodeId) {
    let node = def
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == id)
        .unwrap();
    let signature = blueprint_compiler::node_signature(def, graph, node, &[]).unwrap();
    let generator = cell_id::NamespacedIdGenerator::new(*id.as_raw());
    let node = def
        .graphs
        .iter_mut()
        .find(|item| item.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|node| node.id == id)
        .unwrap();
    node.pins = signature
        .iter()
        .map(|pin| generator.derive(format!("pin/{}", pin.id)))
        .collect();
    node.dynamic_pins = signature;
}

fn fixture(limits: RunLimits, scale: f64, input_gain: f64) -> Rig {
    let path = std::env::var("CELL_TYPED_TASK_PACKAGE").expect(
        "set CELL_TYPED_TASK_PACKAGE to the frozen real typed.cellfn; no synthetic fallback",
    );
    let bytes = std::fs::read(&path).expect("read explicit frozen typed package");
    let package = package::read_zip(&bytes).expect("validate actual complete .cellfn");
    fixture_package(package, limits, scale, input_gain, false)
}
fn fixture_package(
    package: package::ValidatedPackage,
    limits: RunLimits,
    scale: f64,
    input_gain: f64,
    capture: bool,
) -> Rig {
    assert_eq!(
        package.digest(),
        PACKAGE,
        "artifact differs from the frozen package"
    );
    assert_eq!(package.modules().len(), 1);
    let module: Arc<ValidatedModule> = Arc::new(package.modules().values().next().unwrap().clone());
    assert_eq!(module.digest(), MODULE);
    assert_eq!(module.section().profile, "cell.typed.v1");
    let library = Arc::new(package.library().clone());
    assert_eq!(library.id, "test.typed");
    let mut ids = SequenceIdGenerator::new(98_000_000);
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
        .find(|entry| entry.reference.identity.function_id == "transform")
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
        name: "Typed task acceptance".into(),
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
    let type_id = |key| cell_blueprint_function::derive_type_id(library.namespace, key).unwrap();
    let list_type = PinType::LibraryType {
        import,
        type_id: type_id("samples"),
    };
    let state_type = PinType::LibraryType {
        import,
        type_id: type_id("state"),
    };
    let ready =
        cell_blueprint_function::derive_type_variant_id(library.namespace, "state", "ready")
            .unwrap();
    let done = cell_blueprint_function::derive_type_variant_id(library.namespace, "state", "done")
        .unwrap();
    let samples: VariableId = ids.generate();
    let state: VariableId = ids.generate();
    let maximum: VariableId = ids.generate();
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
    ]);
    let input: PortId = ids.generate();
    let event = ids.generate();
    let handler = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: "samples".into(),
        parameters: vec![PortDeclaration {
            id: input,
            name: "samples".into(),
            data_type: list_type,
        }],
        host_event: None,
        entry: Some(begin_id),
    });
    def.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph,
        entry: begin_id,
        target: None,
        host_event: "typed.input".into(),
    });
    // A real empty author handler occupies the FIFO without requesting a
    // second 36 MiB typed invocation under the default 64 MiB Run budget.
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
        host_event: "typed.idle".into(),
    });
    configure(&mut def, graph, idle_node_id);
    configure(&mut def, graph, begin_id);
    let input_port = cell_blueprint_function::derive_port_id(
        library.namespace,
        "transform",
        cell_blueprint_function::CallablePortRole::Input,
        "samples",
    )
    .unwrap();
    connect(&mut def, graph, begin_id, "then", call, "exec");
    connect(
        &mut def,
        graph,
        begin_id,
        &input.to_string(),
        call,
        &input_port.to_string(),
    );
    let parameter =
        cell_blueprint_function::derive_parameter_id(library.namespace, "transform", "scale")
            .unwrap();
    if let NodeProperty::LibraryCall(property) = &mut def.graphs[0]
        .data
        .nodes
        .iter_mut()
        .find(|node| node.id == call)
        .unwrap()
        .property
    {
        property
            .parameter_overrides
            .insert(parameter, blueprint_compiler::AuthorValue::Number(scale));
    }
    let captured = if capture {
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
        property.error_mode = LibraryErrorMode::CaptureBusiness;
        configure(&mut def, graph, call);
        Some([ids.generate::<VariableId>(), ids.generate(), ids.generate()])
    } else {
        None
    };
    let mut previous = call;
    let mut previous_exec = "completed";
    for (key, variable) in [("result", samples), ("state", state), ("maximum", maximum)] {
        let mut setter = NodeData::new(ids.generate(), NodeTemplate::SetVariable);
        setter.property = NodeProperty::Variable(Some(variable));
        let id = setter.id;
        def.graphs[0].data.nodes.push(setter);
        configure(&mut def, graph, id);
        connect(&mut def, graph, previous, previous_exec, id, "exec");
        let port = cell_blueprint_function::derive_port_id(
            library.namespace,
            "transform",
            cell_blueprint_function::CallablePortRole::Output,
            key,
        )
        .unwrap();
        connect(&mut def, graph, call, &port.to_string(), id, "value");
        previous = id;
        previous_exec = "then";
    }
    if let Some(variables) = captured {
        let mut previous = call;
        for (key, variable) in ["code", "message", "field"].into_iter().zip(variables) {
            def.variables.push(VariableDeclaration {
                id: variable,
                name: format!("captured_{key}"),
                data_type: PinType::String,
                default: AuthorValue::String("not captured".into()),
            });
            let mut setter = NodeData::new(ids.generate(), NodeTemplate::SetVariable);
            setter.property = NodeProperty::Variable(Some(variable));
            let id = setter.id;
            def.graphs[0].data.nodes.push(setter);
            configure(&mut def, graph, id);
            connect(
                &mut def,
                graph,
                previous,
                if previous == call { "failed" } else { "then" },
                id,
                "exec",
            );
            connect(
                &mut def,
                graph,
                call,
                &library_error_port_id(key).unwrap().to_string(),
                id,
                "value",
            );
            previous = id;
        }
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
                fingerprint: [9; 32],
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
    let call = &program.required_library_calls[0];
    let frozen_source = call
        .type_source()
        .expect("actual compiler-resolved library source")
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
        .register_instance(owner, program.clone(), Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    host.tasks.synchronize_gate(RunState::Running);
    let member = |key| {
        cell_blueprint_function::derive_type_field_id(library.namespace, "sample", key).unwrap()
    };
    let count = member("count");
    let gain = member("gain");
    let color = member("color");
    let position = member("position");
    let TypeDeclarationKind::Array {
        element: PinType::NamedType(sample_type),
        ..
    } = &library
        .types
        .iter()
        .find(|decl| decl.id == type_id("samples"))
        .unwrap()
        .body
    else {
        panic!("actual Samples declaration");
    };
    let record_key = TypeKey {
        source: TypeSource::Library(host.closure.source.clone()),
        id: *sample_type,
    };
    let list_key = TypeKey {
        source: TypeSource::Library(host.closure.source.clone()),
        id: type_id("samples"),
    };
    let sample = |count_value, gain_value, color_value, position_value| {
        Value::Struct(
            TypedStructValue::new(
                &program.types,
                record_key.clone(),
                [
                    (count, Value::Int(count_value)),
                    (gain, Value::Float(gain_value)),
                    (color, Value::Color(color_value)),
                    (position, Value::Vector(position_value)),
                ]
                .into(),
            )
            .unwrap(),
        )
    };
    let argument = Value::Array(
        TypedArrayValue::new(
            &program.types,
            list_key,
            vec![
                sample(1, input_gain, [-0., 0.1, 0.5, 1.], [-0., 2.5, 3.]),
                sample(255, -0., [-0.; 4], [-0.; 3]),
            ],
        )
        .unwrap(),
    );
    let arguments: NamedValues = [(input, argument)].into();
    let entry = EntryKey::Handler(handler);
    session.start(instance, entry, arguments.clone()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    assert_eq!(host.tasks.len(), 1);
    assert!(
        host.tasks.backend.is_none(),
        "begin must defer submission until the actual suspended ticket exists"
    );
    Rig {
        session,
        host,
        instance,
        idle: EntryKey::Handler(idle_handler),
        samples,
        state,
        maximum,
        count,
        gain,
        color,
        position,
        done,
        grant,
        captured,
    }
}
fn until(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(25);
    while !predicate() {
        assert!(
            Instant::now() < deadline,
            "real typed guest bounded receipt timeout"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn advance(rig: &mut Rig) {
    rig.host.tasks.synchronize_gate(rig.session.observe().state);
    rig.host.tasks.drain(&mut rig.session).unwrap();
    rig.session.tick(Duration::ZERO, &mut rig.host).unwrap();
}
fn finished(rig: &mut Rig) {
    until(|| {
        advance(rig);
        rig.host.tasks.len() == 0 && rig.session.observe().tasks == 0
    });
}
fn assert_success(rig: &Rig, expected_gain: f64) {
    let Value::Array(list) = rig.session.variable(rig.instance, rig.samples).unwrap() else {
        panic!("Samples output");
    };
    assert_eq!(list.items().len(), 2);
    assert_eq!(
        list.ty().source,
        TypeSource::Library(rig.host.closure.source.clone())
    );
    let Value::Struct(first) = &list.items()[0] else {
        panic!("Sample record");
    };
    assert_eq!(first.fields()[&rig.count], Value::Int(1));
    let Value::Float(gain) = first.fields()[&rig.gain] else {
        panic!("gain");
    };
    assert_eq!(gain.to_bits(), expected_gain.to_bits());
    let Value::Color(color) = first.fields()[&rig.color] else {
        panic!("Color");
    };
    assert_eq!(color[0].to_bits(), 0.0f32.to_bits());
    assert_eq!(color[1].to_bits(), 0.1f32.to_bits());
    let Value::Vector(position) = first.fields()[&rig.position] else {
        panic!("Vector");
    };
    assert_eq!(position[0].to_bits(), 0.0f64.to_bits());
    assert_eq!(position[1..], [2.5, 3.]);
    let Value::Struct(second) = &list.items()[1] else {
        panic!("second Sample");
    };
    assert_eq!(second.fields()[&rig.count], Value::Int(255));
    let Value::Float(zero) = second.fields()[&rig.gain] else {
        panic!("zero gain");
    };
    assert_eq!(zero.to_bits(), 0.0f64.to_bits());
    let Value::Enum(state) = rig.session.variable(rig.instance, rig.state).unwrap() else {
        panic!("State output");
    };
    assert_eq!(state.variant(), rig.done);
    assert_eq!(
        rig.session.variable(rig.instance, rig.maximum).unwrap(),
        Value::Int(i64::MAX)
    );
    assert!(
        rig.session.observe().diagnostics.is_empty(),
        "unexpected diagnostics: {:?}",
        rig.session.observe().diagnostics
    );
}
fn assert_no_success(rig: &Rig) {
    let Value::Array(list) = rig.session.variable(rig.instance, rig.samples).unwrap() else {
        panic!("default Samples");
    };
    assert!(list.items().is_empty());
    assert_eq!(
        rig.session.variable(rig.instance, rig.maximum).unwrap(),
        Value::Int(0)
    );
}
fn staged(rig: &mut Rig) {
    until(|| {
        rig.host.tasks.drain(&mut rig.session).unwrap();
        rig.host
            .tasks
            .pending
            .values()
            .any(|pending| pending.typed.as_ref().is_some_and(|work| work.is_staged()))
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_package_author_compiler_manifest_and_real_app_task_preserve_values() {
    let mut rig = fixture(Default::default(), 2., 0.1);
    finished(&mut rig);
    assert_success(&rig, f64::from(0.1f32 * 2.0));
    assert_eq!(rig.host.calls, 1);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_real_app_business_range_has_no_success_fallback() {
    let mut rig = fixture(Default::default(), 2., 1.5);
    finished(&mut rig);
    assert_no_success(&rig);
    let observation = rig.session.observe();
    let error = observation
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Business);
    assert_eq!(error.code, "test.typed.range");
    assert!(
        error.reference.is_some(),
        "error keeps the exact frozen callable"
    );
    assert!(
        error.source.is_some(),
        "error keeps the real author call site"
    );
    assert_eq!(rig.host.calls, 1);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_full_fifo_keeps_same_staged_candidate_without_rerunning_guest() {
    let mut rig = fixture(
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        2.,
        0.1,
    );
    // An explicit idle event fills the ready FIFO while the original typed
    // task is suspended. No tick occurs until its candidate is staged.
    rig.session
        .start(rig.instance, rig.idle, Default::default())
        .unwrap();
    staged(&mut rig);
    let original_ticket = *rig.host.tasks.pending.keys().next().unwrap();
    assert_eq!(rig.host.calls, 1);
    assert_no_success(&rig);
    let stats = rig.session.bytes_observation();
    assert!(stats.copy_bytes >= PEAK);
    for _ in 0..4 {
        rig.host.tasks.drain(&mut rig.session).unwrap();
        assert_eq!(
            rig.session.bytes_observation(),
            stats,
            "FIFO retry must retain the same credits/candidate"
        );
        assert_eq!(rig.host.calls, 1);
        assert_eq!(
            rig.host.tasks.pending.keys().copied().collect::<Vec<_>>(),
            vec![original_ticket]
        );
    }
    finished(&mut rig);
    assert_success(&rig, f64::from(0.1f32 * 2.0));
    assert_eq!(
        rig.host.calls, 1,
        "FIFO retry retains one original typed dispatch"
    );
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_revoked_staged_success_never_writes_author_variables() {
    let mut rig = fixture(
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        2.,
        0.1,
    );
    rig.session
        .start(rig.instance, rig.idle, Default::default())
        .unwrap();
    staged(&mut rig);
    rig.grant.revoke();
    finished(&mut rig);
    assert_no_success(&rig);
    let observation = rig.session.observe();
    assert!(
        observation
            .diagnostics
            .iter()
            .filter_map(|diagnostic| diagnostic.library_error.as_ref())
            .all(|error| error.kind == LibraryCallErrorKind::Permission)
    );
    assert!(observation.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .library_error
            .as_ref()
            .is_some_and(|error| error.code == "cell.wasm.execution_grant")
    }));
    assert_eq!(
        rig.host.calls, 1,
        "the original staged algorithm is never resubmitted"
    );
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_staged_success_with_expired_catalog_proof_fails_original_live_ticket() {
    let mut rig = fixture(
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        2.,
        0.1,
    );
    rig.session
        .start(rig.instance, rig.idle, Default::default())
        .unwrap();
    staged(&mut rig);
    let (&ticket, pending) = rig.host.tasks.pending.iter().next().unwrap();
    let original_scope = pending.scope;
    assert!(rig.session.bytes_observation().copy_bytes >= PEAK);
    assert_no_success(&rig);

    // Replace the real provider/catalog owner with an equally validated package
    // image. Publication, source, dispatch identity and execution grant remain
    // equal, but the originally approved LibrarySpec allocation is retired.
    // Runtime's existing Weak proof must expire naturally; no manifest mutation
    // or production test bypass is involved.
    let previous_proof = Arc::downgrade(&rig.host.closure.library);
    let replacement = Arc::new((*rig.host.closure.library).clone());
    replacement.validate(Default::default()).unwrap();
    let implementations = rig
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
    rig.host.tasks.libraries = Arc::new(PreparedFunctionLibraries { implementations });
    rig.host.closure.library = replacement;
    assert!(
        previous_proof.upgrade().is_none(),
        "the approved catalog owner's last strong reference was retired"
    );
    assert!(
        rig.grant.is_active(),
        "proof expiry is independent of execution-grant revocation"
    );
    assert!(
        rig.session
            .validate_handle(RuntimeHandle::Instance(rig.instance))
            .is_ok(),
        "the original receiver instance is still live"
    );
    assert!(rig.host.tasks.pending.contains_key(&ticket));

    finished(&mut rig);
    let observation = rig.session.observe();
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
    // Nominal storage cannot be queried after proof retirement. Use the public
    // access refusal plus the actual scalar capture and original invocation's
    // absence from successful completions, rather than bypassing the manifest.
    for variable in [rig.samples, rig.state] {
        assert_eq!(
            rig.session
                .variable(rig.instance, variable)
                .unwrap_err()
                .kind,
            RuntimeErrorKind::InvalidHandle
        );
    }
    assert_eq!(
        rig.session.variable(rig.instance, rig.maximum).unwrap(),
        Value::Int(0)
    );
    assert!(
        rig.session
            .take_completed()
            .iter()
            .all(|completion| completion.scope != original_scope)
    );
    assert_eq!(
        rig.session
            .complete_library_task(ticket, Err(LibraryCallError::unavailable()))
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidHandle,
        "the original ticket was consumed by controlled failure"
    );
    assert_eq!(rig.host.calls, 1);
    assert_eq!(rig.host.tasks.retained, 0);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.session.bytes_observation().pins, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_owner_retirement_and_stop_refund_peak_only_after_real_backend_retirement() {
    for close_owner in [true, false] {
        let mut rig = fixture(Default::default(), 2., 0.1);
        rig.host.tasks.drain(&mut rig.session).unwrap();
        let peak = rig.session.bytes_observation().copy_bytes;
        let running = rig
            .host
            .tasks
            .pending
            .values()
            .any(|pending| pending.typed.as_ref().is_some_and(|work| work.is_running()));
        eprintln!(
            "typed cancellation close_owner={close_owner}, observed_running={running}, caller_peak={peak}"
        );
        assert!(
            peak >= PEAK,
            "typed caller reserves the full actual backend peak before submission"
        );
        assert!(rig.host.tasks.backend.is_some());
        if close_owner {
            rig.session
                .close_owner(rig.instance.owner, &mut rig.host)
                .unwrap();
        } else {
            rig.session.stop(&mut rig.host);
            rig.host.tasks.synchronize_gate(RunState::Stopped);
        }
        // transform is deliberately short; cancellation races queued/preparing/
        // running work. This asserts its actual retained lease reaches zero,
        // without pretending the same finite fixture is an infinite-loop probe.
        until(|| {
            rig.host.tasks.drain(&mut rig.session).unwrap();
            rig.host.tasks.len() == 0 && rig.session.bytes_observation().copy_bytes == 0
        });
        assert_eq!(rig.host.calls, 1);
        assert_eq!(rig.session.observe().tasks, 0);
        assert_eq!(rig.host.tasks.retained, 0);
        assert!(rig.session.take_completed().is_empty());
        assert_eq!(rig.session.bytes_observation().pins, 0);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn typed_peak_credit_refusal_finishes_original_ticket_without_starting_backend() {
    let mut rig = fixture(
        RunLimits {
            live_bytes: 8 * 1024 * 1024,
            ..Default::default()
        },
        2.,
        0.1,
    );
    finished(&mut rig);
    assert_no_success(&rig);
    assert!(rig.host.tasks.backend.is_none());
    let observation = rig.session.observe();
    let error = observation
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Budget);
    assert_eq!(rig.host.calls, 1);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "typed_parameter_tests.rs"]
mod compound_parameters;

pub(super) fn m6a_fixture_from_bytes(bytes: &[u8]) -> Rig {
    fixture_package(
        package::read_zip(bytes).unwrap(),
        Default::default(),
        2.,
        1.5,
        true,
    )
}
pub(super) fn m6a_pump(rig: &mut Rig) -> bool {
    advance(rig);
    rig.host.tasks.len() == 0 && rig.session.observe().tasks == 0
}
pub(super) fn m6a_assert_captured(rig: &mut Rig) {
    assert_no_success(rig);
    assert!(
        rig.session.observe().diagnostics.is_empty(),
        "{:?}",
        rig.session.observe().diagnostics
    );
    let vars = rig.captured.unwrap();
    assert_eq!(
        rig.session.variable(rig.instance, vars[0]).unwrap(),
        Value::Str("test.typed.range".into())
    );
    assert!(
        matches!(rig.session.variable(rig.instance, vars[1]).unwrap(), Value::Str(v) if !v.is_empty() && v != "not captured")
    );
    assert!(
        matches!(rig.session.variable(rig.instance, vars[2]).unwrap(), Value::Str(v) if v != "not captured")
    );
    assert_eq!(rig.host.calls, 1);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
    assert!(m6a_pump(rig));
    assert_eq!(rig.host.calls, 1);
}
pub(super) fn m6a_success_credit_fixture(bytes: &[u8]) -> Rig {
    let mut rig = fixture_package(
        package::read_zip(bytes).unwrap(),
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        2.,
        0.1,
        true,
    );
    rig.session
        .start(rig.instance, rig.idle, Default::default())
        .unwrap();
    rig
}
pub(super) fn m6a_stage_success(rig: &mut Rig) -> bool {
    rig.host.tasks.drain(&mut rig.session).unwrap();
    rig.host
        .tasks
        .pending
        .values()
        .any(|pending| pending.typed.as_ref().is_some_and(|work| work.is_staged()))
}
pub(super) fn m6a_assert_staged_credit(rig: &mut Rig) {
    let ticket = *rig.host.tasks.pending.keys().next().unwrap();
    let stats = rig.session.bytes_observation();
    assert!(
        stats.copy_bytes >= PEAK,
        "capture mode must retain the original staging lease until FIFO admission"
    );
    assert_no_success(rig);
    for _ in 0..3 {
        rig.host.tasks.drain(&mut rig.session).unwrap();
        assert_eq!(rig.session.bytes_observation(), stats);
        assert_eq!(
            rig.host.tasks.pending.keys().copied().collect::<Vec<_>>(),
            vec![ticket]
        );
        assert_eq!(rig.host.calls, 1);
    }
}
pub(super) fn m6a_assert_success_credit_returned(rig: &Rig) {
    assert_success(rig, f64::from(0.1f32 * 2.0));
    for id in rig.captured.unwrap() {
        assert_eq!(
            rig.session.variable(rig.instance, id).unwrap(),
            Value::Str("not captured".into())
        );
    }
    assert_eq!(rig.host.calls, 1);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_TYPED_TASK_PACKAGE artifact"]
fn m6a_real_app_typed_business_capture_uses_original_peak_lease() {
    let path = std::env::var("CELL_TYPED_TASK_PACKAGE").unwrap();
    let mut rig = m6a_fixture_from_bytes(&std::fs::read(&path).unwrap());
    finished(&mut rig);
    m6a_assert_captured(&mut rig);
    let mut rig = m6a_success_credit_fixture(&std::fs::read(path).unwrap());
    until(|| m6a_stage_success(&mut rig));
    m6a_assert_staged_credit(&mut rig);
    finished(&mut rig);
    m6a_assert_success_credit_returned(&rig);
}

#[path = "object_tests.rs"]
mod object_tests;
