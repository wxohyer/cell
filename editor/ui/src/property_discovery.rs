//! Public author property contracts from the same registered EUI allowlists as validation.
use crate::layout_document::bypass_attribute_for;
use eui::{PropertyKind, WidgetDescriptor, WidgetFactoryRegistry, WidgetPropertyMeta};
use serde_json::{Value, json};

/// 控件属性的单一事实元数据；供语义发现 JSON 与前端属性检查器共同消费。
/// `kind` 与数值边界来自描述符 `meta_for`（覆盖条目优先、其余按名推导）；
/// `literal_type` 保留旧四值折叠（Enum/Boolean/Color/Text）供既有消费方，
/// 新消费方应读 `kind`。含 `f64` 边界，故只有 `PartialEq` 没有 `Eq`。
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorPropertySpec {
    pub key: String,
    pub style: bool,
    pub literal_type: &'static str,
    pub choices: Vec<&'static str>,
    pub default: &'static str,
    pub token_allowed: bool,
    pub literal_text: bool,
    pub kind: PropertyKind,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub category: Option<String>,
    pub label: Option<String>,
    pub tooltip: Option<String>,
    pub resettable: bool,
}

/// 统一的颜色属性判定，供 `property_discovery` 与 `inspector_schema` 共享。
/// 分类表已下沉 eui 推导（梯度/颜色列表三键不是 `Color`），此处只转调。
pub fn is_color_property(key: &str) -> bool {
    WidgetPropertyMeta::derive(key).kind == PropertyKind::Color
}

pub fn property_choices(tag: &str, key: &str) -> Option<Vec<&'static str>> {
    match key {
        "noise-mode" if matches!(tag, "Frame" | "FrameContainer") => {
            Some(vec!["none", "mono", "duo", "multicolor"])
        }
        "texture-type" if matches!(tag, "Frame" | "FrameContainer") => {
            Some(vec!["none", "paper", "linen", "dots"])
        }
        "layer-blur-mode" | "backdrop-blur-mode" if matches!(tag, "Frame" | "FrameContainer") => {
            Some(vec!["none", "uniform", "progressive"])
        }
        WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE => Some(vec!["direct", "cached"]),
        "state" if tag == "Visibility" => Some(vec!["visible", "hidden", "collapsed"]),
        "type" if tag == "ProgressBar" => Some(vec!["line", "circle", "dashboard"]),
        "status" if tag == "ProgressBar" => {
            Some(vec!["auto", "normal", "active", "exception", "success"])
        }
        "size" if tag == "ProgressBar" => Some(vec!["default", "medium", "small"]),
        "stroke-linecap" if tag == "ProgressBar" => Some(vec!["round", "butt", "square"]),
        "info-placement" if tag == "ProgressBar" => Some(vec!["inner", "outer"]),
        "info-align" if tag == "ProgressBar" => Some(vec!["start", "center", "end"]),
        "gap-placement" if tag == "ProgressBar" => {
            Some(vec!["top", "bottom", "start", "end", "left", "right"])
        }
        "gap-position" if tag == "ProgressBar" => {
            Some(vec!["top", "bottom", "start", "end", "left", "right"])
        }
        "size" if tag == "Switch" => Some(vec!["medium", "default", "small"]),
        "size" if matches!(tag, "TextInput" | "TimePicker") => {
            Some(vec!["small", "medium", "middle", "large"])
        }
        "variant" if matches!(tag, "TextInput" | "TimePicker") => {
            Some(vec!["outlined", "filled", "borderless", "underlined"])
        }
        "status" if matches!(tag, "TextInput" | "TimePicker") => {
            Some(vec!["none", "error", "warning"])
        }
        "placement" if tag == "TimePicker" => {
            Some(vec!["bottom-left", "bottom-right", "top-left", "top-right"])
        }
        "count-mode" if tag == "TextInput" => Some(vec!["utf16", "graphemes"]),
        "font-weight" => Some(vec!["regular", "semibold"]),
        "text-align" => Some(vec!["left", "center", "right"]),
        "type" => Some(vec!["primary", "secondary", "text"]),
        "math-style" if tag == "MathFormula" => Some(vec!["text", "display"]),
        "formula-align" if tag == "MathFormula" => Some(vec!["start", "center", "end"]),
        "pan-axes" | "zoom-axes" if tag == "Plot" => Some(vec!["both", "x", "y", "none"]),
        "tick-placement" if tag == "Plot" => Some(vec!["axes", "frame"]),
        "equal-units" if tag == "Plot" => Some(vec!["false", "true"]),
        _ => None,
    }
}

fn is_boolean_property(tag: &str, key: &str) -> bool {
    // 布尔名表已下沉 eui 推导（ProgressBar 三键在 eui 中为全局布尔名），
    // 标签不再参与判定；保留签名供 contract() 既有调用点使用。
    let _ = tag;
    WidgetPropertyMeta::derive(key).kind == PropertyKind::Boolean
}

fn property_default(tag: &str, key: &str) -> &'static str {
    match (tag, key) {
        (_, WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE) => "direct",
        ("Visibility", "state") => "visible",
        ("Plot", "x-min") => "-10",
        ("Plot", "x-max") => "10",
        ("Plot", "y-min") => "-6",
        ("Plot", "y-max") => "6",
        ("Plot", "pan-axes" | "zoom-axes") => "both",
        ("Plot", "tick-placement") => "frame",
        ("Plot", "equal-units") => "false",
        ("MathFormula", "math-style") => "display",
        ("MathFormula", "formula-align") => "start",
        ("Button", "enabled") => "true",
        ("Button", "type") => "secondary",
        (_, "font-weight") => "regular",
        (_, "text-align") => "left",
        ("Switch", "size") => "medium",
        ("TimePicker", "size") => "medium",
        ("TimePicker", "variant") => "outlined",
        ("TimePicker", "status") => "none",
        ("TimePicker", "placement") => "bottom-left",
        ("TimePicker", "allow-clear" | "show-now" | "need-confirm") => "true",
        ("TimePicker", "format") => "HH:mm:ss",
        ("TimePicker", "hour-step" | "minute-step" | "second-step") => "1",
        ("ProgressBar", "type") => "line",
        ("ProgressBar", "status") => "auto",
        ("ProgressBar", "size") => "default",
        ("ProgressBar", "stroke-linecap") => "round",
        ("ProgressBar", "info-placement") => "outer",
        ("ProgressBar", "info-align") => "end",
        ("ProgressBar", "show-info") => "true",
        _ if is_boolean_property(tag, key) => "false",
        _ => "",
    }
}

