//! Window toolbar actions exercise real document ownership and existing runtimes.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use crate::titlebar_toolbar::{PrimaryAction, TitlebarToolbar};
use blueprint_editor::{NodeId, NodeTemplate};
use cell_semantics::SemanticValue;
use eui::UiAction;
use ui_editor_frontend::author_view::UiAuthorMode;

fn action_id(app: &mut CellEditor, action: PrimaryAction) -> WidgetId {
    app.sync_editor_titlebar();
    let (toolbar, _) = app.editor_titlebar.as_ref().expect("active editor toolbar");
    app.declarative
        .runtime()
        .scene()
        .with_widget(*toolbar, |widget| {
            widget
                .as_any()
                .downcast_ref::<TitlebarToolbar>()
                .unwrap()
                .action_id(action)
                .unwrap()
        })
        .unwrap()
}

fn enabled(app: &CellEditor, id: WidgetId) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| widget.is_enabled())
        .unwrap()
}

fn activate(app: &mut CellEditor, id: WidgetId) -> bool {
    app.handle_editor_titlebar_action(&UiAction::new(id, UiActionKind::Activated))
}

fn edit(app: &mut CellEditor, kind: BlueprintEditKind) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction { context, kind });
    settle(app, None);
}

fn create_node(app: &mut CellEditor, template: NodeTemplate) -> NodeId {
    let before: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect();
    edit(
        app,
        BlueprintEditKind::Create {
            template,
            position: Vec2::new(100., 100.),
        },
    );
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .id
}

fn install_delayed_graph(app: &mut CellEditor) {
    let begin = app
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
    let delay = create_node(app, NodeTemplate::Delay);
    let print = create_node(app, NodeTemplate::PrintString);
    edit(
        app,
        BlueprintEditKind::SetProperty {
            node: delay,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(5.),
        },
    );
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let from_pin = graph.node(delay).unwrap().pin_id(2).unwrap();
    let to_pin = graph.node(print).unwrap().pin_id(0).unwrap();
    edit(
        app,
        BlueprintEditKind::Connect {
            from_node: delay,
            from_pin,
            to_node: print,
            to_pin,
        },
    );
    let graph = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let from_pin = graph.node(begin).unwrap().pin_id(0).unwrap();
    let to_pin = graph.node(delay).unwrap().pin_id(0).unwrap();
    edit(
        app,
        BlueprintEditKind::Connect {
            from_node: begin,
            from_pin,
            to_node: delay,
            to_pin,
        },
    );
}

