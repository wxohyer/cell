//! 边框流光的有界声明式合同；构建、纯作者校验和原地换肤复用相同解析。

#![allow(deprecated)]
use super::*;
use crate::{
    BORDER_BEAM_MAX_GRADIENT_STOPS, BorderBeam, BorderBeamColor, BorderBeamConfig,
    BorderBeamGradientStop,
};

/// 仅暴露装饰配置；尺寸交给父 Slot，不将流光 size 解释为容器尺寸。
pub(super) const FIELDS: &[&str] = &[
    "color",
    "color-gradient",
    "count",
    "duration",
    "size",
    "line-width",
    "outset",
    "border-radius",
    "enabled",
    "hover-only",
];

impl Builder<'_> {
    /// 先验证整份配置，再构建唯一内容；不登记绑定或业务事件。
    pub(super) fn build_border_beam(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<BorderBeam, DeclarativeError> {
        validate(element, style)?;
        let config = parameters(element, style)?;
        let child = self.build_element(only_child_in(element, children)?)?;
        let mut beam = BorderBeam::new(child);
        beam.set_config(config)
            .map_err(|error| build_error(element, format!("BorderBeam {error}")))?;
        Ok(beam)
    }
}

/// 校验公开字段与完整配置，不创建 Widget、运行字体或修改作品。
pub(super) fn validate(element: &UiElement, style: &ResolvedStyle) -> Result<(), DeclarativeError> {
    for field in element.attributes.keys() {
        if !matches!(field.as_str(), "id" | "class" | "style" | "row" | "column")
            && !field.starts_with("slot-")
            && !FIELDS.contains(&field.as_str())
        {
            return Err(build_error(
                element,
                format!("unsupported BorderBeam attribute '{field}'"),
            ));
        }
    }
    parameters(element, style).map(|_| ())
}

/// 从主题继承基线解析一次候选；字段移除恢复默认，非法候选整体拒绝。
fn parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<BorderBeamConfig, DeclarativeError> {
    let mut config = BorderBeamConfig::default();
    if let Some(value) = property(element, style, "count") {
        let value = value.trim();
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(build_error(
                element,
                "BorderBeam count must be a positive integer",
            ));
        }
        config.count = value
            .parse()
            .map_err(|_| build_error(element, "invalid BorderBeam count"))?;
    }
    if let Some(value) = property(element, style, "duration") {
        config.duration = finite_number(value, element, "duration", false)?;
    }
    for (field, target) in [
        ("size", &mut config.size),
        ("line-width", &mut config.line_width),
    ] {
        if let Some(value) = property(element, style, field) {
            *target = finite_number(value, element, field, true)?;
        }
    }
    for (field, target) in [
        ("outset", &mut config.outset),
        ("border-radius", &mut config.radius),
    ] {
        if let Some(value) = property(element, style, field) {
            *target = if value.trim() == "inherit" {
                None
            } else {
                Some(finite_number(value, element, field, true)?)
            };
        }
    }
    if let Some(value) = bool_property(element, style, "enabled")? {
        config.enabled = value;
    }
    if let Some(value) = bool_property(element, style, "hover-only")? {
        config.hover_only = value;
    }
    if property(element, style, "color").is_some()
        && property(element, style, "color-gradient").is_some()
    {
        return Err(build_error(
            element,
            "BorderBeam color conflicts with color-gradient",
        ));
    }
    if let Some(value) = property(element, style, "color") {
        config.color = if value.trim() == "theme" {
            BorderBeamColor::Theme
        } else {
            BorderBeamColor::Solid(explicit_color(value, element, "color", false)?)
        };
    }
    if let Some(value) = property(element, style, "color-gradient") {
        let mut stops = Vec::new();
        for entry in value.split(',') {
            if stops.len() == BORDER_BEAM_MAX_GRADIENT_STOPS {
                return Err(build_error(
                    element,
                    "BorderBeam color-gradient exceeds 16 stops",
                ));
            }
            let (percent, color) = entry.split_once(':').ok_or_else(|| {
                build_error(
                    element,
                    "BorderBeam color-gradient requires percent:#color,...",
                )
            })?;
            stops.push(BorderBeamGradientStop {
                percent: finite_number(percent, element, "color-gradient percent", false)?,
                color: explicit_color(color, element, "color-gradient", true)?,
            });
        }
        config.color = BorderBeamColor::Gradient(stops);
    }
    config
        .validate()
        .map_err(|error| build_error(element, format!("BorderBeam {error}")))?;
    Ok(config)
}

