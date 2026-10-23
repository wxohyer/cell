use super::*;
use eui::{SemanticsAction, SemanticsActionRequest, Switch, SwitchSize};
use input::{UiInputCollector, UiInputKey};

fn switch<T>(app: &UiShowcase, name: &str, f: impl FnOnce(&Switch) -> T) -> T {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.declarative.output().id(name).unwrap(), |widget| {
            f(widget.as_any().downcast_ref::<Switch>().unwrap())
        })
        .unwrap()
}

fn drive(app: &mut UiShowcase, input: &mut UiInputCollector) -> UiFrame {
    let frame = EuiApplication::update(app, &input.next_frame_with_delta(None, 0.), INITIAL_SIZE);
    EuiApplication::process_frame(app, frame.clone(), INITIAL_SIZE);
    frame
}

fn setup() -> (UiShowcase, UiInputCollector) {
    let mut app = UiShowcase::build();
    app.navigate(4, "Data Entry");
    let mut input = UiInputCollector::default();
    drive(&mut app, &mut input);
    (app, input)
}

fn reveal(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str) {
    let id = app.declarative.output().id(name).unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::ScrollIntoView,
        });
    let frame = drive(app, input);
    assert!(frame.actions.is_empty(), "scrolling does not change values");
}

fn click(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str) -> UiFrame {
    reveal(app, input, name);
    let id = app.declarative.output().id(name).unwrap();
    let scene = app.declarative.runtime().scene();
    let semantic = scene.semantics_tree().unwrap().find(id).unwrap().bounds;
    let point = scene
        .with_widget(id, |widget| {
            let control = widget
                .as_any()
                .downcast_ref::<Switch>()
                .map(Switch::control_bounds)
                .unwrap_or_else(|| widget.bounds());
            (control.min + control.max) * 0.5 + semantic.min - widget.bounds().min
        })
        .unwrap();
    assert_eq!(scene.hit_test_widget(point), Some(id));
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    let frame = drive(app, input);
    drive(app, input);
    frame
}

fn assert_bound(app: &UiShowcase, value: bool) {
    assert_eq!(
        app.declarative.view_model()["switch.value"],
        UiValue::Bool(value)
    );
    for name in ["switch-demo-controlled", "switch-demo-mirror"] {
        assert_eq!(switch(app, name, Switch::checked), value);
    }
}

fn changes(app: &UiShowcase, frame: &UiFrame) -> usize {
    let ids = ["switch-demo-controlled", "switch-demo-mirror"]
        .map(|name| app.declarative.output().id(name).unwrap());
    frame
        .actions
        .iter()
        .filter(|action| ids.contains(&action.source) && action.kind == UiActionKind::ValueChanged)
        .count()
}

#[test]
fn switch_demo_matrix_uses_real_widgets_and_theme_round_trip_preserves_metadata() {
    let (mut app, mut input) = setup();
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
        (ThemeMode::Light, ThemeDensity::Comfortable),
    ] {
        app.set_appearance(mode, density);
        drive(&mut app, &mut input);
        assert_eq!(
            switch(&app, "switch-demo-medium", Switch::size),
            SwitchSize::Medium
        );
        assert_eq!(
            switch(&app, "switch-demo-small", Switch::size),
            SwitchSize::Small
        );
        switch(&app, "switch-demo-text", |widget| {
            assert_eq!(widget.checked_text(), "已开启");
            assert_eq!(widget.unchecked_text(), "关闭");
        });
        switch(&app, "switch-demo-icon", |widget| {
            assert_eq!(
                widget.checked_icon(),
                Some(&cell_icons::builtin::status::CHECK)
            );
            assert_eq!(
                widget.unchecked_icon(),
                Some(&cell_icons::builtin::actions::CLOSE)
            );
        });
        assert!(switch(&app, "switch-demo-readonly", Switch::is_read_only));
        for (name, checked) in [("off", false), ("on", true)] {
            switch(&app, &format!("switch-demo-disabled-{name}"), |widget| {
                assert!(!widget.is_enabled());
                assert_eq!(widget.checked(), checked);
            });
            switch(&app, &format!("switch-demo-loading-{name}"), |widget| {
                assert!(widget.is_loading());
                assert_eq!(widget.checked(), checked);
            });
        }
        assert_bound(&app, true);
    }
}

#[test]
fn switch_demo_collector_updates_boolean_mirror_and_host_actions_do_not_emit_change() {
    let (mut app, mut input) = setup();
    let frame = click(&mut app, &mut input, "switch-demo-controlled");
    assert_eq!(changes(&app, &frame), 1);
    assert_bound(&app, false);
    assert_eq!(
        app.declarative.view_model()["switch.events"],
        UiValue::Text("受控双开关 · Change 1 · 最后值 false".into())
    );
    for (name, value) in [("host-on", true), ("host-off", false), ("reset", true)] {
        let frame = click(&mut app, &mut input, &format!("switch-demo-{name}"));
        assert_eq!(changes(&app, &frame), 0);
        assert_bound(&app, value);
    }
    assert_eq!(
        app.declarative.view_model()["switch.events"],
        UiValue::Text("受控双开关 · Change 1 · 最后值 false".into())
    );
    click(&mut app, &mut input, "switch-demo-loading");
    for name in ["switch-demo-controlled", "switch-demo-mirror"] {
        assert!(switch(&app, name, Switch::is_loading));
        let frame = click(&mut app, &mut input, name);
        assert_eq!(changes(&app, &frame), 0);
    }
    assert_bound(&app, true);
    click(&mut app, &mut input, "switch-demo-ready");
    assert!(!switch(&app, "switch-demo-controlled", Switch::is_loading));
    let frame = click(&mut app, &mut input, "switch-demo-mirror");
    assert_eq!(changes(&app, &frame), 1);
    assert_bound(&app, false);
    assert_eq!(
        app.declarative.view_model()["switch.events"],
        UiValue::Text("受控双开关 · Change 2 · 最后值 false".into())
    );
}

#[test]
fn switch_demo_collector_space_commits_on_release_and_arrows_are_idempotent() {
    let (mut app, mut input) = setup();
    let name = "switch-demo-controlled";
    reveal(&mut app, &mut input, name);
    let id = app.declarative.output().id(name).unwrap();
    app.declarative.runtime_mut().focus_widget(id);
    drive(&mut app, &mut input);
    input.key_input(UiInputKey::Space, true, false);
    let down = drive(&mut app, &mut input);
    assert_eq!(changes(&app, &down), 0);
    assert_bound(&app, true);
    input.key_input(UiInputKey::Space, false, false);
    let up = drive(&mut app, &mut input);
    assert_eq!(changes(&app, &up), 1);
    assert_bound(&app, false);
    for (key, value, expected_changes) in [
        (UiInputKey::ArrowLeft, false, 0),
        (UiInputKey::ArrowRight, true, 1),
        (UiInputKey::ArrowRight, true, 0),
    ] {
        input.key_input(key.clone(), true, false);
        let frame = drive(&mut app, &mut input);
        assert_eq!(changes(&app, &frame), expected_changes);
        assert_bound(&app, value);
        input.key_input(key, false, false);
        drive(&mut app, &mut input);
    }
}
