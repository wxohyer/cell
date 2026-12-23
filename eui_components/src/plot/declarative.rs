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
        "show-range-pill",
        "curve-width",
        WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE,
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
    registry.register_authoring_leaf::<Plot>(
        d,
        WidgetLayoutDescriptor {
            capability: WidgetLayoutCapability::Slot,
            participation: Some(LayoutParticipation::Flow),
            ..Default::default()
        },
    )
}

impl eui::AuthoringLeaf for Plot {
    type Configuration = (PlotConfiguration, PlotTickPlacement, bool, Option<f32>);
    fn parse(
        attributes: &std::collections::BTreeMap<String, String>,
        _: &str,
        _: &eui::ResolvedStyle,
    ) -> Result<Self::Configuration, DeclarativeError> {
        let error = |message: String| DeclarativeError::Build {
            tag: "Plot".into(),
            message,
        };
        let show_range_pill = match attributes.get("show-range-pill").map(String::as_str) {
            None | Some("true") => true,
            Some("false") => false,
            _ => return Err(error("show-range-pill must be true or false".into())),
        };
        let curve_width = match attributes.get("curve-width") {
            Some(raw) => {
                let w = raw
                    .parse::<f32>()
                    .map_err(|_| error("curve-width must be a finite number in 0.5..=12".into()))?;
                if !w.is_finite() || !(0.5..=12.).contains(&w) {
                    return Err(error("curve-width must be a finite number in 0.5..=12".into()));
                }
                Some(w)
            }
            None => None,
        };
        Ok((
            author_values(attributes)?,
            parse_tick(attributes)?,
            show_range_pill,
            curve_width,
        ))
    }

    fn from_configuration(
        (config, tick, show_range_pill, curve_width): Self::Configuration,
    ) -> Result<Self, DeclarativeError> {
        let mut plot = Plot::new();
        let error = |e: PlotError| DeclarativeError::Build {
            tag: "Plot".into(),
            message: e.to_string(),
        };
        plot.set_tick_placement(tick);
        plot.set_show_range_pill(show_range_pill);
        if let Some(width) = curve_width {
            plot.set_curve_width(width).map_err(error)?;
        }
        plot.set_initial_view(config.view).map_err(error)?;
        plot.set_navigation(config.pan, config.zoom)
            .map_err(error)?;
        plot.set_aspect(config.aspect).map_err(error)?;
        Ok(plot)
    }

    fn factory_upper(bytes: u64) -> Option<eui::declarative::AuthoringValidationUpper> {
        // The projected view, axes, style and tick are inline. The initial
        // series/annotations/traces Vecs are empty. The only extra Strings
        // are bounded error messages with static field names (under 128 B).
        // At most eight parameter lookups and four decimal parses. Charge
        // each a scan of all input bytes and the scalar view checks.
        Some(eui::declarative::AuthoringValidationUpper {
            staged_bytes: 2 * (128 + 32),
            work_units: bytes.checked_add(128)?.checked_mul(12)?,
        })
    }
}

// Shared by the pure author contract and the actual widget factory.
fn author_values(
    attributes: &std::collections::BTreeMap<String, String>,
) -> Result<PlotConfiguration, DeclarativeError> {
    let error = |s: String| DeclarativeError::Build {
        tag: "Plot".into(),
        message: s,
    };
    let number = |key: &str, default: f64| -> Result<f64, DeclarativeError> {
        attributes
            .get(key)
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
        match attributes.get(key).map(String::as_str).unwrap_or("both") {
            "both" => Ok(PlotAxes::Both),
            "x" => Ok(PlotAxes::X),
            "y" => Ok(PlotAxes::Y),
            "none" => Ok(PlotAxes::None),
            _ => Err(error(format!("invalid {key}"))),
        }
    };
    let aspect = match attributes.get("equal-units").map(String::as_str) {
        Some("true") => PlotAspect::EqualUnits,
        None | Some("false") => PlotAspect::Independent,
        _ => return Err(error("equal-units must be true or false".into())),
    };
    Ok(PlotConfiguration {
        view,
        pan: axes("pan-axes")?,
        zoom: axes("zoom-axes")?,
        aspect,
    })
}

pub(super) fn configuration(
    element: &eui::UiElement,
) -> Result<PlotConfiguration, DeclarativeError> {
    tick_placement(element)?;
    author_values(&element.attributes)
}

pub(super) fn tick_placement(
    element: &eui::UiElement,
) -> Result<PlotTickPlacement, DeclarativeError> {
    parse_tick(&element.attributes)
}

fn parse_tick(
    attributes: &std::collections::BTreeMap<String, String>,
) -> Result<PlotTickPlacement, DeclarativeError> {
    match attributes
        .get("tick-placement")
        .map(String::as_str)
        .unwrap_or("frame")
    {
        "axes" => Ok(PlotTickPlacement::Axes),
        "frame" => Ok(PlotTickPlacement::Frame),
        _ => Err(DeclarativeError::Build {
            tag: "Plot".into(),
            message: "tick-placement must be axes or frame".into(),
        }),
    }
}