fn wait_graph_trial(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.application_run_ui.tasks.is_pending() {
        let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
        app.process_frame(frame, Vec2::new(1440., 1000.));
        assert!(
            std::time::Instant::now() < deadline,
            "graph preparation timeout"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
    app.process_frame(frame, Vec2::new(1440., 1000.));
    assert!(
        app.application_run_ui.shared.borrow().is_some(),
        "{}",
        app.application_run_ui.status
    );
}
#[test]
fn titlebar_blueprint_trial_uses_application_runtime_and_retires_old_run_controls() {
    let (_temporary, mut app, _) = fixture();
    install_delayed_graph(&mut app);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let run = action_id(&mut app, PrimaryAction::BlueprintRun);
    let old_stop = action_id(&mut app, PrimaryAction::BlueprintStop);
    assert!(enabled(&app, run));
    assert!(!enabled(&app, old_stop));
    assert!(activate(&mut app, run));
    assert!(
        !activate(&mut app, old_stop),
        "pre-run source cannot stop a new run generation"
    );
    wait_graph_trial(&mut app);
    assert!(app.application_run_ui.running());
    let stop = action_id(&mut app, PrimaryAction::ApplicationStop);
    assert!(enabled(&app, stop));
    assert!(activate(&mut app, stop));
    assert!(!app.application_run_ui.running());
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(before.project_revision, after.project_revision);
    assert_eq!(before.document_revision, after.document_revision);
    assert_eq!(before.dirty, after.dirty);
}

#[test]
fn visual_graph_trial_keeps_late_ui_mount_across_canvas_switches() {
    use blueprint_editor::{BehaviorAttachment, BehaviorSlot, BindingDeclaration, BindingKind};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    let (_temporary, mut app, original) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let outcome = app.project_controller.ui_create_widget("TextInput", None);
    settle(&mut app, Some(outcome));
    let text_node = app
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
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    open(&mut app, original);

    // Import an ordinary standalone program with a bound but initially unmounted UI.
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let project = snapshot.project;
    let mut definition = snapshot.author_definition.as_deref().unwrap().clone();
    definition.id = SystemIdGenerator.generate();
    let graph = definition.main_event_graph.unwrap();
    let binding = SystemIdGenerator.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "Screen".into(),
        kind: BindingKind::Resource,
    });
    let mut slot = BehaviorSlot::default();
    slot.resources.insert(
        binding,
        cell_project::ProjectDomainAssetReference {
            asset: ui,
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: None,
        },
    );
    let program = blueprint_editor::BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(
            SystemIdGenerator.generate(),
            blueprint_editor::EmbeddedBehavior { definition, slot },
        ),
        graph,
    );
    let outcome = app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: "VisualTrial.bp".into(),
                bytes: blueprint_editor::encode_program(&program).unwrap(),
            }],
        },
    );
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let session = app.project_controller.application_run_source().unwrap().0;
    let asset = session
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Blueprint && asset.id != original)
        .unwrap()
        .id;
    open(&mut app, asset);
    install_delayed_graph(&mut app);
    app.try_current_graph().unwrap();
    wait_graph_trial(&mut app);

    let canvas = app.application_run_ui.view.unwrap();
    assert!(app.application_run_ui.graph_trial_canvas_visible());
    let (owner, run) = {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let resource =
            crate::run_compile::frozen_reference(live.run.frozen_input(), ui, None).unwrap();
        let parent = live.run.application_owner();
        let owner = live
            .host
            .prepare_instance(live.run.session_mut(), parent, resource, Default::default())
            .unwrap();
        live.host
            .mount_prepared(live.run.session_mut(), owner, "main")
            .unwrap();
        (owner, live.run.observe().run)
    };
    let preview = action_id(&mut app, PrimaryAction::GraphTrialShowRuntime);
    assert!(activate(&mut app, preview));
    let size = Vec2::new(1440., 1000.);
    let frame = |app: &mut CellEditor, input: &mut input::UiInputCollector| {
        let output = app.update(&input.next_frame_with_delta(None, 0.), size);
        app.process_frame(output, size);
    };
    fn text_bounds(node: &eui::SemanticsNode) -> Option<math::Rect> {
        if node.semantics.role == eui::SemanticsRole::TextInput {
            Some(node.bounds)
        } else {
            node.children.iter().find_map(text_bounds)
        }
    }
    let mut input = input::UiInputCollector::default();
    frame(&mut app, &mut input);
    frame(&mut app, &mut input);
    let point = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let tree = live.host.scene(owner).unwrap().semantics_tree().unwrap();
        let rect = text_bounds(&tree).expect("mounted runtime input");
        (rect.min + rect.max) * 0.5 + live.regions[&owner].min
    };
    input.pointer_moved(point);
    input.primary_pressed();
    frame(&mut app, &mut input);
    input.primary_released();
    frame(&mut app, &mut input);
    input.insert_text("visible");
    frame(&mut app, &mut input);
    let show_canvas = action_id(&mut app, PrimaryAction::GraphTrialShowCanvas);
    assert!(activate(&mut app, show_canvas));
    frame(&mut app, &mut input);
    assert_eq!(app.application_run_ui.view, Some(canvas));
    input.insert_text("hidden");
    frame(&mut app, &mut input);
    let preview = action_id(&mut app, PrimaryAction::GraphTrialShowRuntime);
    assert!(activate(&mut app, preview));
    frame(&mut app, &mut input);
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert_eq!(live.run.observe().run, run);
    assert_eq!(
        live.host.driver(owner).unwrap().get_text(text_node).unwrap(),
        "visible",
    );
}

#[test]
fn titlebar_graph_trial_steps_a_real_pause_and_reset_starts_a_fresh_run() {
    let (_temporary, mut app, _) = fixture();
    install_delayed_graph(&mut app);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let debug = action_id(&mut app, PrimaryAction::BlueprintDebug);
    assert!(enabled(&app, debug));
    assert!(activate(&mut app, debug));
    wait_graph_trial(&mut app);

    let over = action_id(&mut app, PrimaryAction::GraphTrialStepOver);
    let into = action_id(&mut app, PrimaryAction::GraphTrialStepInto);
    let out = action_id(&mut app, PrimaryAction::GraphTrialStepOut);
    let reset = action_id(&mut app, PrimaryAction::GraphTrialReset);
    assert!(
        [over, into, out, reset]
            .into_iter()
            .all(|id| enabled(&app, id))
    );
    let debug_selection = |app: &CellEditor| {
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_selection()
    };
    let initial = debug_selection(&app).unwrap();
    assert!(activate(&mut app, over));
    let stepped = debug_selection(&app).unwrap();
    assert_eq!(stepped.scope, initial.scope);
    assert!(stepped.pause_generation > initial.pause_generation);

    let resume = action_id(&mut app, PrimaryAction::ApplicationResume);
    assert!(enabled(&app, resume));
    assert!(activate(&mut app, resume));
    assert!(debug_selection(&app).is_none());
    assert!(!enabled(&app, over));
    assert!(activate(&mut app, reset));
    wait_graph_trial(&mut app);
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert_ne!(live.run.observe().run, initial.scope.run);
    let frozen = live.host.frozen_input().trial_graph.unwrap();
    let blueprint_editor::GraphTarget::Definition { definition, graph } = context.graph;
    assert_eq!(
        (frozen.asset, frozen.definition, frozen.graph),
        (context.asset, definition, graph)
    );
    drop(shared);
    assert!(!activate(&mut app, out));
    assert_eq!(
        app.project_controller.blueprint_edit_context(),
        Some(context)
    );
}

