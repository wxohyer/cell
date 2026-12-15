//! Actual Project source + real App/VM, sharing the strict E3 original package.
use super::sync_number_tests::{build_from_archive_in_fixture, pin, prepared};
use super::*;
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_blueprint_function_wasm::sync_execution::{CallMetrics, ReuseMode, Statistics};
#[path = "../../../../blueprint_function_wasm/tests/support/sync_pool_fixture.rs"]
mod e3;

/// UI ownership must become ready before an embedded graph exists. The shared
/// Blueprint fixture waits for a graph snapshot and cannot serve this phase.
fn settle_persistent_ui(
    controller: &mut ProjectController,
    project: db::ProjectId,
    asset: AssetId,
    require_mount: bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
        }
        let ui_ready = controller.current_project_id() == Some(project)
            && controller.active_document() == Some((asset, EditorKind::Ui))
            && controller.ui_snapshot().is_some_and(|snapshot| {
                snapshot.project == project
                    && snapshot.asset == asset
                    && snapshot.document.is_some()
            });
        if !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.has_pending_author_operation()
            && ui_ready
            && (!require_mount || controller.ui_behavior_graph("ui.mount", None).is_some())
        {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "persistent UI fixture did not settle: expected={project:?}/{asset:?} active={:?} pending={} publication={} author={} mount={require_mount} ui={}",
            controller.active_document(),
            controller.has_pending_operation(),
            controller.has_pending_publication(),
            controller.has_pending_author_operation(),
            controller.ui_status(),
        );
        std::thread::yield_now();
    }
}

/// The actual UI root remains a Ready external event source after each empty tick.
/// No extra Owner or scheduler state is fabricated to keep a Blueprint alive.
fn build_persistent_ui_from_archive(
    archive: Vec<u8>,
) -> (
    tempfile::TempDir,
    ProjectController,
    AssetId,
    blueprint_editor::LibraryCatalogEntry,
) {
    build_from_archive_in_fixture(archive, ui_mount_fixture())
}

fn ui_mount_fixture() -> (tempfile::TempDir, ProjectController, AssetId) {
    let (directory, mut controller, _) = fixture();
    let created = controller.create_asset(None, ProjectAssetTemplate::Ui);
    assert!(created.error_code.is_none(), "{created:?}");
    settle(&mut controller);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Ui)
        .unwrap()
        .0;
    let project = controller.current_project_id().unwrap();
    let opened = controller.open_document(project, asset);
    assert!(opened.error_code.is_none(), "{opened:?}");
    settle_persistent_ui(&mut controller, project, asset, false);
    let snapshot = controller.ui_snapshot().unwrap();
    let intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project,
        asset,
        project_revision: snapshot.project_revision,
        root: snapshot.document.as_ref().unwrap().root,
        revision: snapshot.document_revision,
        target: None,
        host_event: "ui.mount".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let ensured = controller.ui_ensure_event_handler(&intent);
    assert!(ensured.error_code.is_none(), "{ensured:?}");
    settle_persistent_ui(&mut controller, project, asset, true);
    let graph = controller.ui_behavior_graph("ui.mount", None).unwrap();
    controller.select_blueprint_graph_target(graph);
    if let Some(refresh) = controller.start_blueprint_refresh() {
        assert!(refresh.error_code.is_none(), "{refresh:?}");
    }
    settle(&mut controller);
    assert_eq!(controller.blueprint_snapshot().unwrap().graph, graph);
    (directory, controller, asset)
}

