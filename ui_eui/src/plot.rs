//! Narrow Plot projection adapter. No VM, provider, project or function binding.
use eui::{UiElement, Widget};
use eui_components::plot::{Plot, PlotViewMode};
pub use eui_components::plot::{
    PlotAnnotation as Annotation, PlotAspect as Aspect, PlotAxes as Axes,
    PlotConfiguration as Configuration, PlotStatus as Status, PlotView as View,
};
use math::plot::SampledCurve;
use math::{Color32, Vec2};
use std::sync::Arc;

pub fn configuration(element: &UiElement) -> Result<Configuration, String> {
    Configuration::from_element(element).map_err(|e| e.to_string())
}
pub fn normalize(mut view: View, aspect: Aspect, pixels: Vec2) -> Result<View, String> {
    view.validate().map_err(|e| e.to_string())?;
    if aspect == Aspect::EqualUnits && pixels.x > 0. && pixels.y > 0. {
        let scale = ((view.x[1] - view.x[0]) / pixels.x as f64)
            .max((view.y[1] - view.y[0]) / pixels.y as f64);
        let center = [
            view.x[0] * 0.5 + view.x[1] * 0.5,
            view.y[0] * 0.5 + view.y[1] * 0.5,
        ];
        view.x = [
            center[0] - scale * pixels.x as f64 * 0.5,
            center[0] + scale * pixels.x as f64 * 0.5,
        ];
        view.y = [
            center[1] - scale * pixels.y as f64 * 0.5,
            center[1] + scale * pixels.y as f64 * 0.5,
        ];
    }
    view.validate().map_err(|e| e.to_string())?;
    Ok(view)
}
fn plot(widget: &mut dyn Widget) -> Result<&mut Plot, String> {
    widget
        .as_any_mut()
        .downcast_mut::<Plot>()
        .ok_or_else(|| "source is not a Plot widget".into())
}
pub fn pixels(widget: &dyn Widget) -> Option<Vec2> {
    let rect = widget.as_any().downcast_ref::<Plot>()?.plot_rect();
    Some(rect.size())
}
pub fn take_view_intent(widget: &mut dyn Widget) -> Option<View> {
    widget
        .as_any_mut()
        .downcast_mut::<Plot>()?
        .take_view_request()
}
pub fn apply_view(widget: &mut dyn Widget, configuration: Configuration) -> Result<(), String> {
    configuration.view.validate().map_err(|e| e.to_string())?;
    if configuration.aspect == Aspect::EqualUnits && matches!(configuration.zoom, Axes::X | Axes::Y)
    {
        return Err("single-axis zoom conflicts with equal units".into());
    }
    let size = pixels(widget).ok_or_else(|| "source is not a Plot widget".to_owned())?;
    let actual = normalize(configuration.view, configuration.aspect, size)?;
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-10 * a.abs().max(b.abs()).max(1.0);
    if !actual
        .x
        .into_iter()
        .chain(actual.y)
        .zip(configuration.view.x.into_iter().chain(configuration.view.y))
        .all(|(a, b)| close(a, b))
    {
        return Err("exact ranges conflict with equal units".into());
    }
    let p = plot(widget)?;
    p.set_view_mode(PlotViewMode::Controlled)
        .map_err(|e| e.to_string())?;
    p.set_aspect(Aspect::Independent)
        .map_err(|e| e.to_string())?;
    p.set_navigation(configuration.pan, configuration.zoom)
        .map_err(|e| e.to_string())?;
    p.set_aspect(configuration.aspect)
        .map_err(|e| e.to_string())?;
    p.set_view(configuration.view).map_err(|e| e.to_string())?;
    Ok(())
}
pub fn set_curve(
    widget: &mut dyn Widget,
    key: &str,
    label: &str,
    color: Color32,
    curve: Arc<SampledCurve>,
    visible: bool,
    status: Status,
) -> Result<(), String> {
    let p = plot(widget)?;
    p.set_sampled_curve(key, label, color, curve)
        .map_err(|e| e.to_string())?;
    p.set_series_visible(key, visible)
        .map_err(|e| e.to_string())?;
    p.set_external_status(key, status)
        .map_err(|e| e.to_string())
}

/// Display the saved series legend before the runtime supplies sampled points.
pub fn set_saved_curve_legend(
    widget: &mut dyn Widget,
    key: &str,
    label: &str,
    color: [f32; 4],
) -> Result<(), String> {
    let [red, green, blue, alpha] = color.map(|channel| (channel * 255.0).round() as u8);
    let color = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
    let plot = plot(widget)?;
    plot.set_points(key, label, color, Vec::new())
        .map_err(|error| error.to_string())?;
    plot.set_external_status(key, Status::AwaitingRuntime)
        .map_err(|error| error.to_string())
}

pub fn set_annotations(widget: &mut dyn Widget, items: Vec<Annotation>) -> Result<(), String> {
    plot(widget)?
        .set_annotations(items)
        .map_err(|e| e.to_string())
}
pub fn set_trace(
    widget: &mut dyn Widget,
    key: &str,
    color: Color32,
    curve: Option<Arc<SampledCurve>>,
) -> Result<(), String> {
    let p = plot(widget)?;
    if let Some(curve) = curve {
        p.set_trace(key, color, curve).map_err(|e| e.to_string())?;
    } else {
        p.remove_trace(key);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_curve_legend_waits_for_runtime_without_sampling() {
        let mut plot = Plot::new();
        set_saved_curve_legend(
            &mut plot,
            "saved-curve",
            "Saved curve",
            [0.1, 0.2, 0.3, 1.0],
        )
        .unwrap();
        assert_eq!(
            plot.series_status("saved-curve"),
            Some(&Status::AwaitingRuntime)
        );
        assert!(
            plot.sampled_curve("saved-curve")
                .unwrap()
                .segments
                .is_empty()
        );
        assert_eq!(plot.advance_sampling(), 0);
    }
}
