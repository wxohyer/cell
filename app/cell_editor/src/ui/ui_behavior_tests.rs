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

pub(super) fn empty_ui() -> (tempfile::TempDir, CellEditor, db::AssetId) {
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
pub(super) fn author(app: &CellEditor, ui: db::AssetId) -> cell_project::ProjectAuthorDocument {
    // Observe the last accepted document even while a writer is queued.
    // Installing a run is deliberately blocked during that interval.
    let session = app.project_controller.automation_session().unwrap();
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
pub(super) fn frame(app: &mut CellEditor) {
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
    let sequence = app.application_run_ui.next_sequence;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    ready
        .recv_timeout(Duration::from_secs(30))
        .expect("run preparation must complete");
    // A task wake is not the final preparation receipt. Consume the exact
    // sequence before checking output, without advancing a VM or its clock.
    loop {
        // The owning Host also consumes breakpoint-configuration receipts,
        // which may gate installation even when compilation has completed.
        eui_winit::EuiApplication::service_host_work(app);
        if app
            .application_run_ui
            .automation_start_outcome
            .as_ref()
            .is_some_and(|(completed, _)| *completed == sequence)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "run preparation {sequence} did not finish: {}",
            app.application_run_ui.status
        );
        let _ = ready.recv_timeout(Duration::from_millis(1));
    }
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
pub(super) fn start_current_ui(app: &mut CellEditor) {
    let ready = completion(app);
    // Main user intention shared by the UI page and its embedded Logic page.
    toolbar_activate(app, PrimaryAction::UiTest);
    await_prepared(app, ready);
    assert!(
        app.ui_behavior_test_running(),
        "{}",
        app.application_run_ui.status
    );
    assert!(app.application_run_ui.ui_test_window.is_some());
}
pub(super) fn identity(app: &CellEditor) -> (::blueprint::RunId, ::blueprint::OwnerHandle) {
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    (live.run.observe().run, live.run.root_owner())
}
pub(super) fn print_texts(app: &CellEditor) -> Vec<String> {
    app.run_output
        .entries()
        .iter()
        .filter(|entry| entry.kind == RunOutputKind::Print)
        .map(|entry| entry.text.clone())
        .collect()
}
pub(super) fn perform(app: &mut CellEditor, tag: &str, action: RuntimeUiAction) {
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
pub(super) fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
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
pub(super) fn ensure_event(
    app: &mut CellEditor,
    ui: db::AssetId,
    tag: &str,
    event: &str,
) -> NodeId {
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
pub(super) fn place_widget(app: &mut CellEditor, tag: &str, top: f32) {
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

#[cfg(feature = "memory-authoring-test")]
fn ui_scalar_projection_setup() -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    NodeId,
    crate::project_controller::tests::fixture_author_reads::Observations,
) {
    let (temporary, mut app, ui) = empty_ui();
    let created = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(created));
    ensure_event(&mut app, ui, "Button", "ui.activate");
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    let constant = create_node(&mut app, NodeTemplate::Float);
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: constant,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(0.5),
        },
    );
    // Establish a real, complete owner projection and published setup before
    // instrumenting the same Session. Recovery from the original handle drains
    // before the wrapper identity changes; no pending writer is replaced.
    let refreshed = app.project_controller.ui_refresh();
    settle(&mut app, Some(refreshed));
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let output = app.update(&Default::default(), SIZE);
        app.process_frame(output, SIZE);
        let pending = app.project_controller.has_pending_operation()
            || app.project_controller.has_pending_author_operation()
            || app.project_controller.has_pending_publication();
        let recovery_pending = app.recovery_prompt_needs_frame();
        let source = app.project_controller.automation_session().unwrap();
        let project = app.project_controller.current_project_id().unwrap();
        let published = match source
            .edit_cursor()
            .and_then(|cursor| source.session_is_fully_published(project, cursor))
        {
            Ok(published) => published,
            Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => false,
            Err(error) => panic!("published UI setup qualification failed: {error}"),
        };
        let mut background = app
            .project_controller
            .background_poll_observation_for_test();
        if !pending
            && !recovery_pending
            && published
            && background.needs_thumbnail_metadata_qualification()
        {
            // This fixture has no DeviceResources. Supply only the normal
            // cache/metadata idle turn; optional GPU generation remains absent.
            app.project_controller
                .request_asset_thumbnail_cache_lookup();
            background = app
                .project_controller
                .background_poll_observation_for_test();
        }
        if !pending && !recovery_pending && published && !background.blocks_author_boundary() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "published UI setup must drain original author/recovery IO: pending={pending} published={published} recovery={recovery_pending}; {}",
            app.project_controller.source_busy_observation_for_test()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let observed = crate::project_controller::tests::fixture_author_reads::install_observed(
        &mut app.project_controller,
    );
    settle(&mut app, None);
    (temporary, app, ui, constant, observed)
}

#[cfg(feature = "memory-authoring-test")]
fn deferred_ui_scalar_fixture() -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    NodeId,
    crate::project_controller::tests::fixture_author_reads::Observations,
) {
    let (temporary, mut app, ui, constant, observed) = ui_scalar_projection_setup();
    let before = observed.document_reads(ui);
    let revision = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;

    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: constant,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(0.75),
        },
    );
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(constant)
            .unwrap()
            .property,
        blueprint_editor::NodeProperty::Float(0.75)
    );
    assert_eq!(
        observed.document_reads(ui),
        before,
        "incremental scalar must not reread its complete UI owner"
    );
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        revision,
        "retained UI body is display payload, not the new author lease"
    );
    assert!(!app.project_controller.has_pending_operation());
    assert!(!app.project_controller.background_read_in_flight_for_test());
    (temporary, app, ui, constant, observed)
}

