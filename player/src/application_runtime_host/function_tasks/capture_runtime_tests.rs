//! Real sealed Rust pair guest through the App platform backend and RunSession.
//! Shared by Native and the explicit actual-browser test (no Promise doubles).
#[cfg(not(target_arch = "wasm32"))]
use super::tests::scalar_fixture_guard;
use super::*;
use crate::functions::PreparedFunctionImplementation;
use blueprint_compiler::{LibraryErrorMode, PortId, library_error_port_id};
use cell_blueprint_function::{CallableIdentity, ExactCallableRef};
use cell_blueprint_function_wasm::package;
use cell_id::{IdGenerator, SequenceIdGenerator};
use cell_runtime::{HostDispatcher, OwnerKind};
use std::time::Duration;

pub(super) struct Host {
    pub(super) tasks: FunctionTaskHost,
    calls: usize,
}
impl HostDispatcher for Host {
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
    pub(super) session: RunSession,
    pub(super) host: Host,
    pub(super) grant: FunctionExecutionGrant,
    ports: [PortId; 3],
}
pub(super) fn fixture(value: i64, mode: LibraryErrorMode) -> Rig {
    let package = package::read_zip(include_bytes!(
        "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
    ))
    .unwrap();
    assert_eq!(
        package.digest(),
        "sha256:dd83971ba6a1ac204b576df1caa3558e29fe8bbe7ab9193d588a8812fcb60fbd"
    );
    let module = Arc::new(package.modules().values().next().unwrap().clone());
    let library = Arc::new(package.library().clone());
    let entry = module
        .section()
        .entries
        .iter()
        .find(|e| e.function_id == "pair")
        .unwrap();
    let reference = ExactCallableRef {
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
    };
    let package_source = blueprint_compiler::LibraryPackageSource {
        project: cell_id::CellId::from_bytes([1; 16]).unwrap(),
        asset: cell_id::CellId::from_bytes([2; 16]).unwrap(),
        revision: cell_id::CellId::from_bytes([3; 16]).unwrap(),
    };
    let binding = Arc::new(
        CompiledLibraryCall::new(
            reference.clone(),
            &library,
            &reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap()
        .with_error_mode(mode)
        .unwrap()
        .with_package_source(Some(package_source))
        .unwrap(),
    );
    let grant = FunctionExecutionGrant::approved();
    let libraries = Arc::new(PreparedFunctionLibraries {
        implementations: vec![PreparedFunctionImplementation {
            entry: blueprint_compiler::LibraryCatalogEntry {
                library,
                reference,
                package_source: Some(package_source),
            },
            module,
            grant: grant.clone(),
        }],
    });
    let mut host = Host {
        tasks: crate::application_runtime_host::fixture::task_host(libraries),
        calls: 0,
    };
    host.tasks.synchronize_gate(RunState::Running);
    let mut ids = SequenceIdGenerator::new(8_600_000);
    let source = SourceOwner {
        project: ids.next_raw(),
        resource: ids.next_raw(),
        definition: ids.generate(),
    };
    let mut program = CompiledProgram::new(source);
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "call",
        NodeKind::LibraryTask {
            call: binding.clone(),
        },
    ));
    graph.add_node(Node::new(
        "input",
        NodeKind::Const {
            value: Value::Int(value),
        },
    ));
    let input = binding
        .inputs()
        .iter()
        .find(|(_, p)| p.key == "value")
        .unwrap()
        .0;
    graph
        .connect("input", "out", "call", &input.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "call").unwrap();
    let ports = [ids.generate::<PortId>(), ids.generate(), ids.generate()];
    let outputs: BTreeMap<_, _> = ports
        .iter()
        .map(|id| (id.to_string(), ValueType::Str))
        .collect();
    graph.add_node(Node::new(
        "success",
        NodeKind::Return {
            outputs: outputs.clone(),
        },
    ));
    for (index, text) in ["success", "", ""].into_iter().enumerate() {
        let node = format!("success_{index}");
        graph.add_node(Node::new(
            &node,
            NodeKind::Const {
                value: Value::Str(text.into()),
            },
        ));
        graph
            .connect(&node, "out", "success", &ports[index].to_string())
            .unwrap();
    }
    graph
        .connect_execution("call", "completed", "success")
        .unwrap();
    if mode == LibraryErrorMode::CaptureBusiness {
        graph.add_node(Node::new("failure", NodeKind::Return { outputs }));
        for (key, output) in ["code", "message", "field"].into_iter().zip(ports) {
            graph
                .connect(
                    "call",
                    &library_error_port_id(key).unwrap().to_string(),
                    "failure",
                    &output.to_string(),
                )
                .unwrap();
        }
        graph
            .connect_execution("call", "failed", "failure")
            .unwrap();
    }
    let graph_id = ids.generate();
    let key = EntryKey::Task(ids.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        key,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: ports
                .iter()
                .enumerate()
                .map(|(i, id)| EntryPort {
                    id: *id,
                    name: format!("out{i}"),
                    ty: ValueType::Str,
                })
                .collect(),
        },
    );
    program.required_library_calls.push(binding);
    let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
    let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
    let instance = session
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session.start(instance, key, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.calls, 1);
    Rig {
        session,
        host,
        grant,
        ports,
    }
}
impl Rig {
    pub(super) fn pump(&mut self) -> bool {
        self.host.tasks.drain(&mut self.session).unwrap();
        self.session.tick(Duration::ZERO, &mut self.host).unwrap();
        self.host.tasks.len() == 0 && self.session.observe().tasks == 0
    }
    pub(super) fn assert_captured(&mut self, success: bool) {
        assert!(
            self.session.observe().diagnostics.is_empty(),
            "{:?}",
            self.session.observe().diagnostics
        );
        let complete = self.session.take_completed();
        assert_eq!(complete.len(), 1);
        let expected = if success {
            ["success", "", ""]
        } else {
            [
                "org.cell.probe.integer_overflow",
                "两倍结果超出 i64 范围",
                "value",
            ]
        };
        for (id, text) in self.ports.iter().zip(expected) {
            assert_eq!(complete[0].values[id], Value::Str(text.into()));
        }
        assert_eq!(self.host.calls, 1);
        assert_eq!(self.host.tasks.retained, 0);
        assert!(self.pump());
        assert!(
            self.session.take_completed().is_empty(),
            "no duplicate continuation"
        );
    }
    pub(super) fn assert_fault(&mut self, kind: LibraryCallErrorKind) {
        assert!(self.session.take_completed().is_empty());
        let observation = self.session.observe();
        let error = observation
            .diagnostics
            .last()
            .unwrap()
            .library_error
            .as_ref()
            .unwrap();
        assert_eq!(error.kind, kind);
        assert_eq!(self.host.calls, 1);
        assert_eq!(self.host.tasks.retained, 0);
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn finish(rig: &mut Rig) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !rig.pump() {
        assert!(
            std::time::Instant::now() < deadline,
            "real App guest timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn m6a_real_app_task_capture_and_propagate_use_original_receipt() {
    let _ledger = scalar_fixture_guard();
    for value in [7, i64::MAX] {
        let mut rig = fixture(value, LibraryErrorMode::CaptureBusiness);
        finish(&mut rig);
        rig.assert_captured(value == 7);
    }
    let mut rig = fixture(i64::MAX, LibraryErrorMode::Propagate);
    finish(&mut rig);
    rig.assert_fault(LibraryCallErrorKind::Business);
}
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn m6a_real_app_capture_does_not_catch_revoked_execution_permission() {
    let _ledger = scalar_fixture_guard();
    let mut rig = fixture(i64::MAX, LibraryErrorMode::CaptureBusiness);
    rig.grant.revoke();
    finish(&mut rig);
    rig.assert_fault(LibraryCallErrorKind::Permission);
}
