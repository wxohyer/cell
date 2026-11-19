//! Controller and CLI plans share the formal Project path. The child process
//! verifies the exact saved UI; this is headless Native evidence, not physical GUI QA.
#![cfg(all(unix, not(target_arch = "wasm32"), feature = "memory-authoring-test"))]
use super::*;
use cell_project::{
    ProjectAuthorDocumentRequest, ProjectEditCursor, ProjectHistoryState,
    ProjectSavedAuthorDocumentRequest, ProjectSessionEditStatus,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use std::collections::BTreeMap;
fn settle(
    c: &mut ProjectController,
    initial: ProjectControllerOutcome,
    ready: impl Fn(&ProjectController) -> bool,
) {
    assert!(initial.error_code.is_none(), "{initial:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(o) = c.poll_async() {
            assert!(
                o.error_code.is_none()
                    || o.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy
                        )),
                "{o:?}"
            );
        }
        if !c.has_pending_operation()
            && !c.has_pending_publication()
            && !c.background_read_in_flight()
            && !c.ui_refresh_needed()
            && !c.blueprint_refresh_needed()
            && ready(c)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Plot fixture state did not settle: {}",
            c.source_busy_observation_for_test()
        );
        std::thread::yield_now();
    }
}

fn ui_at(
    c: &ProjectController,
    project: ProjectId,
    asset: AssetId,
    cursor: ProjectEditCursor,
) -> bool {
    c.ui_snapshot().is_some_and(|snapshot| {
        snapshot.project == project
            && snapshot.asset == asset
            && snapshot.edit_cursor == Some(cursor)
            && snapshot.document.is_some()
    })
}

fn settle_ui_edit(
    c: &mut ProjectController,
    initial: ProjectControllerOutcome,
    before: ProjectEditCursor,
) {
    let project = c.current_project_id().unwrap();
    let asset = c.active_ui_asset().unwrap();
    let cursor = ProjectEditCursor {
        seq: before.seq + 1,
        ..before
    };
    settle(c, initial, |c| ui_at(c, project, asset, cursor));
}