#[cfg(feature = "memory-authoring-test")]
fn assert_projected_constant(app: &CellEditor, ui: db::AssetId, node: NodeId) {
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(snapshot.asset, ui);
    let graph = app.project_controller.blueprint_graph_target().unwrap();
    let blueprint_editor::GraphTarget::Definition { graph, .. } = graph;
    let definition = snapshot
        .document
        .as_ref()
        .unwrap()
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert_eq!(
        definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|stored| stored.id == node)
            .unwrap()
            .property,
        blueprint_editor::NodeProperty::Float(0.75)
    );
    assert_eq!(snapshot.edit_cursor, session(app).author_cursor().unwrap());
    let current = author(app, ui);
    assert_eq!(snapshot.project_revision, current.project_revision);
    assert_eq!(snapshot.document_revision, current.document.revision);
    assert_eq!(snapshot.dirty, current.document.dirty);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn deferred_ui_projection_reacquires_once_on_layout_without_replaying_scalar() {
    let (_temporary, mut app, ui, constant, observed) = deferred_ui_scalar_fixture();
    let source = session(&app);
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap();
    let published = source.current_explorer_snapshot().unwrap().generation;
    let reads = observed.image_requests(ui);
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    settle(&mut app, None);
    assert!(
        app.project_controller.ui_error().is_none(),
        "Layout must reacquire the deferred owner through the real read lane: {:?}",
        app.project_controller.ui_error()
    );
    assert_eq!(
        observed.image_requests(ui),
        reads + 1,
        "one authorized owner image on activation"
    );
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        published
    );
    assert_eq!(observed.document_saves(), 0);
    assert_projected_constant(&app, ui, constant);
    let reads = observed.image_requests(ui);
    for _ in 0..3 {
        app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
        frame(&mut app);
    }
    assert_eq!(
        observed.image_requests(ui),
        reads,
        "an already current Layout does not reread"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn deferred_ui_logic_titlebar_save_publishes_owner_and_layout_reacquires_saved_image() {
    let (_temporary, mut app, ui, constant, observed) = deferred_ui_scalar_fixture();
    let source = session(&app);
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap();
    let published = source.current_explorer_snapshot().unwrap().generation;
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
    let retained_layout_revision = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    toolbar_activate(&mut app, PrimaryAction::UiSave);
    settle(&mut app, None);
    assert_eq!(
        observed.document_saves(),
        1,
        "actual UI Logic titlebar Save must dispatch one owner publication; status={}",
        app.project_controller.ui_status()
    );
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        published + 1
    );
    assert_eq!(source.author_cursor().unwrap(), cursor);
    let saved_history = source.history_state().unwrap();
    assert_eq!(
        saved_history.undo_len,
        history.undo_len + 1,
        "one formal UndoSave checkpoint"
    );
    assert_eq!(saved_history.redo_len, history.redo_len);
    assert!(!author(&app, ui).document.dirty);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        retained_layout_revision,
        "publishing in Logic retains the inactive Layout body, never a new author lease"
    );
    let reads = observed.image_requests(ui);
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    settle(&mut app, None);
    assert!(
        app.project_controller.ui_error().is_none(),
        "saved owner must be reacquired: {:?}",
        app.project_controller.ui_error()
    );
    assert_eq!(observed.image_requests(ui), reads + 1);
    assert_projected_constant(&app, ui, constant);
    let published = source.current_explorer_snapshot().unwrap().generation;
    toolbar_activate(&mut app, PrimaryAction::UiSave);
    settle(&mut app, None);
    assert_eq!(
        observed.document_saves(),
        1,
        "clean Layout save does not dispatch another writer"
    );
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        published
    );
    assert_eq!(source.history_state().unwrap(), saved_history);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn deferred_ui_late_scalar_accepted_after_layout_activation_resumes_one_read() {
    let (_temporary, mut app, ui, constant, observed) = ui_scalar_projection_setup();
    let source = session(&app);
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap().unwrap();
    let published = source.current_explorer_snapshot().unwrap().generation;
    let reads = observed.document_reads(ui);
    let images = observed.image_requests(ui);
    let release = app.project_controller.pause_writer_for_test();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node: constant,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(0.75),
        },
    });
    assert!(app.project_controller.has_pending_author_operation());
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    assert_eq!(source.author_cursor().unwrap(), Some(cursor));
    release.send(()).unwrap();
    settle(&mut app, None);
    assert!(
        app.project_controller.ui_error().is_none(),
        "late Accepted must resume the current Layout: {:?}",
        app.project_controller.ui_error()
    );
    assert_eq!(observed.document_reads(ui), reads);
    // One Blueprint receipt metadata lease and one resumed Layout image.
    assert_eq!(observed.image_requests(ui), images + 2);
    assert_eq!(observed.document_saves(), 0);
    assert_eq!(
        source.current_explorer_snapshot().unwrap().generation,
        published
    );
    assert_eq!(source.author_cursor().unwrap().unwrap().seq, cursor.seq + 1);
    assert_eq!(
        source.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert_projected_constant(&app, ui, constant);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn deferred_ui_terminal_read_failure_stays_visible_until_explicit_refresh() {
    let (_temporary, mut app, ui, constant, observed) = deferred_ui_scalar_fixture();
    let source = session(&app);
    let history = source.history_state().unwrap();
    let cursor = source.author_cursor().unwrap();
    let images = observed.image_requests(ui);
    observed.fail_images(Some(
        cell_project::ProjectSessionErrorCode::PermissionDenied,
    ));
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    let failed = app
        .project_controller
        .complete_pending_for_test(Default::default());
    assert_eq!(
        failed.error_code,
        Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                cell_project::ProjectSessionErrorCode::PermissionDenied
            )
        )
    );
    app.apply_project_outcome(failed);
    assert!(app.project_controller.ui_error().is_some());
    for _ in 0..3 {
        frame(&mut app);
    }
    assert_eq!(
        observed.image_requests(ui),
        images + 1,
        "a terminal read must not auto-resume every frame"
    );
    assert!(!app.project_controller.has_pending_operation());
    assert_eq!(observed.document_saves(), 0);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
    observed.fail_images(None);
    let refreshed = app.project_controller.ui_refresh();
    settle(&mut app, Some(refreshed));
    assert!(app.project_controller.ui_error().is_none());
    assert_eq!(observed.image_requests(ui), images + 2);
    assert_projected_constant(&app, ui, constant);
    assert_eq!(source.history_state().unwrap(), history);
    assert_eq!(source.author_cursor().unwrap(), cursor);
}

