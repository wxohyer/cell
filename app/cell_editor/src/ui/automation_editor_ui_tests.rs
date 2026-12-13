//! Real socket -> Host -> canonical EUI -> retained Inspector -> Project tests.
use super::super::blueprint_tests::{create_asset, fixture, settle};
use super::*;
use crate::automation::{Automation, Request};
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const SIZE: Vec2 = Vec2::new(1440., 1000.);
fn frame(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}
fn exchange(app: &mut CellEditor, request: Request) -> Reply {
    exchange_with_frame_demand(app, request).0
}
fn exchange_with_frame_demand(app: &mut CellEditor, request: Request) -> (Reply, bool) {
    let instance = app.automation.as_ref().unwrap().instance().clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        sender
            .send(crate::automation::request(&instance, request))
            .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut needs_frame = false;
    loop {
        needs_frame |= app.service_host_work();
        if let Ok(reply) = receiver.try_recv() {
            return (reply, needs_frame);
        }
        assert!(
            Instant::now() < deadline,
            "Inspector socket did not respond"
        );
        std::thread::yield_now();
    }
}
fn finish(app: &mut CellEditor, operation: &str) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let receipt = match exchange(
            app,
            Request::Operation {
                operation: operation.into(),
            },
        ) {
            Ok(receipt) => receipt,
            Err(error) if error.code == "busy" => {
                // Same read-only retry policy as operation.wait: keep the
                // original operation ID and deadline; never resubmit input.
                assert!(Instant::now() < deadline, "Inspector read stayed busy");
                std::thread::yield_now();
                continue;
            }
            Err(error) => return Err(error),
        };
        match receipt["receipt"]["state"].as_str() {
            Some("completed") => return Ok(receipt["receipt"]["result"].clone()),
            Some("failed") => {
                return Err(serde_json::from_value(receipt["receipt"]["error"].clone()).unwrap());
            }
            Some("pending") => {}
            other => panic!("unexpected Inspector receipt {other:?}: {receipt}"),
        }
        assert!(
            Instant::now() < deadline,
            "Inspector operation stayed pending: {receipt}"
        );
        std::thread::yield_now();
    }
}
fn stage(app: &mut CellEditor, request: Request) -> String {
    let (started, mut needs_frame) = exchange_with_frame_demand(app, request);
    let started = started.unwrap();
    let operation = started["operation"].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let (receipt, requested) = exchange_with_frame_demand(
            app,
            Request::Operation {
                operation: operation.clone(),
            },
        );
        needs_frame |= requested;
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(error) if error.code == "busy" => {
                assert!(
                    Instant::now() < deadline,
                    "Inspector pending read stayed busy"
                );
                std::thread::yield_now();
                continue;
            }
            Err(error) => panic!("Inspector pending read failed: {error:?}"),
        };
        assert_eq!(receipt["receipt"]["state"], "pending", "{receipt}");
        if app.automation_editor_ui.pending.is_some() {
            assert!(
                needs_frame,
                "staging real Inspector work must wake one normal host frame"
            );
            return operation;
        }
        assert!(
            Instant::now() < deadline,
            "Inspector did not reach Host pending"
        );
        std::thread::yield_now();
    }
}
fn observe(app: &mut CellEditor) -> serde_json::Value {
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    let operation = stage(
        app,
        Request::EditorUiObserve {
            context,
            expected_generation: None,
        },
    );
    let pending = app.automation_editor_ui.pending.as_ref().unwrap();
    let admission = pending.source.request_deadline().unwrap();
    assert_eq!(
        pending.expires, admission,
        "Host must not restart admission after authorization"
    );
    frame(app);
    let observation = finish(app, &operation).unwrap();
    assert!(
        app.automation_editor_ui
            .observation
            .as_ref()
            .unwrap()
            .expires
            > admission,
        "the captured observation has an independent lease after admission"
    );
    exchange(app, Request::OperationAck { operation }).unwrap();
    observation
}
fn authority(app: &CellEditor) -> String {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let session = app.project_controller.automation_session().unwrap();
    format!(
        "{:?}",
        (
            snapshot.document.to_graph_data().unwrap(),
            snapshot.document_revision,
            snapshot.project_revision,
            snapshot.dirty,
            inspector_document_history(app),
            session.author_cursor().unwrap()
        )
    )
}
fn fixture_call() -> (tempfile::TempDir, CellEditor, blueprint_editor::NodeId) {
    let (directory, mut app, asset) = fixture();
    let project = app.project_controller.current_project_id().unwrap();
    let (_, revision, _) = app.project_controller.application_run_source().unwrap();
    let outcome = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            revision,
            destination: cell_project::ProjectEntryRef::Project { id: project },
            name: "InspectorProbe.cellfn".into(),
            bytes: include_bytes!(
                "../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
            )
            .to_vec(),
        },
    );
    settle(&mut app, Some(outcome));
    app.refresh_function_catalog().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while app.function_libraries.is_pending() {
        app.function_libraries.poll();
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|entry| entry.reference.identity.function_id == "fail")
        .unwrap();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(200., 150.),
        },
    });
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let node = snapshot
        .document
        .nodes
        .iter()
        .find(|node| {
            matches!(
                node.property,
                blueprint_editor::NodeProperty::LibraryCall(_)
            )
        })
        .unwrap()
        .id;
    let outcome = app.project_controller.blueprint_select_node(None);
    settle(&mut app, Some(outcome));
    // Establish a published baseline before testing read-only input effects.
    // Otherwise the normal quiet-time save of fixture setup can legitimately
    // change revision/dirty or make the original input Busy during the test.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert!(!app.project_controller.blueprint_snapshot().unwrap().dirty);
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Blueprint))
    );
    // The bridge observes an already visible Inspector. Opening a Blueprint
    // can leave the member list selected in the secondary sidebar.
    app.inspector_owner = InspectorOwner::Editor;
    app.show_blueprint_sidebar_view("properties");
    app.select_inspector_tab();
    frame(&mut app);
    assert!(app.tool_view_visible("properties"));
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    (directory, app, node)
}
fn selection_request(app: &CellEditor, node: blueprint_editor::NodeId) -> Request {
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    let session = app.project_controller.automation_session().unwrap();
    let view = pollster::block_on(
        session.query_domain(cell_project::ProjectDomainQuery::new(context.asset)),
    )
    .unwrap();
    let target = view
        .snapshot
        .nodes
        .into_iter()
        .find(|n| {
            blueprint_editor::parse_node_target(&n.reference)
                .is_some_and(|(_, graph, id)| graph == context.graph && id == node)
        })
        .unwrap()
        .reference;
    Request::EditorUiSelectNode { context, target }
}
fn select(app: &mut CellEditor, node: blueprint_editor::NodeId) {
    let before = authority(app);
    let request = selection_request(app, node);
    let operation = stage(app, request);
    assert_eq!(app.project_controller.blueprint_selected_node(), None);
    frame(app);
    assert!(
        matches!(
            app.automation_editor_ui.pending.as_ref().unwrap().phase,
            Phase::Finished(_)
        ),
        "selection must settle after its normal frame render, without a second OS redraw"
    );
    assert_eq!(finish(app, &operation).unwrap()["status"], "selected");
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
    assert_eq!(authority(app), before);
}