fn read(
    s: &ProjectSessionHandle,
    asset: AssetId,
) -> (Vec<u8>, ui_editor::layout_document::LayoutDocument) {
    let a = pollster::block_on(s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 8 << 20,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let bytes = a.document.bytes.materialize(8 << 20).unwrap().to_vec();
    let doc = ui_editor::UiProjectAdapter::new()
        .decode_layout(&bytes)
        .unwrap();
    (bytes, doc)
}
fn formal(c: &mut ProjectController, command: ProjectCommand) {
    let s = c.session.as_ref().unwrap().clone();
    let from = s.edit_cursor().unwrap();
    let result = pollster::block_on(s.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        command,
        "Plot controller equivalence".into(),
        s.current_project_revision().unwrap(),
        from,
    ))
    .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(result.to.seq, from.seq + 1);
    let project = s.manifest().project_id;
    let cursor = result.to;
    let active_ui = c.active_ui_asset();
    let outcome =
        c.consume_automation_session_result(project, c.application_session_generation(), s, result);
    settle(c, outcome, |c| {
        active_ui.is_none_or(|asset| ui_at(c, project, asset, cursor))
    });
}
fn action(
    c: &mut ProjectController,
    asset: AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) {
    let s = c.session.as_ref().unwrap();
    let source = pollster::block_on(s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 8 << 20,
        },
        OperationContext::default(),
    ))
    .unwrap();
    formal(
        c,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target,
                operation: operation.parse().unwrap(),
                arguments,
                expected_revision: Some(source.document.revision),
                dry_run: false,
            },
        },
    );
}
fn port(name: &str) -> SemanticValue {
    SemanticValue::Object(BTreeMap::from([
        (
            "behavior.name".parse().unwrap(),
            SemanticValue::Text(name.into()),
        ),
        (
            "behavior.type".parse().unwrap(),
            SemanticValue::Text("number".into()),
        ),
    ]))
}
fn history(c: &mut ProjectController, redo: bool) {
    let cursor = c.session.as_ref().unwrap().edit_cursor().unwrap();
    let o = c.handle(
        PROJECT_BROWSER_SOURCE_ID,
        if redo {
            ProjectExplorerAction::Redo
        } else {
            ProjectExplorerAction::Undo
        },
    );
    settle_ui_edit(c, o, cursor);
}
#[test]
fn controller_curve_create_update_remove_cli_equivalence_and_new_pid_saved_reopen() {
    let run = std::path::PathBuf::from(
        "/Volumes/App/codex/cell-parabola-initial-20261106/controller-curve-tests",
    )
    .join(
        cell_id::SystemIdGenerator
            .generate::<cell_project::ProjectCommandId>()
            .into_raw()
            .to_string(),
    );
    std::fs::create_dir_all(&run).unwrap();
    let path = run.join("Curves.cell");
    let mut c = ProjectController::new();
    c.set_product_user_state_provider_for_test(run.join("user-state"));
    c.set_author_interaction_active(true);
    let created = c.create_project(ProjectSelection::NativePath(
        path.to_string_lossy().into_owned(),
    ));
    settle(&mut c, created, |c| c.current_project_id().is_some());
    c.session_recovery
        .hold_background_publication_for_test(true);
    let created = c.create_asset(None, ProjectAssetTemplate::Ui);
    settle(&mut c, created, |c| {
        c.document_catalog()
            .is_ok_and(|entries| entries.iter().any(|(_, _, kind)| *kind == EditorKind::Ui))
    });
    let asset = c
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Ui)
        .map(|(asset, _, _)| asset)
        .unwrap();
    formal(
        &mut c,
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(asset),
        },
    );
    let s = c.session.as_ref().unwrap().clone();
    let project = s.manifest().project_id;
    let cursor = s.edit_cursor().unwrap();
    let opened = c.open_document(project, asset);
    settle(&mut c, opened, |c| ui_at(c, project, asset, cursor));
    let o = c.ui_create_widget("Plot", None);
    settle_ui_edit(&mut c, o, cursor);
    let (_, doc) = read(&s, asset);
    let plot = doc.nodes.values().find(|n| n.tag == "Plot").unwrap().id;
    action(
        &mut c,
        asset,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.ensure",
        BTreeMap::new(),
    );
    let (_, doc) = read(&s, asset);
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .id;
    action(
        &mut c,
        asset,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), definition),
        "behavior.function_create",
        BTreeMap::from([
            (
                "behavior.name".parse().unwrap(),
                SemanticValue::Text("Identity".into()),
            ),
            ("behavior.pure".parse().unwrap(), SemanticValue::Bool(true)),
            (
                "behavior.inputs".parse().unwrap(),
                SemanticValue::List(vec![port("x")]),
            ),
            (
                "behavior.outputs".parse().unwrap(),
                SemanticValue::List(vec![port("y")]),
            ),
        ]),
    );
    let (_, doc) = read(&s, asset);
    let attachment = doc.attachment.as_ref().unwrap();
    let definition = attachment.inline_definition().unwrap();
    let function = definition
        .interfaces
        .iter()
        .find(|f| f.name == "Identity")
        .unwrap();
    let catalog = ui_editor::plot_authoring::PlotFunctionCatalog::from_definition(
        plot,
        attachment.slot_id,
        definition,
        None,
    )
    .unwrap();
    let draft = ui_editor::plot_authoring::PlotBindingDraft {
        target: plot,
        function: function.id,
        x: function.inputs[0].id,
        y: function.outputs[0].id,
        valid: None,
        parameters: BTreeMap::new(),
    };
    let pending = draft.creation(&catalog).unwrap();
    let plan =
        ui_editor::author_commands::UiAuthorCommandPlan::plot_curve_create(asset, pending.clone())
            .unwrap();
    assert_eq!(plan.operation, "ui.plot_curve_create");
    let SemanticValue::Object(value) = &plan.arguments["ui.curve"] else {
        panic!("closed typed curve object")
    };
    assert!(
        !value.contains_key("ui.id"),
        "no GUI/CLI persistent ID before confirmed Project command"
    );
    let o = c.ui_select_node(plot);
    assert!(o.error_code.is_none(), "{o:?}");
    assert_eq!(c.ui_selected_nodes(), &[plot]);
    let stale = c.ui_resource_author_context().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let before_history = s.history_state().unwrap();
    let o = c.ui_create_plot_curve(Some(stale), pending.clone());
    settle_ui_edit(&mut c, o, cursor);
    assert_eq!(s.edit_cursor().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        s.history_state().unwrap().undo_len,
        before_history.undo_len + 1
    );
    let (_, created) = read(&s, asset);
    assert_eq!(created.plot_curves.len(), 1);
    let curve = created.plot_curves[0].clone();
    let id = curve.id;
    assert_eq!(
        c.ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .plot_curves,
        created.plot_curves
    );
    let cursor = s.edit_cursor().unwrap();
    let history_before = s.history_state().unwrap();
    let stale_result = c.ui_create_plot_curve(Some(stale), pending);
    assert_eq!(
        stale_result.error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::RevisionConflict
        ))
    );
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history_before);
    let mut updated = curve.clone();
    updated.label = "Updated identity".into();
    updated.domain = Some([-2., 2.]);
    updated.color = [0.2, 0.7, 0.9, 1.];
    let o = c.ui_set_plot_curve(updated.clone());
    settle_ui_edit(&mut c, o, cursor);
    let (gui_updated, doc) = read(&s, asset);
    assert_eq!(doc.plot_curves.len(), 1);
    assert_eq!(doc.plot_curves[0].id, id);
    assert_eq!(doc.plot_curves[0], updated);
    history(&mut c, false);
    let (_, doc) = read(&s, asset);
    assert_eq!(doc.plot_curves, vec![curve]);
    let cli =
        ui_editor::author_commands::UiAuthorCommandPlan::plot_curve_set(asset, updated.clone())
            .unwrap();
    action(
        &mut c,
        asset,
        ui_editor::widget_ref(asset, cli.target),
        cli.operation,
        cli.arguments,
    );
    assert_eq!(
        read(&s, asset).0,
        gui_updated,
        "Controller set and the CLI shared plan produce the same complete author bytes"
    );
    let cursor = s.edit_cursor().unwrap();
    let o = c.ui_remove_plot_curve(plot, id);
    settle_ui_edit(&mut c, o, cursor);
    assert!(read(&s, asset).1.plot_curves.is_empty());
    history(&mut c, false);
    assert_eq!(read(&s, asset).0, gui_updated);
    history(&mut c, true);
    assert!(read(&s, asset).1.plot_curves.is_empty());
    history(&mut c, false);
    assert_eq!(read(&s, asset).0, gui_updated);
    let cursor = s.edit_cursor().unwrap();
    let history_before = s.history_state().unwrap();
    assert_eq!(history_before.redo_len, 1);
    let revision_before_save = s.current_project_revision().unwrap();
    let o = c.save_project();
    settle(&mut c, o, |c| {
        ui_at(c, project, asset, cursor)
            && c.ui_snapshot().is_some_and(|snapshot| {
                !snapshot.dirty && snapshot.project_revision != revision_before_save
            })
    });
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    let saved_history = s.history_state().unwrap();
    assert_eq!(
        saved_history,
        ProjectHistoryState {
            can_undo: true,
            can_redo: false,
            undo_len: history_before.undo_len + 1,
            redo_len: 0,
        },
        "explicit Save adds one selection checkpoint and closes the redo branch"
    );
    let (saved, doc) = read(&s, asset);
    assert_eq!(doc.plot_curves, vec![updated]);
    assert!(!c.ui_snapshot().unwrap().dirty);
    pollster::block_on(s.flush_session_recovery()).unwrap();
    std::fs::write(run.join("expected-author.json"), &saved).unwrap();
    let report = serde_json::json!({"project":s.manifest().project_id,"asset":asset,"path":path,"parent_pid":std::process::id(),"series":id,"cursor":cursor,"history":saved_history});
    std::fs::write(
        run.join("cold-input.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    let o = c.close_project();
    assert!(o.error_code.is_none(), "{o:?}");
    assert!(c.current_project_id().is_none());
    retire_controller_for_reopen(c, s);
    let stdout = std::fs::File::create(run.join("cold-child.stdout.log")).unwrap();
    let stderr = std::fs::File::create(run.join("cold-child.stderr.log")).unwrap();
    let mut child=std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact","project_controller::tests::plot_series_authoring_tests::controller_curve_saved_cold_child","--nocapture"]).env("CELL_CURVE_COLD_INPUT",run.join("cold-input.json")).env("TMPDIR","/Volumes/App/codex/cell-parabola-initial-20261106/tmp").stdout(stdout).stderr(stderr).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(
                status.success(),
                "new-PID cold failed; inspect {}",
                run.display()
            );
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("new-PID cold timed out; inspect {}", run.display());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let cold: serde_json::Value = serde_json::from_slice(
        &std::fs::read(run.join("cold-result.json"))
            .expect("the exact child test must execute, not match zero tests"),
    )
    .unwrap();
    assert_eq!(cold["author_saved_exact"], true);
    assert_ne!(cold["pid"], cold["parent_pid"]);
    assert_eq!(cold["series"], report["series"]);
    assert_eq!(cold["cursor"], report["cursor"]);
    assert_eq!(cold["history"], report["history"]);
    println!("controller_curve_evidence={}", run.display());
}
#[test]
fn controller_curve_saved_cold_child() {
    let Some(input) = std::env::var_os("CELL_CURVE_COLD_INPUT") else {
        return;
    };
    let input = std::path::PathBuf::from(input);
    let run = input.parent().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(&input).unwrap()).unwrap();
    assert_ne!(value["parent_pid"], serde_json::json!(std::process::id()));
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(run.join("cold-user-state")),
    );
    p.register_domain_adapters(vec![Arc::new(ui_editor::UiProjectAdapter::new())])
        .unwrap();
    let s = pollster::block_on(p.open_project(
        ProjectLocator::DesktopPath(std::path::PathBuf::from(value["path"].as_str().unwrap())),
        ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    let asset: AssetId = serde_json::from_value(value["asset"].clone()).unwrap();
    let (actual, doc) = read(&s, asset);
    assert_eq!(
        actual,
        std::fs::read(run.join("expected-author.json")).unwrap()
    );
    assert_eq!(doc.plot_curves.len(), 1);
    assert_eq!(
        serde_json::to_value(doc.plot_curves[0].id).unwrap(),
        value["series"]
    );
    assert_eq!(
        serde_json::to_value(s.edit_cursor().unwrap()).unwrap(),
        value["cursor"]
    );
    assert_eq!(
        serde_json::to_value(s.history_state().unwrap()).unwrap(),
        value["history"]
    );
    let revision = s.current_catalog().unwrap().assets[&asset]
        .current_revision
        .unwrap();
    let saved = pollster::block_on(s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            revision,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: 8 << 20,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(saved.bytes, actual);
    std::fs::write(run.join("cold-result.json"),serde_json::to_vec_pretty(&serde_json::json!({"pid":std::process::id(),"parent_pid":value["parent_pid"],"author_saved_exact":true,"series":value["series"],"cursor":s.edit_cursor().unwrap(),"history":s.history_state().unwrap()})).unwrap()).unwrap();
}
