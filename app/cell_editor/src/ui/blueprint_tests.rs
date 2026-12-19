//! Real CellEditor input, project transactions, persisted graphs, and runtime presentation.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::editor_registry::EditorKind;
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{NodeId, NodeTemplate};
use cell_semantics::SemanticValue;
use eui::{SemanticsNode, UiAction};
use eui_winit::PlatformKind;
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(1440., 1000.);

pub(super) fn settle(app: &mut CellEditor, initial: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = initial {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    // Publication runs independently of author operations; explicit saves must
    // finish before assertions or reopen, without waiting for autosave timers.
    let pending = |app: &CellEditor| {
        app.project_controller.has_pending_operation()
            || app.project_controller.has_pending_publication()
            || app.project_controller.document_work_pending_for_test()
            || app.project_controller.has_pending_author_operation()
            || app.project_controller.background_read_in_flight_for_test()
    };
    let author_ready = |app: &CellEditor| {
        !(app.author_surface_is_blueprint()
            && app.project_controller.blueprint_graph_target().is_some())
            || (app.project_controller.blueprint_edit_context().is_some()
                && !app.project_controller.has_pending_author_operation())
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            // Only a correlated, still-pending cursor read may report transient
            // Busy. Initial author command errors above remain strict failures.
            let retrying_cursor_read = matches!(
                outcome.error_code,
                Some(
                    crate::project_controller::ProjectControllerErrorCode::Session(
                        cell_project::ProjectSessionErrorCode::Busy
                    )
                )
            ) && !outcome.discard_submitted_edit
                && outcome
                    .status
                    .starts_with("project session edit cursor failed")
                && app.project_controller.has_pending_author_operation();
            assert!(
                outcome.error_code.is_none() || retrying_cursor_read,
                "{outcome:?}; {}",
                app.project_controller.source_busy_observation_for_test()
            );
            app.apply_project_outcome(outcome);
        }
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        if !pending(app) && author_ready(app) {
            // Establish final geometry and palette lease after asynchronous snapshot installation.
            let frame = app.update(&Default::default(), SIZE);
            app.process_frame(frame, SIZE);
            if !pending(app) && author_ready(app) {
                return;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Blueprint fixture did not settle: active={:?} root_pending={} author_pending={} publication_pending={} context={:?} status={}",
            app.project_controller.active_document(),
            app.project_controller.has_pending_operation(),
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.blueprint_edit_context(),
            app.project_controller.blueprint_status(),
        );
        // Model a Host wait while the original worker is pending; a tight UI
        // redraw loop needlessly competes with that worker for the Core gate.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

pub(super) fn app(temporary: &tempfile::TempDir) -> CellEditor {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(temporary.path().join("user-state"));
    app
}

pub(super) fn fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    fixture_with_create(ProjectController::create_project)
}

// Publish the creation separately so the toolbar exercises an isolated
// document save and cannot accidentally pass by saving the whole project.
fn published_fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let (temporary, mut editor, asset) = fixture();
    let saved = editor.project_controller.save_project();
    settle(&mut editor, Some(saved));
    assert!(
        !editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .dirty
    );
    (temporary, editor, asset)
}

// Project-wide Accepted cursors, scoped saves and idle publication belong to
// Session. Ordinary workbench fixtures use the document project entrypoint.
#[cfg(feature = "memory-authoring-test")]
pub(super) fn session_fixture() -> (tempfile::TempDir, CellEditor, db::AssetId) {
    fixture_with_create(ProjectController::create_session_project_for_test)
}

#[cfg(not(feature = "memory-authoring-test"))]
pub(super) use fixture as session_fixture;

fn fixture_with_create(
    create: fn(&mut ProjectController, ProjectSelection) -> ProjectControllerOutcome,
) -> (tempfile::TempDir, CellEditor, db::AssetId) {
    let temporary = tempfile::tempdir().unwrap();
    let mut app = app(&temporary);
    let selection = ProjectSelection::NativePath(
        temporary
            .path()
            .join("blueprint.cell")
            .to_string_lossy()
            .into_owned(),
    );
    let outcome = create(&mut app.project_controller, selection);
    settle(&mut app, Some(outcome));
    let asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    (temporary, app, asset)
}

pub(super) fn create_asset(app: &mut CellEditor, template: ProjectAssetTemplate) -> db::AssetId {
    let before: Vec<_> = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let outcome = app.project_controller.create_asset(None, template);
    settle(app, Some(outcome));
    app.project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, _)| !before.contains(id))
        .unwrap()
        .0
}

pub(super) fn open(app: &mut CellEditor, asset: db::AssetId) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    settle(app, None);
}

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn nodes(app: &CellEditor) -> Vec<NodeId> {
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect()
}

fn create_node(app: &mut CellEditor, template: NodeTemplate) -> NodeId {
    let before = nodes(app);
    edit(
        app,
        BlueprintEditKind::Create {
            template,
            position: Vec2::new(100., 100.),
        },
    );
    nodes(app)
        .into_iter()
        .find(|id| !before.contains(id))
        .unwrap()
}

fn connect(app: &mut CellEditor, from: NodeId, index: usize, to: NodeId) {
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let from_pin = graph.node(from).unwrap().pin_id(index).unwrap();
    let to_pin = graph.node(to).unwrap().pin_id(0).unwrap();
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

#[test]
fn canvas_focus_routes_duplicate_through_the_shared_basic_command() {
    let (_temporary, mut app, _) = fixture();
    let baseline = nodes(&app);
    let node = create_node(&mut app, NodeTemplate::Float);
    let selected = app.project_controller.blueprint_select_node(Some(node));
    app.apply_project_outcome(selected);
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
    assert!(app.author_target().is_some());
    assert!(app.basic_command_enabled(CellEditorCommand::Duplicate));
    assert!(app.queue_basic_menu(CellEditorCommand::Duplicate));
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    settle(&mut app, None);
    assert_eq!(nodes(&app).len(), baseline.len() + 2);
    assert!(baseline.iter().all(|id| nodes(&app).contains(id)));

    let mut input = input::UiInputCollector::default();
    input.focus_lost();
    let input = input.next_frame_with_delta(None, 0.);
    let frame = app.update(&input, SIZE);
    app.process_frame(frame, SIZE);
    assert!(!app.declarative.runtime().scene().is_window_focused());
    assert!(
        app.basic_command_enabled(CellEditorCommand::Duplicate),
        "opening the macOS menu must retain the last validated author target"
    );
    assert!(app.queue_basic_menu(CellEditorCommand::Copy));
    let mut input = input::UiInputCollector::default();
    input.focus_gained();
    let input = input.next_frame_with_delta(None, 0.);
    let frame = app.update(&input, SIZE);
    app.process_frame(frame, SIZE);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas),
        "native menu commands restore the captured editor focus"
    );
}

#[test]
fn real_input_config_routes_duplicate_select_all_and_macos_backspace_to_blueprint() {
    use winit::{event::ElementState, keyboard::KeyCode};

    let (_temporary, mut app, _) = fixture();
    let baseline = nodes(&app);
    let node = create_node(&mut app, NodeTemplate::Float);
    let selected = app.project_controller.blueprint_select_node(Some(node));
    app.apply_project_outcome(selected);
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);

    let mut input = input::InputManager::new();
    input
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    let dispatch = |app: &mut CellEditor, input: &mut input::InputManager| {
        let input = input.next_frame();
        app.process_input(&input, SIZE);
        let frame = app.update(input.ui(), SIZE);
        app.process_frame(frame, SIZE);
    };
    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::ControlLeft,
        ElementState::Pressed,
    ));
    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::KeyD,
        ElementState::Pressed,
    ));
    dispatch(&mut app, &mut input);
    settle(&mut app, None);
    assert_eq!(nodes(&app).len(), baseline.len() + 2);

    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::KeyD,
        ElementState::Released,
    ));
    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::KeyA,
        ElementState::Pressed,
    ));
    dispatch(&mut app, &mut input);
    assert_eq!(
        app.project_controller.blueprint_selected_nodes().len(),
        baseline.len() + 2
    );
    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::KeyA,
        ElementState::Released,
    ));
    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::ControlLeft,
        ElementState::Released,
    ));
    input.handle_input_event(input::InputEvent::keyboard(
        KeyCode::Backspace,
        ElementState::Pressed,
    ));
    dispatch(&mut app, &mut input);
    settle(&mut app, None);
    assert!(nodes(&app).is_empty());
    assert!(app.project_controller.can_undo());
}

fn property(app: &mut CellEditor, node: NodeId, name: &str, value: SemanticValue) {
    edit(
        app,
        BlueprintEditKind::SetProperty {
            node,
            name: name.into(),
            value,
        },
    );
}

fn message_texts(app: &CellEditor) -> Vec<String> {
    let id = app.declarative.output().id("blueprint-messages").unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap()
                .message
                .items()
                .iter()
                .map(|m| m.content().to_owned())
                .collect()
        })
        .unwrap()
}

fn message_colors(app: &CellEditor) -> Vec<Option<math::Color32>> {
    let id = app.declarative.output().id("blueprint-messages").unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap()
                .message
                .items()
                .iter()
                .map(eui::MessageItem::text_color)
                .collect()
        })
        .unwrap()
}

fn semantic_point(app: &CellEditor, label: &str) -> Vec2 {
    fn find<'a>(node: &'a SemanticsNode, label: &str) -> Option<&'a SemanticsNode> {
        if node.semantics.label.as_deref() == Some(label)
            && node.bounds.width() > 0.
            && node.bounds.height() > 0.
        {
            return Some(node);
        }
        node.children.iter().find_map(|child| find(child, label))
    }
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    let node =
        find(&tree, label).unwrap_or_else(|| panic!("visible semantic control missing: {label}"));
    assert!(node.enabled, "disabled semantic control: {label}");
    (node.bounds.min + node.bounds.max) * 0.5
}

