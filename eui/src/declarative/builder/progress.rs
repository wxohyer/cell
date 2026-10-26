//! ProgressBar 的共享参数解析；真实构建和纯作者校验使用同一份有界语法。

use super::*;
use crate::{
    PROGRESS_MAX_COLORS, PROGRESS_MAX_GRADIENT_STOPS, PROGRESS_MAX_STEPS, PROGRESS_MAX_TEXT_BYTES,
    ProgressConfig, ProgressGapPlacement, ProgressGradientStop, ProgressInfoAlign,
    ProgressInfoPlacement, ProgressKind, ProgressLinecap, ProgressSize, ProgressStatus,
    ProgressSteps, ProgressStroke,
};

/// 兼容样式的显式字段；未声明字段继续使用构造和主题默认值。
pub(super) const STYLE_FIELDS: &[&str] = &[
    "background",
    "color",
    "border-color",
    "border-width",
    "text-color",
    "font-size",
    "width",
    "height",
    "show-value",
];

/// 初始范围严格校验；展示 setter 的容错不替代外部作者参数验证。
pub(super) fn range(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<(f32, f32, f32), DeclarativeError> {
    for field in element.attributes.keys() {
        if !matches!(
            field.as_str(),
            "id" | "class"
                | "style"
                | "min"
                | "max"
                | "value"
                | "bind"
                | "bind-property"
                | "row"
                | "column"
        ) && !field.starts_with("slot-")
            && !styles::supported_fields("ProgressBar").contains(&field.as_str())
        {
            return Err(build_error(
                element,
                format!("unsupported ProgressBar attribute '{field}'"),
            ));
        }
    }
    let min = number(element, style, "min")?.unwrap_or(0.0);
    let max = number(element, style, "max")?.unwrap_or(100.0);
    if min > max {
        return Err(build_error(element, "ProgressBar min must not exceed max"));
    }
    let value = number(element, style, "value")?.unwrap_or(min);
    Ok((min, max, value))
}

/// 纯作者校验共享参数与样式解析，不创建控件或访问运行字体。
pub(super) fn validate(element: &UiElement, style: &ResolvedStyle) -> Result<(), DeclarativeError> {
    range(element, style)?;
    parameters(element, style, ProgressConfig::default())?;
    styles::apply_progress_bar_style(element, style, &mut crate::ProgressBarStyle::default())
}

/// 逐字段覆盖当前配置，保留未声明的宿主配置；不修改值、范围、身份或动画时钟。
pub(super) fn parameters(
    element: &UiElement,
    style: &ResolvedStyle,
    mut config: ProgressConfig,
) -> Result<ProgressConfig, DeclarativeError> {
    if has_any_property(element, style, &["show-info"])
        && has_any_property(element, style, &["show-value"])
    {
        return Err(build_error(
            element,
            "ProgressBar show-info conflicts with show-value",
        ));
    }
    if let Some(value) = property(element, style, "type") {
        config.kind = match value.trim() {
            "line" => ProgressKind::Line,
            "circle" => ProgressKind::Circle,
            "dashboard" => ProgressKind::Dashboard,
            _ => return Err(enum_error(element, "type", value)),
        };
    }
    if let Some(value) = property(element, style, "status") {
        config.status = match value.trim() {
            "auto" => ProgressStatus::Auto,
            "normal" => ProgressStatus::Normal,
            "active" => ProgressStatus::Active,
            "exception" => ProgressStatus::Exception,
            "success" => ProgressStatus::Success,
            _ => return Err(enum_error(element, "status", value)),
        };
    }
    if let Some(value) = property(element, style, "size") {
        config.size = match value.trim() {
            "default" | "medium" => ProgressSize::Default,
            "small" => ProgressSize::Small,
            _ => return Err(enum_error(element, "size", value)),
        };
    }
    if let Some(value) = bool_property(element, style, "show-info")? {
        config.show_info = Some(value);
    }
    if let Some(value) = property(element, style, "info-text") {
        if value.len() > PROGRESS_MAX_TEXT_BYTES {
            return Err(build_error(
                element,
                "ProgressBar info-text exceeds 1024 UTF-8 bytes",
            ));
        }
        config.info_text = Some(value.to_owned());
    }
    if let Some(value) = property(element, style, "success-percent") {
        config.success_percent = if value.trim() == "none" {
            None
        } else {
            Some(unitless_number(value, element, "success-percent")?)
        };
    }
    if let Some(value) = color_property(element, style, "success-color")? {
        config.success_color = value;
    }
    let stroke_fields = ["stroke-color", "stroke-colors", "stroke-gradient"];
    if stroke_fields
        .iter()
        .filter(|name| property(element, style, name).is_some())
        .count()
        > 1
    {
        return Err(build_error(
            element,
            "ProgressBar accepts only one stroke-color, stroke-colors or stroke-gradient",
        ));
    }
    if let Some(value) = property(element, style, "stroke-color") {
        config.stroke = if value.trim() == "theme" {
            ProgressStroke::Theme
        } else {
            ProgressStroke::Solid(required_color(value, element, "stroke-color")?)
        };
    }
    if let Some(value) = property(element, style, "stroke-colors") {
        let colors = bounded_entries(value, PROGRESS_MAX_COLORS, element, "stroke-colors")?
            .into_iter()
            .map(|value| explicit_color(value, element, "stroke-colors"))
            .collect::<Result<_, _>>()?;
        config.stroke = ProgressStroke::Colors(colors);
    }
    if let Some(value) = property(element, style, "stroke-gradient") {
        config.stroke = gradient(value, element)?;
    }
    if let Some(value) = property(element, style, "stroke-width") {
        // 未声明 type 的文档采用 Line 语法；宿主运行时切换 kind 不重新解释原 XML 单位。
        let declared_line =
            property(element, style, "type").is_none() || config.kind == ProgressKind::Line;
        config.stroke_width = if declared_line {
            optional_number(value, element, "stroke-width")?
        } else if value.trim() == "none" {
            None
        } else {
            Some(unitless_number(value, element, "stroke-width")?)
        };
    }
    if let Some(value) = property(element, style, "stroke-linecap") {
        config.linecap = match value.trim() {
            "round" => ProgressLinecap::Round,
            "butt" => ProgressLinecap::Butt,
            "square" => ProgressLinecap::Square,
            _ => return Err(enum_error(element, "stroke-linecap", value)),
        };
    }
    if let Some(value) = property(element, style, "info-placement") {
        config.percent_position.placement = match value.trim() {
            "inner" => ProgressInfoPlacement::Inner,
            "outer" => ProgressInfoPlacement::Outer,
            _ => return Err(enum_error(element, "info-placement", value)),
        };
    }
    if let Some(value) = property(element, style, "info-align") {
        config.percent_position.align = match value.trim() {
            "start" => ProgressInfoAlign::Start,
            "center" => ProgressInfoAlign::Center,
            "end" => ProgressInfoAlign::End,
            _ => return Err(enum_error(element, "info-align", value)),
        };
    }
    if let Some(value) = property(element, style, "steps") {
        config.steps = if value.trim() == "none" {
            None
        } else {
            let count = value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|count| (1..=PROGRESS_MAX_STEPS).contains(count))
                .ok_or_else(|| {
                    build_error(
                        element,
                        "ProgressBar steps must be an integer from 1 to 256 or none",
                    )
                })?;
            Some(ProgressSteps {
                count,
                gap: config.steps.map_or(2.0, |steps| steps.gap),
            })
        };
    }
    if let Some(gap) = number(element, style, "step-gap")? {
        let steps = config
            .steps
            .as_mut()
            .ok_or_else(|| build_error(element, "ProgressBar step-gap requires steps"))?;
        steps.gap = gap;
    }
    if let Some(value) = property(element, style, "gap-degree") {
        config.gap_degree = unitless_number(value, element, "gap-degree")?;
    }
    if property(element, style, "gap-placement").is_some()
        && property(element, style, "gap-position").is_some()
    {
        return Err(build_error(
            element,
            "ProgressBar gap-placement conflicts with gap-position",
        ));
    }
    if let Some(value) = property(element, style, "gap-placement")
        .or_else(|| property(element, style, "gap-position"))
    {
        config.gap_placement = match value.trim() {
            "top" => ProgressGapPlacement::Top,
            "bottom" => ProgressGapPlacement::Bottom,
            "start" | "left" => ProgressGapPlacement::Start,
            "end" | "right" => ProgressGapPlacement::End,
            _ => return Err(enum_error(element, "gap-placement", value)),
        };
    }
    if let Some(value) = bool_property(element, style, "animate")? {
        config.animate = value;
    }
    config
        .validate()
        .map_err(|error| build_error(element, format!("ProgressBar {error}")))?;
    Ok(config)
}

