//! Real App acceptance and frontend receipt chain; no window acceptance is implied.
//! Parent module: ui_author::clipboard_tests. Global counters run in an exact-filter child.
#![cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
use super::*;

const CHILD_ENV: &str = "CELL_P1_APP_CHAIN_QA_CHILD";
const COMPLETE_MARKER: &str = "CELL_P1_APP_CHAIN_QA_COMPLETED";

fn poll_until(
    controller: &mut ProjectController,
    reason: &str,
    ready: impl Fn(&ProjectController) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if ready(controller) {
            return;
        }
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{reason}: {outcome:?}");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "projection deadline: {reason}"
        );
        std::thread::yield_now();
    }
}
fn wait_property_edge(
    controller: &mut ProjectController,
    before: cell_project::ProjectEditCursor,
    label: UiNodeId,
    expected: &str,
) {
    poll_until(
        controller,
        "accepted small property receipt",
        |controller| {
            controller.ui_property_receipt().is_some_and(|receipt| {
                receipt.before_cursor == before
                    && receipt.after_cursor.session == before.session
                    && receipt.after_cursor.seq == before.seq + 1
                    && controller.session.as_ref().is_some_and(|session| {
                        session.edit_cursor().ok() == Some(receipt.after_cursor)
                    })
                    && receipt
                        .nodes
                        .iter()
                        .any(|patch| patch.after.id == label && patch.after.text == expected)
            })
        },
    );
}