#[test]
fn f10_steps_the_current_debug_pause() {
    let (_temporary, mut app, _) = fixture();
    install_delayed_graph(&mut app);
    let debug = action_id(&mut app, PrimaryAction::BlueprintDebug);
    assert!(activate(&mut app, debug));
    wait_graph_trial(&mut app);
    let pause_generation = |app: &CellEditor| {
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_selection()
            .unwrap()
            .pause_generation
    };
    let before = pause_generation(&app);
    let mut input = input::InputManager::new();
    input
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    input.handle_input_event(input::InputEvent::keyboard(
        winit::keyboard::KeyCode::F10,
        winit::event::ElementState::Pressed,
    ));
    app.process_blueprint_breakpoint_shortcut(&input.next_frame());
    assert!(pause_generation(&app) > before);
}

#[test]
fn titlebar_rejects_old_blueprint_actions_after_ui_switch_and_return() {
    let (_temporary, mut app, blueprint) = fixture();
    install_delayed_graph(&mut app);
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, blueprint);
    let old_run = action_id(&mut app, PrimaryAction::BlueprintRun);
    open(&mut app, ui);
    assert!(!activate(&mut app, old_run));
    assert!(!app.application_run_ui.running());
    assert_eq!(
        app.editor_documents.active_ui_views().unwrap().mode(),
        UiAuthorMode::Design
    );
    open(&mut app, blueprint);
    let new_run = action_id(&mut app, PrimaryAction::BlueprintRun);
    assert_ne!(
        old_run, new_run,
        "A → B → A must invalidate the first mount's actions"
    );
    assert!(!activate(&mut app, old_run));
    assert!(!app.application_run_ui.running());
    assert!(activate(&mut app, new_run));
    wait_graph_trial(&mut app);
    assert!(
        app.application_run_ui.running(),
        "{}",
        app.application_run_ui.status
    );
    let stop = action_id(&mut app, PrimaryAction::ApplicationStop);
    assert!(activate(&mut app, stop));
}

#[test]
fn titlebar_ui_mode_is_document_local_and_does_not_advance_author_revisions() {
    let (_temporary, mut app, _) = fixture();
    let first = create_asset(&mut app, ProjectAssetTemplate::Ui);
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, first);
    let first_views = app.editor_documents.active_ui_views().unwrap();
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    let preview = action_id(&mut app, PrimaryAction::UiPreview);
    assert!(activate(&mut app, preview));
    assert_eq!(first_views.mode(), UiAuthorMode::Preview);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(before.project_revision, after.project_revision);
    assert_eq!(before.document_revision, after.document_revision);
    assert_eq!(before.dirty, after.dirty);
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(preview, |widget| widget.semantics().selected),
        Some(Some(true))
    );
    open(&mut app, second);
    let second_views = app.editor_documents.active_ui_views().unwrap();
    assert_eq!(second_views.mode(), UiAuthorMode::Design);
    assert!(!activate(&mut app, preview));
    assert_eq!(second_views.mode(), UiAuthorMode::Design);
    let second_preview = action_id(&mut app, PrimaryAction::UiPreview);
    assert!(activate(&mut app, second_preview));
    open(&mut app, first);
    assert_eq!(first_views.mode(), UiAuthorMode::Preview);
    assert_eq!(
        app.editor_documents.active_ui_views().unwrap().mode(),
        UiAuthorMode::Preview
    );
    let design = action_id(&mut app, PrimaryAction::UiDesign);
    assert!(activate(&mut app, design));
    assert_eq!(first_views.mode(), UiAuthorMode::Design);
    assert_eq!(second_views.mode(), UiAuthorMode::Preview);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(before.project_revision, after.project_revision);
    assert_eq!(before.document_revision, after.document_revision);
}

#[test]
fn titlebar_disables_actions_for_maximized_browser_and_modal_scope() {
    let (_temporary, mut app, _) = fixture();
    install_delayed_graph(&mut app);
    let run = action_id(&mut app, PrimaryAction::BlueprintRun);
    app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
    app.sync_editor_titlebar();
    assert!(!enabled(&app, run));
    assert!(activate(&mut app, run));
    assert!(!app.application_run_ui.running());
    app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: false });
    settle(&mut app, None);
    assert!(enabled(&app, run));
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
    // A modal can open after layout but before this frame's queued action is handled.
    // Reject the still-enabled button using live visibility, before overlay scopes refresh.
    assert!(activate(&mut app, run));
    assert!(!app.application_run_ui.running());
    settle(&mut app, None);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
    );
    assert!(!enabled(&app, run));
    assert!(activate(&mut app, run));
    assert!(!app.application_run_ui.running());
}

#[test]
fn titlebar_assistive_activation_uses_the_normal_input_and_command_route() {
    let (_temporary, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    let preview = action_id(&mut app, PrimaryAction::UiPreview);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: preview,
            action: eui::SemanticsAction::Activate,
        });
    settle(&mut app, None);
    assert_eq!(
        app.editor_documents.active_ui_views().unwrap().mode(),
        UiAuthorMode::Preview
    );
    assert_eq!(action_id(&mut app, PrimaryAction::UiPreview), preview);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .project_revision,
        before.project_revision
    );
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before.document_revision
    );
    let design = action_id(&mut app, PrimaryAction::UiDesign);
    app.handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
    settle(&mut app, None);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: design,
            action: eui::SemanticsAction::Activate,
        });
    settle(&mut app, None);
    assert_eq!(
        app.editor_documents.active_ui_views().unwrap().mode(),
        UiAuthorMode::Preview
    );
}