fn input(app: &mut CellEditor, collector: &mut UiInputCollector) {
    let frame = app.update(&collector.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
}

fn click(app: &mut CellEditor, label: &str) {
    let point = semantic_point(app, label);
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(point);
    collector.primary_pressed();
    input(app, &mut collector);
    collector.primary_released();
    input(app, &mut collector);
    settle(app, None);
}

pub(super) fn wait_application_trial(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    // Preparation may be deferred behind a real editor reader before the
    // Application TaskHost has dispatched anything. Await the formal operation,
    // not just one worker slot; keep the existing deadline unchanged.
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            std::time::Instant::now() < deadline,
            "trial preparation timeout"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
    assert!(
        app.application_run_ui.shared.borrow().is_some(),
        "{}",
        app.application_run_ui.status
    );
}
fn activate_trial_view(app: &mut CellEditor, key: &str) {
    if key == "application-run" {
        assert!(app.application_run_ui.view.is_some());
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        return;
    }
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.editor_documents.tabs, |w| {
            let grid = w
                .as_any_mut()
                .downcast_mut::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let group = grid
                .snapshot()
                .groups
                .iter()
                .find(|g| g.view_order.iter().any(|view| view == key))
                .unwrap()
                .key
                .clone();
            grid.set_active_view(&group, key);
        });
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        UiAction::new(app.editor_documents.tabs, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(key.into())),
            },
        ),
    );
    app.process_frame(frame, SIZE);
    settle(app, None);
}
fn activate_author_view(app: &mut CellEditor, asset: db::AssetId) {
    let key = format!(
        "{}/{}",
        app.project_controller.current_project_id().unwrap(),
        asset
    );
    activate_trial_view(app, &key);
}
fn trial_id(app: &CellEditor) -> ::blueprint::RunId {
    app.application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .run
}
pub(super) fn advance_trial(app: &mut CellEditor, seconds: f32) {
    app.update_application_run(seconds);
    app.sync_application_output();
}

fn drag_start(app: &mut CellEditor, template: NodeTemplate) -> UiInputCollector {
    let point = semantic_point(app, &format!("添加 {}", template.title()));
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(point);
    collector.primary_pressed();
    input(app, &mut collector);
    collector.pointer_moved(point + Vec2::new(10., 0.));
    input(app, &mut collector);
    collector
}

fn drag_finish(app: &mut CellEditor, collector: &mut UiInputCollector, point: Vec2) {
    collector.pointer_moved(point);
    input(app, collector);
    collector.primary_released();
    input(app, collector);
    settle(app, None);
}

fn drag_create(app: &mut CellEditor, template: NodeTemplate) -> NodeId {
    let before = nodes(app);
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let target = geometry.bounds.min + (geometry.bounds.max - geometry.bounds.min) * 0.6;
    let expected = geometry.screen_to_document(target).unwrap();
    let mut collector = drag_start(app, template);
    drag_finish(app, &mut collector, target);
    let id = nodes(app)
        .into_iter()
        .find(|id| !before.contains(id))
        .expect("real palette drag must create a node");
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let node = graph.node(id).unwrap();
    assert_eq!(node.template, template);
    assert!(
        (node.position - expected).length() < 0.1,
        "screen/document mapping: {:?} != {expected:?}",
        node.position
    );
    id
}

/// 真实 Effect 宿主会分别交付局部节点坐标和整张图的组织回执。
/// 只验证 settle 后的终态会漏掉首次交付时树、属性来源和画布短暂归零的问题。
#[cfg(unix)]
#[test]
fn effect_logic_drag_never_drops_the_active_graph_during_delivery() {
    use super::spatial_logic_tests::{click_logic, open};
    use crate::hierarchy_views::HierarchyKind;
    use blueprint_editor::organization::{OrganizationOperation, new_presentation_id};
    let (_temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    open(&mut app, asset);
    click_logic(&mut app);
    let from = create_node(&mut app, NodeTemplate::Float);
    edit(
        &mut app,
        BlueprintEditKind::Create {
            template: NodeTemplate::Add,
            position: Vec2::new(500., 120.),
        },
    );
    let to = nodes(&app).into_iter().find(|id| *id != from).unwrap();
    connect(&mut app, from, 0, to);
    let doc = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let id = new_presentation_id();
    let route = blueprint_editor::WireRoute {
        id,
        connection: doc.to_graph_data().unwrap().connections[0].clone(),
        points: vec![[380., 220.]],
        name: None,
    };
    edit(
        &mut app,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::PutRoute { route },
        },
    );
    let outcome = app.project_controller.blueprint_select_node(Some(from));
    settle(&mut app, Some(outcome));
    let tree = app
        .hierarchy_views
        .tree_id(HierarchyKind::Blueprint)
        .unwrap();
    let assert_visible = |app: &CellEditor| {
        let snapshot = app
            .project_controller
            .blueprint_snapshot()
            .expect("snapshot handoff");
        assert_eq!(snapshot.asset, asset);
        assert_eq!(app.project_controller.blueprint_selected_node(), Some(from));
        assert!(app.blueprint_views.canvas_geometry().is_some());
        let count = app.declarative.runtime().scene().with_widget(tree, |w| {
            w.as_any()
                .downcast_ref::<eui::TreeView>()
                .unwrap()
                .roots()
                .len()
        });
        assert_eq!(count, Some(2));
    };
    let mut pointer = UiInputCollector::default();
    for (is_route, pos) in [
        (false, Vec2::new(130., 114.)),
        (true, Vec2::new(380., 220.)),
    ] {
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let before = snapshot.document_revision;
        let original = snapshot.document.node(from).unwrap().position;
        let geometry = app.blueprint_views.canvas_geometry().unwrap();
        let start = geometry.origin + pos * geometry.scale;
        let movement = Vec2::new(36., 24.);
        pointer.pointer_moved(start);
        input(&mut app, &mut pointer);
        pointer.primary_pressed();
        input(&mut app, &mut pointer);
        pointer.pointer_moved(start + movement);
        input(&mut app, &mut pointer);
        assert_visible(&app);
        pointer.primary_released();
        input(&mut app, &mut pointer);
        assert_visible(&app);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            input(&mut app, &mut pointer);
            assert_visible(&app);
            if !app.project_controller.has_pending_operation() {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, before + 1);
        let (actual, expected) = if is_route {
            (
                Vec2::from(snapshot.document.presentation.routes[&id].points[0]),
                pos,
            )
        } else {
            (snapshot.document.node(from).unwrap().position, original)
        };
        assert!(actual.distance(expected + movement / geometry.scale) < 0.01);
    }
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn node_release_keeps_its_pose_through_real_host_busy_and_snapshot_delivery() {
    let (_temporary, mut app, _) = fixture();
    let node = create_node(&mut app, NodeTemplate::PrintString);
    let selected = app.project_controller.blueprint_select_node(Some(node));
    settle(&mut app, Some(selected));
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let original = snapshot.document.node(node).unwrap().position;
    let before = snapshot.document_revision;
    let before_cursor = snapshot.edit_cursor;
    let before_revision = snapshot.project_revision;
    let before_published = app
        .project_controller
        .document_state_for_test()
        .saved_through;
    let before_history = app.project_controller.document_history_for_test();
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let start = geometry.origin + (original + Vec2::new(30., 14.)) * geometry.scale;
    // Hold the real author task until the submitted pose has been observed.
    let writer = app.project_controller.pause_writer_for_test();
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(start);
    collector.primary_pressed();
    input(&mut app, &mut collector);
    collector.pointer_moved(start + Vec2::new(60., 30.));
    input(&mut app, &mut collector);
    let draft = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(draft.document.node(node).unwrap().position, original);
    assert_eq!(draft.document_revision, before);
    assert_eq!(draft.edit_cursor, before_cursor);
    assert_eq!(draft.project_revision, before_revision);
    assert_eq!(
        app.project_controller.document_history_for_test(),
        before_history
    );
    assert!(
        !app.project_controller.has_pending_author_operation(),
        "drag Update must not submit an author command"
    );
    collector.primary_released();
    input(&mut app, &mut collector);
    let (_, displayed) = app
        .blueprint_views
        .submitted_move_for_test()
        .expect("released node pose");
    assert_ne!(displayed, original);
    assert!(app.project_controller.has_pending_operation());
    assert!(app.project_controller.has_project_write_access());
    assert!(!app.project_controller.can_modify_project());
    for _ in 0..4 {
        app.refresh_scene_ui();
        assert_eq!(
            app.blueprint_views.submitted_move_for_test(),
            Some((node, displayed))
        );
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .position,
            original
        );
    }
    writer.send(()).expect("release the admitted move writer");
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document.node(node).unwrap().position, displayed);
    assert_eq!(snapshot.document_revision, before + 1);
    if let Some(before_cursor) = before_cursor {
        let accepted = snapshot.edit_cursor.expect("delivered session cursor");
        assert_eq!(accepted.session, before_cursor.session);
        assert_eq!(accepted.seq, before_cursor.seq + 1);
        assert_eq!(
            snapshot.project_revision.value(),
            before_revision.value() + 1
        );
        assert_eq!(
            app.project_controller
                .document_state_for_test()
                .saved_through,
            before_published
        );
    }
    let accepted_history = app.project_controller.document_history_for_test();
    assert_eq!(accepted_history.undo_len, before_history.undo_len + 1);
    assert_eq!(accepted_history.redo_len, 0);
    assert!(app.blueprint_views.submitted_move_for_test().is_none());
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position,
        original
    );
    let undone_history = app.project_controller.document_history_for_test();
    assert_eq!(undone_history.undo_len, before_history.undo_len);
    assert_eq!(undone_history.redo_len, accepted_history.redo_len + 1);
    assert!(app.blueprint_views.submitted_move_for_test().is_none());
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn accepted_move_keeps_pose_when_real_host_selects_another_node() {
    let (_temporary, mut app, _) = fixture();
    let other = create_node(&mut app, NodeTemplate::Float);
    edit(
        &mut app,
        BlueprintEditKind::Move {
            node: other,
            position: Vec2::new(500., 300.),
        },
    );
    let node = create_node(&mut app, NodeTemplate::PrintString);
    let selected = app.project_controller.blueprint_select_node(Some(node));
    settle(&mut app, Some(selected));
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let original = snapshot.document.node(node).unwrap().position;
    let before = snapshot.document_revision;
    let before_cursor = snapshot.edit_cursor.expect("delivered session cursor");
    let before_revision = snapshot.project_revision;
    let before_published = app
        .project_controller
        .document_state_for_test()
        .saved_through;
    // Capture history while the fixture is idle, before the controlled gesture.
    let before_history = app.project_controller.document_history_for_test();
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let start = geometry.origin + (original + Vec2::new(30., 14.)) * geometry.scale;
    // This case exercises the outstanding-delivery phase, not a worker-speed race.
    let writer = app.project_controller.pause_writer_for_test();
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(start);
    collector.primary_pressed();
    input(&mut app, &mut collector);
    collector.pointer_moved(start + Vec2::new(60., 30.));
    input(&mut app, &mut collector);
    collector.primary_released();
    input(&mut app, &mut collector);
    let (_, displayed) = app
        .blueprint_views
        .submitted_move_for_test()
        .expect("released node pose");
    assert_ne!(displayed, original);
    assert!(app.project_controller.has_pending_operation());
    assert!(app.project_controller.has_project_write_access());
    assert!(!app.project_controller.can_modify_project());
    let selected = app.project_controller.blueprint_select_node(Some(other));
    assert!(selected.error_code.is_none());
    app.apply_project_outcome(selected);
    for _ in 0..4 {
        app.refresh_scene_ui();
        assert_eq!(
            app.project_controller.blueprint_selected_node(),
            Some(other)
        );
        assert_eq!(
            app.blueprint_views.submitted_move_for_test(),
            Some((node, displayed))
        );
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .position,
            original
        );
    }
    writer.send(()).expect("release the admitted move writer");
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.blueprint_selected_node(),
        Some(other)
    );
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document.node(node).unwrap().position, displayed);
    assert_eq!(snapshot.document_revision, before + 1);
    assert_eq!(
        snapshot.project_revision.value(),
        before_revision.value() + 1
    );
    assert_eq!(
        app.project_controller
            .document_state_for_test()
            .saved_through,
        before_published
    );
    let delivered_cursor = snapshot.edit_cursor.expect("canonical session cursor");
    assert_eq!(delivered_cursor.session, before_cursor.session);
    assert_eq!(delivered_cursor.seq, before_cursor.seq + 1);
    // The writer and delivery have both finished before querying final history.
    let delivered_history = app.project_controller.document_history_for_test();
    assert_eq!(delivered_history.undo_len, before_history.undo_len + 1);
    assert_eq!(delivered_history.redo_len, 0);
    eprintln!(
        "PENDING_MOVE_HANDOFF_PASS node={node:?} original={original:?} canonical={displayed:?} doc_rev={before}->{} cursor={before_cursor:?}->{delivered_cursor:?} history={before_history:?}->{delivered_history:?} published={before_published:?}",
        snapshot.document_revision,
    );
    assert!(app.blueprint_views.submitted_move_for_test().is_none());
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .position,
        original
    );
    assert!(app.blueprint_views.submitted_move_for_test().is_none());
}