/// 只接受有限 f32，长度允许一个 px 后缀，时长和渐变百分比必须无单位。
fn finite_number(
    value: &str,
    element: &UiElement,
    field: &str,
    length: bool,
) -> Result<f32, DeclarativeError> {
    let value = value.trim();
    let value = if length {
        value.strip_suffix("px").unwrap_or(value).trim()
    } else {
        value
    };
    value
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| {
            build_error(
                element,
                format!(
                    "BorderBeam {field} must be a finite {}number",
                    if length {
                        "logical-pixel "
                    } else {
                        "unitless "
                    }
                ),
            )
        })
}

/// 在通用十六进制解析前拒绝非 ASCII，阻止 UTF-8 字节切片；渐变只接受显式颜色。
fn explicit_color(
    value: &str,
    element: &UiElement,
    field: &str,
    hex_only: bool,
) -> Result<Color32, DeclarativeError> {
    let value = value.trim();
    if !value.is_ascii() || (hex_only && !value.starts_with('#')) {
        return Err(build_error(
            element,
            format!("BorderBeam {field} requires an ASCII hexadecimal color"),
        ));
    }
    parse_color(value, element, field)?
        .ok_or_else(|| build_error(element, format!("BorderBeam {field} requires a color")))
}

/// 保存上次成功投影和逐字段宿主所有权；换肤不会重置宿主切换的数量或启用状态。
struct ConfigStyleState {
    config: BorderBeamConfig,
    owned: u16,
}

pub(super) fn style_fields(style: &ResolvedStyle) -> Result<BorderBeamConfig, DeclarativeError> {
    let element = UiElement {
        source_key: None,
        tag: "BorderBeam".into(),
        attributes: BTreeMap::new(),
        children: Vec::new(),
        text: String::new(),
    };
    parameters(&element, style)
}

/// 先准备完整合法配置，成功后原地替换，不重建内容或重置内容焦点。
pub(super) fn adapter() -> WidgetStyleAdapter {
    WidgetStyleAdapter::stateful(|widget, style, _, previous| {
        let beam = widget
            .as_any()
            .downcast_ref::<BorderBeam>()
            .ok_or_else(|| DeclarativeError::Build {
                tag: "BorderBeam".into(),
                message: "style target mismatch".into(),
            })?;
        let mut config = style_fields(style)?;
        let previous = previous.and_then(|state| state.downcast_ref::<ConfigStyleState>());
        let mut owned = previous.map_or(0, |state| state.owned);
        if let Some(previous) = previous {
            preserve_runtime_config(&mut config, beam.config(), &previous.config, &mut owned);
        } else if style.sources().is_empty() {
            // 无声明字段的工厂不会准备首份样式状态；首次换肤仍须保留此前的宿主赋值。
            preserve_runtime_config(
                &mut config,
                beam.config(),
                &BorderBeamConfig::default(),
                &mut owned,
            );
        }
        let state = ConfigStyleState {
            config: config.clone(),
            owned,
        };
        Ok(PreparedWidgetStyle::new(move |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<BorderBeam>()
                .expect("validated BorderBeam")
                .set_config(config)
                .expect("validated BorderBeam config");
        })
        .with_state(state))
    })
}

/// 只有宿主实际改变的字段退出声明式管理；其余字段仍能随 CSS 增删与主题更新。
fn preserve_runtime_config(
    target: &mut BorderBeamConfig,
    current: &BorderBeamConfig,
    previous: &BorderBeamConfig,
    owned: &mut u16,
) {
    macro_rules! field {
        ($index:literal, $field:ident) => {
            if current.$field != previous.$field {
                *owned |= 1 << $index;
            }
            if *owned & (1 << $index) != 0 {
                target.$field = current.$field.clone();
            }
        };
    }
    field!(0, color);
    field!(1, count);
    field!(2, duration);
    field!(3, size);
    field!(4, line_width);
    field!(5, outset);
    field!(6, radius);
    field!(7, enabled);
    field!(8, hover_only);
}
