//! GUI accessibility and native protocol operate on the same retained preview.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::automation::{Automation, BridgeError, PreviewAction, Reply, Request};
use crate::project_controller::ProjectAssetTemplate;
use cell_semantics::SemanticValue;
use eui::{SemanticsAction, SemanticsActionRequest};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use ui_editor::author_commands::UiPropertyEdit;
use ui_editor_frontend::author_view::UiAuthorMode;

const PREVIEW_SIZE: Vec2 = Vec2::new(1440., 1000.);

fn wait_author_source(app: &mut CellEditor) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.service_host_work();
        match app.project_controller.application_run_install_source() {
            Ok((session, ..))
                if !app.project_controller.background_read_in_flight_for_test()
                    && !app.project_controller.has_pending_publication() =>
            {
                match session.author_cursor() {
                    Ok(_) => return,
                    Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {}
                    Err(error) => panic!("author cursor unavailable: {error}"),
                }
            }
            Ok(_) => {}
            Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {}
            Err(error) => panic!("author source unavailable: {error}"),
        }
        assert!(
            Instant::now() < deadline,
            "author source stayed busy: {}",
            app.project_controller.source_busy_observation_for_test()
        );
        next_gui_frame(app);
        std::thread::yield_now();
    }
}

fn prepare_real_logic(app: &mut CellEditor, asset: db::AssetId, template: ProjectAssetTemplate) {
    if template == ProjectAssetTemplate::Ui {
        let outcome = app.project_controller.ui_create_widget("Button", None);
        settle(app, Some(outcome));
        super::ui_behavior_tests::ensure_event(app, asset, "Button", "ui.activate");
        app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Layout)
            .unwrap();
    } else {
        app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
            .unwrap();
        settle(app, None);
        let outcome = app.project_controller.ensure_spatial_ready_handler();
        settle(app, Some(outcome));
        app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Layout)
            .unwrap();
    }
    settle(app, None);
    wait_author_source(app);
}