#[test]
fn current_ui_test_without_main_or_event_selection_keeps_events_alive_across_author_pages() {
    let (_temporary, mut app, ui) = empty_ui();
    // This test compares the confirmed, unsaved author snapshot throughout the
    // run. An unrelated wall-clock autosave can legitimately publish it during
    // a slow parallel suite; hold only that scheduler's publication admission.
    // Recovery flushing, real author commands and runtime input remain active.
    #[cfg(feature = "memory-authoring-test")]
    app.project_controller
        .hold_background_publication_for_test(true);
    let _controls = controls(&mut app, ui);
    let session = session(&app);
    let before = author(&app, ui);
    assert!(
        before.document.dirty,
        "test the current confirmed unsaved UI contents"
    );
    let revision = session.current_explorer_snapshot().unwrap().generation;
    let history = app.project_controller.document_history_for_test();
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
    let mut expected = print_texts(&app);
    for (index, surface) in [
        UiAuthorSurface::Layout,
        UiAuthorSurface::Logic,
        UiAuthorSurface::Layout,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            print_texts(&app),
            expected,
            "before page transition {index}: {surface:?}"
        );
        app.set_ui_author_surface(surface).unwrap();
        settle(&mut app, None);
        assert_eq!(
            print_texts(&app),
            expected,
            "page transition {index} to {surface:?} must not generate a control event"
        );
        // The sidebar follows the author surface while the UI owns both pages.
        let (editor, expected_sidebar) = match surface {
            UiAuthorSurface::Layout => (EditorKind::Ui, "ui-hierarchy-view"),
            UiAuthorSurface::Logic => (EditorKind::Blueprint, "blueprint-hierarchy-view"),
        };
        assert_eq!(
            app.project_controller.active_document(),
            Some((ui, EditorKind::Ui))
        );
        assert_eq!(app.structure_editor, Some(editor));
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
        expected.push("按钮验证通过".into());
        assert_eq!(
            print_texts(&app),
            expected,
            "one Button activation after transition {index} to {surface:?} must add exactly one Print"
        );
    }
    assert_eq!(
        print_texts(&app).len(),
        9,
        "complete Print sequence: {:?}",
        print_texts(&app)
    );
    assert_eq!(
        author(&app, ui),
        before,
        "runtime slider values are not author values"
    );
    let retained = print_texts(&app);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    frame(&mut app);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.ui_test_window.is_none());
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
    assert_eq!(app.project_controller.document_history_for_test(), history);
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
            .attachment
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
            assert!(app.application_run_ui.ui_test_window.is_some());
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
fn explicit_event_once_executes_without_a_window_and_retires_the_real_temporary_owner() {
    let (_temporary, mut app, ui) = empty_ui();
    let controls = controls(&mut app, ui);
    let print = click_print(&app);
    let delay = create_node(&mut app, NodeTemplate::Delay);
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: delay,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(0.5),
        },
    );
    connect(&mut app, controls.click, 0, delay, 0);
    connect(&mut app, delay, 2, print, 0);
    let before = author(&app, ui);
    let dock = dock_snapshot(&app);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let ready = completion(&mut app);
    app.trigger_event_once(crate::blueprint_surface::EventOnceRequest {
        context,
        node: controls.click,
    })
    .unwrap();
    await_prepared(&mut app, ready);
    let owner = identity(&app).1.into();
    assert!(app.application_run_ui.view.is_none());
    assert!(app.application_run_ui.ui_test_window.is_none());
    assert!(!has_exclusive_body(&app));
    assert_eq!(dock_snapshot(&app), dock);
    for _ in 0..10 {
        if app.application_run_ui.shared.borrow().is_none() {
            break;
        }
        frame(&mut app);
    }
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.event_once_started.is_none());
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    let stale = app
        .automation_runtime_intent(
            "observe retired once owner".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap_err();
    assert!(
        !stale.code.is_empty(),
        "a retired owner request must be rejected"
    );
    assert_eq!(dock_snapshot(&app), dock);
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
    // state; full UI compilation must reject it with a retained diagnostic.
    create_node(&mut app, NodeTemplate::HostQuery);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    let ready = completion(&mut app);
    app.test_current_ui().unwrap();
    await_prepared(&mut app, ready);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.ui_test_window.is_none());
    assert!(
        app.run_output
            .entries()
            .iter()
            .any(|entry| entry.kind == RunOutputKind::Error
                && entry.text.contains("host operation is unselected"))
    );
    let error = app
        .run_output
        .entries()
        .iter()
        .find(|entry| entry.kind == RunOutputKind::Error)
        .unwrap();
    assert_eq!(error.origin.origin, crate::output_service::OutputOrigin::Ui);
    assert_eq!(error.origin.asset, Some(ui));
    let errors = app.run_output.entries().clone();
    frame(&mut app);
    assert_eq!(app.run_output.entries(), &errors);
    let error_count = errors
        .iter()
        .filter(|entry| entry.kind == RunOutputKind::Error)
        .count();
    let ready = completion(&mut app);
    // Repeat the same full-UI request. An isolated event trial intentionally
    // excludes unrelated orphan nodes and is not another full-UI compile failure.
    app.test_current_ui().unwrap();
    await_prepared(&mut app, ready);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.ui_test_window.is_none());
    let after_errors = app
        .run_output
        .entries()
        .iter()
        .filter(|entry| entry.kind == RunOutputKind::Error)
        .collect::<Vec<_>>();
    assert_eq!(
        after_errors.len(),
        error_count + 1,
        "second preparation outcome: {:?}; retained output: {:?}",
        app.application_run_ui.automation_start_outcome,
        app.run_output.entries()
    );
    assert_eq!(
        after_errors.last().unwrap().origin.origin,
        crate::output_service::OutputOrigin::Ui
    );
    assert_eq!(after_errors.last().unwrap().origin.asset, Some(ui));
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
fn foreign_modal_still_blocks_runtime_ui_input_without_changing_author_or_restarting_run() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_current_ui(&mut app);
    let initial = identity(&app);
    let owner = initial.1.into();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_modal, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Modal>()
                .unwrap()
                .set_visible(true);
        });
    frame(&mut app);
    let observation = app
        .automation_runtime_intent(
            "observe a genuine foreign modal".into(),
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
            "activate behind foreign modal".into(),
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
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_modal, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Modal>()
                .unwrap()
                .set_visible(false);
        });
    frame(&mut app);
    perform(&mut app, "Button", RuntimeUiAction::Activate);
    assert_eq!(print_texts(&app), ["按钮验证通过"]);
    assert_eq!(identity(&app), initial);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    settle(&mut app, None);
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
}

