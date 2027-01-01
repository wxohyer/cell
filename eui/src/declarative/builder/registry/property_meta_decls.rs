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

const fn literal_default(name: &'static str, default: &'static str) -> Meta {
    let mut meta = literal_meta(name, PropertyKind::Text);
    meta.default = Some(default);
    meta
}

const fn length_meta(
    name: &'static str,
    min: Option<f64>,
    max: Option<f64>,
    default: Option<&'static str>,
) -> Meta {
    let mut meta = number_meta(name, PropertyKind::Length, min, max, Some(1.0), default);
    meta.unit = Some("px");
    meta
}

const fn vector_meta(name: &'static str, min: Option<f64>) -> Meta {
    let mut meta = number_meta(name, PropertyKind::Vector2, min, None, Some(1.0), None);
    meta.unit = Some("px");
    meta
}

const PLACEMENT12: &[(&str, &str)] = &[
    ("top", "top"),
    ("top-left", "top-left"),
    ("top-right", "top-right"),
    ("bottom", "bottom"),
    ("bottom-left", "bottom-left"),
    ("bottom-right", "bottom-right"),
    ("left", "left"),
    ("left-top", "left-top"),
    ("left-bottom", "left-bottom"),
    ("right", "right"),
    ("right-top", "right-top"),
    ("right-bottom", "right-bottom"),
];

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
                choices!("none", "mono", "duo", "multicolor", "multi"),
                None,
            ));
            push(enum_meta(
                "texture-type",
                choices!("none", "paper", "linen", "dots"),
                None,
            ));
            for name in ["layer-blur-mode", "backdrop-blur-mode"] {
                push(enum_meta(
                    name,
                    choices!("none", "uniform", "progressive"),
                    None,
                ));
            }
            push(enum_meta(
                "frame-role",
                choices!("none", "group", "window", "canvas", "surface", "elevated"),
                None,
            ));
            push(bool_meta("clip-content", false));
            push(vector_meta("shadow-offset", None));
            push(vector_meta("inner-shadow-offset", None));
            for name in ["shadow-spread", "inner-shadow-spread"] {
                push(length_meta(name, None, None, None));
            }
            push(number_meta(
                "noise-size",
                PropertyKind::Number,
                Some(1.0),
                Some(8.0),
                Some(0.5),
                None,
            ));
            push(number_meta(
                "texture-scale",
                PropertyKind::Number,
                Some(0.4),
                Some(3.0),
                Some(0.01),
                None,
            ));
            push(number_meta(
                "texture-roughness",
                PropertyKind::Number,
                Some(0.0),
                Some(1.0),
                Some(0.01),
                None,
            ));
            for name in [
                "layer-blur-radius",
                "layer-blur-start",
                "layer-blur-end",
                "backdrop-blur-radius",
                "backdrop-blur-start",
                "backdrop-blur-end",
            ] {
                push(length_meta(name, Some(0.0), Some(100.0), None));
            }
            for name in ["layer-blur-angle", "backdrop-blur-angle", "glass-angle"] {
                let mut meta = number_meta(
                    name,
                    PropertyKind::Number,
                    Some(0.0),
                    Some(360.0),
                    Some(1.0),
                    None,
                );
                meta.unit = Some("deg");
                push(meta);
            }
            push(number_meta(
                "backdrop-blur-saturation",
                PropertyKind::Number,
                Some(0.0),
                Some(2.5),
                Some(0.01),
                None,
            ));
            for name in [
                "glass-refraction",
                "glass-depth",
                "glass-dispersion",
                "glass-frost",
            ] {
                push(number_meta(
                    name,
                    PropertyKind::Number,
                    Some(0.0),
                    Some(1.0),
                    Some(0.01),
                    None,
                ));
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
                choices!("default", "small"),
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
                "min",
                PropertyKind::Number,
                None,
                None,
                Some(1.0),
                Some("0"),
            ));
            push(number_meta(
                "max",
                PropertyKind::Number,
                None,
                None,
                Some(1.0),
                Some("100"),
            ));
            push(number_meta(
                "steps",
                PropertyKind::Integer,
                Some(1.0),
                Some(256.0),
                Some(1.0),
                None,
            ));
            let mut gap_degree = number_meta(
                "gap-degree",
                PropertyKind::Number,
                Some(0.0),
                Some(295.0),
                Some(1.0),
                None,
            );
            gap_degree.unit = Some("deg");
            push(gap_degree);
            push(length_meta("stroke-width", Some(0.0), Some(4096.0), None));
            push(length_meta("step-gap", Some(0.0), Some(4096.0), None));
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
                Some("medium"),
            ));
            push(enum_meta(
                "variant",
                choices!("outlined", "filled", "borderless", "underlined"),
                Some("outlined"),
            ));
            push(enum_meta(
                "status",
                choices!("none", "error", "warning"),
                Some("none"),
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
                    Some("utf16"),
                ));
                for name in ["prefix", "suffix"] {
                    push(literal_meta(name, PropertyKind::Text));
                }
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
                push(number_meta(
                    "visible-rows",
                    PropertyKind::Integer,
                    Some(3.0),
                    Some(15.0),
                    Some(1.0),
                    None,
                ));
                for name in [
                    "value",
                    "disabled-hours",
                    "disabled-minutes",
                    "disabled-seconds",
                    "prefix",
                    "suffix",
                ] {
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
                choices!("primary", "secondary", "dashed", "link", "text"),
                Some("secondary"),
            ));
            push(enum_meta(
                "shape",
                choices!("default", "circle", "round"),
                Some("default"),
            ));
            push(enum_meta(
                "icon-placement",
                choices!("start", "end"),
                Some("start"),
            ));
            for name in ["danger", "ghost", "block"] {
                push(bool_meta(name, false));
            }
            push(literal_meta("semantics-label", PropertyKind::Text));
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
            push(literal_meta("font-family", PropertyKind::Text));
            let mut font_size = number_meta(
                "font-size",
                PropertyKind::Number,
                Some(8.0),
                Some(128.0),
                Some(1.0),
                None,
            );
            font_size.unit = Some("px");
            push(font_size);
        }
        "Slider" | "InputNumber" => {
            if tag == "Slider" {
                push(number_meta(
                    "value",
                    PropertyKind::Number,
                    None,
                    None,
                    None,
                    None,
                ));
                push(number_meta(
                    "min",
                    PropertyKind::Number,
                    None,
                    None,
                    None,
                    Some("0"),
                ));
                push(number_meta(
                    "max",
                    PropertyKind::Number,
                    None,
                    None,
                    None,
                    Some("1"),
                ));
                push(number_meta(
                    "step",
                    PropertyKind::Number,
                    None,
                    None,
                    None,
                    None,
                ));
                push(enum_meta(
                    "orientation",
                    choices!("horizontal", "vertical"),
                    Some("horizontal"),
                ));
                // included 默认 true（轨道填充），其余开关默认 false。
                push(bool_meta("included", true));
                for name in ["vertical", "reverse", "draggable-track", "dots", "range"] {
                    push(bool_meta(name, false));
                }
                for name in ["range-start", "range-end"] {
                    push(number_meta(
                        name,
                        PropertyKind::Number,
                        None,
                        None,
                        None,
                        None,
                    ));
                }
                push(literal_meta("marks", PropertyKind::Text));
                push(enum_meta(
                    "tooltip",
                    choices!("auto", "always", "false"),
                    Some("auto"),
                ));
                push(literal_meta("tooltip-format", PropertyKind::Text));
                push(number_meta(
                    "handle-hover-scale",
                    PropertyKind::Number,
                    Some(0.0),
                    None,
                    Some(0.05),
                    None,
                ));
                for name in ["handle-hit-size", "dot-size"] {
                    push(length_meta(name, Some(0.0), None, None));
                }
            } else {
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
                push(bool_meta("drag-to-adjust", false));
                for name in ["prefix", "suffix", "format", "error"] {
                    push(literal_meta(name, PropertyKind::Text));
                }
            }
        }

        "DockPanel" => {
            for name in ["splitter-size", "splitter-highlight-size"] {
                push(length_meta(name, None, None, None));
            }
            push(length_meta("splitter-hit-extend", Some(0.0), None, None));
        }
        "WrapBox" | "GridPanel" | "UniformGridPanel" => {
            // 这三类容器的 spacing/gap 按二维向量解析（非负），与 VBox/HBox 标量不同。
            for name in ["spacing", "gap"] {
                push(vector_meta(name, Some(0.0)));
            }
            if tag != "WrapBox" {
                push(vector_meta("cell-size", Some(0.0)));
            }
            if tag == "UniformGridPanel" {
                push(number_meta(
                    "columns",
                    PropertyKind::Integer,
                    Some(1.0),
                    Some(65536.0),
                    Some(1.0),
                    Some("1"),
                ));
            }
        }
        "Splitter" => {
            push(enum_meta(
                "orientation",
                choices!("horizontal", "vertical"),
                Some("horizontal"),
            ));
            push(enum_meta(
                "collapse-icons",
                choices!("auto", "always", "hidden"),
                Some("auto"),
            ));
            push(bool_meta("lazy", false));
            push(literal_meta("semantics-label", PropertyKind::Text));
            for name in ["bar-size", "trigger-size", "grip-size"] {
                push(length_meta(name, Some(0.0), None, None));
            }
            push(number_meta(
                "keyboard-step",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(1.0),
                None,
            ));
        }
        "ScrollView" => {
            push(bool_meta("horizontal-scroll", true));
            push(bool_meta("vertical-scroll", true));
        }
        "Canvas" => {
            push(vector_meta("content-size", None));
            push(vector_meta("view-origin", None));
            push(number_meta(
                "zoom",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(0.05),
                None,
            ));
            push(number_meta(
                "min-zoom",
                PropertyKind::Number,
                Some(0.01),
                None,
                Some(0.05),
                Some("0.25"),
            ));
            push(number_meta(
                "max-zoom",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(0.25),
                Some("4"),
            ));
        }
        "Retainer" | "RetainerPanel" => push(bool_meta("clip-content", false)),
        "Label" | "Text" => {
            push(literal_meta("font-family", PropertyKind::Text));
            if tag == "Text" {
                push(number_meta(
                    "line-height",
                    PropertyKind::Number,
                    Some(0.0),
                    None,
                    Some(0.1),
                    None,
                ));
            }
        }
        "Typography" => {
            push(enum_meta(
                "variant",
                choices!("text", "paragraph", "title"),
                Some("text"),
            ));
            push(enum_meta(
                "type",
                choices!("default", "secondary", "success", "warning", "danger"),
                Some("default"),
            ));
            push(number_meta(
                "level",
                PropertyKind::Integer,
                Some(1.0),
                Some(255.0),
                Some(1.0),
                Some("1"),
            ));
            for name in [
                "mark",
                "code",
                "keyboard",
                "underline",
                "delete",
                "strong",
                "italic",
                "copyable",
                "editable",
                "editing",
                "ellipsis",
                "expandable",
                "collapsible",
                "expanded",
            ] {
                push(bool_meta(name, false));
            }
            push(number_meta(
                "edit-max-length",
                PropertyKind::Integer,
                Some(0.0),
                None,
                Some(1.0),
                None,
            ));
            push(number_meta(
                "ellipsis-rows",
                PropertyKind::Integer,
                Some(0.0),
                Some(65535.0),
                Some(1.0),
                Some("1"),
            ));
            for name in ["copy-text", "suffix", "font-family"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            push(literal_default("expand-symbol", "展开"));
            push(literal_default("collapse-symbol", "收起"));
            push(number_meta(
                "line-height",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(0.1),
                None,
            ));
            for name in ["margin-top", "margin-bottom"] {
                push(length_meta(name, None, None, None));
            }
        }
        "Icon" => {
            for name in ["symbol", "svg-path"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            push(literal_default("view-box", "0 0 24 24"));
            push(enum_meta(
                "svg-mode",
                choices!("fill", "stroke"),
                Some("fill"),
            ));
            push(enum_meta(
                "icon-size",
                choices!("sm", "md", "lg", "xl"),
                None,
            ));
            push(literal_meta("icon-ref", PropertyKind::IconRef));
        }
        "Image" => {
            push(literal_meta("source", PropertyKind::Text));
            push(enum_meta(
                "fit",
                choices!("stretch", "contain", "cover", "none"),
                None,
            ));
        }
        "Divider" => push(enum_meta(
            "orientation",
            choices!("horizontal", "vertical"),
            Some("horizontal"),
        )),
        "Alert" => {
            push(enum_meta(
                "kind",
                choices!("info", "success", "warning", "error"),
                Some("info"),
            ));
            for name in ["title", "description"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            push(bool_meta("show-icon", true));
            push(bool_meta("closable", false));
            push(bool_meta("open", true));
        }
        "Tag" => {
            push(enum_meta(
                "tone",
                choices!("neutral", "accent", "success", "warning", "danger"),
                Some("neutral"),
            ));
            push(bool_meta("bordered", true));
            for name in ["closable", "clickable", "selected"] {
                push(bool_meta(name, false));
            }
        }
        "Empty" => {
            push(literal_default("title", "暂无内容"));
            push(literal_meta("description", PropertyKind::Text));
        }
        "Spinner" => {
            push(literal_meta("label", PropertyKind::Text));
            push(bool_meta("spinning", true));
        }
        "Form" => {
            push(enum_meta(
                "layout",
                choices!("vertical", "horizontal"),
                Some("vertical"),
            ));
            push(length_meta("label-width", Some(0.0), None, None));
        }
        "Badge" | "BadgeRibbon" => {
            push(number_meta(
                "count",
                PropertyKind::Integer,
                Some(0.0),
                None,
                Some(1.0),
                None,
            ));
            push(enum_meta(
                "status",
                choices!("success", "processing", "default", "error", "warning"),
                None,
            ));
            if tag == "Badge" {
                for name in ["dot-size", "status-size"] {
                    push(length_meta(name, Some(0.0), None, None));
                }
            } else {
                push(number_meta(
                    "fold-darkening",
                    PropertyKind::Number,
                    Some(0.0),
                    Some(1.0),
                    Some(0.01),
                    None,
                ));
                for name in ["fold-size", "overhang"] {
                    push(length_meta(name, Some(0.0), None, None));
                }
                push(length_meta("inset", None, None, None));
            }
        }
        "Tooltip" => {
            for name in ["title", "content", "trigger"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            push(enum_meta("placement", PLACEMENT12, None));
            for name in ["enter-delay", "leave-delay"] {
                let mut meta = number_meta(
                    name,
                    PropertyKind::Number,
                    Some(0.0),
                    Some(60.0),
                    Some(0.1),
                    Some("0.1"),
                );
                meta.unit = Some("s");
                push(meta);
            }
            push(bool_meta("arrow", true));
            push(bool_meta("arrow-point-at-center", false));
            push(bool_meta("auto-adjust-overflow", true));
            push(bool_meta("open", false));
            push(length_meta("arrow-size", Some(0.0), None, None));
        }
        "Descriptions" => {
            push(literal_meta("title", PropertyKind::Text));
            push(number_meta(
                "column",
                PropertyKind::Integer,
                Some(1.0),
                Some(64.0),
                Some(1.0),
                Some("3"),
            ));
            push(literal_meta("responsive-columns", PropertyKind::Text));
            push(enum_meta(
                "layout",
                choices!("horizontal", "vertical"),
                Some("horizontal"),
            ));
            push(bool_meta("bordered", false));
            push(bool_meta("colon", true));
            push(number_meta(
                "label-ratio",
                PropertyKind::Number,
                Some(0.05),
                Some(0.95),
                Some(0.01),
                None,
            ));
        }
        "Checkbox" => {
            push(bool_meta("indeterminate", false));
            push(length_meta("box-size", Some(0.0), None, None));
        }
        "RadioGroup" => {
            push(literal_meta("value", PropertyKind::Text));
            push(enum_meta(
                "orientation",
                choices!("horizontal", "vertical"),
                Some("horizontal"),
            ));
            push(enum_meta(
                "option-type",
                choices!("default", "button"),
                Some("default"),
            ));
            push(enum_meta(
                "button-style",
                choices!("outline", "solid"),
                Some("outline"),
            ));
            push(bool_meta("block", false));
            push(literal_meta("semantics-label", PropertyKind::Text));
        }
        "AutoComplete" => {
            push(literal_meta("placeholder", PropertyKind::Text));
            push(bool_meta("select-on-enter", true));
            push(number_meta(
                "max-visible-options",
                PropertyKind::Integer,
                Some(1.0),
                Some(32.0),
                Some(1.0),
                None,
            ));
        }
        "Select" => {
            push(literal_meta("value", PropertyKind::Text));
            push(literal_meta("placeholder", PropertyKind::Text));
        }
        "SegmentedControl" => {
            push(number_meta(
                "selected",
                PropertyKind::Integer,
                Some(0.0),
                None,
                Some(1.0),
                None,
            ));
            push(enum_meta(
                "orientation",
                choices!("horizontal", "vertical"),
                Some("horizontal"),
            ));
            push(enum_meta(
                "shape",
                choices!("default", "round"),
                Some("default"),
            ));
            push(bool_meta("block", false));
            push(literal_meta("semantics-label", PropertyKind::Text));
            push(enum_meta(
                "selected-font-weight",
                choices!("regular", "medium", "semibold", "bold"),
                None,
            ));
            for name in ["icon-size", "divider-inset"] {
                push(length_meta(name, Some(0.0), None, None));
            }
            push(vector_meta("segment-size", Some(0.0)));
        }
        "DatePicker" => {
            for name in ["value", "min-date", "max-date", "placeholder"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            push(literal_default("format", "YYYY-MM-DD"));
            push(bool_meta("show-today", true));
            push(bool_meta("allow-clear", true));
            push(bool_meta("need-confirm", false));
        }
        "ColorPicker" => {
            push(literal_meta("value", PropertyKind::Text));
            push(enum_meta(
                "format",
                choices!("hex", "rgb", "hsb"),
                Some("hex"),
            ));
            push(enum_meta(
                "mode",
                choices!("single", "gradient", "both"),
                Some("single"),
            ));
            push(enum_meta(
                "trigger",
                choices!("click", "hover"),
                Some("click"),
            ));
            push(enum_meta(
                "placement",
                choices!("bottom-left", "bottom-right", "top-left", "top-right"),
                Some("bottom-left"),
            ));
            push(bool_meta("arrow", true));
            for name in ["presets", "preset-groups"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            for name in ["disabled-alpha", "disabled-format", "inline-palette"] {
                push(bool_meta(name, false));
            }
            push(bool_meta("show-text", true));
        }
        "Message" => {
            push(enum_meta(
                "kind",
                choices!("info", "success", "warning", "error", "loading"),
                Some("info"),
            ));
            let mut duration = number_meta(
                "duration",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(0.5),
                None,
            );
            duration.unit = Some("s");
            push(duration);
            push(number_meta(
                "max-count",
                PropertyKind::Integer,
                Some(1.0),
                None,
                Some(1.0),
                None,
            ));
            push(bool_meta("closable", false));
        }
        "Popconfirm" => {
            push(literal_default("confirm-text", "确定"));
            push(literal_default("cancel-text", "取消"));
        }
        "Drawer" => {
            push(literal_meta("title", PropertyKind::Text));
            push(enum_meta(
                "placement",
                choices!("left", "right", "top", "bottom"),
                Some("right"),
            ));
            for name in ["mask", "mask-closable", "keyboard", "closable"] {
                push(bool_meta(name, true));
            }
        }
        "Modal" => {
            push(bool_meta("dismiss-on-background", true));
            push(bool_meta("dismiss-on-escape", true));
        }
        "Window" => {
            push(literal_default("title", "Window"));
            push(literal_meta("subtitle", PropertyKind::Text));
            push(bool_meta("closable", true));
            push(bool_meta("maximizable", false));
            push(bool_meta("collapsible", true));
            push(bool_meta("horizontal-scroll", false));
            push(bool_meta("vertical-scroll", true));
            push(bool_meta("open", true));
        }
        "Collapse" => {
            push(bool_meta("accordion", false));
            for name in ["arrow-size", "icon-size"] {
                push(length_meta(name, Some(0.0), None, None));
            }
        }
        "Dropdown" => {
            push(enum_meta("placement", PLACEMENT12, Some("bottom-left")));
            push(enum_meta(
                "trigger",
                choices!("click", "hover", "manual"),
                Some("click"),
            ));
            for name in ["chevron-size", "arrow-size", "popup-offset"] {
                push(length_meta(name, Some(0.0), None, None));
            }
        }
        "ContextMenu" => {
            push(bool_meta("shadow", true));
            let mut hover = number_meta(
                "hover-delay",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(0.05),
                Some("0.15"),
            );
            hover.unit = Some("s");
            push(hover);
            let mut grace = number_meta(
                "submenu-grace",
                PropertyKind::Number,
                Some(0.0),
                None,
                Some(0.05),
                Some("0.3"),
            );
            grace.unit = Some("s");
            push(grace);
            for name in ["separator-height", "group-height", "shadow-spread"] {
                push(length_meta(name, None, None, None));
            }
            push(vector_meta("shadow-offset", None));
        }
        "Menu" => {
            push(enum_meta(
                "mode",
                choices!("horizontal", "vertical", "inline"),
                Some("vertical"),
            ));
            push(bool_meta("selectable", true));
            push(literal_meta("selected-key", PropertyKind::Text));
            push(length_meta("active-bar-size", Some(0.0), None, None));
        }
        "ListView" => push(literal_meta("selected", PropertyKind::Text)),
        "TreeView" => {
            push(bool_meta("compact", false));
            for name in ["icon-size", "toggle-size"] {
                push(length_meta(name, Some(0.0), None, None));
            }
        }
        "TabView" => {
            push(number_meta(
                "selected",
                PropertyKind::Integer,
                Some(0.0),
                None,
                Some(1.0),
                None,
            ));
            push(literal_meta("selected-key", PropertyKind::Text));
            push(enum_meta(
                "tab-bar",
                choices!("visible", "hidden"),
                Some("visible"),
            ));
            push(length_meta("tab-vertical-inset", Some(0.0), None, None));
        }
        "Breadcrumb" => push(bool_meta("enabled", true)),
        "Inspector" | "DetailsPanel" => {
            push(literal_default("title", "Inspector"));
            for name in ["subtitle", "empty-message", "search"] {
                push(literal_meta(name, PropertyKind::Text));
            }
            push(enum_meta(
                "filter",
                choices!("all", "modified", "favorites"),
                Some("all"),
            ));
            push(bool_meta("show-advanced", false));
            push(bool_meta("locked", false));
            push(vector_meta("action-button-size", Some(0.0)));
            push(vector_meta("min-size", Some(0.0)));
        }
        _ => {}
    }
    // 通用样式属性：只落到注册了该属性的控件（下方过滤）。
    push(enum_meta(
        "font-weight",
        choices!("regular", "medium", "semibold", "bold"),
        Some("regular"),
    ));
    push(enum_meta(
        "text-align",
        choices!("left", "center", "right"),
        Some("left"),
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