#[test]
fn bridge_logic_mode_fit_and_zoom_follow_exact_ui_scene_prefab_author_surface() {
    use crate::automation::{EditorMode, ViewIntent};
    let (_directory, mut app, _) = fixture();
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    for template in [
        ProjectAssetTemplate::Ui,
        ProjectAssetTemplate::Scene,
        ProjectAssetTemplate::Prefab,
    ] {
        let asset = create_asset(&mut app, template);
        run(
            &mut app,
            Request::View {
                intent: ViewIntent::ActivateDocument { asset },
            },
        )
        .unwrap();
        settle(&mut app, None);
        let expected_kind = match template {
            ProjectAssetTemplate::Ui => EditorKind::Ui,
            ProjectAssetTemplate::Scene => EditorKind::Scene,
            ProjectAssetTemplate::Prefab => EditorKind::Prefab,
            _ => unreachable!(),
        };
        assert_eq!(
            app.project_controller.active_document(),
            Some((asset, expected_kind))
        );
        prepare_real_logic(&mut app, asset, template);
        let session = app.project_controller.automation_session().unwrap();
        let before = super::ui_behavior_tests::author(&app, asset);
        let history = session.history_state().unwrap();
        let cursor = session.author_cursor().unwrap();
        eprintln!(
            "Bridge Logic fixture template={template:?} intended_asset={asset} active={:?} graph_target={:?} edit_context={:?} nodes={:?}",
            app.project_controller.active_document(),
            app.project_controller.blueprint_graph_target(),
            app.project_controller.blueprint_edit_context(),
            app.project_controller
                .blueprint_snapshot()
                .map(|snapshot| snapshot.document.nodes.len())
        );
        run(
            &mut app,
            Request::View {
                intent: ViewIntent::SetMode {
                    asset,
                    mode: EditorMode::Logic,
                },
            },
        )
        .unwrap();
        settle(&mut app, None);
        assert!(app.author_surface_is_blueprint());
        assert_eq!(
            exchange(&mut app, Request::State).unwrap()["active_view"]["surface"],
            "Logic"
        );
        run(
            &mut app,
            Request::View {
                intent: ViewIntent::SetZoom {
                    asset,
                    factor: 1.75,
                },
            },
        )
        .unwrap();
        next_gui_frame(&mut app);
        assert!(
            (app.blueprint_views.zoom_factor() - 1.75).abs() < 0.001,
            "template={template:?} asset={asset} zoom={} requested={:?} geometry={:?} graph_target={:?} edit_context={:?} graph_nodes={:?} pending={}",
            app.blueprint_views.zoom_factor(),
            app.blueprint_views.requested_zoom_factor(),
            app.blueprint_views.canvas_geometry(),
            app.project_controller.blueprint_graph_target(),
            app.project_controller.blueprint_edit_context(),
            app.project_controller
                .blueprint_snapshot()
                .map(|snapshot| snapshot.document.nodes.len()),
            app.project_controller.source_busy_observation_for_test()
        );
        assert_eq!(
            exchange(&mut app, Request::State).unwrap()["active_view"]["zoom_factor"],
            1.75
        );
        run(
            &mut app,
            Request::View {
                intent: ViewIntent::Fit { asset },
            },
        )
        .unwrap();
        run(
            &mut app,
            Request::View {
                intent: ViewIntent::SetMode {
                    asset,
                    mode: EditorMode::Design,
                },
            },
        )
        .unwrap();
        settle(&mut app, None);
        assert!(!app.author_surface_is_blueprint());
        assert_eq!(
            exchange(&mut app, Request::State).unwrap()["active_view"]["surface"],
            "Layout"
        );
        if template != ProjectAssetTemplate::Ui {
            assert_eq!(
                run(
                    &mut app,
                    Request::View {
                        intent: ViewIntent::Fit { asset }
                    }
                )
                .unwrap_err()
                .code,
                "unsupported"
            );
            assert_eq!(
                run(
                    &mut app,
                    Request::View {
                        intent: ViewIntent::SetZoom { asset, factor: 2. }
                    }
                )
                .unwrap_err()
                .code,
                "unsupported"
            );
            assert_eq!(
                run(
                    &mut app,
                    Request::View {
                        intent: ViewIntent::SetMode {
                            asset,
                            mode: EditorMode::Preview
                        }
                    }
                )
                .unwrap_err()
                .code,
                "unsupported"
            );
        }
        assert_eq!(super::ui_behavior_tests::author(&app, asset), before);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(session.author_cursor().unwrap(), cursor);
    }
    let foreign = create_asset(&mut app, ProjectAssetTemplate::Scene);
    let blueprint = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    run(
        &mut app,
        Request::View {
            intent: ViewIntent::ActivateDocument { asset: blueprint },
        },
    )
    .unwrap();
    settle(&mut app, None);
    for asset in [foreign, blueprint] {
        assert_eq!(
            run(
                &mut app,
                Request::View {
                    intent: ViewIntent::SetMode {
                        asset,
                        mode: EditorMode::Logic
                    }
                }
            )
            .unwrap_err()
            .code,
            "unsupported"
        );
        assert_eq!(
            app.project_controller.active_document(),
            Some((blueprint, EditorKind::Blueprint))
        );
    }
}

