//! App-level regressions using new current-format projects and the real run preparer.
//! Setup writes exclusively through Project Commands; binding checks never pump a UI frame.
use super::blueprint_tests::{create_asset, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::debug_breakpoints::{BreakpointRecord, BreakpointTarget};
use crate::project_controller::ProjectAssetTemplate;
use ::blueprint::{DebugGranularity, DebugPhase, DefinitionSourceKey, RuntimeMessageChannel};
use blueprint_editor::{GraphTarget, NodeTemplate};
use cell_id::IdGeneratorExt;
use cell_project::{ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectSessionHandle};
use cell_runtime::{DebugTargetState, RunState};
use cell_storage::OperationContext;
use eui_winit::{EuiApplication, PlatformKind};
use std::time::{Duration, Instant};

const ARTIFACT_ROOT: &str = "/Volumes/App/codex/cell-blueprint-debugging-20261011";

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn ready_configuration(app: &mut CellEditor) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // Loading personal state is independent of author/project settling.
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        if app.project_controller.breakpoint_configuration().is_ok() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "breakpoint configuration did not load: {:?}",
            app.project_controller.breakpoint_configuration()
        );
        std::thread::yield_now();
    }
}

fn fixture(shared_code: bool) -> (tempfile::TempDir, CellEditor, db::AssetId, BreakpointTarget) {
    std::fs::create_dir_all(ARTIFACT_ROOT).unwrap();
    let temporary = tempfile::Builder::new()
        .prefix("p2-app-breakpoint-")
        .tempdir_in(ARTIFACT_ROOT)
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("breakpoints.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let endpoint = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, endpoint);
    // CreateAsset supplies the current event canvas and BeginPlay. No old
    // function entry, hand-written program bytes or compiled-program fixture.
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(300., 100.),
        },
    );
    let (from_node, from_pin, to_node, to_pin) = {
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let entry = snapshot
            .document
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::BeginPlay)
            .unwrap();
        let print = snapshot
            .document
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::PrintString)
            .unwrap();
        (
            entry.id,
            entry.pin_id(0).unwrap(),
            print.id,
            print.pin_id(0).unwrap(),
        )
    };
    edit(
        &mut app,
        BlueprintEditKind::Connect {
            from_node,
            from_pin,
            to_node,
            to_pin,
        },
    );

    let (endpoint, code_asset) = if shared_code {
        // Publish accepted graph edits before importing the Library. Its body
        // comes from the actual current-format author document, never a program
        // compiled in the test or an alternate/legacy graph codec.
        let outcome = app.project_controller.save_project();
        settle(&mut app, Some(outcome));
        let session = app.project_controller.application_run_source().unwrap().0;
        let document = author(&session, endpoint);
        let program = blueprint_editor::decode_program(&document.document.bytes).unwrap();
        let library = blueprint_editor::BlueprintLibraryDocument::new(
            program.attachment.inline_definition().unwrap().clone(),
            blueprint_editor::LibraryRequirements::<cell_project::ProjectDomainAssetReference> {
                host_kind: blueprint_editor::LibraryHostKind::Blueprint,
                bindings: Default::default(),
            },
        );
        let bytes = blueprint_editor::library_document::encode_library(&library).unwrap();
        let outcome = app.project_controller.handle(
            "project",
            ProjectExplorerAction::ImportFiles {
                destination_key: document.project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: "BreakpointCode.blueprint_library".into(),
                    bytes,
                }],
            },
        );
        settle(&mut app, Some(outcome));
        // Publish the Library before importing a host that references it.
        let outcome = app.project_controller.save_project();
        settle(&mut app, Some(outcome));
        #[cfg(feature = "memory-authoring-test")]
        {
            let cursor = session.edit_cursor().unwrap();
            assert!(
                session
                    .session_is_fully_published(document.project, cursor)
                    .unwrap(),
                "Library import must be fully published before importing its host"
            );
        }
        let library_asset = session
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == blueprint_editor::library_document::library_asset_kind())
            .unwrap()
            .id;
        assert_ne!(library_asset, endpoint);
        // Read back the imported authority, including any import identity mapping.
        let library_document = author(&session, library_asset);
        let imported =
            blueprint_editor::library_document::decode_library(&library_document.document.bytes)
                .unwrap();
        // Shared hosts do not expose an editable owner graph. Keep the Library
        // active and import a fresh host instead of replacing the open Inline
        // source and provoking an unsupported owner-graph refresh.
        open(&mut app, library_asset);
        let shared_program = blueprint_editor::BlueprintProgramDocument::new(
            blueprint_editor::BehaviorAttachment {
                slot_id: cell_id::SystemIdGenerator.generate(),
                source: blueprint_editor::BehaviorSource::Shared {
                    resource: cell_project::ProjectDomainAssetReference {
                        asset: library_asset,
                        expected_kind: Some(
                            blueprint_editor::library_document::library_asset_kind(),
                        ),
                        pinned_revision: None,
                    },
                    definition: imported.definition.id,
                },
                slot: Default::default(),
            },
            imported.definition.main_event_graph.unwrap(),
        );
        assert_ne!(
            shared_program.attachment.slot_id,
            program.attachment.slot_id
        );
        let outcome = app.project_controller.handle(
            "project",
            ProjectExplorerAction::ImportFiles {
                destination_key: document.project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: "BreakpointHost.bp".into(),
                    bytes: blueprint_editor::encode_program(&shared_program).unwrap(),
                }],
            },
        );
        settle(&mut app, Some(outcome));
        let outcome = app.project_controller.save_project();
        settle(&mut app, Some(outcome));
        let host_asset = session
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == db::AssetKind::Blueprint && asset.id != endpoint)
            .unwrap()
            .id;
        assert_ne!(host_asset, library_asset);
        let host_document = author(&session, host_asset);
        let host_program = blueprint_editor::decode_program(&host_document.document.bytes).unwrap();
        let blueprint_editor::BehaviorSource::Shared {
            resource,
            definition,
        } = host_program.attachment.source
        else {
            panic!("formal host import must retain the Shared attachment")
        };
        assert_eq!(resource.asset, library_asset);
        assert_eq!(definition, imported.definition.id);
        (host_asset, library_asset)
    } else {
        (endpoint, endpoint)
    };
    open(&mut app, code_asset);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let GraphTarget::Definition { definition, graph } = snapshot.graph;
    let target = BreakpointTarget {
        project: snapshot.project,
        asset: code_asset,
        definition,
        graph,
        node: snapshot
            .document
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::PrintString)
            .unwrap()
            .id,
    };
    // Select main explicitly without opening the Shared host as an author graph.
    // The Library remains the editable code surface for the shared-code fixture.
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: endpoint.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    ready_configuration(&mut app);
    (temporary, app, endpoint, target)
}

fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    let snapshot = session.current_explorer_snapshot().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: snapshot.project_id,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(snapshot.generation),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}

fn set(app: &mut CellEditor, target: BreakpointTarget, enabled: bool) {
    let generation = app
        .project_controller
        .breakpoint_configuration()
        .unwrap()
        .generation();
    assert!(
        app.project_controller
            .set_breakpoint(generation, BreakpointRecord { target, enabled },)
            .unwrap()
            .changed
    );
}

fn start(app: &mut CellEditor) {
    app.start_application_run().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        // The production preparation Host installs the prepared run but does
        // not call update/process_frame or take a normal VM time slice.
        EuiApplication::service_host_work(app);
        assert!(
            Instant::now() < deadline,
            "preparation timed out: {}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared
        .as_mut()
        .expect("formal App preparation must install a run");
    assert_eq!(live.run.observe().active_time, Duration::ZERO);
    assert!(
        live.run.observe().tasks > 0,
        "startup must be queued before the first tick"
    );
    assert!(live.host.take_outputs().is_empty());
}

fn assert_frozen_code(
    app: &CellEditor,
    endpoint: db::AssetId,
    target: BreakpointTarget,
) -> DefinitionSourceKey {
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared.as_ref().unwrap().run;
    let input = run.prepared_input();
    assert_eq!(input.frozen.project, target.project);
    assert_eq!(input.frozen.root.asset, endpoint);
    let frozen_endpoint = &input.frozen.assets[&input.frozen.root];
    let document = blueprint_editor::decode_program(&frozen_endpoint.bytes).unwrap();
    document.validate().unwrap();
    let program = &input.programs[&input.frozen.root];
    let source = program
        .definition_source
        .expect("formal compiler must stamp DefinitionSourceKey");
    assert_eq!(source.resource.project, target.project.into_raw());
    assert_eq!(source.resource.resource, target.asset.into_raw());
    assert_eq!(source.definition, target.definition);
    assert_eq!(program.owner.resource, target.asset.into_raw());
    assert_eq!(program.owner.definition, target.definition);
    let code_key = match &document.attachment.source {
        blueprint_editor::BehaviorSource::Inline { definition } => {
            assert_eq!(endpoint, target.asset);
            assert_eq!(definition.id, target.definition);
            input.frozen.root
        }
        blueprint_editor::BehaviorSource::Shared {
            resource,
            definition,
        } => {
            assert_ne!(
                endpoint, target.asset,
                "this regression requires distinct code and host assets"
            );
            assert_eq!(resource.asset, target.asset);
            assert_eq!(*definition, target.definition);
            crate::run_input::FrozenAssetKey {
                asset: resource.asset,
                pinned: resource.pinned_revision,
            }
        }
    };
    let frozen_code = &input.frozen.assets[&code_key];
    if endpoint != target.asset {
        let library =
            blueprint_editor::library_document::decode_library(&frozen_code.bytes).unwrap();
        assert_eq!(library.definition.id, target.definition);
        assert!(
            library
                .definition
                .graph(target.graph)
                .unwrap()
                .nodes
                .iter()
                .any(|node| node.id == target.node)
        );
    }
    assert_eq!(
        source.resource,
        crate::run_compile::frozen_reference(&input.frozen, code_key.asset, code_key.pinned,)
            .unwrap()
    );
    assert!(program.debug_sites().iter().any(|site| {
        site.definition_source == Some(source)
            && site.source.graph == target.graph
            && site.source.node == Some(target.node)
    }));
    let session = run.session();
    let targets = session.debug_targets(session.limits().tasks).unwrap();
    let startup = targets
        .iter()
        .find(|task| Some(task.scope.instance) == run.root_instance())
        .unwrap();
    assert_eq!(startup.code_source, Some(source));
    let host = startup
        .endpoint_source
        .expect("startup must retain its real host identity");
    assert_eq!(host.resource, endpoint.into_raw());
    if endpoint != target.asset {
        assert_ne!(
            source.resource, host,
            "Library code must not inherit the host endpoint identity"
        );
    }
    source
}

fn assert_policy(
    app: &CellEditor,
    target: BreakpointTarget,
    source: DefinitionSourceKey,
    enabled: bool,
) {
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared.as_ref().unwrap().run;
    let policy = run
        .session()
        .debug_policy(run.root_instance().unwrap())
        .unwrap();
    if enabled {
        assert_eq!(policy.source, Some(source));
        assert_eq!(policy.granularity, DebugGranularity::Node);
        assert!(
            !policy.stop_on_entry,
            "ordinary Run must pause because of the configured node"
        );
        assert_eq!(policy.breakpoints.len(), 1);
        assert_eq!(policy.breakpoints[0].graph, target.graph);
        assert_eq!(policy.breakpoints[0].node, Some(target.node));
    } else {
        assert!(policy.breakpoints.is_empty());
        assert!(!policy.stop_on_entry);
    }
}

fn pause_before_print(app: &mut CellEditor, target: BreakpointTarget) {
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    for _ in 0..64 {
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
        assert!(
            live.host.take_outputs().is_empty(),
            "PrintString ran before its node breakpoint"
        );
        let observation = live.run.observe();
        assert_eq!(observation.faulted_instances, 0, "{observation:?}");
        if observation.state == RunState::Paused {
            let session = live.run.session();
            let tasks = session.debug_targets(session.limits().tasks).unwrap();
            let paused = tasks
                .iter()
                .find(|task| matches!(task.state, DebugTargetState::Paused))
                .expect("a real VM must be debug-paused");
            let cursor = paused.cursor.as_ref().unwrap();
            assert_eq!(cursor.source.graph, target.graph);
            assert_eq!(cursor.source.node, Some(target.node));
            assert_eq!(cursor.phase, DebugPhase::BeforeNode);
            return;
        }
        assert_ne!(
            observation.state,
            RunState::Completed,
            "configured breakpoint was skipped"
        );
    }
    panic!("startup did not reach the configured PrintString breakpoint");
}

fn runtime_snapshot(app: &CellEditor) -> String {
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared.as_ref().unwrap().run;
    // Includes run/task identities, clock, queue counts, task states and exact
    // VM cursors. Query leases may legitimately retire when a policy changes.
    format!(
        "{:?}\n{:?}",
        run.observe(),
        run.session()
            .debug_targets(run.session().limits().tasks)
            .unwrap()
    )
}

fn rebind_without_execution(app: &mut CellEditor) {
    let before = runtime_snapshot(app);
    assert!(app.poll_runtime_breakpoint_binding());
    assert_eq!(runtime_snapshot(app), before);
    assert!(
        !app.poll_runtime_breakpoint_binding(),
        "unchanged generations must be idle"
    );
    assert_eq!(runtime_snapshot(app), before);
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );
}

