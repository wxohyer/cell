use super::*;
use eui::{
    SemanticsAction, SemanticsActionRequest, Splitter, SplitterOrientation, TextInput, Widget,
};
use input::{UiInputCollector, UiInputCommand, UiInputKey};
use math::Rect;

fn splitter<T>(app: &UiShowcase, name: &str, f: impl FnOnce(&Splitter) -> T) -> T {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.declarative.output().id(name).unwrap(), |widget| {
            f(widget.as_any().downcast_ref::<Splitter>().unwrap())
        })
        .unwrap()
}

fn drive_at(app: &mut UiShowcase, input: &mut UiInputCollector, size: Vec2) -> UiFrame {
    let frame = EuiApplication::update(app, &input.next_frame_with_delta(None, 0.), size);
    EuiApplication::process_frame(app, frame.clone(), size);
    frame
}

fn drive(app: &mut UiShowcase, input: &mut UiInputCollector) -> UiFrame {
    drive_at(app, input, INITIAL_SIZE)
}

fn setup() -> (UiShowcase, UiInputCollector) {
    let mut app = UiShowcase::build();
    app.navigate(7, "Layout & Container");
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
    assert!(
        frame
            .actions
            .iter()
            .all(|action| !matches!(action.value, UiActionValue::Splitter { .. })),
        "scrolling does not resize panels"
    );
}

fn point(app: &UiShowcase, name: &str, rect: Option<Rect>) -> Vec2 {
    let id = app.declarative.output().id(name).unwrap();
    let scene = app.declarative.runtime().scene();
    let semantic = scene.semantics_tree().unwrap().find(id).unwrap().bounds;
    let point = scene
        .with_widget(id, |widget| {
            let rect = rect.unwrap_or_else(|| widget.bounds());
            (rect.min + rect.max) * 0.5 + semantic.min - widget.bounds().min
        })
        .unwrap();
    assert_eq!(
        scene.hit_test_widget(point),
        Some(id),
        "real pointer target {name}"
    );
    point
}

fn bar_point(app: &UiShowcase, name: &str, index: usize) -> Vec2 {
    point(
        app,
        name,
        Some(splitter(app, name, |control| {
            control.separator_bounds(index).unwrap()
        })),
    )
}

fn click_point(app: &mut UiShowcase, input: &mut UiInputCollector, position: Vec2) -> UiFrame {
    input.pointer_moved(position);
    input.primary_pressed();
    input.primary_released();
    let frame = drive(app, input);
    drive(app, input);
    frame
}

fn click(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str) -> UiFrame {
    reveal(app, input, name);
    let p = point(app, name, None);
    click_point(app, input, p)
}

fn tap(app: &mut UiShowcase, input: &mut UiInputCollector, key: UiInputKey) -> (UiFrame, UiFrame) {
    input.key_input(key.clone(), true, false);
    let down = drive(app, input);
    input.key_input(key, false, false);
    let up = drive(app, input);
    (down, up)
}

fn sizes(app: &UiShowcase, name: &str) -> Vec<f32> {
    splitter(app, name, |control| control.sizes().to_vec())
}

fn assert_sizes_equal(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        assert!((a - b).abs() < 0.01, "{a} != {b}");
    }
}

fn kinds(app: &UiShowcase, frame: &UiFrame, name: &str) -> Vec<UiActionKind> {
    let id = app.declarative.output().id(name).unwrap();
    frame
        .actions
        .iter()
        .filter_map(|action| {
            (action.source == id && matches!(action.value, UiActionValue::Splitter { .. }))
                .then_some(action.kind)
        })
        .collect()
}

fn drag_start(
    app: &mut UiShowcase,
    input: &mut UiInputCollector,
    name: &str,
    bar: usize,
) -> (Vec2, UiFrame) {
    reveal(app, input, name);
    let p = bar_point(app, name, bar);
    input.pointer_moved(p);
    input.primary_pressed();
    (p, drive(app, input))
}

fn note(app: &UiShowcase) -> (WidgetId, String) {
    let id = app.declarative.output().id("splitter-demo-note").unwrap();
    let text = app
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap();
    (id, text)
}