fn ui_titlebar_fixture() -> (tempfile::TempDir, CellEditor) {
    let temp = tempfile::tempdir().unwrap();
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_product_user_state_provider_for_test(temp.path().join("user-state"));
    let project = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            temp.path().join("UI.cell").to_string_lossy().into_owned(),
        ));
    settle(&mut app, Some(project));
    (temp, app)
}

#[test]
fn titlebar_ui_all_tools_are_in_chrome_and_keep_view_changes_out_of_history() {
    let (_temp, mut app, _) = fixture();
    let first = create_asset(&mut app, ProjectAssetTemplate::Ui);
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, first);
    let size_id = action_id(&mut app, PrimaryAction::UiCanvasSize);
    app.declarative
        .runtime()
        .scene()
        .with_widget(size_id, |widget| {
            let semantics = widget.as_bounded_semantics().unwrap().semantics();
            assert_eq!(semantics.expanded, Some(false));
            assert!(semantics.label.unwrap().contains("全屏"));
        })
        .unwrap();
    let snapshot = app.project_controller.ui_snapshot().unwrap().clone();
    let tools = [
        PrimaryAction::UiDesign,
        PrimaryAction::UiPreview,
        PrimaryAction::UiLogic,
        PrimaryAction::UiSave,
        PrimaryAction::UiUndo,
        PrimaryAction::UiRedo,
        PrimaryAction::UiZoomOut,
        PrimaryAction::UiZoomIn,
        PrimaryAction::UiFit,
        PrimaryAction::UiCanvasSize,
    ];
    let title = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |w| {
            w.as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .region_bounds(WorkbenchRegion::TitleBar)
        })
        .unwrap();
    let canvas_id = app
        .author_views
        .canvas_widget_id(app.declarative.runtime().scene())
        .unwrap();
    let canvas = app
        .declarative
        .runtime()
        .scene()
        .with_widget(canvas_id, |w| w.bounds())
        .unwrap();
    let old_size = app
        .editor_documents
        .active_ui_views()
        .unwrap()
        .toolbar_state()
        .canvas_size_label;
    for tool in tools {
        let id = action_id(&mut app, tool);
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| w.bounds())
            .unwrap();
        assert!(bounds.min.y >= title.min.y && bounds.max.y <= title.max.y);
        assert!(bounds.max.y <= canvas.min.y);
        assert!(
            !app.editor_documents
                .canvas_point_available(&app.declarative, (bounds.min + bounds.max) * 0.5)
        );
        if matches!(
            tool,
            PrimaryAction::UiZoomOut
                | PrimaryAction::UiZoomIn
                | PrimaryAction::UiFit
                | PrimaryAction::UiCanvasSize
        ) {
            assert!(activate(&mut app, id));
        }
    }
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document_revision, snapshot.document_revision);
    assert_eq!(after.project_revision, snapshot.project_revision);
    assert_ne!(
        app.editor_documents
            .active_ui_views()
            .unwrap()
            .toolbar_state()
            .canvas_size_label,
        old_size
    );
    let stale = action_id(&mut app, PrimaryAction::UiCanvasSize);
    open(&mut app, second);
    let other_size = app
        .editor_documents
        .active_ui_views()
        .unwrap()
        .toolbar_state()
        .canvas_size_label;
    assert!(!activate(&mut app, stale));
    assert_eq!(
        app.editor_documents
            .active_ui_views()
            .unwrap()
            .toolbar_state()
            .canvas_size_label,
        other_size
    );
}

#[test]
fn ui_canvas_command_scroll_anchors_zoom_and_layout_bounds_are_view_state() {
    use winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, MouseScrollDelta, TouchPhase, WindowEvent},
    };
    let (_temporary, mut app) = ui_titlebar_fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let baseline = app.project_controller.ui_snapshot().unwrap().clone();
    let (bounds, initial_pan, scale) = app.author_views.preview_canvas_transform();
    let point = (bounds.min + bounds.max) * 0.5;
    assert!(app.author_views.canvas_point_available(point));
    let size = Vec2::new(1440., 1000.);
    let mut manager = input::InputManager::new();
    manager
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    manager.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
    });
    let scroll = WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., 40.)),
        phase: TouchPhase::Moved,
    };
    manager.handle_window_event(&scroll);
    let frame = manager.next_frame();
    app.process_input(&frame, size);
    let (_, pan, after_pan_scale) = app.author_views.preview_canvas_transform();
    assert_eq!(after_pan_scale, scale);
    assert_eq!(pan - initial_pan, Vec2::new(0., 40.));
    let delta = app.update(frame.ui(), size);
    app.process_frame(delta, size);
    let (bounds, pan, scale) = app.author_views.preview_canvas_transform();
    assert_eq!(
        pan - initial_pan,
        Vec2::new(0., 40.),
        "Wheel fallback must not pan twice"
    );
    let anchor = (point - bounds.min - pan) / scale;

    manager.handle_window_event(&WindowEvent::ModifiersChanged(
        winit::keyboard::ModifiersState::SUPER.into(),
    ));
    manager.handle_window_event(&scroll);
    let frame = manager.next_frame();
    app.process_input(&frame, size);
    let delta = app.update(frame.ui(), size);
    app.process_frame(delta, size);
    let (bounds, pan, zoomed) = app.author_views.preview_canvas_transform();
    assert!((zoomed - scale * (0.12_f32).exp()).abs() < 0.001);
    assert!(((point - bounds.min - pan) / zoomed - anchor).length() < 0.01);
    let bounds_toggle = action_id(&mut app, PrimaryAction::UiLayoutBounds);
    assert!(!app.author_views.toolbar_state().show_layout_bounds);
    assert!(activate(&mut app, bounds_toggle));
    assert!(app.author_views.toolbar_state().show_layout_bounds);
    assert!(activate(&mut app, bounds_toggle));
    assert!(!app.author_views.toolbar_state().show_layout_bounds);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document_revision, baseline.document_revision);
    assert_eq!(after.project_revision, baseline.project_revision);
}

