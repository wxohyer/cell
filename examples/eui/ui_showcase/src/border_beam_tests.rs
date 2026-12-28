//! Showcase 合同回归：新版 `NodeDecorations + UiEffect::BorderBeam` 不妨碍内容，配置操作保留同一子树。
use super::*;
use crate::border_beam_demo::SAMPLES;
use eui::{DecoratedWidget, SemanticsAction, SemanticsActionRequest, UiEffect, WidgetRef};
use input::UiInputCollector;

fn tick(app: &mut UiShowcase, input: &mut UiInputCollector) -> UiFrame {
    let frame = app.update(&input.next_frame_with_delta(None, 0.), INITIAL_SIZE);
    app.process_frame(frame.clone(), INITIAL_SIZE);
    frame
}

fn setup() -> (UiShowcase, UiInputCollector) {
    let mut app = UiShowcase::build();
    assert!(app.execute("nav-border-beam"));
    let mut input = UiInputCollector::default();
    tick(&mut app, &mut input);
    tick(&mut app, &mut input);
    (app, input)
}

fn id(app: &UiShowcase, name: &str) -> WidgetId {
    app.declarative
        .output()
        .id(&format!("beam-demo-{name}"))
        .unwrap()
}

fn beam_effect(app: &UiShowcase, name: &str) -> Option<UiEffect> {
    let outer = app.declarative.output().attachment_widget(id(app, name));
    app.declarative
        .runtime()
        .scene()
        .with_widget(outer, |widget| {
            widget
                .as_any()
                .downcast_ref::<DecoratedWidget<WidgetRef>>()
                .unwrap()
                .decorations()
                .border_beam()
        })
        .unwrap()
}

fn activate(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str) {
    let target = id(app, name);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target,
            action: SemanticsAction::Activate,
        });
    let frame = tick(app, input);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == target && a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    tick(app, input);
}

#[test]
fn border_beam_page_registers_formal_samples_without_changing_existing_routes() {
    let (app, _) = setup();
    assert_eq!(search_route("borderbeam"), Some((15, "边框流光")));
    assert_eq!(search_route("流光"), Some((15, "边框流光")));
    assert_eq!(search_route("progress"), Some((6, "Feedback & Overlay")));
    assert_eq!(SAMPLES.len(), 16);
    for name in SAMPLES {
        assert!(
            matches!(beam_effect(&app, name), Some(UiEffect::BorderBeam { .. })),
            "sample {name} must carry UiEffect::BorderBeam"
        );
    }
}

#[test]
fn border_beam_content_real_pointer_activation_reaches_button_once_without_beam_action() {
    let (mut app, mut input) = setup();
    let target = id(&app, "content-button");
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(target, |widget| widget.bounds())
        .unwrap();
    assert!(bounds.width() > 0. && bounds.height() > 0.);
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    input.primary_pressed();
    input.primary_released();
    let frame = tick(&mut app, &mut input);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == target && a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert_eq!(app.border_beam_demo.clicks, 1);
    for name in SAMPLES {
        assert!(frame.actions.iter().all(|a| a.source != id(&app, name)));
    }
}

#[test]
fn border_beam_controls_keep_content_and_host_config_across_theme_and_can_stop_all() {
    let (mut app, mut input) = setup();
    let original = SAMPLES.map(|name| id(&app, name));
    let child = id(&app, "content-input");
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: child,
            action: SemanticsAction::SetValue("保留已输入内容 123".into()),
        });
    tick(&mut app, &mut input);
    tick(&mut app, &mut input);
    assert_eq!(
        app.declarative.view_model().get("beam.note"),
        Some(&UiValue::Text("保留已输入内容 123".into()))
    );
    for (name, value) in [("duration", "12"), ("size", "160"), ("width", "4")] {
        let target = id(&app, name);
        app.declarative
            .runtime_mut()
            .perform_semantics_action(SemanticsActionRequest {
                target,
                action: SemanticsAction::SetValue(value.into()),
            });
        tick(&mut app, &mut input);
        tick(&mut app, &mut input);
    }
    activate(&mut app, &mut input, "color");
    activate(&mut app, &mut input, "motion");
    activate(&mut app, &mut input, "all-stop");
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        app.set_appearance(mode, ThemeDensity::Comfortable);
        tick(&mut app, &mut input);
        assert_eq!(SAMPLES.map(|name| id(&app, name)), original);
        assert_eq!(id(&app, "content-input"), child);
        assert!(app.declarative.theme().motion.reduced_motion);
        for name in SAMPLES {
            assert!(beam_effect(&app, name).is_none());
        }
    }
    activate(&mut app, &mut input, "default");
    assert!(matches!(
        beam_effect(&app, "main"),
        Some(UiEffect::BorderBeam { width_px, .. }) if (width_px - 4.0).abs() < 1e-4
    ));
    assert_eq!(
        app.declarative.view_model().get("beam.note"),
        Some(&UiValue::Text("保留已输入内容 123".into()))
    );
}

#[test]
fn border_beam_samples_keep_declared_geometry_and_contain_controls_after_resize() {
    let (mut app, mut input) = setup();
    let content_ids = [id(&app, "content-input"), id(&app, "content-button")];
    for size in [
        Vec2::new(1200., 942.),
        Vec2::new(1600., 1000.),
        Vec2::new(1200., 942.),
    ] {
        for _ in 0..3 {
            let frame = app.update(&input.next_frame_with_delta(None, 0.), size);
            app.process_frame(frame, size);
        }
        for name in SAMPLES {
            let frame_bounds = app
                .declarative
                .runtime()
                .scene()
                .with_widget(id(&app, name), |widget| widget.bounds())
                .unwrap();
            let expected = match name {
                "main" | "hover" => Vec2::new(320., 190.),
                "width-two" => Vec2::new(262., 118.),
                "width-four" => Vec2::new(266., 122.),
                _ => Vec2::new(260., 116.),
            };
            assert!(
                (frame_bounds.width() - expected.x).abs() <= 1.5
                    && (frame_bounds.height() - expected.y).abs() <= 1.5,
                "{name} bounds={frame_bounds:?} expected={expected:?}"
            );
            if name == "main" {
                for cid in content_ids {
                    let cb = app
                        .declarative
                        .runtime()
                        .scene()
                        .with_widget(cid, |w| w.bounds())
                        .unwrap();
                    assert!(
                        cb.min.x >= frame_bounds.min.x && cb.max.x <= frame_bounds.max.x,
                        "content {cb:?} overflowed {frame_bounds:?}"
                    );
                }
            }
        }
    }
}