#[test]
fn bridge_logic_navigation_preserves_live_ui_run_and_preview_uses_original_run_gate() {
    use crate::automation::{EditorMode, ViewIntent};
    let (_directory, mut app, _) = fixture();
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    run(
        &mut app,
        Request::View {
            intent: ViewIntent::ActivateDocument { asset },
        },
    )
    .unwrap();
    settle(&mut app, None);
    prepare_real_logic(&mut app, asset, ProjectAssetTemplate::Ui);
    wait_author_source(&mut app);
    super::ui_behavior_tests::start_current_ui(&mut app);
    wait_author_source(&mut app);
    let identity = super::ui_behavior_tests::identity(&app);
    let before = super::ui_behavior_tests::author(&app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    for mode in [EditorMode::Logic, EditorMode::Design] {
        run(
            &mut app,
            Request::View {
                intent: ViewIntent::SetMode { asset, mode },
            },
        )
        .unwrap();
        settle(&mut app, None);
        assert_eq!(super::ui_behavior_tests::identity(&app), identity);
    }
    let rejected = run(
        &mut app,
        Request::View {
            intent: ViewIntent::SetMode {
                asset,
                mode: EditorMode::Preview,
            },
        },
    )
    .unwrap_err();
    assert_eq!(
        rejected.code,
        "view_blocked",
        "{rejected:?}; {}",
        app.project_controller.source_busy_observation_for_test()
    );
    assert_eq!(super::ui_behavior_tests::identity(&app), identity);
    assert_eq!(super::ui_behavior_tests::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    app.stop_application_run();
}
fn preview_fixture(
    password: bool,
) -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    ui_editor::UiNodeId,
) {
    let (temporary, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let created = app.project_controller.ui_create_widget("TextInput", None);
    settle(&mut app, Some(created));
    let source = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "TextInput")
        .unwrap()
        .id;
    let edits = vec![
        UiPropertyEdit {
            node: source,
            property: "attribute.placeholder".into(),
            value: SemanticValue::Text("runtime-account".into()),
        },
        UiPropertyEdit {
            node: source,
            property: "attribute.password".into(),
            value: SemanticValue::Text(password.to_string()),
        },
    ];
    let configured = app.project_controller.ui_set_properties(edits);
    settle(&mut app, Some(configured));
    let views = app.editor_documents.active_ui_views().unwrap();
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    views.invalidate_changed_views(app.declarative.runtime_mut().scene_mut());
    settle(&mut app, None);
    let mut activated = input::UiInputCollector::default();
    activated.focus_gained();
    let frame = app.update(&activated.next_frame_with_delta(None, 0.), PREVIEW_SIZE);
    app.process_frame(frame, PREVIEW_SIZE);
    app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    (temporary, app, asset, source)
}
fn exchange(app: &mut CellEditor, request: Request) -> Reply {
    let instance = app.automation.as_ref().unwrap().instance().clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        sender
            .send(crate::automation::request(&instance, request))
            .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.service_host_work();
        if let Ok(reply) = receiver.try_recv() {
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "preview transport request timed out"
        );
        std::thread::yield_now();
    }
}
fn run(app: &mut CellEditor, request: Request) -> Reply {
    let diagnostic = match &request {
        Request::View { intent } => Some(format!("{intent:?}")),
        _ => None,
    };
    if matches!(request, Request::View { .. }) {
        wait_author_source(app);
    }
    let started = exchange(app, request).map_err(|error| {
        eprintln!(
            "Bridge admission rejected intent={diagnostic:?} error={error:?}; {}",
            app.project_controller.source_busy_observation_for_test()
        );
        error
    })?;
    let Some(operation) = started["operation"].as_str() else {
        return Ok(started);
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let receipt = match exchange(
            app,
            Request::Operation {
                operation: operation.into(),
            },
        ) {
            Ok(receipt) => receipt,
            Err(error) if error.code == "busy" => {
                assert!(
                    Instant::now() < deadline,
                    "original view operation {operation} receipt stayed busy: {error:?}"
                );
                std::thread::yield_now();
                continue;
            }
            Err(error) => return Err(error),
        };
        match receipt["receipt"]["state"].as_str().unwrap() {
            "completed" => return Ok(receipt["receipt"]["result"].clone()),
            "failed" => {
                let error =
                    serde_json::from_value::<BridgeError>(receipt["receipt"]["error"].clone())
                        .unwrap();
                eprintln!(
                    "Bridge original operation={operation} terminal rejected intent={diagnostic:?} error={error:?}; active={:?}; {}",
                    app.project_controller.active_document(),
                    app.project_controller.source_busy_observation_for_test()
                );
                return Err(error);
            }
            "pending" => {}
            state => panic!("unexpected receipt {state}: {receipt}"),
        }
        assert!(
            Instant::now() < deadline,
            "preview operation remained pending"
        );
    }
}
fn observe(app: &mut CellEditor) -> serde_json::Value {
    run(
        app,
        Request::PreviewObserve {
            expected_generation: None,
        },
    )
    .unwrap()
}
fn source_node(observation: &serde_json::Value, source: ui_editor::UiNodeId) -> &serde_json::Value {
    let source = serde_json::to_value(source).unwrap();
    observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["source"] == source)
        .unwrap()
}
fn perform_request(
    asset: db::AssetId,
    observation: &serde_json::Value,
    source: ui_editor::UiNodeId,
    action: PreviewAction,
) -> Request {
    Request::PreviewPerform {
        asset,
        expected_generation: observation["generation"].as_str().unwrap().into(),
        target: serde_json::from_value(source_node(observation, source)["target"].clone()).unwrap(),
        action,
    }
}
fn gui_target(app: &CellEditor) -> WidgetId {
    fn find(node: &eui::SemanticsNode) -> Option<WidgetId> {
        if node.semantics.label.as_deref() == Some("runtime-account")
            && node.semantics.role == eui::SemanticsRole::TextInput
        {
            return Some(node.id);
        }
        node.children.iter().find_map(find)
    }
    find(&app.declarative.runtime().scene().semantics_tree().unwrap()).unwrap()
}
fn next_gui_frame(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), PREVIEW_SIZE);
    app.process_frame(frame, PREVIEW_SIZE);
}