fn run_without_breakpoint(app: &mut CellEditor, target: BreakpointTarget) {
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let mut outputs = Vec::new();
    for _ in 0..64 {
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
        outputs.extend(live.host.take_outputs());
        let observation = live.run.observe();
        assert_ne!(
            observation.state,
            RunState::Paused,
            "removed breakpoint was installed again"
        );
        assert_eq!(observation.faulted_instances, 0, "{observation:?}");
        if observation.state == RunState::Completed {
            let screens: Vec<_> = outputs
                .iter()
                .filter(|output| output.message.channel == RuntimeMessageChannel::Screen)
                .collect();
            let consoles: Vec<_> = outputs
                .iter()
                .filter(|output| output.message.channel == RuntimeMessageChannel::Console)
                .collect();
            assert_eq!(screens.len(), 1, "PrintString must publish to Screen once");
            assert_eq!(
                consoles.len(),
                1,
                "PrintString must publish to Console once"
            );
            assert_eq!(
                outputs.len(),
                2,
                "no additional runtime messages are expected"
            );
            let screen = &screens[0].message;
            let console = &consoles[0].message;
            // One effect invocation fans out to both channels. Counting two
            // messages alone would also accept two executions on one channel.
            assert_eq!(screen.scope, console.scope);
            assert_eq!(screen.call, console.call);
            assert_eq!(screen.source, console.source);
            assert_eq!(screen.text, console.text);
            assert_eq!(screen.source.owner.project, target.project.into_raw());
            assert_eq!(screen.source.owner.resource, target.asset.into_raw());
            assert_eq!(screen.source.owner.definition, target.definition);
            assert_eq!(screen.source.graph, target.graph);
            assert_eq!(screen.source.node, Some(target.node));
            assert_eq!(screens[0].origin, consoles[0].origin);
            assert_eq!(screens[0].origin.asset, Some(live.run.root_key().asset));
            return;
        }
    }
    panic!("unblocked startup did not complete");
}

