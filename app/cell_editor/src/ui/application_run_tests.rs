//! Application Control against a real CellEditor and its native ProjectSession.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::camera_controller_tests::settle as settle_scene_preview;
use super::*;
use crate::project_controller::ProjectAssetTemplate;
use cell_player::scene::execution::SceneRenderSource;
use cell_project::{ProjectAuthorDocumentRequest, ProjectSessionHandle};
use cell_runtime::RunState;
use cell_storage::OperationContext;
use eui::{UiAction, UiActionKind, UiActionValue, UiSelectionKey};
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};
const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn ui_main() -> (tempfile::TempDir, CellEditor, db::AssetId, db::AssetId) {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectLifecycleCommands, ProjectLocator,
    };

    // New UI assets include a behavior by default. Seed a genuinely static UI
    // through the document creation contract so the no-instance path is exercised.
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("blueprint.cell");
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("setup"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    let ui = SystemIdGenerator.generate();
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut layout = adapter
        .decode_layout(&adapter.create_layout_document(ui).unwrap())
        .unwrap();
    layout.attachment = None;
    drop(
        pollster::block_on(
            ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                ProjectCreateRequest {
                    name: "Static UI".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![db::AssetImport {
                        id: ui,
                        kind: db::AssetKind::Custom("ui".into()),
                        path: db::AssetPath::new("Static.eui").unwrap(),
                        display_name: "Static".into(),
                        tags: Default::default(),
                        message: "Static UI fixture".into(),
                        bytes: adapter.encode_layout(&layout).unwrap(),
                    }],
                },
            ),
        )
        .unwrap(),
    );
    let mut app = super::blueprint_tests::app(&temp);
    let opened = app
        .project_controller
        .open_project(crate::command::ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
    settle(&mut app, Some(opened));
    let other = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, ui);
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: ui.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    assert!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .attachment
            .is_none()
    );
    (temp, app, ui, other)
}
fn port(app: &CellEditor) -> ProjectSessionHandle {
    app.project_controller.application_run_source().unwrap().0
}
fn document_history(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
) -> cell_project::ProjectHistoryState {
    let documents = session.document_session().unwrap();
    let snapshot = documents.current_open_document(asset).unwrap();
    documents.document_history(snapshot.baseline).unwrap()
}

fn author(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
) -> cell_project::ProjectAuthorDocument {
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
fn frame(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}
fn completion(app: &mut CellEditor) -> mpsc::Receiver<()> {
    let (sender, receiver) = mpsc::channel();
    app.application_run_ui
        .tasks
        .set_completion_waker(Some(Arc::new(move || {
            let _ = sender.send(());
        })));
    receiver
}
pub(super) fn start(app: &mut CellEditor) {
    let ready = completion(app);
    app.start_application_run().unwrap();
    ready
        .recv_timeout(Duration::from_secs(30))
        .expect("run resolver completion");
    frame(app);
    assert!(
        app.application_run_ui.shared.borrow().is_some(),
        "{}",
        app.application_run_ui.status
    );
}
fn run_id(app: &CellEditor) -> ::blueprint::RunId {
    app.application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .run
}

#[test]
fn blueprint_graph_trial_routes_only_fresh_focused_input_edges() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use blueprint_editor::{
        BlueprintInput, BlueprintInputEvent, BlueprintInputModifiers, BlueprintInputPhase,
        BlueprintKey, BlueprintMouseButton,
    };
    use input::{UiGesture, UiGesturePhase, UiInputCollector, UiInputKey};
    use winit::keyboard::ModifiersState as M;

    let (_temporary, mut app, asset) = fixture();
    for binding in [
        BlueprintInputEvent {
            input: BlueprintInput::Keyboard(BlueprintKey::K),
            phase: BlueprintInputPhase::Pressed,
            modifiers: Default::default(),
        },
        BlueprintInputEvent {
            input: BlueprintInput::Keyboard(BlueprintKey::K),
            phase: BlueprintInputPhase::Released,
            modifiers: Default::default(),
        },
        BlueprintInputEvent {
            input: BlueprintInput::Keyboard(BlueprintKey::K),
            phase: BlueprintInputPhase::Pressed,
            modifiers: BlueprintInputModifiers {
                command: true,
                shift: true,
                ..Default::default()
            },
        },
        BlueprintInputEvent {
            input: BlueprintInput::Mouse(BlueprintMouseButton::Middle),
            phase: BlueprintInputPhase::Released,
            modifiers: BlueprintInputModifiers {
                control: true,
                alt: true,
                ..Default::default()
            },
        },
        BlueprintInputEvent {
            input: BlueprintInput::Mouse(BlueprintMouseButton::Secondary),
            phase: BlueprintInputPhase::Pressed,
            modifiers: Default::default(),
        },
        BlueprintInputEvent {
            input: BlueprintInput::Mouse(BlueprintMouseButton::Secondary),
            phase: BlueprintInputPhase::Released,
            modifiers: Default::default(),
        },
    ] {
        app.apply_blueprint_action(BlueprintEditAction {
            context: app.project_controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::CreateKeyEvent {
                binding,
                position: Vec2::new(300., 80.),
            },
        });
        settle(&mut app, None);
    }
    for gesture in [
        blueprint_editor::BlueprintGesture::Pinch,
        blueprint_editor::BlueprintGesture::Rotate,
    ] {
        app.apply_blueprint_action(BlueprintEditAction {
            context: app.project_controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::CreateInputEvent {
                input: BlueprintInput::Gesture(gesture),
                position: Vec2::new(300., 80.),
            },
        });
        settle(&mut app, None);
    }
    let session = port(&app);
    let before = author(&session, asset);
    let cursor = session.author_cursor().unwrap();
    let author_canvas = app.blueprint_views.debug_canvas_widget().unwrap();
    let mut expected_nodes: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
    expected_nodes.sort_unstable();

    let ready = completion(&mut app);
    app.try_current_graph().unwrap();
    ready
        .recv_timeout(Duration::from_secs(30))
        .expect("graph trial preparation");
    frame(&mut app);
    frame(&mut app);
    let state = |app: &CellEditor| {
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
    };
    assert_eq!(state(&app).state, RunState::Running);
    assert_eq!(state(&app).queued_events, 0);
    let run_view = app.application_run_ui.view.unwrap();
    let canvas = app.application_run_ui.graph_trial_canvas.as_ref().unwrap();
    assert_ne!(run_view, author_canvas);
    assert_eq!(canvas.views.debug_canvas_widget(), Some(run_view));
    assert_eq!(canvas.views.debug_node_ids(), expected_nodes);
    assert_eq!(canvas.views.operation_owner_context(), None);
    let scene = app.declarative.runtime().scene();
    let title = scene
        .with_widget(app.ids.workbench, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            workbench.region_bounds(WorkbenchRegion::TitleBar)
        })
        .unwrap();
    let point = scene
        .with_widget(run_view, |widget| {
            let bounds = widget.bounds();
            assert_eq!(bounds.min, Vec2::new(0., title.max.y));
            assert_eq!(bounds.max, SIZE);
            assert_eq!(widget.semantics().label.as_deref(), Some("Blueprint 画布"));
            bounds.max - Vec2::new(120., 100.)
        })
        .unwrap();
    assert_eq!(scene.focused_widget(), Some(run_view));

    let mut input = UiInputCollector::default();
    let deliver = |app: &mut CellEditor, input: &mut UiInputCollector| {
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        let queued = state(app).queued_events;
        app.process_frame(frame, SIZE);
        queued
    };
    let key = UiInputKey::Character("K".into());
    input.focus_gained();
    input.key_input(key.clone(), true, false);
    input.key_input(key.clone(), true, true);
    input.key_input(key.clone(), false, false);
    assert_eq!(deliver(&mut app, &mut input), 2);
    frame(&mut app);
    frame(&mut app);
    let trace = app
        .application_run_ui
        .graph_trial_canvas
        .as_ref()
        .unwrap()
        .last_trace;
    assert!(
        trace.is_some(),
        "the visible graph projects actual execution"
    );

    input.modifiers_changed(M::CONTROL | M::SHIFT);
    input.key_input(key.clone(), true, false);
    input.key_input(key.clone(), false, false);
    assert_eq!(deliver(&mut app, &mut input), 0);

    input.modifiers_changed(M::SUPER | M::SHIFT);
    input.key_input(key.clone(), true, false);
    input.key_input(key.clone(), true, true);
    input.key_input(key.clone(), false, false);
    assert_eq!(deliver(&mut app, &mut input), 1);
    frame(&mut app);

    input.modifiers_changed(M::empty());
    input.key_input(key.clone(), true, false);
    assert_eq!(deliver(&mut app, &mut input), 1);
    frame(&mut app);
    input.focus_lost();
    input.focus_gained();
    input.key_input(key.clone(), true, true);
    input.key_input(key, false, false);
    input.pointer_moved(point);
    input.middle_button(false);
    assert_eq!(deliver(&mut app, &mut input), 0);

    input.modifiers_changed(M::CONTROL | M::ALT);
    input.middle_button(true);
    input.middle_button(false);
    assert_eq!(deliver(&mut app, &mut input), 1);
    frame(&mut app);
    input.modifiers_changed(M::empty());
    input.secondary_pressed();
    input.pointer_moved(point + Vec2::new(80., 32.));
    input.pointer_moved(point);
    input.secondary_released();
    assert_eq!(
        deliver(&mut app, &mut input),
        0,
        "a drag is not a mouse click"
    );
    input.secondary_pressed();
    input.secondary_released();
    assert_eq!(
        deliver(&mut app, &mut input),
        2,
        "a click delivers both edges"
    );
    frame(&mut app);
    let trial_views = app
        .application_run_ui
        .graph_trial_canvas
        .as_ref()
        .unwrap()
        .views
        .clone();
    let scene = app.declarative.runtime_mut().scene_mut();
    assert!(trial_views.focus_node(scene, expected_nodes[0]));
    let node_center = scene
        .with_widget(run_view, |widget| {
            let bounds = widget.bounds();
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    input.pointer_moved(node_center);
    input.secondary_pressed();
    input.secondary_released();
    assert_eq!(
        deliver(&mut app, &mut input),
        2,
        "right click on a trial node"
    );
    frame(&mut app);
    input.secondary_pressed();
    input.pointer_moved(node_center + Vec2::new(64., 32.));
    input.secondary_released();
    assert_eq!(
        deliver(&mut app, &mut input),
        0,
        "drag starting on a trial node"
    );
    let overlays = app.declarative.runtime().scene().overlay_manager();
    assert!(overlays.focus_scopes().next().is_none());
    input.pointer_moved(point);
    input.secondary_pressed();
    assert_eq!(deliver(&mut app, &mut input), 0);
    app.pause_application_run().unwrap();
    app.resume_application_run().unwrap();
    input.secondary_released();
    assert_eq!(
        deliver(&mut app, &mut input),
        0,
        "a pause retires the buffered press"
    );
    let zoom = |app: &CellEditor| {
        app.application_run_ui
            .graph_trial_canvas
            .as_ref()
            .unwrap()
            .views
            .zoom_factor()
    };
    let before_zoom = zoom(&app);
    input.scroll(Vec2::new(0., 60.));
    assert_eq!(deliver(&mut app, &mut input), 0);
    frame(&mut app);
    assert_ne!(zoom(&app), before_zoom, "the wheel zooms the trial canvas");

    for gesture in [UiGesture::Pinch, UiGesture::Rotate] {
        input.gesture(gesture, UiGesturePhase::Ended);
        assert_eq!(deliver(&mut app, &mut input), 0);
        input.gesture(gesture, UiGesturePhase::Started);
        input.gesture(gesture, UiGesturePhase::Started);
        input.gesture(gesture, UiGesturePhase::Ended);
        assert_eq!(deliver(&mut app, &mut input), 2);
        frame(&mut app);
        input.gesture(gesture, UiGesturePhase::Started);
        input.gesture(gesture, UiGesturePhase::Cancelled);
        input.gesture(gesture, UiGesturePhase::Ended);
        assert_eq!(deliver(&mut app, &mut input), 1);
        frame(&mut app);
    }
    assert_eq!(state(&app).state, RunState::Running);
    app.stop_application_run();
    frame(&mut app);
    assert!(app.application_run_ui.graph_trial_canvas.is_none());
    assert_eq!(
        app.blueprint_views.debug_canvas_widget(),
        Some(author_canvas)
    );
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Blueprint))
    );
    let after = author(&session, asset);
    assert_eq!(after.document.revision, before.document.revision);
    assert_eq!(after.document.bytes, before.document.bytes);
    assert_eq!(session.author_cursor().unwrap(), cursor);
}