#[test]
fn palette_drag_toolbar_history_run_and_save_reopen_use_the_same_author_graph() {
    let (temporary, mut editor, asset) = published_fixture();
    let baseline = nodes(&editor);
    assert!(!baseline.is_empty());
    let value = drag_create(&mut editor, NodeTemplate::Boolean);
    let begin = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|handler| handler.host_event == "blueprint.ready")
        .unwrap()
        .entry;
    click(&mut editor, "撤销");
    assert_eq!(nodes(&editor), baseline);
    click(&mut editor, "重做");
    let mut with_begin = baseline.clone();
    with_begin.push(value);
    assert_eq!(nodes(&editor), with_begin);
    let print = drag_create(&mut editor, NodeTemplate::PrintString);
    property(
        &mut editor,
        print,
        "blueprint.value",
        SemanticValue::Text("Saved author output".into()),
    );
    property(
        &mut editor,
        print,
        "blueprint.text_color",
        SemanticValue::Text("red".into()),
    );
    connect(&mut editor, begin, 0, print);
    let selected = editor.project_controller.blueprint_select_node(Some(begin));
    settle(&mut editor, Some(selected));
    click(&mut editor, "试跑当前图");
    wait_application_trial(&mut editor);
    assert!(!editor.application_run_ui.running());
    assert_eq!(message_texts(&editor), ["Saved author output"]);
    assert_eq!(
        message_colors(&editor),
        [Some(math::Color32::from_rgba_unmultiplied(
            255, 56, 64, 255
        ))]
    );
    let first_run = trial_id(&editor);
    click(&mut editor, "终止运行");
    activate_author_view(&mut editor, asset);
    click(&mut editor, "试跑当前图");
    wait_application_trial(&mut editor);
    assert_ne!(trial_id(&editor), first_run);
    assert_eq!(message_texts(&editor), ["Saved author output"]);
    click(&mut editor, "终止运行");
    activate_author_view(&mut editor, asset);
    click(&mut editor, "保存蓝图");
    assert!(
        !editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .dirty
    );
    drop(editor);
    let mut reopened = app(&temporary);
    let outcome = reopened
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    let mut expected = baseline.clone();
    expected.extend([value, print]);
    assert_eq!(nodes(&reopened), expected);
    assert_eq!(
        reopened
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        1
    );
    let selected = reopened
        .project_controller
        .blueprint_select_node(Some(begin));
    settle(&mut reopened, Some(selected));
    click(&mut reopened, "试跑当前图");
    wait_application_trial(&mut reopened);
    assert_eq!(message_texts(&reopened), ["Saved author output"]);
    assert_eq!(
        message_colors(&reopened),
        [Some(math::Color32::from_rgba_unmultiplied(
            255, 56, 64, 255
        ))]
    );
}

#[test]
fn declared_inspector_title_uses_the_host_command_and_survives_save_reopen() {
    let (temporary, mut editor, asset) = published_fixture();
    let node = create_node(&mut editor, NodeTemplate::Boolean);
    editor.select_blueprint_nodes_from_ui(vec![node], Some(node));
    settle(&mut editor, None);
    assert!(editor.tool_view_visible("properties"));
    assert!(
        editor
            .blueprint_views
            .begin_rename(editor.declarative.runtime_mut().scene_mut())
    );
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    let title = editor
        .declarative
        .runtime()
        .scene()
        .focused_widget()
        .unwrap();
    assert!(
        editor
            .declarative
            .runtime()
            .scene()
            .with_widget(title, |widget| { widget.as_any().is::<eui::TextInput>() })
            .unwrap()
    );
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        UiAction::new(title, eui::UiActionKind::Submitted)
            .with_value(eui::UiActionValue::Text("Cylinder Cycle".into())),
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(
        editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Cylinder Cycle"
    );
    editor.handle_blueprint_command("blueprint-save");
    settle(&mut editor, None);
    drop(editor);

    let mut reopened = app(&temporary);
    let outcome = reopened
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    assert_eq!(
        reopened
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Cylinder Cycle"
    );
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn gui_blueprint_title_uses_session_acceptance_before_save() {
    let (temporary, mut editor, asset) = fixture();
    assert_eq!(
        editor
            .project_controller
            .production_authoring_mode()
            .unwrap(),
        crate::project_controller::ProjectAuthoringMode::Document
    );
    let node = create_node(&mut editor, NodeTemplate::Boolean);
    editor.select_blueprint_nodes_from_ui(vec![node], Some(node));
    settle(&mut editor, None);
    assert!(editor.tool_view_visible("properties"));
    let before = editor.project_controller.document_state_for_test();
    assert!(
        editor
            .blueprint_views
            .begin_rename(editor.declarative.runtime_mut().scene_mut())
    );
    let frame = editor.update(&Default::default(), SIZE);
    editor.process_frame(frame, SIZE);
    let title = editor
        .declarative
        .runtime()
        .scene()
        .focused_widget()
        .unwrap();
    let mut frame = eui::UiFrame::default();
    frame.actions.push(
        UiAction::new(title, eui::UiActionKind::Submitted)
            .with_value(eui::UiActionValue::Text("Session title".into())),
    );
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document.node(node).unwrap().title, "Session title");
    assert_eq!(snapshot.project_revision.value(), before.author + 1);
    assert_eq!(
        editor
            .project_controller
            .document_state_for_test()
            .saved_through,
        before.saved_through
    );
    assert!(snapshot.dirty);
    let saved = editor.project_controller.save_project();
    settle(&mut editor, Some(saved));
    drop(editor);

    let mut reopened = app(&temporary);
    let outcome = reopened
        .project_controller
        .open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("blueprint.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    assert_eq!(
        reopened
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .node(node)
            .unwrap()
            .title,
        "Session title"
    );
}

