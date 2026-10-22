use super::*;
use eui::{Checkbox, SemanticsAction, SemanticsActionRequest};

fn state(app: &UiShowcase, name: &str) -> (bool, bool, bool) {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.declarative.output().id(name).unwrap(), |w| {
            let c = w.as_any().downcast_ref::<Checkbox>().unwrap();
            (c.is_checked(), c.is_indeterminate(), c.is_enabled())
        })
        .unwrap()
}
fn setup() -> UiShowcase {
    let mut app = UiShowcase::build();
    app.navigate(4, "Data Entry");
    pump(&mut app);
    app
}
fn pump(app: &mut UiShowcase) {
    let frame = app.declarative.runtime_mut().update(INITIAL_SIZE);
    app.process_frame(frame, INITIAL_SIZE);
}
fn activate(app: &mut UiShowcase, name: &str) {
    let id = app.declarative.output().id(name).unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::Activate,
        });
    pump(app);
    pump(app);
}
fn assert_options(app: &UiShowcase, values: [bool; 3]) {
    for (key, value) in ["apple", "pear", "orange"].into_iter().zip(values) {
        assert_eq!(
            app.declarative.view_model().get(&format!("checkbox.{key}")),
            Some(&UiValue::Bool(value))
        );
        assert_eq!(state(app, &format!("checkbox-demo-{key}")).0, value);
        assert_eq!(state(app, &format!("checkbox-demo-column-{key}")).0, value);
    }
}
#[test]
fn checkbox_demo_runtime_activation_updates_master_and_both_bound_layouts() {
    let mut app = setup();
    assert_options(&app, [true, false, true]);
    assert_eq!(state(&app, "checkbox-demo-all"), (false, true, true));
    activate(&mut app, "checkbox-demo-all");
    assert_options(&app, [true, true, true]);
    assert_eq!(state(&app, "checkbox-demo-all"), (true, false, true));
    activate(&mut app, "checkbox-demo-all");
    assert_options(&app, [false, false, false]);
    assert_eq!(state(&app, "checkbox-demo-all"), (false, false, true));
    activate(&mut app, "checkbox-demo-column-pear");
    assert_options(&app, [false, true, false]);
    assert_eq!(state(&app, "checkbox-demo-all"), (false, true, true));
    activate(&mut app, "checkbox-demo-group-disabled");
    assert!(!state(&app, "checkbox-demo-all").2);
    activate(&mut app, "checkbox-demo-all");
    activate(&mut app, "checkbox-demo-apple");
    assert_options(&app, [false, true, false]);
    activate(&mut app, "checkbox-demo-group-disabled");
    activate(&mut app, "checkbox-demo-all");
    assert_options(&app, [true, true, true]);
}
#[test]
fn checkbox_demo_real_input_and_external_controls_keep_boolean_mirror_synchronized() {
    let mut app = setup();
    let id = app
        .declarative
        .output()
        .id("checkbox-demo-controlled")
        .unwrap();
    let b = app
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |w| w.bounds())
        .unwrap();
    let p = Vec2::new(b.max.x - 4., (b.min.y + b.max.y) * 0.5);
    let rt = app.declarative.runtime_mut();
    rt.pointer_moved(p);
    rt.pointer_pressed();
    rt.pointer_released();
    pump(&mut app);
    pump(&mut app);
    assert_eq!(state(&app, "checkbox-demo-controlled").0, false);
    assert_eq!(state(&app, "checkbox-demo-mirror").0, false);
    assert_eq!(
        app.declarative.view_model().get("checkbox.controlled"),
        Some(&UiValue::Bool(false))
    );
    activate(&mut app, "checkbox-demo-host-check");
    assert!(state(&app, "checkbox-demo-controlled").0);
    assert!(state(&app, "checkbox-demo-mirror").0);
    activate(&mut app, "checkbox-demo-host-disabled");
    activate(&mut app, "checkbox-demo-controlled");
    assert!(state(&app, "checkbox-demo-controlled").0);
    activate(&mut app, "checkbox-demo-host-check");
    assert!(!state(&app, "checkbox-demo-controlled").0);
    assert!(!state(&app, "checkbox-demo-mirror").0);
    activate(&mut app, "checkbox-demo-host-disabled");
    activate(&mut app, "checkbox-demo-controlled");
    assert!(state(&app, "checkbox-demo-mirror").0);
}

#[test]
fn checkbox_demo_long_label_receives_space_for_wrapped_text() {
    let app = setup();
    let id = app.declarative.output().id("checkbox-demo-long").unwrap();
    app.declarative.runtime().scene().with_widget(id, |w| {
        let natural = w.measure(eui::LayoutConstraints::loose(Vec2::new(
            w.bounds().width(),
            1000.,
        )));
        assert!(
            w.bounds().height() + 0.01 >= natural.y,
            "actual long-label slot {:?} is lower than constrained measured {natural:?}",
            w.bounds()
        );
    });
}

