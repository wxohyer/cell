//! 内置控件的属性元数据声明：枚举选项、默认值、字面文本与数值边界的
//! 单一事实来源。属性发现（agent JSON）与属性编辑器（GUI）都读描述符
//! `meta_for`，不再各自维护 `(tag, key)` 猜测表。
//!
//! 声明是稀疏的：只登记与名称推导（`WidgetPropertyMeta::derive`）不同或
//! 需要补充的属性。`builtin_descriptor` 按控件实际注册的
//! `properties ∪ style_properties` 过滤，通用条目（如 `font-weight`）
//! 只落到真正支持该属性的控件上。

use super::{PropertyKind, WidgetChildPolicy, WidgetDescriptor, WidgetPropertyMeta};

type Meta = WidgetPropertyMeta<'static>;

const fn enum_meta(
    name: &'static str,
    choices: &'static [(&'static str, &'static str)],
    default: Option<&'static str>,
) -> Meta {
    let mut meta = WidgetPropertyMeta::new(name, PropertyKind::Enum);
    meta.choices = choices;
    meta.default = default;
    meta
}

const fn bool_meta(name: &'static str, default: bool) -> Meta {
    let mut meta = WidgetPropertyMeta::new(name, PropertyKind::Boolean);
    meta.default = Some(if default { "true" } else { "false" });
    meta
}

const fn literal_meta(name: &'static str, kind: PropertyKind) -> Meta {
    let mut meta = WidgetPropertyMeta::new(name, kind);
    meta.literal_text = true;
    meta.token_allowed = Some(false);
    meta
}

const fn number_meta(
    name: &'static str,
    kind: PropertyKind,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
    default: Option<&'static str>,
) -> Meta {
    let mut meta = WidgetPropertyMeta::new(name, kind);
    meta.min = min;
    meta.max = max;
    meta.step = step;
    meta.default = default;
    meta
}

macro_rules! choices {
    ($($value:literal),+ $(,)?) => {
        &[$(($value, $value)),+]
    };
}