#[test]
fn real_graph_trial_stop_and_frozen_author_or_document_changes_keep_explicit_target() {
    let (_temporary, mut editor, asset) = fixture();
    let other = create_asset(&mut editor, ProjectAssetTemplate::Blueprint);
    open(&mut editor, asset);
    let begin = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|handler| handler.host_event == "blueprint.ready")
        .unwrap()
        .entry;
    let delay = create_node(&mut editor, NodeTemplate::Delay);
    let print = create_node(&mut editor, NodeTemplate::PrintString);
    property(
        &mut editor,
        delay,
        "blueprint.value",
        SemanticValue::Number(5.),
    );
    property(
        &mut editor,
        print,
        "blueprint.value",
        SemanticValue::Text("delayed author output".into()),
    );
    connect(&mut editor, begin, 0, delay);
    connect(&mut editor, delay, 2, print);
    let before_main = editor.project_controller.automation_session().unwrap();
    let initial_main = pollster::block_on(
        before_main.query_entrypoint(cell_project::ProjectEntrypointQuery {
            project: before_main.manifest().project_id,
            expected_revision: editor
                .project_controller
                .blueprint_snapshot()
                .unwrap()
                .project_revision,
            role: "main".into(),
        }),
    )
    .unwrap()
    .entry;
    click(&mut editor, "试跑当前图");
    wait_application_trial(&mut editor);
    assert!(editor.application_run_ui.running());
    assert!(message_texts(&editor).is_empty());
    click(&mut editor, "终止运行");
    advance_trial(&mut editor, 6.);
    assert!(!editor.application_run_ui.running());
    assert!(message_texts(&editor).is_empty());
    activate_author_view(&mut editor, asset);
    click(&mut editor, "试跑当前图");
    wait_application_trial(&mut editor);
    let frozen_run = trial_id(&editor);
    activate_author_view(&mut editor, asset);
    property(
        &mut editor,
        print,
        "blueprint.value",
        SemanticValue::Text("edited output".into()),
    );
    assert!(editor.application_run_ui.running());
    assert_eq!(trial_id(&editor), frozen_run);
    open(&mut editor, other);
    assert!(editor.application_run_ui.running());
    assert_eq!(trial_id(&editor), frozen_run);
    assert!(
        editor
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .source_stale
    );
    activate_trial_view(&mut editor, "application-run");
    advance_trial(&mut editor, 6.);
    assert_eq!(
        message_texts(&editor),
        ["delayed author output"],
        "frozen execution uses the confirmed original body"
    );
    click(&mut editor, "终止运行");
    activate_author_view(&mut editor, asset);
    click(&mut editor, "试跑当前图");
    wait_application_trial(&mut editor);
    assert_ne!(trial_id(&editor), frozen_run);
    advance_trial(&mut editor, 6.);
    assert_eq!(message_texts(&editor), ["edited output"]);
    open(&mut editor, other);
    assert_eq!(message_texts(&editor), ["edited output"]);
    assert!(
        editor
            .declarative
            .runtime()
            .scene()
            .with_widget(editor.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<eui_components::Workbench>()
                .unwrap()
                .has_exclusive_body())
            .unwrap(),
        "author tab changes remain covered by the runtime body"
    );
    let current = before_main.current_explorer_snapshot().unwrap();
    assert_eq!(
        pollster::block_on(
            before_main.query_entrypoint(cell_project::ProjectEntrypointQuery {
                project: current.project_id,
                expected_revision: cell_project::ProjectRevision::new(current.generation),
                role: "main".into()
            })
        )
        .unwrap()
        .entry,
        initial_main,
        "graph trial never rewrites main"
    );
}

#[test]
fn split_palette_drop_rejects_other_document_old_revision_and_library_coordinates() {
    let (_temporary, mut editor, first) = fixture();
    let first_baseline = nodes(&editor);
    let second = create_asset(&mut editor, ProjectAssetTemplate::Blueprint);
    open(&mut editor, second);
    let second_baseline = nodes(&editor);
    let key = format!(
        "{}/{second}",
        editor.project_controller.current_project_id().unwrap()
    );
    editor
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(editor.editor_documents.tabs, |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let source = grid
                .snapshot()
                .groups
                .iter()
                .find(|g| g.view_order.contains(&key))
                .unwrap()
                .key
                .clone();
            assert!(grid.split_group(
                &source,
                "blueprint-right",
                eui_components::ViewDropDirection::Right,
                0.5
            ));
            assert!(grid.move_view(&key, "blueprint-right", 0));
        });
    let mut frame = editor.update(&Default::default(), SIZE);
    frame.actions = vec![
        UiAction::new(editor.editor_documents.tabs, UiActionKind::Moved)
            .with_value(UiActionValue::Text("blueprint-right".into())),
    ];
    editor.process_frame(frame, SIZE);
    settle(&mut editor, None);
    assert_eq!(
        editor.project_controller.active_document(),
        Some((second, EditorKind::Blueprint))
    );
    let first_key = format!(
        "{}/{first}",
        editor.project_controller.current_project_id().unwrap()
    );
    let wrong_point = editor
        .declarative
        .runtime()
        .scene()
        .with_widget(editor.editor_documents.tabs, |widget| {
            let mut point = None;
            widget.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>()
                    && let Some(page) = tabs.pages().iter().find(|p| p.key() == Some(&first_key))
                {
                    let bounds = page.content().bounds();
                    assert!(bounds.width() > 0. && bounds.height() > 0.);
                    point = Some((bounds.min + bounds.max) * 0.5);
                }
            });
            point.unwrap()
        })
        .unwrap();
    let current = editor.blueprint_views.canvas_geometry().unwrap();
    assert!(
        current.screen_to_document(wrong_point).is_none(),
        "split canvases must be distinct"
    );
    let mut collector = drag_start(&mut editor, NodeTemplate::BeginPlay);
    drag_finish(&mut editor, &mut collector, wrong_point);
    assert_eq!(nodes(&editor), second_baseline);
    assert_eq!(
        editor.project_controller.active_document(),
        Some((second, EditorKind::Blueprint))
    );

    let source = semantic_point(&editor, "添加 Event BeginPlay");
    let mut collector = drag_start(&mut editor, NodeTemplate::BeginPlay);
    drag_finish(&mut editor, &mut collector, source + Vec2::new(15., 0.));
    assert!(
        nodes(&editor) == second_baseline,
        "library screen coordinates are outside the canvas"
    );

    let old_context = editor.project_controller.blueprint_edit_context().unwrap();
    let mut collector = drag_start(&mut editor, NodeTemplate::BeginPlay);
    create_node(&mut editor, NodeTemplate::Boolean);
    assert_ne!(
        editor.project_controller.blueprint_edit_context(),
        Some(old_context)
    );
    let current = editor.blueprint_views.canvas_geometry().unwrap();
    drag_finish(
        &mut editor,
        &mut collector,
        (current.bounds.min + current.bounds.max) * 0.5,
    );
    assert_eq!(
        nodes(&editor).len(),
        second_baseline.len() + 1,
        "old pressed revision cannot create after a transaction"
    );
    open(&mut editor, first);
    assert!(
        nodes(&editor) == first_baseline,
        "drop must not silently route to the other split document"
    );
}

#[test]
fn semantic_trackpad_pan_and_pinch_do_not_double_zoom_or_edit_the_graph() {
    let (_temporary, mut app, _) = fixture();
    let baseline = nodes(&app);
    let before = app.blueprint_views.canvas_geometry().unwrap();
    let point = (before.bounds.min + before.bounds.max) * 0.5;
    let mut manager = input::InputManager::new();
    manager
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    manager.handle_window_event(&winit::event::WindowEvent::CursorMoved {
        device_id: winit::event::DeviceId::dummy(),
        position: winit::dpi::PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
    });
    manager.handle_window_event(&winit::event::WindowEvent::MouseWheel {
        device_id: winit::event::DeviceId::dummy(),
        delta: winit::event::MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(
            24., 18.,
        )),
        phase: winit::event::TouchPhase::Moved,
    });
    let frame = manager.next_frame();
    app.process_input(&frame, SIZE);
    let ui = app.update(frame.ui(), SIZE);
    app.process_frame(ui, SIZE);
    let panned = app.blueprint_views.canvas_geometry().unwrap();
    assert!((panned.scale - before.scale).abs() < 0.001);
    assert!((panned.origin - before.origin - Vec2::new(24., 18.) * 0.65).length() < 0.01);
    manager.handle_input_event(input::InputEvent::TouchpadPinch(0.2));
    let frame = manager.next_frame();
    let anchored = panned.screen_to_document(point).unwrap();
    app.process_input(&frame, SIZE);
    let ui = app.update(frame.ui(), SIZE);
    app.process_frame(ui, SIZE);
    let zoomed = app.blueprint_views.canvas_geometry().unwrap();
    assert!((zoomed.scale - panned.scale * 1.2).abs() < 0.001);
    assert!((zoomed.screen_to_document(point).unwrap() - anchored).length() < 0.01);
    assert_eq!(zoomed.context, before.context);
    assert_eq!(nodes(&app), baseline);
}

