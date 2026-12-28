//! Showcase 合同回归：正式装饰容器不妨碍内容，配置操作保留同一子树。
#![allow(deprecated)]
use super::*;
use crate::border_beam_demo::SAMPLES;
use eui::{BorderBeam, BorderBeamConfig, SemanticsAction, SemanticsActionRequest, Widget};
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

fn config(app: &UiShowcase, name: &str) -> BorderBeamConfig {
    app.declarative
        .runtime()
        .scene()
        .with_widget(id(app, name), |widget| {
            widget
                .as_any()
                .downcast_ref::<BorderBeam>()
                .unwrap()
                .config()
                .clone()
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
        let beam = config(&app, name);
        assert!(beam.enabled);
        assert_eq!(beam.hover_only, name != "main");
    }
    assert_eq!(config(&app, "count-one").count, 1);
    assert_eq!(config(&app, "count-two").count, 2);
    assert_eq!(config(&app, "count-three").count, 3);
    assert_eq!(config(&app, "clipped").outset, Some(0.));
    assert_eq!(config(&app, "square").radius, Some(0.));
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
    for (name, value) in [
        ("count", "3"),
        ("duration", "12"),
        ("size", "160"),
        ("width", "4"),
    ] {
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
            assert!(!config(&app, name).enabled);
        }
        let main = config(&app, "main");
        assert_eq!(
            (main.count, main.duration, main.size, main.line_width),
            (3, 12., 160., 4.)
        );
        assert!(matches!(main.color, eui::BorderBeamColor::Gradient(_)));
    }
    activate(&mut app, &mut input, "default");
    assert!(!config(&app, "main").hover_only);
    assert!(config(&app, "hover").hover_only);
    assert_eq!(config(&app, "main").count, 3);
    assert_eq!(
        app.declarative.view_model().get("beam.note"),
        Some(&UiValue::Text("保留已输入内容 123".into()))
    );
}

/// 小窗口的换行不得把装饰外框缩成内容固有宽度，让固定宽输入露出边框。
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
            let (beam_bounds, frame_bounds, fill_bounds) = app
                .declarative
                .runtime()
                .scene()
                .with_widget(id(&app, name), |widget| {
                    let beam = widget.as_any().downcast_ref::<BorderBeam>().unwrap();
                    let frame = beam
                        .content()
                        .as_any()
                        .downcast_ref::<eui::FrameContainer>()
                        .expect(
                            "sized content must retain direct Frame root for radius inheritance",
                        );
                    (
                        widget.bounds(),
                        frame.bounds(),
                        frame.frame().layout_rects(frame.bounds()).fill,
                    )
                })
                .unwrap();
            let expected = match name {
                "main" | "hover" => Vec2::new(320., 190.),
                "width-two" => Vec2::new(262., 118.),
                "width-four" => Vec2::new(266., 122.),
                _ => Vec2::new(260., 116.),
            };
            assert!(
                (beam_bounds.width() - expected.x).abs() < 0.01,
                "{name} at {size:?}: Beam {beam_bounds:?}, expected {expected:?}"
            );
            assert!(
                (beam_bounds.height() - expected.y).abs() < 0.01,
                "{name} at {size:?}: Beam {beam_bounds:?}, expected {expected:?}"
            );
            assert_eq!(
                beam_bounds, frame_bounds,
                "{name}: frame must fill the assigned Beam rect"
            );
            if name == "main" {
                for child in content_ids {
                    let bounds = app
                        .declarative
                        .runtime()
                        .scene()
                        .with_widget(child, |w| w.bounds())
                        .unwrap();
                    assert!(
                        bounds.min.x >= fill_bounds.min.x - 0.01
                            && bounds.max.x <= fill_bounds.max.x + 0.01
                            && bounds.min.y >= fill_bounds.min.y - 0.01
                            && bounds.max.y <= fill_bounds.max.y + 0.01,
                        "content {child} escapes main frame at {size:?}: content {bounds:?}, fill {fill_bounds:?}"
                    );
                }
            }
        }
        assert_eq!(
            [id(&app, "content-input"), id(&app, "content-button")],
            content_ids
        );
    }
}