/// 配置单独准备后原地应用；继承当前未声明字段，不因换肤重置宿主状态。
pub(super) fn adapter() -> WidgetStyleAdapter {
    WidgetStyleAdapter::stateful(|widget, style, _, previous| {
        let progress = widget
            .as_any()
            .downcast_ref::<ProgressBar>()
            .ok_or_else(|| build_error(&element(), "ProgressBar style target mismatch"))?;
        let previous = previous.and_then(|state| state.downcast_ref::<ConfigStyleState>());
        let mut owned = previous.map_or(0, |state| state.owned);
        let mut config = parameters(&element(), style, progress.config().clone())?;
        if let Some(previous) = previous {
            preserve_runtime_config(&mut config, progress.config(), &previous.config, &mut owned);
        }
        let state = ConfigStyleState {
            config: config.clone(),
            owned,
        };
        let font_explicit = style.get("font-size").is_some();
        Ok(PreparedWidgetStyle::new(move |widget| {
            let progress = widget
                .as_any_mut()
                .downcast_mut::<ProgressBar>()
                .expect("validated ProgressBar");
            progress
                .set_config(config)
                .expect("validated ProgressBar config");
            progress.set_declarative_font_explicit(font_explicit);
        })
        .with_state(state))
    })
}

/// 上次成功应用的字段快照；仅运行时实际改变的字段退出 CSS 配置管理。
struct ConfigStyleState {
    config: ProgressConfig,
    owned: u32,
}

