//! M6A: formal author commands and the unchanged real Rust guest through the App.
use super::*;

const MESSAGE: &str = "真实客体拒绝：中文🦀";

fn imported_fixture() -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    Vec<blueprint_editor::LibraryCatalogEntry>,
) {
    import_into(fixture())
}

fn import_into(
    (directory, mut controller, asset): (tempfile::TempDir, ProjectController, AssetId),
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    Vec<blueprint_editor::LibraryCatalogEntry>,
) {
    let project = controller.current_project_id().unwrap();
    let (_, revision, _) = controller.application_run_source().unwrap();
    let result = controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            destination: ProjectEntryRef::Project { id: project },
            revision,
            name: "CaptureProbe.cellfn".into(),
            bytes: include_bytes!(
                "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
            )
            .to_vec(),
        },
    );
    assert!(result.error_code.is_none(), "{result:?}");
    settle(&mut controller);
    let session = controller.session.as_ref().unwrap();
    let (_, revision, _) = controller.application_run_source().unwrap();
    let packages = pollster::block_on(
        crate::function_library_catalog::read_project_function_catalog(
            session.as_ref(),
            project,
            revision,
            OperationContext::default(),
        ),
    )
    .unwrap();
    assert_eq!(packages.len(), 1);
    assert_eq!(
        packages[0].descriptor.package_digest,
        "sha256:dd83971ba6a1ac204b576df1caa3558e29fe8bbe7ab9193d588a8812fcb60fbd"
    );
    (directory, controller, asset, packages[0].entries.clone())
}

fn call(
    controller: &mut ProjectController,
    entry: blueprint_editor::LibraryCatalogEntry,
) -> NodeId {
    let before: Vec<_> = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    edit(
        controller,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(220., 140.),
        },
    );
    controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .id
}
fn connect(
    controller: &mut ProjectController,
    from: NodeId,
    output: &str,
    to: NodeId,
    input: &str,
) {
    let from_pin = static_pin(controller, from, output);
    let to_pin = static_pin(controller, to, input);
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
fn capture(controller: &mut ProjectController, node: NodeId) {
    edit(
        controller,
        BlueprintEditKind::SetLibraryErrorMode {
            node,
            mode: blueprint_editor::LibraryErrorMode::CaptureBusiness,
        },
    );
}
fn begin(controller: &ProjectController) -> NodeId {
    controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| n.template == blueprint_editor::NodeTemplate::BeginPlay)
        .unwrap()
        .id
}
fn set_message(
    controller: &mut ProjectController,
    node: NodeId,
    entry: &blueprint_editor::LibraryCatalogEntry,
) {
    let port = derive_port_id(
        entry.library.namespace,
        "fail",
        CallablePortRole::Input,
        "message",
    )
    .unwrap();
    edit(
        controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_input".into(),
            value: SemanticValue::Object(BTreeMap::from([
                (
                    "library.field".parse().unwrap(),
                    SemanticValue::Text(port.to_string()),
                ),
                (
                    "library.value".parse().unwrap(),
                    SemanticValue::Text(MESSAGE.into()),
                ),
            ])),
        },
    );
}

fn execute(
    controller: &ProjectController,
    asset: AssetId,
) -> (Vec<String>, Vec<blueprint::LibraryCallError>) {
    let before = controller.blueprint_snapshot().unwrap();
    let graph = before.document.to_graph_data().unwrap();
    let revision = before.document_revision;
    let project_revision = before.project_revision;
    let dirty = before.dirty;
    let prepared = prepare_external_program(controller, asset, true).unwrap();
    let ui = crate::runtime_ui_host::RuntimeUiHost::new(
        prepared.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host =
        crate::application_runtime_host::ApplicationRuntimeHost::new(prepared.clone(), ui).unwrap();
    let mut run = crate::application_run::ApplicationRun::start(prepared, &mut host).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        host.drain_library_completions(run.session_mut()).unwrap();
        host.pump(run.session_mut()).unwrap();
        run.tick(Duration::ZERO, &mut host).unwrap();
        let observation = run.observe();
        if observation.tasks == 0
            && observation.queued_events == 0
            && host.pending_library_tasks() == 0
        {
            break;
        }
        assert!(Instant::now() < deadline, "real guest failed to retire");
        std::thread::sleep(Duration::from_millis(1));
    }
    let observation = run.observe();
    assert!(
        observation
            .diagnostics
            .iter()
            .all(|d| d.library_error.is_some()),
        "unexpected non-library runtime fault: {:?}",
        observation.diagnostics
    );
    let errors = observation
        .diagnostics
        .iter()
        .filter_map(|d| d.library_error.as_deref().cloned())
        .collect();
    let messages = host
        .take_outputs()
        .into_iter()
        .filter(|o| o.message.channel == blueprint::RuntimeMessageChannel::Console)
        .map(|o| o.message.text)
        .collect();
    run.stop(&mut host);
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.document.to_graph_data().unwrap(), graph);
    assert_eq!(after.document_revision, revision);
    assert_eq!(after.project_revision, project_revision);
    assert_eq!(
        after.dirty, dirty,
        "runtime must not write confirmed author state"
    );
    (messages, errors)
}

