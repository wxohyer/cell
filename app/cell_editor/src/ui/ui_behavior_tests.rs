//! End-to-end UI behavior tests on an isolated ProjectSession and a real EUI runtime.
//! Author setup uses the production Project Commands; runtime input uses the same
//! semantic automation entry point as native interaction, with no injected messages.
use super::blueprint_tests::{create_asset, open, settle};
use super::*;
use crate::automation::{RuntimeIntent, RuntimeUiAction, RuntimeUiScalar};
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use crate::run_output::RunOutputKind;
use crate::titlebar_toolbar::{PrimaryAction, TitlebarToolbar};
use blueprint_editor::{NodeId, NodeTemplate};
use cell_project::{ProjectAuthorDocumentRequest, ProjectEntrypointQuery, ProjectSessionHandle};
use cell_semantics::SemanticValue;
use cell_storage::OperationContext;
use eui_winit::PlatformKind;
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};
use ui_editor_frontend::author_view::{
    UiAuthorSurface, UiEventHandlerAction, UiEventHandlerIntent,
};

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn empty_ui() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let temporary = tempfile::tempdir().unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("behavior-test.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    assert_main_is_unset(&app);
    (temporary, app, ui)
}

fn session(app: &CellEditor) -> ProjectSessionHandle {
    app.project_controller.application_run_source().unwrap().0
}
fn assert_main_is_unset(app: &CellEditor) {
    let session = session(app);
    let snapshot = session.current_explorer_snapshot().unwrap();
    let main = pollster::block_on(session.query_entrypoint(ProjectEntrypointQuery {
        project: snapshot.project_id,
        role: "main".into(),
        expected_revision: cell_project::ProjectRevision::new(snapshot.generation),
    }))
    .unwrap();
    assert!(
        main.entry.is_none(),
        "UI tests must neither require nor modify main"
    );
}
fn author(app: &CellEditor, ui: db::AssetId) -> cell_project::ProjectAuthorDocument {
    let session = session(app);
    let snapshot = session.current_explorer_snapshot().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: snapshot.project_id,
            asset: ui,
            expected_project_revision: cell_project::ProjectRevision::new(snapshot.generation),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}
