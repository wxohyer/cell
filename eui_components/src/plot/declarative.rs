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
        let mut p = Plot::new();
        p.set_initial_view(view).map_err(|e| error(e.to_string()))?;
        p.set_navigation(axes("pan-axes")?, axes("zoom-axes")?)
            .map_err(|e| error(e.to_string()))?;
        match element.attribute("equal-units") {
            Some("true") => p
                .set_aspect(PlotAspect::EqualUnits)
                .map_err(|e| error(e.to_string()))?,
            None | Some("false") => {}
            _ => return Err(error("equal-units must be true or false".into())),
        }
        Ok(Box::new(p))
    })?;
    registry.register_layout_descriptor(
        "Plot",
        WidgetLayoutDescriptor {
            capability: WidgetLayoutCapability::Slot,
            participation: Some(LayoutParticipation::Flow),
            ..Default::default()
        },
    )
}
