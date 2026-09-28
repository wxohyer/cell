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
    let started = exchange(app, request)?;
    let Some(operation) = started["operation"].as_str() else {
        return Ok(started);
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let receipt = exchange(
            app,
            Request::Operation {
                operation: operation.into(),
            },
        )?;
        match receipt["receipt"]["state"].as_str().unwrap() {
            "completed" => return Ok(receipt["receipt"]["result"].clone()),
            "failed" => {
                return Err(serde_json::from_value::<BridgeError>(
                    receipt["receipt"]["error"].clone(),
                )
                .unwrap());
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
