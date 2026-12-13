//! 专用 Progress 展示使用正式按钮、模型绑定和保留场景，不能由进度控件自行发出用户修改。
use super::*;
use eui::{ProgressBar, ProgressStatus, SemanticsAction, SemanticsActionRequest, WidgetExt};
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(1600., 1000.);

fn tick(app: &mut UiShowcase, input: &mut UiInputCollector) -> UiFrame {
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame.clone(), SIZE);
    frame
}

fn setup() -> (UiShowcase, UiInputCollector) {
    let mut app = UiShowcase::build();
    app.navigate(6, "Feedback & Overlay");
    let mut input = UiInputCollector::default();
    tick(&mut app, &mut input);
    tick(&mut app, &mut input);
    (app, input)
}

fn id(app: &UiShowcase, name: &str) -> WidgetId {
    app.declarative
        .output()
        .id(&format!("progress-demo-{name}"))
        .unwrap()
}

fn values(app: &UiShowcase) -> Vec<f32> {
    ["line", "circle", "dashboard", "motion"]
        .map(|name| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(id(app, name), |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ProgressBar>()
                        .unwrap()
                        .value()
                })
                .unwrap()
        })
        .to_vec()
}

fn click(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str) -> UiFrame {
    let target = id(app, name);
    let point = app
        .declarative
        .runtime()
        .scene()
        .with_widget(target, |widget| {
            let bounds = widget.bounds();
            assert!(bounds.width() > 0. && bounds.height() > 0.);
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    let frame = tick(app, input);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == target && a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    frame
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
}

#[test]
fn progress_demo_real_buttons_drive_one_model_and_silent_progress_projections() {
    let (mut app, mut input) = setup();
    assert_eq!(values(&app), vec![62.; 4]);
    for (name, expected) in [
        ("increase", 72.),
        ("decrease", 62.),
        ("zero", 0.),
        ("complete", 100.),
        ("reset", 62.),
    ] {
        let frame = click(&mut app, &mut input, name);
        assert_eq!(values(&app), vec![expected; 4]);
        assert!(frame.actions.iter().all(|a| {
            !["line", "circle", "dashboard", "motion"]
                .iter()
                .any(|name| a.source == id(&app, name))
        }));
    }
    assert_eq!(app.progress_demo.host_assignments, 5);
    assert_eq!(app.progress_demo.slider_changes, 0);
    assert_eq!(app.progress_demo.progress_actions, 0);
    let summary = app
        .declarative
        .view_model()
        .get("progress.summary")
        .unwrap();
    assert!(
        matches!(summary,UiValue::Text(value) if value.contains("当前 62%") && value.contains("按钮赋值 5") && value.contains("进度事件 0"))
    );
}

#[test]
fn progress_demo_active_reduced_motion_and_value_survive_theme_and_density() {
    let (mut app, mut input) = setup();
    activate(&mut app, &mut input, "active-toggle");
    activate(&mut app, &mut input, "motion-toggle");
    let original_ids = ["line", "circle", "dashboard", "motion"].map(|name| id(&app, name));
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
    ] {
        app.set_appearance(mode, density);
        tick(&mut app, &mut input);
        assert_eq!(
            ["line", "circle", "dashboard", "motion"].map(|name| id(&app, name)),
            original_ids
        );
        assert_eq!(values(&app), vec![62.; 4]);
        assert!(app.declarative.theme().motion.reduced_motion);
        app.declarative
            .runtime()
            .scene()
            .with_widget(id(&app, "motion"), |widget| {
                let progress = widget.as_any().downcast_ref::<ProgressBar>().unwrap();
                assert_eq!(progress.config().status, ProgressStatus::Active);
                assert!(!progress.needs_frame());
            })
            .unwrap();
    }
    assert_eq!(app.progress_demo.progress_actions, 0);
}

fn set_semantic_value(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str, value: &str) {
    let target = id(app, name);
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target,
            action: SemanticsAction::SetValue(value.into()),
        });
    let frame = tick(app, input);
    assert!(
        frame.actions.iter().any(|a| a.source == target
            && matches!(
                a.kind,
                UiActionKind::ValueChanged | UiActionKind::SelectionChanged
            )),
        "{name} must use a real control event"
    );
}