fn preserve_runtime_config(
    target: &mut ProgressConfig,
    current: &ProgressConfig,
    previous: &ProgressConfig,
    owned: &mut u32,
) {
    macro_rules! field {
        ($index:literal, $($field:ident).+) => {
            if current.$($field).+ != previous.$($field).+ { *owned |= 1 << $index; }
            if *owned & (1 << $index) != 0 { target.$($field).+ = current.$($field).+; }
        };
        ($index:literal, $field:ident, clone) => {
            if current.$field != previous.$field { *owned |= 1 << $index; }
            if *owned & (1 << $index) != 0 { target.$field = current.$field.clone(); }
        };
    }
    field!(0, kind);
    field!(1, status);
    field!(2, show_info);
    field!(3, info_text, clone);
    field!(4, success_percent);
    field!(5, success_color);
    field!(6, stroke, clone);
    field!(7, stroke_width);
    field!(8, linecap);
    field!(9, size);
    field!(10, percent_position.placement);
    field!(11, percent_position.align);
    field!(12, steps);
    field!(13, gap_degree);
    field!(14, gap_placement);
    field!(15, animate);
}

fn element() -> UiElement {
    UiElement {
        source_key: None,
        tag: "ProgressBar".into(),
        attributes: BTreeMap::new(),
        children: Vec::new(),
        text: String::new(),
    }
}

fn enum_error(element: &UiElement, field: &str, value: &str) -> DeclarativeError {
    build_error(
        element,
        format!("unsupported ProgressBar {field} '{value}'"),
    )
}

fn optional_number(
    value: &str,
    element: &UiElement,
    field: &str,
) -> Result<Option<f32>, DeclarativeError> {
    if value.trim() == "none" {
        Ok(None)
    } else {
        parse_number(value, element, field).map(Some)
    }
}

fn unitless_number(value: &str, element: &UiElement, field: &str) -> Result<f32, DeclarativeError> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| {
            build_error(
                element,
                format!("ProgressBar {field} must be a finite unitless number"),
            )
        })
}

fn required_color(
    value: &str,
    element: &UiElement,
    field: &str,
) -> Result<Color32, DeclarativeError> {
    if !value.trim().is_ascii() {
        return Err(build_error(
            element,
            format!("ProgressBar {field} requires an ASCII hexadecimal color"),
        ));
    }
    parse_color(value, element, field)?
        .ok_or_else(|| build_error(element, format!("ProgressBar {field} requires a color")))
}

/// 在通用十六进制解析前检查 ASCII，避免外部 UTF-8 颜色按字节切片。
pub(super) fn color_property(
    element: &UiElement,
    style: &ResolvedStyle,
    field: &str,
) -> Result<Option<Option<Color32>>, DeclarativeError> {
    property(element, style, field)
        .map(|value| {
            if !value.trim().is_ascii() {
                return Err(build_error(
                    element,
                    format!("ProgressBar {field} requires an ASCII hexadecimal color"),
                ));
            }
            parse_color(value, element, field)
        })
        .transpose()
}

fn explicit_color(
    value: &str,
    element: &UiElement,
    field: &str,
) -> Result<Color32, DeclarativeError> {
    if !value.trim().starts_with('#') {
        return Err(build_error(
            element,
            format!("ProgressBar {field} entries require explicit hexadecimal colors"),
        ));
    }
    required_color(value, element, field)
}

fn bounded_entries<'a>(
    value: &'a str,
    limit: usize,
    element: &UiElement,
    field: &str,
) -> Result<Vec<&'a str>, DeclarativeError> {
    let mut entries = Vec::new();
    for entry in value.split(',') {
        if entries.len() == limit || entry.trim().is_empty() {
            return Err(build_error(
                element,
                format!("ProgressBar {field} requires 1 to {limit} non-empty entries"),
            ));
        }
        entries.push(entry.trim());
    }
    Ok(entries)
}

fn gradient(value: &str, element: &UiElement) -> Result<ProgressStroke, DeclarativeError> {
    let (angle, values) = value.split_once('|').ok_or_else(|| {
        build_error(
            element,
            "ProgressBar stroke-gradient must use angle|offset:#color,...",
        )
    })?;
    let angle = unitless_number(angle, element, "stroke-gradient angle")?;
    let stops = bounded_entries(
        values,
        PROGRESS_MAX_GRADIENT_STOPS,
        element,
        "stroke-gradient",
    )?
    .into_iter()
    .map(|entry| {
        let (offset, color) = entry.split_once(':').ok_or_else(|| {
            build_error(
                element,
                "ProgressBar gradient entries must use offset:#color",
            )
        })?;
        Ok(ProgressGradientStop {
            offset: unitless_number(offset, element, "stroke-gradient offset")?,
            color: explicit_color(color, element, "stroke-gradient")?,
        })
    })
    .collect::<Result<Vec<_>, DeclarativeError>>()?;
    Ok(ProgressStroke::Gradient { stops, angle })
}
