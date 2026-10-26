//! Progress 的公开数值、资源预算与静默宿主配置合同。
use eui::*;
use math::{Color32, Vec2};

#[test]
fn range_constructors_and_mutations_are_total_for_nonfinite_and_reversed_inputs() {
    for (min, max) in [
        (10., -10.),
        (f32::NAN, 100.),
        (0., f32::NAN),
        (f32::NEG_INFINITY, 100.),
        (0., f32::INFINITY),
    ] {
        let progress = ProgressBar::new(min, max);
        assert_eq!(progress.range(), (0., 100.));
        assert_eq!(progress.value(), 0.);
        let explicit = ProgressBar::with_style(min, max, ProgressBarStyle::default());
        assert_eq!(explicit.range(), (0., 100.));
        let mut existing = ProgressBar::new(-2., 10.);
        existing.set_value(4.);
        existing.mark_clean();
        existing.set_range(min, max);
        assert_eq!(existing.range(), (-2., 10.));
        assert_eq!(existing.value(), 4.);
        assert_eq!(existing.invalidation(), WidgetInvalidation::Clean);
    }
    let mut equal = ProgressBar::new(7., 7.);
    equal.set_value(100.);
    assert_eq!(equal.value(), 7.);
    assert_eq!(equal.percent(), 0.);
    let mut huge = ProgressBar::new(f32::MIN, f32::MAX);
    huge.set_value(0.);
    assert!((huge.percent() - 50.).abs() < 0.001);
}

#[test]
fn normalization_is_pure_and_matches_silent_setter_even_for_nonfinite_values() {
    let mut progress = ProgressBar::new(-2., 10.);
    for (requested, expected) in [
        (f32::NAN, -2.),
        (f32::NEG_INFINITY, -2.),
        (f32::INFINITY, 10.),
        (-50., -2.),
        (4.25, 4.25),
        (50., 10.),
    ] {
        let before = progress.value();
        assert_eq!(progress.normalize_value(requested), expected);
        assert_eq!(progress.value(), before);
        progress.set_value(requested);
        assert_eq!(progress.value(), expected);
        assert!(progress.percent().is_finite());
    }
}

#[test]
fn invalid_config_is_atomic_and_text_budget_counts_utf8_bytes() {
    let mut progress = ProgressBar::new(0., 100.);
    progress.set_value(42.);
    progress.layout(Vec2::ZERO, Vec2::new(240., 40.));
    progress.mark_clean();
    let original = progress.config().clone();
    let id = progress.id();
    let mut candidates = Vec::new();
    for count in [0, PROGRESS_MAX_STEPS + 1, usize::MAX] {
        candidates.push(ProgressConfig {
            steps: Some(ProgressSteps { count, gap: 2. }),
            ..Default::default()
        });
    }
    for gap in [-1., f32::NAN, f32::INFINITY] {
        candidates.push(ProgressConfig {
            steps: Some(ProgressSteps { count: 5, gap }),
            ..Default::default()
        });
    }
    for width in [0., -1., f32::NAN, f32::INFINITY] {
        candidates.push(ProgressConfig {
            stroke_width: Some(width),
            ..Default::default()
        });
    }
    for percent in [-1., 101., f32::NAN, f32::INFINITY] {
        candidates.push(ProgressConfig {
            success_percent: Some(percent),
            ..Default::default()
        });
    }
    for gap_degree in [-1., 296., f32::NAN, f32::INFINITY] {
        candidates.push(ProgressConfig {
            gap_degree,
            ..Default::default()
        });
    }
    candidates.push(ProgressConfig {
        stroke: ProgressStroke::Colors(vec![]),
        ..Default::default()
    });
    candidates.push(ProgressConfig {
        stroke: ProgressStroke::Colors(vec![Color32::white(); PROGRESS_MAX_COLORS + 1]),
        ..Default::default()
    });
    candidates.push(ProgressConfig {
        info_text: Some("x".repeat(PROGRESS_MAX_TEXT_BYTES + 1)),
        ..Default::default()
    });
    candidates.push(ProgressConfig {
        info_text: Some("中".repeat(PROGRESS_MAX_TEXT_BYTES / 3 + 1)),
        ..Default::default()
    });
    for candidate in candidates {
        assert!(candidate.validate().is_err());
        assert!(progress.set_config(candidate).is_err());
        assert_eq!(progress.config(), &original);
        assert_eq!(progress.value(), 42.);
        assert_eq!(progress.id(), id);
        assert_eq!(progress.invalidation(), WidgetInvalidation::Clean);
    }
    progress
        .set_config(ProgressConfig {
            info_text: Some("x".repeat(PROGRESS_MAX_TEXT_BYTES)),
            ..Default::default()
        })
        .unwrap();
}

