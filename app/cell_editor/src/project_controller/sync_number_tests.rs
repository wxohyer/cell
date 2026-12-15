//! Official Project import/Command/save/reopen and actual synchronous App execution.
use super::*;
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_blueprint_function_wasm::{
    ModuleEntry, ModuleSection, package::PackageFile, section::SYNC_NUMBER_PROFILE,
};
fn archive() -> Vec<u8> {
    let mut library: cell_blueprint_function::LibrarySpec = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.id = "org.cell.qa.sync_number".into();
    library.name = "同步 Number 验收".into();
    library.functions[0].id = "affine".into();
    library.functions[0].name = "同步仿射数值".into();
    library.functions[0].inputs.truncate(1);
    let digest = cell_blueprint_function::contract_digest(&library, "affine").unwrap();
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: SYNC_NUMBER_PROFILE.into(),
        library,
        entries: vec![ModuleEntry {
            function_id: "affine".into(),
            contract_version: "1.0.0".into(),
            contract_digest: digest,
            entry_key: 0,
        }],
    };
    let program =
        cell_blueprint_function::blueprint_sync_number!(|value| value * 2.0 + 1.0).unwrap();
    let module = cell_blueprint_function_wasm::sync_guest::generate(&section, &program).unwrap();
    let package = cell_blueprint_function_wasm::pack::pack_library(
        vec![PackageFile::new("code/number.wasm", module.bytes().clone())],
        PackageFile::new("license.txt", b"Cell sync Number QA example\n".to_vec()),
        vec![],
    )
    .unwrap();
    cell_blueprint_function_wasm::package::write_zip(&package).unwrap()
}
pub(super) fn pin(
    controller: &ProjectController,
    node: NodeId,
    key: &str,
) -> blueprint_editor::BlueprintPinId {
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(node)
        .unwrap();
    (0..node.pin_count())
        .find(|index| node.pin(*index).is_some_and(|pin| pin.id.as_ref() == key))
        .and_then(|index| node.pin_id(index))
        .unwrap()
}
fn build() -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    blueprint_editor::LibraryCatalogEntry,
) {
    build_from_archive(archive())
}
pub(super) fn build_from_archive(
    archive: Vec<u8>,
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    blueprint_editor::LibraryCatalogEntry,
) {
    build_from_archive_in_fixture(archive, fixture())
}
pub(super) fn import_sync_number(
    controller: &mut ProjectController,
    archive: Vec<u8>,
) -> blueprint_editor::LibraryCatalogEntry {
    let project = controller.current_project_id().unwrap();
    let (_, revision, _) = controller.application_run_source().unwrap();
    let result = controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            destination: ProjectEntryRef::Project { id: project },
            revision,
            name: "SyncNumber.cellfn".into(),
            bytes: archive,
        },
    );
    assert!(result.error_code.is_none(), "{result:?}");
    settle(controller);
    let (_, revision, _) = controller.application_run_source().unwrap();
    let catalog = pollster::block_on(
        crate::function_library_catalog::read_project_function_catalog(
            controller.session.as_ref().unwrap().as_ref(),
            project,
            revision,
            Default::default(),
        ),
    )
    .unwrap();
    catalog[0].entries[0].clone()
}

