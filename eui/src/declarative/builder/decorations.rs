//! XML/DSL declarative attribute sugar for L3 `NodeDecorations` (`surface="..."`, `effect="..."`,
//! `concentric-padding="..."`), expanding annotated widgets/containers into `DecoratedWidget<WidgetRef>`
//! at build time without introducing container god-widgets.

use math::Color32;

use crate::{
    Theme,
    widgets::{
        NodeDecorations, SurfaceCornerRadii, SurfaceFocusRing, SurfaceInnerGlow, SurfaceOuterGlow,
        SurfaceStyle, UiEffect,
    },
};

use super::{DeclarativeError, ResolvedStyle, UiElement, build_error, parse_color};

/// Parses optional `surface`, `effect`, and `concentric-padding` attributes into [`NodeDecorations`].
///
/// Returns `Ok(None)` when none of these attributes produce an active decoration (zero wrapper overhead).
pub(super) fn parse_node_decorations(
    element: &UiElement,
    style: &ResolvedStyle,
    theme: &Theme,
) -> Result<Option<NodeDecorations>, DeclarativeError> {
    let surface_attr = element
        .attribute("surface")
        .or_else(|| style.get("surface"));
    let effect_attr = element
        .attribute("effect")
        .or_else(|| style.get("effect"));
    let concentric_attr = element
        .attribute("concentric-padding")
        .or_else(|| style.get("concentric-padding"));

    if surface_attr.is_none() && effect_attr.is_none() && concentric_attr.is_none() {
        return Ok(None);
    }

    let mut decorations = NodeDecorations::empty();

    if let Some(raw) = surface_attr {
        if let Some(surface_style) = parse_surface_attr(element, raw, theme)? {
            decorations = decorations.with_surface(surface_style);
        }
    }

    if let Some(raw) = effect_attr {
        for effect in parse_effect_list(element, raw)? {
            decorations = decorations.with_effect(effect);
        }
    }

    if let Some(raw) = concentric_attr {
        let px = parse_f32_arg(element, "concentric-padding", raw)?;
        if px < 0.0 {
            return Err(build_error(
                element,
                "concentric-padding must be non-negative",
            ));
        }
        decorations = decorations.with_concentric_padding(px);
    }

    if decorations.is_empty() && decorations.concentric_padding.is_none() {
        Ok(None)
    } else {
        Ok(Some(decorations))
    }
}

fn color32_to_rgba(c: Color32) -> [f32; 4] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    ]
}

fn color32_to_rgb(c: Color32) -> [f32; 3] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
    ]
}

fn parse_surface_attr(
    element: &UiElement,
    raw: &str,
    theme: &Theme,
) -> Result<Option<SurfaceStyle>, DeclarativeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(None);
    }

    let mut style: Option<SurfaceStyle> = None;

    for token in trimmed.split([';', ',']) {
        let part = token.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((key, val)) = part.split_once('=').or_else(|| part.split_once(':')) {
            let target = style.get_or_insert_with(|| SurfaceStyle::from_theme(theme));
            let key = key.trim().to_ascii_lowercase();
            let val = val.trim();
            match key.as_str() {
                "radius" | "corner-radius" => {
                    let r = parse_f32_arg(element, &key, val)?.max(0.0);
                    target.radii = SurfaceCornerRadii::all(r);
                }
                "fill" | "bg" | "background" => {
                    let c = parse_color(val, element, &key)?.ok_or_else(|| {
                        build_error(element, format!("invalid surface color '{val}'"))
                    })?;
                    target.fill_color = color32_to_rgba(c);
                }
                "stroke" | "border" => {
                    let c = parse_color(val, element, &key)?.ok_or_else(|| {
                        build_error(element, format!("invalid surface stroke color '{val}'"))
                    })?;
                    target.stroke.color = color32_to_rgba(c);
                }
                "stroke-width" | "border-width" => {
                    target.stroke.width = parse_f32_arg(element, &key, val)?.max(0.0);
                }
                "opacity" => {
                    let alpha = parse_f32_arg(element, &key, val)?.clamp(0.0, 1.0);
                    target.fill_color[3] = alpha;
                }
                "squircle" => {
                    target.squircle = parse_f32_arg(element, &key, val)?.clamp(0.0, 1.0);
                }
                "frost" | "glass-frost" => {
                    target.glass_frost = parse_f32_arg(element, &key, val)?.clamp(0.0, 1.0);
                }
                other => {
                    return Err(build_error(
                        element,
                        format!("unknown surface property '{other}'"),
                    ));
                }
            }
        } else {
            let preset = part.to_ascii_lowercase();
            style = match preset.as_str() {
                "none" => None,
                "default" | "surface" | "panel" => Some(SurfaceStyle::from_theme(theme)),
                "card" => {
                    let mut s = SurfaceStyle::from_theme(theme);
                    s.radii = SurfaceCornerRadii::all(12.0);
                    s.shadow.blur_radius = 18.0;
                    s.shadow.offset = [0.0, 8.0];
                    s.shadow.strength = 0.55;
                    Some(s)
                }
                "elevated" => {
                    let mut s = SurfaceStyle::from_theme(theme);
                    s.radii = SurfaceCornerRadii::all(20.0);
                    s.shadow.blur_radius = 28.0;
                    s.shadow.offset = [0.0, 14.0];
                    s.shadow.strength = 0.78;
                    Some(s)
                }
                "floating" | "floating-window" | "floating_window" => {
                    Some(SurfaceStyle::floating_window(theme))
                }
                "glass" | "frosted" => {
                    let mut s = SurfaceStyle::from_theme(theme);
                    s.radii = SurfaceCornerRadii::all(14.0);
                    s.fill_color[3] = 0.62;
                    s.glass_frost = 0.45;
                    s.inner_glow.hairline_strength = 0.9;
                    Some(s)
                }
                "soft" | "soft-ui" | "neumorphic" => {
                    let mut s = SurfaceStyle::from_theme(theme);
                    s.radii = SurfaceCornerRadii::all(14.0);
                    s.stroke.width = 0.0;
                    s.fill_grad_strength = 0.0;
                    s.glass_frost = 0.0;
                    Some(s)
                }
                other => {
                    return Err(build_error(
                        element,
                        format!("unknown surface preset '{other}'"),
                    ));
                }
            };
        }
    }

    Ok(style)
}