#[test]
fn standalone_graph_trial_focuses_real_debug_pause_in_its_canvas() {
    let (_temporary, mut app, asset) = fixture();
    let (debug_region, debug_host, _) = app.tool_view_owner("debugger").unwrap();
    let (output_region, output_host, _) = app.tool_view_owner("run-output").unwrap();
    let selected_tool = |app: &CellEditor, host| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(host, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::SideBarHost>()
                    .unwrap()
                    .active_key()
                    .map(str::to_owned)
            })
            .flatten()
    };
    let previous_debug = selected_tool(&app, debug_host);
    let previous_output = selected_tool(&app, output_host);
    app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(debug_region, false);
        workbench.set_region_visible(output_region, false);
    });
    let ready = completion(&mut app);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.start_application_graph_debug(context).unwrap();
    ready.recv_timeout(Duration::from_secs(30)).unwrap();
    frame(&mut app);
    frame(&mut app);
    frame(&mut app);

    let canvas = app.application_run_ui.graph_trial_canvas.as_ref().unwrap();
    let run_view = app.application_run_ui.view.unwrap();
    assert_eq!(canvas.views.debug_canvas_widget(), Some(run_view));
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert_eq!(live.run.observe().state, RunState::Paused);
    let lease = live.run.session().debug_selection().unwrap();
    assert!(lease.core_pause_generation.is_some());
    let pause = live
        .run
        .session()
        .debug_frames(
            &lease,
            ::blueprint::DebugSnapshotLimits {
                frames: 1,
                values: 1,
                bytes: 1024,
            },
        )
        .unwrap()
        .pause;
    assert_eq!(canvas.graph, pause.cursor.source.graph);
    assert!(
        canvas
            .views
            .debug_node_ids()
            .contains(&pause.cursor.source.node.unwrap())
    );
    drop(shared);
    assert!(app.runtime_debugger_visible());
    assert!(app.shared_event_navigation.close.is_none());
    app.show_run_output();
    assert!(app.run_output_visible());

    app.resume_application_run().unwrap();
    frame(&mut app);
    assert_eq!(app.application_run_ui.view, Some(run_view));
    app.stop_application_run();
    frame(&mut app);
    assert!(app.application_run_ui.view.is_none());
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, EditorKind::Blueprint))
    );
    assert_eq!(selected_tool(&app, debug_host), previous_debug);
    assert_eq!(selected_tool(&app, output_host), previous_output);
    app.with_workbench_mut(|workbench| {
        // A collapsed sidebar keeps the height of the workbench.
        for region in [debug_region, output_region] {
            let bounds = workbench.region_bounds(region);
            assert!(
                bounds.width() == 0. || bounds.height() == 0.,
                "{region:?}: {bounds:?}"
            );
        }
    });
}