fn frame(app: &mut CellEditor) {
    let input = input::UiInputCollector::default().next_frame_with_delta(None, 0.1);
    let output = app.update(&input, SIZE);
    app.process_frame(output, SIZE);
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
fn await_prepared(app: &mut CellEditor, ready: mpsc::Receiver<()>) {
    ready
        .recv_timeout(Duration::from_secs(30))
        .expect("run preparation must complete");
    frame(app);
    frame(app);
}
fn toolbar_source(app: &mut CellEditor, action: PrimaryAction) -> WidgetId {
    app.sync_editor_titlebar();
    let toolbar = app
        .editor_titlebar
        .as_ref()
        .expect("current author toolbar")
        .0;
    app.declarative
        .runtime()
        .scene()
        .with_widget(toolbar, |widget| {
            widget
                .as_any()
                .downcast_ref::<TitlebarToolbar>()
                .unwrap()
                .action_id(action)
                .expect("shared UI test entry")
        })
        .unwrap()
}
fn toolbar_activate(app: &mut CellEditor, action: PrimaryAction) {
    let source = toolbar_source(app, action);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(source, |w| w.is_enabled())
            .unwrap(),
        "{action:?}"
    );
    assert!(
        app.handle_editor_titlebar_action(&eui::UiAction::new(
            source,
            eui::UiActionKind::Activated
        ))
    );
}
fn start_current_ui(app: &mut CellEditor) {
    let ready = completion(app);
    // Main user intention shared by the UI page and its embedded Logic page.
    toolbar_activate(app, PrimaryAction::UiTest);
    await_prepared(app, ready);
    assert!(
        app.ui_behavior_test_running(),
        "{}",
        app.application_run_ui.status
    );
    assert!(app.application_run_ui.ui_test_view_key.is_some());
}
fn identity(app: &CellEditor) -> (::blueprint::RunId, ::blueprint::OwnerHandle) {
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    (live.run.observe().run, live.run.root_owner())
}
fn print_texts(app: &CellEditor) -> Vec<String> {
    app.run_output
        .entries()
        .iter()
        .filter(|entry| entry.kind == RunOutputKind::Print)
        .map(|entry| entry.text.clone())
        .collect()
}
fn perform(app: &mut CellEditor, tag: &str, action: RuntimeUiAction) {
    let owner = identity(app).1.into();
    let observe = |app: &mut CellEditor| {
        app.automation_runtime_intent(
            "observe UI behavior test".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap()
    };
    let observation = observe(app);
    if observation["interaction_blocked"] == true {
        eprintln!(
            "UI test overlays: {:#?}",
            app.declarative
                .runtime()
                .scene()
                .overlay_manager()
                .entries()
        );
    }
    let node = observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == tag)
        .unwrap();
    app.automation_runtime_intent(
        "focus behavior control".into(),
        RuntimeIntent::UiPerform {
            owner,
            expected_generation: node["input_generation"].as_str().unwrap().into(),
            target: serde_json::from_value(node["target"].clone()).unwrap(),
            action: RuntimeUiAction::Focus,
        },
    )
    .unwrap_or_else(|error| {
        panic!(
            "runtime focus failed: {error:?}; target={node}; run_bounds={:?}; overlays={:#?}",
            app.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .bounds,
            app.declarative
                .runtime()
                .scene()
                .overlay_manager()
                .entries()
        );
    });
    // Outer UiScene focus is queued. Consume that real input transition before
    // observing the newly focused runtime control, as native event delivery does.
    frame(app);
    let observation = observe(app);
    let node = observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == tag)
        .unwrap();
    let result = app
        .automation_runtime_intent(
            "interact with behavior control".into(),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation: node["input_generation"].as_str().unwrap().into(),
                target: serde_json::from_value(node["target"].clone()).unwrap(),
                action,
            },
        )
        .unwrap();
    assert_eq!(result["accepted"], true);
    // Drive the actual runtime scheduler; no direct VM invocation or output injection.
    for _ in 0..8 {
        if !app.application_run_ui.needs_frame() {
            break;
        }
        frame(app);
    }
}
fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}
fn create_node(app: &mut CellEditor, template: NodeTemplate) -> NodeId {
    let old: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    edit(
        app,
        BlueprintEditKind::Create {
            template,
            position: Vec2::new(300., 100.),
        },
    );
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !old.contains(&n.id))
        .unwrap()
        .id
}
fn connect(app: &mut CellEditor, from: NodeId, from_index: usize, to: NodeId, to_index: usize) {
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let from_pin = graph.node(from).unwrap().pin_id(from_index).unwrap();
    let to_pin = graph.node(to).unwrap().pin_id(to_index).unwrap();
    edit(
        app,
        BlueprintEditKind::Connect {
            from_node: from,
            from_pin,
            to_node: to,
            to_pin,
        },
    );
}
fn ensure_event(app: &mut CellEditor, ui: db::AssetId, tag: &str, event: &str) -> NodeId {
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let document = snapshot.document.as_ref().unwrap();
    let target = document.nodes.values().find(|n| n.tag == tag).unwrap().id;
    let intent = UiEventHandlerIntent {
        project: snapshot.project,
        asset: ui,
        project_revision: snapshot.project_revision,
        root: document.root,
        revision: snapshot.document_revision,
        target: Some(target),
        host_event: event.into(),
        action: UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(app, Some(outcome));
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    ui_editor::behavior::event_handler_entry(
        snapshot.document.as_ref().unwrap(),
        event,
        Some(target),
    )
    .unwrap()
    .1
}
fn place_widget(app: &mut CellEditor, tag: &str, top: f32) {
    let document = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap();
    let node = document
        .nodes
        .values()
        .find(|node| node.tag == tag)
        .unwrap();
    let id = node.id;
    let mut slot = *document.layout(id).unwrap();
    let ui_editor::layout_document::StoredSlot::Overlay { item, .. } = &mut slot else {
        panic!("new UI must use an Overlay slot for fixture controls");
    };
    item.margin[0] = 20.;
    item.margin[1] = top;
    let outcome = app.project_controller.ui_set_layouts(vec![(id, slot)]);
    settle(app, Some(outcome));
}
struct Controls {
    click: NodeId,
    value_changed: NodeId,
}
fn controls(app: &mut CellEditor, ui: db::AssetId) -> Controls {
    for tag in ["Button", "Slider"] {
        let outcome = app.project_controller.ui_create_widget(tag, None);
        settle(app, Some(outcome));
    }
    // Match the native acceptance layout: controls are separately reachable.
    place_widget(app, "Button", 20.);
    place_widget(app, "Slider", 100.);
    let click = ensure_event(app, ui, "Button", "ui.activate");
    let value_changed = ensure_event(app, ui, "Slider", "ui.value_changed");
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(app, None);
    let print = create_node(app, NodeTemplate::PrintString);
    edit(
        app,
        BlueprintEditKind::SetProperty {
            node: print,
            name: "blueprint.value".into(),
            value: SemanticValue::Text("按钮验证通过".into()),
        },
    );
    connect(app, click, 0, print, 0);
    let print = create_node(app, NodeTemplate::PrintString);
    connect(app, value_changed, 0, print, 0);
    connect(app, value_changed, 1, print, 1);
    let selected = app.project_controller.blueprint_select_node(None);
    settle(app, Some(selected));
    assert!(app.project_controller.blueprint_selected_nodes().is_empty());
    Controls {
        click,
        value_changed,
    }
}

#[test]
fn current_ui_test_without_main_or_event_selection_keeps_events_alive_across_author_pages() {
    let (_temporary, mut app, ui) = empty_ui();
    let _controls = controls(&mut app, ui);
    let session = session(&app);
    let before = author(&app, ui);
    assert!(
        before.document.dirty,
        "test the current confirmed unsaved UI contents"
    );
    let revision = session.current_explorer_snapshot().unwrap().generation;
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    // Start directly from the embedded Logic page, with both event entries unselected.
    start_current_ui(&mut app);
    let initial = identity(&app);
    assert!(
        print_texts(&app).is_empty(),
        "full UI testing must await actual control events"
    );
    for _ in 0..3 {
        perform(&mut app, "Button", RuntimeUiAction::Activate);
    }
    for value in [0.125, 0.375, 0.625] {
        perform(
            &mut app,
            "Slider",
            RuntimeUiAction::SetValue {
                value: RuntimeUiScalar::Number(value),
            },
        );
    }
    assert_eq!(
        print_texts(&app),
        [
            "按钮验证通过",
            "按钮验证通过",
            "按钮验证通过",
            "0.125",
            "0.375",
            "0.625"
        ]
    );
    for surface in [
        UiAuthorSurface::Layout,
        UiAuthorSurface::Logic,
        UiAuthorSurface::Layout,
    ] {
        app.set_ui_author_surface(surface).unwrap();
        settle(&mut app, None);
        let expected_kind = if surface == UiAuthorSurface::Logic {
            EditorKind::Blueprint
        } else {
            EditorKind::Ui
        };
        let expected_sidebar = if surface == UiAuthorSurface::Logic {
            "blueprint-hierarchy-view"
        } else {
            "ui-hierarchy-view"
        };
        // Settling processes the real canvas-focus/ViewGrid navigation action.
        // AssetKind::Ui must not overwrite the embedded Logic page's sidebar.
        assert_eq!(app.structure_editor, Some(expected_kind));
        let active_sidebar = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.primary_side_bar, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::SideBarHost>()
                    .unwrap()
                    .active_key()
                    .map(str::to_owned)
            })
            .unwrap();
        assert_eq!(active_sidebar.as_deref(), Some(expected_sidebar));
        assert_eq!(
            identity(&app),
            initial,
            "page navigation must preserve the run and owner"
        );
        assert!(app.ui_behavior_test_running());
        perform(&mut app, "Button", RuntimeUiAction::Activate);
    }
    assert_eq!(print_texts(&app).len(), 9);
    assert_eq!(
        author(&app, ui),
        before,
        "runtime slider values are not author values"
    );
    let retained = print_texts(&app);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    frame(&mut app);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.ui_test_view_key.is_none());
    assert!(!app.ui_behavior_test_running());
    assert_eq!(
        print_texts(&app),
        retained,
        "stop retains all printed records"
    );
    assert!(app.run_output.status().contains("已停止"));
    assert_eq!(
        session.current_explorer_snapshot().unwrap().generation,
        revision
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    assert_eq!(
        author(&app, ui),
        before,
        "bytes, author revision and dirty state remain identical"
    );
    assert_main_is_unset(&app);
}