#[test]
fn cutting_a_wire_uses_project_history_and_preserves_other_branch() {
    let (_temporary, mut app, _) = fixture();
    let source = create_node(&mut app, NodeTemplate::String);
    let first = create_node(&mut app, NodeTemplate::PrintString);
    let second = create_node(&mut app, NodeTemplate::PrintString);
    for (node, position) in [
        (source, Vec2::new(50., 120.)),
        (first, Vec2::new(500., 40.)),
        (second, Vec2::new(500., 380.)),
    ] {
        edit(&mut app, BlueprintEditKind::Move { node, position });
    }
    for node in [first, second] {
        let d = &app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document;
        let action = BlueprintEditKind::Connect {
            from_node: source,
            from_pin: d.node(source).unwrap().pin_id(0).unwrap(),
            to_node: node,
            to_pin: d.node(node).unwrap().pin_id(1).unwrap(),
        };
        edit(&mut app, action);
    }
    app.blueprint_views
        .fit_canvas(app.declarative.runtime_mut().scene_mut());
    settle(&mut app, None);
    let g = app.blueprint_views.canvas_geometry().unwrap();
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document_revision;
    let d = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .clone();
    let pos = |node, pin| {
        let n = d.node(node).unwrap();
        crate::blueprint_paint::BlueprintPaint::pin_screen_position(
            n, n.position, pin, g.origin, g.scale,
        )
        .unwrap()
    };
    let points = crate::blueprint_paint::BlueprintPaint::wire_points(pos(source, 0), pos(first, 1));
    let point = points[points.len() / 2];
    use winit::event::{DeviceId, ElementState, MouseButton, WindowEvent};
    use winit::keyboard::ModifiersState;

    // Use one InputManager for both the configured shortcut and each pointer
    // sample. Changing the modifier over a stationary wire must update the cursor.
    let mut manager = input::InputManager::new();
    manager.apply_config(CellEditor::input_config()).unwrap();
    let mut send = |app: &mut CellEditor, event| {
        manager.handle_window_event(&event);
        let input = manager.next_frame();
        app.process_input(&input, SIZE);
        let frame = app.update(input.ui(), SIZE);
        let cursor = frame.cursor_icon;
        app.process_frame(frame, SIZE);
        cursor
    };
    send(
        &mut app,
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: winit::dpi::PhysicalPosition::new(point.x as f64, point.y as f64),
        },
    );
    let modifiers = |state: ModifiersState| WindowEvent::ModifiersChanged(state.into());
    let button = |state| WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button: MouseButton::Left,
    };
    assert_eq!(
        send(&mut app, modifiers(ModifiersState::CONTROL)),
        Some(eui::CursorIcon::Hidden)
    );
    send(&mut app, button(ElementState::Pressed));
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision,
        before
    );
    send(&mut app, button(ElementState::Released));
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document_revision, before + 1);
    assert_eq!(snapshot.document.connections.len(), 1);
    assert_eq!(snapshot.document.connections[0].to_node, second);
    app.handle_blueprint_command("blueprint-undo");
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .connections
            .len(),
        2
    );
    assert_eq!(
        send(&mut app, modifiers(ModifiersState::empty())),
        Some(eui::CursorIcon::Default)
    );
}

// Selection and drag must consume ordered input without requiring an idle frame.
#[test]
fn immediate_drag_starts_from_body_and_value_across_frame_batches() {
    for mode in 0..4 {
        for preselected in [false, true] {
            for pill in [false, true] {
                let (_temporary, mut app, _) = fixture();
                let other = create_node(&mut app, NodeTemplate::Add);
                let target = create_node(&mut app, NodeTemplate::Float);
                edit(
                    &mut app,
                    BlueprintEditKind::Move {
                        node: target,
                        position: Vec2::new(420., 180.),
                    },
                );
                let outcome = app
                    .project_controller
                    .blueprint_select_node(Some(if preselected { target } else { other }));
                settle(&mut app, Some(outcome));
                app.blueprint_views
                    .fit_canvas(app.declarative.runtime_mut().scene_mut());
                let mut collector = UiInputCollector::default();
                input(&mut app, &mut collector);
                let geometry = app.blueprint_views.canvas_geometry().unwrap();
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                let node = snapshot.document.node(target).unwrap();
                let original = node.position;
                let revision = snapshot.document_revision;
                let start = if pill {
                    let rect = crate::blueprint_paint::BlueprintPaint::value_rect(
                        node,
                        original,
                        geometry.origin,
                        geometry.scale,
                    )
                    .unwrap();
                    (rect.min + rect.max) * 0.5
                } else {
                    geometry.origin + (original + Vec2::new(60., 14.)) * geometry.scale
                };
                let end = start + Vec2::new(64., 32.);
                collector.pointer_moved(start);
                collector.primary_pressed();
                if mode == 0 || mode == 3 {
                    input(&mut app, &mut collector);
                    assert_eq!(
                        app.project_controller.blueprint_selected_node(),
                        Some(target)
                    );
                    assert!(
                        app.blueprint_views
                            .has_active_interaction(app.declarative.runtime().scene()),
                        "press must arm the drag immediately: mode={mode} selected={preselected} pill={pill}"
                    );
                }
                if mode == 3 {
                    for _ in 0..4 {
                        input(&mut app, &mut collector);
                    }
                }
                collector.pointer_moved(end);
                if mode != 2 {
                    input(&mut app, &mut collector);
                    assert!(
                        app.blueprint_views
                            .has_active_interaction(app.declarative.runtime().scene()),
                        "drag lost before release: mode={mode} selected={preselected} pill={pill}"
                    );
                    assert_eq!(
                        app.project_controller
                            .blueprint_snapshot()
                            .unwrap()
                            .document_revision,
                        revision
                    );
                    assert_eq!(
                        app.project_controller
                            .blueprint_snapshot()
                            .unwrap()
                            .document
                            .node(target)
                            .unwrap()
                            .position,
                        original
                    );
                    assert!(
                        !app.project_controller.has_pending_operation(),
                        "Draft must not submit a transaction"
                    );
                }
                collector.primary_released();
                input(&mut app, &mut collector);
                let expected = original + (end - start) / geometry.scale;
                settle(&mut app, None);
                let snapshot = app.project_controller.blueprint_snapshot().unwrap();
                assert_eq!(snapshot.document_revision, revision + 1, "exactly one move");
                assert!(
                    (snapshot.document.node(target).unwrap().position - expected).length() < 0.01,
                    "wrong final pose: mode={mode} selected={preselected} pill={pill}"
                );
                assert_eq!(
                    app.project_controller.blueprint_selected_node(),
                    Some(target)
                );
                assert!(app.blueprint_views.submitted_move_for_test().is_none());
                collector.primary_released();
                input(&mut app, &mut collector);
                settle(&mut app, None);
                assert_eq!(
                    app.project_controller
                        .blueprint_snapshot()
                        .unwrap()
                        .document_revision,
                    revision + 1
                );
                app.handle_blueprint_command("blueprint-undo");
                settle(&mut app, None);
                assert_eq!(
                    app.project_controller
                        .blueprint_snapshot()
                        .unwrap()
                        .document
                        .node(target)
                        .unwrap()
                        .position,
                    original
                );
                eprintln!("DRAG_MATRIX_PASS mode={mode} selected={preselected} pill={pill}");
            }
        }
    }
}

#[test]
fn immediate_drag_survives_multiple_selection_changes_in_one_input_batch() {
    for batched in [true, false] {
        let (_temporary, mut app, _) = fixture();
        let other = create_node(&mut app, NodeTemplate::Add);
        let target = create_node(&mut app, NodeTemplate::Float);
        edit(
            &mut app,
            BlueprintEditKind::Move {
                node: target,
                position: Vec2::new(420., 180.),
            },
        );
        app.blueprint_views
            .fit_canvas(app.declarative.runtime_mut().scene_mut());
        let mut collector = UiInputCollector::default();
        input(&mut app, &mut collector);
        let geometry = app.blueprint_views.canvas_geometry().unwrap();
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let original = snapshot.document.node(target).unwrap().position;
        let revision = snapshot.document_revision;
        let previous = geometry.origin
            + (snapshot.document.node(other).unwrap().position + Vec2::new(60., 14.))
                * geometry.scale;
        let start = geometry.origin + (original + Vec2::new(60., 14.)) * geometry.scale;
        let end = start + Vec2::new(64., 32.);
        // A click followed by the next drag before the host drains frame actions.
        collector.pointer_moved(previous);
        collector.primary_pressed();
        collector.primary_released();
        if !batched {
            input(&mut app, &mut collector);
        }
        collector.pointer_moved(start);
        collector.primary_pressed();
        collector.pointer_moved(end);
        input(&mut app, &mut collector);
        assert_eq!(
            app.project_controller.blueprint_selected_node(),
            Some(target)
        );
        assert!(
            app.blueprint_views
                .has_active_interaction(app.declarative.runtime().scene()),
            "earlier replacement selection must not cancel the current drag: batched={batched}"
        );
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision,
            revision
        );
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(target)
                .unwrap()
                .position,
            original
        );
        collector.primary_released();
        input(&mut app, &mut collector);
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.document_revision, revision + 1);
        assert!(
            (snapshot.document.node(target).unwrap().position
                - (original + (end - start) / geometry.scale))
                .length()
                < 0.01
        );
        eprintln!("BATCHED_SELECTION_PASS batched={batched}");
    }
}
#[path = "blueprint_press_drag_host_tests.rs"]
mod press_drag_host_tests;

#[path = "blueprint_drag_admission_host_tests.rs"]
mod drag_admission_host_tests;

#[path = "blueprint_queued_drag_host_tests.rs"]
mod queued_drag_host_tests;

#[path = "blueprint_group_edit_host_tests.rs"]
mod group_edit_host_tests;

#[path = "blueprint_timeline_host_tests.rs"]
mod timeline_host_tests;

