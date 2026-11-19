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
        })
        .with_state(state))
    })
}