#[test]
fn checkbox_demo_tab_moves_to_next_checkbox_before_space_commit() {
    use input::{UiInputCollector, UiInputKey};
    let mut app = setup();
    let id = app.declarative.output().id("checkbox-demo-basic").unwrap();
    let b = app
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |w| w.bounds())
        .unwrap();
    let p = Vec2::new(b.max.x - 4., (b.min.y + b.max.y) * 0.5);
    let rt = app.declarative.runtime_mut();
    rt.pointer_moved(p);
    rt.pointer_pressed();
    rt.pointer_released();
    pump(&mut app);
    let mut input = UiInputCollector::default();
    for (key, pressed) in [
        (UiInputKey::Tab, true),
        (UiInputKey::Tab, false),
        (UiInputKey::Space, true),
        (UiInputKey::Space, false),
    ] {
        input.key_input(key, pressed, false);
        let frame = app
            .declarative
            .runtime_mut()
            .update_with_input(INITIAL_SIZE, &input.next_frame_with_delta(None, 0.));
        app.process_frame(frame, INITIAL_SIZE);
    }
    assert!(
        state(&app, "checkbox-demo-basic").0,
        "Tab must leave the clicked basic checkbox"
    );
    assert!(
        !state(&app, "checkbox-demo-checked").0,
        "next checked checkbox receives Space"
    );
}

#[test]
fn showcase_input_manager_does_not_consume_tab_while_console_is_closed() {
    use input::{InputEvent, InputManager};
    use winit::{event::ElementState, keyboard::KeyCode};
    let mut manager = InputManager::new();
    manager.apply_config(UiShowcase::input_config()).unwrap();
    // This is the same Context decision queried by handle_window_event before
    // it forwards a Winit keyboard event to the UI collector.
    let consumed =
        manager.handle_input_event(InputEvent::keyboard(KeyCode::Tab, ElementState::Pressed));
    let frame = manager.next_frame_with_delta(0.);
    assert!(
        !consumed,
        "closed console globally swallowed Tab before the UI collector; completion action={}",
        frame.just_triggered("accept-console-completion")
    );
    manager.handle_input_event(InputEvent::keyboard(KeyCode::Tab, ElementState::Released));
}

#[test]
fn console_tab_completion_uses_focused_widget_without_global_tab_shortcut() {
    use input::{UiInputCollector, UiInputKey};
    let mut app = setup();
    app.set_console_open(true);
    app.with_console_drawer_mut(|drawer| drawer.set_command_text("ui.frame f"));
    app.refresh_console_suggestions();
    pump(&mut app);
    let focused = app.declarative.runtime().scene().focused_widget();
    assert!(focused.is_some());
    let mut input = UiInputCollector::default();
    input.key_input(UiInputKey::Tab, true, false);
    let frame = app
        .declarative
        .runtime_mut()
        .update_with_input(INITIAL_SIZE, &input.next_frame_with_delta(None, 0.));
    app.process_frame(frame, INITIAL_SIZE);
    assert_eq!(
        app.with_console_drawer_mut(|drawer| drawer.command_text().to_owned())
            .as_deref(),
        Some("ui.frame fixed 30")
    );
    assert_eq!(
        app.declarative.runtime().scene().focused_widget(),
        focused,
        "completion keeps command input focused"
    );
}

#[test]
fn checkbox_demo_batched_pointer_clicks_preserve_master_and_option_arrival_order() {
    for master_first in [true, false] {
        let mut app = setup();
        let names = if master_first {
            ["checkbox-demo-all", "checkbox-demo-apple"]
        } else {
            ["checkbox-demo-apple", "checkbox-demo-all"]
        };
        let ids = names.map(|name| app.declarative.output().id(name).unwrap());
        for id in ids {
            let b = app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.bounds())
                .unwrap();
            let p = Vec2::new(b.max.x - 4., (b.min.y + b.max.y) * 0.5);
            let runtime = app.declarative.runtime_mut();
            runtime.pointer_moved(p);
            runtime.pointer_pressed();
            runtime.pointer_released();
        }
        // One actual input frame and one application delivery; no intervening
        // binding synchronization may conceal the arrival order.
        let frame = app.declarative.runtime_mut().update(INITIAL_SIZE);
        let changed = frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::ValueChanged && ids.contains(&a.source))
            .map(|a| a.source)
            .collect::<Vec<_>>();
        assert_eq!(changed, ids, "both pointer activations arrive in one frame");
        app.process_frame(frame, INITIAL_SIZE);
        pump(&mut app);
        assert_options(
            &app,
            if master_first {
                [false, true, true]
            } else {
                [true, true, true]
            },
        );
        assert_eq!(
            state(&app, "checkbox-demo-all"),
            (!master_first, master_first, true)
        );
    }
}