#[test]
fn graph_trial_print_to_screen_uses_the_visible_canvas_without_the_scene_surface() {
    let (_temp, mut editor, _) = fixture();
    let begin = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|handler| handler.host_event == "blueprint.ready")
        .unwrap()
        .entry;
    let print = create_node(&mut editor, NodeTemplate::PrintString);
    property(
        &mut editor,
        print,
        "blueprint.value",
        SemanticValue::Text("screen only".into()),
    );
    property(
        &mut editor,
        print,
        "blueprint.print_to_log",
        SemanticValue::Bool(false),
    );
    connect(&mut editor, begin, 0, print);
    editor.try_current_graph().unwrap();
    wait_application_trial(&mut editor);
    advance_trial(&mut editor, 0.1);
    assert!(editor.application_run_ui.graph_trial_canvas_visible());
    assert_eq!(message_texts(&editor), ["screen only"]);
    let scene = editor.declarative.runtime().scene();
    let canvas = editor.application_run_ui.view.unwrap();
    let bounds = scene.with_widget(canvas, |w| w.bounds()).unwrap();
    let id = editor
        .declarative
        .output()
        .id("blueprint-messages")
        .unwrap();
    scene
        .with_widget(id, |w| {
            let host = w
                .as_any()
                .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                .unwrap();
            assert_eq!(host.viewport, Some(bounds));
        })
        .unwrap();
    editor.stop_application_run();
    advance_trial(&mut editor, 0.1);
    assert!(message_texts(&editor).is_empty());
}

fn open_effect_blueprint() -> (tempfile::TempDir, CellEditor) {
    let (temp, mut editor, _) = fixture();
    let effect = create_asset(&mut editor, ProjectAssetTemplate::ParticleSystem);
    editor.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: effect.to_string(),
        },
    });
    settle(&mut editor, None);
    editor
        .set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut editor, None);
    (temp, editor)
}

#[test]
fn project_save_remains_available_on_standalone_and_particle_blueprints() {
    let check = |editor: &CellEditor| {
        assert!(editor.author_surface_is_blueprint());
        assert!(editor.project_controller.can_modify_project());
        assert!(editor.command_enabled(CellEditorCommand::SaveProject, &editor.command_context()));
    };
    let (_temp, standalone, _) = fixture();
    check(&standalone);
    let (_effect_temp, effect) = open_effect_blueprint();
    check(&effect);
}

#[test]
fn standalone_effect_trial_keeps_one_instance_across_canvas_and_run_view() {
    use crate::titlebar_toolbar::{PrimaryAction, TitlebarToolbar};
    let (_temp, mut editor) = open_effect_blueprint();
    // A blank graph is intentionally inert. Create the zero-argument event
    // through the author toolbar and explicitly choose it as the trial entry.
    click(&mut editor, "就绪逻辑");
    let entry = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|h| h.host_event == "effect.ready" && h.target.is_none())
        .unwrap()
        .entry;
    let selected = editor.project_controller.blueprint_select_node(Some(entry));
    settle(&mut editor, Some(selected));
    editor.try_current_graph().unwrap();
    wait_application_trial(&mut editor);
    advance_trial(&mut editor, 0.10);
    let run_id = trial_id(&editor);
    assert!(editor.application_run_ui.graph_trial_canvas_visible());
    let sample = |editor: &CellEditor| {
        let shared = editor.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(live.effect_presentation.is_some());
        live.host
            .effect_host
            .sample_frame(live.run.root_owner())
            .unwrap()
    };
    assert!(!sample(&editor).particles.is_empty());
    let switch = |editor: &mut CellEditor, command| {
        editor.sync_editor_titlebar();
        let toolbar_id = editor.editor_titlebar.as_ref().unwrap().0;
        let button = editor
            .declarative
            .runtime()
            .scene()
            .with_widget(toolbar_id, |w| {
                w.as_any()
                    .downcast_ref::<TitlebarToolbar>()
                    .unwrap()
                    .action_id(command)
                    .unwrap()
            })
            .unwrap();
        let action = UiAction::new(button, UiActionKind::Activated);
        assert!(editor.handle_editor_titlebar_action(&action));
        editor.sync_editor_titlebar();
        editor
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(toolbar_id, |w| {
                let bar = w.as_any_mut().downcast_mut::<TitlebarToolbar>().unwrap();
                assert_eq!(bar.action_id(command), Some(button));
                assert!(
                    bar.action(&action).is_none(),
                    "hidden toggle must reject late input"
                );
            })
            .unwrap();
    };
    switch(&mut editor, PrimaryAction::GraphTrialShowRuntime);
    assert!(!editor.application_run_ui.graph_trial_canvas_visible());
    activate_trial_view(&mut editor, "application-run");
    advance_trial(&mut editor, 0.10);
    assert!(!sample(&editor).particles.is_empty());
    assert!(!editor.step_effect_frame().unwrap());
    editor.pause_application_run().unwrap();
    let elapsed = |editor: &CellEditor| {
        let shared = editor.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        live.host
            .effect_host
            .playback_state(live.run.root_owner())
            .unwrap()
            .elapsed_seconds
    };
    // Simulate a breakpoint that arrived between two host pumps.
    editor
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .effect_host
        .synchronize_gate(cell_runtime::RunState::Running);
    let before = elapsed(&editor);
    for frame in 1..=6 {
        assert!(editor.step_effect_frame().unwrap());
        advance_trial(&mut editor, 0.1);
        assert!((elapsed(&editor) - before - f64::from(frame) / 60.).abs() < 1e-9);
    }
    switch(&mut editor, PrimaryAction::GraphTrialShowCanvas);
    assert_eq!(trial_id(&editor), run_id);
    assert!(editor.application_run_ui.graph_trial_canvas_visible());
    editor.stop_application_run();
    assert!(editor.application_run_ui.shared.borrow().is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "adds another instance of a clip to a disposable effect project"]
fn effect_sound_hierarchy_drag_creates_a_real_binding_and_undo_restores_graph() {
    use super::scene_tests::particle_acceptance_tests::{pump, reopen_effect_project};
    let path = std::path::PathBuf::from(std::env::var_os("CELL_QA_EFFECT_PROJECT").unwrap());
    let asset = std::env::var("CELL_QA_EFFECT_ID").unwrap().parse().unwrap();
    let mut app = reopen_effect_project(&path, asset);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let (source, count, drop_id, point) = loop {
        pump(&mut app);
        if let Some(effect) = app
            .editor_documents
            .active_effect()
            .unwrap()
            .particle_preview_asset()
            && let Some((_, drop_id, bounds)) = app
                .particle_resource_drop_rows()
                .into_iter()
                .find(|r| r.0 == "view")
        {
            break (
                effect.sound_objects().next().unwrap(),
                effect.sound_objects().count(),
                drop_id,
                (bounds.min + bounds.max) * 0.5,
            );
        }
        assert!(
            std::time::Instant::now() < deadline,
            "drop target did not appear"
        );
    };
    app.handle_particle_resource_drop(
        "project".into(),
        vec![source.clip.asset.to_string()],
        drop_id,
        point,
    );
    let id = loop {
        pump(&mut app);
        if let Some(effect) = app
            .editor_documents
            .active_effect()
            .unwrap()
            .particle_preview_asset()
            && effect.sound_objects().count() == count + 1
        {
            let added = effect.sounds.last().unwrap();
            assert_eq!(source.clip, added.clip);
            assert_ne!(source.id, added.id);
            break added.id.clone();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "second sound did not appear"
        );
    };
    settle(&mut app, None);
    app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    if !app.tool_view_visible("particle-hierarchy") {
        assert!(app.execute_command_id("view.particle-hierarchy"));
    }
    app.particle_workbench.filter_hierarchy_for_test("声音");
    app.sync_particle_workbench();
    settle(&mut app, None);
    let key = format!("audio:{}", id.as_str());
    let tree = app.particle_workbench.hierarchy_tree_id_for_test();
    let row = app
        .declarative
        .runtime()
        .scene()
        .with_widget(tree, |w| {
            w.as_any()
                .downcast_ref::<eui::TreeView>()
                .unwrap()
                .label_bounds_for_key(&key)
        })
        .flatten()
        .expect("sound row in Logic");
    let canvas = app.blueprint_views.canvas_geometry().unwrap();
    let before = nodes(&app);
    let start = (row.min + row.max) * 0.5;
    assert!(start.y < SIZE.y, "sound row outside workbench: {row:?}");
    let mut pointer = UiInputCollector::default();
    pointer.pointer_moved(start);
    pointer.primary_pressed();
    input(&mut app, &mut pointer);
    for point in [
        start + Vec2::new(12., 0.),
        (canvas.bounds.min + canvas.bounds.max) * 0.5,
    ] {
        pointer.pointer_moved(point);
        input(&mut app, &mut pointer);
    }
    assert_eq!(nodes(&app), before);
    pointer.primary_released();
    input(&mut app, &mut pointer);
    settle(&mut app, None);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.document.nodes.len(), before.len() + 1);
    let node = snapshot
        .document
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap();
    let blueprint_editor::NodeProperty::Binding(Some(binding)) = node.property else {
        panic!("sound drop did not create a binding")
    };
    assert_eq!(
        snapshot.effect_targets.get(&binding),
        Some(&cell_3d::effects::EffectBehaviorTarget::Sound { id })
    );
    click(&mut app, "撤销");
    assert_eq!(nodes(&app), before);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "moves a zero-time audio cue in a disposable saved project; needs native sound"]