#[test]
fn empty_ui_without_behavior_or_main_tests_from_both_author_pages_without_author_edits() {
    let (_temporary, mut app, ui) = empty_ui();
    assert!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .behavior
            .is_none()
    );
    let before = author(&app, ui);
    let session = session(&app);
    let history = session.history_state().unwrap();
    for surface in [UiAuthorSurface::Layout, UiAuthorSurface::Logic] {
        app.set_ui_author_surface(surface).unwrap();
        settle(&mut app, None);
        if surface == UiAuthorSurface::Layout {
            start_current_ui(&mut app);
        } else {
            let ready = completion(&mut app);
            let (_, expected_revision, _) =
                app.project_controller.application_run_source().unwrap();
            let accepted = app
                .automation_runtime_intent(
                    "test current UI via formal runtime endpoint".into(),
                    RuntimeIntent::TestUi {
                        asset: ui,
                        expected_revision,
                    },
                )
                .unwrap();
            assert_eq!(accepted["runtime_pending"], true);
            await_prepared(&mut app, ready);
            assert!(app.ui_behavior_test_running());
            assert!(app.application_run_ui.ui_test_view_key.is_some());
        }
        assert!(print_texts(&app).is_empty());
        toolbar_activate(&mut app, PrimaryAction::UiTestStop);
        settle(&mut app, None);
        assert_eq!(author(&app, ui), before);
        assert_eq!(session.history_state().unwrap(), history);
        assert_main_is_unset(&app);
    }
}