fn is_literal_text_property(tag: &str, key: &str) -> bool {
    matches!(
        (tag, key),
        ("Plot", "x-min" | "x-max" | "y-min" | "y-max" | "annotations")
            | ("MathFormula", "semantics-label")
            | ("TextInput" | "TimePicker", "placeholder" | "prefix-icon" | "suffix-icon")
            | ("TextInput", "error")
            | ("Button", "icon-ref")
            | (
                "Switch",
                "checked-text"
                    | "unchecked-text"
                    | "checked-icon"
                    | "unchecked-icon"
                    | "semantics-label"
            )
            | (
                "TimePicker",
                "value"
                    | "format"
                    | "hour-step"
                    | "minute-step"
                    | "second-step"
                    | "disabled-hours"
                    | "disabled-minutes"
                    | "disabled-seconds"
                    | "prefix"
            )
            | ("ProgressBar", "info-text")
    )
}

/// 注意：本 JSON 合同本步暂不读描述符 `property_meta`，仍由本地
/// choices/boolean/color 表与逐控件特判生成；与 `allowed_property_specs`
/// 的 meta 视图并存，待覆盖表迁入描述符后再统一。
fn contract(tag: &str, key: &str, style: bool) -> Value {
    let mut v = json!({"field":format!("attribute.{key}"),"wire_type":"Text","reset_type":"Null","operation":"ui.property_set","batch_operation":"ui.properties_set","semantic_storage":"ui.attributes","token_allowed":style,"validation":"registered EUI build; missing tokens and invalid literals reject the whole candidate"});
    let choices = property_choices(tag, key);
    if key == WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE {
        v["default"] = json!("direct");
    }
    if let Some(values) = choices {
        v["literal_type"] = json!("Enum");
        v["allowed"] = json!(values);
    } else if is_boolean_property(tag, key) {
        v["literal_type"] = json!("Boolean");
        v["allowed"] = json!(["true", "false"]);
    } else if tag == "TimePicker" && matches!(key, "hour-step" | "minute-step" | "second-step") {
        v["literal_type"] = json!("Integer");
        v["minimum"] = json!(1);
        v["maximum"] = json!(if key == "hour-step" { 24 } else { 60 });
    } else if tag == "TimePicker"
        && matches!(
            key,
            "disabled-hours" | "disabled-minutes" | "disabled-seconds"
        )
    {
        v["literal_type"] = json!("IntegerList");
        v["syntax"] = json!(
            "comma-separated bounded unsigned integers; empty clears; hours 0..23, minutes/seconds 0..59"
        );
    } else if tag == "TimePicker" && key == "format" {
        v["syntax"] = json!(
            "bounded core TimePicker format: H/HH/h/hh, m/mm, s/ss and a/A with literal separators"
        );
    } else if tag == "TextInput" && matches!(key, "max-length" | "count-max") {
        v["literal_type"] = json!("NonnegativeInteger");
        v["minimum"] = json!(0);
        v["maximum"] = json!(u32::MAX);
        v["unit"] = json!(if key == "max-length" {
            "UTF-16 code units"
        } else {
            "count-mode units"
        });
        v["syntax"] = json!("digits only; no sign, fraction, exponent, whitespace, or px suffix");
    } else if (matches!(tag, "TextInput" | "TimePicker")
        && matches!(key, "prefix-icon" | "suffix-icon"))
        || (tag == "Switch" && matches!(key, "checked-icon" | "unchecked-icon"))
        || (tag == "Button" && key == "icon-ref")
    {
        v["literal_type"] = json!("IconRef");
        v["syntax"] = json!(if tag == "Switch" {
            "registered pack/path key; empty or none clears the icon"
        } else {
            "registered pack/path key; empty clears the icon"
        });
    } else if tag == "Switch"
        && matches!(key, "checked-text" | "unchecked-text" | "semantics-label")
    {
        v["literal_type"] = json!("Text");
        v["max_utf8_bytes"] = json!(1024);
        v["token_allowed"] = json!(false);
        v["syntax"] = json!(
            "raw UTF-8 author text; whitespace and token(...) text are preserved; stylesheet CSS follows CSS syntax"
        );
        v["validation"] = json!(
            "registered Switch literal text; values exceeding 1024 UTF-8 bytes reject the whole candidate"
        );
    } else if tag == "Switch" && key == "disabled-opacity" {
        v["literal_type"] = json!("FiniteNumber");
        v["minimum"] = json!(0);
        v["maximum"] = json!(1);
    } else if tag == "Switch"
        && matches!(
            key,
            "knob-size"
                | "knob-margin"
                | "content-margin"
                | "content-gap"
                | "icon-size"
                | "focus-ring-width"
                | "focus-ring-gap"
        )
    {
        v["literal_type"] = json!("NonnegativeLength");
        v["unit"] = json!("logical_pixels");
        v["minimum"] = json!(0);
        v["example"] = json!("3");
    } else if tag == "Plot" && matches!(key, "x-min" | "x-max" | "y-min" | "y-max") {
        v["literal_type"] = json!("FiniteNumber");
        v["range"] =
            json!("ordered axis endpoints, abs <= 1e150, span >= 1e-12; validated atomically");
    } else if key == "font-size" {
        v["literal_type"] = json!("FiniteNumber");
        v["unit"] = json!("logical_pixels");
        v["minimum_exclusive"] = json!(0);
        #[cfg(feature = "math-formula")]
        if tag == "MathFormula" {
            v.as_object_mut()
                .expect("property contract object")
                .remove("minimum_exclusive");
            v["minimum"] = json!(eui::MATH_FORMULA_MIN_FONT_SIZE);
            v["maximum"] = json!(eui::MATH_FORMULA_MAX_FONT_SIZE);
        }
        v["example"] = json!("18");
    } else if tag == "MathFormula" && key == "semantics-label" {
        v["literal_type"] = json!("Text");
        #[cfg(feature = "math-formula")]
        {
            v["max_utf8_bytes"] = json!(eui::MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES);
        }
    } else if is_color_property(key) {
        v["literal_type"] = json!("Color");
        v["example"] = json!("#225588");
        v["syntax"] = json!(
            "EUI color literal or declared token; transparent/none supported only by owning style field"
        );
    } else if matches!(
        key,
        "border-width"
            | "corner-radius"
            | "padding"
            | "spacing"
            | "gap"
            | "shadow-blur"
            | "inner-shadow-blur"
            | "layer-blur-radius"
            | "layer-blur-start"
            | "layer-blur-end"
            | "backdrop-blur-radius"
            | "backdrop-blur-start"
            | "backdrop-blur-end"
            | "row-spacing"
            | "column-spacing"
    ) {
        v["literal_type"] = json!("NonnegativeLength");
        v["unit"] = json!("logical_pixels");
        v["minimum"] = json!(0);
        v["example"] = json!("8");
        v["components"] =
            json!("scalar; owning widget may additionally accept a vector/radii literal");
    } else if matches!(key, "value" | "min" | "max" | "step") {
        v["literal_type"] = json!("WidgetDeclaredValue");
        v["unit"] = json!("widget_value");
        v["range"] = json!(
            "finite numeric for numeric widgets; configured min/max/step normalization applies"
        );
    } else {
        v["literal_type"] = json!("Text");
    }
    if tag == "ProgressBar" {
        progress_contract(key, &mut v);
    }
    v
}