#[test]
fn titlebar_ui_save_uses_existing_command_and_survives_reopen() {
    let (temp, mut app, blueprint) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, asset);
    let outcome = app.project_controller.ui_create_widget("Label", None);
    settle(&mut app, Some(outcome));
    let label = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|n| n.tag == "Label")
        .unwrap()
        .id;
    let outcome = app.project_controller.ui_select_node(label);
    settle(&mut app, Some(outcome));
    let outcome = app
        .project_controller
        .ui_set_property("attribute.font-size", SemanticValue::Text("29".into()));
    settle(&mut app, Some(outcome));
    let save = action_id(&mut app, PrimaryAction::UiSave);
    assert!(enabled(&app, save));
    assert!(activate(&mut app, save));
    #[cfg(feature = "memory-authoring-test")]
    assert!(
        app.project_controller.has_pending_publication(),
        "Session save must enter its publication lane before a later same-frame document action"
    );
    #[cfg(not(feature = "memory-authoring-test"))]
    assert!(
        app.project_controller.has_pending_operation(),
        "saving must enter ProjectSession before a later same-frame document action"
    );
    assert!(app.author_views.drain_actions().is_empty());
    // A later action in the same batch must not strand Save in the old view.
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: blueprint.to_string(),
        },
    });
    settle(&mut app, None);
    open(&mut app, asset);
    assert!(!app.project_controller.ui_snapshot().unwrap().dirty);
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    let outcome =
        app.project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut app, Some(outcome));
    open(&mut app, asset);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&label]
            .attributes["font-size"],
        "29"
    );
}

fn zoom_field_id(app: &mut CellEditor) -> WidgetId {
    app.sync_editor_titlebar();
    let toolbar = app.editor_titlebar.as_ref().unwrap().0;
    app.declarative
        .runtime()
        .scene()
        .with_widget(toolbar, |w| {
            w.as_any()
                .downcast_ref::<TitlebarToolbar>()
                .unwrap()
                .zoom_id()
                .unwrap()
        })
        .unwrap()
}

fn input_zoom(app: &mut CellEditor, percent: &str) {
    let id = zoom_field_id(app);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: id,
            action: eui::SemanticsAction::SetValue(percent.into()),
        });
    let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
    app.process_frame(frame, Vec2::new(1440., 1000.));
    let mut collector = input::UiInputCollector::default();
    collector.key_input(input::UiInputKey::Enter, true, false);
    let frame = app.update(
        &collector.next_frame_with_delta(None, 0.),
        Vec2::new(1440., 1000.),
    );
    app.process_frame(frame, Vec2::new(1440., 1000.));
    collector.key_input(input::UiInputKey::Enter, false, false);
    settle(app, None);
}

#[test]
fn titlebar_grouped_zoom_is_absolute_and_rejects_retired_document_input() {
    let (_temp, mut app, blueprint) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    for asset in [blueprint, ui] {
        open(&mut app, asset);
        let revision = if asset == blueprint {
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision
        } else {
            app.project_controller
                .ui_snapshot()
                .unwrap()
                .document_revision
        };
        input_zoom(&mut app, "175%");
        let actual = if asset == blueprint {
            app.blueprint_views.zoom_factor()
        } else {
            app.editor_documents
                .active_ui_views()
                .unwrap()
                .zoom_factor()
        };
        assert!((actual - 1.75).abs() < 0.001, "actual={actual}");
        let after = if asset == blueprint {
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document_revision
        } else {
            app.project_controller
                .ui_snapshot()
                .unwrap()
                .document_revision
        };
        assert_eq!(after, revision);
        input_zoom(&mut app, "not-a-number");
        let actual = if asset == blueprint {
            app.blueprint_views.zoom_factor()
        } else {
            app.editor_documents
                .active_ui_views()
                .unwrap()
                .zoom_factor()
        };
        assert!((actual - 1.75).abs() < 0.001);
    }
    let retired = zoom_field_id(&mut app);
    open(&mut app, blueprint);
    assert!(
        !app.handle_editor_titlebar_action(
            &UiAction::new(retired, UiActionKind::Submitted)
                .with_value(eui::UiActionValue::Text("250%".into()))
        )
    );
    assert!((app.blueprint_views.zoom_factor() - 1.75).abs() < 0.001);
}