#[test]
fn gui_proxy_and_protocol_set_value_share_runtime_and_never_author_history() {
    let (_temporary, mut app, asset, source) = preview_fixture(false);
    let session = app.project_controller.automation_session().unwrap();
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    let history = session.history_state().unwrap();
    let target = gui_target(&app);
    app.declarative
        .runtime_mut()
        .perform_semantics_action_after_input(
            SemanticsActionRequest {
                target,
                action: SemanticsAction::SetValue("GUI 值".into()),
            },
            0,
        );
    next_gui_frame(&mut app);
    let from_gui = observe(&mut app);
    assert_eq!(source_node(&from_gui, source)["value"], "GUI 值");
    let request = perform_request(
        asset,
        &from_gui,
        source,
        PreviewAction::SetValue {
            value: "协议值".into(),
        },
    );
    let from_protocol = run(&mut app, request).unwrap();
    next_gui_frame(&mut app);
    let canvas = app
        .editor_documents
        .active_ui_views()
        .unwrap()
        .canvas_widget_id(app.declarative.runtime().scene())
        .unwrap();
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas),
        "protocol runtime input must transfer outer keyboard focus into the preview"
    );
    assert_eq!(source_node(&from_protocol, source)["value"], "协议值");
    assert_eq!(session.history_state().unwrap(), history);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.document, before.document);
    assert_eq!(after.dirty, before.dirty);
}