/// 返回单个控件可作者化属性的去重列表（按注册顺序），供前端检查器直接消费。
/// `kind`/边界/单位/分类/标签/提示由描述符 `meta_for` 直填（覆盖条目优先、
/// 其余按名推导）；choices/default/literal_text 优先 meta 覆盖，其次本地旧表
/// （旧表尚未迁入描述符，见 `property_choices`/`property_default`/
/// `is_literal_text_property`）。无覆盖且旧表给出 choices 时 kind 提升为 Enum，
/// 与旧 `literal_type` 语义保持一致。
pub fn allowed_property_specs(
    registry: &WidgetFactoryRegistry,
    tag: &str,
) -> Vec<AuthorPropertySpec> {
    if tag == crate::resource_instance::RESOURCE_INSTANCE_TAG {
        return Vec::new();
    }
    let Some(descriptor) = registry.descriptor_ref(tag) else {
        return Vec::new();
    };
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    let mut specs = Vec::<AuthorPropertySpec>::new();
    visit_allowed_fields(registry, tag, |key, style| {
        let over = descriptor
            .property_meta
            .iter()
            .find(|meta| meta.name == key);
        let meta = descriptor.meta_for(key);
        let old_choices = property_choices(tag, key);
        let kind = if over.is_none() && old_choices.is_some() {
            PropertyKind::Enum
        } else {
            meta.kind
        };
        let choices = if let Some(over) = over.filter(|meta| !meta.choices.is_empty()) {
            over.choices.iter().map(|(value, _)| *value).collect()
        } else if (over.is_none() || kind == PropertyKind::Enum)
            && let Some(values) = old_choices
        {
            values
        } else if kind == PropertyKind::Boolean {
            vec!["false", "true"]
        } else {
            Vec::new()
        };
        let literal_type = match kind {
            PropertyKind::Enum => "Enum",
            PropertyKind::Boolean => "Boolean",
            PropertyKind::Color => "Color",
            _ => "Text",
        };
        let literal_text = meta.literal_text || is_literal_text_property(tag, key);
        let spec = AuthorPropertySpec {
            key: key.to_owned(),
            style,
            literal_type,
            choices,
            default: over
                .and_then(|meta| meta.default)
                .unwrap_or_else(|| property_default(tag, key)),
            token_allowed: meta.token_allowed.unwrap_or(style && !literal_text),
            literal_text,
            kind,
            min: meta.min,
            max: meta.max,
            step: meta.step,
            unit: meta.unit.map(str::to_owned),
            category: meta.category.map(str::to_owned),
            label: meta.label.map(str::to_owned),
            tooltip: meta.tooltip.map(str::to_owned),
            resettable: meta.resettable,
        };
        if let Some(&idx) = seen.get(key) {
            specs[idx] = spec;
        } else {
            seen.insert(key.to_owned(), specs.len());
            specs.push(spec);
        }
    });
    specs
}

/// 判断给定控件标签与属性键是否属于当前开放的作者属性。
pub fn property_is_allowed(registry: &WidgetFactoryRegistry, tag: &str, key: &str) -> bool {
    if tag == crate::resource_instance::RESOURCE_INSTANCE_TAG
        || registry.descriptor_ref(tag).is_none()
    {
        return false;
    }
    let mut found = false;
    visit_allowed_fields(registry, tag, |candidate, _| {
        if candidate == key {
            found = true;
        }
    });
    found
}