#[test]
fn splitter_demo_matrix_has_exact_slots_and_theme_round_trip_retains_configuration() {
    let (mut app, mut input) = setup();
    assert_eq!(search_route("splitter"), Some((7, "Layout & Container")));
    assert_eq!(search_route("分隔"), Some((7, "Layout & Container")));
    assert_eq!(search_route("分栏"), Some((7, "Layout & Container")));
    let basic = app.declarative.output().id("splitter-demo-basic");
    let pane_ids = splitter(&app, "splitter-demo-basic", |control| {
        control
            .panels()
            .iter()
            .map(|pane| (pane.id(), pane.content_id()))
            .collect::<Vec<_>>()
    });
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
    ] {
        app.set_appearance(mode, density);
        drive(&mut app, &mut input);
        assert_eq!(app.declarative.output().id("splitter-demo-basic"), basic);
        assert_eq!(
            splitter(&app, "splitter-demo-basic", |control| control
                .panels()
                .iter()
                .map(|pane| (pane.id(), pane.content_id()))
                .collect::<Vec<_>>()),
            pane_ids
        );
        for (name, height) in [
            ("basic", 152.),
            ("controlled", 100.),
            ("mirror", 100.),
            ("vertical", 200.),
            ("three", 120.),
            ("nested", 200.),
            ("lazy", 132.),
        ] {
            splitter(&app, &format!("splitter-demo-{name}"), |control| {
                assert!(
                    (control.bounds().width() - 520.).abs() < 0.001,
                    "{name}: {:?}",
                    control.bounds()
                );
                assert!(
                    (control.bounds().height() - height).abs() < 0.001,
                    "{name}: {:?}",
                    control.bounds()
                );
            });
        }
        assert_eq!(
            splitter(&app, "splitter-demo-vertical", Splitter::orientation),
            SplitterOrientation::Vertical
        );
        assert!(splitter(&app, "splitter-demo-lazy", Splitter::is_lazy));
        assert!(!splitter(
            &app,
            "splitter-demo-disabled",
            Splitter::is_enabled
        ));
        assert!(!splitter(&app, "splitter-demo-fixed", |control| control
            .panels()[1]
            .config()
            .resizable));
        assert_eq!(
            splitter(&app, "splitter-demo-three", |control| control
                .panels()
                .len()),
            3
        );
        assert!(splitter(&app, "splitter-demo-empty", |control| control
            .sizes()
            .is_empty()
            && control.separator_bounds(0).is_none()));
        assert!(splitter(&app, "splitter-demo-single", |control| control
            .panels()
            .len()
            == 1
            && control.separator_bounds(0).is_none()));
    }
    for size in [Vec2::new(1180., 720.), INITIAL_SIZE] {
        drive_at(&mut app, &mut input, size);
        let host = app
            .declarative
            .output()
            .id("showcase-content-host")
            .unwrap();
        let host_bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(host, |widget| widget.bounds())
            .unwrap();
        splitter(&app, "splitter-demo-basic", |control| {
            assert!((control.bounds().width() - 520.).abs() < 0.001);
            assert!(control.bounds().min.x >= host_bounds.min.x - 0.001);
            assert!(control.bounds().max.x <= host_bounds.max.x + 0.001);
        });
    }
}

#[test]
fn splitter_demo_real_drag_mirrors_only_genuine_actions_and_host_updates_are_silent() {
    let (mut app, mut input) = setup();
    let name = "splitter-demo-controlled";
    let before = sizes(&app, name);
    let (p, begin) = drag_start(&mut app, &mut input, name, 0);
    assert_eq!(kinds(&app, &begin, name), vec![UiActionKind::EditStarted]);
    input.pointer_moved(p + Vec2::new(44., 0.));
    let moved = drive(&mut app, &mut input);
    assert_eq!(kinds(&app, &moved, name), vec![UiActionKind::Resized]);
    assert!(sizes(&app, name)[0] > before[0] + 40.);
    assert_sizes_equal(&sizes(&app, name), &sizes(&app, "splitter-demo-mirror"));
    input.primary_released();
    let end = drive(&mut app, &mut input);
    let end_kinds = kinds(&app, &end, name);
    assert_eq!(
        end_kinds
            .iter()
            .filter(|kind| **kind == UiActionKind::Completed)
            .count(),
        1
    );
    assert_eq!(
        end_kinds
            .iter()
            .filter(|kind| **kind == UiActionKind::EditConfirmed)
            .count(),
        1
    );
    let events = app.declarative.view_model()["splitter.events"].clone();
    for host in ["host-half", "reset", "disable", "enable"] {
        let frame = click(&mut app, &mut input, &format!("splitter-demo-{host}"));
        assert!(
            frame
                .actions
                .iter()
                .all(|action| !matches!(action.value, UiActionValue::Splitter { .. }))
        );
        assert_eq!(app.declarative.view_model()["splitter.events"], events);
        assert_sizes_equal(&sizes(&app, name), &sizes(&app, "splitter-demo-mirror"));
        if host == "host-half" {
            let s = sizes(&app, name);
            assert!((s[0] - s[1]).abs() < 0.01);
        }
        if host == "reset" {
            assert_sizes_equal(&sizes(&app, name), &before);
        }
        if host == "disable" {
            assert!(!splitter(&app, name, Splitter::is_enabled));
        }
        if host == "enable" {
            assert!(splitter(&app, name, Splitter::is_enabled));
        }
    }
    // Editing the peer updates the original once; setters cannot feed actions back.
    let mirror = "splitter-demo-mirror";
    let (p, _) = drag_start(&mut app, &mut input, mirror, 0);
    input.pointer_moved(p - Vec2::new(20., 0.));
    let moved = drive(&mut app, &mut input);
    assert_eq!(kinds(&app, &moved, mirror), vec![UiActionKind::Resized]);
    assert!(kinds(&app, &moved, name).is_empty());
    assert_sizes_equal(&sizes(&app, name), &sizes(&app, mirror));
    input.primary_released();
    drive(&mut app, &mut input);
}

