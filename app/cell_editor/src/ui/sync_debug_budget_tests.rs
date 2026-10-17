//! Real Project package/Command and synchronous backend; no fixture Host or second VM.
//! Native/Web product stepping and timing remain separate center acceptance gates.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::ui::blueprint_tests::{fixture as empty_project, settle};
use crate::ui::debugger::DebugAccess;
use blueprint_editor::{NodeId, NodeTemplate};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_blueprint_function_wasm::{ModuleEntry, ModuleSection, package::PackageFile};
use cell_storage::OperationContext;
use std::time::Instant;

fn archive() -> Vec<u8> {
    let mut library: cell_blueprint_function::LibrarySpec = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.id = "org.cell.qa.sync_debug_budget".into();
    library.functions[0].id = "affine".into();
    library.functions[0].inputs.truncate(1);
    let digest = cell_blueprint_function::contract_digest(&library, "affine").unwrap();
    let section = ModuleSection {
        schema_version: 1,
        abi_version: 1,
        profile: cell_blueprint_function_wasm::section::SYNC_NUMBER_PROFILE.into(),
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
        PackageFile::new("license.txt", b"Cell sync debug budget QA\n".to_vec()),
        vec![],
    )
    .unwrap();
    cell_blueprint_function_wasm::package::write_zip(&package).unwrap()
}
fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn pin(app: &CellEditor, id: NodeId, name: &str) -> blueprint_editor::BlueprintPinId {
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .node(id)
        .unwrap();
    (0..node.pin_count())
        .find(|i| node.pin(*i).is_some_and(|p| p.id.as_ref() == name))
        .and_then(|i| node.pin_id(i))
        .unwrap()
}
type Authority = (
    cell_project::ProjectAuthorDocument,
    cell_project::ProjectHistoryState,
    Option<cell_project::ProjectEditCursor>,
);
fn authority(app: &CellEditor, asset: db::AssetId) -> Authority {
    let session = app.project_controller.automation_session().unwrap();
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let body = pollster::block_on(crate::run_input::read_with_backoff(
        &OperationContext::default(),
        || {
            session.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    expected_project_revision: revision,
                    max_bytes: 32 * 1024 * 1024,
                },
                OperationContext::default(),
            )
        },
    ))
    .unwrap();
    (
        body,
        session.history_state().unwrap(),
        session.author_cursor().unwrap(),
    )
}
fn frame(app: &mut CellEditor) {
    let size = Vec2::new(1440., 1000.);
    let output = app.update(&Default::default(), size);
    app.process_frame(output, size);
}
fn budget(app: &CellEditor) -> (Option<u64>, usize, Option<web_time::Instant>) {
    app.application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .library_advance_snapshot_for_test()
}
fn prepared(debug: bool) -> (tempfile::TempDir, CellEditor, db::AssetId, Authority) {
    let (directory, mut app, asset) = empty_project();
    #[cfg(feature = "memory-authoring-test")]
    app.project_controller
        .hold_background_publication_for_test(true);
    let (session, revision, generation) = app.project_controller.application_run_source().unwrap();
    let imported = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project: session.manifest().project_id,
            destination: cell_project::ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            revision,
            name: "SyncDebugBudget.cellfn".into(),
            bytes: archive(),
        },
    );
    settle(&mut app, Some(imported));
    let (_, revision, _) = app.project_controller.application_run_source().unwrap();
    let catalog = pollster::block_on(
        crate::function_library_catalog::read_project_function_catalog(
            session.as_ref(),
            session.manifest().project_id,
            revision,
            Default::default(),
        ),
    )
    .unwrap();
    let entry = catalog[0].entries[0].clone();
    let old = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<Vec<_>>();
    edit(
        &mut app,
        BlueprintEditKind::CreateLibraryCall {
            entry: entry.clone(),
            position: Vec2::new(250., 160.),
        },
    );
    let call = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !old.contains(&n.id))
        .unwrap()
        .id;
    let input = derive_port_id(
        entry.library.namespace,
        "affine",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: call,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                cell_semantics::SemanticValue::Number(3.),
            ),
        },
    );
    let old = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<Vec<_>>();
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(500., 160.),
        },
    );
    let print = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !old.contains(&n.id))
        .unwrap()
        .id;
    let begin = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let output = derive_port_id(
        entry.library.namespace,
        "affine",
        CallablePortRole::Output,
        "result",
    )
    .unwrap()
    .to_string();
    for (from, output, to, input) in [
        (begin, "then", print, "exec"),
        (call, output.as_str(), print, "value"),
    ] {
        let from_pin = pin(&app, from, output);
        let to_pin = pin(&app, to, input);
        edit(
            &mut app,
            BlueprintEditKind::Connect {
                from_node: from,
                from_pin,
                to_node: to,
                to_pin,
            },
        );
    }
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let (_, revision, _) = app.project_controller.application_run_source().unwrap();
    let frozen = pollster::block_on(crate::run_input::resolve_asset(
        session.as_ref(),
        asset,
        revision,
        crate::run_input::RunReadPolicy::ConfirmedAuthor,
        Default::default(),
        Default::default(),
    ))
    .unwrap();
    let mut input =
        crate::run_compile::prepare_run(Arc::new(frozen), &::blueprint::builtin_operation_specs())
            .unwrap();
    // An explicit trusted test composition approves this real immutable package;
    // the authority/GUI grant workflow is covered separately by its own tests.
    let grants = input
        .library_catalog
        .iter()
        .filter_map(|entry| match &entry.reference.implementation {
            cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } => Some((
                package_digest.clone(),
                crate::frozen_function_input::FunctionExecutionGrant::approved(),
            )),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    let (tasks, sync) =
        pollster::block_on(crate::frozen_function_input::prepare_functions_with_sync(
            &input,
            session.as_ref(),
            &grants,
            Default::default(),
        ))
        .unwrap();
    input.function_libraries = Arc::new(tasks);
    input.sync_functions = Arc::new(sync);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.project_controller.breakpoint_configuration().is_err() {
        app.service_host_work();
        assert!(
            Instant::now() < deadline,
            "personal debug configuration did not settle"
        );
        std::thread::yield_now();
    }
    let before = authority(&app, asset);
    app.application_run_ui.next_sequence = 1;
    app.install_application_run(Arc::new(input), generation, debug)
        .unwrap();
    (directory, app, asset, before)
}

