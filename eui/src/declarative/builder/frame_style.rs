use super::*;

/// 保留 Frame 适配器的主题基线与显式覆盖状态。
#[derive(Clone)]
struct FrameStyleState {
    frame: Frame,
    owned: HashSet<&'static str>,
}

pub(super) struct FrameStyleFields {
    inner: Option<Margin>,
    outer: Option<Margin>,
    fill: Option<Option<Color32>>,
    border: Option<Option<Color32>>,
    width: Option<f32>,
    rounding: Option<CornerRadii>,
    shadow_color: Option<Option<Color32>>,
    shadow_offset: Option<Vec2>,
    shadow_blur: Option<f32>,
    shadow_spread: Option<f32>,
    tint: Option<Color32>,
    sdf_fill: Option<Color32>,
    sdf_stroke_color: Option<Option<Color32>>,
    sdf_stroke_width: Option<f32>,
    sdf_glow_color: Option<Option<Color32>>,
    sdf_glow_width: Option<f32>,
    effects: Option<Option<crate::SurfaceEffects>>,
}

/// 解析 Phase 1 表面特效字段（外阴影挖空、内阴影、噪点、纹理）。
/// 未声明任何特效字段时返回 `Ok(None)`，保留基线值。
pub(in crate::declarative::builder) fn parse_surface_effects(
    element: &UiElement,
    style: &ResolvedStyle,
    baseline: Option<crate::SurfaceEffects>,
) -> Result<Option<Option<crate::SurfaceEffects>>, DeclarativeError> {
    const EFFECT_FIELDS: &[&str] = &[
        "shadow-show-behind",
        "inner-shadow-color",
        "inner-shadow-offset",
        "inner-shadow-blur",
        "inner-shadow-spread",
        "noise-mode",
        "noise-size",
        "noise-opacity",
        "texture-type",
        "texture-opacity",
        "texture-scale",
        "texture-roughness",
        "layer-blur-mode",
        "layer-blur-radius",
        "layer-blur-start",
        "layer-blur-end",
        "layer-blur-angle",
        "backdrop-blur-mode",
        "backdrop-blur-radius",
        "backdrop-blur-start",
        "backdrop-blur-end",
        "backdrop-blur-angle",
        "backdrop-blur-saturation",
        "glass-enabled",
        "glass-refraction",
        "glass-depth",
        "glass-dispersion",
        "glass-frost",
        "glass-angle",
    ];
    if !has_any_property(element, style, EFFECT_FIELDS) {
        return Ok(None);
    }
    let mut effects = baseline.unwrap_or_default();
    if let Some(show_behind) = bool_property(element, style, "shadow-show-behind")? {
        effects.drop_shadow_show_behind = show_behind;
    }
    if has_any_property(
        element,
        style,
        &[
            "inner-shadow-color",
            "inner-shadow-offset",
            "inner-shadow-blur",
            "inner-shadow-spread",
        ],
    ) {
        let current = effects.inner_shadow.unwrap_or(crate::InnerShadow::NONE);
        let next = crate::InnerShadow {
            offset: optional_vector(element, style, "inner-shadow-offset")?.unwrap_or(current.offset),
            blur: number(element, style, "inner-shadow-blur")?
                .unwrap_or(current.blur)
                .max(0.0),
            spread: number(element, style, "inner-shadow-spread")?.unwrap_or(current.spread),
            color: color(element, style, "inner-shadow-color")?
                .unwrap_or(Some(current.color))
                .unwrap_or(Color32::transparent()),
        };
        effects.inner_shadow = next.is_visible().then_some(next);
    }
    if has_any_property(element, style, &["noise-mode", "noise-size", "noise-opacity"]) {
        let current = effects.noise.unwrap_or_default();
        let mode_raw = property(element, style, "noise-mode").map(str::trim);
        let mode = match mode_raw {
            None => Some(current.mode),
            Some("none") => None,
            Some("mono") => Some(crate::NoiseMode::Mono),
            Some("duo") => Some(crate::NoiseMode::Duo),
            Some("multicolor" | "multi") => Some(crate::NoiseMode::MultiColor),
            Some(other) => {
                return Err(build_error(
                    element,
                    format!("invalid noise-mode '{other}'; expected none, mono, duo, or multicolor"),
                ));
            }
        };
        if let Some(mode) = mode {
            let size = number(element, style, "noise-size")?
                .unwrap_or(current.size)
                .clamp(1.0, 8.0);
            let opacity = number(element, style, "noise-opacity")?
                .unwrap_or(current.opacity)
                .clamp(0.0, 1.0);
            effects.noise = (opacity > f32::EPSILON).then_some(crate::NoiseEffect {
                mode,
                size,
                opacity,
            });
        } else {
            effects.noise = None;
        }
    }
    if has_any_property(
        element,
        style,
        &[
            "texture-type",
            "texture-opacity",
            "texture-scale",
            "texture-roughness",
        ],
    ) {
        let current = effects.texture.unwrap_or_default();
        let kind_raw = property(element, style, "texture-type").map(str::trim);
        let kind = match kind_raw {
            None => Some(current.kind),
            Some("none") => None,
            Some("paper") => Some(crate::TextureKind::Paper),
            Some("linen") => Some(crate::TextureKind::Linen),
            Some("dots") => Some(crate::TextureKind::Dots),
            Some(other) => {
                return Err(build_error(
                    element,
                    format!("invalid texture-type '{other}'; expected none, paper, linen, or dots"),
                ));
            }
        };
        if let Some(kind) = kind {
            let opacity = number(element, style, "texture-opacity")?
                .unwrap_or(current.opacity)
                .clamp(0.0, 1.0);
            let scale = number(element, style, "texture-scale")?
                .unwrap_or(current.scale)
                .clamp(0.4, 3.0);
            let roughness = number(element, style, "texture-roughness")?
                .unwrap_or(current.roughness)
                .clamp(0.0, 1.0);
            effects.texture = (opacity > f32::EPSILON).then_some(crate::TextureEffect {
                kind,
                opacity,
                scale,
                roughness,
            });
        } else {
            effects.texture = None;
        }
    }
    if has_any_property(
        element,
        style,
        &[
            "layer-blur-mode",
            "layer-blur-radius",
            "layer-blur-start",
            "layer-blur-end",
            "layer-blur-angle",
        ],
    ) {
        let mode_raw = property(element, style, "layer-blur-mode").map(str::trim);
        let default_mode = match effects.layer_blur {
            Some(crate::BlurEffect::Progressive { .. }) => Some("progressive"),
            Some(crate::BlurEffect::Uniform { .. }) => Some("uniform"),
            None => Some("uniform"),
        };
        let mode = mode_raw.or(default_mode);
        effects.layer_blur = match mode {
            Some("none") | None => None,
            Some("uniform") => {
                let radius = number(element, style, "layer-blur-radius")?
                    .unwrap_or(match effects.layer_blur {
                        Some(crate::BlurEffect::Uniform { radius }) => radius,
                        _ => 10.0,
                    })
                    .clamp(0.0, 100.0);
                (radius > 0.25).then_some(crate::BlurEffect::Uniform { radius })
            }
            Some("progressive") => {
                let (cur_s, cur_e, cur_a) = match effects.layer_blur {
                    Some(crate::BlurEffect::Progressive {
                        start,
                        end,
                        angle_deg,
                    }) => (start, end, angle_deg),
                    _ => (0.0, 26.0, 180.0),
                };
                let start = number(element, style, "layer-blur-start")?
                    .unwrap_or(cur_s)
                    .clamp(0.0, 100.0);
                let end = number(element, style, "layer-blur-end")?
                    .unwrap_or(cur_e)
                    .clamp(0.0, 100.0);
                let angle_deg = number(element, style, "layer-blur-angle")?
                    .unwrap_or(cur_a)
                    .rem_euclid(360.0);
                (start.max(end) > 0.25).then_some(crate::BlurEffect::Progressive {
                    start,
                    end,
                    angle_deg,
                })
            }
            Some(other) => {
                return Err(build_error(
                    element,
                    format!("invalid layer-blur-mode '{other}'; expected none, uniform, or progressive"),
                ));
            }
        };
    }

    let wants_backdrop_blur = has_any_property(
        element,
        style,
        &[
            "backdrop-blur-mode",
            "backdrop-blur-radius",
            "backdrop-blur-start",
            "backdrop-blur-end",
            "backdrop-blur-angle",
            "backdrop-blur-saturation",
        ],
    );
    let wants_glass = has_any_property(
        element,
        style,
        &[
            "glass-enabled",
            "glass-refraction",
            "glass-depth",
            "glass-dispersion",
            "glass-frost",
            "glass-angle",
        ],
    );
    let explicit_bb_mode = property(element, style, "backdrop-blur-mode").map(str::trim);
    let explicit_glass_enabled = bool_property(element, style, "glass-enabled")?;
    let bb_active = match explicit_bb_mode {
        Some("none") => false,
        Some("uniform" | "progressive") => true,
        Some(other) => {
            return Err(build_error(
                element,
                format!("invalid backdrop-blur-mode '{other}'; expected none, uniform, or progressive"),
            ));
        }
        None => wants_backdrop_blur && !matches!(explicit_glass_enabled, Some(true)),
    };
    let glass_active = explicit_glass_enabled
        .unwrap_or_else(|| wants_glass && !bb_active);
    if bb_active && glass_active {
        return Err(build_error(
            element,
            "glass and backdrop-blur are mutually exclusive (Figma official specification)",
        ));
    }
    if glass_active {
        let (cur_ref, cur_dep, cur_disp, cur_frost, cur_ang) = match effects.backdrop {
            Some(crate::BackdropEffect::Glass {
                refraction,
                depth,
                dispersion,
                frost,
                angle_deg,
            }) => (refraction, depth, dispersion, frost, angle_deg),
            _ => (0.74, 0.48, 0.62, 0.14, 315.0),
        };
        effects.backdrop = Some(crate::BackdropEffect::Glass {
            refraction: number(element, style, "glass-refraction")?
                .unwrap_or(cur_ref)
                .clamp(0.0, 1.0),
            depth: number(element, style, "glass-depth")?
                .unwrap_or(cur_dep)
                .clamp(0.0, 1.0),
            dispersion: number(element, style, "glass-dispersion")?
                .unwrap_or(cur_disp)
                .clamp(0.0, 1.0),
            frost: number(element, style, "glass-frost")?
                .unwrap_or(cur_frost)
                .clamp(0.0, 1.0),
            angle_deg: number(element, style, "glass-angle")?
                .unwrap_or(cur_ang)
                .rem_euclid(360.0),
        });
    } else if bb_active {
        let (cur_blur, cur_sat) = match effects.backdrop {
            Some(crate::BackdropEffect::BackgroundBlur { blur, saturation }) => (Some(blur), saturation),
            _ => (None, 1.45),
        };
        let mode = explicit_bb_mode.unwrap_or(match cur_blur {
            Some(crate::BlurEffect::Progressive { .. }) => "progressive",
            _ => "uniform",
        });
        let blur = match mode {
            "progressive" => {
                let (cur_s, cur_e, cur_a) = match cur_blur {
                    Some(crate::BlurEffect::Progressive {
                        start,
                        end,
                        angle_deg,
                    }) => (start, end, angle_deg),
                    _ => (0.0, 42.0, 180.0),
                };
                crate::BlurEffect::Progressive {
                    start: number(element, style, "backdrop-blur-start")?
                        .unwrap_or(cur_s)
                        .clamp(0.0, 100.0),
                    end: number(element, style, "backdrop-blur-end")?
                        .unwrap_or(cur_e)
                        .clamp(0.0, 100.0),
                    angle_deg: number(element, style, "backdrop-blur-angle")?
                        .unwrap_or(cur_a)
                        .rem_euclid(360.0),
                }
            }
            _ => {
                let radius = number(element, style, "backdrop-blur-radius")?
                    .unwrap_or(match cur_blur {
                        Some(crate::BlurEffect::Uniform { radius }) => radius,
                        _ => 26.0,
                    })
                    .clamp(0.0, 100.0);
                crate::BlurEffect::Uniform { radius }
            }
        };
        let saturation = number(element, style, "backdrop-blur-saturation")?
            .unwrap_or(cur_sat)
            .clamp(0.0, 2.5);
        effects.backdrop = Some(crate::BackdropEffect::BackgroundBlur { blur, saturation });
    } else if matches!(explicit_bb_mode, Some("none"))
        || matches!(explicit_glass_enabled, Some(false))
    {
        effects.backdrop = None;
    }

    Ok(Some((!effects.is_empty()).then_some(effects)))
}
pub(super) fn initial_style_fields(
    style: &ResolvedStyle,
) -> Result<FrameStyleFields, DeclarativeError> {
    let element = UiElement {
        source_key: None,
        tag: "Frame".into(),
        attributes: BTreeMap::new(),
        children: Vec::new(),
        text: String::new(),
    };
    let inner = margin(&element, style, "padding")?;
    let outer = margin(&element, style, "outer-margin")?;
    let fill = color(&element, style, "background")?;
    let border = color(&element, style, "border-color")?;
    let width = number(&element, style, "border-width")?;
    let rounding = number(&element, style, "corner-radius")?.map(CornerRadii::same);
    let shadow_color = color(&element, style, "shadow-color")?;
    let shadow_offset = optional_vector(&element, style, "shadow-offset")?;
    let shadow_blur = number(&element, style, "shadow-blur")?;
    let shadow_spread = number(&element, style, "shadow-spread")?;
    let tint = color(&element, style, "image-tint")?.flatten();
    let sdf_fill = color(&element, style, "sdf-fill")?.flatten();
    let sdf_stroke_color = color(&element, style, "sdf-stroke-color")?;
    let sdf_stroke_width = number(&element, style, "sdf-stroke-width")?;
    let sdf_glow_color = color(&element, style, "sdf-glow-color")?;
    let sdf_glow_width = number(&element, style, "sdf-glow-width")?;
    let effects = parse_surface_effects(&element, style, None)?;
    Ok(FrameStyleFields {
        inner,
        outer,
        fill,
        border,
        width,
        rounding,
        shadow_color,
        shadow_offset,
        shadow_blur,
        shadow_spread,
        tint,
        sdf_fill,
        sdf_stroke_color,
        sdf_stroke_width,
        sdf_glow_color,
        sdf_glow_width,
        effects,
    })
}

