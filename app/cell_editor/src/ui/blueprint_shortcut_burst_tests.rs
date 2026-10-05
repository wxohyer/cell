//! Short platform key chords retain their meaning when all edges arrive in one frame.
use super::blueprint_tests::{fixture, settle};
use super::*;
use input::{InputEvent, InputManager};
use winit::{event::ElementState, keyboard::KeyCode};

fn manager() -> InputManager {
    let mut manager = InputManager::new();
    manager
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    manager
}

fn send(manager: &mut InputManager, key: KeyCode, state: ElementState) {
    manager.handle_input_event(InputEvent::keyboard(key, state));
}

fn quick_chord(manager: &mut InputManager, modifier: KeyCode) {
    send(manager, modifier, ElementState::Pressed);
    send(manager, KeyCode::Space, ElementState::Pressed);
    send(manager, KeyCode::Space, ElementState::Released);
    send(manager, modifier, ElementState::Released);
}

#[test]
fn blueprint_maximize_quick_command_space_chord_survives_all_edges_in_one_frame() {
    for modifier in [KeyCode::ControlLeft, KeyCode::SuperLeft] {
        let mut manager = manager();
        quick_chord(&mut manager, modifier);
        let frame = manager.next_frame();
        assert!(!frame.active("shortcut.command"));
        assert_eq!(
            CellEditorCommandRegistry::new().triggered_command(&frame),
            Some(CellEditorCommand::BlueprintMaximize),
            "{modifier:?}: short chord must survive release before frame sampling; space_run={}, maximize={}",
            frame.just_triggered("blueprint.run"),
            frame.just_triggered("view.blueprint-maximize")
        );
        assert!(
            !manager
                .next_frame()
                .just_triggered("view.blueprint-maximize"),
            "the burst is delivered once"
        );
    }
}

#[test]
fn blueprint_maximize_modifier_then_unmodified_space_is_not_a_chord_in_the_same_frame() {
    let mut manager = manager();
    send(&mut manager, KeyCode::ControlLeft, ElementState::Pressed);
    send(&mut manager, KeyCode::ControlLeft, ElementState::Released);
    send(&mut manager, KeyCode::Space, ElementState::Pressed);
    send(&mut manager, KeyCode::Space, ElementState::Released);
    let frame = manager.next_frame();
    assert!(frame.just_triggered("blueprint.run"));
    assert!(
        !frame.just_triggered("view.blueprint-maximize"),
        "two non-overlapping taps must not become a chord merely because both started in one frame"
    );
}

#[test]
fn blueprint_maximize_short_chord_toggles_the_app_without_starting_a_graph() {
    let (_temporary, mut app, _) = fixture();
    let canvas = app.blueprint_views.canvas_geometry().unwrap().widget;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(canvas);
    settle(&mut app, None);
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        Some(canvas)
    );
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let history = app.project_controller.history_state_for_test();
    let mut manager = manager();
    quick_chord(&mut manager, KeyCode::ControlLeft);
    let frame = manager.next_frame();
    app.process_input(&frame, Vec2::new(1440., 1000.));
    assert!(
        app.application_run_ui.preparing.is_none(),
        "Ctrl+Space must not be dispatched as a naked Space graph trial"
    );
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.workbench, |w| w
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .editor_maximized())
            .unwrap()
    );
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.dirty, before.dirty);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}