/// Progress 的属性提示复用正式解析语法和预算，不引入新的作者值类型或执行入口。
fn progress_contract(key: &str, value: &mut Value) {
    if value["literal_type"] == "Enum" {
        value["token_allowed"] = json!(false);
    }
    match key {
        "show-info" | "show-value" | "animate" => {
            value["literal_type"] = json!("Boolean");
            value["allowed"] = json!(["true", "false"]);
            value["token_allowed"] = json!(false);
            if key != "animate" {
                value["syntax"] = json!("show-info and legacy show-value are mutually exclusive");
            }
        }
        "info-text" => {
            value["literal_type"] = json!("Text");
            value["max_utf8_bytes"] = json!(eui::PROGRESS_MAX_TEXT_BYTES);
            value["token_allowed"] = json!(false);
            value["syntax"] =
                json!("literal UTF-8 text; whitespace and token(...) text are preserved");
        }
        "success-percent" => {
            value["literal_type"] = json!("FiniteNumberOrNone");
            value["minimum"] = json!(0);
            value["maximum"] = json!(100);
        }
        "stroke-width" => {
            value["literal_type"] = json!("FiniteLengthOrNone");
            value["minimum_exclusive"] = json!(0);
            value["maximum"] = json!(4096);
            value["unit"] = json!("line: logical_pixels; circle/dashboard: diameter_percent");
            value["syntax"] = json!(
                "line accepts a finite logical-pixel number, optionally px; circle/dashboard requires a unitless diameter-percentage number such as 6, without px or %; none uses line size preset or max(diameter*0.06, 3px)"
            );
        }
        "step-gap" => {
            value["literal_type"] = json!("NonnegativeLength");
            value["minimum"] = json!(0);
            value["maximum"] = json!(4096);
            value["unit"] = json!("line: logical_pixels; circle/dashboard: 100x100_viewbox_units");
            value["syntax"] = json!(
                "finite gap; requires steps; default gap is 2; circle/dashboard scales by actual diameter/100 and deducts the gap from each segment tail"
            );
        }
        "steps" => {
            value["literal_type"] = json!("IntegerOrNone");
            value["minimum"] = json!(1);
            value["maximum"] = json!(eui::PROGRESS_MAX_STEPS);
            value["token_allowed"] = json!(false);
        }
        "gap-degree" => {
            value["literal_type"] = json!("FiniteNumber");
            value["minimum"] = json!(0);
            value["maximum"] = json!(295);
            value["unit"] = json!("degrees");
        }
        "stroke-colors" => {
            value["literal_type"] = json!("ColorList");
            value["maximum_items"] = json!(eui::PROGRESS_MAX_COLORS);
            value["token_allowed"] = json!(false);
            value["syntax"] = json!(
                "1..256 comma-separated #RRGGBB/#RRGGBBAA colors; mutually exclusive with stroke-color and stroke-gradient"
            );
        }
        "stroke-gradient" => {
            value["literal_type"] = json!("Gradient");
            value["maximum_items"] = json!(eui::PROGRESS_MAX_GRADIENT_STOPS);
            value["token_allowed"] = json!(false);
            value["syntax"] = json!(
                "angle|offset:#color,...; finite angle, 1..16 nondecreasing offsets in 0..1; explicit hexadecimal colors; mutually exclusive with stroke-color and stroke-colors"
            );
        }
        "stroke-color" => {
            value["syntax"] = json!(
                "#RRGGBB/#RRGGBBAA or color token; theme inherits; mutually exclusive with stroke-colors and stroke-gradient"
            );
        }
        "success-color" => {
            value["syntax"] =
                json!("#RRGGBB/#RRGGBBAA or color token; none restores theme success color");
        }
        "value" | "min" | "max" => {
            value["literal_type"] = json!("FiniteNumber");
            value["range"] =
                json!("finite f32; min <= max; value is clamped to the configured range");
        }
        "gap-placement" | "gap-position" => {
            value["syntax"] = json!(
                "top/bottom/start/end; left/right aliases map to start/end; gap-placement and gap-position are mutually exclusive"
            );
        }
        _ => {}
    }
}
/// The property and style lists are the actual product registration. Duplicate
/// entries are visited in the same order as the map producer, so both of their
/// constructions are charged even though the last one wins.
fn visit_allowed_fields(
    registry: &WidgetFactoryRegistry,
    tag: &str,
    mut visit: impl FnMut(&str, bool),
) {
    let Some(descriptor) = registry.descriptor_ref(tag) else {
        return;
    };
    if descriptor.supports_render_surface() {
        visit(WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE, false);
    }
    let properties = descriptor.properties.iter().map(|k| (k.as_str(), false));
    let styles = registry
        .supported_style_field_names(tag)
        .into_iter()
        .flatten()
        .map(|k| (k, true));
    for (key, style) in properties.chain(styles) {
        if !bypass_attribute_for(tag, key)
            && key != WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE
            && key != "bind"
            && !key.starts_with("bind-")
            && (!key.starts_with("on-") || key == "on-color")
            && key != "command"
        {
            visit(key, style);
        }
    }
}

pub(crate) fn allowed_projection_upper(
    registry: &WidgetFactoryRegistry,
    tag: &str,
) -> Result<
    (cell_project::ProjectDomainTypedActionUpperBound, u64),
    cell_project::ProjectCommandError,