#[test]
fn protected_preview_value_and_selection_never_escape_observation_or_debug() {
    let (_temporary, mut app, asset, source) = preview_fixture(true);
    let before = observe(&mut app);
    let secret = "only-runtime-密碼👩‍💻";
    let request = perform_request(
        asset,
        &before,
        source,
        PreviewAction::SetValue {
            value: secret.into(),
        },
    );
    assert!(!format!("{request:?}").contains(secret));
    let after = run(&mut app, request).unwrap();
    let node = source_node(&after, source);
    assert_eq!(node["sensitive"], true);
    assert!(node["value"].is_null() && node["text_selection"].is_null());
    assert!(
        !node["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "SetTextSelection")
    );
    assert!(!serde_json::to_string(&after).unwrap().contains(secret));
    assert!(!format!("{:?}", app.declarative.runtime().scene().semantics_tree()).contains(secret));
    let selection = perform_request(
        asset,
        &after,
        source,
        PreviewAction::SetTextSelection {
            anchor: 0,
            focus: 1,
        },
    );
    assert!(run(&mut app, selection).is_err());
    let history = app
        .project_controller
        .automation_session()
        .unwrap()
        .history_state()
        .unwrap();
    let repeated = perform_request(
        asset,
        &after,
        source,
        PreviewAction::SetValue {
            value: secret.into(),
        },
    );
    let repeated = run(&mut app, repeated).unwrap();
    assert_ne!(
        repeated["generation"], after["generation"],
        "an accepted protected SetValue must rotate the lease even when its value is unchanged"
    );
    assert_eq!(
        app.project_controller
            .automation_session()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
    next_gui_frame(&mut app);
    let before_keyboard = observe(&mut app);
    let mut input = input::UiInputCollector::default();
    input.insert_text("追加");
    let frame = app.update(&input.next_frame_with_delta(None, 0.), PREVIEW_SIZE);
    app.process_frame(frame, PREVIEW_SIZE);
    let after_keyboard = observe(&mut app);
    assert_ne!(
        after_keyboard["generation"], before_keyboard["generation"],
        "GUI text transactions must retire a protected lease without hashing secret edit revisions"
    );
    assert!(
        !serde_json::to_string(&after_keyboard)
            .unwrap()
            .contains(secret)
    );
    assert_eq!(
        app.project_controller
            .automation_session()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}

#[test]
fn outer_chrome_targets_overlay_and_unfocused_host_are_rejected() {
    let (_temporary, mut app, asset, source) = preview_fixture(false);
    let observation = observe(&mut app);
    let mut outside = perform_request(
        asset,
        &observation,
        source,
        PreviewAction::SetValue {
            value: "must not enter chrome".into(),
        },
    );
    if let Request::PreviewPerform { target, .. } = &mut outside {
        *target = app.ids.project_name_input;
    }
    assert!(run(&mut app, outside).is_err());
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_modal, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Modal>()
                .unwrap()
                .set_visible(true)
        });
    next_gui_frame(&mut app);
    assert!(
        !app.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .is_empty()
    );
    let blocked = observe(&mut app);
    assert_eq!(blocked["interaction_blocked"], true);
    assert!(
        source_node(&blocked, source)["actions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let request = perform_request(
        asset,
        &blocked,
        source,
        PreviewAction::SetValue {
            value: "blocked".into(),
        },
    );
    assert!(run(&mut app, request).is_err());
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_modal, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Modal>()
                .unwrap()
                .set_visible(false)
        });
    next_gui_frame(&mut app);
    let mut input = input::UiInputCollector::default();
    input.focus_lost();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), PREVIEW_SIZE);
    app.process_frame(frame, PREVIEW_SIZE);
    let unfocused = observe(&mut app);
    assert_eq!(unfocused["host_window_focused"], false);
    let request = perform_request(
        asset,
        &unfocused,
        source,
        PreviewAction::SetValue {
            value: "unfocused".into(),
        },
    );
    assert!(run(&mut app, request).is_err());
}

#[test]
fn outer_zoom_and_document_switch_retire_observation_leases() {
    let (_temporary, mut app, asset, source) = preview_fixture(false);
    let before = observe(&mut app);
    let views = app.editor_documents.active_ui_views().unwrap();
    views.set_zoom_factor(1.75);
    views.invalidate_changed_views(app.declarative.runtime_mut().scene_mut());
    next_gui_frame(&mut app);
    let zoomed = observe(&mut app);
    let state = run(&mut app, Request::State).unwrap();
    assert_eq!(state["active_view"]["mode"], "Preview");
    assert_eq!(state["active_view"]["zoom_factor"], 1.75);
    assert_ne!(
        zoomed["generation"], before["generation"],
        "outer geometry must bind the lease supplied with window coordinates"
    );
    let old = perform_request(
        asset,
        &before,
        source,
        PreviewAction::SetValue {
            value: "stale zoom".into(),
        },
    );
    assert!(run(&mut app, old).is_err());
    let other = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, other);
    let retired = perform_request(
        asset,
        &zoomed,
        source,
        PreviewAction::SetValue {
            value: "old document".into(),
        },
    );
    assert!(run(&mut app, retired).is_err());
}