#[test]
fn application_control_ui_value_print_reaches_alert_without_another_user_input() {
    use crate::automation::{RuntimeIntent, RuntimeUiAction, RuntimeUiScalar};
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    use blueprint_editor::NodeTemplate;
    let (_temp, mut app, ui, _) = ui_main();
    let outcome = app.project_controller.ui_create_widget("Slider", None);
    settle(&mut app, Some(outcome));
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let document = snapshot.document.as_ref().unwrap();
    let slider = document
        .nodes
        .values()
        .find(|n| n.tag == "Slider")
        .unwrap()
        .id;
    let intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project: snapshot.project,
        asset: ui,
        project_revision: snapshot.project_revision,
        root: document.root,
        revision: snapshot.document_revision,
        target: Some(slider),
        host_event: "ui.value_changed".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(&mut app, Some(outcome));
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    let edit = |app: &mut CellEditor, kind| {
        let context = app.project_controller.blueprint_edit_context().unwrap();
        app.apply_blueprint_action(BlueprintEditAction { context, kind });
        settle(app, None);
    };
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: Vec2::new(400., 80.),
        },
    );
    // A real Delay makes completion occur in the elapsed-time tick, after the
    // initial zero-delta installation tick. This exposes the final-message
    // scheduling edge without injecting a callback into the production loop.
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::Delay,
            position: Vec2::new(200., 80.),
        },
    );
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let entry = graph
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap();
    let print = graph
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::PrintString)
        .unwrap();
    let delay = graph
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Delay)
        .unwrap();
    let connections = [
        (
            entry.id,
            entry.pin_id(0).unwrap(),
            delay.id,
            delay.pin_id(0).unwrap(),
        ),
        (
            delay.id,
            delay.pin_id(2).unwrap(),
            print.id,
            print.pin_id(0).unwrap(),
        ),
        (
            entry.id,
            entry
                .pin_id(1)
                .expect("ValueChanged has a direct numeric output"),
            print.id,
            print.pin_id(1).unwrap(),
        ),
    ];
    for (from_node, from_pin, to_node, to_pin) in connections {
        edit(
            &mut app,
            BlueprintEditKind::Connect {
                from_node,
                from_pin,
                to_node,
                to_pin,
            },
        );
    }
    let session = port(&app);
    let before = author(&session, ui);
    let history = document_history(&session, ui);
    let cursor = session.author_cursor().unwrap();
    start(&mut app);
    // Establish the real surface layout and input focus before the one user action.
    frame(&mut app);
    let owner = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .root_owner()
        .into();
    let observed = app
        .automation_runtime_intent("observe slider".into(), RuntimeIntent::UiObserve { owner })
        .unwrap();
    let target = observed["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["tag"] == "Slider")
        .unwrap();
    app.automation_runtime_intent(
        "focus slider".into(),
        RuntimeIntent::UiPerform {
            owner,
            expected_generation: observed["generation"].as_str().unwrap().into(),
            target: serde_json::from_value(target["target"].clone()).unwrap(),
            action: RuntimeUiAction::Focus,
        },
    )
    .unwrap();
    let observed = app
        .automation_runtime_intent(
            "reobserve focused slider".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    let target = observed["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["tag"] == "Slider")
        .unwrap();
    let result = app
        .automation_runtime_intent(
            "change slider once".into(),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation: observed["generation"].as_str().unwrap().into(),
                target: serde_json::from_value(target["target"].clone()).unwrap(),
                action: RuntimeUiAction::SetValue {
                    value: RuntimeUiScalar::Number(0.375),
                },
            },
        )
        .unwrap();
    assert_eq!(result["accepted"], true);
    // No unconditional extra frame: mirror the application's requested runtime work.
    for _ in 0..8 {
        if !app.application_run_ui.needs_frame() {
            break;
        }
        let input = input::UiInputCollector::default().next_frame_with_delta(None, 0.25);
        let output = app.update(&input, SIZE);
        app.process_frame(output, SIZE);
    }
    let message_id = app.declarative.output().id("blueprint-messages").unwrap();
    let label = app
        .declarative
        .runtime()
        .scene()
        .with_widget(message_id, |w| w.semantics().label)
        .flatten();
    assert_eq!(
        label.as_deref(),
        Some("0.375"),
        "completed UI event must publish its Alert before runtime scheduling becomes idle"
    );
    assert_eq!(document_history(&session, ui), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(author(&session, ui), before);
    app.stop_application_run();
}
fn state(app: &CellEditor) -> RunState {
    app.application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .state
}
fn close_author_tab(app: &mut CellEditor, asset: db::AssetId) {
    let key = format!(
        "{}/{}",
        app.project_controller.current_project_id().unwrap(),
        asset
    );
    let source = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let mut source = None;
            widget.visit_all_children(&mut |child| {
                if child
                    .as_any()
                    .downcast_ref::<eui::TabView>()
                    .is_some_and(|tabs| {
                        tabs.pages()
                            .iter()
                            .any(|page| page.key() == Some(key.as_str()))
                    })
                {
                    source = Some(child.id());
                }
            });
            source
        })
        .flatten()
        .expect("author tab source");
    let mut output = eui::UiFrame::default();
    output.actions.push(
        UiAction::new(source, UiActionKind::CloseRequested).with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(key)),
        }),
    );
    app.process_frame(output, SIZE);
    settle(app, None);
}

fn runtime_host_diagnostic(app: &mut CellEditor, message: &str) -> String {
    use ::blueprint::{
        CompiledEntry, CompiledProgram, EntryKey, Graph, HostOperation, HostOperationSpec, Node,
        NodeKind, SourceOwner, Value, ValueType,
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_runtime::{HostDispatcher, OwnerKind};
    struct FailingHost(String);
    impl HostDispatcher for FailingHost {
        fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
            ::blueprint::builtin_operation_specs()
                .into_iter()
                .find(|spec| spec.operation == operation)
        }
        fn command(
            &mut self,
            _: &::blueprint::InvocationScope,
            _: &::blueprint::EffectCallId,
            _: HostOperation,
            _: ::blueprint::HostValues,
        ) -> Result<::blueprint::HostValues, String> {
            Err(self.0.clone())
        }
    }
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let frozen = live.run.frozen_input();
    let mut program = CompiledProgram::new(SourceOwner {
        project: frozen.project.into_raw(),
        resource: frozen.root.asset.into_raw(),
        definition: SystemIdGenerator.generate(),
    });
    let mut host = FailingHost(message.into());
    program
        .required_specs
        .push(host.operation_spec(HostOperation::RuntimeLog).unwrap());
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    graph.add_node(Node::new(
        "fail",
        NodeKind::HostCommand {
            operation: HostOperation::RuntimeLog,
            inputs: [("value".into(), ValueType::Any)].into(),
            outputs: Default::default(),
        },
    ));
    graph.connect("value", "out", "fail", "value").unwrap();
    graph.connect_execution("begin", "then", "fail").unwrap();
    let graph_id = SystemIdGenerator.generate();
    let entry = EntryKey::Task(SystemIdGenerator.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    let parent = live.run.root_owner();
    let session = live.run.session_mut();
    let owner = session.create_owner(OwnerKind::Ui, Some(parent)).unwrap();
    let instance = session
        .register_instance(owner, Arc::new(program), Default::default(), &host)
        .unwrap();
    session.mount_owner(owner, &mut host).unwrap();
    session.start(instance, entry, Default::default()).unwrap();
    session.tick(Duration::ZERO, &mut host).unwrap();
    session
        .observe()
        .diagnostics
        .last()
        .unwrap()
        .message
        .clone()
}

fn runtime_status(app: &CellEditor) -> String {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .chrome()
                .status_left
                .clone()
        })
        .unwrap()
}

pub(super) fn project_notice(
    app: &CellEditor,
    key: &str,
) -> Option<(eui::MessageId, eui::MessageKind, String)> {
    let host = app
        .declarative
        .output()
        .id("project-import-messages")
        .unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(host, |widget| {
            let messages = widget
                .as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap();
            messages
                .message
                .items()
                .iter()
                .find(|item| item.key() == Some(key))
                .map(|item| (item.id(), item.kind(), item.content().into()))
        })
        .flatten()
}

#[test]
fn application_control_runtime_command_rejections_are_message_warnings() {
    let mut app = CellEditor::new();
    let expected = app.try_current_graph().unwrap_err();
    app.handle_blueprint_command("blueprint-run");
    let (id, kind, text) = project_notice(&app, "run-prompt").unwrap();
    assert_eq!(kind, eui::MessageKind::Warning);
    assert_eq!(text, expected);
    assert_eq!(runtime_status(&app), expected);

    let expected = app.stop_current_graph_trial().unwrap_err();
    app.handle_blueprint_command("blueprint-stop");
    assert_eq!(
        project_notice(&app, "run-prompt"),
        Some((id, eui::MessageKind::Warning, expected.clone()))
    );
    assert_eq!(runtime_status(&app), expected);
}

#[test]
fn application_control_runtime_diagnostic_survives_frames_and_retires_with_authorization() {
    let (_temp, mut app, ui, _) = ui_main();
    let session = port(&app);
    let before = author(&session, ui);
    let history = document_history(&session, ui);
    start(&mut app);
    let original = runtime_host_diagnostic(&mut app, "无法安装界面：资源路径缺失");
    assert!(original.contains("无法安装界面：资源路径缺失"));
    let expected = format!("运行诊断：{original}");
    for _ in 0..3 {
        frame(&mut app);
        assert_eq!(runtime_status(&app), expected);
        assert_eq!(app.application_run_ui.status, expected);
    }
    app.pause_application_run().unwrap();
    assert_eq!(app.application_run_ui.status, expected);
    frame(&mut app);
    assert_eq!(runtime_status(&app), expected);
    app.resume_application_run().unwrap();
    assert_eq!(app.application_run_ui.status, expected);
    assert_eq!(author(&session, ui), before);
    assert_eq!(document_history(&session, ui), history);

    let original = runtime_host_diagnostic(&mut app, &"安装错误👩‍💻".repeat(2048));
    frame(&mut app);
    let bounded = runtime_status(&app);
    assert_eq!(
        bounded,
        super::automation_runtime::bounded_start_diagnostic(&format!("运行诊断：{original}"))
    );
    assert!(bounded.len() <= 4096);
    assert!(bounded.contains("安装错误👩"), "{bounded}");
    assert_ne!(bounded, expected);

    // A real pending author Command temporarily prevents the live authorization read.
    open(&mut app, ui);
    let outcome = app.project_controller.ui_create_widget("Label", None);
    app.apply_project_outcome(outcome);
    assert!(app.project_controller.has_pending_author_operation());
    app.update_application_run(0.);
    assert!(
        !app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .authorized
    );
    assert!(!runtime_status(&app).contains("安装错误"));
    assert!(app.application_run_ui.visible_diagnostic.is_none());
    settle(&mut app, None);
    assert_eq!(runtime_status(&app), bounded);

    let outcome = app.project_controller.close_project();
    app.apply_project_outcome(outcome);
    app.update_application_run(0.);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.visible_diagnostic.is_none());
    assert!(!runtime_status(&app).contains("安装错误"));
}
fn activate_author_tab(app: &mut CellEditor, asset: db::AssetId) {
    let key = format!(
        "{}/{}",
        app.project_controller.current_project_id().unwrap(),
        asset
    );
    let changed = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.editor_documents.tabs, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let group = grid
                .snapshot()
                .groups
                .iter()
                .find(|group| group.view_order.contains(&key))
                .unwrap()
                .key
                .clone();
            grid.set_active_view(&group, &key)
        })
        .unwrap();
    assert!(changed);
    let mut output = eui::UiFrame::default();
    output.actions.push(
        UiAction::new(app.editor_documents.tabs, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(key)),
            },
        ),
    );
    app.process_frame(output, SIZE);
    settle(app, None);
}