#[test]
fn test_window_mask_blocks_author_pointer_and_accessibility_edits_until_stop() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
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
    let field = author_name_field(&mut app);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    start_current_ui(&mut app);
    let point = app
        .declarative
        .runtime()
        .scene()
        .with_widget(field, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    pointer_click(&mut app, point);
    assert_ne!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: field,
            action: eui::SemanticsAction::SetValue("遮罩禁止此作者修改".into()),
        });
    frame(&mut app);
    assert!(
        !app.inspector_host
            .ui
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    let stop = toolbar_source(&mut app, PrimaryAction::UiTestStop);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: stop,
            action: eui::SemanticsAction::Activate,
        });
    frame(&mut app);
    settle(&mut app, None);
    assert!(app.application_run_ui.shared.borrow().is_none());
    let field = author_name_field(&mut app);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: field,
            action: eui::SemanticsAction::SetValue("停止后可继续编辑的作者草稿".into()),
        });
    frame(&mut app);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    assert!(
        app.inspector_host
            .ui
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_main_is_unset(&app);
}

#[test]
fn floating_window_move_resize_close_preserve_dock_and_stale_close_cannot_stop_new_run() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let before = author(&app, ui);
    let dock = dock_snapshot(&app);
    start_current_ui(&mut app);
    let initial = identity(&app);
    let old_window = app.application_run_ui.ui_test_window.unwrap();
    assert_eq!(dock_snapshot(&app), dock);
    assert!(!has_exclusive_body(&app));
    let (title, _, _, old_position, old_size) = window_geometry(&app);
    pointer_drag(
        &mut app,
        title.min + Vec2::new(80., 14.),
        Vec2::new(40., 20.),
    );
    let (_, resize, _, position, _) = window_geometry(&app);
    assert_ne!(position, old_position);
    // Defaults may already be at their maximum. Exercise an actual shrink first.
    pointer_drag(
        &mut app,
        (resize.min + resize.max) * 0.5,
        Vec2::new(-80., -60.),
    );
    let (_, resize, _, _, shrunk) = window_geometry(&app);
    assert!(shrunk.x < old_size.x && shrunk.y < old_size.y);
    assert_runtime_viewport_matches_window(&mut app);
    pointer_drag(
        &mut app,
        (resize.min + resize.max) * 0.5,
        Vec2::new(25., 20.),
    );
    let (_, _, close, _, size) = window_geometry(&app);
    assert!(size.x > shrunk.x && size.y > shrunk.y);
    assert_runtime_viewport_matches_window(&mut app);
    assert_eq!(identity(&app), initial);
    assert_eq!(dock_snapshot(&app), dock);
    pointer_click(&mut app, (close.min + close.max) * 0.5);
    settle(&mut app, None);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(app.application_run_ui.ui_test_window.is_none());
    assert_eq!(author(&app, ui), before);
    start_current_ui(&mut app);
    let newer = identity(&app);
    assert_ne!(newer.0, initial.0);
    assert!(
        !app.handle_ui_test_window_action(&eui::UiAction::new(old_window, UiActionKind::Closed))
    );
    assert_eq!(identity(&app), newer);
    toolbar_activate(&mut app, PrimaryAction::UiTestStop);
    settle(&mut app, None);
    assert_eq!(dock_snapshot(&app), dock);
    assert_eq!(author(&app, ui), before);
}

