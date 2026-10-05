//! Blueprint focus mode is temporary presentation, never a work or saved-layout edit.
use super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use eui::Widget;
use eui_components::{
    ViewDropDirection, WorkbenchLayoutState, WorkbenchViewGrid, WorkbenchViewGridState,
};
use input::{InputEvent, InputManager};
use winit::{event::ElementState, keyboard::KeyCode};

const SIZE: Vec2 = Vec2::new(1440., 1000.);

fn maximized(app: &CellEditor) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .editor_maximized()
        })
        .unwrap()
}

fn saved_layout(app: &CellEditor) -> (WorkbenchLayoutState, WorkbenchViewGridState) {
    let scene = app.declarative.runtime().scene();
    (
        scene
            .with_widget(app.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap(),
        scene
            .with_widget(app.editor_documents.tabs, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<WorkbenchViewGrid>()
                    .unwrap()
                    .snapshot()
            })
            .unwrap(),
    )
}

fn regions(app: &CellEditor) -> Vec<math::Rect> {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            [
                WorkbenchRegion::Editor,
                WorkbenchRegion::PrimarySideBar,
                WorkbenchRegion::SecondarySideBar,
                WorkbenchRegion::Panel,
                WorkbenchRegion::StatusBar,
            ]
            .into_iter()
            .map(|region| workbench.region_bounds(region))
            .collect()
        })
        .unwrap()
}

fn author_state(
    app: &CellEditor,
) -> (
    blueprint_editor::BlueprintDefinition,
    cell_project::ProjectRevision,
    u64,
    bool,
    cell_project::ProjectHistoryState,
) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    (
        snapshot
            .author_definition
            .as_ref()
            .unwrap()
            .as_ref()
            .clone(),
        snapshot.project_revision,
        snapshot.document_revision,
        snapshot.dirty,
        app.project_controller.history_state_for_test(),
    )
}

fn drive(app: &mut CellEditor, manager: &mut InputManager) {
    let frame = manager.next_frame();
    app.process_input(&frame, SIZE);
    let ui = app.update(frame.ui(), SIZE);
    app.process_frame(ui, SIZE);
}

fn focus_canvas(app: &mut CellEditor) {
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    settle(app, None);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
}

#[test]
fn blueprint_maximize_command_space_toggles_without_running_or_changing_author_and_saved_layout() {
    for modifier in [KeyCode::SuperLeft, KeyCode::ControlLeft] {
        let (_temporary, mut app, _) = fixture();
        focus_canvas(&mut app);
        let before_author = author_state(&app);
        let before_layout = saved_layout(&app);
        let before_regions = regions(&app);
        let mut manager = InputManager::new();
        manager
            .apply_config(CellEditorCommandRegistry::new().input_config())
            .unwrap();
        manager.handle_input_event(InputEvent::keyboard(modifier, ElementState::Pressed));
        manager.handle_input_event(InputEvent::keyboard(KeyCode::Space, ElementState::Pressed));
        drive(&mut app, &mut manager);
        assert!(maximized(&app), "{modifier:?}");
        assert!(app.application_run_ui.preparing.is_none());
        assert!(
            app.application_run_ui.shared.borrow().is_none(),
            "focus mode must not start a graph trial"
        );
        assert_eq!(author_state(&app), before_author);
        assert_eq!(
            saved_layout(&app),
            before_layout,
            "focus mode must not leak into persisted layout preferences"
        );
        assert!(regions(&app)[0].width() > before_regions[0].width());
        for region in &regions(&app)[1..] {
            assert!(region.width() == 0. || region.height() == 0.);
        }
        // A held binding must not flip back on an idle frame.
        drive(&mut app, &mut manager);
        assert!(maximized(&app));
        manager.handle_input_event(InputEvent::keyboard(KeyCode::Space, ElementState::Released));
        drive(&mut app, &mut manager);
        manager.handle_input_event(InputEvent::keyboard(KeyCode::Space, ElementState::Pressed));
        drive(&mut app, &mut manager);
        assert!(!maximized(&app));
        assert_eq!(regions(&app), before_regions);
        assert_eq!(saved_layout(&app), before_layout);
        assert_eq!(author_state(&app), before_author);
        assert!(app.application_run_ui.shared.borrow().is_none());
    }
}

#[test]
fn blueprint_maximize_keeps_split_layout_and_each_document_identity_on_restore() {
    let (_temporary, mut app, first) = fixture();
    let second = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, second);
    let second_key = format!(
        "{}/{second}",
        app.project_controller.current_project_id().unwrap()
    );
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.editor_documents.tabs,
        |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<WorkbenchViewGrid>()
                .unwrap();
            assert!(grid.split_group("main", "right", ViewDropDirection::Right, 0.37));
            assert!(grid.move_view(&second_key, "right", 0));
        },
    );
    app.with_workbench_mut(|workbench| {
        let mut layout = workbench.snapshot();
        layout.primary_side = eui_components::WorkbenchSide::Right;
        layout.panel_position = eui_components::WorkbenchPanelPosition::Left;
        layout.primary_side_bar_size = 217.;
        layout.secondary_side_bar_size = 183.;
        layout.panel_size = 194.;
        layout.centered_layout = true;
        workbench.restore(&layout);
    });
    settle(&mut app, None);
    let before = saved_layout(&app);
    let before_author = author_state(&app);
    app.toggle_blueprint_maximize();
    settle(&mut app, None);
    assert!(maximized(&app));
    assert_eq!(saved_layout(&app), before);
    app.toggle_blueprint_maximize();
    settle(&mut app, None);
    assert!(!maximized(&app));
    assert_eq!(saved_layout(&app), before);
    assert_eq!(author_state(&app), before_author);
    assert_eq!(
        app.project_controller.active_document(),
        Some((second, EditorKind::Blueprint))
    );
    open(&mut app, first);
    assert_eq!(
        app.project_controller.active_document(),
        Some((first, EditorKind::Blueprint))
    );
}

#[test]
fn blueprint_maximize_rejects_focused_text_and_same_batch_modal_commands() {
    let (_temporary, mut app, _) = fixture();
    let input = eui::TextInput::new();
    let field = input.id();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.workbench, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Workbench>()
                .unwrap()
                .set_command_center(Some(Box::new(input)));
        });
    settle(&mut app, None);
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(field);
    settle(&mut app, None);
    assert!(app.text_editor_focused());
    assert!(app.execute_command_id("view.blueprint-maximize"));
    assert!(!maximized(&app));
    focus_canvas(&mut app);
    let before = author_state(&app);
    // The modal can become visible earlier in this action batch, before a frame
    // installs its overlay focus scope. A stale enabled menu must still be safe.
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
    app.execute_command_id("view.blueprint-maximize");
    assert!(!maximized(&app));
    assert_eq!(author_state(&app), before);
}

#[test]
fn blueprint_maximize_retires_on_document_and_project_switch() {
    let (_temporary, mut app, first) = fixture();
    let second = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, first);
    let before = author_state(&app);
    app.toggle_blueprint_maximize();
    settle(&mut app, None);
    assert!(maximized(&app));
    open(&mut app, second);
    assert!(
        !maximized(&app),
        "another author document must retire the original focus-mode lease"
    );
    open(&mut app, first);
    assert_eq!(author_state(&app), before);
    app.toggle_blueprint_maximize();
    settle(&mut app, None);
    assert!(maximized(&app));
    let project = tempfile::tempdir().unwrap();
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    assert!(!maximized(&app));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            project
                .path()
                .join("other.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    assert!(!maximized(&app));
}