fn enter_name_draft(app: &mut CellEditor, field: WidgetId, value: &str) {
    let scene = app.declarative.runtime_mut().scene_mut();
    assert!(
        scene.request_keyboard_focus(field),
        "name field not focusable: {:?}",
        scene.with_widget(field, |widget| (widget.bounds(), widget.semantics()))
    );
    frame(app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    let mut input = input::UiInputCollector::default();
    input.command(input::UiInputCommand::SelectAll);
    input.insert_text(value);
    let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
}

fn name_field(app: &mut CellEditor) -> WidgetId {
    app.inspector_owner = InspectorOwner::Editor;
    app.show_blueprint_sidebar_view("properties");
    app.select_inspector_tab();
    frame(app);
    assert!(app.tool_view_visible("properties"));
    let rows = app
        .inspector_host
        .ui
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id("ui-row-text")?)))
        .collect::<Vec<_>>();
    rows.into_iter()
        .find_map(|(label, text)| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(label, |widget| {
                    (widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == "名称")
                        .then_some(text)
                })
                .flatten()
        })
        .unwrap()
}

#[test]
fn application_control_uses_main_not_active_tab_and_keeps_authority_unchanged() {
    let (_temp, mut app, ui, other) = ui_main();
    let session = port(&app);
    let before = author(&session, ui);
    let catalog = session.current_catalog().unwrap();
    let history = document_history(&session, ui);
    open(&mut app, other);
    start(&mut app);
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(live.run.root_key().asset, ui);
        assert!(
            live.run.root_instance().is_none(),
            "static UI must run without behavior"
        );
        assert_eq!(live.run.observe().state, RunState::Running);
        assert_eq!(live.host.renderables().len(), 1);
    }
    let view = app.application_run_ui.view.unwrap();
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(view, |_| ())
            .is_some()
    );
    assert_eq!(author(&session, ui), before);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    assert_eq!(document_history(&session, ui), history);
    assert!(app.execute_command_id("run.stop"));
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!(author(&session, ui), before);
}

#[test]
fn application_control_author_tab_switch_and_close_do_not_stop_the_run() {
    let (_temp, mut app, ui, other) = ui_main();
    start(&mut app);
    let id = run_id(&app);
    open(&mut app, other);
    assert_eq!(run_id(&app), id);
    open(&mut app, ui);
    assert_eq!(run_id(&app), id);
    close_author_tab(&mut app, ui);
    assert_eq!(run_id(&app), id);
    assert_eq!(state(&app), RunState::Running);
    assert!(app.application_run_ui.view.is_some());
    app.stop_application_run();
}

#[test]
fn application_control_pause_resume_stop_preserve_the_session_and_active_clock() {
    let (_temp, mut app, _, _) = ui_main();
    start(&mut app);
    let id = run_id(&app);
    assert!(app.execute_command_id("run.pause"));
    assert_eq!(state(&app), RunState::Paused);
    let time = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .active_time;
    app.update_application_run(3.);
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .active_time,
        time
    );
    assert!(app.execute_command_id("run.resume"));
    assert_eq!(state(&app), RunState::Running);
    app.update_application_run(0.25);
    assert_eq!(run_id(&app), id);
    assert!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .active_time
            > time
    );
    assert!(app.execute_command_id("run.stop"));
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.view.is_none());
}

#[test]
fn application_control_cancelled_preparation_discards_an_already_completed_receipt() {
    let (_temp, mut app, ui, _) = ui_main();
    let session = port(&app);
    let before = author(&session, ui);
    let completed = completion(&mut app);
    app.start_application_run().unwrap();
    completed.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(app.application_run_ui.preparing.is_some());
    assert!(app.application_run_ui.shared.borrow().is_none());
    app.stop_application_run();
    frame(&mut app);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.view.is_none());
    assert!(!app.application_run_ui.tasks.is_pending());
    assert_eq!(author(&session, ui), before);
    start(&mut app);
    assert_eq!(state(&app), RunState::Running);
    app.stop_application_run();
}

#[test]
fn application_control_close_and_reopen_same_project_invalidates_the_old_run() {
    let (temp, mut app, _, _) = ui_main();
    // Finish setup publication before observing close/reopen. Resolver time is
    // real elapsed time, so an accepted setup edit may otherwise autosave in
    // start()'s installation frame and correctly make close return Busy.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    start(&mut app);
    let old_project = app.project_controller.current_project_id();
    let old_generation = app.project_controller.application_session_generation();
    let outcome = app.project_controller.close_project();
    assert!(
        outcome.error_code.is_none(),
        "{outcome:?}; pending={} publication={}",
        app.project_controller.has_pending_operation(),
        app.project_controller.has_pending_publication(),
    );
    app.apply_project_outcome(outcome);
    app.update_application_run(0.);
    assert!(app.application_run_ui.shared.borrow().is_none());
    settle(&mut app, None);
    let outcome =
        app.project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    let opening = format!("{outcome:?}");
    settle(&mut app, Some(outcome));
    assert_eq!(
        app.project_controller.current_project_id(),
        old_project,
        "{opening}"
    );
    assert_ne!(
        app.project_controller.application_session_generation(),
        old_generation
    );
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn application_control_source_changes_mark_stale_without_replacing_frozen_input() {
    let (_temp, mut app, ui, _) = ui_main();
    start(&mut app);
    let id = run_id(&app);
    let frozen = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .frozen_input()
        .clone();
    open(&mut app, ui);
    let outcome = app.project_controller.ui_create_widget("Label", None);
    settle(&mut app, Some(outcome));
    frame(&mut app);
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert_eq!(live.run.observe().run, id);
    assert_eq!(live.run.observe().state, RunState::Running);
    assert!(live.run.observe().source_stale);
    assert_eq!(live.run.frozen_input().fingerprint, frozen.fingerprint);
    assert_eq!(
        live.run.frozen_input().assets[&frozen.root].bytes,
        frozen.assets[&frozen.root].bytes
    );
    drop(shared);
    app.stop_application_run();
}

#[test]
fn application_control_stop_does_not_cancel_a_dispatched_author_write() {
    let (_temp, mut app, ui, _) = ui_main();
    start(&mut app);
    open(&mut app, ui);
    let count = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .len();
    let outcome = app.project_controller.ui_create_widget("Label", None);
    assert!(outcome.error_code.is_none());
    app.apply_project_outcome(outcome);
    assert!(app.project_controller.has_pending_author_operation());
    app.stop_application_run();
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .len(),
        count + 1
    );
    assert!(app.project_controller.ui_snapshot().unwrap().dirty);
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn application_control_run_menu_rejects_field_draft_without_any_author_write() {
    let (_temp, mut app, ui, _) = ui_main();
    let root = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let outcome = app.project_controller.ui_select_node(root);
    settle(&mut app, Some(outcome));
    let session = port(&app);
    let before = author(&session, ui);
    let history = document_history(&session, ui);
    let field = name_field(&mut app);
    enter_name_draft(&mut app, field, "Unconfirmed run candidate");
    assert_eq!(
        app.current_live_gate(),
        super::application_run::AuthorStartGate::DraftActive
    );
    assert!(app.execute_command_id("run.project"));
    assert!(app.application_run_ui.preparing.is_none());
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(!app.project_controller.has_pending_operation());
    assert_eq!(author(&session, ui), before);
    assert_eq!(document_history(&session, ui), history);
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(field, |w| w
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned())
            .unwrap(),
        "Unconfirmed run candidate"
    );
}