#[test]
fn floating_ui_window_can_cover_output_without_clicking_through_to_the_log() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    app.show_run_output();
    settle(&mut app, None);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    let dock = dock_snapshot(&app);
    start_current_ui(&mut app);
    let log = app.run_output.log_source();
    let console = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.run_output.root_id(), |widget| widget.bounds())
        .unwrap();
    let (_, resize, _, _, size) = window_geometry(&app);
    pointer_drag(
        &mut app,
        (resize.min + resize.max) * 0.5,
        Vec2::new(320. - size.x, 200. - size.y),
    );
    let (title, _, _, _, _) = window_geometry(&app);
    pointer_drag(
        &mut app,
        title.min + Vec2::new(80., 14.),
        Vec2::new(console.min.x + 24., console.min.y) - title.min,
    );
    assert_runtime_viewport_matches_window(&mut app);
    let owner = identity(&app).1;
    let observation = app
        .automation_runtime_intent(
            "observe floating UI over output".into(),
            RuntimeIntent::UiObserve {
                owner: owner.into(),
            },
        )
        .unwrap();
    let button = observation["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == "Button")
        .unwrap();
    let bounds = &button["bounds"];
    let local = Vec2::new(
        (bounds["x"].as_f64().unwrap() + bounds["width"].as_f64().unwrap() * 0.5) as f32,
        (bounds["y"].as_f64().unwrap() + bounds["height"].as_f64().unwrap() * 0.5) as f32,
    );
    let point = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .regions[&owner]
        .min
        + local;
    assert!(point.x > console.min.x && point.x < console.max.x);
    assert!(point.y > console.min.y && point.y < console.max.y);
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .topmost_blocking(point)
            .map(|overlay| overlay.owner),
        app.application_run_ui.ui_test_window,
    );
    pointer_click(&mut app, point);
    for _ in 0..4 {
        frame(&mut app);
    }
    assert_eq!(print_texts(&app), vec!["按钮验证通过"]);
    assert_ne!(
        app.declarative.runtime().scene().focused_widget(),
        Some(log)
    );
    let log_bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(log, |widget| widget.bounds())
        .unwrap();
    let uncovered = Vec2::new(log_bounds.max.x - 40., log_bounds.min.y + 12.);
    let hit = app
        .declarative
        .runtime()
        .scene()
        .hit_test_widget(uncovered)
        .unwrap();
    fn contains(widget: &dyn eui::Widget, id: WidgetId) -> bool {
        if widget.id() == id {
            return true;
        }
        let mut found = false;
        widget.visit_children(&mut |child| found |= contains(child, id));
        found
    }
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(log, |widget| contains(widget, hit))
            .unwrap()
    );
    pointer_click(&mut app, uncovered);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(log)
    );
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    assert_eq!(dock_snapshot(&app), dock);
    app.stop_application_run();
    settle(&mut app, None);
}