#[test]
fn splitter_demo_escape_restores_both_controls_and_late_release_cannot_complete() {
    let (mut app, mut input) = setup();
    let name = "splitter-demo-controlled";
    let before = sizes(&app, name);
    let (p, _) = drag_start(&mut app, &mut input, name, 0);
    input.pointer_moved(p + Vec2::new(35., 0.));
    drive(&mut app, &mut input);
    let (cancelled, _) = tap(&mut app, &mut input, UiInputKey::Escape);
    let actions = kinds(&app, &cancelled, name);
    assert_eq!(
        actions
            .iter()
            .filter(|kind| **kind == UiActionKind::EditCancelled)
            .count(),
        1
    );
    assert!(!actions.contains(&UiActionKind::Completed));
    assert_sizes_equal(&sizes(&app, name), &before);
    assert_sizes_equal(&sizes(&app, "splitter-demo-mirror"), &before);
    input.primary_released();
    let late = drive(&mut app, &mut input);
    assert!(!kinds(&app, &late, name).contains(&UiActionKind::Completed));
    assert_eq!(
        app.declarative.view_model()["splitter.events"],
        UiValue::Text("Start 1 · Resize 1 · Complete 0 · Cancel 1".into())
    );
}

#[test]
fn splitter_demo_host_interrupt_keeps_new_sizes_after_the_queued_cancel() {
    let (mut app, mut input) = setup();
    let name = "splitter-demo-controlled";
    let (p, _) = drag_start(&mut app, &mut input, name, 0);
    input.pointer_moved(p + Vec2::new(35., 0.));
    drive(&mut app, &mut input);
    let host = [260., 260.];
    for name in [name, "splitter-demo-mirror"] {
        let id = app.declarative.output().id(name).unwrap();
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Splitter>()
                    .unwrap()
                    .set_sizes(&host)
                    .unwrap()
            });
        assert_sizes_equal(&sizes(&app, name), &host);
    }
    let cancelled = drive(&mut app, &mut input);
    let actions = kinds(&app, &cancelled, name);
    assert_eq!(
        actions
            .iter()
            .filter(|kind| **kind == UiActionKind::EditCancelled)
            .count(),
        1
    );
    assert!(!actions.contains(&UiActionKind::Completed));
    assert_sizes_equal(&sizes(&app, name), &host);
    assert_sizes_equal(&sizes(&app, "splitter-demo-mirror"), &host);
    assert_eq!(
        app.declarative.view_model()["splitter.events"],
        UiValue::Text("Start 1 · Resize 1 · Complete 0 · Cancel 1".into())
    );
    input.primary_released();
    let late = drive(&mut app, &mut input);
    assert!(!kinds(&app, &late, name).contains(&UiActionKind::Completed));
    assert_sizes_equal(&sizes(&app, name), &host);
    assert_sizes_equal(&sizes(&app, "splitter-demo-mirror"), &host);
}

