use super::*;
use eui::Widget;
use eui_components::{Plot, PlotStatus, PlotView};
use math::plot::PlotPoint;

#[test]
fn plot_presets_sample_real_curves_keep_the_slot_and_reject_invalid_navigation() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.execute("nav-plots"));
    let id = showcase.declarative.output().id("plot-preview").unwrap();
    for size in [Vec2::new(1600., 1000.), Vec2::new(1180., 720.)] {
        let frame = eui_winit::EuiApplication::update(&mut showcase, &Default::default(), size);
        eui_winit::EuiApplication::process_frame(&mut showcase, frame, size);
        showcase.declarative.runtime_mut().render(size);
        let baseline = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| w.bounds())
            .unwrap();
        assert!(baseline.width() > 200. && baseline.height() > 100.);
        assert!(
            baseline.min.x >= 0. && baseline.max.x <= size.x + 0.01,
            "Plot bounds {baseline:?} must fit actual host viewport {size:?}"
        );
        for preset in [
            "sin",
            "exp",
            "reciprocal",
            "ln",
            "sqrt",
            "piecewise",
            "points",
        ] {
            assert!(showcase.execute(&format!("plot-{preset}")));
            showcase
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let p = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                    for _ in 0..100 {
                        if !p.needs_frame() {
                            break;
                        }
                        p.update_frame(1. / 60., eui::MotionTheme::default());
                    }
                    assert!(!p.needs_frame(), "{preset}: bounded job must complete");
                    assert!(!matches!(
                        p.series_status("demo"),
                        Some(PlotStatus::Error(_))
                    ));
                    let curve = p.sampled_curve("demo").unwrap();
                    assert!(
                        !curve.segments.is_empty(),
                        "{preset}: actual prepared data required"
                    );
                    assert!(
                        curve
                            .segments
                            .iter()
                            .flatten()
                            .all(|p| p.x.is_finite() && p.y.is_finite())
                    );
                    if preset == "reciprocal" {
                        assert!(
                            curve
                                .segments
                                .iter()
                                .all(|s| s.windows(2).all(|p| !(p[0].x < 0. && p[1].x > 0.)))
                        );
                    }
                    if preset == "ln" {
                        assert!(curve.segments.iter().flatten().all(|p| p.x > 0.));
                    }
                    if preset == "sqrt" {
                        assert!(curve.segments.iter().flatten().all(|p| p.x >= 0.));
                    }
                    if preset == "piecewise" {
                        assert!(
                            curve
                                .segments
                                .iter()
                                .all(|s| s.windows(2).all(|p| p[0].y == p[1].y))
                        );
                    }
                })
                .unwrap();
            showcase.declarative.runtime_mut().render(size);
            assert_eq!(
                showcase
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |w| w.bounds())
                    .unwrap(),
                baseline,
                "{preset} must not widen its slot"
            );
        }
        assert!(showcase.execute("plot-locked"));
        showcase
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let p = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                let before = p.view();
                assert!(!p.pan_pixels(Vec2::new(80., 40.)).unwrap());
                let center = p.world_to_screen(PlotPoint::new(0., 0.)).unwrap();
                assert!(!p.zoom_at(2., center).unwrap());
                assert_eq!(p.view(), before);
                assert!(
                    p.set_view(PlotView {
                        x: [2., 1.],
                        y: [-1., 1.]
                    })
                    .is_err()
                );
                assert_eq!(p.view(), before);
            })
            .unwrap();
        assert!(showcase.execute("plot-both"));
        showcase
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let p = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                let before = p.view();
                p.pan_pixels(Vec2::new(80., 40.)).unwrap();
                assert_ne!(p.view(), before);
            })
            .unwrap();
    }
}

#[test]
fn plot_source_switch_after_idle_advances_through_the_actual_host_frame_loop() {
    fn source(showcase: &UiShowcase, command: &str) -> eui::WidgetId {
        fn find(
            widget: &dyn Widget,
            showcase: &UiShowcase,
            command: &str,
        ) -> Option<eui::WidgetId> {
            if showcase.declarative.command_for(widget.id()) == Some(command) {
                return Some(widget.id());
            }
            let mut found = None;
            widget.visit_all_children(&mut |child| {
                if found.is_none() {
                    found = find(child, showcase, command);
                }
            });
            found
        }
        find(
            showcase.declarative.runtime().scene().root(),
            showcase,
            command,
        )
        .unwrap()
    }
    fn command(showcase: &mut UiShowcase, command: &str, size: Vec2) {
        let mut frame = eui::UiFrame::default();
        frame.actions.push(eui::UiAction::new(
            source(showcase, command),
            eui::UiActionKind::Activated,
        ));
        eui_winit::EuiApplication::process_frame(showcase, frame, size);
    }
    fn idle(showcase: &mut UiShowcase, size: Vec2) {
        let input = input::UiInputCollector::default().next_frame_with_delta(None, 1. / 60.);
        let frame = eui_winit::EuiApplication::update(showcase, &input, size);
        eui_winit::EuiApplication::process_frame(showcase, frame, size);
    }
    fn state(showcase: &UiShowcase, id: eui::WidgetId) -> (bool, usize) {
        showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                let p = w.as_any().downcast_ref::<Plot>().unwrap();
                (
                    matches!(p.series_status("demo"), Some(PlotStatus::Sampling)),
                    p.sampled_curve("demo")
                        .unwrap()
                        .segments
                        .iter()
                        .map(Vec::len)
                        .sum(),
                )
            })
            .unwrap()
    }
    let mut showcase = UiShowcase::build();
    let size = Vec2::new(1600., 1000.);
    let frame = eui_winit::EuiApplication::update(&mut showcase, &Default::default(), size);
    eui_winit::EuiApplication::process_frame(&mut showcase, frame, size);
    command(&mut showcase, "nav-plots", size);
    let id = showcase.declarative.output().id("plot-preview").unwrap();
    for _ in 0..40 {
        idle(&mut showcase, size);
    }
    assert!(!state(&showcase, id).0);
    assert!(state(&showcase, id).1 > 0);
    for next in ["plot-exp", "plot-reciprocal"] {
        command(&mut showcase, next, size);
        assert!(
            state(&showcase, id).0,
            "{next} must create work after the previous source settled"
        );
        for _ in 0..40 {
            idle(&mut showcase, size);
            if !state(&showcase, id).0 {
                break;
            }
        }
        assert!(
            !state(&showcase, id).0,
            "{next} must finish through idle Host updates"
        );
        assert!(
            state(&showcase, id).1 > 0,
            "{next} must publish real sampled geometry"
        );
        for _ in 0..4 {
            idle(&mut showcase, size);
        }
        assert!(
            !showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, Widget::needs_frame)
                .unwrap()
        );
    }
}