#[test]
fn titlebar_ui_defaults_fullscreen_and_history_buttons_use_project_history() {
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    assert_eq!(
        app.editor_documents
            .active_ui_views()
            .unwrap()
            .canvas_size_mode(),
        ui_editor_frontend::author_view::UiCanvasSizeMode::Fullscreen
    );
    let outcome = app.project_controller.ui_create_widget("Label", None);
    settle(&mut app, Some(outcome));
    let count = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .len();
    let undo = action_id(&mut app, PrimaryAction::UiUndo);
    assert!(enabled(&app, undo));
    assert!(activate(&mut app, undo));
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
        count - 1
    );
    let redo = action_id(&mut app, PrimaryAction::UiRedo);
    assert!(enabled(&app, redo));
    assert!(activate(&mut app, redo));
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
        count
    );
    let fit = action_id(&mut app, PrimaryAction::UiFit);
    input_zoom(&mut app, "200%");
    assert!(activate(&mut app, fit));
    settle(&mut app, None);
    assert!(
        (app.editor_documents
            .active_ui_views()
            .unwrap()
            .zoom_factor()
            - 1.)
            .abs()
            < 0.001
    );
}

fn ui_field_input(app: &mut CellEditor, wanted: &str) -> WidgetId {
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
                .with_widget(label, |widget| {
                    (widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == wanted)
                        .then_some(input)
                })
                .flatten()
        })
        .expect("UI Inspector text field")
}

#[test]
fn titlebar_ui_logic_navigation_is_view_only_and_retires_surface_zoom_leases() {
    use ui_editor_frontend::author_view::UiAuthorSurface;
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let snapshot = app.project_controller.ui_snapshot().unwrap();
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
    let graph = app
        .project_controller
        .ui_behavior_graph("ui.mount", None)
        .expect("created full graph identity");
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let second_intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project: snapshot.project,
        asset: ui,
        project_revision: snapshot.project_revision,
        root: snapshot.document.as_ref().unwrap().root,
        revision: snapshot.document_revision,
        target: None,
        host_event: "ui.unmount".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let outcome = app
        .project_controller
        .ui_ensure_event_handler(&second_intent);
    settle(&mut app, Some(outcome));
    let second_graph = super::graph_navigation_tests::create_empty_graph(&mut app);
    app.project_controller.select_blueprint_graph_target(graph);
    app.refresh_scene_ui();
    settle(&mut app, None);
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    let views = app.editor_documents.active_ui_views().unwrap();
    views.set_zoom_factor(1.4);
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    let old_zoom = zoom_field_id(&mut app);
    let layout_owner = app.editor_titlebar.as_ref().unwrap().1.clone();
    let logic = action_id(&mut app, PrimaryAction::UiLogic);
    assert!(activate(&mut app, logic));
    settle(&mut app, None);
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
    assert!(app.author_surface_is_blueprint());
    assert_eq!(views.mode(), UiAuthorMode::Preview);
    assert_ne!(app.editor_titlebar.as_ref().unwrap().1, layout_owner);
    assert!(matches!(&app.editor_titlebar.as_ref().unwrap().1,
        crate::titlebar_toolbar::ToolbarOwner::Document { kind: EditorKind::Ui, graph: Some(graph), ui_surface: Some(UiAuthorSurface::Logic), .. }
        if *graph == app.project_controller.blueprint_graph_target().unwrap()));
    let toolbar = app.editor_titlebar.as_ref().unwrap().0;
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(toolbar, |widget| {
                let toolbar = widget.as_any().downcast_ref::<TitlebarToolbar>().unwrap();
                toolbar.action_id(PrimaryAction::UiCanvasSize).is_none()
                    && toolbar.action_id(PrimaryAction::UiPreview).is_none()
            })
            .unwrap()
    );
    assert!(
        !app.handle_editor_titlebar_action(
            &UiAction::new(old_zoom, UiActionKind::Submitted)
                .with_value(eui::UiActionValue::Text("250%".into()))
        )
    );
    input_zoom(&mut app, "175%");
    assert!((app.blueprint_views.zoom_factor() - 1.75).abs() < 0.001);
    assert!((views.zoom_factor() - 1.4).abs() < 0.001);
    let retired_graph_zoom = zoom_field_id(&mut app);
    assert!(
        app.project_controller
            .select_blueprint_graph_target(second_graph)
    );
    app.sync_editor_titlebar();
    assert!(
        !app.handle_editor_titlebar_action(
            &UiAction::new(retired_graph_zoom, UiActionKind::Submitted)
                .with_value(eui::UiActionValue::Text("300%".into()))
        )
    );
    app.refresh_scene_ui();
    settle(&mut app, None);
    assert!(matches!(&app.editor_titlebar.as_ref().unwrap().1,
        crate::titlebar_toolbar::ToolbarOwner::Document { graph: Some(target), .. } if *target == second_graph));
    let logic_zoom = zoom_field_id(&mut app);
    let layout = action_id(&mut app, PrimaryAction::UiDesign);
    assert!(activate(&mut app, layout));
    settle(&mut app, None);
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Layout));
    assert!(!app.author_surface_is_blueprint());
    assert_eq!(
        views.mode(),
        UiAuthorMode::Preview,
        "surface navigation preserves the preview dimension"
    );
    assert!(
        !app.handle_editor_titlebar_action(
            &UiAction::new(logic_zoom, UiActionKind::Submitted)
                .with_value(eui::UiActionValue::Text("250%".into()))
        )
    );
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document, before.document);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.dirty, before.dirty);
}