#[test]
fn m6a_actual_app_command_capture_business_prints_complete_error_and_cold_reopens() {
    let (directory, mut controller, asset, catalog) = imported_fixture();
    let project = controller.current_project_id().unwrap();
    let entry = catalog
        .iter()
        .find(|e| e.reference.identity.function_id == "fail")
        .unwrap()
        .clone();
    let node = call(&mut controller, entry.clone());
    set_message(&mut controller, node, &entry);
    capture(&mut controller, node);
    let start = begin(&controller);
    connect(&mut controller, start, "then", node, "exec");
    let mut previous = node;
    for key in ["code", "message", "field"] {
        let print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
        connect(
            &mut controller,
            previous,
            if previous == node { "failed" } else { "then" },
            print,
            "exec",
        );
        let port = blueprint_editor::library_error_port_id(key)
            .unwrap()
            .to_string();
        connect(&mut controller, node, &port, print, "value");
        previous = print;
    }
    let (messages, errors) = execute(&controller, asset);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(messages, ["org.cell.probe.rejected", MESSAGE, "message"]);
    let graph = controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .to_graph_data()
        .unwrap();
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    settle(&mut controller);
    drop(controller);
    let mut reopened = ProjectController::new();
    let opened = reopened.open_project(ProjectSelection::NativePath(
        directory
            .path()
            .join("Blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    ));
    assert!(opened.error_code.is_none(), "{opened:?}");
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
        graph
    );
    assert_eq!(execute(&reopened, asset), (messages, errors));
}

#[test]
fn m6a_actual_app_capture_success_preserves_completed_tuple() {
    let (_directory, mut controller, asset, catalog) = imported_fixture();
    let entry = catalog
        .iter()
        .find(|e| e.reference.identity.function_id == "pair")
        .unwrap()
        .clone();
    let node = call(&mut controller, entry.clone());
    capture(&mut controller, node);
    let input = derive_port_id(
        entry.library.namespace,
        "pair",
        CallablePortRole::Input,
        "value",
    )
    .unwrap();
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                SemanticValue::Integer(7),
            ),
        },
    );
    let start = begin(&controller);
    connect(&mut controller, start, "then", node, "exec");
    let mut previous = node;
    for key in ["original", "doubled"] {
        let print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
        connect(
            &mut controller,
            previous,
            if previous == node {
                "completed"
            } else {
                "then"
            },
            print,
            "exec",
        );
        let output = derive_port_id(
            entry.library.namespace,
            "pair",
            CallablePortRole::Output,
            key,
        )
        .unwrap()
        .to_string();
        connect(&mut controller, node, &output, print, "value");
        previous = print;
    }
    let failed_print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    connect(&mut controller, node, "failed", failed_print, "exec");
    let code = blueprint_editor::library_error_port_id("code")
        .unwrap()
        .to_string();
    connect(&mut controller, node, &code, failed_print, "value");
    let (messages, errors) = execute(&controller, asset);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(messages, ["7", "14"]);
    edit(
        &mut controller,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                SemanticValue::Integer(i64::MAX),
            ),
        },
    );
    let (messages, errors) = execute(&controller, asset);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        messages,
        ["org.cell.probe.integer_overflow"],
        "no success tuple or completed edge on failure"
    );
}

#[test]
fn m6a_actual_app_default_propagate_still_faults_without_printing_success() {
    let (_directory, mut controller, asset, catalog) = imported_fixture();
    let entry = catalog
        .iter()
        .find(|e| e.reference.identity.function_id == "fail")
        .unwrap()
        .clone();
    let node = call(&mut controller, entry.clone());
    set_message(&mut controller, node, &entry);
    let print = create(&mut controller, blueprint_editor::NodeTemplate::PrintString);
    let start = begin(&controller);
    connect(&mut controller, start, "then", node, "exec");
    connect(&mut controller, node, "completed", print, "exec");
    let output = derive_port_id(
        entry.library.namespace,
        "fail",
        CallablePortRole::Output,
        "result",
    )
    .unwrap()
    .to_string();
    connect(&mut controller, node, &output, print, "value");
    let (messages, errors) = execute(&controller, asset);
    assert!(messages.is_empty());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].kind, blueprint::LibraryCallErrorKind::Business);
    assert_eq!(errors[0].code, "org.cell.probe.rejected");
    assert_eq!(errors[0].field.as_deref(), Some("message"));
}