/// Splits top-level comma/semicolon-separated effect expressions without splitting inside `(...)`.
fn split_top_level_effects(raw: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in raw.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' | ';' if depth == 0 => {
                let slice = raw[start..idx].trim();
                if !slice.is_empty() {
                    parts.push(slice);
                }
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    let tail = raw[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn parse_effect_list(
    element: &UiElement,
    raw: &str,
) -> Result<Vec<UiEffect>, DeclarativeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for expr in split_top_level_effects(trimmed) {
        if expr.eq_ignore_ascii_case("none") {
            continue;
        }
        out.push(parse_single_effect(element, expr)?);
    }
    Ok(out)
}

fn parse_single_effect(element: &UiElement, expr: &str) -> Result<UiEffect, DeclarativeError> {
    let (name_raw, args_raw) = if let Some(open) = expr.find('(') {
        if !expr.ends_with(')') {
            return Err(build_error(
                element,
                format!("unterminated effect arguments in '{expr}'"),
            ));
        }
        (&expr[..open], Some(&expr[open + 1..expr.len() - 1]))
    } else {
        (expr, None)
    };
    let name = name_raw.trim().to_ascii_lowercase();
    let args: Vec<&str> = args_raw
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .collect()
        })
        .unwrap_or_default();

    match name.as_str() {
        "top-hairline" | "hairline" => {
            let strength = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5),
                None => 0.35,
            };
            Ok(UiEffect::TopHairline { strength })
        }
        "soft-ui" | "soft-ui-convex" => {
            let depth = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5),
                None => 0.75,
            };
            let highlight_strength = match args.get(1) {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5),
                None => 0.75,
            };
            Ok(UiEffect::SoftUiDualShadow {
                highlight_strength,
                inset_mode: false,
                depth,
            })
        }
        "soft-ui-inset" | "neumorphic-inset" => {
            let depth = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5),
                None => 0.75,
            };
            let highlight_strength = match args.get(1) {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5),
                None => 0.75,
            };
            Ok(UiEffect::SoftUiDualShadow {
                highlight_strength,
                inset_mode: true,
                depth,
            })
        }
        "inner-glow" => {
            let mut glow = SurfaceInnerGlow::default();
            if let Some(v) = args.first() {
                glow.intensity = parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5);
            }
            if let Some(v) = args.get(1) {
                glow.spread_px = parse_f32_arg(element, &name, v)?.clamp(1.0, 48.0);
            }
            Ok(UiEffect::InnerGlow(glow))
        }
        "outer-glow" => {
            let mut glow = SurfaceOuterGlow::default();
            if let Some(first) = args.first() {
                if let Ok(Some(c)) = parse_color(first, element, &name) {
                    glow.color = color32_to_rgb(c);
                    if let Some(v) = args.get(1) {
                        glow.radius_px = parse_f32_arg(element, &name, v)?.clamp(2.0, 80.0);
                    }
                    if let Some(v) = args.get(2) {
                        glow.intensity = parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5);
                    }
                } else {
                    glow.radius_px = parse_f32_arg(element, &name, first)?.clamp(2.0, 80.0);
                    if let Some(v) = args.get(1) {
                        glow.intensity = parse_f32_arg(element, &name, v)?.clamp(0.0, 1.5);
                    }
                }
            }
            Ok(UiEffect::OuterGlow(glow))
        }
        "focus-ring" => {
            let mut ring = SurfaceFocusRing::default();
            if let Some(first) = args.first() {
                if let Ok(Some(c)) = parse_color(first, element, &name) {
                    ring.color = color32_to_rgb(c);
                    if let Some(v) = args.get(1) {
                        ring.width_px = parse_f32_arg(element, &name, v)?.max(0.0);
                    }
                } else {
                    ring.width_px = parse_f32_arg(element, &name, first)?.max(0.0);
                }
            }
            Ok(UiEffect::FocusRing(ring))
        }
        "backdrop-blur" => {
            let radius = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 100.0),
                None => 16.0,
            };
            let saturation = match args.get(1) {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 3.0),
                None => 1.15,
            };
            let tint = match args.get(2) {
                Some(v) => Some(parse_color(v, element, &name)?.ok_or_else(|| {
                    build_error(element, format!("invalid backdrop-blur tint color '{v}'"))
                })?),
                None => None,
            };
            Ok(UiEffect::BackdropBlur {
                radius,
                saturation,
                tint,
            })
        }
        "glass" | "glass-refraction" => {
            let blur_radius = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 100.0),
                None => 14.0,
            };
            let refract_strength = match args.get(1) {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.0),
                None => 0.28,
            };
            let edge_thickness = match args.get(2) {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(1.0, 64.0),
                None => 14.0,
            };
            Ok(UiEffect::GlassRefraction {
                blur_radius,
                refract_strength,
                edge_thickness,
                dispersion: 0.12,
                specular_intensity: 0.65,
            })
        }
        "layer-blur" => {
            let radius = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 100.0),
                None => 8.0,
            };
            Ok(UiEffect::LayerBlur { radius })
        }
        "opacity" | "group-opacity" => {
            let alpha = match args.first() {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.0, 1.0),
                None => {
                    return Err(build_error(
                        element,
                        format!("effect '{name}' requires an alpha argument (0.0..=1.0)"),
                    ));
                }
            };
            Ok(UiEffect::GroupOpacity(alpha))
        }
        "border-beam" => {
            let color_from = match args.first() {
                Some(v) => parse_color(v, element, &name)?.ok_or_else(|| {
                    build_error(element, format!("invalid border-beam start color '{v}'"))
                })?,
                None => Color32::from_rgb(88, 166, 255),
            };
            let color_to = match args.get(1) {
                Some(v) => parse_color(v, element, &name)?.ok_or_else(|| {
                    build_error(element, format!("invalid border-beam end color '{v}'"))
                })?,
                None => Color32::from_rgb(188, 140, 255),
            };
            let speed_rps = match args.get(2) {
                Some(v) => parse_f32_arg(element, &name, v)?.clamp(0.05, 5.0),
                None => 0.35,
            };
            Ok(UiEffect::BorderBeam {
                color_from,
                color_to,
                speed_rps,
                width_px: 2.0,
                tail_ratio: 0.35,
            })
        }
        other => Err(build_error(
            element,
            format!("unknown effect '{other}'"),
        )),
    }
}