fn effect_audio_timeline_edit_survives_reopen_and_gates_preview_and_trial() {
    use super::scene_tests::particle_acceptance_tests::{pump, reopen_effect_project, save};
    use blueprint_editor::{NodeProperty, TimelineDefinition, TimelineTrackKind};
    let path = std::path::PathBuf::from(std::env::var_os("CELL_QA_EFFECT_PROJECT").unwrap());
    let asset = std::env::var("CELL_QA_EFFECT_ID").unwrap().parse().unwrap();
    let track = std::env::var("CELL_QA_AUDIO_TRACK").unwrap();
    let sound = cell_3d::asset::LocalId::new(
        std::env::var("CELL_QA_SOUND_ID")
            .unwrap_or_else(|_| cell_3d::effects::DEFAULT_SOUND_ID.into()),
    )
    .unwrap();
    let logic = |app: &mut CellEditor| {
        app.set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
            .unwrap();
        settle(app, None);
    };
    let mut app = reopen_effect_project(&path, asset);
    logic(&mut app);
    let (node, mut definition) = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find_map(|node| {
            let NodeProperty::Text(text) = &node.property else {
                return None;
            };
            if node.template != NodeTemplate::Timeline {
                return None;
            }
            let timeline = TimelineDefinition::parse(text).ok()?;
            timeline
                .tracks
                .iter()
                .any(|t| t.id == track)
                .then_some((node.id, timeline))
        })
        .expect("Timeline containing the sound cue");
    let cue = definition
        .tracks
        .iter_mut()
        .find(|t| t.id == track)
        .unwrap();
    let TimelineTrackKind::Event { keys } = &mut cue.kind else {
        panic!("not an event")
    };
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].time, 0.);
    keys[0].time = 0.5;
    property(
        &mut app,
        node,
        "blueprint.timeline",
        SemanticValue::Text(definition.encode()),
    );
    save(&mut app);
    drop(app);

    let mut app = reopen_effect_project(&path, asset);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        pump(&mut app);
        if let Some(effect) = app
            .editor_documents
            .active_effect()
            .unwrap()
            .particle_preview_asset()
            && let Some(before) =
                app.particle_workbench
                    .logic
                    .audio_at(&sound, 0.4, effect.tick_rate)
        {
            assert!(!before.playing, "binding must not start playback");
            let after = app
                .particle_workbench
                .logic
                .audio_at(&sound, 0.8, effect.tick_rate)
                .unwrap();
            assert!(
                after.playing && (after.position_seconds - 0.3).abs() < 0.02,
                "{after:?}"
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "preview did not settle"
        );
    }
    logic(&mut app);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let entry = snapshot
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|h| h.host_event == "effect.ready" && h.target.is_none())
        .unwrap()
        .entry;
    let selected = app.project_controller.blueprint_select_node(Some(entry));
    settle(&mut app, Some(selected));
    app.try_current_graph().unwrap();
    wait_application_trial(&mut app);
    let state = |app: &CellEditor| {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        live.host
            .effect_host
            .audio_state(live.run.root_owner(), &sound)
            .unwrap()
    };
    assert!(!state(&app).playing);
    for _ in 0..48 {
        advance_trial(&mut app, 1. / 60.);
    }
    let played = state(&app);
    assert!(
        played.playing && (played.position_seconds - 0.3).abs() < 0.06,
        "{played:?}"
    );
    app.pause_application_run().unwrap();
    advance_trial(&mut app, 0.1);
    assert_eq!(state(&app).position_seconds, played.position_seconds);
    app.resume_application_run().unwrap();
    advance_trial(&mut app, 0.05);
    assert!(state(&app).position_seconds > played.position_seconds);
    app.stop_application_run();
}

#[test]
fn standalone_effect_palette_creates_typed_controls_and_timeline() {
    use ::blueprint::HostOperation;
    let (_temp, mut editor) = open_effect_blueprint();
    let canvas = editor
        .blueprint_views
        .canvas_geometry()
        .expect("presented canvas");
    assert_eq!(
        Some(canvas.context),
        editor.project_controller.blueprint_edit_context()
    );
    assert!(canvas.bounds.width() > 0. && canvas.bounds.height() > 0.);
    assert!(editor.blueprint_declaration_visible("blueprint-variables"));
    editor.open_blueprint_variables().unwrap();
    assert!(editor.blueprint_variables.is_some());
    let choose = |editor: &mut CellEditor, picker, index, add| {
        editor
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(picker, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Select>()
                    .unwrap()
                    .set_selected(Some(index));
            })
            .unwrap();
        assert!(
            editor
                .editor_documents
                .action(
                    &mut editor.declarative,
                    &mut editor.project_controller,
                    &UiAction::new(picker, eui::UiActionKind::SelectionChanged),
                )
                .is_none()
        );
        assert!(
            editor
                .declarative
                .runtime()
                .scene()
                .with_widget(add, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Button>()
                        .unwrap()
                        .is_enabled()
                })
                .unwrap(),
            "selection must enable its button before any canvas input"
        );
        let outcome = editor
            .editor_documents
            .action(
                &mut editor.declarative,
                &mut editor.project_controller,
                &UiAction::new(add, eui::UiActionKind::Activated),
            )
            .unwrap();
        settle(editor, Some(outcome));
    };
    let (picker, add) = editor
        .editor_documents
        .spatial_local_controls(&editor.declarative);
    let emitter = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .spatial_local_choices
        .iter()
        .position(|choice| choice.label.starts_with("发射器"))
        .expect("real particle template emitter");
    choose(&mut editor, picker, emitter, add);
    assert_eq!(nodes(&editor).len(), 1);
    let emitter_ref = nodes(&editor)[0];
    for (index, operation) in [
        HostOperation::EffectSetEmitterEnabled,
        HostOperation::EffectSetEmitterRate,
        HostOperation::EffectSetEmitterSize,
        HostOperation::EffectSetEmitterTint,
        HostOperation::EffectSetAnchorTransform,
        HostOperation::EffectSoundPlay,
        HostOperation::EffectSoundPause,
        HostOperation::EffectSoundStop,
        HostOperation::EffectSoundSeek,
        HostOperation::EffectSoundSetVolume,
        HostOperation::EffectSoundSetLooping,
    ]
    .into_iter()
    .enumerate()
    {
        let (picker, _, add) = editor
            .editor_documents
            .spatial_operation_controls(&editor.declarative);
        choose(&mut editor, picker, index, add);
        let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
        assert!(snapshot.document.nodes.iter().any(|node| matches!(
            &node.property,
            blueprint_editor::NodeProperty::HostCall(call) if call.operation == Some(operation)
        )));
    }
    let timeline = create_node(&mut editor, NodeTemplate::Timeline);
    assert_eq!(nodes(&editor).len(), 13);
    let graph = &editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let size = graph
        .nodes
        .iter()
        .find(|node| {
            matches!(
                &node.property, blueprint_editor::NodeProperty::HostCall(call)
                    if call.operation == Some(HostOperation::EffectSetEmitterSize)
            )
        })
        .unwrap()
        .id;
    for (source, output, input) in [
        (emitter_ref, "out", "target"),
        (timeline, "track_0", "size_multiplier"),
        (timeline, "update", "exec"),
    ] {
        let graph = &editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document;
        let pin = |id, name: &str| {
            let node = graph.node(id).unwrap();
            let index = (0..node.pin_count())
                .find(|&i| node.pin(i).is_some_and(|p| p.id == name))
                .unwrap_or_else(|| panic!("missing {name} on {:?}", node.template));
            node.pin_id(index).unwrap()
        };
        let link = BlueprintEditKind::Connect {
            from_node: source,
            from_pin: pin(source, output),
            to_node: size,
            to_pin: pin(size, input),
        };
        edit(&mut editor, link);
    }
    let graph = &editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    assert_eq!(graph.connections.len(), 3);
}

fn branch_key(collector: &mut UiInputCollector, pressed: bool) {
    collector.key_input(input::UiInputKey::Character("b".into()), pressed, false);
}

#[test]
fn branch_hotkey_creates_once_at_pointer_in_separate_or_combined_frames() {
    for split in [false, true] {
        let (temporary, mut editor, asset) = published_fixture();
        let before = nodes(&editor);
        let before_revision = editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision;
        let geometry = editor.blueprint_views.canvas_geometry().unwrap();
        let point = geometry.bounds.max - Vec2::new(110., 85.);
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(point);
        branch_key(&mut collector, true);
        collector.primary_pressed();
        if split {
            input(&mut editor, &mut collector);
            assert_eq!(nodes(&editor), before, "Down starts a draft, not a command");
        }
        collector.primary_released();
        branch_key(&mut collector, false);
        input(&mut editor, &mut collector);
        settle(&mut editor, None);
        let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
        let added: Vec<_> = snapshot
            .document
            .nodes
            .iter()
            .filter(|n| !before.contains(&n.id))
            .collect();
        assert_eq!(added.len(), 1, "split={split}");
        assert_eq!(added[0].template, NodeTemplate::Branch);
        assert!((added[0].position - (point - geometry.origin) / geometry.scale).length() < 0.01);
        assert_eq!(snapshot.document_revision, before_revision + 1);
        let branch = added[0].id;
        click(&mut editor, "撤销");
        assert_eq!(nodes(&editor), before);

        if split {
            click(&mut editor, "重做");
            assert!(nodes(&editor).contains(&branch));
            click(&mut editor, "保存蓝图");
            drop(editor);
            let mut reopened = app(&temporary);
            let outcome = reopened
                .project_controller
                .open_project(ProjectSelection::NativePath(
                    temporary
                        .path()
                        .join("blueprint.cell")
                        .to_string_lossy()
                        .into_owned(),
                ));
            settle(&mut reopened, Some(outcome));
            open(&mut reopened, asset);
            let snapshot = reopened.project_controller.blueprint_snapshot().unwrap();
            assert_eq!(
                snapshot.document.node(branch).unwrap().template,
                NodeTemplate::Branch
            );
        }
    }
}