#[test]
fn application_control_memory_cursor_rejects_prepared_input_and_marks_live_source_stale() {
    let (_temp, mut app, ui, _) = ui_main();
    open(&mut app, ui);
    let session = port(&app);
    let published = session
        .document_session()
        .unwrap()
        .state()
        .unwrap()
        .saved_through;
    let before = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let original_cursor = session.author_cursor().unwrap().unwrap();
    let completed = completion(&mut app);
    app.start_application_run().unwrap();
    completed.recv_timeout(Duration::from_secs(30)).unwrap();
    let outcome = app.project_controller.ui_create_widget("Label", None);
    assert!(
        outcome.error_code.is_none(),
        "first queued-candidate author command: {outcome:?}; preparing={}; resolver_pending={}; live_installed={}; author_pending={}; background_reads={}",
        app.application_run_ui.preparing.is_some(),
        app.application_run_ui.tasks.is_pending(),
        app.application_run_ui.shared.borrow().is_some(),
        app.project_controller.has_pending_author_operation(),
        app.project_controller.background_read_in_flight_for_test()
    );
    app.apply_project_outcome(outcome);
    for _ in 0..16 {
        if !app.project_controller.has_pending_operation() {
            break;
        }
        let outcome = app
            .project_controller
            .complete_pending_for_test(Default::default());
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    assert_eq!(
        session
            .document_session()
            .unwrap()
            .state()
            .unwrap()
            .saved_through,
        published
    );
    assert!(!app.project_controller.has_pending_operation());
    assert_eq!(app.project_controller.active_ui_asset(), Some(ui));
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before + 1
    );
    assert_ne!(session.author_cursor().unwrap(), Some(original_cursor));
    app.update_application_run(0.);
    assert!(
        app.application_run_ui.shared.borrow().is_none(),
        "a changed author cursor must reject the queued candidate"
    );
    assert!(app.application_run_ui.preparing.is_none());
    assert!(app.application_run_ui.view.is_none());
    assert!(
        app.application_run_ui.status.contains("版本")
            || app.application_run_ui.status.contains("变化")
    );
    start(&mut app);
    let id = run_id(&app);
    let frozen = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .frozen_input()
        .fingerprint;
    open(&mut app, ui);
    let outcome = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(outcome));
    assert_eq!(
        session
            .document_session()
            .unwrap()
            .state()
            .unwrap()
            .saved_through,
        published
    );
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert_eq!(live.run.observe().run, id);
    assert!(live.run.observe().source_stale);
    assert_eq!(live.run.frozen_input().fingerprint, frozen);
    drop(shared);
    app.stop_application_run();
}

fn semantic_menu_item(node: &eui::SemanticsNode, label: &str) -> Option<WidgetId> {
    if node.semantics.role == eui::SemanticsRole::MenuItem
        && node.semantics.label.as_deref() == Some(label)
    {
        return Some(node.id);
    }
    node.children
        .iter()
        .find_map(|child| semantic_menu_item(child, label))
}

#[test]
fn application_control_opening_the_actual_run_menu_must_not_confirm_author_draft() {
    let (_temp, mut app, ui, _) = ui_main();
    let root = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let outcome = app.project_controller.ui_select_node(root);
    settle(&mut app, Some(outcome));
    let session = port(&app);
    let before = author(&session, ui);
    let field = name_field(&mut app);
    enter_name_draft(&mut app, field, "Menu must keep this draft");
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    let menu = semantic_menu_item(&tree, "运行").expect("actual title Run submenu");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: menu,
            action: eui::SemanticsAction::Activate,
        });
    let output = app.update(&Default::default(), SIZE);
    assert!(
        !output
            .actions
            .iter()
            .any(|action| action.source == field && action.kind == UiActionKind::Submitted),
        "opening the Run menu must not implicitly confirm the field before RunDraftActive is checked"
    );
    app.process_frame(output, SIZE);
    assert!(!app.project_controller.has_pending_author_operation());
    assert_eq!(author(&session, ui), before);
    // A menu spans more than one input frame. Do not let the captured Draft
    // disappear merely because its opener temporarily changed input routing.
    let output = app.update(&Default::default(), SIZE);
    assert!(
        !output
            .actions
            .iter()
            .any(|action| action.source == field && action.kind == UiActionKind::Submitted)
    );
    app.process_frame(output, SIZE);
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    let run_item = semantic_menu_item(&tree, "运行项目").expect("expanded Run command");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: run_item,
            action: eui::SemanticsAction::Activate,
        });
    let output = app.update(&Default::default(), SIZE);
    assert!(
        !output
            .actions
            .iter()
            .any(|action| action.source == field && action.kind == UiActionKind::Submitted)
    );
    app.process_frame(output, SIZE);
    assert!(app.application_run_ui.preparing.is_none());
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!(author(&session, ui), before);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field),
        "Run selection must retain the original draft focus"
    );
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    let menu = semantic_menu_item(&tree, "运行").unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: menu,
            action: eui::SemanticsAction::Activate,
        });
    frame(&mut app);
    let mut input = input::UiInputCollector::default();
    input.key_input(input::UiInputKey::Escape, true, false);
    let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field),
        "Escape focus role={:?}; candidate={:?}",
        app.declarative
            .runtime()
            .scene()
            .focused_widget()
            .and_then(|id| app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.semantics().role)),
        app.declarative
            .runtime()
            .scene()
            .with_widget(field, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .map(|input| input.text().to_owned()))
    );
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(field, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap(),
        "Menu must keep this draft",
        "Escape belongs to the open menu, not the retained field"
    );
    assert_eq!(author(&session, ui), before);
}

fn request_runtime_focus(app: &mut CellEditor, node: ui_editor::UiNodeId) {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_runtime::HostDispatcher;
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let owner = live.run.root_owner();
    let instance = live
        .run
        .root_instance()
        .expect("real compiled UI behavior instance");
    let scope = ::blueprint::InvocationScope {
        run: owner.run,
        owner,
        instance,
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    };
    let call = ::blueprint::EffectCallId {
        invocation: scope.invocation,
        frame: SystemIdGenerator.generate(),
        node: "focus integration callback".into(),
        ordinal: 1,
    };
    let widget = live.host.widget_handle(owner, node).unwrap();
    live.run
        .session()
        .validate_handle(::blueprint::RuntimeHandle::Object(widget))
        .unwrap();
    live.host
        .command(
            &scope,
            &call,
            ::blueprint::HostOperation::UiFocus,
            [(
                "target".into(),
                ::blueprint::Value::Handle(::blueprint::RuntimeHandle::Object(widget)),
            )]
            .into(),
        )
        .unwrap();
}

