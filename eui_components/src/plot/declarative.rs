use super::*;
use eui::{
    DeclarativeError, LayoutParticipation, PropertyKind, UiActionKind, WidgetChildPolicy,
    WidgetDescriptor, WidgetFactoryRegistry, WidgetLayoutCapability, WidgetLayoutDescriptor,
    WidgetPropertyMeta,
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
        "show-area-fill",
        "curve-width",
        "annotations",
        WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    // 属性元数据与内置控件同源声明，供发现接口与属性编辑器共用。
    let axis = |name: &'static str, default: &'static str| {
        let mut meta = WidgetPropertyMeta::new(name, PropertyKind::Number);
        meta.default = Some(default);
        meta.literal_text = true;
        meta.token_allowed = Some(false);
        meta
    };
    let axes = |name: &'static str| {
        let mut meta = WidgetPropertyMeta::new(name, PropertyKind::Enum);
        meta.choices = &[("both", "both"), ("x", "x"), ("y", "y"), ("none", "none")];
        meta.default = Some("both");
        meta
    };
    let boolean = |name: &'static str, default: &'static str| {
        let mut meta = WidgetPropertyMeta::new(name, PropertyKind::Boolean);
        meta.default = Some(default);
        meta
    };
    d.property_meta = vec![
        axis("x-min", "-10"),
        axis("x-max", "10"),
        axis("y-min", "-6"),
        axis("y-max", "6"),
        axes("pan-axes"),
        axes("zoom-axes"),
        boolean("equal-units", "false"),
        {
            let mut meta = WidgetPropertyMeta::new("tick-placement", PropertyKind::Enum);
            meta.choices = &[("axes", "axes"), ("frame", "frame")];
            meta.default = Some("frame");
            meta
        },
        boolean("show-range-pill", "true"),
        boolean("show-area-fill", "true"),
        {
            let mut meta = WidgetPropertyMeta::new("curve-width", PropertyKind::Number);
            meta.min = Some(0.5);
            meta.max = Some(12.0);
            meta.step = Some(0.5);
            meta.default = Some("2.5");
            meta
        },
        {
            let mut meta = WidgetPropertyMeta::new("annotations", PropertyKind::Text);
            meta.literal_text = true;
            meta.token_allowed = Some(false);
            meta
        },
        {
            let mut meta = WidgetPropertyMeta::new(
                WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE,
                PropertyKind::Enum,
            );
            meta.choices = &[("direct", "direct"), ("cached", "cached")];
            meta.default = Some("direct");
            meta
        },
    ];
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
    type Configuration = (
        PlotConfiguration,
        PlotTickPlacement,
        bool,
        bool,
        Option<f32>,
    );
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
        let show_area_fill = match attributes.get("show-area-fill").map(String::as_str) {
            None | Some("true") => true,
            Some("false") => false,
            _ => return Err(error("show-area-fill must be true or false".into())),
        };
        let curve_width = match attributes.get("curve-width") {
            Some(raw) => {
                let w = raw
                    .parse::<f32>()
                    .map_err(|_| error("curve-width must be a finite number in 0.5..=12".into()))?;
                if !w.is_finite() || !(0.5..=12.).contains(&w) {
                    return Err(error(
                        "curve-width must be a finite number in 0.5..=12".into(),
                    ));
                }
                Some(w)
            }
            None => None,
        };
        if let Some(raw) = attributes.get("annotations") {
            parse_annotations(raw).map_err(error)?;
        }
        Ok((
            author_values(attributes)?,
            parse_tick(attributes)?,
            show_range_pill,
            show_area_fill,
            curve_width,
        ))
    }

    fn from_configuration(
        (config, tick, show_range_pill, show_area_fill, curve_width): Self::Configuration,
    ) -> Result<Self, DeclarativeError> {
        let mut plot = Plot::new();
        let error = |e: PlotError| DeclarativeError::Build {
            tag: "Plot".into(),
            message: e.to_string(),
        };
        plot.set_tick_placement(tick);
        plot.set_show_range_pill(show_range_pill);
        plot.set_show_area_fill(show_area_fill);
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
        // Bound declarative Plot parsing linearly in input bytes (covers optional JSON annotations).
        Some(eui::declarative::AuthoringValidationUpper {
            staged_bytes: bytes.checked_mul(4)?.checked_add(512)?,
            work_units: bytes.checked_add(128)?.checked_mul(16)?,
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

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum AnnotationColor {
    Rgba([f32; 4]),
    Hex(String),
}

impl AnnotationColor {
    fn into_color32(self) -> Result<Color32, String> {
        match self {
            Self::Rgba([r, g, b, a]) => {
                if ![r, g, b, a]
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                {
                    return Err("annotation color RGBA channels must be in 0..=1".into());
                }
                Ok(Color32::from_rgba_unmultiplied(
                    (r * 255.0).round() as u8,
                    (g * 255.0).round() as u8,
                    (b * 255.0).round() as u8,
                    (a * 255.0).round() as u8,
                ))
            }
            Self::Hex(raw) => {
                let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
                let byte = |i: usize| {
                    u8::from_str_radix(&hex[i..i + 2], 16)
                        .map_err(|_| "invalid hex annotation color".to_owned())
                };
                match hex.len() {
                    6 => Ok(Color32::from_rgb(byte(0)?, byte(2)?, byte(4)?)),
                    8 => Ok(Color32::from_rgba_unmultiplied(
                        byte(0)?,
                        byte(2)?,
                        byte(4)?,
                        byte(6)?,
                    )),
                    _ => Err("hex annotation color must be #RRGGBB or #RRGGBBAA".into()),
                }
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum DeclarativePlotAnnotation {
    Point {
        x: f64,
        y: f64,
        #[serde(default)]
        label: String,
        #[serde(default)]
        color: Option<AnnotationColor>,
    },
    Vertical {
        x: f64,
        #[serde(default)]
        label: String,
        #[serde(default)]
        color: Option<AnnotationColor>,
    },
    Horizontal {
        y: f64,
        #[serde(default)]
        label: String,
        #[serde(default)]
        color: Option<AnnotationColor>,
    },
}

pub fn parse_annotations(raw: &str) -> Result<Vec<PlotAnnotation>, String> {
    if raw.len() > 32 * 1024 {
        return Err("annotations JSON exceeds 32 KiB".into());
    }
    let items: Vec<DeclarativePlotAnnotation> =
        serde_json::from_str(raw).map_err(|e| format!("invalid Plot annotations JSON: {e}"))?;
    if items.len() > 128 {
        return Err("Plot annotations cannot exceed 128 items".into());
    }
    let default_color = Color32::from_rgb(0x85, 0xb6, 0xff);
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            DeclarativePlotAnnotation::Point { x, y, label, color } => {
                if !x.is_finite() || !y.is_finite() || x.abs() > 1e150 || y.abs() > 1e150 {
                    return Err("annotation point coordinates must be finite".into());
                }
                if label.len() > 256 {
                    return Err("annotation label exceeds 256 bytes".into());
                }
                let color = match color {
                    Some(c) => c.into_color32()?,
                    None => default_color,
                };
                out.push(PlotAnnotation::Point {
                    position: PlotPoint::new(x, y),
                    label,
                    color,
                });
            }
            DeclarativePlotAnnotation::Vertical { x, label, color } => {
                if !x.is_finite() || x.abs() > 1e150 {
                    return Err("annotation vertical x must be finite".into());
                }
                if label.len() > 256 {
                    return Err("annotation label exceeds 256 bytes".into());
                }
                let color = match color {
                    Some(c) => c.into_color32()?,
                    None => default_color,
                };
                out.push(PlotAnnotation::Vertical { x, label, color });
            }
            DeclarativePlotAnnotation::Horizontal { y, label, color } => {
                if !y.is_finite() || y.abs() > 1e150 {
                    return Err("annotation horizontal y must be finite".into());
                }
                if label.len() > 256 {
                    return Err("annotation label exceeds 256 bytes".into());
                }
                let color = match color {
                    Some(c) => c.into_color32()?,
                    None => default_color,
                };
                out.push(PlotAnnotation::Horizontal { y, label, color });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_annotations_supports_point_vertical_horizontal_and_colors() {
        let raw = r##"[
            {"kind":"point","x":1.5,"y":-2.0,"label":"V","color":"#38bdf8"},
            {"kind":"vertical","x":0.0,"label":"axis","color":[1.0,0.5,0.0,0.8]},
            {"kind":"horizontal","y":3.0}
        ]"##;
        let items = parse_annotations(raw).unwrap();
        assert_eq!(items.len(), 3);
        assert!(matches!(
            &items[0],
            PlotAnnotation::Point { position, label, color }
            if (position.x - 1.5).abs() < 1e-12
                && (position.y + 2.0).abs() < 1e-12
                && label == "V"
                && *color == Color32::from_rgb(0x38, 0xbd, 0xf8)
        ));
        assert!(matches!(
            &items[1],
            PlotAnnotation::Vertical { x, label, .. } if *x == 0.0 && label == "axis"
        ));
        assert!(matches!(
            &items[2],
            PlotAnnotation::Horizontal { y, label, .. } if *y == 3.0 && label.is_empty()
        ));
    }

    #[test]
    fn parse_annotations_rejects_invalid_items_and_budgets() {
        assert!(parse_annotations("not json").is_err());
        assert!(parse_annotations(r#"[{"kind":"point","x":1,"y":2,"extra":true}]"#).is_err());
        assert!(parse_annotations(r##"[{"kind":"point","x":1,"y":2,"color":"#fff"}]"##).is_err());
        let too_many = format!(
            "[{}]",
            std::iter::repeat_n(r#"{"kind":"vertical","x":0}"#, 129)
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(parse_annotations(&too_many).is_err());
        let too_large = format!(
            r#"[{{"kind":"vertical","x":0,"label":"{}"}}]"#,
            "a".repeat(33 * 1024)
        );
        assert!(parse_annotations(&too_large).is_err());
    }

    #[test]
    fn plot_series_style_validates_width_and_stores_line_style() {
        let mut plot = Plot::new();
        plot.set_points(
            "k",
            "curve",
            Color32::from_rgb(255, 255, 255),
            vec![vec![PlotPoint::new(0.0, 0.0), PlotPoint::new(1.0, 1.0)]],
        )
        .unwrap();
        plot.set_series_style("k", Some(3.0), PlotLineStyle::Dashed)
            .unwrap();
        plot.set_series_style("k", None, PlotLineStyle::Dotted)
            .unwrap();
        assert!(
            plot.set_series_style("k", Some(0.1), PlotLineStyle::Solid)
                .is_err()
        );
        assert!(
            plot.set_series_style("k", Some(f32::NAN), PlotLineStyle::Solid)
                .is_err()
        );
        assert!(
            plot.set_series_style("missing", Some(2.0), PlotLineStyle::Solid)
                .is_err()
        );
    }

    #[test]
    fn show_area_fill_attribute_defaults_true_and_parses_false() {
        use eui::AuthoringLeaf;
        let style = eui::ResolvedStyle::default();
        let default_cfg =
            <Plot as AuthoringLeaf>::parse(&std::collections::BTreeMap::new(), "", &style).unwrap();
        let default_plot = <Plot as AuthoringLeaf>::from_configuration(default_cfg).unwrap();
        assert!(default_plot.show_area_fill());

        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("show-area-fill".into(), "false".into());
        let off_cfg = <Plot as AuthoringLeaf>::parse(&attrs, "", &style).unwrap();
        let off_plot = <Plot as AuthoringLeaf>::from_configuration(off_cfg).unwrap();
        assert!(!off_plot.show_area_fill());

        attrs.insert("show-area-fill".into(), "invalid".into());
        assert!(<Plot as AuthoringLeaf>::parse(&attrs, "", &style).is_err());
    }
}