/// The product Bridge uses this exact Desktop ProjectSessionPort preparation
/// path. Both an accepted draft and a cold saved package must resolve the same
/// original source closure before classifying the author's mode as unchanged.
#[cfg(feature = "memory-authoring-test")]
#[test]
fn real_imported_package_same_mode_review_is_empty_before_apply() {
    let (temp, host) = crate::project_controller::tests::session_controller_fixture("Blueprint");
    let (directory, mut controller, asset, entries) =
        import_into(open_blueprint_fixture(temp, host));
    let entry = entries
        .into_iter()
        .find(|entry| entry.reference.identity.function_id == "fail")
        .unwrap();
    assert!(entry.package_source.is_some());
    let node = call(&mut controller, entry.clone());
    set_message(&mut controller, node, &entry);
    capture(&mut controller, node);
    assert_real_imported_mode_review(&controller, asset, node);
    let project = controller.current_project_id().unwrap();
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    settle(&mut controller);
    let source = controller.session.as_ref().unwrap().clone();
    crate::project_controller::tests::retire_controller_for_reopen(controller, source);
    let mut reopened = ProjectController::new();
    let opened = reopened.open_session_project_for_test(
        &directory.path().join("Blueprint.cell"),
        ProjectAccessMode::Writable,
    );
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle(&mut reopened);
    reopened.open_document(project, asset);
    settle(&mut reopened);
    assert!(!reopened.blueprint_snapshot().unwrap().dirty);
    assert_real_imported_mode_review(&reopened, asset, node);
}

#[cfg(feature = "memory-authoring-test")]
fn assert_real_imported_mode_review(controller: &ProjectController, asset: AssetId, node: NodeId) {
    use cell_id::IdGeneratorExt;
    let snapshot = controller.blueprint_snapshot().unwrap().clone();
    let session = controller.session.as_ref().unwrap().clone();
    // The preceding author receipt can settle before its disposable readers
    // release the real Session gate. Retry only this immutable cursor query;
    // the reviewed command below still uses the one captured source/baseline.
    let cursor = pollster::block_on(crate::run_input::read_with_backoff(
        &OperationContext::default(),
        || std::future::ready(session.edit_cursor()),
    ))
    .unwrap_or_else(|error| {
        panic!(
            "capture review cursor admission failed: {error:?}; {}",
            controller.source_busy_observation_for_test()
        )
    });
    let before = session
        .session_author_image(
            controller.current_project_id().unwrap(),
            asset,
            snapshot.project_revision,
            cursor,
            8 * 1024 * 1024,
        )
        .unwrap();
    let prepare = |mode| {
        let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            snapshot.graph,
            &snapshot.document,
            BlueprintEditKind::SetLibraryErrorMode { node, mode },
        )
        .unwrap()
        .unwrap();
        pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: plan.target,
                    operation: plan.operation.parse().unwrap(),
                    arguments: plan.arguments,
                    expected_revision: Some(snapshot.document_revision),
                    dry_run: false,
                },
            },
            "Real imported package mode review".into(),
            snapshot.project_revision,
            cursor,
        ))
        .unwrap()
    };
    let changed = prepare(blueprint_editor::LibraryErrorMode::Propagate);
    assert!(
        changed
            .preview()
            .changes
            .iter()
            .any(|change| matches!(change,
        cell_project::ProjectChange::Semantic { diff, .. } if !diff.changes.is_empty())),
        "a real mode change retains the complete semantic Diff"
    );
    drop(changed); // A cancelled review never changes the author image.
    let reviewed = prepare(blueprint_editor::LibraryErrorMode::CaptureBusiness);
    assert!(
        reviewed.preview().changes.is_empty(),
        "same-mode is no-op, not a dirty/revision prediction: {:?}",
        reviewed.preview().changes
    );
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    // Only the controlled test project applies the verified no-op. The live
    // product's faulty prepare was never applied during investigation.
    let accepted = pollster::block_on(session.apply_prepared_session_edit(reviewed)).unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(accepted.from, cursor);
    assert_eq!(accepted.to, cursor);
    assert_eq!(session.edit_cursor().unwrap(), cursor);
    let after = session
        .session_author_image(
            controller.current_project_id().unwrap(),
            asset,
            snapshot.project_revision,
            cursor,
            8 * 1024 * 1024,
        )
        .unwrap();
    assert_eq!(after.document.revision, before.document.revision);
    assert_eq!(after.document.dirty, before.document.dirty);
    assert_eq!(after.document.bytes, before.document.bytes);
}