fn parse_f32_arg(
    element: &UiElement,
    name: &str,
    raw: &str,
) -> Result<f32, DeclarativeError> {
    let cleaned = raw.trim().strip_suffix("px").unwrap_or(raw.trim());
    let value: f32 = cleaned.parse().map_err(|_| {
        build_error(element, format!("invalid numeric value '{raw}' for '{name}'"))
    })?;
    if !value.is_finite() {
        return Err(build_error(
            element,
            format!("non-finite numeric value '{raw}' for '{name}'"),
        ));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        declarative::{StyleSheet, UiDocument, WidgetFactoryRegistry},
        layout::{HBox, Panel, VBox},
        widgets::{DecoratedWidget, Widget, WidgetRef},
    };

    #[test]
    fn column_with_surface_and_effect_expands_to_decorated_widget_preserving_inner_id() {
        let doc = UiDocument::parse(
            r#"<Column id="card_col" surface="card" effect="backdrop-blur(16, 1.2), top-hairline(0.4)">
                <Label id="title" text="Hello"/>
            </Column>"#,
        )
        .expect("parse XML");
        let styles = StyleSheet::default();
        let factories = WidgetFactoryRegistry::new();
        let built = doc.build(&styles, &factories).expect("build document");

        let root = built.root.as_ref().expect("root widget");
        let decorated = root
            .as_any()
            .downcast_ref::<DecoratedWidget<WidgetRef>>()
            .expect("root should be expanded into DecoratedWidget<WidgetRef>");
        assert!(
            decorated.inner().as_any().is::<VBox>(),
            "Column must expand around inner VBox"
        );

        let card_id = *built.ids.get("card_col").expect("id registered");
        assert_eq!(
            card_id,
            decorated.inner().id(),
            "id must stay bound to the inner Column/VBox widget"
        );
        assert_eq!(
            built.attachment_widgets.get(&card_id),
            Some(&decorated.id()),
            "attachment_widgets must map inner widget to outer DecoratedWidget"
        );

        let cls = decorated.decorations().classify();
        assert!(decorated.decorations().surface.is_some());
        assert!(cls.has_class_a, "top-hairline must classify as Class A");
        assert!(cls.backdrop.is_some(), "backdrop-blur must classify as Class B");
        assert!(cls.layer_blur_radius.is_none() && cls.border_beam.is_none());
    }

    #[test]
    fn row_and_stack_expand_inline_surface_overrides_and_class_c_effects() {
        let doc = UiDocument::parse(
            r#"<Stack id="hero" surface="glass; radius=20; opacity=0.75" effect="glass(14, 0.25), opacity(0.85), border-beam(#58A6FF, #BC8CFF)">
                <Row id="bar" surface="floating_window" effect="soft-ui-inset(0.9)" concentric-padding="8">
                    <Label text="Item"/>
                </Row>
            </Stack>"#,
        )
        .expect("parse XML");
        let styles = StyleSheet::default();
        let factories = WidgetFactoryRegistry::new();
        let built = doc.build(&styles, &factories).expect("build document");

        let root = built.root.as_ref().expect("root widget");
        let stack_dec = root
            .as_any()
            .downcast_ref::<DecoratedWidget<WidgetRef>>()
            .expect("Stack should expand to DecoratedWidget");
        let surface = stack_dec.decorations().surface.expect("surface preset");
        assert_eq!(surface.radii, SurfaceCornerRadii::all(20.0));
        assert!((surface.fill_color[3] - 0.75).abs() < 1e-4);

        let cls = stack_dec.decorations().classify();
        assert!(cls.backdrop.is_some(), "glass refraction -> Class B");
        assert!(cls.border_beam.is_some(), "border-beam -> Class C sparse overlay");
        assert_eq!(cls.group_opacity, Some(0.85));
        assert!(cls.border_beam.is_some());

        // Verify nested Row child also expanded into DecoratedWidget wrapping HBox
        let mut found_row_dec = false;
        stack_dec.inner().visit_children(&mut |child| {
            if let Some(row_dec) = child.as_any().downcast_ref::<DecoratedWidget<WidgetRef>>() {
                if row_dec.inner().as_any().is::<HBox>() {
                    found_row_dec = true;
                    assert_eq!(row_dec.decorations().concentric_padding, Some(8.0));
                    assert!(row_dec.decorations().classify().has_class_a);
                }
            }
        });
        assert!(found_row_dec, "nested Row must also expand to DecoratedWidget");
    }

    #[test]
    fn plain_containers_without_surface_or_effect_incur_zero_wrapper_overhead() {
        let doc = UiDocument::parse(r#"<Panel id="plain"><Label text="Pure"/></Panel>"#)
            .expect("parse XML");
        let built = doc
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .expect("build document");
        let root = built.root.as_ref().expect("root");
        assert!(root.as_any().is::<Panel>());
        assert!(!root.as_any().is::<DecoratedWidget<WidgetRef>>());
    }

    #[test]
    fn unknown_surface_preset_or_effect_is_rejected_at_build_and_author_validation() {
        let factories = WidgetFactoryRegistry::new();
        let styles = StyleSheet::default();

        let bad_surface = UiDocument::parse(r#"<Column surface="hologram_v9"/>"#).unwrap();
        assert!(bad_surface.build(&styles, &factories).is_err());
        assert!(bad_surface.validate_authoring(&styles, &factories).is_err());

        let bad_effect = UiDocument::parse(r#"<Column effect="quantum-glow(99)"/>"#).unwrap();
        assert!(bad_effect.build(&styles, &factories).is_err());
        assert!(bad_effect.validate_authoring(&styles, &factories).is_err());
    }
}