#[test]
fn ui_package_call_validates_exact_source_and_restores_dependency_with_document() {
    let (directory, mut controller, asset) = ui_mount_fixture();
    let entry = super::sync_number_tests::import_sync_number(
        &mut controller,
        e3::release(e3::Program::Identity).archive,
    );
    let package = entry.package_source.unwrap();
    let pin = blueprint_editor::function_library::package_source_reference(package);
    let snapshot = controller.blueprint_snapshot().unwrap();
    let session = controller.session.as_ref().unwrap().clone();
    let documents = session.document_session().unwrap();
    let current = || documents.current_open_document(asset).unwrap();
    let before = current();
    assert!(!before.working.referenced_assets().contains(&pin));
    let history = controller.document_history_for_test();
    let create = |entry| BlueprintEditKind::CreateLibraryCall {
        entry,
        position: math::Vec2::new(300., 120.),
    };
    let review = |entry| {
        let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            snapshot.graph,
            &snapshot.document,
            create(entry),
        )
        .unwrap()
        .unwrap();
        pollster::block_on(documents.prepare_document_command(
            before.baseline,
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: plan.target,
                    operation: plan.operation.parse().unwrap(),
                    arguments: plan.arguments,
                    expected_revision: Some(snapshot.document_revision),
                    dry_run: false,
                },
            },
        ))
    };
    let mut foreign = entry.clone();
    foreign.package_source.as_mut().unwrap().project = asset.into_raw();
    let error = review(foreign).err().expect("foreign project accepted");
    assert_eq!(error.code(), ProjectSessionErrorCode::InvalidRequest);
    assert!(
        error
            .provider_message()
            .contains("function package source project"),
        "{error:?}"
    );
    let preview = review(entry.clone()).unwrap();
    assert!(
        preview
            .preview()
            .changes
            .iter()
            .any(|change| matches!(change,
        cell_project::ProjectChange::Semantic { diff, .. } if !diff.changes.is_empty()))
    );
    drop(preview);
    assert_eq!(current().baseline, before.baseline);
    assert_eq!(controller.document_history_for_test(), history);

    edit(&mut controller, create(entry));
    let accepted = current();
    assert!(accepted.working.referenced_assets().contains(&pin));
    assert_eq!(
        controller.document_history_for_test().undo_len,
        history.undo_len + 1
    );
    for (action, expected) in [
        (ProjectExplorerAction::Undo, &before),
        (ProjectExplorerAction::Redo, &accepted),
    ] {
        let result = controller.handle(PROJECT_BROWSER_SOURCE_ID, action);
        assert!(result.error_code.is_none(), "{result:?}");
        settle(&mut controller);
        assert_eq!(
            current().working.referenced_assets(),
            expected.working.referenced_assets()
        );
        assert_eq!(current().working.encode(), expected.working.encode());
    }
    let saved = controller.save_project();
    assert!(saved.error_code.is_none(), "{saved:?}");
    settle(&mut controller);
    crate::project_controller::tests::retire_controller_for_reopen(controller, session);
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
    let documents = reopened
        .session
        .as_ref()
        .unwrap()
        .document_session()
        .unwrap();
    let cold = pollster::block_on(documents.open_saved_document(asset)).unwrap();
    assert!(cold.working.referenced_assets().contains(&pin));
    assert_eq!(cold.working.encode(), accepted.working.encode());
}