#[test]
fn splitter_demo_lazy_preserves_child_bounds_until_release_and_cancellation_discards_preview() {
    let (mut app, mut input) = setup();
    let name = "splitter-demo-lazy";
    let before = sizes(&app, name);
    let pane = splitter(&app, name, |control| control.panels()[0].bounds());
    let (p, _) = drag_start(&mut app, &mut input, name, 0);
    input.pointer_moved(p + Vec2::new(40., 0.));
    drive(&mut app, &mut input);
    assert_sizes_equal(&sizes(&app, name), &before);
    assert_eq!(
        splitter(&app, name, |control| control.panels()[0].bounds()),
        pane
    );
    assert!(splitter(&app, name, |control| control
        .preview_sizes()
        .unwrap()[0]
        > before[0] + 35.));
    input.primary_released();
    let end = drive(&mut app, &mut input);
    assert!(kinds(&app, &end, name).contains(&UiActionKind::Completed));
    assert!(splitter(&app, name, |control| control
        .preview_sizes()
        .is_none()));
    assert!(splitter(&app, name, |control| control.panels()[0]
        .bounds()
        .width()
        > pane.width() + 35.));
    let confirmed = sizes(&app, name);
    let pane = splitter(&app, name, |control| control.panels()[0].bounds());
    let (p, _) = drag_start(&mut app, &mut input, name, 0);
    input.pointer_moved(p + Vec2::new(20., 0.));
    drive(&mut app, &mut input);
    let (cancel, _) = tap(&mut app, &mut input, UiInputKey::Escape);
    assert!(kinds(&app, &cancel, name).contains(&UiActionKind::EditCancelled));
    assert!(!kinds(&app, &cancel, name).contains(&UiActionKind::Completed));
    assert_sizes_equal(&sizes(&app, name), &confirmed);
    assert_eq!(
        splitter(&app, name, |control| control.panels()[0].bounds()),
        pane
    );
    input.primary_released();
    drive(&mut app, &mut input);
}

#[test]
fn splitter_demo_real_text_survives_resize_collapse_restore_theme_and_reentry() {
    let (mut app, mut input) = setup();
    click(&mut app, &mut input, "splitter-demo-note");
    input.command(UiInputCommand::SelectAll);
    input.insert_text("编辑后的内容 retained");
    drive(&mut app, &mut input);
    let before_note = note(&app);
    assert_eq!(before_note.1, "编辑后的内容 retained");
    assert_eq!(
        app.declarative.view_model()["splitter.note"],
        UiValue::Text(before_note.1.clone())
    );
    let name = "splitter-demo-basic";
    let (p, _) = drag_start(&mut app, &mut input, name, 0);
    input.pointer_moved(p + Vec2::new(25., 0.));
    drive(&mut app, &mut input);
    input.primary_released();
    drive(&mut app, &mut input);
    assert_eq!(note(&app), before_note);
    for collapsed in [true, false] {
        reveal(&mut app, &mut input, name);
        let button = splitter(&app, name, |control| {
            control.collapse_button_bounds(0, false).unwrap()
        });
        let p = point(&app, name, Some(button));
        click_point(&mut app, &mut input, p);
        assert_eq!(
            splitter(&app, name, |control| control.collapsed()[0]),
            collapsed
        );
        if collapsed {
            assert!(
                app.declarative
                    .runtime()
                    .scene()
                    .semantics_tree()
                    .unwrap()
                    .find(before_note.0)
                    .is_none()
            );
        } else {
            assert_eq!(note(&app), before_note);
        }
    }
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
    ] {
        app.set_appearance(mode, density);
        drive(&mut app, &mut input);
        assert_eq!(note(&app), before_note);
    }
    click(&mut app, &mut input, "splitter-demo-note");
    tap(&mut app, &mut input, UiInputKey::End);
    input.insert_text(" +");
    drive(&mut app, &mut input);
    assert_eq!(note(&app), (before_note.0, format!("{} +", before_note.1)));
}

#[test]
fn splitter_demo_keyboard_confirms_once_and_nested_drag_keeps_outer_sizes() {
    let (mut app, mut input) = setup();
    let name = "splitter-demo-controlled";
    reveal(&mut app, &mut input, name);
    let p = bar_point(&app, name, 0);
    click_point(&mut app, &mut input, p);
    let before = sizes(&app, name);
    let (down, up) = tap(&mut app, &mut input, UiInputKey::ArrowRight);
    assert!(kinds(&app, &down, name).contains(&UiActionKind::EditStarted));
    assert!(kinds(&app, &down, name).contains(&UiActionKind::Resized));
    assert_eq!(
        kinds(&app, &up, name)
            .iter()
            .filter(|kind| **kind == UiActionKind::Completed)
            .count(),
        1
    );
    assert!(sizes(&app, name)[0] > before[0]);
    assert_sizes_equal(&sizes(&app, name), &sizes(&app, "splitter-demo-mirror"));
    let outer = sizes(&app, "splitter-demo-nested");
    let inner = "splitter-demo-inner";
    let before = sizes(&app, inner);
    let (p, _) = drag_start(&mut app, &mut input, inner, 0);
    input.pointer_moved(p + Vec2::new(0., 25.));
    let moved = drive(&mut app, &mut input);
    assert!(kinds(&app, &moved, inner).contains(&UiActionKind::Resized));
    assert!(kinds(&app, &moved, "splitter-demo-nested").is_empty());
    assert_sizes_equal(&sizes(&app, "splitter-demo-nested"), &outer);
    assert!(sizes(&app, inner)[0] > before[0] + 20.);
    input.primary_released();
    drive(&mut app, &mut input);
}