#[test]
fn progress_demo_dashboard_controls_mutate_one_retained_widget_and_survive_theme() {
    let (mut app, mut input) = setup();
    let original = id(&app, "gap-top");
    let original_value = app
        .declarative
        .runtime()
        .scene()
        .with_widget(original, |w| {
            w.as_any().downcast_ref::<ProgressBar>().unwrap().value()
        })
        .unwrap();
    set_semantic_value(&mut app, &mut input, "gap-degree", "100");
    set_semantic_value(&mut app, &mut input, "gap-placement", "end");
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        app.set_appearance(mode, ThemeDensity::Compact);
        tick(&mut app, &mut input);
        assert_eq!(id(&app, "gap-top"), original);
        app.declarative
            .runtime()
            .scene()
            .with_widget(original, |widget| {
                let progress = widget.as_any().downcast_ref::<ProgressBar>().unwrap();
                assert_eq!(progress.config().gap_degree, 100.);
                assert_eq!(
                    progress.config().gap_placement,
                    eui::ProgressGapPlacement::End
                );
                assert_eq!(progress.value(), original_value);
            })
            .unwrap();
    }
}

#[test]
fn progress_demo_circle_steps_controls_update_count_and_gap_without_replacing_widget() {
    let (mut app, mut input) = setup();
    let original = id(&app, "circle-steps");
    set_semantic_value(&mut app, &mut input, "steps-count", "7");
    set_semantic_value(&mut app, &mut input, "steps-gap", "16");
    app.set_appearance(ThemeMode::Light, ThemeDensity::Comfortable);
    tick(&mut app, &mut input);
    assert_eq!(id(&app, "circle-steps"), original);
    app.declarative
        .runtime()
        .scene()
        .with_widget(original, |widget| {
            let progress = widget.as_any().downcast_ref::<ProgressBar>().unwrap();
            assert_eq!(
                progress.config().steps,
                Some(eui::ProgressSteps { count: 7, gap: 16. })
            );
        })
        .unwrap();
}

#[test]
fn progress_demo_gap_typed_multichar_input_keeps_focus_and_only_commits_once() {
    for split in [false, true] {
        let (mut app, mut input) = setup();
        let target = id(&app, "steps-gap");
        let circle = id(&app, "circle-steps");
        app.declarative.runtime_mut().focus_widget(target);
        tick(&mut app, &mut input);
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(target)
        );
        let check = |app: &UiShowcase, expected: f32| {
            assert_eq!(
                app.declarative.runtime().scene().focused_widget(),
                Some(target)
            );
            assert_eq!(id(app, "circle-steps"), circle);
            app.declarative
                .runtime()
                .scene()
                .with_widget(target, |widget| {
                    let number = widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                    assert_eq!(number.value(), expected as f64);
                    assert!(number.is_focused());
                })
                .unwrap();
            assert!(
                matches!(app.declarative.view_model().get("progress.steps-gap"),Some(UiValue::Number(value)) if *value==expected as f64)
            );
            app.declarative
                .runtime()
                .scene()
                .with_widget(circle, |widget| {
                    assert_eq!(
                        widget
                            .as_any()
                            .downcast_ref::<ProgressBar>()
                            .unwrap()
                            .config()
                            .steps
                            .unwrap()
                            .gap,
                        expected
                    )
                })
                .unwrap();
        };
        check(&app, 8.);
        app.declarative.runtime_mut().select_all();
        app.declarative
            .runtime_mut()
            .insert_text(if split { "1" } else { "16" });
        tick(&mut app, &mut input);
        check(&app, 8.);
        if split {
            app.declarative.runtime_mut().insert_text("6");
            tick(&mut app, &mut input);
            check(&app, 8.);
        }
        app.declarative.runtime_mut().submit_text();
        let frame = tick(&mut app, &mut input);
        check(&app, 16.);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == target && a.kind == UiActionKind::ValueChanged)
                .count(),
            1
        );
        assert_eq!(app.progress_demo.progress_actions, 0);
    }
}