#[test]
fn two_original_normal_advances_share_one_sync_window_and_do_not_reexecute_output() {
    let (_directory, mut app, asset, before) = prepared(false);
    app.application_run_ui.library_advance.begin_frame();
    app.update_application_run(0.);
    let first = budget(&app);
    assert!(first.0.is_some());
    app.update_application_run(0.);
    assert_eq!(budget(&app), first);
    app.application_run_ui.library_advance.end_frame();
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert!(
        live.run.observe().diagnostics.is_empty(),
        "{:?}",
        live.run.observe().diagnostics
    );
    assert_eq!(live.host.pending_external_library_tasks(), 0);
    drop(shared);
    app.sync_application_output();
    app.run_output.collect();
    assert_eq!(
        app.run_output
            .entries()
            .iter()
            .filter(
                |entry| entry.kind == crate::run_output::RunOutputKind::Print && entry.text == "7"
            )
            .count(),
        1
    );
    assert_eq!(authority(&app, asset), before);
    app.stop_application_run();
}

#[test]
fn controlled_sync_bridge_step_shares_frame_budget_and_stale_lease_mints_nothing() {
    const NAME: &str =
        "controlled_sync_bridge_step_shares_frame_budget_and_stale_lease_mints_nothing";
    if std::env::var("CELL_D5_DEBUG_CHILD").as_deref() != Ok(NAME) {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg(format!(
                "ui::application_run::sync_debug_budget_tests::{NAME}"
            ))
            .args(["--exact", "--nocapture", "--test-threads=1"])
            .env("CELL_D5_DEBUG_CHILD", NAME)
            .env("CELL_EDITOR_AUTOMATION_WRITE", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let (_directory, mut app, asset, before) = prepared(true);
    frame(&mut app);
    let initial = budget(&app);
    let sequence = app.application_run_ui.library_advance.sequence_for_test();
    frame(&mut app);
    assert_eq!(
        budget(&app),
        initial,
        "an idle paused frame/metadata cannot renew CPU credit"
    );
    assert_eq!(
        app.application_run_ui.library_advance.sequence_for_test(),
        sequence
    );
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    let lease = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_selection()
        .unwrap();
    let scope = lease.scope;
    let mut stale = lease.clone();
    stale.pause_generation += 1;
    assert!(
        app.automation_debug_intent(
            "d5-stale".into(),
            crate::automation::DebugIntent::StepInto {
                lease: stale.into()
            }
        )
        .is_err()
    );
    assert_eq!(budget(&app), initial);
    assert_eq!(
        app.application_run_ui.library_advance.sequence_for_test(),
        sequence
    );
    let mut steps_used = 0;
    for _ in 0..32 {
        let lease = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_selection();
        let Some(lease) = lease else {
            break;
        };
        assert_eq!(lease.scope, scope);
        if lease.core_pause_generation.is_none() {
            // A yielded slice or exact installation belongs to the existing
            // debugger driver. Do not submit another Step before its pause.
            frame(&mut app);
            continue;
        }
        if lease.core_pause_generation.is_some() {
            let snapshot = app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .session()
                .debug_frames(
                    &lease,
                    ::blueprint::DebugSnapshotLimits {
                        frames: 16,
                        values: 64,
                        bytes: 64 * 1024,
                    },
                )
                .unwrap();
            assert!(
                snapshot.steps_used >= steps_used,
                "driver epochs cannot reset cumulative VM steps"
            );
            steps_used = snapshot.steps_used;
        }
        app.automation_debug_intent(
            "d5-step".into(),
            crate::automation::DebugIntent::StepInto {
                lease: lease.into(),
            },
        )
        .unwrap();
        let controlled = budget(&app);
        assert!(controlled.0.unwrap() > sequence);
        frame(&mut app);
        assert_eq!(
            budget(&app),
            controlled,
            "Bridge control and both normal advances must keep the exact deadline/ledger"
        );
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(live.run.observe().active_time, Duration::ZERO);
        assert_eq!(live.run.observe().run, proof.run);
        assert!(
            live.run.observe().diagnostics.is_empty(),
            "{:?}",
            live.run.observe().diagnostics
        );
        assert_eq!(live.host.pending_external_library_tasks(), 0);
    }
    assert!(steps_used > 0);
    app.sync_application_output();
    app.run_output.collect();
    assert_eq!(
        app.run_output
            .entries()
            .iter()
            .filter(
                |entry| entry.kind == crate::run_output::RunOutputKind::Print && entry.text == "7"
            )
            .count(),
        1
    );
    assert_eq!(authority(&app, asset), before);
    app.stop_application_run();
}