fn exercise_ui_surface_focus_transition(accessibility: bool, edited: bool) {
    use ui_editor_frontend::author_view::UiAuthorSurface;
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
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
    let field = ui_field_input(&mut app, "名称");
    let before = app.project_controller.ui_snapshot().unwrap().clone();
    let size = Vec2::new(1440., 1000.);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: field,
            action: if edited {
                eui::SemanticsAction::SetValue("Unconfirmed surface draft".into())
            } else {
                eui::SemanticsAction::Focus
            },
        });
    let frame = app.update(&Default::default(), size);
    app.process_frame(frame, size);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
    );
    assert!(!app.project_controller.has_pending_operation());
    let logic = action_id(&mut app, PrimaryAction::UiLogic);
    if accessibility {
        app.declarative
            .runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: logic,
                action: eui::SemanticsAction::Activate,
            });
        let frame = app.update(&Default::default(), size);
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.source == field && action.kind == UiActionKind::Submitted),
            "surface accessibility activation must not confirm a field"
        );
        app.process_frame(frame, size);
    } else {
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(logic, |w| w.bounds())
            .unwrap();
        let mut pointer = input::UiInputCollector::default();
        pointer.pointer_moved((bounds.min + bounds.max) * 0.5);
        pointer.primary_pressed();
        let frame = app.update(&pointer.next_frame_with_delta(None, 0.), size);
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.source == field && action.kind == UiActionKind::Submitted),
            "surface pointer press must not confirm a field"
        );
        app.process_frame(frame, size);
        pointer.primary_released();
        let frame = app.update(&pointer.next_frame_with_delta(None, 0.), size);
        app.process_frame(frame, size);
    }
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
    let frame = app.update(&Default::default(), size);
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == field && action.kind == UiActionKind::Submitted)
    );
    app.process_frame(frame, size);
    settle(&mut app, None);
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    settle(&mut app, None);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document, before.document);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.project_revision, before.project_revision);
}

#[test]
fn titlebar_ui_surface_switch_cancels_field_before_blur_without_submission() {
    for accessibility in [false, true] {
        exercise_ui_surface_focus_transition(accessibility, true);
    }
}
#[test]
fn titlebar_ui_surface_switch_accepts_idle_focus_without_author_changes() {
    for accessibility in [false, true] {
        exercise_ui_surface_focus_transition(accessibility, false);
    }
}

#[test]
fn titlebar_ui_surface_switch_preserves_a_dispatched_field_write() {
    use ui_editor_frontend::author_view::UiAuthorSurface;
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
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
    let field = ui_field_input(&mut app, "名称");
    let before = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let size = Vec2::new(1440., 1000.);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(field);
    let frame = app.update(&Default::default(), size);
    app.process_frame(frame, size);
    assert!(!app.project_controller.has_pending_operation());
    // process_frame also polls receipts after dispatch. Hold the real writer so
    // this test exercises a late Applied across the surface switch regardless
    // of worker speed; merely submitting a field does not guarantee Pending.
    let release_writer = app.project_controller.pause_writer_for_test();
    let mut frame = eui::UiFrame::default();
    frame
        .actions
        .push(
            UiAction::new(field, UiActionKind::Submitted).with_value(eui::UiActionValue::Text(
                "Pending across author surface".into(),
            )),
        );
    app.process_frame(frame, size);
    assert!(app.project_controller.has_pending_operation());
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before
    );
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
    assert!(
        app.project_controller.has_pending_operation(),
        "surface switch must not discard the dispatched request"
    );
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before
    );
    release_writer.send(()).unwrap();
    settle(&mut app, None);
    let after = app.project_controller.ui_snapshot().unwrap();
    assert_eq!(after.document_revision, before + 1);
    assert_eq!(
        after.document.as_ref().unwrap().nodes[&root].name,
        "Pending across author surface"
    );
    app.set_ui_author_surface(UiAuthorSurface::Layout).unwrap();
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before + 1
    );
}

#[test]
fn titlebar_ui_logic_save_and_history_keep_the_ui_asset_owner() {
    use ui_editor_frontend::author_view::UiAuthorSurface;
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let outcome = app.project_controller.ui_create_widget("Label", None);
    settle(&mut app, Some(outcome));
    let count = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .len();
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    let undo = action_id(&mut app, PrimaryAction::UiUndo);
    assert!(enabled(&app, undo));
    assert!(activate(&mut app, undo));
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
        count - 1
    );
    let redo = action_id(&mut app, PrimaryAction::UiRedo);
    assert!(activate(&mut app, redo));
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
        count
    );
    let save = action_id(&mut app, PrimaryAction::UiSave);
    assert!(enabled(&app, save));
    let target = app.project_controller.ui_snapshot().unwrap().clone();
    assert!(activate(&mut app, save));
    assert!(
        app.author_views.drain_actions().is_empty(),
        "Save drains the revision-bound author intent synchronously"
    );
    assert!(
        app.project_controller.has_pending_publication(),
        "Logic Save must enter the actual publication lane: project={} asset={} revision={} cursor={:?} status={}",
        target.project,
        target.asset,
        target.document_revision,
        target.edit_cursor,
        app.project_controller.ui_status()
    );
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.active_document(),
        Some((ui, EditorKind::Ui))
    );
    assert!(!app.project_controller.ui_snapshot().unwrap().dirty);
    assert_eq!(app.ui_author_surface(), Some(UiAuthorSurface::Logic));
}