/// 为 FrameContainer 准备保留内容身份的主题样式补丁；解析只操作候选，应用时更新现有外观。
pub(super) fn adapter() -> WidgetStyleAdapter {
    WidgetStyleAdapter::stateful(|widget, style, theme, previous| {
        let container = widget
            .as_any()
            .downcast_ref::<FrameContainer>()
            .ok_or_else(|| DeclarativeError::Build {
                tag: "Frame".into(),
                message: "style adapter widget type mismatch".into(),
            })?;
        let previous = previous.and_then(|state| state.downcast_ref::<FrameStyleState>());
        let mut owned = previous
            .map(|state| state.owned.clone())
            .unwrap_or_default();
        if let Some(previous) = previous {
            let current = container.frame();
            for (group, changed) in [
                (
                    "padding",
                    current.inner_margin() != previous.frame.inner_margin(),
                ),
                (
                    "outer-margin",
                    current.outer_margin() != previous.frame.outer_margin(),
                ),
                ("brush", current.brush() != previous.frame.brush()),
                ("stroke", current.stroke() != previous.frame.stroke()),
                ("rounding", current.rounding() != previous.frame.rounding()),
                ("shadow", current.shadow() != previous.frame.shadow()),
                ("effects", current.effects() != previous.frame.effects()),
            ] {
                if changed {
                    owned.insert(group);
                }
            }
        }
        let FrameStyleFields {
            inner,
            outer,
            fill,
            border,
            width,
            rounding,
            shadow_color,
            shadow_offset,
            shadow_blur,
            shadow_spread,
            tint,
            sdf_fill,
            sdf_stroke_color,
            sdf_stroke_width,
            sdf_glow_color,
            sdf_glow_width,
            effects,
        } = initial_style_fields(style)?;
        let mut frame = container.frame_for_theme(theme);
        let mut groups = HashSet::new();
        macro_rules! update {
            ($group:literal, $condition:expr, $operation:expr) => {
                if !owned.contains($group) && $condition {
                    frame = $operation;
                    groups.insert($group);
                }
            };
        }
        if let Some(inner) = inner {
            update!("padding", true, frame.with_inner_margin(inner));
        }
        if let Some(outer) = outer {
            update!("outer-margin", true, frame.with_outer_margin(outer));
        }
        if let Some(fill) = fill {
            update!("brush", true, frame.with_fill(fill));
        }
        if let Some(rounding) = rounding {
            update!("rounding", true, frame.with_rounding(rounding));
        }
        let stroke = border
            .unwrap_or_else(|| frame.stroke().map(|stroke| stroke.color))
            .map(|color| {
                Stroke::new(
                    width
                        .or_else(|| frame.stroke().map(|stroke| stroke.width))
                        .unwrap_or(1.0),
                    color,
                )
            });
        update!(
            "stroke",
            border.is_some() || width.is_some(),
            frame.with_stroke(stroke)
        );
        let old_shadow = frame.shadow();
        let shadow = Shadow {
            color: shadow_color
                .unwrap_or(Some(old_shadow.color))
                .unwrap_or(Color32::transparent()),
            offset: shadow_offset.unwrap_or(old_shadow.offset),
            blur: shadow_blur.unwrap_or(old_shadow.blur),
            spread: shadow_spread.unwrap_or(old_shadow.spread),
        };
        update!(
            "shadow",
            shadow_color.is_some()
                || shadow_offset.is_some()
                || shadow_blur.is_some()
                || shadow_spread.is_some(),
            frame.with_shadow(shadow)
        );
        if let Some(effects_val) = effects {
            update!("effects", true, frame.with_effects(effects_val));
        }
        // 命名图片已由工厂解析；换肤保留句柄，只更新作者声明的着色、描边与发光参数。
        if !owned.contains("brush") {
            match container.frame().brush() {
                FrameBrush::NineSlice(mut brush) => {
                    if let Some(tint) = tint {
                        brush.tint = tint;
                    }
                    if style.get("background-image").is_some() || tint.is_some() {
                        frame = frame.with_brush(FrameBrush::NineSlice(brush));
                        groups.insert("brush");
                    }
                }
                FrameBrush::SdfNineSlice(mut brush) => {
                    if let Some(fill) = sdf_fill.or(tint) {
                        brush.fill = fill;
                    }
                    if sdf_stroke_color.is_some() || sdf_stroke_width.is_some() {
                        brush.stroke = sdf_stroke_color
                            .unwrap_or_else(|| brush.stroke.map(|stroke| stroke.color))
                            .map(|color| {
                                Stroke::new(
                                    sdf_stroke_width
                                        .or_else(|| brush.stroke.map(|stroke| stroke.width))
                                        .unwrap_or(0.0),
                                    color,
                                )
                            });
                    }
                    if sdf_glow_color.is_some() || sdf_glow_width.is_some() {
                        brush.glow = sdf_glow_color
                            .unwrap_or_else(|| brush.glow.map(|glow| glow.color))
                            .map(|color| SdfGlow {
                                color,
                                width: sdf_glow_width
                                    .or_else(|| brush.glow.map(|glow| glow.width))
                                    .unwrap_or(0.0),
                            });
                    }
                    if style.get("background-image").is_some()
                        || sdf_fill.is_some()
                        || tint.is_some()
                        || sdf_stroke_color.is_some()
                        || sdf_stroke_width.is_some()
                        || sdf_glow_color.is_some()
                        || sdf_glow_width.is_some()
                    {
                        frame = frame.with_brush(FrameBrush::SdfNineSlice(brush));
                        groups.insert("brush");
                    }
                }
                _ => {}
            }
        }
        let state = FrameStyleState { frame, owned };
        Ok(PreparedWidgetStyle::new(move |widget| {
            let container = widget
                .as_any_mut()
                .downcast_mut::<FrameContainer>()
                .expect("validated Frame style target");
            if groups.contains("padding") {
                container.set_inner_margin(frame.inner_margin());
            }
            if groups.contains("outer-margin") {
                container.set_outer_margin(frame.outer_margin());
            }
            if groups.contains("brush") {
                container.set_brush(frame.brush());
            }
            if groups.contains("stroke") {
                container.set_stroke(frame.stroke());
            }
            if groups.contains("rounding") {
                container.set_rounding(frame.rounding());
            }
            if groups.contains("shadow") {
                container.set_shadow(frame.shadow());
            }
            if groups.contains("effects") {
                container.set_effects(frame.effects());
            }
        })
        .with_state(state))
    })
}
