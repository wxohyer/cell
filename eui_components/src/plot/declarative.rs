use super::*;
use eui::{
    DeclarativeError, LayoutParticipation, UiActionKind, WidgetChildPolicy, WidgetDescriptor,
    WidgetFactoryRegistry, WidgetLayoutCapability, WidgetLayoutDescriptor,
};
pub(crate) fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    let mut d = WidgetDescriptor::custom("Plot");
    d.child_policy = WidgetChildPolicy::None;
    d.properties = [
        "x-min",
        "x-max",
        "y-min",
        "y-max",
        "pan-axes",
        "zoom-axes",
        "equal-units",
        "tick-placement",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    d.actions = vec![
        UiActionKind::ViewChanged,
        UiActionKind::Pressed,
        UiActionKind::Released,
        UiActionKind::Cancelled,
    ];
    registry.register_composite_descriptor(d, |_, element, _| {
        let (view, pan, zoom, aspect) = author_values(element)?;
        let mut p = Plot::new();
        p.set_tick_placement(tick_placement(element)?);
        p.set_initial_view(view)
            .map_err(|e| DeclarativeError::Build {
                tag: "Plot".into(),
                message: e.to_string(),
            })?;
        p.set_navigation(pan, zoom)
            .map_err(|e| DeclarativeError::Build {
                tag: "Plot".into(),
                message: e.to_string(),
            })?;
        p.set_aspect(aspect).map_err(|e| DeclarativeError::Build {
            tag: "Plot".into(),
            message: e.to_string(),
        })?;
        Ok(Box::new(p))
    })?;
    registry.register_author_validator("Plot", |element| author_values(element).map(|_| ()))?;
    registry.register_layout_descriptor(
        "Plot",
        WidgetLayoutDescriptor {
            capability: WidgetLayoutCapability::Slot,
            participation: Some(LayoutParticipation::Flow),
            ..Default::default()
        },
    )
}

// Shared by the pure author contract and the actual widget factory.
fn author_values(
    element: &eui::UiElement,
) -> Result<(PlotView, PlotAxes, PlotAxes, PlotAspect), DeclarativeError> {
    let error = |s: String| DeclarativeError::Build {
        tag: "Plot".into(),
        message: s,
    };
    let number = |key: &str, default: f64| -> Result<f64, DeclarativeError> {
        element
            .attribute(key)
            .map(|s| {
                s.parse::<f64>()
                    .map_err(|_| error(format!("{key} must be a finite number")))
            })
            .unwrap_or(Ok(default))
    };
    tick_placement(element)?;
    let view = PlotView::new(
        [number("x-min", -10.)?, number("x-max", 10.)?],
        [number("y-min", -6.)?, number("y-max", 6.)?],
    )
    .map_err(|e| error(e.to_string()))?;
    let axes = |key: &str| -> Result<PlotAxes, DeclarativeError> {
        match element.attribute(key).unwrap_or("both") {
            "both" => Ok(PlotAxes::Both),
            "x" => Ok(PlotAxes::X),
            "y" => Ok(PlotAxes::Y),
            "none" => Ok(PlotAxes::None),
            _ => Err(error(format!("invalid {key}"))),
        }
    };
    let aspect = match element.attribute("equal-units") {
        Some("true") => PlotAspect::EqualUnits,
        None | Some("false") => PlotAspect::Independent,
        _ => return Err(error("equal-units must be true or false".into())),
    };
    Ok((view, axes("pan-axes")?, axes("zoom-axes")?, aspect))
}

pub(super) fn configuration(
    element: &eui::UiElement,
) -> Result<PlotConfiguration, DeclarativeError> {
    let (view, pan, zoom, aspect) = author_values(element)?;
    Ok(PlotConfiguration {
        view,
        pan,
        zoom,
        aspect,
    })
}

pub(super) fn tick_placement(
    element: &eui::UiElement,
) -> Result<PlotTickPlacement, DeclarativeError> {
    match element.attribute("tick-placement").unwrap_or("frame") {
        "axes" => Ok(PlotTickPlacement::Axes),
        "frame" => Ok(PlotTickPlacement::Frame),
        _ => Err(DeclarativeError::Build {
            tag: "Plot".into(),
            message: "tick-placement must be axes or frame".into(),
        }),
    }
}