fn with_input_variable(
    controller: &mut ProjectController,
    entry: &blueprint_editor::LibraryCatalogEntry,
) -> blueprint_editor::VariableId {
    let snapshot = controller.blueprint_snapshot().unwrap();
    let definition = snapshot.author_definition.as_ref().unwrap().id;
    semantic(
        controller,
        "blueprint.definition",
        format!("behavior/{definition}"),
        "behavior.variable_create",
        vec![
            (
                "behavior.name",
                SemanticValue::Text("E4 actual input".into()),
            ),
            ("behavior.type", SemanticValue::Text("number".into())),
        ],
    );
    let variable = controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .variables
        .last()
        .unwrap()
        .id;
    let get = create(controller, blueprint_editor::NodeTemplate::GetVariable);
    let document = controller.blueprint_snapshot().unwrap().asset.into_raw();
    edit(
        controller,
        BlueprintEditKind::SetProperty {
            node: get,
            name: "blueprint.symbol".into(),
            value: SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                document,
                definition,
                "variables",
                variable,
            ))),
        },
    );
    let snapshot = controller.blueprint_snapshot().unwrap();
    let call = snapshot
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::LibraryCall)
        .unwrap()
        .id;
    let spec = entry
        .library
        .functions
        .iter()
        .find(|spec| spec.id == entry.reference.identity.function_id)
        .unwrap();
    let field = derive_port_id(
        entry.library.namespace,
        &spec.id,
        CallablePortRole::Input,
        &spec.inputs[0].key,
    )
    .unwrap();
    let node = snapshot.document.node(call).unwrap();
    let target = node
        .dynamic_pins
        .iter()
        .position(|pin| pin.port == Some(field))
        .and_then(|index| node.pin_id(index))
        .unwrap();
    let from = pin(controller, get, "out");
    edit(
        controller,
        BlueprintEditKind::Connect {
            from_node: get,
            from_pin: from,
            to_node: call,
            to_pin: target,
        },
    );
    let outcome = controller.save_project();
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    settle(controller);
    variable
}
type Authority = (
    cell_project::ProjectAuthorDocument,
    cell_project::ProjectHistoryState,
    Option<cell_project::ProjectEditCursor>,
);
fn authority(controller: &ProjectController) -> Authority {
    let snapshot = controller.blueprint_snapshot().unwrap();
    let session = controller.session.as_ref().unwrap();
    let body = pollster::block_on(crate::run_input::read_with_backoff(
        &OperationContext::default(),
        || {
            session.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: snapshot.project,
                    asset: snapshot.asset,
                    expected_project_revision: snapshot.project_revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                OperationContext::default(),
            )
        },
    ))
    .unwrap();
    (
        body,
        controller.document_history_for_test(),
        session.author_cursor().unwrap(),
    )
}
fn mode(
    controller: &ProjectController,
    asset: AssetId,
    mode: ReuseMode,
) -> Arc<crate::run_compile::PreparedRunInput> {
    let mut input = prepared(controller, asset, true).unwrap();
    let prepared = Arc::get_mut(&mut input).unwrap();
    Arc::make_mut(&mut prepared.sync_functions).reuse_mode = mode;
    input
}
struct Rig {
    run: crate::application_run::ApplicationRun,
    host: crate::application_runtime_host::ApplicationRuntimeHost,
    first: bool,
    advance: crate::library_diagnostics::LibraryAdvanceDriver,
    last_scope: Option<blueprint::InvocationScope>,
}
impl Rig {
    fn new(input: Arc<crate::run_compile::PreparedRunInput>) -> Self {
        let ui = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host =
            crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui)
                .unwrap();
        assert_eq!(input.entry, crate::run_compile::RunEntryKind::Ui);
        assert!(
            matches!(&input.frozen.assets[&input.frozen.root].kind, db::AssetKind::Custom(kind) if kind == "ui")
        );
        let run = crate::application_run::ApplicationRun::start(input, &mut host).unwrap();
        assert_ne!(run.root_owner(), run.application_owner());
        assert_eq!(run.observe().state, cell_runtime::RunState::Running);
        Self {
            run,
            host,
            first: true,
            advance: Default::default(),
            last_scope: None,
        }
    }
    fn tick_frame(&mut self) -> f64 {
        // Reuse D5's actual driver epoch API: one independent original frame,
        // shared absolute 2ms deadline, no per-Function refill.
        self.advance.begin_frame();
        let epoch = self
            .advance
            .work_epoch()
            .expect("live VM work requires an epoch");
        self.host.begin_library_advance_for_epoch(epoch);
        let start = std::time::Instant::now();
        self.run.tick(Duration::ZERO, &mut self.host).unwrap();
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        let after = self.host.library_advance_snapshot_for_test();
        self.host.begin_library_advance_for_epoch(epoch);
        assert_eq!(
            self.host.library_advance_snapshot_for_test(),
            after,
            "same frame must not renew its original budget"
        );
        self.advance.end_frame();
        elapsed
    }
    fn call(
        &mut self,
        variable: blueprint_editor::VariableId,
        input: f64,
    ) -> (f64, CallMetrics, f64) {
        let identity = (
            self.run.observe().run,
            self.run.root_owner(),
            self.run.root_instance().unwrap(),
        );
        self.run
            .session_mut()
            .set_variable(identity.2, variable, blueprint::Value::Float(input))
            .unwrap();
        if !self.first {
            self.run.session_mut().start_startup(identity.2).unwrap();
        }
        self.first = false;
        let advance_ms = self.tick_frame();
        let observation = self.run.observe();
        assert_eq!(
            observation.state,
            cell_runtime::RunState::Running,
            "real Ready UI source keeps the same Run open between calls"
        );
        assert_eq!(
            (
                observation.run,
                self.run.root_owner(),
                self.run.root_instance().unwrap()
            ),
            identity
        );
        assert!(
            observation.diagnostics.is_empty(),
            "{:?}",
            observation.diagnostics
        );
        assert_eq!(self.host.pending_external_library_tasks(), 0);
        assert_eq!((observation.tasks, observation.queued_events), (0, 0));
        let outputs: Vec<_> = self
            .host
            .take_outputs()
            .into_iter()
            .filter(|out| out.message.channel == blueprint::RuntimeMessageChannel::Console)
            .collect();
        assert_eq!(outputs.len(), 1, "{outputs:?}");
        let scope = outputs[0].message.scope;
        assert_eq!((scope.run, scope.owner, scope.instance), identity);
        if let Some(previous) = self.last_scope {
            assert_ne!(scope.invocation, previous.invocation);
            assert_ne!(scope.task, previous.task);
        }
        self.last_scope = Some(scope);
        let value = outputs[0].message.text.parse::<f64>().unwrap();
        (
            value,
            self.host.sync_last_metrics().unwrap().clone(),
            advance_ms,
        )
    }
    fn stats(&self) -> Statistics {
        self.host.sync_instance_statistics()
    }
    fn stop(&mut self) {
        self.run.stop(&mut self.host);
        assert_eq!(self.stats().idle_instances, 0);
    }
}
fn stats(stats: Statistics) -> serde_json::Value {
    serde_json::json!({"created":stats.instances_created,"reused":stats.instances_reused,"discarded":stats.instances_discarded,"completed":stats.calls_completed,"idle":stats.idle_instances})
}
#[test]
fn formal_app_same_run_reuses_exact_e3_release_and_keeps_author_authority() {
    let release = e3::release(e3::Program::Identity);
    let (directory, mut controller, asset, entry) =
        build_persistent_ui_from_archive(release.archive.clone());
    let variable = with_input_variable(&mut controller, &entry);
    let before = authority(&controller);
    let fresh_input = mode(&controller, asset, ReuseMode::Fresh);
    let mut reuse_input = mode(&controller, asset, ReuseMode::QualifiedOneSlot);
    // Share only the identical, certified immutable compiled Module across both arms.
    let mut libraries = (*fresh_input.sync_functions).clone();
    libraries.reuse_mode = ReuseMode::QualifiedOneSlot;
    Arc::get_mut(&mut reuse_input).unwrap().sync_functions = Arc::new(libraries);
    assert!(Arc::ptr_eq(
        &fresh_input.sync_functions.implementations[0].code,
        &reuse_input.sync_functions.implementations[0].code
    ));
    let cert = &fresh_input.sync_functions.implementations[0].certificate;
    assert_eq!(cert.binding_digest(), release.certificate.binding_digest());
    assert_eq!(
        fresh_input.sync_functions.implementations[0]
            .entry
            .package_source,
        entry.package_source
    );
    let mut fresh = Rig::new(fresh_input);
    let mut reuse = Rig::new(reuse_input);
    assert_ne!(fresh.run.observe().run, reuse.run.observe().run);
    let mut rows = Vec::new();
    'samples: for index in 0..6 {
        let input = index as f64 + 0.125;
        for arm in if index % 2 == 0 {
            ["fresh", "reuse"]
        } else {
            ["reuse", "fresh"]
        } {
            let rig = if arm == "fresh" {
                &mut fresh
            } else {
                &mut reuse
            };
            // Preserve the first rejected real App call before failing the test.
            // This does not retry, renew a budget, or turn a failed row into timing data.
            let call = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                rig.call(variable, input)
            }));
            let (actual, metrics, advance_ms) = match call {
                Ok(value) => value,
                Err(error) => {
                    let message = error
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| error.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                        .unwrap_or_else(|| "non-string App call panic".into());
                    rows.push(serde_json::json!({"index":index,"warmup":index==0,"mode":arm,"input_bits":format!("{:016x}",input.to_bits()),"expected_bits":format!("{:016x}",e3::independent_identity_oracle(input).to_bits()),"passed":false,"error":message}));
                    break 'samples;
                }
            };
            let expected = e3::independent_identity_oracle(input).to_bits();
            assert_eq!(actual.to_bits(), expected);
            assert_eq!(metrics.reused, arm == "reuse" && index != 0);
            rows.push(serde_json::json!({"index":index,"warmup":index==0,"mode":arm,"input_bits":format!("{:016x}",input.to_bits()),"expected_bits":format!("{expected:016x}"),"actual_bits":format!("{:016x}",actual.to_bits()),"passed":true,"instance_id":metrics.instance_id,"reused":metrics.reused,"total_ms":metrics.total.as_secs_f64()*1000.0,"instantiate_ms":metrics.instantiate.as_secs_f64()*1000.0,"execution_ms":metrics.execution.as_secs_f64()*1000.0,"advance_ms":advance_ms,"gas_used":metrics.gas_used,"initialization_units":metrics.initialization_units,"initialization_remaining":metrics.initialization_remaining,"gas_remaining":metrics.gas_remaining,"output_remaining_bytes":metrics.output_remaining_bytes}));
        }
        assert_eq!(reuse.stats().instances_created, 1);
        assert_eq!(reuse.stats().instances_reused, index as u64);
        assert_eq!(reuse.stats().idle_instances, 1);
        assert_eq!(fresh.stats().instances_created, index as u64 + 1);
        assert_eq!(fresh.stats().idle_instances, 0);
        assert_eq!(authority(&controller), before);
    }
    let passed = rows.len() == 12 && rows.iter().all(|row| row["passed"] == true);
    let report = serde_json::json!({"passed":passed,"cost_plan":"M6E5b-app-pair-v1","root_asset":asset,"input_variable":variable,"advance_wall_ms":2,"instruction_budget":8192,"poll_interval":256,"epoch_anchor":"once-per-driver-epoch","budget_initial":{"initialization_units":512000000,"gas":1000000,"output_bytes":8192},"schema_id":"cell.app_sync_reuse_compare","schema_version":1,"stage":"M6E4-candidate-unmeasured","platform":"Native","identity":e3::release_identity(&release),"source":entry.package_source,"warmup":1,"samples_per_mode":5,"rows":rows,"instances":{"fresh":stats(fresh.stats()),"reuse":stats(reuse.stats())},"scope":"same original E3 archive and input bits; real Project/VM; timing excludes prepare/compile; no default-enable decision"});
    println!("M6E4_APP_REPORT={report}");
    let export = std::env::var_os("CELL_SYNC_REUSE_QA_REPORT").map(std::path::PathBuf::from);
    if let Some(destination) = export.as_ref() {
        std::fs::create_dir(destination).unwrap();
        std::fs::write(destination.join("identity.cellfn"), &release.archive).unwrap();
        std::fs::write(
            destination.join("app-native.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
    }
    let grant = reuse.run.prepared_input().sync_functions.implementations[0]
        .grant
        .clone();
    grant.revoke();
    reuse.host.retire_revoked_sync_instances();
    assert_eq!(reuse.stats().idle_instances, 0);
    assert_eq!(reuse.stats().instances_discarded, 1);
    fresh.stop();
    reuse.stop();
    assert_eq!(authority(&controller), before);
    drop(fresh);
    drop(reuse);
    if let Some(destination) = export {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while controller.has_pending_recovery_for_test() {
            settle(&mut controller);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let closed = controller.close_project();
        assert!(
            closed.error_code.is_none(),
            "formal export close: {closed:?}"
        );
        while controller.has_pending_operation() || controller.has_pending_recovery_for_test() {
            settle(&mut controller);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        drop(controller);
        let source = directory.path().join("Blueprint.cell");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while source.join(".cell/session.lock").exists() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        fn copy(source: &std::path::Path, destination: &std::path::Path) {
            std::fs::create_dir(destination).unwrap();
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
        copy(&source, &destination.join("ReuseQA.cell"));
    }
    assert!(
        passed,
        "first App rejection retained in M6E4_APP_REPORT/export"
    );
}
#[test]
fn owner_retirement_terminal_gate_and_new_run_do_not_relabel_idle_instances() {
    let release = e3::release(e3::Program::Identity);
    let (_directory, mut controller, asset, entry) =
        build_persistent_ui_from_archive(release.archive);
    let variable = with_input_variable(&mut controller, &entry);
    let input = mode(&controller, asset, ReuseMode::QualifiedOneSlot);
    let mut rig = Rig::new(input.clone());
    rig.call(variable, 1.125);
    assert_eq!(rig.stats().idle_instances, 1);
    let owner = rig.run.root_owner();
    rig.run
        .session_mut()
        .destroy_owner(owner, &mut rig.host)
        .unwrap();
    assert_eq!(rig.stats().idle_instances, 0);
    assert_eq!(rig.stats().instances_discarded, 1);
    rig.stop();
    let mut next = Rig::new(input);
    next.call(variable, 2.125);
    assert_eq!(
        (
            next.stats().instances_created,
            next.stats().instances_reused
        ),
        (1, 0)
    );
    next.host
        .synchronize_gate(cell_runtime::RunState::Faulted)
        .unwrap();
    assert_eq!(next.stats().idle_instances, 0);
    next.stop();
}

#[test]
fn business_and_trap_failures_retire_the_actual_app_instance() {
    let trap = e3::release(e3::Program::ConditionalTrap);
    for (archive, positive) in [
        (trap.archive, 1.125),
        (super::sync_number_business_tests::archive(), 1.0),
    ] {
        let (_directory, mut controller, asset, entry) = build_persistent_ui_from_archive(archive);
        let variable = with_input_variable(&mut controller, &entry);
        let before = authority(&controller);
        let mut rig = Rig::new(mode(&controller, asset, ReuseMode::QualifiedOneSlot));
        rig.call(variable, positive);
        assert_eq!(rig.stats().idle_instances, 1);
        let instance = rig.run.root_instance().unwrap();
        rig.run
            .session_mut()
            .set_variable(instance, variable, blueprint::Value::Float(-1.0))
            .unwrap();
        rig.run.session_mut().start_startup(instance).unwrap();
        rig.tick_frame();
        assert!(!rig.run.observe().diagnostics.is_empty());
        assert_eq!(rig.stats().idle_instances, 0);
        assert_eq!(rig.stats().instances_created, 1);
        assert_eq!(rig.stats().instances_reused, 1);
        assert_eq!(rig.stats().instances_discarded, 1);
        assert_eq!(authority(&controller), before);
        rig.stop();
    }
}

#[test]
fn expired_original_advance_retires_idle_app_instance_before_runtime_cleanup() {
    use cell_runtime::HostDispatcher;
    struct ObserveBeforeCleanup<'a> {
        host: &'a mut crate::application_runtime_host::ApplicationRuntimeHost,
        original: blueprint::InvocationScope,
        seen: bool,
    }
    impl HostDispatcher for ObserveBeforeCleanup<'_> {
        fn authorize_library_call(
            &self,
            scope: &blueprint::InvocationScope,
            binding: &blueprint::CompiledLibraryCall,
        ) -> Result<(), blueprint::LibraryCallError> {
            self.host.authorize_library_call(scope, binding)
        }
        fn library_sync_number(
            &mut self,
            scope: &blueprint::InvocationScope,
            call: &blueprint::EffectCallId,
            binding: &blueprint::CompiledLibraryCall,
            input: f64,
            meter: blueprint::LibrarySyncMeter,
        ) -> Result<f64, blueprint::LibraryCallError> {
            assert_eq!(
                (scope.run, scope.owner, scope.instance),
                (
                    self.original.run,
                    self.original.owner,
                    self.original.instance
                )
            );
            assert_ne!(scope.invocation, self.original.invocation);
            assert_ne!(scope.task, self.original.task);
            let result = self
                .host
                .library_sync_number(scope, call, binding, input, meter);
            let error = result.as_ref().unwrap_err();
            assert_eq!(error.kind, blueprint::LibraryCallErrorKind::Timeout);
            assert_eq!(error.code, "cell.sync.advance_expired");
            // Observe immediately on the production dispatch return, before VM
            // fault/Owner cleanup could hide an unretired idle engine slot.
            let stats = self.host.sync_instance_statistics();
            assert_eq!(
                (
                    stats.instances_created,
                    stats.instances_reused,
                    stats.instances_discarded,
                    stats.idle_instances
                ),
                (1, 0, 1, 0)
            );
            self.seen = true;
            result
        }
    }
    let release = e3::release(e3::Program::Identity);
    let (_directory, mut controller, asset, entry) =
        build_persistent_ui_from_archive(release.archive);
    let variable = with_input_variable(&mut controller, &entry);
    let before = authority(&controller);
    let mut rig = Rig::new(mode(&controller, asset, ReuseMode::QualifiedOneSlot));
    let instance = rig.run.root_instance().unwrap();
    rig.run
        .session_mut()
        .set_variable(instance, variable, blueprint::Value::Float(1.125))
        .unwrap();
    rig.advance.begin_frame();
    let epoch = rig.advance.work_epoch().unwrap();
    rig.host.begin_library_advance_for_epoch(epoch);
    rig.run.tick(Duration::ZERO, &mut rig.host).unwrap();
    assert!(rig.run.observe().diagnostics.is_empty());
    assert_eq!(
        (
            rig.stats().instances_created,
            rig.stats().instances_reused,
            rig.stats().idle_instances
        ),
        (1, 0, 1)
    );
    let outputs: Vec<_> = rig
        .host
        .take_outputs()
        .into_iter()
        .filter(|output| output.message.channel == blueprint::RuntimeMessageChannel::Console)
        .collect();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].message.text, "1.125");
    let scope = outputs[0].message.scope;
    let original = rig.host.library_advance_snapshot_for_test();
    let deadline = original
        .2
        .expect("first real SDK call must anchor this exact frame");
    // Wait only for the original 2ms soft window; no sleep, new epoch or refill.
    while web_time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    rig.host.begin_library_advance_for_epoch(epoch);
    assert_eq!(rig.host.library_advance_snapshot_for_test(), original);
    rig.run.session_mut().start_startup(instance).unwrap();
    let mut probe = ObserveBeforeCleanup {
        host: &mut rig.host,
        original: scope,
        seen: false,
    };
    rig.run
        .session_mut()
        .tick(Duration::ZERO, &mut probe)
        .unwrap();
    assert!(
        probe.seen,
        "the actual second VM call must reach the production App admission gate"
    );
    drop(probe);
    assert!(rig.run.observe().diagnostics.iter().any(|diagnostic| {
        diagnostic
            .library_error
            .as_ref()
            .is_some_and(|error| error.code == "cell.sync.advance_expired")
    }));
    assert_eq!(
        (
            rig.stats().instances_created,
            rig.stats().instances_reused,
            rig.stats().instances_discarded,
            rig.stats().idle_instances
        ),
        (1, 0, 1, 0)
    );
    assert!(
        rig.host.take_outputs().is_empty(),
        "expired call cannot deliver a value"
    );
    assert_eq!(authority(&controller), before);
    rig.advance.end_frame();
    rig.stop();
}