> {
    use cell_semantics::SemanticValue;
    let overflow = || {
        cell_project::ProjectCommandError::new(
            cell_project::ProjectErrorCode::BudgetExceeded,
            "UI property discovery shape overflow",
        )
    };
    // contract/progress_contract emit at most 20 keys
    // per registered field, including up to six enum choices. The longest
    // fixed syntax literal is under 256 bytes. The entire fixed leaf text
    // (names, explanation, examples, choices, units) fits in 1536 bytes.
    const FIELD_KEYS: u64 = 20;
    let map_node =
        (11 * (size_of::<String>() + size_of::<Value>()) + 12 * size_of::<usize>() + 128) as u64;
    let json = 6 * map_node + (FIELD_KEYS + 8) * (size_of::<Value>() as u64 + 64) + 1536;
    // json_semantic consumes String values. Each object becomes a list of
    // two-element lists. Include collection growth plus the allowed array.
    let semantic =
        (6 * FIELD_KEYS + 4 * 8) * size_of::<SemanticValue>() as u64 + (FIELD_KEYS + 8) * 64 + 1536;
    // The fixed envelope includes the author_fields/layout/reserved maps.
    // Four equivalent field-sized groups cover their separate small roots,
    // every map member and both the resource-instance and ordinary variants.
    let mut units = 4u64;
    let mut names = tag.len() as u64;
    if tag != crate::resource_instance::RESOURCE_INSTANCE_TAG {
        visit_allowed_fields(registry, tag, |key, _| {
            units = units.saturating_add(1);
            names = names.saturating_add(key.len() as u64);
        });
    }
    // Construction of each ordered contract, the final json! conversion,
    // the ordered-field map and the by-value semantic conversion are separate.
    let price = |per: u64, copies: u64| {
        units
            .checked_mul(per)
            .and_then(|v| names.checked_mul(copies).and_then(|n| v.checked_add(n)))
            .ok_or_else(overflow)
    };
    let staged_bytes = price(3 * json + semantic + map_node, 8)?;
    // During the final json! call the field table and its new Value coexist;
    // conversion then holds the undrained Value and growing semantic lists.
    let resident_bytes = price((2 * json + map_node).max(json + semantic), 4)?;
    let returned = price(semantic, 2)?;
    let work_units = staged_bytes.checked_mul(2).ok_or_else(overflow)?;
    Ok((
        cell_project::ProjectDomainTypedActionUpperBound {
            work_units,
            staged_bytes,
            resident_bytes,
        },
        returned,
    ))
}
pub fn allowed_properties(registry: &WidgetFactoryRegistry, tag: &str) -> Value {
    if tag == crate::resource_instance::RESOURCE_INSTANCE_TAG {
        return json!({"role":tag,"schema":"cell.ui.author-properties.v1","supported":true,"author_fields":[{"field":"name","wire_type":"Text","operation":"ui.property_set"},{"field":"visible","wire_type":"Bool","operation":"ui.property_set"}],"attributes":[],"source_readonly":true,"constructor_operation":"ui.constructor_property_set","source_operation":"ui.resource_instance_rebind","slot_content_operation":"ui.slot_content_attach","reserved_arbitrary_style":"Unsupported"});
    }
    if registry.descriptor_ref(tag).is_none() {
        return json!({"role":tag,"supported":false});
    }
    let mut fields = std::collections::BTreeMap::new();
    visit_allowed_fields(registry, tag, |key, style| {
        fields.insert(key.to_owned(), contract(tag, key, style));
    });
    let result = json!({"role":tag,"schema":"cell.ui.author-properties.v1","supported":true,"author_fields":[{"field":"name","wire_type":"Text"},{"field":"text","wire_type":"Text"},{"field":"visible","wire_type":"Bool"}],"attributes":fields.into_values().collect::<Vec<_>>(),"layout":{"operation":"ui.layout_set","field":"ui.slot","wire_type":"Object","discovery":"ui.slot + typed Slot contracts; x/y/width/height/margin are not arbitrary attributes"},"reserved":{"attribute.style":"Unsupported: use discovered attribute.<key> for individual styles; arbitrary inline CSS is not an author property","attribute.id":"Use typed name; persistent node identity is immutable","stylesheet":"Use ui.stylesheet_set on the current root for local CSS; ui.stylesheet is a read-only source projection"}});
    #[cfg(feature = "math-formula")]
    let result = {
        let mut result = result;
        if tag == "MathFormula" {
            result["author_fields"][1]["content_type"] = json!("latex_math_subset");
            result["author_fields"][1]["max_utf8_bytes"] =
                json!(eui::formula::FormulaLimits::default().max_source_bytes);
            result["author_fields"][1]["operation"] = json!("ui.property_set");
            result["author_fields"][1]["validation"] =
                json!("shared bounded formula parser; invalid author candidates are rejected");
        }
        result
    };
    result
}

#[cfg(test)]
mod switch_property_tests {
    use super::*;