#[test]
fn progress_does_not_join_focus_order_or_emit_actions_for_host_values() {
    let progress = ProgressBar::new(0., 100.);
    let id = progress.id();
    let mut root = VBox::new();
    root.push(progress);
    let button = root.push(Button::new("Next"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(Vec2::new(320., 120.));
    runtime.focus_next();
    let focused = runtime.update(Vec2::new(320., 120.));
    assert_eq!(runtime.scene().focused_widget(), Some(button));
    assert!(focused.actions.iter().all(|action| action.source != id));
    runtime.scene_mut().with_widget_mut(id, |widget| {
        let progress = widget.as_any_mut().downcast_mut::<ProgressBar>().unwrap();
        progress.set_value(80.);
        progress.set_range(0., 200.);
    });
    let changed = runtime.update(Vec2::new(320., 120.));
    assert_eq!(runtime.scene().focused_widget(), Some(button));
    assert!(changed.actions.iter().all(|action| action.source != id));
    let tree = runtime.scene().semantics_tree().unwrap();
    let semantics = &tree.find(id).unwrap().semantics;
    assert_eq!(semantics.role, SemanticsRole::ProgressIndicator);
    assert!(semantics.read_only);
    for action in [
        SemanticsActionKind::Focus,
        SemanticsActionKind::Activate,
        SemanticsActionKind::SetValue,
    ] {
        assert!(!semantics.actions.contains(&action));
    }
    // Scene 可附加通用 ScrollIntoView；控件本身没有交互动作。
    runtime
        .scene()
        .with_widget(id, |widget| assert!(widget.semantics().actions.is_empty()))
        .unwrap();
}

#[test]
fn automatic_completion_and_explicit_status_have_distinct_terminal_rules() {
    let mut progress = ProgressBar::new(0., 100.);
    assert_eq!(progress.effective_status(), ProgressStatus::Normal);
    progress.set_value(100.);
    assert_eq!(progress.effective_status(), ProgressStatus::Success);
    for status in [
        ProgressStatus::Normal,
        ProgressStatus::Active,
        ProgressStatus::Exception,
    ] {
        progress
            .set_config(ProgressConfig {
                status,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(progress.effective_status(), status);
    }
    progress
        .set_config(ProgressConfig {
            status: ProgressStatus::Auto,
            success_percent: Some(20.),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(progress.effective_status(), ProgressStatus::Normal);
    progress.set_value(0.);
    progress
        .set_config(ProgressConfig {
            status: ProgressStatus::Auto,
            success_percent: Some(100.),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(progress.effective_status(), ProgressStatus::Success);
    progress
        .set_config(ProgressConfig {
            status: ProgressStatus::Exception,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(progress.effective_status(), ProgressStatus::Exception);
    progress
        .set_config(ProgressConfig {
            status: ProgressStatus::Success,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(progress.effective_status(), ProgressStatus::Success);
}

#[test]
fn gradient_bounds_allow_single_color_and_equal_offset_hard_edges() {
    let stop = |offset| ProgressGradientStop {
        offset,
        color: Color32::white(),
    };
    for stops in [
        vec![stop(0.5)],
        vec![stop(0.), stop(0.), stop(1.)],
        (0..PROGRESS_MAX_GRADIENT_STOPS)
            .map(|i| stop(i as f32 / (PROGRESS_MAX_GRADIENT_STOPS - 1) as f32))
            .collect(),
    ] {
        let config = ProgressConfig {
            stroke: ProgressStroke::Gradient { stops, angle: 90. },
            ..Default::default()
        };
        assert!(config.validate().is_ok());
        assert!(ProgressBar::new(0., 100.).set_config(config).is_ok());
    }
    for (stops, angle) in [
        (vec![], 90.),
        (vec![stop(0.); PROGRESS_MAX_GRADIENT_STOPS + 1], 90.),
        (vec![stop(0.8), stop(0.2)], 90.),
        (vec![stop(f32::NAN)], 90.),
        (vec![stop(-0.1)], 90.),
        (vec![stop(1.1)], 90.),
        (vec![stop(0.)], f32::INFINITY),
    ] {
        let mut progress = ProgressBar::new(0., 100.);
        let before = progress.config().clone();
        assert!(
            progress
                .set_config(ProgressConfig {
                    stroke: ProgressStroke::Gradient { stops, angle },
                    ..Default::default()
                })
                .is_err()
        );
        assert_eq!(progress.config(), &before);
    }
}

#[test]
fn old_eight_field_copy_style_and_show_value_remain_source_compatible() {
    let style = ProgressBarStyle {
        background: Color32::from_rgb(10, 20, 30),
        fill_color: Color32::from_rgb(40, 50, 60),
        border_color: None,
        border_width: 0.,
        text_color: Color32::white(),
        font_size: 14.,
        preferred_size: Vec2::new(220., 24.),
        show_value: false,
    };
    let copied = style;
    let progress = ProgressBar::with_style(0., 100., style);
    assert_eq!(progress.style(), &copied);
    assert_eq!(progress.config().show_info, None);
}