#[test]
fn branch_hotkey_ignores_non_overlapping_keys_nodes_drags_and_focus_loss() {
    let (_temporary, mut app, _) = fixture();
    let existing = create_node(&mut app, NodeTemplate::PrintString);
    let before = nodes(&app);
    let history = app.project_controller.history_state_for_test();
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let blank = geometry.bounds.max - Vec2::new(110., 85.);
    let body = geometry.origin + Vec2::new(130., 112.) * geometry.scale;
    let mut collector = UiInputCollector::default();

    // Same input frame, but the key was already up when the click occurred.
    branch_key(&mut collector, true);
    branch_key(&mut collector, false);
    collector.pointer_moved(blank);
    collector.primary_pressed();
    collector.primary_released();
    input(&mut app, &mut collector);

    collector.pointer_moved(body);
    branch_key(&mut collector, true);
    collector.primary_pressed();
    collector.primary_released();
    branch_key(&mut collector, false);
    input(&mut app, &mut collector);
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.blueprint_selected_node(),
        Some(existing)
    );

    collector.pointer_moved(blank);
    branch_key(&mut collector, true);
    collector.primary_pressed();
    collector.pointer_moved(blank + Vec2::new(20., 0.));
    collector.pointer_moved(blank);
    collector.primary_released();
    branch_key(&mut collector, false);
    input(&mut app, &mut collector);

    branch_key(&mut collector, true);
    collector.primary_pressed();
    collector.focus_lost();
    collector.focus_gained();
    collector.pointer_moved(blank);
    collector.primary_pressed();
    collector.primary_released();
    input(&mut app, &mut collector);
    settle(&mut app, None);
    assert_eq!(nodes(&app), before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}

#[test]
fn ue_quick_create_routes_every_flow_chord_through_the_workbench() {
    for (key, template) in [
        ("d", NodeTemplate::Delay),
        ("s", NodeTemplate::Sequence),
        ("g", NodeTemplate::Gate),
        ("f", NodeTemplate::ForEach),
        ("m", NodeTemplate::MultiGate),
        ("n", NodeTemplate::DoN),
        ("o", NodeTemplate::DoOnce),
        ("i", NodeTemplate::InputEvent),
        ("p", NodeTemplate::BeginPlay),
    ] {
        let (_temporary, mut editor, _) = fixture();
        let before = nodes(&editor);
        let geometry = editor.blueprint_views.canvas_geometry().unwrap();
        let point = geometry.bounds.max - Vec2::new(110., 85.);
        let mut collector = UiInputCollector::default();
        editor.process_input(&input::InputManager::new().next_frame(), SIZE);

        // Give the canvas keyboard focus, exercising the F camera-shortcut conflict.
        editor
            .declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(geometry.widget);
        input(&mut editor, &mut collector);

        collector.pointer_moved(point);
        collector.key_input(input::UiInputKey::Character(key.into()), true, false);
        if template == NodeTemplate::ForEach {
            input(&mut editor, &mut collector);
            let same = editor.blueprint_views.canvas_geometry().unwrap();
            assert_eq!(
                same.origin, geometry.origin,
                "F down must not start moving the view"
            );
        }
        collector.primary_pressed();
        collector.primary_released();
        collector.key_input(input::UiInputKey::Character(key.into()), false, false);
        input(&mut editor, &mut collector);
        settle(&mut editor, None);
        let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
        if template == NodeTemplate::BeginPlay {
            assert_eq!(
                nodes(&editor),
                before,
                "P must not duplicate the startup entry"
            );
            let entry = snapshot
                .document
                .nodes
                .iter()
                .find(|n| n.template == template)
                .unwrap();
            assert_eq!(
                editor.project_controller.blueprint_selected_node(),
                Some(entry.id)
            );
        } else {
            let added: Vec<_> = snapshot
                .document
                .nodes
                .iter()
                .filter(|n| !before.contains(&n.id))
                .collect();
            assert_eq!(added.len(), 1, "{key}");
            assert_eq!(added[0].template, template, "{key}");
            assert!(
                (added[0].position - (point - geometry.origin) / geometry.scale).length() < 0.01,
                "{key}"
            );
            if template == NodeTemplate::InputEvent {
                click(&mut editor, "撤销");
                assert_eq!(nodes(&editor), before);
            }
        }
    }
}

#[test]
fn particle_hierarchy_opens_from_activity_and_view_menu_in_effect_blueprint() {
    const VIEW: &str = "particle-hierarchy";
    let (_temporary, mut editor) = open_effect_blueprint();
    let active = editor.project_controller.active_document().unwrap();
    assert!(editor.author_surface_is_blueprint());
    assert_eq!(active.1, EditorKind::Effect);
    let item = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.activity_bar, |w| {
                let bar = w
                    .as_any()
                    .downcast_ref::<eui_components::ActivityBar>()
                    .unwrap();
                let visible = bar
                    .items()
                    .iter()
                    .any(|item| item.key == VIEW && item.visible);
                (visible, bar.active_key() == Some(VIEW))
            })
            .unwrap()
    };
    let revision = editor
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document_revision;
    assert!(item(&editor).0);
    assert!(editor.tool_view_owner(VIEW).is_some());
    assert!(editor.tool_view_owner("particle-inspector").is_none());
    assert!(editor.tool_view_owner("particle-timeline").is_none());

    assert!(editor.execute_command_id("view.blueprint-hierarchy"));
    settle(&mut editor, None);
    assert!(!editor.tool_view_visible(VIEW));

    // Click the actual ActivityBar item, not a synthetic command dispatch.
    let bounds = editor
        .declarative
        .runtime()
        .scene()
        .with_widget(editor.ids.activity_bar, |w| {
            w.as_any()
                .downcast_ref::<eui_components::ActivityBar>()
                .unwrap()
                .item_bounds_for_key(VIEW)
        })
        .flatten()
        .expect("visible particle ActivityBar item");
    let mut pointer = UiInputCollector::default();
    pointer.pointer_moved((bounds.min + bounds.max) * 0.5);
    pointer.primary_pressed();
    input(&mut editor, &mut pointer);
    pointer.primary_released();
    input(&mut editor, &mut pointer);
    settle(&mut editor, None);
    assert!(editor.tool_view_visible(VIEW));
    assert!(item(&editor).1);
    assert!(editor.author_surface_is_blueprint());
    assert_eq!(editor.project_controller.active_document(), Some(active));

    editor.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::PrimarySideBar, false));
    settle(&mut editor, None);
    assert!(!editor.tool_view_visible(VIEW));
    assert!(editor.execute_command_id("view.particle-hierarchy"));
    settle(&mut editor, None);
    assert!(editor.tool_view_visible(VIEW));
    assert_eq!(editor.project_controller.active_document(), Some(active));
    assert_eq!(
        editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision,
        revision
    );
    assert!(
        editor
            .declarative
            .runtime()
            .scene()
            .with_widget(
                editor.particle_workbench.hierarchy_tree_id_for_test(),
                |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::TreeView>()
                        .unwrap()
                        .roots()
                        .iter()
                        .any(|root| root.children.iter().any(|child| child.label == "emitter_1"))
                }
            )
            .unwrap_or(false),
        "the same particle emitter tree is populated in Logic"
    );

    let other = create_asset(&mut editor, ProjectAssetTemplate::Blueprint);
    open(&mut editor, other);
    assert!(!item(&editor).0);
    assert!(editor.tool_view_owner(VIEW).is_none());
    assert!(!editor.execute_command_id("view.particle-hierarchy"));
}

#[test]
fn fresh_effect_bindings_follow_tree_and_canvas_before_save() {
    use asset_preview::particle_editor::ParticleSelection;
    let (_temporary, mut editor) = open_effect_blueprint();
    assert!(editor.execute_command_id("view.particle-hierarchy"));
    settle(&mut editor, None);
    for (prefix, y) in [("发射器 · ", 60.), ("锚点 · ", 160.)] {
        let context = editor.project_controller.blueprint_edit_context().unwrap();
        let choice = editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .spatial_local_choices
            .iter()
            .find(|choice| choice.label.starts_with(prefix))
            .unwrap();
        let result = editor.project_controller.create_spatial_local_reference_at(
            context,
            choice.label.clone(),
            choice.reference.clone(),
            Vec2::new(80., y),
        );
        settle(&mut editor, Some(result));
    }
    let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
    let revision = snapshot.document_revision;
    assert_eq!(snapshot.effect_targets.len(), 2);
    let binding_node = |anchor: bool| {
        let (id, _) = snapshot
            .effect_targets
            .iter()
            .find(|(_, target)| {
                matches!(
                    target,
                    cell_3d::effects::EffectBehaviorTarget::Anchor { .. }
                ) == anchor
            })
            .unwrap();
        let node = snapshot
            .document
            .nodes
            .iter()
            .find(|node| node.property == blueprint_editor::NodeProperty::Binding(Some(*id)))
            .unwrap();
        (*id, node.id)
    };
    let (emitter, _) = binding_node(false);
    let (anchor, node) = binding_node(true);
    let select = |editor: &mut CellEditor, key: &str| {
        let action = UiAction::new(
            editor.particle_workbench.hierarchy_tree_id_for_test(),
            UiActionKind::SelectionChanged,
        )
        .with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(key.into())),
        });
        assert!(editor.handle_particle_workbench_action(&action));
        settle(editor, None);
    };
    select(&mut editor, "emitter:emitter_1");
    assert_eq!(editor.blueprint_views.selected_binding_id(), Some(emitter));
    assert!(editor.tool_view_visible("particle-inspector"));
    editor.select_blueprint_nodes_from_ui(vec![node], Some(node));
    settle(&mut editor, None);
    assert_eq!(editor.blueprint_views.selected_binding_id(), Some(anchor));
    assert_eq!(
        editor.particle_workbench.selection_for_test(),
        &ParticleSelection::Anchor(0)
    );
    assert!(editor.tool_view_visible("particle-inspector"));
    select(&mut editor, "global");
    assert_eq!(editor.blueprint_views.selected_binding_id(), None);
    assert_eq!(editor.project_controller.blueprint_selected_node(), None);
    assert_eq!(
        editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document_revision,
        revision
    );
}
