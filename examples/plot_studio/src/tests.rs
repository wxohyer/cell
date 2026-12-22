use super::*;
use eui::Widget;

fn step_frame(app: &mut PlotStudio, size: Vec2) {
    app.ui.runtime_mut().advance_time(1. / 60.);
    let frame = app.ui.runtime_mut().update(size);
    app.process_frame(frame, size);
}

#[test]
fn studio_initializes_and_samples_blueprint_math_expressions() {
    let mut app = PlotStudio::new();
    let size = Vec2::new(1280., 820.);
    step_frame(&mut app, size);
    let _ = app.ui.runtime_mut().render(size);

    let plot_id = app.ui.output().id("plot").expect("plot widget");
    app.ui
        .runtime()
        .scene()
        .with_widget(plot_id, |w| {
            let plot = w.as_any().downcast_ref::<Plot>().unwrap();
            assert!(
                plot.bounds().width() > 600.,
                "plot should dominate left pane"
            );
            assert!(plot.bounds().height() > 500.);
            assert_eq!(plot.tick_placement(), PlotTickPlacement::Axes);
            assert!(
                !plot.sampled_curve("f").unwrap().segments.is_empty(),
                "primary MathExpression curve f(x) should be sampled in a single frame"
            );
            assert!(
                !plot.sampled_curve("g").unwrap().segments.is_empty(),
                "secondary MathExpression curve g(x) should be sampled"
            );
        })
        .unwrap();
}

#[test]
fn preset_switch_triggers_curve_morph_and_updates_dynamic_pins() {
    let mut app = PlotStudio::new();
    let size = Vec2::new(1280., 820.);
    step_frame(&mut app, size);

    app.apply_preset("damped", true);
    step_frame(&mut app, size);

    let plot_id = app.ui.output().id("plot").unwrap();
    app.ui
        .runtime()
        .scene()
        .with_widget(plot_id, |w| {
            let plot = w.as_any().downcast_ref::<Plot>().unwrap();
            assert!(
                plot.is_view_animating(),
                "preset switch should animate view"
            );
            assert!(
                plot.is_curve_animating(),
                "preset switch should trigger smooth curve morphing"
            );
        })
        .unwrap();

    let Some(UiValue::Text(summary)) = app.ui.view_model().get("pins.summary") else {
        panic!("missing pins.summary");
    };
    assert!(summary.contains("x:数值"));
    assert!(summary.contains("a:数值"));
    assert!(summary.contains("b:数值"));
}

#[test]
fn invalid_expression_reports_error_without_dropping_previous_curve() {
    let mut app = PlotStudio::new();
    let size = Vec2::new(1280., 820.);
    step_frame(&mut app, size);

    app.ui
        .view_model_mut()
        .insert("expr.f".into(), UiValue::Text("y = sin((x".into()));
    app.reconcile_bindings();

    let Some(UiValue::Text(status)) = app.ui.view_model().get("expr.status") else {
        panic!("missing expr.status");
    };
    assert!(
        status.contains("f(x):"),
        "expected syntax error status: {status}"
    );
    assert!(
        app.curves[0].compiled.is_some(),
        "previous valid compiled MathExpression should be retained on syntax error"
    );
}

#[test]
fn custom_variable_names_are_automatically_extracted_from_math_expression() {
    let mut app = PlotStudio::new();
    app.ui
        .view_model_mut()
        .insert("expr.f".into(), UiValue::Text("y = k * sin(w * x)".into()));
    app.reconcile_bindings();
    assert_eq!(app.params[0].name, "k");
    assert_eq!(app.params[1].name, "w");

    app.ui
        .view_model_mut()
        .insert("expr.f".into(), UiValue::Text("amp * sin(freq * x)".into()));
    app.reconcile_bindings();
    assert_eq!(app.params[0].name, "amp");
    assert_eq!(app.params[1].name, "freq");
}

#[test]
fn theme_and_tick_mode_switch_cleanly_without_panicking() {
    let mut app = PlotStudio::new();
    let size = Vec2::new(1280., 820.);
    step_frame(&mut app, size);

    app.ui
        .view_model_mut()
        .insert("ui.theme_mode".into(), UiValue::Text("light".into()));
    app.ui
        .view_model_mut()
        .insert("ui.tick_mode".into(), UiValue::Text("frame".into()));
    app.reconcile_bindings();
    step_frame(&mut app, size);
    let _ = app.ui.runtime_mut().render(size);

    let plot_id = app.ui.output().id("plot").unwrap();
    app.ui
        .runtime()
        .scene()
        .with_widget(plot_id, |w| {
            let plot = w.as_any().downcast_ref::<Plot>().unwrap();
            assert_eq!(plot.tick_placement(), PlotTickPlacement::Frame);
        })
        .unwrap();
}

#[test]
fn tangent_trace_key_points_and_formula_substitution_work() {
    let mut app = PlotStudio::new();
    let size = Vec2::new(1280., 820.);
    step_frame(&mut app, size);

    // 1. Tangent trace exists and has two endpoints.
    let plot_id = app.ui.output().id("plot").unwrap();
    app.ui
        .runtime()
        .scene()
        .with_widget(plot_id, |w| {
            let plot = w.as_any().downcast_ref::<Plot>().unwrap();
            let tangent = plot.trace_curve("tangent").expect("tangent trace present");
            assert_eq!(tangent.segments.len(), 1);
            assert_eq!(tangent.segments[0].len(), 2);
            // Key points include roots and y-intercept in addition to the probe point.
            assert!(
                plot.annotations().len() >= 4,
                "expected probe + detected key points, got {}",
                plot.annotations().len()
            );
        })
        .unwrap();

    // 2. Formula substitution replaces parameter identifiers without touching LaTeX commands.
    let vars = vec![
        ("a".to_owned(), 0.5),
        ("b".to_owned(), -1.0),
        ("c".to_owned(), -1.5),
    ];
    let substituted = substitute_formula_latex(r"y = a \cdot \sin(b \cdot x) + c", &vars);
    assert_eq!(substituted, r"y = 0.5 \cdot \sin((-1) \cdot x) + (-1.5)");

    // 3. Toggling formula mode via SegmentedControl numeric index updates MathFormula widget cleanly.
    app.ui
        .view_model_mut()
        .insert("ui.formula_mode".into(), UiValue::Number(1.0));
    app.reconcile_bindings();
    assert!(app.formula_numeric);
    let hero_id = app.ui.output().id("hero-formula").unwrap();
    app.ui
        .runtime()
        .scene()
        .with_widget(hero_id, |w| {
            let formula = w.as_any().downcast_ref::<MathFormula>().unwrap();
            let text = formula.text().unwrap_or_default();
            assert!(
                text.contains("0.5"),
                "expected substituted value in formula, got: {text}"
            );
        })
        .unwrap();
}