    #[test]
    fn switch_discovery_matches_bounded_configuration_and_keeps_geometry_private() {
        let properties = allowed_properties(&WidgetFactoryRegistry::new(), "Switch");
        let fields = properties["attributes"].as_array().unwrap();
        let field = |key: &str| {
            fields
                .iter()
                .find(|field| field["field"] == format!("attribute.{key}"))
                .unwrap()
        };
        assert_eq!(
            field("size")["allowed"],
            json!(["medium", "default", "small"])
        );
        for key in ["loading", "read-only", "checked", "disabled"] {
            assert_eq!(field(key)["literal_type"], "Boolean");
        }
        for key in ["checked-text", "unchecked-text", "semantics-label"] {
            assert_eq!(field(key)["max_utf8_bytes"], 1024);
            assert_eq!(field(key)["token_allowed"], false);
            assert_eq!(
                field(key)["syntax"],
                "raw UTF-8 author text; whitespace and token(...) text are preserved; stylesheet CSS follows CSS syntax"
            );
            assert_eq!(
                field(key)["validation"],
                "registered Switch literal text; values exceeding 1024 UTF-8 bytes reject the whole candidate"
            );
        }
        assert_eq!(field("checked-icon")["literal_type"], "IconRef");
        assert_eq!(field("disabled-opacity")["maximum"], 1);
        assert_eq!(field("on-color")["literal_type"], "Color");
        assert_eq!(field("on-color")["token_allowed"], true);
        for key in ["size", "on-color"] {
            assert_eq!(field(key)["batch_operation"], "ui.properties_set");
        }
        for key in ["width", "height", "bind", "on-click"] {
            assert!(
                !fields
                    .iter()
                    .any(|field| field["field"] == format!("attribute.{key}"))
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "time-picker")]
    #[test]
    fn time_picker_catalog_matches_runtime_and_has_no_fictitious_bounds() {
        let registry = WidgetFactoryRegistry::new();
        let properties = allowed_properties(&registry, "TimePicker");
        let fields = properties["attributes"].as_array().unwrap();
        for (key, kind) in [
            ("size", "Enum"),
            ("variant", "Enum"),
            ("status", "Enum"),
            ("placement", "Enum"),
            ("need-confirm", "Boolean"),
            ("input-read-only", "Boolean"),
            ("change-on-scroll", "Boolean"),
            ("hour-step", "Integer"),
            ("disabled-hours", "IntegerList"),
            ("prefix-icon", "IconRef"),
        ] {
            let field = fields
                .iter()
                .find(|field| field["field"] == format!("attribute.{key}"))
                .unwrap();
            assert_eq!(field["literal_type"], kind);
        }
        for key in ["min", "max", "width", "height", "bind"] {
            assert!(
                !fields
                    .iter()
                    .any(|field| field["field"] == format!("attribute.{key}")),
                "{key}"
            );
        }
    }

    #[test]
    fn text_input_catalog_matches_the_registered_author_contract() {
        let registry = WidgetFactoryRegistry::new();
        let properties = allowed_properties(&registry, "TextInput");
        let attrs = properties["attributes"].as_array().unwrap();
        for (key, kind) in [
            ("size", "Enum"),
            ("variant", "Enum"),
            ("status", "Enum"),
            ("count-mode", "Enum"),
            ("show-count", "Boolean"),
            ("allow-clear", "Boolean"),
            ("password-reveal", "Boolean"),
            ("max-length", "NonnegativeInteger"),
            ("count-max", "NonnegativeInteger"),
            ("prefix-icon", "IconRef"),
        ] {
            let entry = attrs
                .iter()
                .find(|entry| entry["field"] == format!("attribute.{key}"))
                .unwrap_or_else(|| panic!("missing {key}"));
            assert_eq!(entry["literal_type"], kind, "{key}");
        }
    }

    #[test]
    fn catalog_exposes_real_label_font_color_and_container_spacing_without_reserved_style() {
        let r = WidgetFactoryRegistry::new();
        let label = allowed_properties(&r, "Label");
        let a = label["attributes"].as_array().unwrap();
        for key in [
            "attribute.font-size",
            "attribute.color",
            "attribute.background",
        ] {
            assert!(a.iter().any(|v| v["field"] == key));
        }
        assert!(
            a.iter()
                .find(|v| v["field"] == "attribute.font-size")
                .unwrap()["minimum_exclusive"]
                == 0
        );
        assert!(!a.iter().any(|v| matches!(
            v["field"].as_str(),
            Some("attribute.style" | "attribute.width" | "attribute.bind")
        )));
        let container = allowed_properties(&r, "VBox");
        assert!(
            container["attributes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["field"] == "attribute.spacing")
        );
    }
}

#[cfg(test)]
mod author_tests {
    use crate::layout_document::IntoStoredSlot;
    use crate::{
        UiProjectAdapter,
        layout_document::{LayoutDocument, UiLayoutNode},
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{ProjectDomainAdapter, ProjectErrorCode};
    use cell_semantics::{SemanticActionRequest, SemanticValue};

    #[test]
    fn current_snapshot_exposes_all_author_capabilities_without_schema_gates() {
        fn assert_no_schema_gate(value: &SemanticValue) {
            match value {
                SemanticValue::Text(key) => assert!(
                    !matches!(key.as_str(), "minimum_schema" | "reset_minimum_schema"),
                    "current capability still publishes {key}"
                ),
                SemanticValue::List(values) => values.iter().for_each(assert_no_schema_gate),
                SemanticValue::Object(values) => {
                    for (key, value) in values {
                        assert!(!matches!(
                            key.as_str(),
                            "minimum_schema" | "reset_minimum_schema"
                        ));
                        assert_no_schema_gate(value);
                    }
                }
                _ => {}
            }
        }
        fn contains_text(value: &SemanticValue, text: &str) -> bool {
            match value {
                SemanticValue::Text(value) => value == text,
                SemanticValue::List(values) => {
                    values.iter().any(|value| contains_text(value, text))
                }
                SemanticValue::Object(values) => {
                    values.values().any(|value| contains_text(value, text))
                }
                _ => false,
            }
        }
        let adapter = UiProjectAdapter::new();
        let registry = eui::WidgetFactoryRegistry::default();
        let project = SystemIdGenerator.generate();
        let asset = SystemIdGenerator.generate();
        let mut bytes = adapter.create_layout_document(asset).unwrap();
        let root = adapter.decode_layout(&bytes).unwrap().root;
        for tag in crate::layout_document::author_widget_tags(&registry) {
            let action = SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: crate::project_adapter::widget_ref(asset, root),
                operation: "ui.widget_create".parse().unwrap(),
                expected_revision: Some(0),
                dry_run: false,
                arguments: [("ui.widget_kind".parse().unwrap(), SemanticValue::Text(tag))].into(),
            };
            bytes = adapter
                .apply_action(asset, &bytes, 0, &action)
                .unwrap()
                .bytes;
        }
        let mut document = adapter.decode_layout(&bytes).unwrap();
        let mut instance = UiLayoutNode::new(crate::resource_instance::RESOURCE_INSTANCE_TAG);
        instance.resource_instance = Some(crate::resource_instance::UiResourceInstance {
            instance: SystemIdGenerator.generate(),
            resource: cell_project::ProjectDomainAssetReference {
                asset: SystemIdGenerator.generate(),
                expected_kind: Some(db::AssetKind::Custom("ui".into())),
                pinned_revision: None,
            },
            properties: Default::default(),
        });
        document
            .add_node(
                root,
                document.nodes[&root].children.len(),
                instance,
                eui::OverlaySlot::default().into_stored(),
                &registry,
                crate::layout_document::LayoutBudget::default(),
            )
            .unwrap();
        let encoded = adapter.encode_layout(&document).unwrap();
        let snapshot = adapter
            .query_snapshot_with_project(project, asset, &encoded, 0)
            .unwrap();
        let capability: cell_semantics::SemanticName = "ui.allowed_properties".parse().unwrap();
        let mut covered_tags = std::collections::BTreeSet::new();
        for node in snapshot
            .nodes
            .iter()
            .filter(|node| node.properties.contains_key(&capability))
        {
            let property = &node.properties[&capability];
            assert!(!property.mutable);
            assert_no_schema_gate(&property.value);
            let SemanticValue::Text(tag) =
                &node.properties[&"ui.tag".parse::<cell_semantics::SemanticName>().unwrap()].value
            else {
                panic!("widget tag must remain discoverable");
            };
            if tag == "TextInput" {
                assert!(contains_text(&property.value, "attribute.read-only"));
                assert!(!contains_text(&property.value, "attribute.readonly"));
            }
            if tag == crate::resource_instance::RESOURCE_INSTANCE_TAG {
                for operation in [
                    "ui.constructor_property_set",
                    "ui.resource_instance_rebind",
                    "ui.slot_content_attach",
                ] {
                    assert!(
                        contains_text(&property.value, operation),
                        "missing current resource operation {operation}"
                    );
                }
            }
            covered_tags.insert(tag.clone());
        }
        for tag in crate::layout_document::author_widget_tags(&registry) {
            assert!(
                covered_tags.contains(&tag),
                "missing current capability for {tag}"
            );
        }
        assert!(covered_tags.contains(crate::resource_instance::RESOURCE_INSTANCE_TAG));
        assert_eq!(
            adapter.encode_layout(&document).unwrap(),
            encoded,
            "query changed author bytes"
        );
    }
    fn request(
        asset: db::AssetId,
        node: crate::UiNodeId,
        revision: u64,
        key: &str,
        value: SemanticValue,
    ) -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: crate::project_adapter::widget_ref(asset, node),
            operation: "ui.property_set".parse().unwrap(),
            expected_revision: Some(revision),
            dry_run: false,
            arguments: [
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text(key.into()),
                ),
                ("ui.property_value".parse().unwrap(), value),
            ]
            .into(),
        }
    }
    #[test]
    fn scroll_background_accepts_transparency_without_changing_content() {
        let a = UiProjectAdapter::new();
        let asset = SystemIdGenerator.generate();
        let mut root = UiLayoutNode::new("ScrollView");
        root.attributes.insert("padding".into(), "0".into());
        let child = UiLayoutNode::new("Button");
        let child_id = child.id;
        root.children.push(crate::layout_document::ChildLink {
            public_slot: None,
            child: child_id,
            slot: crate::layout_document::StoredSlot::Content {},
        });
        let mut doc = LayoutDocument::new("Transparent scroll", root);
        doc.nodes.insert(child_id, child.clone());
        let mut bytes = a.encode_layout(&doc).unwrap();
        for (revision, value) in ["#11182780", "none"].into_iter().enumerate() {
            let result = a
                .apply_action(
                    asset,
                    &bytes,
                    revision as u64,
                    &request(
                        asset,
                        doc.root,
                        revision as u64,
                        "attribute.background",
                        SemanticValue::Text(value.into()),
                    ),
                )
                .unwrap();
            bytes = result.bytes;
            let saved = a.decode_layout(&bytes).unwrap();
            assert_eq!(saved.nodes[&doc.root].attributes["background"], value);
            assert_eq!(saved.nodes[&doc.root].attributes["padding"], "0");
            assert_eq!(saved.nodes[&child_id], child);
            assert_eq!(a.encode_layout(&saved).unwrap(), bytes);
        }
        assert!(
            a.apply_action(
                asset,
                &bytes,
                2,
                &request(
                    asset,
                    doc.root,
                    2,
                    "attribute.background",
                    SemanticValue::Text("invalid-color".into())
                )
            )
            .is_err()
        );
    }

    #[test]
    fn discovered_styles_are_real_atomic_author_edits_and_reserved_inline_style_is_unsupported() {
        let a = UiProjectAdapter::new();
        let asset = SystemIdGenerator.generate();
        let doc = LayoutDocument::new("Discovered author styles", UiLayoutNode::new("Label"));
        let original = a.encode_layout(&doc).unwrap();
        let query = a
            .query_snapshot_with_project(
                db::ProjectManifest::new(
                    cell_id::IdGeneratorExt::generate::<db::ProjectId>(
                        &mut cell_id::SystemIdGenerator,
                    ),
                    "Current domain query",
                )
                .project_id,
                asset,
                &original,
                0,
            )
            .unwrap();
        let cap = &query
            .nodes
            .iter()
            .find(|n| n.reference == crate::project_adapter::widget_ref(asset, doc.root))
            .unwrap()
            .properties[&"ui.allowed_properties"
            .parse::<cell_semantics::SemanticName>()
            .unwrap()];
        assert!(!cap.mutable);
        let mut bytes = original.clone();
        let mut revision = 0;
        for (key, value) in [
            ("attribute.font-size", "18"),
            ("attribute.color", "#225588"),
            ("attribute.background", "#eeeeee"),
            ("attribute.padding", "8"),
        ] {
            let result = a
                .apply_action(
                    asset,
                    &bytes,
                    revision,
                    &request(
                        asset,
                        doc.root,
                        revision,
                        key,
                        SemanticValue::Text(value.into()),
                    ),
                )
                .unwrap();
            assert!(!result.diff.changes.is_empty());
            bytes = result.bytes;
            revision += 1;
        }
        let saved = a.decode_layout(&bytes).unwrap();
        assert_eq!(saved.nodes[&doc.root].attributes["font-size"], "18");
        assert_eq!(a.encode_layout(&saved).unwrap(), bytes);
        let reserved = a
            .apply_action(
                asset,
                &bytes,
                revision,
                &request(
                    asset,
                    doc.root,
                    revision,
                    "attribute.style",
                    SemanticValue::Text("font-size:1px".into()),
                ),
            )
            .unwrap_err();
        assert_eq!(reserved.code, ProjectErrorCode::Unsupported);
        assert_eq!(a.encode_layout(&saved).unwrap(), bytes);
        let bad = a.apply_action(
            asset,
            &bytes,
            revision,
            &request(
                asset,
                doc.root,
                revision,
                "attribute.font-size",
                SemanticValue::Text("0".into()),
            ),
        );
        assert!(bad.is_err());
        assert_eq!(a.encode_layout(&saved).unwrap(), bytes);
    }
}