fn click_print(app: &CellEditor) -> NodeId {
    app.project_controller.blueprint_snapshot().unwrap().document.nodes.iter().find(|node| {
        matches!(&node.property, blueprint_editor::NodeProperty::PrintString(settings) if settings.text == "按钮验证通过")
    }).unwrap().id
}
fn dock_snapshot(app: &CellEditor) -> eui_components::WorkbenchViewGridState {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.editor_focus_target, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::WorkbenchViewGrid>()
                .unwrap()
                .snapshot()
        })
        .unwrap()
}
fn has_exclusive_body(app: &CellEditor) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |w| {
            w.as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .has_exclusive_body()
        })
        .unwrap()
}
fn author_name_field(app: &mut CellEditor) -> WidgetId {
    let fields = app
        .inspector_host
        .ui
        .outputs_mut()
        .into_iter()
        .filter_map(|row| Some((row.id("ui-row-label")?, row.id("ui-row-text")?)))
        .collect::<Vec<_>>();
    fields
        .into_iter()
        .find_map(|(label, input)| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(label, |w| {
                    (w.as_any().downcast_ref::<eui::Label>().unwrap().text() == "名称")
                        .then_some(input)
                })
                .flatten()
        })
        .unwrap()
}
fn window_geometry(app: &CellEditor) -> (math::Rect, math::Rect, math::Rect, Vec2, Vec2) {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.ui_test_layer, |w| {
            let window = w
                .as_any()
                .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                .unwrap()
                .window()
                .unwrap();
            (
                window.title_bar_bounds(),
                window.resize_handle_bounds(),
                window.close_button_bounds(),
                window.position(),
                window.size(),
            )
        })
        .unwrap()
}
fn assert_runtime_viewport_matches_window(app: &mut CellEditor) {
    let owner = identity(app).1.into();
    let observed = app
        .automation_runtime_intent(
            "observe resized runtime viewport".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    let content = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.ui_test_layer, |w| {
            w.as_any()
                .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                .unwrap()
                .window()
                .unwrap()
                .content_bounds()
        })
        .unwrap();
    let geometry = app.application_run_ui.shared.borrow();
    let live = geometry.as_ref().unwrap();
    assert!(
        (observed["viewport"]["width"].as_f64().unwrap() - f64::from(content.width())).abs() < 0.1,
        "observed={observed}; content={content:?}; surface={:?}; regions={:?}; registered={:?}",
        live.bounds,
        live.regions,
        live.host.observe_regions(live.run.observe().run)
    );
    assert!(
        (observed["viewport"]["height"].as_f64().unwrap() - f64::from(content.height())).abs()
            < 0.1
    );
}
fn dispatch_input(app: &mut CellEditor, collector: &mut input::UiInputCollector) {
    let output = app.update(&collector.next_frame_with_delta(None, 0.1), SIZE);
    app.process_frame(output, SIZE);
}
fn pointer_drag(app: &mut CellEditor, start: Vec2, delta: Vec2) {
    let mut collector = input::UiInputCollector::default();
    collector.pointer_moved(start);
    collector.primary_pressed();
    dispatch_input(app, &mut collector);
    collector.pointer_moved(start + delta);
    dispatch_input(app, &mut collector);
    collector.primary_released();
    dispatch_input(app, &mut collector);
}
fn pointer_click(app: &mut CellEditor, point: Vec2) {
    let mut collector = input::UiInputCollector::default();
    collector.pointer_moved(point);
    collector.primary_pressed();
    dispatch_input(app, &mut collector);
    collector.primary_released();
    dispatch_input(app, &mut collector);
}

