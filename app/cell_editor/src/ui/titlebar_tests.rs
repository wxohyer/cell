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