/// 某内置控件的全部声明（标签专属在前、通用在后，同名取先到者），
/// 已按注册属性集过滤。
pub(super) fn builtin_property_meta(
    tag: &str,
    properties: &[String],
    style_properties: &[String],
    child_policy: WidgetChildPolicy,
) -> Vec<Meta> {
    let mut declared: Vec<Meta> = Vec::new();
    let mut push = |meta: Meta| {
        if !declared.iter().any(|item| item.name == meta.name) {
            declared.push(meta);
        }
    };
    match tag {
        "Frame" | "FrameContainer" => {
            push(enum_meta(
                "noise-mode",
                choices!("none", "mono", "duo", "multicolor"),
                None,
            ));
            push(enum_meta(
                "texture-type",
                choices!("none", "paper", "linen", "dots"),
                None,
            ));
            for name in ["layer-blur-mode", "backdrop-blur-mode"] {
                push(enum_meta(name, choices!("none", "uniform", "progressive"), None));
            }
        }
        "Visibility" => push(enum_meta(
            "state",
            choices!("visible", "hidden", "collapsed"),
            Some("visible"),
        )),
        "ProgressBar" => {
            push(enum_meta(
                "type",
                choices!("line", "circle", "dashboard"),
                Some("line"),
            ));
            push(enum_meta(
                "status",
                choices!("auto", "normal", "active", "exception", "success"),
                Some("auto"),
            ));
            push(enum_meta(
                "size",
                choices!("default", "medium", "small"),
                Some("default"),
            ));
            push(enum_meta(
                "stroke-linecap",
                choices!("round", "butt", "square"),
                Some("round"),
            ));
            push(enum_meta(
                "info-placement",
                choices!("inner", "outer"),
                Some("outer"),
            ));
            push(enum_meta(
                "info-align",
                choices!("start", "center", "end"),
                Some("end"),
            ));
            for name in ["gap-placement", "gap-position"] {
                push(enum_meta(
                    name,
                    choices!("top", "bottom", "start", "end", "left", "right"),
                    None,
                ));
            }
            push(bool_meta("show-info", true));
            push(literal_meta("info-text", PropertyKind::Text));
            push(number_meta(
                "value",
                PropertyKind::Number,
                None,
                None,
                Some(1.0),
                None,
            ));
            push(number_meta(
                "success-percent",
                PropertyKind::Number,
                Some(0.0),
                Some(100.0),
                Some(1.0),
                None,
            ));
        }
        "Switch" => {
            push(enum_meta(
                "size",
                choices!("medium", "default", "small"),
                Some("medium"),
            ));
            for name in ["checked-text", "unchecked-text", "semantics-label"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            for name in ["checked-icon", "unchecked-icon"] {
                push(literal_meta(name, PropertyKind::IconRef));
            }
            push(number_meta(
                "disabled-opacity",
                PropertyKind::Number,
                Some(0.0),
                Some(1.0),
                Some(0.01),
                None,
            ));
            for name in [
                "knob-size",
                "knob-margin",
                "content-margin",
                "content-gap",
                "icon-size",
                "focus-ring-width",
                "focus-ring-gap",
            ] {
                push(number_meta(
                    name,
                    PropertyKind::Length,
                    Some(0.0),
                    None,
                    Some(1.0),
                    None,
                ));
            }
        }
        "TextInput" | "TimePicker" => {
            push(enum_meta(
                "size",
                choices!("small", "medium", "middle", "large"),
                (tag == "TimePicker").then_some("medium"),
            ));
            push(enum_meta(
                "variant",
                choices!("outlined", "filled", "borderless", "underlined"),
                (tag == "TimePicker").then_some("outlined"),
            ));
            push(enum_meta(
                "status",
                choices!("none", "error", "warning"),
                (tag == "TimePicker").then_some("none"),
            ));
            for name in ["placeholder", "prefix-icon", "suffix-icon"] {
                let kind = if name == "placeholder" {
                    PropertyKind::Text
                } else {
                    PropertyKind::IconRef
                };
                push(literal_meta(name, kind));
            }
            if tag == "TextInput" {
                push(enum_meta(
                    "count-mode",
                    choices!("utf16", "graphemes"),
                    None,
                ));
                for name in ["max-length", "count-max"] {
                    push(number_meta(
                        name,
                        PropertyKind::Integer,
                        Some(0.0),
                        Some(u32::MAX as f64),
                        Some(1.0),
                        None,
                    ));
                }
                push(literal_meta("error", PropertyKind::Text));
            } else {
                push(enum_meta(
                    "placement",
                    choices!("bottom-left", "bottom-right", "top-left", "top-right"),
                    Some("bottom-left"),
                ));
                for name in ["allow-clear", "show-now", "need-confirm"] {
                    push(bool_meta(name, true));
                }
                let mut format = literal_meta("format", PropertyKind::Text);
                format.default = Some("HH:mm:ss");
                push(format);
                for (name, max) in [
                    ("hour-step", 24.0),
                    ("minute-step", 60.0),
                    ("second-step", 60.0),
                ] {
                    let mut meta = number_meta(
                        name,
                        PropertyKind::Integer,
                        Some(1.0),
                        Some(max),
                        Some(1.0),
                        Some("1"),
                    );
                    meta.literal_text = true;
                    meta.token_allowed = Some(false);
                    push(meta);
                }
                for name in ["value", "disabled-hours", "disabled-minutes", "disabled-seconds", "prefix"] {
                    let kind = if name.starts_with("disabled-") {
                        PropertyKind::IntegerList
                    } else {
                        PropertyKind::Text
                    };
                    push(literal_meta(name, kind));
                }
            }
        }
        "Button" => {
            push(bool_meta("enabled", true));
            push(enum_meta(
                "type",
                choices!("primary", "secondary", "text"),
                Some("secondary"),
            ));
            push(literal_meta("icon-ref", PropertyKind::IconRef));
        }
        "MathFormula" => {
            push(enum_meta(
                "math-style",
                choices!("text", "display"),
                Some("display"),
            ));
            push(enum_meta(
                "formula-align",
                choices!("start", "center", "end"),
                Some("start"),
            ));
            push(literal_meta("semantics-label", PropertyKind::Text));
        }
        "Slider" | "InputNumber" => {
            for name in ["value", "min", "max", "step"] {
                push(number_meta(
                    name,
                    PropertyKind::Number,
                    None,
                    None,
                    None,
                    None,
                ));
            }
            if tag == "Slider" {
                push(enum_meta(
                    "orientation",
                    choices!("horizontal", "vertical"),
                    None,
                ));
                for name in ["vertical", "reverse", "included", "draggable-track", "dots"] {
                    push(bool_meta(name, false));
                }
            } else {
                push(bool_meta("drag-to-adjust", false));
            }
        }
        _ => {}
    }
    // 通用样式属性：只落到注册了该属性的控件（下方过滤）。
    push(enum_meta(
        "font-weight",
        choices!("regular", "semibold"),
        Some("regular"),
    ));
    push(enum_meta(
        "text-align",
        choices!("left", "center", "right"),
        Some("left"),
    ));
    push(enum_meta(
        "type",
        choices!("primary", "secondary", "text"),
        None,
    ));
    push(enum_meta(
        WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE,
        choices!("direct", "cached"),
        Some("direct"),
    ));

    declared.retain(|meta| {
        properties.iter().any(|name| name == meta.name)
            || style_properties.iter().any(|name| name == meta.name)
            || (meta.name == WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE
                && child_policy != WidgetChildPolicy::None)
    });
    declared
}