#[test]
fn public_runtime_focus_on_clean_surface_preserves_owner_leases_and_author_state() {
    use crate::automation::{RuntimeIntent, RuntimeObjectRef, RuntimeOwnerRef, RuntimeUiAction};
    fn observe(app: &mut CellEditor, owner: RuntimeOwnerRef) -> serde_json::Value {
        app.automation_runtime_intent("observe input".into(), RuntimeIntent::UiObserve { owner })
            .unwrap()
    }
    fn target(observation: &serde_json::Value, tag: &str) -> RuntimeObjectRef {
        let node = observation["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["tag"] == tag)
            .unwrap();
        assert!(node["visible"].as_bool().unwrap());
        serde_json::from_value(node["target"].clone()).unwrap()
    }
    fn perform(
        app: &mut CellEditor,
        owner: RuntimeOwnerRef,
        observed: &serde_json::Value,
        action: RuntimeUiAction,
    ) -> crate::automation::Reply {
        app.automation_runtime_intent(
            "public input".into(),
            RuntimeIntent::UiPerform {
                owner,
                target: target(
                    observed,
                    if matches!(action, RuntimeUiAction::Activate) {
                        "Button"
                    } else {
                        "Switch"
                    },
                ),
                expected_generation: observed["generation"].as_str().unwrap().into(),
                action,
            },
        )
    }
    let (_temp, mut app, ui, _) = ui_main();
    let outcome = app.project_controller.ui_create_widget("Switch", None);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(outcome));
    let node = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Switch")
        .unwrap()
        .id;
    let session = port(&app);
    let before = author(&session, ui);
    let history = document_history(&session, ui);
    let catalog = session.current_catalog().unwrap();
    let cursor = session.author_cursor().unwrap();
    start(&mut app);
    let (a, b) = {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let key = live.run.root_key();
        let resource =
            crate::run_compile::frozen_reference(live.run.frozen_input(), key.asset, key.pinned)
                .unwrap();
        let parent = live.run.application_owner();
        let b = live
            .host
            .prepare_instance(live.run.session_mut(), parent, resource, Default::default())
            .unwrap();
        live.host
            .mount_prepared(live.run.session_mut(), b, "right")
            .unwrap();
        (
            RuntimeOwnerRef::from(live.run.root_owner()),
            RuntimeOwnerRef::from(b),
        )
    };
    frame(&mut app);
    // Exercise real retained composition: rendering marks ApplicationRunSurface clean.
    app.declarative.runtime_mut().scene_mut().render(SIZE);
    let view = app.application_run_ui.view.unwrap();
    assert!(
        !app.declarative
            .runtime()
            .scene()
            .with_widget(view, |widget| widget.is_dirty())
            .unwrap()
    );
    let old_a = observe(&mut app, a);
    assert_eq!(
        perform(&mut app, a, &old_a, RuntimeUiAction::Focus).unwrap()["accepted"],
        true
    );
    frame(&mut app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(view)
    );
    assert_eq!(
        perform(&mut app, a, &old_a, RuntimeUiAction::Activate)
            .unwrap_err()
            .code,
        "stale_observation"
    );
    let focused_a = observe(&mut app, a);
    assert_eq!(
        perform(&mut app, a, &focused_a, RuntimeUiAction::Activate).unwrap()["accepted"],
        true
    );
    let current_a = observe(&mut app, a);
    assert_eq!(
        perform(&mut app, a, &current_a, RuntimeUiAction::Toggle).unwrap()["accepted"],
        true
    );
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(
            live.host.driver(a.into()).unwrap().get_value(node).unwrap(),
            eui::UiValue::Bool(true)
        );
        assert_eq!(
            live.host.driver(b.into()).unwrap().get_value(node).unwrap(),
            eui::UiValue::Bool(false)
        );
    }
    frame(&mut app);
    app.declarative.runtime_mut().scene_mut().render(SIZE);
    let old_b = observe(&mut app, b);
    assert_eq!(
        perform(&mut app, b, &old_b, RuntimeUiAction::Focus).unwrap()["accepted"],
        true
    );
    frame(&mut app);
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(live.focused, Some(b.into()));
        assert!(
            !live
                .host
                .driver(a.into())
                .unwrap()
                .scene()
                .is_window_focused()
        );
        assert!(
            live.host
                .driver(b.into())
                .unwrap()
                .scene()
                .is_window_focused()
        );
    }
    assert_eq!(
        perform(&mut app, b, &old_b, RuntimeUiAction::Activate)
            .unwrap_err()
            .code,
        "stale_observation"
    );
    let current_a = observe(&mut app, a);
    assert_eq!(
        perform(&mut app, a, &current_a, RuntimeUiAction::Activate)
            .unwrap_err()
            .code,
        "not_focused"
    );
    let focused_b = observe(&mut app, b);
    assert_eq!(
        perform(&mut app, b, &focused_b, RuntimeUiAction::Activate).unwrap()["accepted"],
        true
    );
    let current_b = observe(&mut app, b);
    assert_eq!(
        perform(&mut app, b, &current_b, RuntimeUiAction::Toggle).unwrap()["accepted"],
        true
    );
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(
            live.host.driver(a.into()).unwrap().get_value(node).unwrap(),
            eui::UiValue::Bool(true)
        );
        assert_eq!(
            live.host.driver(b.into()).unwrap().get_value(node).unwrap(),
            eui::UiValue::Bool(true)
        );
    }
    assert_eq!(document_history(&session, ui), history);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(author(&session, ui), before);
    app.stop_application_run();
}

#[test]
fn application_control_runtime_focus_accepts_keyboard_without_pointer_and_never_steals_hidden_author_focus()
 {
    let (_temp, mut app, ui, _) = ui_main();
    let outcome = app.project_controller.ui_create_widget("TextInput", None);
    settle(&mut app, Some(outcome));
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let node = snapshot
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "TextInput")
        .unwrap()
        .id;
    let intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project: snapshot.project,
        asset: ui,
        project_revision: snapshot.project_revision,
        root: snapshot.document.as_ref().unwrap().root,
        revision: snapshot.document_revision,
        target: None,
        host_event: "ui.mount".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(&mut app, Some(outcome));
    let session = port(&app);
    let before = author(&session, ui);
    start(&mut app);
    frame(&mut app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        app.application_run_ui.view
    );
    assert!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .focused
            .is_none()
    );
    request_runtime_focus(&mut app, node);
    let before_focus = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        (
            live.host.input_lease(live.run.root_owner()).unwrap(),
            live.bounds,
            live.regions.clone(),
        )
    };
    frame(&mut app);
    let owner = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .root_owner();
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(
            live.focused,
            Some(owner),
            "before={before_focus:?}; after lease={:?} bounds={:?} regions={:?} authorized={} visible={} window={} outer={:?} inner={:?}",
            live.host.input_lease(owner),
            live.bounds,
            live.regions,
            live.authorized,
            live.surface_visible,
            live.window_focused,
            app.declarative.runtime().scene().focused_widget(),
            live.host.scene(owner).unwrap().focused_widget()
        );
    }
    let mut input = input::UiInputCollector::default();
    input.insert_text("typed without pointer");
    let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .driver(owner)
            .unwrap()
            .get_text(node)
            .unwrap(),
        "typed without pointer"
    );
    assert_eq!(author(&session, ui), before);
    // Exclusive runtime body survives tab changes. Detach the presentation here
    // to cover the existing hidden-surface input lease without stopping the VM.
    let mut detached = None;
    app.with_workbench_mut(|w| detached = w.set_exclusive_body(None));
    activate_author_tab(&mut app, ui);
    app.set_ui_author_surface(ui_editor_frontend::author_view::UiAuthorSurface::Layout)
        .unwrap();
    let selected = app.project_controller.ui_select_node(node);
    settle(&mut app, Some(selected));
    let field = name_field(&mut app);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(field);
    frame(&mut app);
    assert!(
        !app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .surface_visible
    );
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    request_runtime_focus(&mut app, node);
    frame(&mut app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    assert!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .focused
            .is_none()
    );
    assert_eq!(author(&session, ui), before);
    app.stop_application_run();
}

#[test]
fn application_control_runtime_input_scope_never_falls_back_to_project_undo_or_redo() {
    use winit::{event::ElementState, keyboard::KeyCode};
    let (_temp, mut app, ui, _) = ui_main();
    for tag in ["TextInput", "Button", "Label"] {
        let outcome = app.project_controller.ui_create_widget(tag, None);
        settle(&mut app, Some(outcome));
    }
    // Keep both project directions available, so disabled Undo/Redo is a real
    // runtime ownership decision rather than an empty-history coincidence.
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(outcome));
    assert!(app.project_controller.can_undo());
    assert!(app.project_controller.can_redo());
    let node = app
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
    let session = port(&app);
    let before = author(&session, ui);
    let catalog = session.current_catalog().unwrap();
    let history = document_history(&session, ui);
    start(&mut app);
    frame(&mut app);
    assert!(app.application_input_owned());
    assert!(
        !app.text_editor_focused(),
        "plain run background has no text clipboard context"
    );
    let ctrl_z = |app: &mut CellEditor| {
        let mut manager = input::InputManager::new();
        manager
            .apply_config(CellEditorCommandRegistry::new().input_config())
            .unwrap();
        manager.handle_input_event(input::InputEvent::keyboard(
            KeyCode::ControlLeft,
            ElementState::Pressed,
        ));
        manager.handle_input_event(input::InputEvent::keyboard(
            KeyCode::KeyZ,
            ElementState::Pressed,
        ));
        let input = manager.next_frame_with_delta(0.);
        assert_eq!(
            app.commands.triggered_command(&input),
            Some(CellEditorCommand::Undo)
        );
        app.process_input(&input, SIZE);
        let output = app.update(input.ui(), SIZE);
        app.process_frame(output, SIZE);
    };
    for window_focused in [true, false] {
        if !window_focused {
            let mut input = input::UiInputCollector::default();
            input.focus_lost();
            let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(output, SIZE);
            assert!(!app.declarative.runtime().scene().is_window_focused());
        }
        assert!(
            app.application_input_owned(),
            "native-menu blur retains runtime logical ownership"
        );
        let context = app.command_context();
        for command in [CellEditorCommand::Undo, CellEditorCommand::Redo] {
            assert!(!app.command_enabled(command, &context));
            assert!(!app.execute_command_id(command.id()));
            assert!(!app.handle_native_menu_command(command.id()));
        }
        ctrl_z(&mut app);
        assert!(!app.project_controller.has_pending_author_operation());
        assert_eq!(author(&session, ui), before);
        assert_eq!(document_history(&session, ui), history);
        assert_eq!(
            session.current_catalog().unwrap(),
            catalog,
            "including the main entrypoint"
        );
    }
    let mut focus = input::UiInputCollector::default();
    focus.focus_gained();
    let output = app.update(&focus.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
    fn text_bounds(node: &eui::SemanticsNode) -> Option<math::Rect> {
        if node.semantics.role == eui::SemanticsRole::TextInput {
            return Some(node.bounds);
        }
        node.children.iter().find_map(text_bounds)
    }
    let (owner, point, original) = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let owner = live.run.root_owner();
        let tree = live.host.scene(owner).unwrap().semantics_tree().unwrap();
        let rect = text_bounds(&tree).expect("real runtime TextInput");
        (
            owner,
            (rect.min + rect.max) * 0.5 + live.regions[&owner].min,
            live.host.driver(owner).unwrap().get_text(node).unwrap(),
        )
    };
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
    input.primary_released();
    let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
    input.insert_text("runtime text only");
    let output = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(output, SIZE);
    assert_ne!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .driver(owner)
            .unwrap()
            .get_text(node)
            .unwrap(),
        original
    );
    assert!(app.application_input_owned());
    assert!(app.text_editor_focused());
    // The ordinary EUI text path remains available; its Ctrl+Z may act on the
    // local text buffer, but must never dispatch a Project history operation.
    ctrl_z(&mut app);
    assert!(!app.project_controller.has_pending_author_operation());
    assert_eq!(author(&session, ui), before);
    assert_eq!(document_history(&session, ui), history);
    assert_eq!(session.current_catalog().unwrap(), catalog);
    app.stop_application_run();
}