fn exercise(shared_code: bool) {
    let (_temporary, mut app, endpoint, target) = fixture(shared_code);
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    let endpoint_before = author(&session, endpoint);
    let code_before = author(&session, target.asset);
    set(&mut app, target, true);
    assert!(
        app.application_run_ui.shared.borrow().is_none(),
        "breakpoint is configured offline"
    );
    start(&mut app);
    let source = assert_frozen_code(&app, endpoint, target);
    assert_policy(&app, target, source, true);
    pause_before_print(&mut app, target);
    let first_run = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .run;

    set(&mut app, target, false);
    rebind_without_execution(&mut app);
    assert_policy(&app, target, source, false);
    assert_eq!(
        app.project_controller
            .breakpoint_configuration()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);

    // Remove an enabled breakpoint, so this also proves actual policy removal.
    set(&mut app, target, true);
    rebind_without_execution(&mut app);
    assert_policy(&app, target, source, true);
    let generation = app
        .project_controller
        .breakpoint_configuration()
        .unwrap()
        .generation();
    assert!(
        app.project_controller
            .remove_breakpoint(generation, target)
            .unwrap()
            .changed
    );
    rebind_without_execution(&mut app);
    assert_policy(&app, target, source, false);
    assert_eq!(
        app.project_controller
            .breakpoint_configuration()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);

    app.stop_application_run();
    start(&mut app);
    assert_ne!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .run,
        first_run
    );
    let source = assert_frozen_code(&app, endpoint, target);
    assert_policy(&app, target, source, false);
    run_without_breakpoint(&mut app, target);
    app.stop_application_run();

    // Re-arm offline, then retain that same configuration across two new runs.
    set(&mut app, target, true);
    for _ in 0..2 {
        start(&mut app);
        let source = assert_frozen_code(&app, endpoint, target);
        assert_policy(&app, target, source, true);
        pause_before_print(&mut app, target);
        app.stop_application_run();
    }
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(author(&session, endpoint), endpoint_before);
    assert_eq!(author(&session, target.asset), code_before);
}

#[test]
fn offline_node_breakpoints_bind_before_first_effect_and_rebind_without_author_or_vm_changes() {
    exercise(false);
}

#[test]
fn shared_library_breakpoints_use_frozen_code_identity_instead_of_host_endpoint_across_restarts() {
    exercise(true);
}