#[test]
fn explicit_event_once_runs_only_requested_zero_argument_entry_and_retains_output() {
    let (_temporary, mut app, ui) = empty_ui();
    let controls = controls(&mut app, ui);
    let before = author(&app, ui);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let ready = completion(&mut app);
    app.trigger_event_once(crate::blueprint_surface::EventOnceRequest {
        context,
        node: controls.click,
    })
    .unwrap();
    await_prepared(&mut app, ready);
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    assert!(!app.ui_behavior_test_running());
    // A one-shot graph has deliberately retired its host event registrations.
    for _ in 0..2 {
        perform(&mut app, "Button", RuntimeUiAction::Activate);
    }
    perform(
        &mut app,
        "Slider",
        RuntimeUiAction::SetValue {
            value: RuntimeUiScalar::Number(0.875),
        },
    );
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    app.stop_application_run();
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    assert_eq!(author(&app, ui), before);
    assert_main_is_unset(&app);
}

#[test]
fn parameterized_event_once_reports_error_without_creating_a_runtime_or_author_edits() {
    let (_temporary, mut app, ui) = empty_ui();
    let controls = controls(&mut app, ui);
    let before = author(&app, ui);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let ready = completion(&mut app);
    app.trigger_event_once(crate::blueprint_surface::EventOnceRequest {
        context,
        node: controls.value_changed,
    })
    .unwrap();
    await_prepared(&mut app, ready);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(!app.ui_behavior_test_running());
    assert!(
        app.run_output
            .entries()
            .iter()
            .any(|entry| entry.kind == RunOutputKind::Error && entry.text.contains("参数"))
    );
    assert_eq!(author(&app, ui), before);
    assert_main_is_unset(&app);
}

#[test]
fn current_ui_compile_failure_is_retained_and_never_installs_partial_runtime() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    // A typed author node without its declaration is a valid editable intermediate
    // state; compilation must reject it with a persistent, visible diagnostic.
    create_node(&mut app, NodeTemplate::HostQuery);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    let ready = completion(&mut app);
    app.test_current_ui().unwrap();
    await_prepared(&mut app, ready);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.ui_test_view_key.is_none());
    assert!(
        app.run_output
            .entries()
            .iter()
            .any(|entry| entry.kind == RunOutputKind::Error
                && entry.text.contains("host operation is unselected"))
    );
    let errors = app.run_output.entries().clone();
    frame(&mut app);
    assert_eq!(app.run_output.entries(), &errors);
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_main_is_unset(&app);
}