#[test]
fn real_bridge_selection_render_revalidates_original_source_and_inspector() {
    if isolated(
        "real_bridge_selection_render_revalidates_original_source_and_inspector",
        true,
    ) {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    let before = authority(&app);
    for retire_source in [false, true] {
        let request = selection_request(&app, node);
        let operation = stage(&mut app, request);
        app.editor_ui_before_input(&Default::default());
        assert!(app.editor_ui_after_frame(&UiFrame::default()));
        assert!(matches!(
            app.automation_editor_ui.pending.as_ref().unwrap().phase,
            Phase::Selected(_)
        ));
        app.declarative.apply_bindings();
        app.declarative.runtime_mut().render(SIZE);
        if retire_source {
            app.automation_editor_ui
                .pending
                .as_ref()
                .unwrap()
                .source
                .retire();
        } else {
            app.inspector_owner = InspectorOwner::ProjectBrowser;
        }
        app.editor_ui_after_selection_render();
        assert_eq!(
            finish(&mut app, &operation).unwrap_err().code,
            "stale_observation"
        );
        assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
        assert_eq!(
            authority(&app),
            before,
            "failed delivery must not compensate or replay selection"
        );
    }
}
fn perform_request(
    observation: &serde_json::Value,
    target: WidgetId,
    action: EditorUiAction,
) -> Request {
    Request::EditorUiPerform {
        context: serde_json::from_value(observation["context"].clone()).unwrap(),
        expected_generation: observation["generation"].as_str().unwrap().into(),
        target,
        action,
    }
}
fn mode_choice(observation: &serde_json::Value) -> (WidgetId, String) {
    let option = observation["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|option| option["label"] == "捕获业务错误")
        .unwrap();
    (
        serde_json::from_value(option["owner"].clone()).unwrap(),
        option["key"].as_str().unwrap().into(),
    )
}
fn button(observation: &serde_json::Value, label: &str) -> WidgetId {
    let node = observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == label)
        .unwrap();
    serde_json::from_value(node["target"].clone()).unwrap()
}
fn isolated(name: &str, write: bool) -> bool {
    if std::env::var("CELL_INSPECTOR_BRIDGE_CHILD").as_deref() == Ok(name) {
        return false;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg(format!("ui::automation_editor_ui::tests::{name}"))
        .args(["--exact", "--test-threads=1", "--nocapture"])
        .env("CELL_INSPECTOR_BRIDGE_CHILD", name)
        .env(
            "CELL_EDITOR_AUTOMATION_WRITE",
            if write { "1" } else { "0" },
        )
        .status()
        .unwrap();
    assert!(status.success(), "isolated Inspector test failed: {name}");
    true
}

#[test]
fn real_bridge_selection_draft_cancel_confirm_and_input_ack() {
    if isolated(
        "real_bridge_selection_draft_cancel_confirm_and_input_ack",
        true,
    ) {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    select(&mut app, node);
    let before = authority(&app);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    assert!(key.starts_with("declaration/"));
    let guessed = exchange(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue {
                value: "capture_business".into(),
            },
        ),
    )
    .unwrap();
    assert_eq!(
        finish(&mut app, guessed["operation"].as_str().unwrap())
            .unwrap_err()
            .code,
        "invalid_target"
    );
    assert_eq!(authority(&app), before);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    assert!(
        !app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(authority(&app), before);
    for _ in 0..4 {
        let pending = exchange(
            &mut app,
            Request::Operation {
                operation: operation.clone(),
            },
        )
        .unwrap();
        assert_eq!(pending["receipt"], serde_json::json!({"state":"pending"}));
        assert!(!pending["retry_safe"].as_bool().unwrap());
    }
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(Vec2::new(1., 1.));
    let ui = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(ui, SIZE);
    assert!(matches!(
        app.automation_editor_ui.pending.as_ref().unwrap().phase,
        Phase::Finished(_)
    ));
    assert!(!app.automation_editor_ui.needs_frame());
    assert_eq!(
        finish(&mut app, &operation).unwrap_err().code,
        "input_conflict"
    );
    assert!(
        !app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(authority(&app), before);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    frame(&mut app);
    assert_eq!(
        finish(&mut app, &operation).unwrap()["status"],
        "ui_consumed"
    );
    assert!(
        app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(authority(&app), before);
    let draft = observe(&mut app);
    let operation = stage(
        &mut app,
        perform_request(&draft, button(&draft, "取消"), EditorUiAction::Activate),
    );
    frame(&mut app);
    finish(&mut app, &operation).unwrap();
    assert_eq!(authority(&app), before);
    assert!(
        !app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    // Cancelling disables the focused button. Let EUI retire its focus
    // before capturing the next independent SetValue observation.
    frame(&mut app);
    assert_eq!(authority(&app), before);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    frame(&mut app);
    finish(&mut app, &operation).unwrap();
    let draft = observe(&mut app);
    let operation = stage(
        &mut app,
        perform_request(&draft, button(&draft, "确认模式"), EditorUiAction::Activate),
    );
    frame(&mut app);
    let consumed = finish(&mut app, &operation).unwrap();
    assert_eq!(consumed["author_acceptance"], "not_reported");
    settle(&mut app, None);
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let blueprint_editor::NodeProperty::LibraryCall(property) = &graph.node(node).unwrap().property
    else {
        panic!()
    };
    assert_eq!(
        property.error_mode,
        blueprint_editor::LibraryErrorMode::CaptureBusiness
    );
    assert_ne!(authority(&app), before);
    assert_eq!(
        finish(&mut app, &operation).unwrap()["status"],
        "ui_consumed",
        "a confirmed author cursor change must not erase the original input result"
    );
}

#[test]
fn real_bridge_readonly_source_and_sensitive_projection_are_bounded() {
    if isolated(
        "real_bridge_readonly_source_and_sensitive_projection_are_bounded",
        false,
    ) {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    select(&mut app, node);
    let before = authority(&app);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let denied = exchange(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    assert_eq!(denied.unwrap_err().code, "permission_denied");
    assert_eq!(authority(&app), before);
    let observation = app.automation_editor_ui.observation.as_mut().unwrap();
    let control = observation
        .snapshot
        .nodes
        .iter_mut()
        .find(|n| n.id == choice)
        .unwrap();
    control.semantics.sensitive = true;
    control.semantics.value = Some("secret-owned-value".into());
    control.semantics.text_selection = Some((1, 2));
    for option in &mut observation.snapshot.options {
        if option.owner == choice {
            option.key = "secret-owned-key".into();
            option.label = "secret-owned-option".into();
        }
    }
    let value = observation_value(observation);
    assert!(!value.to_string().contains("secret-owned"));
    let control = value["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["target"] == serde_json::json!(choice))
        .unwrap();
    assert!(control["value"].is_null());
    assert!(control["text_selection"].is_null());
    let source = observation.source.clone();
    assert!(
        source.is_live(),
        "ACK must keep the actual observation lease live"
    );
    observation.expires = Instant::now() - Duration::from_secs(1);
    let guard = app.editor_ui_guard_state();
    *app.automation_editor_ui.guard_state.borrow_mut() = Some(guard);
    app.service_host_work();
    assert!(app.automation_editor_ui.observation.is_none());
    assert!(app.automation_editor_ui.guard_state.borrow().is_none());
    assert!(
        !source.is_live(),
        "expired observation authority must retire"
    );
    assert_eq!(authority(&app), before);
}

#[test]
fn real_bridge_stale_selection_expiry_and_retiring_do_not_replay() {
    if isolated(
        "real_bridge_stale_selection_expiry_and_retiring_do_not_replay",
        true,
    ) {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    select(&mut app, node);
    let before = authority(&app);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    let outcome = app.project_controller.blueprint_select_node(None);
    app.apply_project_outcome(outcome);
    frame(&mut app);
    assert!(finish(&mut app, &operation).is_err());
    assert_eq!(authority(&app), before);
    select(&mut app, node);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    app.automation_editor_ui.pending.as_mut().unwrap().expires =
        Instant::now() - Duration::from_secs(1);
    assert!(finish(&mut app, &operation).is_err());
    frame(&mut app);
    assert!(
        !app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(authority(&app), before);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    let operation = stage(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    );
    // Pause between the real Host final gate and EUI consumption to test cancellation.
    app.editor_ui_before_input(&Default::default());
    assert!(matches!(
        app.automation_editor_ui.pending.as_ref().unwrap().phase,
        Phase::Queued(_)
    ));
    let sequence = app.automation_editor_ui.pending.as_ref().unwrap().sequence;
    app.editor_ui_retire(&operation, sequence).unwrap();
    assert!(matches!(
        app.automation_editor_ui.pending.as_ref().unwrap().phase,
        Phase::Retiring(_)
    ));
    assert_eq!(
        app.editor_ui_poll(&operation, sequence).unwrap()["editor_ui_pending"],
        true
    );
    let unrelated = UiFrame::default();
    app.editor_ui_after_frame(&unrelated);
    assert!(matches!(
        app.automation_editor_ui.pending.as_ref().unwrap().phase,
        Phase::Retiring(_)
    ));
    frame(&mut app);
    assert!(finish(&mut app, &operation).is_err());
    assert!(
        !app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(authority(&app), before);
    let replay = exchange(
        &mut app,
        perform_request(&observation, choice, EditorUiAction::Focus),
    )
    .unwrap();
    assert!(finish(&mut app, replay["operation"].as_str().unwrap()).is_err());
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    let operation = stage(
        &mut app,
        Request::EditorUiObserve {
            context,
            expected_generation: None,
        },
    );
    app.editor_ui_before_input(&Default::default());
    assert!(matches!(
        app.automation_editor_ui.pending.as_ref().unwrap().phase,
        Phase::ReadyAfterFrame
    ));
    let prior = app
        .automation_editor_ui
        .observation
        .as_ref()
        .map(|o| o.generation.clone());
    app.automation_editor_ui.pending.as_mut().unwrap().expires =
        Instant::now() - Duration::from_secs(1);
    app.editor_ui_after_frame(&UiFrame::default());
    assert!(finish(&mut app, &operation).is_err());
    assert_eq!(
        app.automation_editor_ui
            .observation
            .as_ref()
            .map(|o| o.generation.clone()),
        prior,
        "an expired request cannot mint a fresh observation at after-frame capture"
    );
    assert_eq!(authority(&app), before);
}

#[test]
fn real_ui_test_focus_mask_rejects_inspector_observe_and_perform() {
    if isolated(
        "real_ui_test_focus_mask_rejects_inspector_observe_and_perform",
        true,
    ) {
        return;
    }
    let (_directory, mut app, node) = fixture_call();
    let ui = create_asset(
        &mut app,
        crate::project_controller::ProjectAssetTemplate::Ui,
    );
    settle(&mut app, None);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    select(&mut app, node);
    let before = authority(&app);
    let observation = observe(&mut app);
    let (choice, key) = mode_choice(&observation);
    app.start_application_ui_test(ui).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while app.application_run_ui.ui_test_window.is_none() {
        app.service_host_work();
        frame(&mut app);
        assert!(
            Instant::now() < deadline,
            "actual UI test did not install its input mask: {}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    frame(&mut app);
    assert!(app.ui_behavior_test_running());
    assert!(
        app.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .iter()
            .any(|entry| {
                entry.owner == app.ids.ui_test_layer
                    && entry.focus_scope
                    && entry.pointer_policy == eui::OverlayPointerPolicy::PassThrough
            }),
        "the real UI test uses a keyboard focus fence despite pass-through pointers"
    );
    let context = edit_context_to_ui(app.project_controller.blueprint_edit_context().unwrap());
    let started = exchange(
        &mut app,
        Request::EditorUiObserve {
            context,
            expected_generation: None,
        },
    )
    .unwrap();
    frame(&mut app);
    assert!(finish(&mut app, started["operation"].as_str().unwrap()).is_err());
    let started = exchange(
        &mut app,
        perform_request(
            &observation,
            choice,
            EditorUiAction::SetValue { value: key },
        ),
    )
    .unwrap();
    assert!(finish(&mut app, started["operation"].as_str().unwrap()).is_err());
    assert_eq!(authority(&app), before);
    assert!(
        !app.inspector_host
            .blueprint
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
}