#[test]
fn titlebar_preview_rejects_a_real_field_draft_and_keeps_the_candidate() {
    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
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
    let field = ui_field_input(&mut app, "名称");
    let before = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    let size = Vec2::new(1440., 1000.);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: field,
            action: eui::SemanticsAction::SetValue("Keep this unconfirmed candidate".into()),
        });
    let frame = app.update(&Default::default(), size);
    app.process_frame(frame, size);
    let preview = action_id(&mut app, PrimaryAction::UiPreview);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target: preview,
            action: eui::SemanticsAction::Activate,
        });
    let frame = app.update(&Default::default(), size);
    assert!(
        !frame
            .actions
            .iter()
            .any(|action| action.source == field && action.kind == UiActionKind::Submitted)
    );
    app.process_frame(frame, size);
    assert_eq!(
        app.editor_documents.active_ui_views().unwrap().mode(),
        UiAuthorMode::Design
    );
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(field)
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
        "Keep this unconfirmed candidate"
    );
    assert_eq!(
        app.project_controller
            .ui_snapshot()
            .unwrap()
            .document_revision,
        before
    );
    assert!(!app.project_controller.has_pending_operation());
    assert!(
        app.preview_error.is_none(),
        "UI preview feedback must not poison Scene preview state"
    );
}

#[test]
fn stopping_run_workspace_restores_a_matching_author_document_owner() {
    let (_temp, mut app, first) = fixture();
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, second);
    open(&mut app, first);
    install_delayed_graph(&mut app);
    let run = action_id(&mut app, PrimaryAction::BlueprintRun);
    assert!(activate(&mut app, run));
    wait_graph_trial(&mut app);
    open(&mut app, second);
    open(&mut app, first);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<eui_components::Workbench>()
                .unwrap()
                .has_exclusive_body())
            .unwrap()
    );
    let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
    app.process_frame(frame, Vec2::new(1440., 1000.));
    let stop = action_id(&mut app, PrimaryAction::ApplicationStop);
    assert!(activate(&mut app, stop));
    settle(&mut app, None);
    let active = app
        .editor_documents
        .active_titlebar_document(&app.declarative)
        .expect("visible author tab and controller must agree after stopping runtime workspace");
    assert_eq!(
        app.project_controller.active_document(),
        Some((active.1, active.2))
    );
}

#[test]
fn stopping_run_preserves_a_dispatched_author_command_and_restores_its_owner() {
    let (_temp, mut app, first) = fixture();
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, second);
    open(&mut app, first);
    install_delayed_graph(&mut app);
    let run = action_id(&mut app, PrimaryAction::BlueprintRun);
    assert!(activate(&mut app, run));
    wait_graph_trial(&mut app);
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .len();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    // This is the same formal author intent used by a concurrent authorized Command caller.
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: NodeTemplate::Float,
            position: Vec2::new(200., 200.),
        },
    });
    assert!(app.project_controller.has_pending_author_operation());
    let stop = action_id(&mut app, PrimaryAction::ApplicationStop);
    assert!(activate(&mut app, stop));
    assert!(
        app.project_controller.has_pending_author_operation(),
        "Stop must leave the accepted write and its exact receipt consumable"
    );
    let active = app
        .editor_documents
        .active_titlebar_document(&app.declarative)
        .expect("pending author's tab is restored");
    assert_eq!(active.1, first);
    settle(&mut app, None);
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.asset, first);
    assert_eq!(after.document.nodes.len(), before + 1);
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn titlebar_ui_logic_exposes_blueprint_trial_and_maximize_and_opens_graph_trial_canvas() {
    use ui_editor_frontend::author_view::UiAuthorSurface;

    let (_temp, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let snapshot = app.project_controller.ui_snapshot().unwrap();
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

    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);

    let run = action_id(&mut app, PrimaryAction::BlueprintRun);
    let stop = action_id(&mut app, PrimaryAction::BlueprintStop);
    let maximize = action_id(&mut app, PrimaryAction::BlueprintMaximize);
    assert!(enabled(&app, run), "UI 逻辑视图应启用试跑当前图按钮");
    assert!(!enabled(&app, stop), "未试跑时停止试跑按钮应禁用");
    assert!(enabled(&app, maximize), "UI 逻辑视图应启用蓝图全屏按钮");

    assert!(activate(&mut app, run));
    wait_graph_trial(&mut app);
    assert!(
        app.application_run_ui.graph_trial_canvas.is_some(),
        "UI 内嵌蓝图试跑应打开可视化调试画布"
    );
    assert!(app.application_run_ui.graph_trial_canvas_visible());
    let show_runtime = action_id(&mut app, PrimaryAction::GraphTrialShowRuntime);
    assert!(enabled(&app, show_runtime));

    let stop_run = action_id(&mut app, PrimaryAction::ApplicationStop);
    assert!(activate(&mut app, stop_run));
    settle(&mut app, None);
    assert!(!app.application_run_ui.running());
}