#[test]
fn current_ui_test_continues_dispatching_text_input_events_without_changing_author_text() {
    let (_temporary, mut app, ui) = empty_ui();
    let outcome = app.project_controller.ui_create_widget("TextInput", None);
    settle(&mut app, Some(outcome));
    place_widget(&mut app, "TextInput", 180.);
    let changed = ensure_event(&mut app, ui, "TextInput", "ui.value_changed");
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    let print = create_node(&mut app, NodeTemplate::PrintString);
    connect(&mut app, changed, 0, print, 0);
    connect(&mut app, changed, 1, print, 1);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_current_ui(&mut app);
    for text in ["第一次输入", "第二次输入", "继续输入"] {
        perform(
            &mut app,
            "TextInput",
            RuntimeUiAction::SetText { value: text.into() },
        );
    }
    assert_eq!(print_texts(&app), ["第一次输入", "第二次输入", "继续输入"]);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    assert_eq!(print_texts(&app), ["第一次输入", "第二次输入", "继续输入"]);
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_main_is_unset(&app);
}

#[test]
fn modal_still_blocks_runtime_ui_input_without_changing_author_or_restarting_run() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_current_ui(&mut app);
    let initial = identity(&app);
    let owner = initial.1.into();
    // Mount settings beside the runtime, so the modal (not a hidden test tab)
    // is what prevents input below it.
    let author_key = format!("{}/{}", before.project, ui);
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.ids.editor_focus_target,
        |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let group = grid
                .snapshot()
                .groups
                .iter()
                .find(|group| group.view_order.contains(&author_key))
                .unwrap()
                .key
                .clone();
            assert!(grid.set_active_view(&group, &author_key));
        },
    );
    app.open_project_settings().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while app.project_settings.needs_frame() {
        frame(&mut app);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let name = app
        .project_settings
        .template_outputs_mut()
        .into_iter()
        .find_map(|output| output.id("settings-name"))
        .unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: name,
            action: eui::SemanticsAction::SetValue("未保存的设置输入".into()),
        });
    frame(&mut app);
    assert!(app.project_settings.dirty());
    assert!(app.ui_behavior_test_view_visible());
    assert!(
        app.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_none(),
        "常驻设置页本身不应形成模态屏障"
    );
    let (settings_key, tabs_id) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let grid = widget
                .as_any()
                .downcast_ref::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let key = grid.active_view_key().unwrap().to_owned();
            let mut source = None;
            widget.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>()
                    && tabs
                        .pages()
                        .iter()
                        .any(|page| page.key() == Some(key.as_str()))
                {
                    source = Some(child.id());
                }
            });
            (key, source.unwrap())
        })
        .unwrap();
    assert!(app.handle_project_settings_action(
        &eui::UiAction::new(tabs_id, UiActionKind::CloseRequested).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(settings_key)),
            },
        ),
    ));
    frame(&mut app);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
    );
    let observation = app
        .automation_runtime_intent(
            "observe modal input barrier".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    assert_eq!(observation["interaction_blocked"], true);
    let target = observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == "Button")
        .unwrap();
    assert!(target["actions"].as_array().unwrap().is_empty());
    let rejected = app
        .automation_runtime_intent(
            "activate runtime behind actual modal".into(),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation: target["input_generation"].as_str().unwrap().into(),
                target: serde_json::from_value(target["target"].clone()).unwrap(),
                action: RuntimeUiAction::Activate,
            },
        )
        .unwrap_err();
    assert_eq!(rejected.code, "interaction_blocked");
    assert!(print_texts(&app).is_empty());
    assert_eq!(identity(&app), initial);
    let cancel = app
        .project_settings
        .template_outputs_mut()
        .into_iter()
        .find_map(|output| output.id("settings-confirm-cancel"))
        .unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: cancel,
            action: eui::SemanticsAction::Activate,
        });
    frame(&mut app);
    assert!(app.project_settings.dirty(), "取消关闭保留设置草稿");
    assert!(app.ui_behavior_test_view_visible());
    // Moving runtime focus still requires confirming or cancelling author Draft.
    let discard = app
        .project_settings
        .template_outputs_mut()
        .into_iter()
        .find_map(|output| output.id("settings-discard"))
        .unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: discard,
            action: eui::SemanticsAction::Activate,
        });
    frame(&mut app);
    assert!(!app.project_settings.dirty());
    perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    assert_eq!(identity(&app), initial);
    open(&mut app, ui);
    frame(&mut app);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    settle(&mut app, None);
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_main_is_unset(&app);
}