#[path = "ui_behavior_contract_tests.rs"]
mod contract_tests;

/// Export only a newly created, formally saved project for native GUI acceptance.
#[test]
#[ignore = "requires CELL_RETEST_FIXTURE_PATH pointing to a fresh isolated .cell directory"]
fn export_retest_native_fixture() {
    let destination = std::path::PathBuf::from(
        std::env::var_os("CELL_RETEST_FIXTURE_PATH").expect("explicit fresh fixture destination"),
    );
    assert!(destination.is_absolute());
    assert_eq!(
        destination.extension().and_then(|v| v.to_str()),
        Some("cell")
    );
    assert!(!destination.exists(), "never overwrite a project");
    let (temporary, mut app, first) = empty_ui();
    let events = controls(&mut app, first);
    let print = click_print(&app);
    let color = create_node(&mut app, NodeTemplate::Color);
    edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: color,
            name: "blueprint.value".into(),
            value: SemanticValue::List(
                [0.25, 0.5, 0.75, 0.5]
                    .into_iter()
                    .map(SemanticValue::Number)
                    .collect(),
            ),
        },
    );
    connect(&mut app, color, 0, print, 4);
    let second_print = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| {
            node.id != print
                && matches!(
                    &node.property,
                    blueprint_editor::NodeProperty::PrintString(_)
                )
        })
        .unwrap()
        .id;
    edit(
        &mut app,
        BlueprintEditKind::MoveMany {
            positions: vec![
                (events.click, Vec2::new(0., 0.)),
                (events.value_changed, Vec2::new(0., 360.)),
                (print, Vec2::new(480., 0.)),
                (second_print, Vec2::new(480., 360.)),
                (color, Vec2::new(160., -230.)),
            ],
        },
    );
    for (name, value) in [
        (
            "blueprint.value",
            SemanticValue::Text("Native Screen RGBA 0.25 0.5 0.75 0.5".into()),
        ),
        ("blueprint.print_to_log", SemanticValue::Bool(false)),
        ("blueprint.duration", SemanticValue::Number(0.)),
    ] {
        edit(
            &mut app,
            BlueprintEditKind::SetProperty {
                node: print,
                name: name.into(),
                value,
            },
        );
    }
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, second);
    controls(&mut app, second);
    open(&mut app, first);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert!(!author(&app, first).document.dirty);
    assert!(!author(&app, second).document.dirty);
    let manifest = serde_json::json!({ "first_ui": first, "second_ui": second, "color_node": color, "print_node": print });
    drop(app);
    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
    std::fs::rename(temporary.path().join("behavior-test.cell"), &destination).unwrap();
    std::fs::write(
        destination.with_extension("fixture.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    eprintln!("native fixture: {}", destination.display());
}

#[test]
fn floating_window_maximize_restore_preserves_runtime_author_and_dock() {
    let (_temporary, mut app, ui) = empty_ui();
    controls(&mut app, ui);
    let before = author(&app, ui);
    let history = session(&app).history_state().unwrap();
    let dock = dock_snapshot(&app);
    start_current_ui(&mut app);
    let run = identity(&app);
    let (_, _, _, position, size) = window_geometry(&app);
    let max_point = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.ui_test_layer, |w| {
                let window = w
                    .as_any()
                    .downcast_ref::<crate::ui_test_layer::UiTestLayer>()
                    .unwrap()
                    .window()
                    .unwrap();
                let bounds = window.maximize_button_bounds();
                (bounds.min + bounds.max) * 0.5
            })
            .unwrap()
    };
    let p = max_point(&app);
    pointer_click(&mut app, p);
    assert!(window_geometry(&app).4.x > size.x);
    assert_runtime_viewport_matches_window(&mut app);
    assert_eq!(identity(&app), run);
    let p = max_point(&app);
    pointer_click(&mut app, p);
    assert_eq!(
        (window_geometry(&app).3, window_geometry(&app).4),
        (position, size)
    );
    assert_runtime_viewport_matches_window(&mut app);
    assert_eq!(identity(&app), run);
    assert_eq!(dock_snapshot(&app), dock);
    assert_eq!(author(&app, ui), before);
    assert_eq!(session(&app).history_state().unwrap(), history);
    let close = window_geometry(&app).2;
    pointer_click(&mut app, (close.min + close.max) * 0.5);
    settle(&mut app, None);
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!(dock_snapshot(&app), dock);
    assert_eq!(author(&app, ui), before);
}