#[cfg(test)]
mod meta_spec_tests {
    use super::*;
    use eui::WidgetPropertyMeta;

    fn spec<'a>(specs: &'a [AuthorPropertySpec], key: &str) -> &'a AuthorPropertySpec {
        specs
            .iter()
            .find(|spec| spec.key == key)
            .unwrap_or_else(|| panic!("missing spec {key}"))
    }

    #[test]
    fn specs_carry_derived_kind_and_bounds_with_legacy_literal_type() {
        let registry = WidgetFactoryRegistry::new();
        let label = allowed_property_specs(&registry, "Label");
        let font_size = spec(&label, "font-size");
        assert_eq!(font_size.kind, PropertyKind::Number);
        assert_eq!(
            (font_size.min, font_size.max, font_size.step),
            (Some(6.0), Some(256.0), Some(1.0))
        );
        assert_eq!(font_size.unit.as_deref(), Some("px"));
        // 旧 literal_type 折叠不变，细分类只出现在 kind。
        assert_eq!(font_size.literal_type, "Text");
        assert_eq!(spec(&label, "color").kind, PropertyKind::Color);
        assert_eq!(spec(&label, "color").literal_type, "Color");
        assert_eq!(spec(&label, "background").kind, PropertyKind::Color);

        let vbox = allowed_property_specs(&registry, "VBox");
        let spacing = spec(&vbox, "spacing");
        assert_eq!(spacing.kind, PropertyKind::Length);
        assert_eq!(spacing.min, Some(0.0));
        assert_eq!(spacing.unit.as_deref(), Some("px"));

        let button = allowed_property_specs(&registry, "Button");
        let enabled = spec(&button, "enabled");
        assert_eq!(enabled.kind, PropertyKind::Boolean);
        assert_eq!(enabled.choices, vec!["false", "true"]);
        assert_eq!(enabled.default, "true");
        // 无覆盖时旧 choices 表把 kind 提升为 Enum。
        let button_type = spec(&button, "type");
        assert_eq!(button_type.kind, PropertyKind::Enum);
        assert_eq!(button_type.literal_type, "Enum");
        assert!(!button_type.choices.is_empty());

        let switch = allowed_property_specs(&registry, "Switch");
        assert_eq!(spec(&switch, "size").kind, PropertyKind::Enum);
        assert_eq!(spec(&switch, "checked").kind, PropertyKind::Boolean);

        let progress = allowed_property_specs(&registry, "ProgressBar");
        assert_eq!(spec(&progress, "show-info").kind, PropertyKind::Boolean);
        assert_eq!(
            spec(&progress, "stroke-colors").kind,
            PropertyKind::ColorList
        );
        assert_eq!(spec(&progress, "stroke-colors").literal_type, "Text");
    }

    #[test]
    fn color_predicate_matches_derivation() {
        assert!(is_color_property("background"));
        assert!(is_color_property("border-color"));
        assert!(!is_color_property("color-gradient"));
        assert!(!is_color_property("stroke-colors"));
        assert!(!is_color_property("stroke-gradient"));
        assert!(!is_color_property("font-size"));
    }

    #[test]
    fn registered_meta_override_wins_over_legacy_tables() {
        let mut registry = WidgetFactoryRegistry::new();
        let mut descriptor = WidgetDescriptor::custom("MetaCard");
        descriptor.properties = vec!["mode".into(), "accent-color".into()];
        let mut mode = WidgetPropertyMeta::new("mode", PropertyKind::Enum);
        mode.choices = &[("a", "甲"), ("b", "乙")];
        mode.default = Some("b");
        mode.label = Some("模式");
        mode.category = Some("外观");
        mode.tooltip = Some("选择模式");
        mode.token_allowed = Some(false);
        mode.literal_text = true;
        mode.resettable = false;
        descriptor.property_meta = vec![mode];
        registry
            .register_descriptor(descriptor, |_, _| Ok(Box::new(eui::Label::new("x"))))
            .unwrap();
        let specs = allowed_property_specs(&registry, "MetaCard");
        let mode = spec(&specs, "mode");
        assert_eq!(mode.kind, PropertyKind::Enum);
        assert_eq!(mode.choices, vec!["a", "b"]);
        assert_eq!(mode.default, "b");
        assert_eq!(mode.label.as_deref(), Some("模式"));
        assert_eq!(mode.category.as_deref(), Some("外观"));
        assert_eq!(mode.tooltip.as_deref(), Some("选择模式"));
        assert!(!mode.token_allowed);
        assert!(mode.literal_text);
        assert!(!mode.resettable);
        // 未覆盖的属性仍按名推导。
        assert_eq!(spec(&specs, "accent-color").kind, PropertyKind::Color);
    }
}