#[test]
fn stop_ui_test_preserves_author_draft_created_while_runtime_was_active() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    start_current_ui(&mut app);
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    settle(&mut app, None);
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
    let fields = app
        .ui_inspector_rows
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id("ui-row-text")?)))
        .collect::<Vec<_>>();
    let field = fields
        .into_iter()
        .find_map(|(label, input)| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(label, |widget| {
                    (widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == "名称")
                        .then_some(input)
                })
                .flatten()
        })
        .expect("author name field");
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    let cursor = session(&app).author_cursor().unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: field,
            action: eui::SemanticsAction::SetValue("停止测试后保留的未确认名称".into()),
        });
    frame(&mut app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    assert!(
        app.ui_inspector_rows
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author(&app, ui), before);
    let stop = toolbar_source(&mut app, PrimaryAction::UiTestStop);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: stop,
            action: eui::SemanticsAction::Activate,
        });
    let output = app.update(&Default::default(), SIZE);
    assert!(
        !output
            .actions
            .iter()
            .any(|action| action.source == field && action.kind == eui::UiActionKind::Submitted),
        "stopping must never confirm the author's new draft"
    );
    app.process_frame(output, SIZE);
    settle(&mut app, None);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    let retained = app
        .declarative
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
        .expect("same author field survives runtime teardown");
    assert_eq!(retained, "停止测试后保留的未确认名称");
    assert!(
        app.ui_inspector_rows
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_eq!(session(&app).author_cursor().unwrap(), cursor);
    assert_main_is_unset(&app);
}

#[test]
fn moving_test_view_into_author_tabs_retires_hidden_input_and_reactivates_same_run() {
    use eui_components::WorkbenchViewGrid;
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_current_ui(&mut app);
    let initial = identity(&app);
    let owner = initial.1.into();
    let test_key = app.application_run_ui.ui_test_view_key.clone().unwrap();
    let author_key = format!("{}/{}", before.project, ui);
    let author_group = app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.editor_focus_target, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            let group = grid
                .snapshot()
                .groups
                .iter()
                .find(|group| group.view_order.contains(&author_key))
                .unwrap()
                .key
                .clone();
            assert!(grid.move_view(&test_key, &group, 1));
            assert!(grid.set_active_view(&group, &author_key));
            group
        })
        .unwrap();
    frame(&mut app);
    assert_eq!(identity(&app), initial);
    let hidden = app
        .automation_runtime_intent(
            "observe inactive runtime tab".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    assert_eq!(hidden["interaction_blocked"], true);
    let button = hidden["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == "Button")
        .unwrap();
    assert_eq!(button["visible"], false);
    assert!(button["actions"].as_array().unwrap().is_empty());
    let rejected = app
        .automation_runtime_intent(
            "focus hidden runtime tab".into(),
            RuntimeIntent::UiPerform {
                owner,
                expected_generation: button["input_generation"].as_str().unwrap().into(),
                target: serde_json::from_value(button["target"].clone()).unwrap(),
                action: RuntimeUiAction::Focus,
            },
        )
        .unwrap_err();
    assert_eq!(rejected.code, "interaction_blocked");
    assert!(print_texts(&app).is_empty());
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.ids.editor_focus_target,
        |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap()
                    .set_active_view(&author_group, &test_key)
            );
        },
    );
    frame(&mut app);
    assert_eq!(identity(&app), initial);
    perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    assert_eq!(identity(&app), initial);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    settle(&mut app, None);
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_main_is_unset(&app);
}