#[test]
fn quadratic_presets_publish_independent_expected_geometry_and_valid_formula_in_host_frames() {
    let mut showcase = UiShowcase::build();
    assert!(showcase.execute("nav-plots"));
    let plot_id = showcase.declarative.output().id("plot-preview").unwrap();
    let formula_id = showcase.declarative.output().id("plot-formula").unwrap();
    for size in [Vec2::new(1600., 1000.), Vec2::new(1180., 720.)] {
        let tick = |showcase: &mut UiShowcase| {
            let input = input::UiInputCollector::default().next_frame_with_delta(None, 1. / 60.);
            let frame = eui_winit::EuiApplication::update(showcase, &input, size);
            eui_winit::EuiApplication::process_frame(showcase, frame, size);
            showcase.declarative.runtime_mut().render(size);
        };
        tick(&mut showcase);
        let baseline = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(plot_id, Widget::bounds)
            .unwrap();
        assert!(baseline.width() > 200. && baseline.height() > 100.);
        for (case, expected, roots) in [
            ("three", [1., -2., -3.], vec![-1., 3.]),
            ("two", [1., -2., -3.], vec![-1., 3.]),
            ("double", [1., -2., 1.], vec![1.]),
            ("none", [1., 0., 1.], vec![]),
            ("down", [-2., 4., 6.], vec![-1., 3.]),
            ("line", [0., 2., 1.], vec![-0.5]),
        ] {
            assert!(showcase.execute(&format!("plot-quadratic-{case}")));
            for _ in 0..80 {
                tick(&mut showcase);
                if !showcase
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(plot_id, Widget::needs_frame)
                    .unwrap()
                {
                    break;
                }
            }
            showcase.declarative.runtime().scene().with_widget(plot_id, |widget| {
                let plot = widget.as_any().downcast_ref::<Plot>().unwrap();
                assert!(!plot.needs_frame(), "{case}: Host must finish sampling");
                assert_eq!(plot.bounds(), baseline, "{case}: formula and samples must not widen the slot");
                assert!(plot.bounds().min.x >= 0. && plot.bounds().max.x <= size.x + 0.01);
                for key in if case == "three" { vec!["demo", "vertex", "factored"] } else { vec!["demo"] } {
                    assert!(!matches!(plot.series_status(key), Some(PlotStatus::Error(_))));
                    let geometry = plot.sampled_curve(key).expect("actual Plot geometry");
                    let points: Vec<_> = geometry.segments.iter().flatten().collect();
                    assert!(points.len() >= 3, "{case}/{key}: prepared geometry required");
                    assert!(points.iter().any(|point| point.x < 0.));
                    assert!(points.iter().any(|point| point.x > 2.));
                    for point in points {
                        assert!(point.x.is_finite() && point.y.is_finite());
                        let y = expected[0] * point.x * point.x + expected[1] * point.x + expected[2];
                        assert!((point.y-y).abs() <= 1e-11 * y.abs().max(1.), "{case}/{key}: {point:?} differs from independent expanded coefficients");
                    }
                }
                // Root vectors are independent, hand-computed acceptance values.
                for x in roots {
                    assert!((expected[0]*x*x+expected[1]*x+expected[2]).abs()<1e-12);
                }
            }).unwrap();
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(formula_id, |widget| {
                    let formula = widget.as_any().downcast_ref::<eui::MathFormula>().unwrap();
                    assert_eq!(
                        formula.status(),
                        eui::MathFormulaStatus::Ready,
                        "{case}: {:?}",
                        formula.diagnostic()
                    );
                    let (metrics, baseline) = formula.formula_metrics().unwrap();
                    assert!(
                        metrics.x.is_finite()
                            && metrics.y.is_finite()
                            && metrics.x > 0.
                            && metrics.y > 0.
                            && baseline.is_finite()
                    );
                })
                .unwrap();
        }
    }
}
