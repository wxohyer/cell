//! Real sealed package -> author definition/frontend compiler -> RunSession/App
//! bridge -> actual Wasmtime gzip/gunzip -> UTF8. GUI publication is a separate gate.
use super::*;
use crate::functions::PreparedFunctionImplementation;
use blueprint_compiler::{NodeId, *};
use cell_blueprint_function::{CallableIdentity, ExactCallableRef};
use cell_blueprint_function_wasm::{ValidatedModule, package};
use cell_id::{IdGenerator, SequenceIdGenerator};
use cell_runtime::{HostDispatcher, OwnerKind, RunLimits};
use std::time::{Duration, Instant};
const TEXT: &str = "Cell M3D：真实 gzip → gunzip → UTF-8，Hello 🌍！";
struct Host {
    tasks: FunctionTaskHost,
    calls: usize,
    messages: Vec<String>,
}
impl HostDispatcher for Host {
    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        b: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        self.tasks.authorize(b)
    }
    fn begin_library_task(
        &mut self,
        s: &InvocationScope,
        c: &EffectCallId,
        b: &CompiledLibraryCall,
        a: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        self.tasks.begin(s, c, b, a)
    }
    fn cancel_task(&mut self, s: &InvocationScope, t: HostTaskHandle) {
        self.tasks.cancel(s, t, CancelDisposition::CancelWork)
    }
    fn retire_owner(&mut self, o: OwnerHandle) {
        self.tasks.retire_owner(o)
    }
    fn publish_messages(
        &mut self,
        _: &InvocationScope,
        _: &EffectCallId,
        m: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        self.messages.extend(
            m.into_iter()
                .filter(|m| m.channel == RuntimeMessageChannel::Console)
                .map(|m| m.text),
        );
        Ok(())
    }
}
pub(super) struct Rig {
    session: RunSession,
    host: Host,
    instance: InstanceHandle,
    key: EntryKey,
    grant: FunctionExecutionGrant,
    capture_idle: Option<EntryKey>,
}
fn package() -> package::ValidatedPackage {
    let path = std::env::var("CELL_M3D_BUFFER_PACKAGE")
        .expect("set CELL_M3D_BUFFER_PACKAGE to the final built sealed buffer.cellfn");
    let package = package::read_zip(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(
        package.digest(),
        "sha256:2ebba84761efa4a00fdcd2d0a65a99860a7c8c68e20b19bdd48fb1cb7210c9e0"
    );
    assert!(package.modules().values().all(|module| module.digest()
        == "sha256:6dd7e13906238328ae4243ec1b040350e7aeb886616f5c900823e7dcb97da9d2"));
    package
}
fn pin(node: &NodeData, key: &str) -> BlueprintPinId {
    (0..node.pin_count())
        .find(|i| {
            node.pin(*i)
                .is_some_and(|p| p.id == key || p.port.is_some_and(|port| port.to_string() == key))
        })
        .and_then(|i| node.pins.get(i).copied())
        .expect("formal author pin")
}
fn connect(
    def: &mut BlueprintDefinition,
    g: GraphId,
    from: NodeId,
    fromkey: &str,
    to: NodeId,
    tokey: &str,
) {
    let graph = def.graph(g).unwrap();
    let frompin = pin(graph.nodes.iter().find(|n| n.id == from).unwrap(), fromkey);
    let topin = pin(graph.nodes.iter().find(|n| n.id == to).unwrap(), tokey);
    def.graphs
        .iter_mut()
        .find(|graph| graph.id == g)
        .unwrap()
        .data
        .connections
        .push(ConnectionData {
            from_node: from,
            from_pin: frompin,
            to_node: to,
            to_pin: topin,
        });
}
fn fixture(limits: RunLimits, corrupt: bool) -> Rig {
    fixture_mode(limits, corrupt, false)
}
fn fixture_mode(limits: RunLimits, corrupt: bool, large: bool) -> Rig {
    fixture_package(package(), limits, corrupt, large, false, false)
}
fn fixture_package(
    package: package::ValidatedPackage,
    limits: RunLimits,
    corrupt: bool,
    large: bool,
    capture: bool,
    fifo_idle: bool,
) -> Rig {
    assert_eq!(
        package.digest(),
        "sha256:2ebba84761efa4a00fdcd2d0a65a99860a7c8c68e20b19bdd48fb1cb7210c9e0"
    );
    let module: Arc<ValidatedModule> = Arc::new(package.modules().values().next().unwrap().clone());
    let library = Arc::new(package.library().clone());
    let mut ids = SequenceIdGenerator::new(96_000_000);
    let mut def = BlueprintDefinition::new(ids.generate());
    let project = ids.next_raw();
    let asset = ids.next_raw();
    let graph = ids.generate();
    let begin = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
    let beginid = begin.id;
    def.main_event_graph = Some(graph);
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "M3D".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![begin],
            ..Default::default()
        },
    });
    let event = ids.generate();
    let handler = ids.generate();
    let large_port: PortId = ids.generate();
    def.events.push(EventDeclaration {
        id: event,
        name: "ready".into(),
        parameters: if large {
            vec![PortDeclaration {
                id: large_port,
                name: "input".into(),
                data_type: PinDataType::Bytes,
            }]
        } else {
            vec![]
        },
        host_event: if large {
            None
        } else {
            Some("blueprint.ready".into())
        },
        entry: Some(beginid),
    });
    def.handlers.push(EventHandlerDeclaration {
        id: handler,
        event,
        graph,
        entry: beginid,
        target: None,
        host_event: if large {
            "buffer.input".into()
        } else {
            "blueprint.ready".into()
        },
    });
    if large {
        let signature =
            blueprint_compiler::node_signature(&def, graph, &def.graphs[0].data.nodes[0], &[])
                .unwrap();
        let generator = cell_id::NamespacedIdGenerator::new(*beginid.as_raw());
        let node = &mut def.graphs[0].data.nodes[0];
        node.pins = signature
            .iter()
            .map(|pin| generator.derive(format!("pin/{}", pin.id)))
            .collect();
        node.dynamic_pins = signature;
    }
    let source = LibraryPackageSource {
        project,
        asset: ids.next_raw(),
        revision: ids.next_raw(),
    };
    let grant = FunctionExecutionGrant::approved();
    let catalog: Vec<blueprint_compiler::LibraryCatalogEntry> = module
        .section()
        .entries
        .iter()
        .map(|entry| blueprint_compiler::LibraryCatalogEntry {
            library: library.clone(),
            package_source: Some(source),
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
    let implementations = catalog
        .iter()
        .map(|entry| PreparedFunctionImplementation {
            entry: entry.clone(),
            module: module.clone(),
            grant: grant.clone(),
        })
        .collect();
    let mut nodes = Vec::new();
    for function in if large {
        vec!["gzip", "gunzip", "to_utf8"]
    } else if corrupt {
        vec!["from_utf8", "gunzip", "to_utf8"]
    } else {
        vec!["from_utf8", "gzip", "gunzip", "to_utf8"]
    } {
        let entry = catalog
            .iter()
            .find(|entry| entry.reference.identity.function_id == function)
            .unwrap()
            .clone();
        let node = crate::application_runtime_host::fixture::create_call(
            &mut def,
            graph,
            entry.clone(),
            [nodes.len() as f32 * 200., 0.],
        )
        .unwrap();
        if function == "from_utf8" {
            let port = cell_blueprint_function::derive_port_id(
                library.namespace,
                function,
                cell_blueprint_function::CallablePortRole::Input,
                "text",
            )
            .unwrap();
            let NodeProperty::LibraryCall(call) = &mut def.graphs[0]
                .data
                .nodes
                .iter_mut()
                .find(|n| n.id == node)
                .unwrap()
                .property
            else {
                panic!("library property")
            };
            call.input_overrides
                .insert(port, blueprint_compiler::AuthorValue::String(TEXT.into()));
        }
        if capture && function == "gunzip" {
            let NodeProperty::LibraryCall(property) = &mut def.graphs[0]
                .data
                .nodes
                .iter_mut()
                .find(|n| n.id == node)
                .unwrap()
                .property
            else {
                unreachable!()
            };
            property.error_mode = LibraryErrorMode::CaptureBusiness;
            let item = def
                .graph(graph)
                .unwrap()
                .nodes
                .iter()
                .find(|n| n.id == node)
                .unwrap();
            let signature = blueprint_compiler::node_signature(&def, graph, item, &[]).unwrap();
            let generator = cell_id::NamespacedIdGenerator::new(*node.as_raw());
            let item = def.graphs[0]
                .data
                .nodes
                .iter_mut()
                .find(|n| n.id == node)
                .unwrap();
            item.pins = signature
                .iter()
                .map(|pin| generator.derive(format!("pin/{}", pin.id)))
                .collect();
            item.dynamic_pins = signature;
        }
        nodes.push((node, entry));
    }
    connect(&mut def, graph, beginid, "then", nodes[0].0, "exec");
    if large {
        let input = cell_blueprint_function::derive_port_id(
            library.namespace,
            "gzip",
            cell_blueprint_function::CallablePortRole::Input,
            "input",
        )
        .unwrap();
        connect(
            &mut def,
            graph,
            beginid,
            &large_port.to_string(),
            nodes[0].0,
            &input.to_string(),
        );
    }
    for window in nodes.windows(2) {
        connect(
            &mut def,
            graph,
            window[0].0,
            "completed",
            window[1].0,
            "exec",
        );
        let from = cell_blueprint_function::derive_port_id(
            library.namespace,
            &window[0].1.reference.identity.function_id,
            cell_blueprint_function::CallablePortRole::Output,
            "output",
        )
        .unwrap();
        let to = cell_blueprint_function::derive_port_id(
            library.namespace,
            &window[1].1.reference.identity.function_id,
            cell_blueprint_function::CallablePortRole::Input,
            "input",
        )
        .unwrap();
        connect(
            &mut def,
            graph,
            window[0].0,
            &from.to_string(),
            window[1].0,
            &to.to_string(),
        );
    }
    let print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
    let printid = print.id;
    def.graphs[0].data.nodes.push(print);
    connect(
        &mut def,
        graph,
        nodes.last().unwrap().0,
        "completed",
        printid,
        "exec",
    );
    let text = cell_blueprint_function::derive_port_id(
        library.namespace,
        "to_utf8",
        cell_blueprint_function::CallablePortRole::Output,
        "text",
    )
    .unwrap();
    connect(
        &mut def,
        graph,
        nodes.last().unwrap().0,
        &text.to_string(),
        printid,
        "value",
    );
    if capture {
        let target = nodes
            .iter()
            .find(|(_, entry)| entry.reference.identity.function_id == "gunzip")
            .unwrap()
            .0;
        let mut previous = target;
        for key in ["code", "message", "field"] {
            let print = NodeData::new(ids.generate(), NodeTemplate::PrintString);
            let print_id = print.id;
            def.graphs[0].data.nodes.push(print);
            connect(
                &mut def,
                graph,
                previous,
                if previous == target { "failed" } else { "then" },
                print_id,
                "exec",
            );
            connect(
                &mut def,
                graph,
                target,
                &library_error_port_id(key).unwrap().to_string(),
                print_id,
                "value",
            );
            previous = print_id;
        }
    }
    let capture_idle = if capture || fifo_idle {
        let idle = NodeData::new(ids.generate(), NodeTemplate::BeginPlay);
        let idle_node = idle.id;
        let idle_event = ids.generate();
        let idle_handler = ids.generate();
        def.graphs[0].data.nodes.push(idle);
        def.events.push(EventDeclaration {
            id: idle_event,
            name: "capture idle".into(),
            parameters: vec![],
            host_event: None,
            entry: Some(idle_node),
        });
        def.handlers.push(EventHandlerDeclaration {
            id: idle_handler,
            event: idle_event,
            graph,
            entry: idle_node,
            target: None,
            host_event: "m6a.idle".into(),
        });
        Some(EntryKey::Handler(idle_handler))
    } else {
        None
    };
    let sourcekey = DefinitionSourceKey {
        definition: def.id,
        resource: FrozenResourceRef {
            project,
            resource: asset,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [6; 32],
            },
        },
    };
    let program = blueprint_compiler::program_compiler::compile_definition(
        blueprint_compiler::program_compiler::CompileDefinitionInput {
            owner: SourceOwner {
                project,
                resource: asset,
                definition: def.id,
            },
            source: sourcekey,
            definition: &def,
            required_bindings: &BTreeMap::new(),
            host_specs: &builtin_operation_specs(),
            library_catalog: &catalog,
            imports: &BTreeMap::new(),
            module: if large {
                blueprint_compiler::CompileModuleKind::Utility
            } else {
                blueprint_compiler::CompileModuleKind::Blueprint { main_graph: graph }
            },
        },
    )
    .unwrap();
    let mut host = Host {
        tasks: crate::application_runtime_host::fixture::task_host(Arc::new(
            PreparedFunctionLibraries { implementations },
        )),
        calls: 0,
        messages: vec![],
    };
    host.tasks.synchronize_gate(RunState::Running);
    let mut session = RunSession::new(limits, Default::default()).unwrap();
    session.freeze_resources(vec![sourcekey.resource]).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    let key = EntryKey::Handler(handler);
    let args = if large {
        let mut noise = vec![0u8; 1024 * 1024];
        let mut state = 0x7abcd091u32;
        for byte in &mut noise {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *byte = state as u8;
        }
        let lease = session.bytes_input(owner, &noise).unwrap();
        [(large_port, Value::Bytes(lease))].into()
    } else {
        Default::default()
    };
    session.start(instance, key, args).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    assert!(
        host.tasks.backend.is_none(),
        "begin must not instantiate backend before actual suspended ticket exists"
    );
    Rig {
        session,
        host,
        instance,
        key,
        grant,
        capture_idle,
    }
}
fn advance(rig: &mut Rig) {
    rig.host.tasks.synchronize_gate(rig.session.observe().state);
    rig.host.tasks.drain(&mut rig.session).unwrap();
    rig.session.tick(Duration::ZERO, &mut rig.host).unwrap();
}
fn until(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(25);
    while !f() {
        assert!(Instant::now() < end, "real guest timeout");
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn final_buffer_package_frontend_compiles_and_real_native_gzip_roundtrip_runs() {
    let mut r = fixture(Default::default(), false);
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    assert_eq!(r.host.messages, vec![TEXT]);
    assert_eq!(r.host.calls, 4);
    assert!(r.session.observe().diagnostics.is_empty());
    assert_eq!(r.session.bytes_observation().staging_bytes, 0);
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
    r.session.stop(&mut r.host);
    assert_eq!(r.session.bytes_observation().resident_bytes, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn paused_buffer_intent_does_not_start_then_real_terminal_admits_without_tick() {
    let mut r = fixture(Default::default(), false);
    let before = r.session.bytes_observation();
    r.session.pause().unwrap();
    for _ in 0..3 {
        advance(&mut r);
    }
    assert!(r.host.tasks.backend.is_none());
    assert_eq!(r.session.bytes_observation(), before);
    r.session.resume().unwrap();
    r.host.tasks.synchronize_gate(RunState::Running);
    r.host.tasks.drain(&mut r.session).unwrap();
    r.session.pause().unwrap();
    let time = r.session.observe().active_time;
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0
    });
    assert_eq!(r.host.calls, 1);
    assert_eq!(r.session.observe().ready_items, 1);
    assert_eq!(r.session.observe().active_time, time);
    assert!(r.host.messages.is_empty());
    r.session.resume().unwrap();
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    assert_eq!(r.host.messages, vec![TEXT]);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn native_buffer_bad_gzip_and_revoked_start_finish_original_ticket() {
    let mut r = fixture(Default::default(), true);
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    assert!(r.host.messages.is_empty());
    let observation = r.session.observe();
    let error = observation
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Business);
    assert_eq!(error.code, "org.cell.buffer.codec");
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
    let mut r = fixture(Default::default(), false);
    r.grant.revoke();
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    assert!(r.host.tasks.backend.is_none());
    assert_eq!(
        r.session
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
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn native_buffer_guest_credit_refusal_never_executes_or_leaves_suspended_ticket() {
    let mut r = fixture(
        RunLimits {
            live_bytes: 8 * 1024 * 1024,
            ..Default::default()
        },
        false,
    );
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    assert!(r.host.tasks.backend.is_none());
    assert_eq!(
        r.session
            .observe()
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap()
            .kind,
        LibraryCallErrorKind::Budget
    );
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
    assert_eq!(r.session.bytes_observation().staging_bytes, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn native_buffer_queue_backpressure_keeps_same_permit_and_grant_revocation_discards_it() {
    let mut r = fixture(
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        false,
    );
    r.session
        .start(r.instance, r.key, Default::default())
        .unwrap();
    until(|| {
        r.host.tasks.drain(&mut r.session).unwrap();
        r.host
            .tasks
            .pending
            .values()
            .any(|p| p.buffer.as_ref().is_some_and(|b| b.is_frozen()))
    });
    assert_eq!(r.host.calls, 1);
    let stats = r.session.bytes_observation();
    for _ in 0..3 {
        r.host.tasks.drain(&mut r.session).unwrap();
        assert_eq!(r.session.bytes_observation(), stats);
    }
    r.grant.revoke();
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    assert!(r.host.messages.is_empty());
    assert_eq!(r.host.calls, 1);
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
    assert_eq!(r.session.bytes_observation().staging_bytes, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn native_buffer_running_owner_retirement_preserves_credits_until_actual_exit() {
    let mut r = fixture(Default::default(), false);
    r.host.tasks.drain(&mut r.session).unwrap();
    assert!(r.session.bytes_observation().copy_bytes >= 32 * 1024 * 1024);
    r.session
        .close_owner(r.instance.owner, &mut r.host)
        .unwrap();
    until(|| {
        r.host.tasks.drain(&mut r.session).unwrap();
        r.session.bytes_observation().copy_bytes == 0
    });
    assert!(r.host.messages.is_empty());
    assert_eq!(r.host.tasks.len(), 0);
    assert_eq!(r.session.bytes_observation().resident_bytes, 0);
    assert_eq!(r.session.bytes_observation().pins, 0);
    assert!(r.session.take_completed().is_empty());
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn native_buffer_running_grant_revoke_prefers_permission_after_real_exit() {
    let mut r = fixture_mode(Default::default(), false, true);
    r.host.tasks.drain(&mut r.session).unwrap();
    until(|| {
        r.host
            .tasks
            .pending
            .values()
            .any(|p| p.buffer.as_ref().is_some_and(|work| work.is_running()))
    });
    r.grant.revoke();
    until(|| {
        advance(&mut r);
        r.host.tasks.len() == 0 && r.session.observe().tasks == 0
    });
    let observation = r.session.observe();
    let error = observation
        .diagnostics
        .last()
        .unwrap()
        .library_error
        .as_ref()
        .unwrap();
    assert_eq!(error.kind, LibraryCallErrorKind::Permission);
    assert_eq!(error.code, "cell.wasm.execution_grant");
    assert!(r.host.messages.is_empty());
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
    assert_eq!(r.session.bytes_observation().pins, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn native_buffer_fifo_retry_uses_original_candidate_then_delivers_once() {
    let mut r = fixture_package(
        package(),
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        false,
        false,
        false,
        true,
    );
    // Fill the ready FIFO without competing for another 32 MiB guest lease.
    // Both complete buffer chains still execute below, within the original budget.
    r.session
        .start(r.instance, r.capture_idle.unwrap(), Default::default())
        .unwrap();
    until(|| {
        r.host.tasks.drain(&mut r.session).unwrap();
        r.host
            .tasks
            .pending
            .values()
            .any(|p| p.buffer.as_ref().is_some_and(|work| work.is_frozen()))
    });
    assert_eq!(r.host.calls, 1);
    assert_eq!(r.session.observe().ready_items, 1);
    let original_ticket = *r.host.tasks.pending.keys().next().unwrap();
    let first_stats = r.session.bytes_observation();
    for _ in 0..3 {
        r.host.tasks.drain(&mut r.session).unwrap();
        assert_eq!(r.session.bytes_observation(), first_stats);
        assert_eq!(r.host.calls, 1);
        assert!(
            r.host.tasks.pending[&original_ticket]
                .buffer
                .as_ref()
                .unwrap()
                .is_frozen()
        );
    }
    let mut second_started = false;
    until(|| {
        advance(&mut r);
        if r.host.tasks.len() != 0 || r.session.observe().tasks != 0 {
            return false;
        }
        if !second_started {
            assert_eq!(r.host.messages, vec![TEXT], "{:?}", r.session.observe());
            assert_eq!(
                r.host.calls, 4,
                "original frozen candidate must execute once"
            );
            r.session
                .start(r.instance, r.key, Default::default())
                .unwrap();
            second_started = true;
            return false;
        }
        true
    });
    let terminal = r.session.observe();
    assert!(
        terminal.diagnostics.is_empty() && terminal.faulted_instances == 0,
        "FIFO retry ended with a failed invocation: observation={terminal:?}, calls={}, messages={:?}, pending={}, bytes={:?}",
        r.host.calls,
        r.host.messages,
        r.host.tasks.len(),
        r.session.bytes_observation(),
    );
    assert_eq!(r.host.messages, vec![TEXT, TEXT]);
    assert_eq!(r.host.calls, 8);
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
    assert_eq!(r.session.bytes_observation().staging_bytes, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires final built CELL_M3D_BUFFER_PACKAGE artifact"]
fn buffer_failure_with_insufficient_current_live_budget_returns_fatal_stop_not_retry() {
    let mut r = fixture(Default::default(), false);
    let ticket = *r.host.tasks.pending.keys().next().unwrap();
    // Find the actual remaining Run budget, including immutable plan/VM/store
    // control. Probe guards drop before retry, and hold a real allocation under
    // the final guard to reproduce memory pressure without running the guest.
    let mut low = 0usize;
    let mut high = r.session.limits().live_bytes;
    while low < high {
        let candidate = low + (high - low + 1) / 2;
        match r.session.reserve_bytes_copy(r.instance.owner, candidate) {
            Ok(guard) => {
                drop(guard);
                low = candidate;
            }
            Err(_) => high = candidate - 1,
        }
    }
    assert!(low > 1024);
    let size = low - 128;
    let guard = r
        .session
        .reserve_bytes_copy(r.instance.owner, size)
        .unwrap();
    let data = vec![0u8; size];
    r.grant.revoke();
    let error = r.host.tasks.drain(&mut r.session).expect_err(
        "payload fits absolute limits but not current remaining live; only FIFO full may retry",
    );
    assert!(error.contains("buffer task failure admission failed"));
    assert!(r.host.tasks.backend.is_none());
    assert_eq!(r.host.tasks.len(), 0);
    // The production ApplicationRun controller responds to this fatal return by
    // stopping the original Run, rather than pretending the ticket completed.
    r.session.stop(&mut r.host);
    assert_eq!(r.session.observe().tasks, 0);
    assert_eq!(r.session.observe().ready_items, 0);
    assert_eq!(
        r.session
            .complete_library_task(
                ticket,
                Err(failure(
                    LibraryCallErrorKind::Permission,
                    "execution_grant",
                    "revoked"
                ))
            )
            .unwrap_err()
            .kind,
        RuntimeErrorKind::InvalidHandle
    );
    drop(data);
    drop(guard);
    assert_eq!(r.session.bytes_observation().copy_bytes, 0);
}

// Same immutable package and original author compiler/permit path on both hosts.
pub(super) fn m6a_fixture_from_bytes(bytes: &[u8]) -> Rig {
    fixture_package(
        package::read_zip(bytes).unwrap(),
        Default::default(),
        true,
        false,
        true,
        false,
    )
}
pub(super) fn m6a_pump(rig: &mut Rig) -> bool {
    advance(rig);
    rig.host.tasks.len() == 0 && rig.session.observe().tasks == 0
}
pub(super) fn m6a_assert_captured(rig: &mut Rig) {
    assert!(
        rig.session.observe().diagnostics.is_empty(),
        "{:?}",
        rig.session.observe().diagnostics
    );
    assert_eq!(
        rig.host.calls, 2,
        "from_utf8 then real failing gunzip; no to_utf8 success fallback"
    );
    assert_eq!(rig.host.messages.len(), 3);
    assert_eq!(rig.host.messages[0], "org.cell.buffer.codec");
    assert!(!rig.host.messages[1].is_empty());
    assert_eq!(rig.host.messages[2], "");
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
    let before = rig.host.messages.clone();
    assert!(m6a_pump(rig));
    assert_eq!(rig.host.messages, before);
}
pub(super) fn m6a_success_credit_fixture(bytes: &[u8]) -> Rig {
    fixture_package(
        package::read_zip(bytes).unwrap(),
        RunLimits {
            ready_items: 1,
            ..Default::default()
        },
        false,
        false,
        true,
        false,
    )
}
pub(super) fn m6a_stage_success(rig: &mut Rig) -> bool {
    if let Some(idle) = rig.capture_idle {
        let at_gunzip = rig
            .host
            .tasks
            .pending
            .values()
            .any(|pending| pending.binding.reference().identity.function_id == "gunzip");
        if !at_gunzip {
            advance(rig);
            return false;
        }
        rig.session
            .start(rig.instance, idle, Default::default())
            .unwrap();
        rig.capture_idle = None;
    }
    rig.host.tasks.drain(&mut rig.session).unwrap();
    rig.host.tasks.pending.values().any(|pending| {
        pending.binding.reference().identity.function_id == "gunzip"
            && pending.buffer.as_ref().is_some_and(|work| work.is_frozen())
    })
}
pub(super) fn m6a_assert_staged_credit(rig: &mut Rig) {
    let ticket = *rig.host.tasks.pending.keys().next().unwrap();
    let stats = rig.session.bytes_observation();
    assert!(
        stats.copy_bytes > 0 && stats.staging_bytes > 0,
        "original sealed buffer output and permit remain charged until FIFO admission: {stats:?}"
    );
    assert!(rig.host.messages.is_empty());
    for _ in 0..3 {
        rig.host.tasks.drain(&mut rig.session).unwrap();
        assert_eq!(rig.session.bytes_observation(), stats);
        assert_eq!(
            rig.host.tasks.pending.keys().copied().collect::<Vec<_>>(),
            vec![ticket]
        );
        assert_eq!(rig.host.calls, 3);
    }
}
pub(super) fn m6a_assert_success_credit_returned(rig: &Rig) {
    assert!(
        rig.session.observe().diagnostics.is_empty(),
        "{:?}",
        rig.session.observe().diagnostics
    );
    assert_eq!(rig.host.messages, [TEXT]);
    assert_eq!(rig.host.calls, 4);
    assert_eq!(rig.session.bytes_observation().copy_bytes, 0);
    assert_eq!(rig.session.bytes_observation().staging_bytes, 0);
    assert_eq!(rig.host.tasks.retained, 0);
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires frozen CELL_M3D_BUFFER_PACKAGE artifact"]
fn m6a_real_app_buffer_business_capture_uses_original_permit() {
    let bytes = std::fs::read(std::env::var("CELL_M3D_BUFFER_PACKAGE").unwrap()).unwrap();
    let mut rig = m6a_fixture_from_bytes(&bytes);
    until(|| m6a_pump(&mut rig));
    m6a_assert_captured(&mut rig);
    let mut rig = m6a_success_credit_fixture(&bytes);
    until(|| m6a_stage_success(&mut rig));
    m6a_assert_staged_credit(&mut rig);
    until(|| m6a_pump(&mut rig));
    m6a_assert_success_credit_returned(&rig);
}