pub(super) fn install_scene_preview_camera(
    app: &mut CellEditor,
) -> cell_3d::document::SceneEntityId {
    let outcome = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateCamera {
            parent: None,
            name: "预演主相机".into(),
            camera: cell_3d::document::SceneCamera::perspective_default(),
            transform: cell_3d::document::SceneTransform {
                translation: [0., 0., 5.],
                ..Default::default()
            },
        },
        "创建预演主相机",
        true,
    );
    settle_scene_preview(app, Some(outcome));
    let entity = app.project_controller.scene_selected_entity().unwrap();
    let source = app.project_controller.scene_snapshot().unwrap();
    let camera = *source.scene.entities[&entity]
        .components
        .iter()
        .find(|id| {
            matches!(
                source.scene.components[id].kind,
                cell_3d::document::SceneComponentKind::Camera { .. }
            )
        })
        .unwrap();
    let outcome = app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::SetMainCamera {
            camera: Some(camera),
        },
        "设置预演主相机",
        false,
    );
    settle_scene_preview(app, Some(outcome));
    entity
}

#[test]
fn scene_behavior_preview_waits_for_presented_view_and_rejects_disabled_explicit_camera() {
    let (_temp, mut app, _, _) = ui_main();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    for disabled in [false, true] {
        if disabled {
            let entity = install_scene_preview_camera(&mut app);
            let outcome = app.project_controller.scene_submit_edit(
                scene_editor::SceneEditRequest::SetEntityActive {
                    entity,
                    active: false,
                },
                "禁用预演相机",
                false,
            );
            settle(&mut app, Some(outcome));
        }
        let session = port(&app);
        let before = author(&session, scene);
        let history = document_history(&session, scene);
        let expected = if disabled {
            "主相机已禁用或不在当前场景中"
        } else {
            "场景尚未呈现有效编辑视角"
        };
        assert_eq!(
            app.start_scene_behavior_preview(scene),
            Err(expected.into())
        );
        frame(&mut app);
        assert!(app.application_run_ui.shared.borrow().is_none());
        assert!(app.application_run_ui.preparing.is_none());
        assert!(!app.application_run_ui.tasks.is_pending());
        assert!(
            !app.declarative
                .runtime()
                .scene()
                .with_widget(app.ids.workbench, |w| {
                    w.as_any()
                        .downcast_ref::<Workbench>()
                        .unwrap()
                        .has_exclusive_body()
                })
                .unwrap()
        );
        assert_eq!(author(&session, scene), before);
        assert_eq!(document_history(&session, scene), history);
    }
}

#[test]
fn scene_behavior_preview_validates_frozen_camera_before_ready_or_exclusive_layout() {
    let (_temp, mut app, _, _) = ui_main();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    let session = port(&app);
    let before = author(&session, scene);
    let history = document_history(&session, scene);
    let ready = completion(&mut app);
    // Exercise preparation without the GUI's cheap source guard.
    app.start_application_target(
        super::ui_behavior_test::RunPurpose::ScenePreview(scene),
        None,
        false,
        None,
    )
    .unwrap();
    ready.recv_timeout(Duration::from_secs(30)).unwrap();
    frame(&mut app);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.preparing.is_none());
    assert!(
        app.application_run_ui
            .status
            .contains("场景预览准备失败：场景未设置主相机，且没有可用的编辑视角快照"),
        "{}",
        app.application_run_ui.status
    );
    assert!(
        !app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| {
                w.as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .has_exclusive_body()
            })
            .unwrap()
    );
    assert_eq!(author(&session, scene), before);
    assert_eq!(document_history(&session, scene), history);
}

#[test]
fn scene_render_failure_is_visible_once_and_survives_pause_without_author_writes() {
    let (_temp, mut app, ui, _) = ui_main();
    let session = port(&app);
    let before = author(&session, ui);
    let history = document_history(&session, ui);
    start(&mut app);
    let diagnostic = "运行场景绘制失败：GPU 读回失败";
    for _ in 0..3 {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        super::application_run::retain_scene_render_failure(
            &mut app.run_output,
            &mut app.application_run_ui.visible_diagnostic,
            &mut app.application_run_ui.status,
            live,
            "GPU 读回失败",
        );
        drop(shared);
        frame(&mut app);
        assert_eq!(app.application_run_ui.status, diagnostic);
        assert!(
            !app.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .scene_presentation
                .needs_frame()
        );
        assert_eq!(runtime_status(&app), diagnostic);
        assert_eq!(
            app.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe()
                .state,
            RunState::Paused
        );
        let view = app.application_run_ui.view.unwrap();
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(view, |w| w.semantics().value)
                .unwrap(),
            Some(diagnostic.into())
        );
    }
    assert_eq!(
        app.run_output
            .entries()
            .iter()
            .filter(|entry| entry.text.contains(diagnostic))
            .count(),
        1
    );
    assert_eq!(author(&session, ui), before);
    assert_eq!(document_history(&session, ui), history);
}

#[test]
fn scene_behavior_preview_without_main_uses_frozen_view_even_with_other_camera_and_preserves_author()
 {
    use cell_player::scene::camera::{EditorViewSnapshot, RunCameraPlan};
    let (_temp, mut app, _, _) = ui_main();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    let mut observer = render::three_d::OrbitCamera::default();
    observer.rotate(Vec2::new(30., -20.)).unwrap();
    let seed = EditorViewSnapshot::from_observer(observer, SIZE).unwrap();
    for ordinary_camera in [false, true] {
        if ordinary_camera {
            let outcome = app.project_controller.scene_submit_edit(
                scene_editor::SceneEditRequest::CreateCamera {
                    parent: None,
                    name: "非主相机".into(),
                    camera: cell_3d::document::SceneCamera::perspective_default(),
                    transform: Default::default(),
                },
                "创建非主相机",
                true,
            );
            settle(&mut app, Some(outcome));
        }
        let session = port(&app);
        let before = author(&session, scene);
        let history = document_history(&session, scene);
        let ready = completion(&mut app);
        app.start_application_target(
            super::ui_behavior_test::RunPurpose::ScenePreview(scene),
            None,
            false,
            Some(seed),
        )
        .unwrap();
        ready.recv_timeout(Duration::from_secs(30)).unwrap();
        frame(&mut app);
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert_eq!(
            live.scene_presentation.camera_plan(),
            Some(&RunCameraPlan::EditorFallback(Box::new(seed)))
        );
        assert_eq!(live.scene_presentation.observer(), seed.observer());
        drop(shared);
        app.stop_application_run();
        frame(&mut app);
        assert!(app.application_run_ui.scene_camera_seed.is_none());
        assert_eq!(author(&session, scene), before);
        assert_eq!(document_history(&session, scene), history);
    }
}

