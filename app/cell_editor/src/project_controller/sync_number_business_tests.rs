//! D4 actual original SDK package through Project Commands and synchronous App.
use super::sync_number_tests::{build_from_archive, execute, pin, prepared};
use super::*;
use blueprint_editor::library_error_port_id;
use cell_blueprint_function::{sync_number_errors::SyncNumberFallibleProgram, *};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection, package::PackageFile, section::SYNC_NUMBER_ERRORS_PROFILE,
};
const CODE: &str = "org.cell.qa.sync_number.negative";
const MESSAGE: &str = "冻结声明：输入必须为非负数";
pub(super) fn archive() -> Vec<u8> {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.id = "org.cell.qa.sync_number".into();
    library.name = "同步错误验收".into();
    let spec = &mut library.functions[0];
    spec.id = "affine".into();
    spec.name = "同步仿射尝试".into();
    spec.inputs.truncate(1);
    spec.errors = vec![CallableErrorSpec {
        code: CODE.into(),
        name: "负数拒绝".into(),
        description: MESSAGE.into(),
        retryable: false,
    }];
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: SYNC_NUMBER_ERRORS_PROFILE.into(),
        entries: vec![ModuleEntry {
            function_id: "affine".into(),
            contract_version: "1.0.0".into(),
            contract_digest: contract_digest(&library, "affine").unwrap(),
            entry_key: 0,
        }],
        library,
    };
    let program = SyncNumberFallibleProgram::new(
        blueprint_sync_number!(|value| value * 2.0 + 1.0).unwrap(),
        CODE,
    )
    .unwrap();
    let module =
        cell_blueprint_function_wasm::sync_guest::generate_fallible(&section, &program).unwrap();
    let package = cell_blueprint_function_wasm::pack::pack_library(
        vec![PackageFile::new("code/number.wasm", module.bytes().clone())],
        PackageFile::new(
            "license.txt",
            b"Cell explicit sync capture example\n".to_vec(),
        ),
        vec![],
    )
    .unwrap();
    cell_blueprint_function_wasm::package::write_zip(&package).unwrap()
}
fn connect(controller: &mut ProjectController, from: NodeId, key: &str, to: NodeId, input: &str) {
    let from_pin = pin(controller, from, key);
    let to_pin = pin(controller, to, input);
    edit(
        controller,
        BlueprintEditKind::Connect {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        },
    );
}
fn set_input(
    controller: &mut ProjectController,
    call: NodeId,
    entry: &blueprint_editor::LibraryCatalogEntry,
    value: f64,
) {
    let field = derive_port_id(
        entry.library.namespace,
        "affine",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    edit(
        controller,
        BlueprintEditKind::SetProperty {
            node: call,
            name: "blueprint.library_input".into(),
            value: SemanticValue::Object(BTreeMap::from([
                (
                    "library.field".parse().unwrap(),
                    SemanticValue::Text(field.to_string()),
                ),
                (
                    "library.value".parse().unwrap(),
                    SemanticValue::Number(value),
                ),
            ])),
        },
    );
}
fn build() -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    blueprint_editor::LibraryCatalogEntry,
    NodeId,
) {
    let (directory, mut controller, asset, entry) = build_from_archive(archive());
    let snapshot = controller.blueprint_snapshot().unwrap();
    let call = snapshot
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::LibraryCall)
        .unwrap()
        .id;
    let print = snapshot
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
        .unwrap()
        .id;
    let start = snapshot
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let original = snapshot.document.node(call).unwrap();
    let pins = (0..original.pin_count())
        .map(|index| {
            original
                .pin_id(index)
                .expect("every original pin has a stable identity")
        })
        .collect::<Vec<_>>();
    edit(
        &mut controller,
        BlueprintEditKind::SetLibraryErrorMode {
            node: call,
            mode: blueprint_editor::LibraryErrorMode::CaptureBusiness,
        },
    );
    let converted = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(call)
        .unwrap();
    for pin in pins {
        assert!(
            converted.pin_index(pin).is_some(),
            "ordinary data pin identity survives explicit capture"
        );
    }
    assert_eq!(converted.pin_count(), 8);
    let print_exec = pin(&controller, print, "exec");
    edit(
        &mut controller,
        BlueprintEditKind::Disconnect {
            node: print,
            pin: print_exec,
        },
    );
    connect(&mut controller, start, "then", call, "exec");
    connect(&mut controller, call, "then", print, "exec");
    let failed = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    connect(&mut controller, call, "failed", failed, "exec");
    let field = library_error_port_id("code").unwrap();
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(call)
        .unwrap();
    let from_pin = node
        .dynamic_pins
        .iter()
        .position(|pin| pin.port == Some(field))
        .and_then(|index| node.pin_id(index))
        .unwrap();
    let to_pin = pin(&controller, failed, "value");
    edit(
        &mut controller,
        BlueprintEditKind::Connect {
            from_node: call,
            from_pin,
            to_node: failed,
            to_pin,
        },
    );
    (directory, controller, asset, entry, call)
}
#[test]
fn actual_sync_capture_success_business_success_never_waits_and_reopens_frozen_source() {
    fn drain_without_publication(controller: &mut ProjectController, phase: &str) {
        #[cfg(feature = "memory-authoring-test")]
        {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            loop {
                let completion = controller.poll_async_without_publication();
                let consumed_receipt = completion.is_some();
                if let Some(outcome) = completion {
                    assert!(outcome.error_code.is_none(), "{phase}: {outcome:?}");
                }
                let author_task = controller.tasks.is_pending();
                let save_task = controller.session_saves.is_pending();
                let external = controller.external_command_pending;
                let recovery_gate = controller.recovery_pending;
                let author_read = controller.author_read_requested();
                let queued_edit = controller.scene.queued_edit.is_some();
                let recovery = controller.session_recovery.drain_observations_for_test();
                let recovery_pending = recovery.iter().any(|state| {
                    state.task_host_pending
                        || state.pending_through.is_some()
                        || state.observation_catchup_pending
                });
                if !consumed_receipt
                    && !author_task
                    && !save_task
                    && !external
                    && !recovery_gate
                    && !author_read
                    && !queued_edit
                    && !recovery_pending
                {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{phase}: original receipts did not drain: author={author_task} save={save_task} external={external} recovery_gate={recovery_gate} author_read={author_read} queued_edit={queued_edit} consumed={consumed_receipt} recovery={recovery:?}"
                );
                std::thread::yield_now();
            }
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            let _ = phase;
            settle(controller);
        }
    }
    eprintln!(
        "sync_capture_reopen phase=build_start pid={}",
        std::process::id()
    );
    let (directory, mut controller, asset, entry, call) = build();
    let root = directory.path().join("Blueprint.cell");
    let lease: cell_project::ProjectWriteLeaseRecord =
        serde_json::from_slice(&std::fs::read(root.join(".cell/session.lock")).unwrap()).unwrap();
    assert_eq!(lease.process_id, std::process::id());
    assert_eq!(lease.project_id, controller.current_project_id().unwrap());
    eprintln!(
        "sync_capture_reopen phase=built root={} original_lease={lease:?}",
        root.display()
    );
    for (input, expected) in [(3.0, "7"), (-3.0, CODE), (4.0, "9")] {
        set_input(&mut controller, call, &entry, input);
        let author = controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap();
        let session = controller.session.as_ref().unwrap();
        let history = session.history_state().unwrap();
        let cursor = session.author_cursor().unwrap();
        assert_eq!(
            execute(prepared(&controller, asset, true).unwrap()),
            vec![expected]
        );
        eprintln!("sync_capture_reopen phase=executed input={input} expected={expected}");
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .to_graph_data()
                .unwrap(),
            author
        );
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap(),
            history
        );
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .author_cursor()
                .unwrap(),
            cursor
        );
    }
    set_input(&mut controller, call, &entry, -3.0);
    let saved = controller.save_project();
    assert!(saved.error_code.is_none());
    settle(&mut controller);
    let graph = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    let project = controller.current_project_id().unwrap();
    drain_without_publication(&mut controller, "after save");
    let original = std::sync::Arc::downgrade(controller.session.as_ref().unwrap());
    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "explicit close: {closed:?}");
    drain_without_publication(&mut controller, "after close");
    drop(controller);
    assert_eq!(
        original.strong_count(),
        0,
        "cold reopen requires every original session/receipt owner released"
    );
    assert!(
        !root.join(".cell/session.lock").exists(),
        "original lease was not released: {:?}",
        std::fs::read_to_string(root.join(".cell/session.lock"))
    );
    eprintln!(
        "sync_capture_reopen phase=closed original_lease={} strong_count=0 lock_absent=true",
        lease.lease_id
    );
    let mut reopened = ProjectController::new();
    eprintln!("sync_capture_reopen phase=reopen_start project={project}");
    let opened = reopened.open_project(ProjectSelection::NativePath(
        directory
            .path()
            .join("Blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(opened.error_code.is_none());
    settle(&mut reopened);
    eprintln!("sync_capture_reopen phase=reopen_settled project={project}");
    reopened.open_document(project, asset);
    settle(&mut reopened);
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        graph
    );
    let prepared = prepared(&reopened, asset, true).unwrap();
    assert_eq!(
        prepared.sync_functions.implementations[0].entry.reference,
        entry.reference
    );
    assert_eq!(execute(prepared), vec![CODE]);
    eprintln!("sync_capture_reopen phase=cold_execution_complete expected={CODE}");
}
#[test]
fn export_saved_sync_capture_qa_project_from_formal_commands() {
    let Some(destination) = std::env::var_os("CELL_SYNC_CAPTURE_QA_EXPORT") else {
        return;
    };
    let destination = std::path::PathBuf::from(destination);
    assert!(!destination.exists());
    let (directory, mut controller, asset, entry, call) = build();
    set_input(&mut controller, call, &entry, -3.0);
    assert_eq!(
        execute(prepared(&controller, asset, true).unwrap()),
        vec![CODE]
    );
    let saved = controller.save_project();
    assert!(saved.error_code.is_none());
    settle(&mut controller);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while controller.has_pending_recovery_for_test() {
        settle(&mut controller);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let session = controller.session.as_ref().unwrap();
    let receipt = serde_json::json!({"schema_id":"cell.sync_capture_qa","project":controller.current_project_id(),"asset":asset,"entry":entry.reference,"package_source":entry.package_source,"author":controller.blueprint_snapshot().unwrap().document.to_graph_data().unwrap(),"cursor":session.author_cursor().unwrap(),"history":session.history_state().unwrap(),"negative_input":-3,"expected_console":[CODE],"positive_input":3,"expected_positive_console":["7"],"message":MESSAGE,"requires_session_execution_approval":true});
    drop(controller);
    let source = directory.path().join("Blueprint.cell");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while source.join(".cell/session.lock").exists() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    fn copy(source: &std::path::Path, destination: &std::path::Path) {
        std::fs::create_dir_all(destination).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            assert!(!kind.is_symlink());
            if kind.is_dir() {
                copy(&entry.path(), &destination.join(entry.file_name()));
            } else {
                std::fs::copy(entry.path(), destination.join(entry.file_name())).unwrap();
            }
        }
    }
    copy(&source, &destination);
    std::fs::write(
        destination.with_extension("receipt.json"),
        serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
}