/// Reuse the same formal import/author/save recipe with a real owning asset.
pub(super) fn build_from_archive_in_fixture(
    archive: Vec<u8>,
    fixture: (tempfile::TempDir, ProjectController, AssetId),
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    blueprint_editor::LibraryCatalogEntry,
) {
    let (temp, mut controller, asset) = fixture;
    let entry = import_sync_number(&mut controller, archive);
    let before = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    edit(
        &mut controller,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: math::Vec2::new(260.0, 180.0),
        },
    );
    let call = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .id;
    let input = derive_port_id(
        entry.library.namespace,
        &entry.reference.identity.function_id,
        CallablePortRole::Input,
        &entry
            .library
            .functions
            .iter()
            .find(|spec| spec.id == entry.reference.identity.function_id)
            .unwrap()
            .inputs[0]
            .key,
    )
    .unwrap();
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node: call,
            name: "blueprint.library_input".into(),
            value: SemanticValue::Object(BTreeMap::from([
                (
                    "library.field".parse().unwrap(),
                    SemanticValue::Text(input.to_string()),
                ),
                ("library.value".parse().unwrap(), SemanticValue::Number(3.0)),
            ])),
        },
    );
    let node = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(call)
        .unwrap();
    assert_eq!(
        node.pin_count(),
        2,
        "Pure sync Function has one data input/output and no execution pins"
    );
    let output = derive_port_id(
        entry.library.namespace,
        &entry.reference.identity.function_id,
        CallablePortRole::Output,
        &entry
            .library
            .functions
            .iter()
            .find(|spec| spec.id == entry.reference.identity.function_id)
            .unwrap()
            .outputs[0]
            .key,
    )
    .unwrap();
    let output_pin = node
        .dynamic_pins
        .iter()
        .position(|pin| pin.port == Some(output))
        .and_then(|index| node.pin_id(index))
        .unwrap();
    let start = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    for (from, from_pin, to, to_pin) in [
        (
            start,
            pin(&controller, start, "then"),
            print,
            pin(&controller, print, "exec"),
        ),
        (call, output_pin, print, pin(&controller, print, "value")),
    ] {
        edit(
            &mut controller,
            BlueprintEditKind::Connect {
                from_node: from,
                from_pin,
                to_node: to,
                to_pin,
            },
        );
    }
    // Set the actual project main using the original durable command after publication.
    let outcome = controller.save_project();
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    settle(&mut controller);
    let graph = controller.blueprint_snapshot().unwrap().graph;
    let outcome = controller.set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
        source_id: PROJECT_BROWSER_SOURCE_ID.into(),
        entry_key: eui_project::entry_key(&ProjectEntryRef::Asset { id: asset }),
    }]);
    // The project-level entrypoint command retires embedded view selections.
    // Drain its receipt before requesting the original graph on the new baseline.
    let outcomes = crate::project_controller::tests::drain_scene_tasks(&mut controller, outcome);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(controller.active_document().unwrap().0, asset);
    controller.select_blueprint_graph_target(graph);
    if let Some(refresh) = controller.start_blueprint_refresh() {
        assert!(refresh.error_code.is_none(), "{refresh:?}");
    }
    settle(&mut controller);
    assert_eq!(controller.blueprint_snapshot().unwrap().graph, graph);
    let outcome = controller.save_project();
    assert!(outcome.error_code.is_none());
    settle(&mut controller);
    (temp, controller, asset, entry)
}
pub(super) fn prepared(
    controller: &ProjectController,
    asset: AssetId,
    approved: bool,
) -> Result<Arc<crate::run_compile::PreparedRunInput>, String> {
    let session = controller.session.as_ref().unwrap();
    let (_, revision, _) = controller.application_run_source().unwrap();
    let frozen = pollster::block_on(crate::run_input::resolve_asset(
        session.as_ref(),
        asset,
        revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        Default::default(),
    ))
    .map_err(|e| e.to_string())?;
    let mut prepared =
        crate::run_compile::prepare_run(Arc::new(frozen), &blueprint::builtin_operation_specs())?;
    let mut grants = BTreeMap::new();
    if approved {
        for entry in prepared.library_catalog.iter() {
            if let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
                &entry.reference.implementation
            {
                grants
                    .entry(package_digest.clone())
                    .or_insert_with(crate::frozen_function_input::FunctionExecutionGrant::approved);
            }
        }
    }
    let (tasks, sync) =
        pollster::block_on(crate::frozen_function_input::prepare_functions_with_sync(
            &prepared,
            session.as_ref(),
            &grants,
            Default::default(),
        ))?;
    prepared.function_libraries = Arc::new(tasks);
    prepared.sync_functions = Arc::new(sync);
    Ok(Arc::new(prepared))
}
pub(super) fn execute(input: Arc<crate::run_compile::PreparedRunInput>) -> Vec<String> {
    let ui = crate::runtime_ui_host::RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host =
        crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut run = crate::application_run::ApplicationRun::start(input, &mut host).unwrap();
    for _ in 0..100 {
        host.begin_library_advance();
        run.tick(Duration::ZERO, &mut host).unwrap();
        assert_eq!(
            host.pending_external_library_tasks(),
            0,
            "sync profile cannot submit a Task/Worker"
        );
        if run.observe().tasks == 0 && run.observe().queued_events == 0 {
            break;
        }
    }
    assert!(
        run.observe().diagnostics.is_empty(),
        "{:?}",
        run.observe().diagnostics
    );
    let messages = host
        .take_outputs()
        .into_iter()
        .filter(|output| output.message.channel == blueprint::RuntimeMessageChannel::Console)
        .map(|output| output.message.text)
        .collect();
    run.stop(&mut host);
    messages
}
#[test]
fn formal_sync_number_package_actual_app_and_cold_reopen() {
    let (directory, controller, asset, entry) = build();
    let project = controller.current_project_id().unwrap();
    assert!(
        prepared(&controller, asset, false)
            .err()
            .unwrap()
            .contains("批准")
    );
    let input = prepared(&controller, asset, true).unwrap();
    assert!(input.function_libraries.is_empty());
    assert_eq!(input.sync_functions.implementations.len(), 1);
    assert_eq!(
        input
            .programs
            .values()
            .flat_map(|program| &program.required_library_calls)
            .find(|call| call.is_sync_number_wasm())
            .unwrap()
            .package_source(),
        entry.package_source
    );
    assert_eq!(execute(input), vec!["7"]);
    let saved = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    drop(controller);
    let mut reopened = ProjectController::new();
    let outcome = reopened.open_project(ProjectSelection::NativePath(
        directory
            .path()
            .join("Blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(outcome.error_code.is_none());
    settle(&mut reopened);
    reopened.open_document(project, asset);
    settle(&mut reopened);
    assert_eq!(
        reopened
            .blueprint_snapshot()
            .unwrap()
            .document
            .to_graph_data()
            .unwrap(),
        saved
    );
    assert_eq!(
        prepared(&reopened, asset, true)
            .unwrap()
            .sync_functions
            .implementations[0]
            .entry
            .reference,
        entry.reference
    );
    assert_eq!(
        execute(prepared(&reopened, asset, true).unwrap()),
        vec!["7"]
    );
}
#[test]
fn export_saved_sync_number_qa_project_from_formal_commands() {
    let Some(destination) = std::env::var_os("CELL_SYNC_NUMBER_QA_EXPORT") else {
        return;
    };
    let destination = std::path::PathBuf::from(destination);
    assert!(!destination.exists(), "QA export must use a fresh path");
    let (directory, mut controller, asset, entry) = build();
    let input = prepared(&controller, asset, true).unwrap();
    assert_eq!(execute(input), vec!["7"]);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while controller.has_pending_recovery_for_test() {
        settle(&mut controller);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let session = controller.session.as_ref().unwrap();
    let receipt = serde_json::json!({"schema_id":"cell.sync_number_qa","project":controller.current_project_id(),"asset":asset,"entry":entry.reference,"package_source":entry.package_source,"author":controller.blueprint_snapshot().unwrap().document.to_graph_data().unwrap(),"author_cursor":session.author_cursor().unwrap(),"history":session.history_state().unwrap(),"expected_console":["7"],"runtime_contract":"prepare original package before Run; direct synchronous Number result; zero external HostTasks/Workers","requires_session_execution_approval":true});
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