#[test]
fn scene_behavior_preview_freezes_current_scene_keeps_main_and_restores_exclusive_layout() {
    let (_temp, mut app, ui, _) = ui_main();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    install_scene_preview_camera(&mut app);
    settle_scene_preview(&mut app, None);
    // This case compares the complete author envelope, including publication
    // metadata. Finish the real setup save before its observation window;
    // zero-delta render frames do not stop the autosave wall clock.
    let saved = app.project_controller.save_project();
    settle_scene_preview(&mut app, Some(saved));
    let session = port(&app);
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let entry = pollster::block_on(session.query_entrypoint(
        cell_project::ProjectEntrypointQuery {
            project: session.manifest().project_id,
            expected_revision: revision,
            role: "main".into(),
        },
    ))
    .unwrap()
    .entry
    .unwrap()
    .asset;
    assert_eq!(entry, ui);
    let before = author(&session, scene);
    assert!(!before.document.dirty, "preview setup must be published");
    assert!(before.saved_revision.is_some());
    let history = document_history(&session, scene);
    let ready = completion(&mut app);
    app.start_scene_behavior_preview(scene).unwrap();
    ready.recv_timeout(Duration::from_secs(30)).unwrap();
    // The resolver wake is only the first preparation receipt. Keep zero-delta
    // frames until the installed run has delivered its actual Scene projection.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        frame(&mut app);
        let ready = app.application_run_ui.view.is_some()
            && app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| {
                    live.run.observe().state == RunState::Running
                        && live.host.scene_host.active_scene().is_some_and(|owner| {
                            live.host
                                .scene_host
                                .render_source(owner)
                                .is_ok_and(|source| source.render_snapshot().is_some())
                        })
                });
        if ready {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Scene preview projection did not become ready: {}",
            app.application_run_ui.status,
        );
        std::thread::yield_now();
    }
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert_eq!(live.run.root_key().asset, scene);
    assert!(live.host.scene_preview);
    drop(shared);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .has_exclusive_body())
            .unwrap()
    );
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.application_run_ui.view.unwrap(), |w| w.bounds())
        .unwrap();
    assert_eq!(bounds.width(), SIZE.x);
    assert!(bounds.height() > SIZE.y - 80.);
    app.pause_application_run().unwrap();
    app.resume_application_run().unwrap();
    app.stop_application_run();
    frame(&mut app);
    assert!(
        !app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .has_exclusive_body())
            .unwrap()
    );
    assert_eq!(author(&session, scene), before);
    assert_eq!(document_history(&session, scene), history);
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    assert_eq!(
        pollster::block_on(
            session.query_entrypoint(cell_project::ProjectEntrypointQuery {
                project: session.manifest().project_id,
                expected_revision: revision,
                role: "main".into()
            })
        )
        .unwrap()
        .entry
        .unwrap()
        .asset,
        ui
    );
}

pub(super) fn start_application_run_until_terminal(app: &mut CellEditor) {
    let (send, ready) = mpsc::channel();
    let wake: eui_winit::HostWaker = Arc::new(move || {
        let _ = send.send(());
    });
    app.project_controller
        .set_host_completion_waker(wake.clone());
    app.application_run_ui
        .tasks
        .set_completion_waker(Some(wake));
    app.start_application_run().unwrap();
    let sequence = app.application_run_ui.next_sequence;
    // Resolve/freeze/install may produce multiple completion events. Keep
    // the original 30-second total and consume the exact terminal sequence.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        eui_winit::EuiApplication::service_host_work(app);
        // The real UI frame refreshes the live author/input gate after Open.
        frame(app);
        if let Some((completed, result)) = app.application_run_ui.automation_start_outcome.as_ref()
            && *completed == sequence
        {
            assert!(
                result.is_ok(),
                "Run {sequence}: {result:?}; status={}",
                app.application_run_ui.status
            );
            assert!(app.application_run_ui.shared.borrow().is_some());
            break;
        }
        let now = std::time::Instant::now();
        assert!(
            now < deadline,
            "Run {sequence} did not finish preparation: status={}; preparing={:?}; compile_pending={}; deferred={:?}; outcome={:?}",
            app.application_run_ui.status,
            app.application_run_ui
                .preparing
                .as_ref()
                .map(|p| p.sequence),
            app.application_run_ui.tasks.is_pending(),
            app.application_run_ui
                .deferred_start_input
                .as_ref()
                .map(|p| (p.sequence, p.retries)),
            app.application_run_ui.automation_start_outcome
        );
        let remaining = deadline.saturating_duration_since(now);
        let wait = if app.project_controller.breakpoint_load_pending() {
            remaining
        } else {
            app.application_run_ui
                .deferred_start_input
                .as_ref()
                .map_or(remaining, |pending| {
                    remaining.min(
                        pending
                            .retry_at
                            .saturating_duration_since(web_time::Instant::now()),
                    )
                })
        };
        match ready.recv_timeout(wait) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("Run {sequence} preparation wake disconnected")
            }
        }
    }
    frame(app);
}

#[test]
fn application_output_console_survives_stop_project_switch_and_second_exclusive_run() {
    fn active_contains(widget: &dyn eui::Widget, id: WidgetId) -> bool {
        if !widget.visibility().participates_in_layout() {
            return false;
        }
        if widget.id() == id {
            return true;
        }
        let mut found = false;
        widget.visit_children(&mut |child| found |= active_contains(child, id));
        found
    }
    fn exercise(app: &mut CellEditor, asset: db::AssetId) {
        let session = port(app);
        let before = author(&session, asset);
        let history = document_history(&session, asset);
        let cursor = session.author_cursor().unwrap();
        start_application_run_until_terminal(app);
        for visible in [true, false, true] {
            assert!(app.execute_command_id("view.output-console"));
            frame(app);
            let (region, host, container) = app
                .tool_view_owner("run-output")
                .expect("retained output view owner during exclusive runtime");
            let selected = app
                .declarative
                .runtime()
                .scene()
                .with_widget(host, |widget| {
                    let host = widget
                        .as_any()
                        .downcast_ref::<eui_components::SideBarHost>()
                        .unwrap();
                    (
                        host.active_key().map(str::to_owned),
                        host.is_visible(),
                        widget.bounds(),
                    )
                })
                .unwrap();
            let mut geometry = None;
            app.with_workbench_mut(|workbench| {
                assert!(workbench.has_exclusive_body());
                geometry = Some((
                    workbench.exclusive_auxiliary_region(),
                    workbench.region_bounds(region),
                ));
            });
            let (auxiliary, bounds) = geometry.unwrap();
            assert_eq!(
                auxiliary == Some(region),
                visible,
                "auxiliary={auxiliary:?} region={region:?} host={selected:?} bounds={bounds:?}"
            );
            assert_eq!(
                active_contains(
                    app.declarative.runtime().scene().root(),
                    app.run_output.log_source()
                ),
                visible,
                "active console tree disagrees: auxiliary={auxiliary:?} host={selected:?} bounds={bounds:?}"
            );
            if visible {
                assert_eq!(selected.0.as_deref(), Some(container.as_str()));
                assert!(
                    selected.1,
                    "output host collapsed despite selected auxiliary: {selected:?}"
                );
                assert!(
                    bounds.width() > 0. && bounds.height() > 0.,
                    "auxiliary geometry: {bounds:?}"
                );
                assert!(
                    selected.2.width() > 0. && selected.2.height() > 0.,
                    "output host geometry: {selected:?}"
                );
                let output = app
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(app.run_output.root_id(), |widget| widget.bounds())
                    .unwrap();
                assert!(
                    output.width() > 0. && output.height() > 0.,
                    "output geometry: {output:?}; host={selected:?}"
                );
            }
            assert_eq!(author(&session, asset), before);
            assert_eq!(document_history(&session, asset), history);
            assert_eq!(session.author_cursor().unwrap(), cursor);
        }
        app.stop_application_run();
        frame(app);
        app.with_workbench_mut(|workbench| {
            assert!(!workbench.has_exclusive_body());
            assert_eq!(workbench.exclusive_auxiliary_region(), None);
        });
        assert!(active_contains(
            app.declarative.runtime().scene().root(),
            app.run_output.log_source()
        ));
        assert_eq!(author(&session, asset), before);
        assert_eq!(document_history(&session, asset), history);
        assert_eq!(session.author_cursor().unwrap(), cursor);
    }
    let (_first_temp, mut app, first_ui, _) = ui_main();
    let save = app.project_controller.save_project();
    settle(&mut app, Some(save));
    let (second_temp, mut second, second_ui, _) = ui_main();
    let save = second.project_controller.save_project();
    settle(&mut second, Some(save));
    let second_project = second.project_controller.current_project_id();
    let close = second.project_controller.close_project();
    settle(&mut second, Some(close));
    drop(second);
    exercise(&mut app, first_ui);
    let generation = app.project_controller.application_session_generation();
    let opened = app
        .project_controller
        .open_project(crate::command::ProjectSelection::NativePath(
            second_temp
                .path()
                .join("blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(opened));
    assert_eq!(app.project_controller.current_project_id(), second_project);
    assert_ne!(
        app.project_controller.application_session_generation(),
        generation
    );
    exercise(&mut app, second_ui);
}