#[test]
fn real_app_autosave_preserves_next_hot_property_receipt_and_preview() {
    let exact = std::thread::current().name().unwrap().to_owned();
    if std::env::var(CHILD_ENV).ok().as_deref() != Some(exact.as_str()) {
        // Parent never enables a process-wide capture. A successful zero-test child
        // is rejected by the completion marker as well as the harness count.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &exact, "--nocapture", "--test-threads=1"])
            .env(CHILD_ENV, &exact)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "child failed\n{stdout}\n{stderr}");
        assert!(
            stdout.contains("1 passed"),
            "exact child must execute one test\n{stdout}\n{stderr}"
        );
        assert!(
            stdout.contains(COMPLETE_MARKER),
            "child did not complete QA assertions\n{stdout}\n{stderr}"
        );
        return;
    }

    let (temp, mut old) = fixture();
    let path = temp.path().join("UiClipboard.cell");
    assert!(old.close_project().error_code.is_none());
    drop(old); // Release the actual writer before formal migration.
    let command = cell_id::SystemIdGenerator.generate();
    let plan =
        pollster::block_on(cell_project::plan_desktop_format_migration(&path, command)).unwrap();
    let proof =
        pollster::block_on(cell_project::execute_desktop_format_migration(&path, &plan)).unwrap();
    assert_eq!(
        proof.direction,
        cell_project::ProjectFormatMigrationDirection::Complete
    );
    let mut controller = ProjectController::new();
    controller.provider = Some(Arc::new(
        cell_project::DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state")),
    ));
    let opened = controller.open_project(ProjectSelection::NativePath(
        path.to_string_lossy().into_owned(),
    ));
    settle(&mut controller, opened);
    let asset = create_ui(&mut controller);
    open_ui(&mut controller, asset);
    poll_until(&mut controller, "cold UI author snapshot", |controller| {
        controller
            .ui_snapshot()
            .is_some_and(|s| s.asset == asset && s.document.is_some())
    });
    // Accepted structure and its disposable full projection complete separately.
    // Avoid the legacy add helper, which assumes settle implies a new full image.
    let before_nodes: std::collections::BTreeSet<_> =
        document(&controller).nodes.keys().copied().collect();
    let before_revision = controller.ui_snapshot().unwrap().document_revision;
    let added = controller.ui_create_widget("Label", None);
    assert!(added.error_code.is_none(), "{added:?}");
    poll_until(
        &mut controller,
        "new Label structural projection",
        |controller| {
            controller.ui_snapshot().is_some_and(|s| {
                s.document_revision > before_revision
                    && s.document.as_ref().is_some_and(|doc| {
                        doc.nodes
                            .values()
                            .any(|node| !before_nodes.contains(&node.id) && node.tag == "Label")
                    })
            })
        },
    );
    let label = *document(&controller)
        .nodes
        .keys()
        .find(|node| !before_nodes.contains(node))
        .unwrap();
    assert_ne!(document(&controller).root, label);
    assert!(controller.ui_select_node(label).error_code.is_none());
    save_fixture_before_durable_operation(&mut controller);

    let (_, mut frontend) = ui_editor_frontend::document::UiDocument::new_with_theme(
        &eui::Theme::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
    );
    {
        let cold = controller.ui_snapshot().unwrap();
        assert!(
            cold.document.is_some(),
            "cold frontend binding requires the authorized full snapshot"
        );
        frontend.sync_author_with_cursor(
            cold.document.as_ref(),
            cold.document_revision,
            None,
            cold.edit_cursor,
        );
    }
    // Warm the actual worker's typed opener and the frontend outside measurement.
    let warm_before = controller.session.as_ref().unwrap().edit_cursor().unwrap();
    let warm = controller.ui_set_property("text", SemanticValue::Text("P1 warm accepted".into()));
    assert!(warm.error_code.is_none(), "{warm:?}");
    wait_property_edge(&mut controller, warm_before, label, "P1 warm accepted");
    let warm_receipt = controller
        .ui_property_receipt()
        .expect("warm real property receipt")
        .clone();
    assert!(frontend.sync_property_receipt(&warm_receipt));
    assert_eq!(
        frontend.views.preview_label_text(label).as_deref(),
        Some("P1 warm accepted")
    );
    let session = controller.session.clone().unwrap();
    let warm_cursor = session.edit_cursor().unwrap();
    let previous_pr = session.current_project_revision().unwrap();
    assert_eq!(warm_receipt.after_cursor, warm_cursor);
    assert!(controller.ui_snapshot().unwrap().dirty);

    // Drive the real due scheduler and poll_async SessionAutosaved/Preserve path.
    // No manual save is issued after the warm command.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut observed_autosave = false;
    loop {
        assert!(
            controller
                .session_recovery
                .tick_after_for_test(30_000)
                .is_none()
        );
        if let Some(outcome) = controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            observed_autosave |= outcome.status.contains("自动保存项目");
        }
        let saved = controller
            .session_recovery
            .drain_observations_for_test()
            .iter()
            .any(|s| {
                s.project == session.manifest().project_id && s.saved_through_seq >= warm_cursor.seq
            });
        if observed_autosave
            && saved
            && !controller.has_pending_operation()
            && !controller.has_pending_publication()
            && !controller.author_read_requested()
            && controller
                .ui_snapshot()
                .is_some_and(|s| !s.dirty && s.project_revision != previous_pr)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "real SessionAutosaved did not settle: observed={observed_autosave}"
        );
        std::thread::yield_now();
    }
    assert_eq!(
        session.edit_cursor().unwrap(),
        warm_cursor,
        "autosave must preserve author cursor"
    );
    assert!(
        session.history_state().unwrap().can_undo,
        "Preserve autosave must retain author history"
    );
    let published_pr = session.current_project_revision().unwrap();
    assert_ne!(published_pr, previous_pr);
    assert_eq!(
        controller.ui_snapshot().unwrap().project_revision,
        published_pr,
        "App source must rebind to the saved publication"
    );
    let before = session.edit_cursor().unwrap();
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let definition = blueprint_definition::start_definition_work_capture();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let core = cell_project::diagnostics::ProjectPerformanceCapture::start(4096);
    let hot = controller.ui_set_property("text", SemanticValue::Text("P1 after autosave".into()));
    assert!(hot.error_code.is_none(), "{hot:?}");
    wait_property_edge(&mut controller, before, label, "P1 after autosave");
    let receipt = controller
        .ui_property_receipt()
        .expect("hot real small property receipt")
        .clone();
    assert!(
        frontend.sync_property_receipt(&receipt),
        "frontend must consume the post-save accepted edge"
    );
    assert_eq!(
        frontend.views.preview_label_text(label).as_deref(),
        Some("P1 after autosave")
    );
    ui.stop();
    definition.stop();
    blueprint.stop();
    core.stop();
    let core_work = core.snapshot();
    for stage in [
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterializeRequest,
        cell_project::diagnostics::ProjectPerformanceStage::DocumentMaterialize,
        cell_project::diagnostics::ProjectPerformanceStage::TypedColdOpen,
    ] {
        assert!(
            !core_work
                .totals
                .iter()
                .any(|t| t.stage == stage && t.records > 0),
            "hot actual App must not request whole bytes or reopen typed root: {stage:?}"
        );
    }
    let ui_work = ui.snapshot().work;
    let definition_work = definition.snapshot();
    let blueprint_work = blueprint.snapshot();
    assert_eq!(receipt.before_cursor, before);
    assert_eq!(receipt.after_cursor, session.edit_cursor().unwrap());
    assert_eq!(
        receipt.after_cursor.seq,
        before.seq + 1,
        "one request must accept once without replay"
    );
    assert_eq!(receipt.after_cursor.session, before.session);
    assert_eq!(receipt.project_revision, published_pr);
    assert!(controller.ui_snapshot().unwrap().dirty);
    assert!(
        ui_work.property_prepares > 0,
        "must execute the typed property reducer: {ui_work:?}"
    );
    assert_eq!(
        (
            ui_work.cold_opens,
            ui_work.full_decodes,
            ui_work.full_encodes,
            ui_work.full_encode_measurements,
            ui_work.materializations,
            ui_work.full_layout_clones
        ),
        (0, 0, 0, 0, 0, 0),
        "hot App/frontend full work: {ui_work:?}"
    );
    assert_eq!(
        (
            definition_work.full_clone_calls,
            definition_work.full_validate_calls
        ),
        (0, 0),
        "{definition_work:?}"
    );
    assert_eq!(
        (
            blueprint_work.document_decodes,
            blueprint_work.document_encodes,
            blueprint_work.typed_decode_attempts,
            blueprint_work.typed_encode_attempts,
            blueprint_work.graph_projection_clones,
            blueprint_work.graph_projection_clone_nodes,
            blueprint_work.graph_projection_clone_edges
        ),
        (0, 0, 0, 0, 0, 0, 0),
        "{blueprint_work:?}"
    );
    println!("{COMPLETE_MARKER}");
}
