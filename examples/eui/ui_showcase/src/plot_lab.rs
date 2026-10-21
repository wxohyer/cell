//! Demo presets over the public, independent Plot API; no Blueprint or project service.
use eui::DeclarativeUi;
use eui_components::plot::{PlotPoint, Sample};
use eui_components::{Plot, PlotAspect, PlotAxes, PlotView};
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
        "reset",
        "fit",
        "x",
        "y",
        "both",
        "locked",
        "equal",
    ]
    .contains(&preset)
    {
        return false;
    }
    let Some(id) = ui.output().id("plot-preview") else {
        return false;
    };
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            let p = w.as_any_mut().downcast_mut::<Plot>().expect("Plot preview");
            match preset {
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
                    if preset == "points" {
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
