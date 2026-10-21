//! Demo presets over the public, independent Plot API; no Blueprint or project service.
use eui::DeclarativeUi;
use eui_components::plot::{PlotAnnotation, PlotPoint, Sample};
use eui_components::{Plot, PlotAspect, PlotAxes, PlotTickPlacement, PlotView};
use math::Color32;
pub(crate) fn execute(ui: &mut DeclarativeUi, command: &str) -> bool {
    let Some(preset) = command.strip_prefix("plot-") else {
        return false;
    };
    if ![
        "sin",
        "exp",
        "reciprocal",
        "ln",
        "sqrt",
        "piecewise",
        "points",
        "quadratic-three",
        "quadratic-two",
        "quadratic-double",
        "quadratic-none",
        "quadratic-down",
        "quadratic-line",
        "reset",
        "fit",
        "x",
        "y",
        "both",
        "locked",
        "equal",
        "ticks-axes",
        "ticks-frame",
    ]
    .contains(&preset)
    {
        return false;
    }
    let formula = match preset {
        "quadratic-three" => Some(r"x^2-2x-3=(x-1)^2-4=(x+1)(x-3)"),
        "quadratic-two" => Some(r"y=x^2-2x-3"),
        "quadratic-double" => Some(r"y=(x-1)^2"),
        "quadratic-none" => Some(r"y=x^2+1"),
        "quadratic-down" => Some(r"y=-2(x-1)^2+8"),
        "quadratic-line" => Some(r"a=0,\quad y=2x+1"),
        "sin" => Some(r"y=\mathrm{sin}(x)"),
        "exp" => Some(r"y=e^x"),
        "reciprocal" => Some(r"y=\frac{1}{x}"),
        "ln" => Some(r"y=\mathrm{ln}(x)"),
        "sqrt" => Some(r"y=\sqrt{x}"),
        "piecewise" => Some(r"y=\begin{cases}-2&x<0\\2&x\ge0\end{cases}"),
        "points" => Some(r"\text{Static points}"),
        _ => None,
    };
    if let Some(formula) = formula
        && let Some(id) = ui.output().id("plot-formula")
    {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::MathFormula>()
                    .unwrap()
                    .set_text(formula)
            });
    }
    let Some(id) = ui.output().id("plot-preview") else {
        return false;
    };
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            let p = w.as_any_mut().downcast_mut::<Plot>().expect("Plot preview");
            match preset {
                "ticks-axes" => p.set_tick_placement(PlotTickPlacement::Axes),
                "ticks-frame" => p.set_tick_placement(PlotTickPlacement::Frame),
                "reset" => {
                    let _ = p.reset_view();
                }
                "fit" => {
                    let _ = p.fit_data();
                }
                "x" | "y" | "both" | "locked" => {
                    let _ = p.set_aspect(PlotAspect::Independent);
                    let a = match preset {
                        "x" => PlotAxes::X,
                        "y" => PlotAxes::Y,
                        "locked" => PlotAxes::None,
                        _ => PlotAxes::Both,
                    };
                    let _ = p.set_navigation(a, a);
                }
                "equal" => {
                    let _ = p.set_navigation(PlotAxes::Both, PlotAxes::Both);
                    let _ = p.set_aspect(PlotAspect::EqualUnits);
                }
                _ => {
                    p.clear_series();
                    p.set_annotations(Vec::new()).unwrap();
                    p.clear_traces();
                    let _ = p.set_aspect(PlotAspect::Independent);
                    let _ = p.set_navigation(PlotAxes::Both, PlotAxes::Both);
                    let view = if preset == "exp" {
                        PlotView::new([-4., 4.], [-1., 12.])
                    } else {
                        PlotView::new([-8., 8.], [-5., 5.])
                    }
                    .unwrap();
                    p.set_initial_view(view).unwrap();
                    let color = Color32::from_rgb(243, 151, 58);
                    if preset.starts_with("quadratic-") {
                        p.set_initial_view(PlotView::new([-6., 6.], [-9., 9.]).unwrap())
                            .unwrap();
                        let (a, b, c) = match preset {
                            "quadratic-double" => (1., -2., 1.),
                            "quadratic-none" => (1., 0., 1.),
                            "quadratic-down" => (-2., 4., 6.),
                            "quadratic-line" => (0., 2., 1.),
                            _ => (1., -2., -3.),
                        };
                        p.set_function("demo", "一般式", color, move |x| {
                            Sample::from_finite(a * x * x + b * x + c)
                        })
                        .unwrap();
                        if preset == "quadratic-three" {
                            p.set_function(
                                "vertex",
                                "顶点式",
                                Color32::from_rgb(85, 185, 240),
                                |x| Sample::valid((x - 1.).powi(2) - 4.),
                            )
                            .unwrap();
                            p.set_function(
                                "factored",
                                "交点式",
                                Color32::from_rgb(194, 129, 230),
                                |x| Sample::valid((x + 1.) * (x - 3.)),
                            )
                            .unwrap();
                        }
                        let polynomial = math::polynomial::Polynomial2::new(a, b, c).unwrap();
                        let mut annotations = Vec::new();
                        if let Some((x, y)) = polynomial.vertex() {
                            annotations.push(PlotAnnotation::Point {
                                position: PlotPoint::new(x, y),
                                label: "V".into(),
                                color,
                            });
                            annotations.push(PlotAnnotation::Vertical {
                                x,
                                label: "axis".into(),
                                color,
                            });
                        }
                        use math::polynomial::RealRoots;
                        let roots = match polynomial.roots().unwrap() {
                            RealRoots::One(x) => vec![x],
                            RealRoots::Two(x, y) => vec![x, y],
                            _ => Vec::new(),
                        };
                        for (i, x) in roots.into_iter().enumerate() {
                            annotations.push(PlotAnnotation::Point {
                                position: PlotPoint::new(x, 0.),
                                label: format!("x{}", i + 1),
                                color,
                            });
                        }
                        p.set_annotations(annotations).unwrap();
                    } else if preset == "points" {
                        p.set_points(
                            "demo",
                            "静态点列",
                            color,
                            vec![vec![
                                PlotPoint::new(-4., -1.),
                                PlotPoint::new(-2., 2.),
                                PlotPoint::new(0., 1.),
                                PlotPoint::new(2., 3.),
                                PlotPoint::new(4., 0.),
                            ]],
                        )
                        .unwrap();
                    } else {
                        let name = preset.to_owned();
                        p.set_function("demo", preset, color, move |x| match name.as_str() {
                            "exp" => Sample::from_finite(x.exp()),
                            "reciprocal" => {
                                if x == 0. {
                                    Sample::gap()
                                } else {
                                    Sample::from_finite(1. / x)
                                }
                            }
                            "ln" => {
                                if x > 0. {
                                    Sample::from_finite(x.ln())
                                } else {
                                    Sample::gap()
                                }
                            }
                            "sqrt" => {
                                if x >= 0. {
                                    Sample::from_finite(x.sqrt())
                                } else {
                                    Sample::gap()
                                }
                            }
                            "piecewise" => Sample::valid(if x < 0. { -2. } else { 2. }),
                            _ => Sample::valid(x.sin()),
                        })
                        .unwrap();
                    }
                }
            }
        });
    true
}
