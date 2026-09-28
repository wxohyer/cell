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
    let begin = create_node(app, NodeTemplate::BeginPlay);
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

#[test]
fn titlebar_blueprint_runs_and_stops_the_existing_runtime_without_author_changes() {
    let (_temporary, mut app, _) = fixture();
    install_delayed_graph(&mut app);
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let run = action_id(&mut app, PrimaryAction::BlueprintRun);
    let stop = action_id(&mut app, PrimaryAction::BlueprintStop);
    assert!(enabled(&app, run));
    assert!(!enabled(&app, stop));
    assert!(activate(&mut app, run));
    assert!(
        app.blueprint_run.is_running(),
        "{}",
        app.blueprint_run.status()
    );
    assert!(!enabled(&app, run));
    assert!(enabled(&app, stop));
    assert_eq!(
        action_id(&mut app, PrimaryAction::BlueprintRun),
        run,
        "state updates retain button identity"
    );
    assert!(activate(&mut app, stop));
    app.sync_blueprint_runtime(6.);
    assert!(!app.blueprint_run.is_running());
    assert!(app.blueprint_run.status().contains("已终止"));
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(before.project_revision, after.project_revision);
    assert_eq!(before.document_revision, after.document_revision);
    assert_eq!(before.dirty, after.dirty);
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
    assert!(!app.blueprint_run.is_running());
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
    assert!(!app.blueprint_run.is_running());
    assert!(activate(&mut app, new_run));
    assert!(
        app.blueprint_run.is_running(),
        "{}",
        app.blueprint_run.status()
    );
    let stop = action_id(&mut app, PrimaryAction::BlueprintStop);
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
    assert!(!app.blueprint_run.is_running());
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
    assert!(!app.blueprint_run.is_running());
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
    assert!(!app.blueprint_run.is_running());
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

#[test]
fn titlebar_ui_all_tools_are_in_chrome_and_keep_view_changes_out_of_history() {
    let (_temp, mut app, _) = fixture();
    let first = create_asset(&mut app, ProjectAssetTemplate::Ui);
    let second = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, first);
    let snapshot = app.project_controller.ui_snapshot().unwrap().clone();
    let tools = [
        PrimaryAction::UiDesign,
        PrimaryAction::UiPreview,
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
