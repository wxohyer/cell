use super::*;

/// 分隔容器的根配置；与各面板尺寸和保留内容独立。
pub(super) struct SplitterParameters {
    orientation: SplitterOrientation,
    lazy: bool,
    disabled: bool,
    collapse_icons: SplitterCollapseIconMode,
    semantics_label: Option<String>,
}

impl SplitterParameters {
    /// 对未声明且此前也未被声明式接管的配置，沿用控件当前值并返回本轮声明位图。
    /// 只处理配置所有权，不重放选择、数值或内容身份。
    pub(super) fn inherit_undeclared(
        &mut self,
        splitter: &Splitter,
        style: &ResolvedStyle,
        previous_declared: u8,
    ) -> u8 {
        let mut declared = 0;
        for (index, name) in [
            "orientation",
            "lazy",
            "disabled",
            "collapse-icons",
            "semantics-label",
        ]
        .into_iter()
        .enumerate()
        {
            let bit = 1 << index;
            if style.get(name).is_some() {
                declared |= bit;
            } else if previous_declared & bit == 0 {
                match name {
                    "orientation" => self.orientation = splitter.orientation(),
                    "lazy" => self.lazy = splitter.is_lazy(),
                    "disabled" => self.disabled = !splitter.is_enabled(),
                    "collapse-icons" => self.collapse_icons = splitter.collapse_icon_mode(),
                    "semantics-label" => {
                        self.semantics_label = splitter.semantics_label().map(str::to_owned)
                    }
                    _ => unreachable!(),
                }
            }
        }
        declared
    }

    /// 把已解析的非值配置投影到已有控件；不重建内容，不执行作品命令。
    pub(super) fn apply(self, splitter: &mut Splitter) {
        splitter.set_orientation(self.orientation);
        splitter.set_lazy(self.lazy);
        splitter.set_enabled(!self.disabled);
        splitter.set_collapse_icon_mode(self.collapse_icons);
        splitter.set_semantics_label(self.semantics_label);
    }
}

/// 解析分隔方向、lazy、禁用与折叠图标配置；只生成参数，不构建内容面板。
pub(super) fn splitter_parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<SplitterParameters, DeclarativeError> {
    let orientation = match property(element, style, "orientation")
        .unwrap_or("horizontal")
        .trim()
    {
        "horizontal" => SplitterOrientation::Horizontal,
        "vertical" => SplitterOrientation::Vertical,
        _ => {
            return Err(build_error(
                element,
                "Splitter orientation must be horizontal or vertical",
            ));
        }
    };
    let collapse_icons = match property(element, style, "collapse-icons")
        .unwrap_or("auto")
        .trim()
    {
        "auto" => SplitterCollapseIconMode::Auto,
        "always" => SplitterCollapseIconMode::Always,
        "hidden" => SplitterCollapseIconMode::Hidden,
        _ => {
            return Err(build_error(
                element,
                "Splitter collapse-icons must be auto, always, or hidden",
            ));
        }
    };
    Ok(SplitterParameters {
        orientation,
        lazy: splitter_bool(property(element, style, "lazy"), element, "lazy", false)?,
        disabled: splitter_bool(
            property(element, style, "disabled"),
            element,
            "disabled",
            false,
        )?,
        collapse_icons,
        semantics_label: property(element, style, "semantics-label")
            .map(|text| {
                bounded_segmented_text(text, element, "Splitter semantics-label").map(str::to_owned)
            })
            .transpose()?,
    })
}

fn splitter_bool(
    value: Option<&str>,
    element: &UiElement,
    name: &str,
    default: bool,
) -> Result<bool, DeclarativeError> {
    match value.map(str::trim) {
        None => Ok(default),
        Some("false") => Ok(false),
        Some("true") => Ok(true),
        _ => Err(build_error(
            element,
            format!("{name} must be true or false"),
        )),
    }
}

/// 在面板数量预算内校验专用包装语法、尺寸和属性，完整成功后返回配置集合。
fn splitter_panel_configs(
    element: &UiElement,
) -> Result<Vec<SplitterPanelConfig>, DeclarativeError> {
    if element.children.len() > 64 {
        return Err(build_error(
            element,
            "Splitter accepts at most 64 SplitterPanel children",
        ));
    }
    if !element.text.trim().is_empty() {
        return Err(build_error(
            element,
            "Splitter content must use SplitterPanel children",
        ));
    }
    element
        .children
        .iter()
        .map(|panel| {
            if panel.tag != "SplitterPanel"
                || panel.children.len() != 1
                || !panel.text.trim().is_empty()
            {
                return Err(build_error(
                    panel,
                    "SplitterPanel must contain exactly one Widget child",
                ));
            }
            for field in panel.attributes.keys() {
                if !matches!(
                    field.as_str(),
                    "size" | "default-size" | "min" | "max" | "resizable" | "collapsible"
                ) {
                    return Err(build_error(
                        panel,
                        format!("unsupported SplitterPanel attribute '{field}'"),
                    ));
                }
            }
            if panel.attribute("size").is_some() && panel.attribute("default-size").is_some() {
                return Err(build_error(
                    panel,
                    "use only one of size or default-size; both are initial sizes",
                ));
            }
            let size = |name| -> Result<Option<SplitterSize>, DeclarativeError> {
                panel
                    .attribute(name)
                    .map(|value| {
                        bounded_segmented_text(value, panel, name)?;
                        SplitterSize::parse(value)
                            .map_err(|error| build_error(panel, format!("{name}: {error}")))
                    })
                    .transpose()
            };
            let config = SplitterPanelConfig {
                default_size: size("default-size")?.or(size("size")?),
                min: size("min")?.unwrap_or(SplitterSize::Pixels(0.)),
                max: size("max")?,
                resizable: splitter_bool(panel.attribute("resizable"), panel, "resizable", true)?,
                collapsible: splitter_bool(
                    panel.attribute("collapsible"),
                    panel,
                    "collapsible",
                    false,
                )?,
            };
            config
                .validate()
                .map_err(|error| build_error(panel, error.to_string()))?;
            Ok(config)
        })
        .collect()
}

/// 纯检查 Splitter 属性允许列表及面板数量、尺寸合同，未通过时不构建 Widget。
pub(super) fn validate_splitter_properties(element: &UiElement) -> Result<(), DeclarativeError> {
    for field in element.attributes.keys() {
        if !matches!(field.as_str(), "id" | "class" | "style")
            && !field.starts_with("slot-")
            && !styles::supported_fields("Splitter").contains(&field.as_str())
        {
            return Err(build_error(
                element,
                format!("unsupported Splitter attribute '{field}'"),
            ));
        }
    }
    splitter_parameters(element, &ResolvedStyle::default())?;
    splitter_panel_configs(element)?;
    Ok(())
}

/// 构建与原地主题更新共用的非值配置；换肤不重放当前选择或 Item 身份。
pub(super) struct SegmentedParameters {
    pub size: crate::SegmentedSize,
    orientation: crate::SegmentedOrientation,
    shape: crate::SegmentedShape,
    block: bool,
    disabled: bool,
    semantics_label: Option<String>,
}

impl SegmentedParameters {
    /// 对未声明且此前也未被声明式接管的配置，沿用控件当前值并返回本轮声明位图。
    /// 只处理配置所有权，不重放选择、数值或内容身份。
    pub(super) fn inherit_undeclared(
        &mut self,
        control: &SegmentedControl,
        style: &ResolvedStyle,
        previous_declared: u8,
    ) -> u8 {
        let mut declared = 0;
        for (index, name) in [
            "size",
            "orientation",
            "shape",
            "block",
            "disabled",
            "semantics-label",
        ]
        .into_iter()
        .enumerate()
        {
            let bit = 1 << index;
            if style.get(name).is_some() {
                declared |= bit;
            } else if previous_declared & bit == 0 {
                match name {
                    "size" => self.size = control.size(),
                    "orientation" => self.orientation = control.orientation(),
                    "shape" => self.shape = control.shape(),
                    "block" => self.block = control.is_block(),
                    "disabled" => self.disabled = !control.is_enabled(),
                    "semantics-label" => {
                        self.semantics_label = control.semantics_label().map(str::to_owned)
                    }
                    _ => unreachable!(),
                }
            }
        }
        declared
    }

    /// 把已解析的非值配置投影到已有控件；不重建内容，不执行作品命令。
    pub(super) fn apply(self, control: &mut SegmentedControl) {
        control.set_size(self.size);
        control.set_orientation(self.orientation);
        control.set_shape(self.shape);
        control.set_block(self.block);
        control.set_enabled(!self.disabled);
        control.set_semantics_label(self.semantics_label);
    }
}

/// 解析尺寸、方向、形状、block 和禁用等配置；选择与条目身份另行管理。
pub(super) fn segmented_parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<SegmentedParameters, DeclarativeError> {
    let size =
        crate::SegmentedSize::parse(property(element, style, "size").unwrap_or("medium").trim())
            .ok_or_else(|| {
                build_error(
                    element,
                    "SegmentedControl size must be small, medium, default, or large",
                )
            })?;
    let orientation = match property(element, style, "orientation")
        .unwrap_or("horizontal")
        .trim()
    {
        "horizontal" => crate::SegmentedOrientation::Horizontal,
        "vertical" => crate::SegmentedOrientation::Vertical,
        _ => {
            return Err(build_error(
                element,
                "SegmentedControl orientation must be horizontal or vertical",
            ));
        }
    };
    let shape = match property(element, style, "shape")
        .unwrap_or("default")
        .trim()
    {
        "default" => crate::SegmentedShape::Default,
        "round" => crate::SegmentedShape::Round,
        _ => {
            return Err(build_error(
                element,
                "SegmentedControl shape must be default or round",
            ));
        }
    };
    let boolean = |name| strict_segmented_bool(property(element, style, name), element, name);
    let semantics_label = property(element, style, "semantics-label")
        .map(|text| bounded_segmented_text(text, element, "semantics-label").map(str::to_owned))
        .transpose()?;
    Ok(SegmentedParameters {
        size,
        orientation,
        shape,
        block: boolean("block")?,
        disabled: boolean("disabled")?,
        semantics_label,
    })
}

fn strict_segmented_bool(
    value: Option<&str>,
    element: &UiElement,
    name: &str,
) -> Result<bool, DeclarativeError> {
    match value.map(str::trim) {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        _ => Err(build_error(
            element,
            format!("{name} must be true or false"),
        )),
    }
}

/// 检查外部条目文本的字节预算，保留原文本供后续语义解析。
fn bounded_segmented_text<'a>(
    text: &'a str,
    element: &UiElement,
    name: &str,
) -> Result<&'a str, DeclarativeError> {
    if text.len() > 1024 {
        return Err(build_error(
            element,
            format!("{name} exceeds 1024 UTF-8 bytes"),
        ));
    }
    Ok(text)
}

/// 分段选项的已校验声明数据，不包含实际 Widget 子树。
struct SegmentedItemParameters {
    label: String,
    enabled: bool,
    icon: Option<IconRef>,
    semantics_label: Option<String>,
    key: Option<String>,
}

/// 解析有界 Item 数据，校验条目 key、文字和图标；数据不会单独进入 Widget 索引。
fn segmented_items(element: &UiElement) -> Result<Vec<SegmentedItemParameters>, DeclarativeError> {
    if element.children.len() > 256 {
        return Err(build_error(
            element,
            "SegmentedControl accepts at most 256 Item children",
        ));
    }
    let mut keys = HashSet::new();
    element
        .children
        .iter()
        .map(|item| {
            if item.tag != "Item" || !item.children.is_empty() {
                return Err(build_error(
                    element,
                    "SegmentedControl only accepts leaf Item children",
                ));
            }
            reject_item_binding(item)?;
            let label = bounded_segmented_text(&element_text(item), item, "Item text")?.to_owned();
            let key = item
                .attribute("key")
                .map(|key| {
                    bounded_segmented_text(key, item, "Item key")?;
                    if key.is_empty() || !keys.insert(key) {
                        return Err(build_error(
                            item,
                            "Item key must be nonempty and unique within its SegmentedControl",
                        ));
                    }
                    Ok(key.to_owned())
                })
                .transpose()?;
            let icon = match item.attribute("icon-ref") {
                None | Some("" | "none") => None,
                Some(value) => parse_icon_reference(value, item, "icon-ref")?,
            };
            let semantics_label = item
                .attribute("semantics-label")
                .map(|text| {
                    bounded_segmented_text(text, item, "Item semantics-label").map(str::to_owned)
                })
                .transpose()?;
            let enabled =
                !strict_segmented_bool(item.attribute("disabled"), item, "Item disabled")?;
            Ok(SegmentedItemParameters {
                label,
                enabled,
                icon,
                semantics_label,
                key,
            })
        })
        .collect()
}

/// 解析初始选择并要求指向已有项，避免静默选中另一条目。
fn segmented_selected(
    element: &UiElement,
    item_count: usize,
) -> Result<Option<usize>, DeclarativeError> {
    let selected = usize_attribute(element, "selected")?;
    if selected.is_some_and(|index| index >= item_count) {
        return Err(build_error(
            element,
            "SegmentedControl selected index is out of range",
        ));
    }
    Ok(selected)
}

/// 纯校验分段配置和 Item 数据的预算、key 与选择合法性，不创建运行控件。
pub(super) fn validate_segmented_properties(element: &UiElement) -> Result<(), DeclarativeError> {
    segmented_parameters(element, &ResolvedStyle::default())?;
    let items = segmented_items(element)?;
    segmented_selected(element, items.len())?;
    Ok(())
}

/// 真实构建与无字体作者校验共用的开关参数解析结果。
pub(super) struct SwitchParameters {
    pub size: crate::SwitchSize,
    loading: bool,
    read_only: bool,
    checked_text: String,
    unchecked_text: String,
    checked_icon: Option<IconRef>,
    unchecked_icon: Option<IconRef>,
    semantics_label: Option<String>,
}

impl SwitchParameters {
    /// 换肤不重置宿主未在文档中声明的运行配置；删除原有声明时，只恢复对应字段的默认值。
    pub(super) fn inherit_undeclared(
        &mut self,
        control: &Switch,
        style: &ResolvedStyle,
        previous_declared: u16,
    ) -> u16 {
        let mut declared = 0;
        for (index, name) in [
            "size",
            "loading",
            "read-only",
            "checked-text",
            "unchecked-text",
            "checked-icon",
            "unchecked-icon",
            "semantics-label",
        ]
        .into_iter()
        .enumerate()
        {
            let bit = 1 << index;
            if style.get(name).is_some() {
                declared |= bit;
            } else if previous_declared & bit == 0 {
                match name {
                    "size" => self.size = control.size(),
                    "loading" => self.loading = control.is_loading(),
                    "read-only" => self.read_only = control.is_read_only(),
                    "checked-text" => self.checked_text = control.checked_text().into(),
                    "unchecked-text" => self.unchecked_text = control.unchecked_text().into(),
                    "checked-icon" => self.checked_icon = control.checked_icon().cloned(),
                    "unchecked-icon" => self.unchecked_icon = control.unchecked_icon().cloned(),
                    "semantics-label" => {
                        self.semantics_label = control.semantics_label().map(str::to_owned)
                    }
                    _ => unreachable!(),
                }
            }
        }
        declared
    }

    /// 把已解析的非值配置投影到已有控件；不重建内容，不执行作品命令。
    pub(super) fn apply(self, control: &mut Switch) {
        control.set_size(self.size);
        control.set_loading(self.loading);
        control.set_read_only(self.read_only);
        control.set_checked_text(self.checked_text);
        control.set_unchecked_text(self.unchecked_text);
        control.set_checked_icon(self.checked_icon);
        control.set_unchecked_icon(self.unchecked_icon);
        control.set_semantics_label(self.semantics_label);
    }
}

/// 解析尺寸、两态文字／图标、加载和只读配置，保留布尔值单独投影路径。
pub(super) fn switch_parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<SwitchParameters, DeclarativeError> {
    let size = crate::SwitchSize::parse(property(element, style, "size").unwrap_or("medium"))
        .ok_or_else(|| build_error(element, "Switch size must be medium, default, or small"))?;
    let text = |name| {
        let value = property(element, style, name).unwrap_or("");
        if value.len() > 1024 {
            return Err(build_error(
                element,
                format!("{name} exceeds 1024 UTF-8 bytes"),
            ));
        }
        Ok(value.to_owned())
    };
    let icon = |name| match property(element, style, name) {
        None | Some("none" | "") => Ok(None),
        Some(value) => parse_icon_reference(value, element, name),
    };
    let boolean = |name| {
        property(element, style, name)
            .map(|value| match value {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(build_error(
                    element,
                    format!("{name} must be true or false"),
                )),
            })
            .transpose()
            .map(|value| value.unwrap_or(false))
    };
    Ok(SwitchParameters {
        size,
        loading: boolean("loading")?,
        read_only: boolean("read-only")?,
        checked_text: text("checked-text")?,
        unchecked_text: text("unchecked-text")?,
        checked_icon: icon("checked-icon")?,
        unchecked_icon: icon("unchecked-icon")?,
        semantics_label: property(element, style, "semantics-label")
            .map(|_| text("semantics-label"))
            .transpose()?,
    })
}

/// 复用开关配置解析检查作者属性，避免作者校验与运行工厂出现不同语法。
pub(super) fn validate_switch_properties(element: &UiElement) -> Result<(), DeclarativeError> {
    switch_parameters(element, &ResolvedStyle::default())?;
    bool_property(element, &ResolvedStyle::default(), "checked")?;
    bool_attribute(element, "disabled")?;
    Ok(())
}

/// 解析可选长度限制，拒绝不符合预算的整数；未声明返回 None。
pub(super) fn text_input_limit(
    element: &UiElement,
    name: &str,
) -> Result<Option<usize>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(build_error(
                    element,
                    format!("{name} must be a nonnegative integer"),
                ));
            }
            value
                .parse::<u32>()
                .map(|value| value as usize)
                .map_err(|_| build_error(element, format!("{name} must be within 0..=4294967295")))
        })
        .transpose()
}

fn text_input_status(element: &UiElement) -> Result<crate::TextInputStatus, DeclarativeError> {
    match element.attribute("status").unwrap_or("none") {
        "none" => Ok(crate::TextInputStatus::None),
        "error" => Ok(crate::TextInputStatus::Error),
        "warning" => Ok(crate::TextInputStatus::Warning),
        _ => Err(build_error(
            element,
            "TextInput status must be none, error, or warning",
        )),
    }
}

fn text_input_count_mode(
    element: &UiElement,
) -> Result<crate::TextInputCountMode, DeclarativeError> {
    match element.attribute("count-mode").unwrap_or("utf16") {
        "utf16" => Ok(crate::TextInputCountMode::Utf16),
        "graphemes" => Ok(crate::TextInputCountMode::Graphemes),
        _ => Err(build_error(
            element,
            "TextInput count-mode must be utf16 or graphemes",
        )),
    }
}

/// 只接受明确 true／false 字面值；缺省保留 None，非法内容不得被当作 false。
fn text_input_bool(element: &UiElement, name: &str) -> Result<Option<bool>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| match value {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(build_error(
                element,
                format!("{name} must be true or false"),
            )),
        })
        .transpose()
}

/// 纯校验文本输入功能参数、计数与长度配置，不测量字体或生成编辑器。
pub(super) fn validate_text_input_properties(element: &UiElement) -> Result<(), DeclarativeError> {
    for name in [
        "multiline",
        "disabled",
        "read-only",
        "password",
        "submit-on-blur",
        "allow-clear",
        "show-count",
        "password-reveal",
        "password-visible",
    ] {
        text_input_bool(element, name)?;
    }
    for name in ["max-length", "count-max"] {
        text_input_limit(element, name)?;
    }
    for name in ["prefix-icon", "suffix-icon"] {
        if let Some(value) = element.attribute(name) {
            parse_icon_reference(value, element, name)?;
        }
    }
    text_input_status(element)?;
    text_input_count_mode(element)?;
    Ok(())
}

/// 运行与作者校验共用解析器；禁用列表采用有界的逗号分隔整数。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_disabled_values(
    element: &UiElement,
    name: &str,
    limit: u8,
) -> Result<Vec<u8>, DeclarativeError> {
    let Some(value) = element.attribute(name) else {
        return Ok(Vec::new());
    };
    if value.is_empty() {
        return Ok(Vec::new());
    }
    if value.len() > 256 {
        return Err(build_error(element, format!("{name} exceeds 256 bytes")));
    }
    let values = value
        .split(',')
        .map(|part| {
            let part = part.trim();
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(build_error(
                    element,
                    format!("{name} must be comma-separated unsigned integers"),
                ));
            }
            part.parse::<u8>()
                .map_err(|_| build_error(element, format!("invalid {name} entry")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    TimePicker::validate_disabled_values(&values, limit)
        .map_err(|error| build_error(element, error))?;
    Ok(values)
}
/// 将声明状态解析为有限状态枚举；未知文本报错而不回退默认状态。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_status(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<crate::TextInputStatus, DeclarativeError> {
    match property(element, style, "status").unwrap_or("none") {
        "none" => Ok(crate::TextInputStatus::None),
        "error" => Ok(crate::TextInputStatus::Error),
        "warning" => Ok(crate::TextInputStatus::Warning),
        _ => Err(build_error(
            element,
            "TimePicker status must be none, error, or warning",
        )),
    }
}
/// 解析时间弹层放置方向，非法名称返回带源元素信息的错误。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_placement(
    element: &UiElement,
) -> Result<crate::TimePickerPlacement, DeclarativeError> {
    use crate::TimePickerPlacement::*;
    match element.attribute("placement").unwrap_or("bottom-left") {
        "bottom-left" => Ok(BottomLeft),
        "bottom-right" => Ok(BottomRight),
        "top-left" => Ok(TopLeft),
        "top-right" => Ok(TopRight),
        _ => Err(build_error(
            element,
            "TimePicker placement must be bottom-left, bottom-right, top-left, or top-right",
        )),
    }
}
/// 解析候选列步长并检查支持范围，避免生成非法或无进展的时间列。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_step(
    element: &UiElement,
    name: &str,
    max: u8,
) -> Result<Option<u8>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(build_error(
                    element,
                    format!("{name} must be an unsigned integer"),
                ));
            }
            value
                .parse::<u8>()
                .ok()
                .filter(|v| (1..=max).contains(v))
                .ok_or_else(|| build_error(element, format!("{name} must be between 1 and {max}")))
        })
        .transpose()
}
/// 在声明格式下解析初始时间；空值保留 None，非法文本拒绝构建。
#[cfg(feature = "time-picker")]
pub(super) fn time_picker_value(
    element: &UiElement,
) -> Result<Option<TimeValue>, DeclarativeError> {
    let Some(value) = element.attribute("value") else {
        return Ok(None);
    };
    if value.is_empty() {
        return Ok(None);
    }
    let default_format = if text_input_bool(element, "use-12-hours")?.unwrap_or(false) {
        "h:mm:ss a"
    } else {
        "HH:mm:ss"
    };
    let format = element.attribute("format").unwrap_or(default_format);
    TimePicker::parse_value_with_format(value, format, TimeValue::MIDNIGHT)
        .map(Some)
        .ok_or_else(|| build_error(element, format!("invalid TimePicker value '{value}'")))
}
/// 纯校验时间格式、步长、禁用规则及功能参数，不创建内部 TextInput 或运行字体。
#[cfg(feature = "time-picker")]
pub(super) fn validate_time_picker_properties(element: &UiElement) -> Result<(), DeclarativeError> {
    for name in ["min", "max"] {
        if element.attribute(name).is_some() {
            return Err(build_error(
                element,
                format!("TimePicker {name} was never enforced; use disabled-hours/minutes/seconds"),
            ));
        }
    }
    time_picker_value(element)?;
    if let Some(format) = element.attribute("format") {
        TimePicker::validate_format(format).map_err(|error| build_error(element, error))?;
    }
    for name in [
        "use-12-hours",
        "allow-clear",
        "show-now",
        "need-confirm",
        "open",
        "disabled",
        "input-read-only",
        "change-on-scroll",
        "hide-disabled-options",
    ] {
        text_input_bool(element, name)?;
    }
    for (name, max) in [("hour-step", 24), ("minute-step", 60), ("second-step", 60)] {
        time_picker_step(element, name, max)?;
    }
    for (name, limit) in [
        ("disabled-hours", 24),
        ("disabled-minutes", 60),
        ("disabled-seconds", 60),
    ] {
        time_picker_disabled_values(element, name, limit)?;
    }
    for name in ["prefix-icon", "suffix-icon"] {
        if let Some(value) = element.attribute(name) {
            parse_icon_reference(value, element, name)?;
        }
    }
    time_picker_placement(element)?;
    Ok(())
}

/// 分组预设只保存数据，不嵌入可执行 UI。
#[cfg(feature = "color-picker")]
fn color_picker_preset_color(
    element: &UiElement,
    value: &str,
) -> Result<Color32, DeclarativeError> {
    parse_color(value, element, "presets")?
        .ok_or_else(|| build_error(element, "ColorPicker presets must be concrete hex colors"))
}

/// 将有界 JSON 预设组解析为纯数据，校验分组与颜色预算，不创建色板控件。
#[cfg(feature = "color-picker")]
fn parse_color_picker_preset_groups(
    element: &UiElement,
    value: &str,
) -> Result<Vec<ColorPresetGroup>, DeclarativeError> {
    if value.len() > 16384 {
        return Err(build_error(
            element,
            "ColorPicker preset-groups exceed 16 KiB",
        ));
    }
    let entries: serde_json::Value = serde_json::from_str(value)
        .map_err(|_| build_error(element, "ColorPicker preset-groups must be a JSON array"))?;
    let entries = entries
        .as_array()
        .filter(|v| v.len() <= 16)
        .ok_or_else(|| {
            build_error(
                element,
                "ColorPicker preset-groups must contain at most 16 groups",
            )
        })?;
    let mut total_colors = 0usize;
    entries
        .iter()
        .map(|entry| {
            let group = entry.as_object().ok_or_else(|| {
                build_error(element, "ColorPicker preset group must be an object")
            })?;
            if group
                .keys()
                .any(|key| !matches!(key.as_str(), "label" | "colors" | "default-open"))
            {
                return Err(build_error(
                    element,
                    "ColorPicker preset group contains an unknown field",
                ));
            }
            let label = group
                .get("label")
                .and_then(serde_json::Value::as_str)
                .filter(|label| label.chars().count() <= 128)
                .ok_or_else(|| {
                    build_error(
                        element,
                        "ColorPicker preset group label must be a string of at most 128 characters",
                    )
                })?;
            let colors = group
                .get("colors")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| {
                    build_error(element, "ColorPicker preset group colors must be an array")
                })?;
            total_colors += colors.len();
            if total_colors > 256 {
                return Err(build_error(
                    element,
                    "ColorPicker preset groups exceed 256 total colors",
                ));
            }
            let colors = colors
                .iter()
                .map(|color| {
                    let text = color.as_str().ok_or_else(|| {
                        build_error(element, "ColorPicker preset colors must be strings")
                    })?;
                    color_picker_preset_color(element, text)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let default_open = match group.get("default-open") {
                None => true,
                Some(value) => value.as_bool().ok_or_else(|| {
                    build_error(element, "ColorPicker preset default-open must be boolean")
                })?,
            };
            let mut group = ColorPresetGroup::new(label, colors);
            group.default_open = default_open;
            Ok(group)
        })
        .collect()
}

impl Builder<'_> {
    /// 构建一个内容子树及可见性包装；隐藏／折叠状态不丢弃内容身份。
    pub(super) fn build_visibility(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        _style: &ResolvedStyle,
    ) -> Result<crate::Visibility, DeclarativeError> {
        let mut visibility = self.visibility_fields(element)?;
        visibility.set_child(self.build_element(only_child_in(element, children)?)?);
        Ok(visibility)
    }

    pub(super) fn visibility_fields(
        &self,
        element: &UiElement,
    ) -> Result<crate::Visibility, DeclarativeError> {
        let state = match element.attribute("state").unwrap_or("visible") {
            "visible" => crate::WidgetVisibility::Visible,
            "hidden" => crate::WidgetVisibility::Hidden,
            "collapsed" => crate::WidgetVisibility::Collapsed,
            _ => {
                return Err(build_error(
                    element,
                    "state must be visible, hidden or collapsed",
                ));
            }
        };
        Ok(crate::Visibility::new(state))
    }

    /// 先解析锚点 Slot，再构建并挂载子控件，登记父拥有的 Slot 主题来源。
    pub(super) fn build_anchor_panel(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<crate::AnchorPanel, DeclarativeError> {
        let mut panel = crate::AnchorPanel::new();
        if let Some(value) = property(element, style, "padding") {
            panel
                .set_padding(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        }
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let slot = layout_slots::parse_anchor_slot(&child)?;
            let widget = self.build_element(source_child)?;
            self.register_slot_style(
                source_child,
                panel.id(),
                widget.as_ref(),
                SlotParentKind::Anchor,
            )?;
            panel
                .add_child(widget, slot)
                .map_err(|error| build_error(&child, error.to_string()))?;
        }
        Ok(panel)
    }

    /// 构建局部叠放容器并校验子 Slot；此布局不注册全局浮层。
    pub(super) fn build_overlay_panel(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<crate::OverlayPanel, DeclarativeError> {
        let mut panel = crate::OverlayPanel::new();
        if let Some(value) = property(element, style, "padding") {
            panel
                .set_padding(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        }
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let slot = layout_slots::parse_overlay_slot(&child)?;
            let widget = self.build_element(source_child)?;
            self.register_slot_style(
                source_child,
                panel.id(),
                widget.as_ref(),
                SlotParentKind::Overlay,
            )?;
            panel
                .add_child(widget, slot)
                .map_err(|error| build_error(&child, error.to_string()))?;
        }
        Ok(panel)
    }

    /// 要求唯一 Content 和可选 GlobalOverlays；全局区域只接受 Overlay 布局参与者。
    pub(super) fn build_application_layer_host(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        _style: &ResolvedStyle,
    ) -> Result<ApplicationLayerHost, DeclarativeError> {
        let mut content = None;
        let mut global_overlays = None;
        for region in children {
            match region.tag.as_str() {
                "Content" if content.is_none() => content = Some(region),
                "GlobalOverlays" if global_overlays.is_none() => global_overlays = Some(region),
                "Content" | "GlobalOverlays" => {
                    return Err(build_error(
                        region,
                        format!("ApplicationLayerHost has duplicate {} region", region.tag),
                    ));
                }
                other => {
                    return Err(build_error(
                        region,
                        format!(
                            "ApplicationLayerHost child must be Content or GlobalOverlays, got '{other}'"
                        ),
                    ));
                }
            }
        }
        let content = content.ok_or_else(|| {
            build_error(element, "ApplicationLayerHost requires one Content region")
        })?;
        let mut host = ApplicationLayerHost::new(self.build_element(only_child(content)?)?);
        if let Some(overlays) = global_overlays {
            for child in &overlays.children {
                let overlay = self.build_element(child)?;
                if overlay.layout_participation() != LayoutParticipation::Overlay {
                    return Err(build_error(
                        child,
                        "GlobalOverlays children must use LayoutParticipation::Overlay",
                    ));
                }
                host.add_global_overlay(overlay)
                    .map_err(|error| build_error(child, error))?;
            }
        }
        Ok(host)
    }

    /// 构建垂直流容器及其子树，解析间距和可选滚动配置。
    pub(super) fn build_panel(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<Panel, DeclarativeError> {
        let mut panel = Panel::new();
        panel.set_padding(number(element, style, "padding")?.unwrap_or(12.0));
        panel.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        if has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_panel_style(element, style, panel.style_mut())?;
        }
        for child in children {
            panel.add_child(self.build_element(child)?);
        }
        Ok(panel)
    }

    /// 以唯一内容创建 CPU 网格缓存容器；不创建离屏 GPU 纹理。
    #[cfg(feature = "retainer")]
    pub(super) fn build_retainer(
        &mut self,
        element: &UiElement,
    ) -> Result<RetainerPanel, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut retainer = RetainerPanel::new(content);
        if let Some(clip) = bool_attribute(element, "clip-content")? {
            retainer.set_clip_content(clip);
        }
        Ok(retainer)
    }

    /// 将唯一内容放入滚动视口，解析滚动方向、padding 和背景。
    pub(super) fn build_scroll_view(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<ScrollView, DeclarativeError> {
        let content = self.build_element(only_child_in(element, children)?)?;
        let mut scroll = self.scroll_fields(element, style)?;
        scroll.set_content(content);
        Ok(scroll)
    }

    pub(super) fn scroll_fields(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ScrollView, DeclarativeError> {
        let mut scroll = ScrollView::new();
        scroll.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(8.0)));
        scroll.set_allow_horizontal_scroll(
            bool_property(element, style, "horizontal-scroll")?.unwrap_or(true),
        );
        scroll.set_allow_vertical_scroll(
            bool_property(element, style, "vertical-scroll")?.unwrap_or(true),
        );
        Ok(scroll)
    }

    /// 解析停靠区域与尺寸后构建内容，校验区域 Slot 并登记主题来源。
    pub(super) fn build_dock(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<DockPanel, DeclarativeError> {
        let mut dock = DockPanel::new();
        if has_any_property(
            element,
            style,
            &[
                "padding",
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "splitter-size",
                "splitter-highlight-size",
                "splitter-hit-extend",
                "splitter-color",
                "splitter-hover-color",
                "splitter-active-color",
            ],
        ) {
            styles::apply_dock_style(element, style, dock.style_mut())?;
        }

        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            dock.set_padding(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        }
        for region in children {
            let resolved_region = self.resolve_layout_attributes(region)?;
            if resolved_region
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                return Err(build_error(
                    region,
                    "Slot fields belong to the region's child widget, not the structural Dock region",
                ));
            }
            let dock_region = match region.tag.as_str() {
                "Top" => crate::DockRegion::Top,
                "Bottom" => crate::DockRegion::Bottom,
                "Left" => crate::DockRegion::Left,
                "Right" => crate::DockRegion::Right,
                "Center" => crate::DockRegion::Center,
                tag => {
                    return Err(build_error(
                        element,
                        format!("DockPanel child must be Top/Bottom/Left/Right/Center, got {tag}"),
                    ));
                }
            };
            let child = only_child(region)?;
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            let slot = if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                self.register_slot_style(child, dock.id(), widget.as_ref(), SlotParentKind::Dock)?;
                Some(layout_slots::parse_overlay_slot(&resolved)?)
            } else {
                None
            };
            if dock_region == crate::DockRegion::Center {
                if let Some(slot) = slot {
                    dock.set_center_widget_with_slot(widget, slot)
                        .map_err(|error| build_error(child, error.to_string()))?;
                } else {
                    dock.set_center_widget(widget);
                }
            } else {
                let item = build_dock_item(region, widget)?;
                if let Some(slot) = slot {
                    dock.set_item_with_slot(dock_region, item, slot)
                        .map_err(|error| build_error(child, error.to_string()))?;
                } else {
                    match dock_region {
                        crate::DockRegion::Top => {
                            dock.set_top(item);
                        }
                        crate::DockRegion::Bottom => {
                            dock.set_bottom(item);
                        }
                        crate::DockRegion::Left => {
                            dock.set_left(item);
                        }
                        crate::DockRegion::Right => {
                            dock.set_right(item);
                        }
                        crate::DockRegion::Center => unreachable!(),
                    }
                }
            }
        }
        Ok(dock)
    }

    /// 按垂直方向校验 LinearSlot 与主轴冲突，再挂载保留式子控件。
    pub(super) fn build_vbox(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<VBox, DeclarativeError> {
        let mut box_layout = VBox::new();
        if let Some(value) = property(element, style, "padding")
            && value.split_whitespace().count() == 4
        {
            box_layout
                .set_padding_insets(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        if property(element, style, "gap").is_some()
            && property(element, style, "spacing").is_some()
        {
            return Err(build_error(
                element,
                "gap and spacing cannot both be specified",
            ));
        }
        if let Some(gap) = number(element, style, "gap")? {
            box_layout
                .set_gap(gap)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        }
        if let Some(value) = property(element, style, "distribution") {
            let distribution = match value {
                "start" => crate::LinearDistribution::Start,
                "center" => crate::LinearDistribution::Center,
                "end" => crate::LinearDistribution::End,
                "space-between" => crate::LinearDistribution::SpaceBetween,
                _ => {
                    return Err(build_error(
                        element,
                        "distribution must be start, center, end or space-between",
                    ));
                }
            };
            box_layout.set_distribution(distribution);
        }
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let widget = self.build_element(source_child)?;
            if child
                .attributes
                .keys()
                .any(|name| name.starts_with("slot-"))
            {
                let slot = layout_slots::parse_linear_slot(&child)?;
                self.register_slot_style(
                    source_child,
                    box_layout.id(),
                    widget.as_ref(),
                    SlotParentKind::VerticalLinear,
                )?;
                box_layout
                    .add_child_with_slot(widget, slot)
                    .map_err(|error| build_error(&child, error.to_string()))?;
            } else {
                box_layout.add_child(widget);
            }
        }
        Ok(box_layout)
    }

    /// 按水平方向校验 LinearSlot 与主轴冲突，再挂载保留式子控件。
    pub(super) fn build_hbox(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<HBox, DeclarativeError> {
        let mut box_layout = HBox::new();
        if let Some(value) = property(element, style, "padding")
            && value.split_whitespace().count() == 4
        {
            box_layout
                .set_padding_insets(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        if property(element, style, "gap").is_some()
            && property(element, style, "spacing").is_some()
        {
            return Err(build_error(
                element,
                "gap and spacing cannot both be specified",
            ));
        }
        if let Some(gap) = number(element, style, "gap")? {
            box_layout
                .set_gap(gap)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        }
        if let Some(value) = property(element, style, "distribution") {
            let distribution = match value {
                "start" => crate::LinearDistribution::Start,
                "center" => crate::LinearDistribution::Center,
                "end" => crate::LinearDistribution::End,
                "space-between" => crate::LinearDistribution::SpaceBetween,
                _ => {
                    return Err(build_error(
                        element,
                        "distribution must be start, center, end or space-between",
                    ));
                }
            };
            box_layout.set_distribution(distribution);
        }
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let widget = self.build_element(source_child)?;
            if child
                .attributes
                .keys()
                .any(|name| name.starts_with("slot-"))
            {
                let slot = layout_slots::parse_linear_slot(&child)?;
                self.register_slot_style(
                    source_child,
                    box_layout.id(),
                    widget.as_ref(),
                    SlotParentKind::HorizontalLinear,
                )?;
                box_layout
                    .add_child_with_slot(widget, slot)
                    .map_err(|error| build_error(&child, error.to_string()))?;
            } else {
                box_layout.add_child(widget);
            }
        }
        Ok(box_layout)
    }

    /// 构建约束内换行容器，解析公共 ItemLayout 与间距，不将子节点变成浮层。
    pub(super) fn build_wrap_box(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<WrapBox, DeclarativeError> {
        let mut wrap = WrapBox::new();
        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            wrap.set_padding_insets(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            wrap.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        if let Some(gap) = layout_slots::container_gap(element, style)? {
            wrap.set_gap(gap)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            wrap.set_spacing(
                layout_slots::nonnegative_vector(element, style, "spacing")?
                    .unwrap_or(Vec2::splat(8.0)),
            );
        }
        for child in children {
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                let slot = layout_slots::parse_item_slot(&resolved)?;
                self.register_slot_style(child, wrap.id(), widget.as_ref(), SlotParentKind::Wrap)?;
                wrap.add_child_with_slot(widget, slot)
                    .map_err(|error| build_error(child, error.to_string()))?;
            } else {
                wrap.add_child(widget);
            }
        }
        Ok(wrap)
    }

    /// 解析网格单元与行列位置，按实际单元尺寸校验子 OverlaySlot。
    pub(super) fn build_grid(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<GridPanel, DeclarativeError> {
        let mut grid = GridPanel::new();
        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            grid.set_padding_insets(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            grid.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        let gap = layout_slots::container_gap(element, style)?;
        grid.set_spacing(
            gap.or(layout_slots::nonnegative_vector(element, style, "spacing")?)
                .unwrap_or(Vec2::splat(12.0)),
        );
        grid.set_cell_size(layout_slots::nonnegative_vector(
            element,
            style,
            "cell-size",
        )?)
        .map_err(|error| build_error(element, error.to_string()))?;
        for child in children {
            layout_slots::validate_grid_indices(child)?;
            let row = usize_attribute(child, "row")?.unwrap_or(0);
            let column = usize_attribute(child, "column")?.unwrap_or(0);
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                let slot = layout_slots::parse_overlay_slot(&resolved)?;
                layout_slots::validate_grid_slot_basis(&resolved, &slot, grid.cell_size())?;
                self.register_slot_style(child, grid.id(), widget.as_ref(), SlotParentKind::Grid)?;
                grid.add_child_box_with_slot(widget, row, column, slot)
                    .map_err(|error| build_error(child, error.to_string()))?;
            } else {
                grid.add_child_box(widget, row, column);
            }
        }
        Ok(grid)
    }

    /// 构建等分网格并校验列数、单元尺寸及子 Slot 的尺寸基准。
    pub(super) fn build_uniform_grid(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<UniformGridPanel, DeclarativeError> {
        let mut grid = UniformGridPanel::new();
        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            grid.set_padding_insets(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            grid.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        let gap = layout_slots::container_gap(element, style)?;
        grid.set_spacing(
            gap.or(layout_slots::nonnegative_vector(element, style, "spacing")?)
                .unwrap_or(Vec2::splat(12.0)),
        );
        grid.set_cell_size(layout_slots::nonnegative_vector(
            element,
            style,
            "cell-size",
        )?)
        .map_err(|error| build_error(element, error.to_string()))?;
        let columns = layout_slots::uniform_columns(element)?;
        for (index, child) in children.iter().enumerate() {
            layout_slots::validate_grid_indices(child)?;
            let row = usize_attribute(child, "row")?.unwrap_or(index / columns);
            let column = usize_attribute(child, "column")?.unwrap_or(index % columns);
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                let slot = layout_slots::parse_overlay_slot(&resolved)?;
                layout_slots::validate_grid_slot_basis(&resolved, &slot, grid.cell_size())?;
                self.register_slot_style(child, grid.id(), widget.as_ref(), SlotParentKind::Grid)?;
                grid.add_child_box_with_slot(widget, row, column, slot)
                    .map_err(|error| build_error(child, error.to_string()))?;
            } else {
                grid.add_child_box(widget, row, column);
            }
        }
        Ok(grid)
    }

    /// 创建显式尺寸约束包装器；允许无内容，有内容时通过统一上下文构建。
    pub(super) fn build_size_box(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<SizeBox, DeclarativeError> {
        let mut size_box = SizeBox::new();
        size_box.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(8.0)));
        size_box.set_width(number(element, style, "width")?);
        size_box.set_height(number(element, style, "height")?);
        size_box.set_min_width(number(element, style, "min-width")?);
        size_box.set_min_height(number(element, style, "min-height")?);
        size_box.set_max_width(number(element, style, "max-width")?);
        size_box.set_max_height(number(element, style, "max-height")?);
        if !children.is_empty() {
            size_box.set_child(self.build_element(only_child_in(element, children)?)?);
        }
        Ok(size_box)
    }

    /// 解析边距、装饰画刷与裁剪，包裹唯一内容；图片名称须已登记，错误不返回部分容器。
    pub(super) fn build_frame(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<FrameContainer, DeclarativeError> {
        let child = self.build_element(only_child_in(element, children)?)?;
        Ok(self.frame_fields(element, style)?(child))
    }

    /// Prepare every decoration field independently of the uniquely mounted
    /// content. Validation drops this constructor; the actual build supplies
    /// the real child. Neither path invents a placeholder.
    pub(super) fn frame_fields(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<impl FnOnce(WidgetRef) -> FrameContainer + use<>, DeclarativeError> {
        let role = property(element, style, "frame-role")
            .map(|value| parse_frame_role(value, element))
            .transpose()?;
        let baseline = role.map_or_else(Frame::none, |role| {
            Frame::from_role(role, &Theme::default())
        });
        let inner = margin(element, style, "padding")?;
        let outer = margin(element, style, "outer-margin")?;
        let fill = color(element, style, "background")?;
        let brush = if let Some(name) = property(element, style, "background-image") {
            let resource = self.factories.image_resource(name).ok_or_else(|| {
                build_error(
                    element,
                    format!("background-image '{name}' is not registered"),
                )
            })?;
            let mut slice = property(element, style, "nine-slice")
                .map(|value| parse_nine_slice(value, element, "nine-slice"))
                .transpose()?
                .unwrap_or_default();
            slice.fill_center = bool_property(element, style, "fill-center")?.unwrap_or(true);
            let tint = color(element, style, "image-tint")?
                .flatten()
                .unwrap_or(Color32::white());
            let sdf_range = number(element, style, "sdf-range")?
                .or(resource.sdf_distance_range)
                .filter(|range| range.is_finite() && *range > 0.0);
            if let Some(distance_range) = sdf_range {
                let fill = color(element, style, "sdf-fill")?.flatten().unwrap_or(tint);
                let stroke_color = color(element, style, "sdf-stroke-color")?.flatten();
                let stroke_width = number(element, style, "sdf-stroke-width")?.unwrap_or(0.0);
                let glow_color = color(element, style, "sdf-glow-color")?.flatten();
                let glow_width = number(element, style, "sdf-glow-width")?.unwrap_or(0.0);
                Some(FrameBrush::SdfNineSlice(SdfBrush {
                    image: resource.handle,
                    slice,
                    distance_range,
                    fill,
                    stroke: stroke_color
                        .filter(|_| stroke_width > 0.0)
                        .map(|color| Stroke::new(stroke_width, color)),
                    glow: glow_color
                        .filter(|_| glow_width > 0.0)
                        .map(|color| SdfGlow {
                            color,
                            width: glow_width,
                        }),
                }))
            } else {
                Some(FrameBrush::NineSlice(NineSliceBrush {
                    image: resource.handle,
                    slice,
                    tint,
                }))
            }
        } else {
            None
        };
        let border_color = color(element, style, "border-color")?;
        let border_width = number(element, style, "border-width")?;
        let stroke = if border_color.is_some() || border_width.is_some() {
            let current = baseline.stroke();
            let resolved_color = match border_color {
                Some(color) => color,
                None => current.map(|stroke| stroke.color),
            };
            Some(resolved_color.map(|color| {
                Stroke::new(
                    border_width
                        .or_else(|| current.map(|stroke| stroke.width))
                        .unwrap_or(1.0),
                    color,
                )
            }))
        } else {
            None
        };
        let rounding = number(element, style, "corner-radius")?.map(CornerRadii::same);
        let shadow = if has_any_property(
            element,
            style,
            &[
                "shadow-color",
                "shadow-offset",
                "shadow-blur",
                "shadow-spread",
            ],
        ) {
            let current = baseline.shadow();
            let offset =
                optional_vector(element, style, "shadow-offset")?.unwrap_or(current.offset);
            let color = color(element, style, "shadow-color")?
                .unwrap_or(Some(current.color))
                .unwrap_or(Color32::transparent());
            Some(Shadow {
                offset,
                blur: number(element, style, "shadow-blur")?.unwrap_or(current.blur),
                spread: number(element, style, "shadow-spread")?.unwrap_or(current.spread),
                color,
            })
        } else {
            None
        };
        let clip = bool_property(element, style, "clip-content")?.unwrap_or(false);
        Ok(move |child| {
            let mut container = match role {
                Some(role) => FrameContainer::themed(role, child),
                None => FrameContainer::new(Frame::none(), child),
            };
            if let Some(value) = inner {
                container.set_inner_margin(value);
            }
            if let Some(value) = outer {
                container.set_outer_margin(value);
            }
            if let Some(value) = fill {
                container.set_fill(value);
            }
            if let Some(value) = brush {
                container.set_brush(value);
            }
            if let Some(value) = stroke {
                container.set_stroke(value);
            }
            if let Some(value) = rounding {
                container.set_rounding(value);
            }
            if let Some(value) = shadow {
                container.set_shadow(value);
            }
            if clip {
                container.set_clip(FrameClip::FillRect);
            }
            container
        })
    }

    /// 创建局部画布并挂载可选单子树；不要求内容具备特定 XML id。
    pub(super) fn build_canvas(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<Canvas, DeclarativeError> {
        let mut canvas = if children.is_empty() {
            Canvas::new()
        } else {
            Canvas::with_content(self.build_element(only_child_in(element, children)?)?)
        };
        canvas.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        if let Some(size) = optional_vector(element, style, "content-size")? {
            canvas.set_content_size(size);
        }
        if let Some(origin) = optional_vector(element, style, "view-origin")? {
            canvas.set_view_origin(origin);
        }
        if let Some(zoom) = number(element, style, "zoom")? {
            canvas.set_view_zoom(zoom);
        }
        let min_zoom = number(element, style, "min-zoom")?.unwrap_or(0.25);
        let max_zoom = number(element, style, "max-zoom")?.unwrap_or(4.0);
        canvas.set_zoom_limits(min_zoom, max_zoom);
        Ok(canvas)
    }

    /// 按类型、尺寸、图标及状态构建按钮；只配置初态，不触发 Activated。
    pub(super) fn build_button(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Button, DeclarativeError> {
        let visual_properties = [
            "font-weight",
            "type",
            "background",
            "color",
            "border-color",
            "hover-background",
            "hover-color",
            "focus-background",
            "pressed-background",
            "padding",
            "width",
            "height",
            "font-size",
            "corner-radius",
            "border-width",
        ];
        let mut button = if has_any_property(element, style, &visual_properties) {
            let kind = styles::button_kind(element, style)?;
            let mut target = ButtonStyle::from_theme_kind(&Theme::default(), kind);
            styles::apply_author_button_style(element, style, &mut target)?;
            Button::new(element_text(element)).with_style(target)
        } else {
            Button::new(element_text(element))
        };
        if let Some(value) = property(element, style, "icon-ref") {
            button.set_icon_ref(parse_icon_reference(value, element, "icon-ref")?);
        }
        if let Some(value) = property(element, style, "size") {
            button.set_size(match value {
                "small" => crate::widgets::ButtonSize::Small,
                "medium" | "middle" => crate::widgets::ButtonSize::Medium,
                "large" => crate::widgets::ButtonSize::Large,
                _ => {
                    return Err(build_error(
                        element,
                        "Button size supports small, medium/middle or large",
                    ));
                }
            });
        }
        // 作者显式几何优先于尺寸预设。
        if property(element, style, "size").is_some() {
            styles::apply_author_button_style(element, style, button.style_mut())?;
        }
        if let Some(value) = property(element, style, "shape") {
            button.set_shape(match value {
                "default" => crate::widgets::ButtonShape::Default,
                "circle" => crate::widgets::ButtonShape::Circle,
                "round" => crate::widgets::ButtonShape::Round,
                _ => {
                    return Err(build_error(
                        element,
                        "Button shape supports default, circle or round",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "icon-placement") {
            button.set_icon_placement(match value {
                "start" => crate::widgets::ButtonIconPlacement::Start,
                "end" => crate::widgets::ButtonIconPlacement::End,
                _ => {
                    return Err(build_error(
                        element,
                        "Button icon-placement supports start or end",
                    ));
                }
            });
        }
        button.set_danger(bool_property(element, style, "danger")?.unwrap_or(false));
        button.set_ghost(bool_property(element, style, "ghost")?.unwrap_or(false));
        button.set_block(bool_property(element, style, "block")?.unwrap_or(false));
        button.set_loading(bool_property(element, style, "loading")?.unwrap_or(false));
        if let Some(value) = property(element, style, "semantics-label") {
            button.set_semantics_label(Some(value.to_string()));
        }
        button.set_enabled(
            bool_property(element, style, "enabled")?.unwrap_or(true)
                && !bool_property(element, style, "disabled")?.unwrap_or(false),
        );
        Ok(button)
    }

    /// 解析文字、checked 和独立半选视觉，创建单个布尔选择控件。
    pub(super) fn build_checkbox(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Checkbox, DeclarativeError> {
        let mut control = Checkbox::new(element_text(element));
        control.set_checked(bool_property(element, style, "checked")?.unwrap_or(false));
        control.set_indeterminate(bool_property(element, style, "indeterminate")?.unwrap_or(false));
        control.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "spacing",
                "font-size",
                "color",
                "box-size",
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "checked-background",
                "checked-hover-background",
                "check-color",
                "indeterminate-color",
                "disabled-background",
                "disabled-border-color",
                "disabled-color",
                "focus-ring-color",
                "focus-ring-width",
                "focus-ring-offset",
                "check-stroke-width",
            ],
        ) {
            styles::apply_checkbox_style(element, style, control.style_mut())?;
        }
        Ok(control)
    }

    /// 创建一个单选项及其初始选择；不在工厂内建立领域互斥组。
    pub(super) fn build_radio_button(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<RadioButton, DeclarativeError> {
        let mut control = RadioButton::new(element_text(element));
        control.set_selected(bool_property(element, style, "checked")?.unwrap_or(false));
        control.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "spacing",
                "font-size",
                "color",
                "checked-background",
                "checked-hover-background",
                "dot-color",
                "focus-ring-color",
                "focus-ring-width",
                "focus-ring-offset",
            ],
        ) {
            styles::apply_radio_button_style(element, style, control.style_mut())?;
        }
        Ok(control)
    }

    /// 创建有界的配置式单选组；选项 key 是绑定值，未提供 value 时保持未选择。
    pub(super) fn build_radio_group(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<RadioGroup, DeclarativeError> {
        let mut options = Vec::new();
        if element.children.len() > RadioGroup::MAX_OPTIONS {
            return Err(build_error(
                element,
                "RadioGroup accepts at most 256 Item children",
            ));
        }
        let mut keys = HashSet::new();
        for item in &element.children {
            if item.tag != "Item" || !item.children.is_empty() {
                return Err(build_error(
                    item,
                    "RadioGroup only accepts leaf Item children",
                ));
            }
            reject_item_binding(item)?;
            let key = item
                .attribute("key")
                .ok_or_else(|| build_error(item, "RadioGroup Item requires key"))?;
            if key.is_empty() || !keys.insert(key) {
                return Err(build_error(
                    item,
                    "RadioGroup Item key must be nonempty and unique",
                ));
            }
            bounded_segmented_text(key, item, "Item key")?;
            let label = element_text(item);
            bounded_segmented_text(&label, item, "Item text")?;
            options.push(
                crate::RadioOption::new(key, label).with_enabled(!strict_segmented_bool(
                    item.attribute("disabled"),
                    item,
                    "Item disabled",
                )?),
            );
        }
        let mut group = RadioGroup::new(options);
        group.set_controlled(element.attribute("bind").is_some());
        group.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        group.set_block(bool_property(element, style, "block")?.unwrap_or(false));
        group.set_size(
            crate::RadioSize::parse(property(element, style, "size").unwrap_or("medium"))
                .ok_or_else(|| {
                    build_error(element, "RadioGroup size must be small, medium or large")
                })?,
        );
        group.set_orientation(
            match property(element, style, "orientation").unwrap_or("horizontal") {
                "horizontal" => crate::RadioOrientation::Horizontal,
                "vertical" => crate::RadioOrientation::Vertical,
                _ => {
                    return Err(build_error(
                        element,
                        "RadioGroup orientation must be horizontal or vertical",
                    ));
                }
            },
        );
        group.set_option_type(
            match property(element, style, "option-type").unwrap_or("default") {
                "default" => crate::RadioOptionType::Default,
                "button" => crate::RadioOptionType::Button,
                _ => {
                    return Err(build_error(
                        element,
                        "RadioGroup option-type must be default or button",
                    ));
                }
            },
        );
        group.set_button_style(
            match property(element, style, "button-style").unwrap_or("outline") {
                "outline" => crate::RadioButtonVariant::Outline,
                "solid" => crate::RadioButtonVariant::Solid,
                _ => {
                    return Err(build_error(
                        element,
                        "RadioGroup button-style must be outline or solid",
                    ));
                }
            },
        );
        group.set_semantics_label(property(element, style, "semantics-label").map(str::to_owned));
        if let Some(value) = property(element, style, "value") {
            if !group.set_value(Some(crate::UiSelectionKey::Text(value.to_owned()))) {
                return Err(build_error(
                    element,
                    "RadioGroup value must name an existing Item key",
                ));
            }
        }
        Ok(group)
    }

    /// 从源文字和样式构建标签，保留文本字面语义。
    pub(super) fn build_label(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Label, DeclarativeError> {
        let visual_override = has_any_property(
            element,
            style,
            &[
                "color",
                "background",
                "border-color",
                "border-width",
                "padding",
                "font-size",
                "font-family",
                "font-weight",
                "text-align",
                "min-width",
                "min-height",
            ],
        );
        let mut target = LabelStyle::default();
        styles::apply_label_style(element, style, &mut target)?;
        let mut label = if visual_override {
            Label::with_style(element_text(element), target)
        } else {
            Label::new(element_text(element))
        };
        if let Some(format) = element.attribute("format") {
            label
                .try_set_format(format)
                .map_err(|message| build_error(element, message))?;
        }
        Ok(label)
    }

    /// 构建基础文字节点并应用已解析的外观字段。
    pub(super) fn build_text(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Text, DeclarativeError> {
        let mut text = Text::themed(element_text(element));
        if has_any_property(
            element,
            style,
            &["color", "font-size", "font-family", "line-height"],
        ) {
            styles::apply_text_style(element, style, text.style_mut())?;
        }
        Ok(text)
    }

    /// 校验有限公式源码与样式后创建只读公式控件；静态非法源码拒绝构建。
    #[cfg(feature = "math-formula")]
    pub(super) fn build_math_formula(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::MathFormula, DeclarativeError> {
        let source = element.attribute("text").unwrap_or(&element.text);
        crate::formula::validate_formula_source(source, crate::formula::FormulaLimits::default())
            .map_err(|error| build_error(element, format!("invalid formula: {error}")))?;
        let mut formula = crate::MathFormula::new(source);
        formula.set_math_style(match element.attribute("math-style").unwrap_or("display") {
            "display" => crate::MathStyle::Display,
            "text" => crate::MathStyle::Text,
            value => {
                return Err(build_error(
                    element,
                    format!("math-style must be display or text, got '{value}'"),
                ));
            }
        });
        if let Some(label) = element.attribute("semantics-label") {
            if label.len() > crate::MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES {
                return Err(build_error(
                    element,
                    format!(
                        "semantics-label exceeds {} bytes",
                        crate::MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES
                    ),
                ));
            }
            formula
                .set_semantics_label(Some(label.to_owned()))
                .map_err(|error| {
                    build_error(element, format!("invalid semantics-label: {error}"))
                })?;
        }
        if has_any_property(
            element,
            style,
            &["color", "font-size", "font-family", "formula-align"],
        ) {
            let mut target = formula.style().clone();
            styles::apply_math_formula_style(element, style, &mut target)?;
            formula.set_declarative_style(target);
        }
        Ok(formula)
    }

    /// 解析语义排版、复制、编辑和省略配置；不把动作配置转换成业务回调对象。
    pub(super) fn build_typography(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Typography, DeclarativeError> {
        let variant = match property(element, style, "variant").unwrap_or("text") {
            "text" => TypographyVariant::Text,
            "paragraph" => TypographyVariant::Paragraph,
            "title" => {
                TypographyVariant::title(u64_property(element, style, "level")?.unwrap_or(1) as u8)
            }
            value => {
                return Err(build_error(
                    element,
                    format!("Typography variant must be text, paragraph, or title, got '{value}'"),
                ));
            }
        };
        let mut typography = Typography::new(element_text(element), variant);
        typography.set_tone(match property(element, style, "type").unwrap_or("default") {
            "default" => TypographyTone::Default,
            "secondary" => TypographyTone::Secondary,
            "success" => TypographyTone::Success,
            "warning" => TypographyTone::Warning,
            "danger" => TypographyTone::Danger,
            value => {
                return Err(build_error(
                    element,
                    format!(
                        "Typography type must be default, secondary, success, warning, or danger, got '{value}'"
                    ),
                ));
            }
        });
        typography.set_disabled(bool_property(element, style, "disabled")?.unwrap_or(false));
        typography.set_decorations(TypographyDecorations {
            mark: bool_property(element, style, "mark")?.unwrap_or(false),
            code: bool_property(element, style, "code")?.unwrap_or(false),
            keyboard: bool_property(element, style, "keyboard")?.unwrap_or(false),
            underline: bool_property(element, style, "underline")?.unwrap_or(false),
            delete: bool_property(element, style, "delete")?.unwrap_or(false),
            strong: bool_property(element, style, "strong")?.unwrap_or(false),
            italic: bool_property(element, style, "italic")?.unwrap_or(false),
        });
        if bool_property(element, style, "copyable")?.unwrap_or(false) {
            typography.set_copyable(Some(TypographyCopyable {
                text: property(element, style, "copy-text").map(str::to_owned),
            }));
        }
        if bool_property(element, style, "editable")?.unwrap_or(false) {
            typography.set_editable(Some(TypographyEditable {
                max_length: u64_property(element, style, "edit-max-length")?
                    .map(|value| value as usize),
            }));
            typography.set_editing(bool_property(element, style, "editing")?.unwrap_or(false));
        }
        if bool_property(element, style, "ellipsis")?.unwrap_or(false)
            || property(element, style, "ellipsis-rows").is_some()
        {
            typography.set_ellipsis(Some(TypographyEllipsis {
                rows: u64_property(element, style, "ellipsis-rows")?.unwrap_or(1) as u16,
                expandable: bool_property(element, style, "expandable")?.unwrap_or(false),
                collapsible: bool_property(element, style, "collapsible")?.unwrap_or(false),
                suffix: property(element, style, "suffix")
                    .unwrap_or_default()
                    .to_owned(),
                expand_symbol: property(element, style, "expand-symbol")
                    .unwrap_or("展开")
                    .to_owned(),
                collapse_symbol: property(element, style, "collapse-symbol")
                    .unwrap_or("收起")
                    .to_owned(),
            }));
            typography.set_expanded(bool_property(element, style, "expanded")?.unwrap_or(false));
        }

        if has_any_property(
            element,
            style,
            &[
                "color",
                "font-size",
                "line-height",
                "font-family",
                "margin-top",
                "margin-bottom",
                "padding",
                "mark-background",
                "code-background",
                "code-border-color",
                "corner-radius",
            ],
        ) {
            styles::apply_typography_style(element, style, typography.style_mut())?;
        }
        Ok(typography)
    }

    /// 解析注册引用或兼容符号／SVG 入口，校验互斥来源和尺寸，不隐式加载图标包。
    pub(super) fn build_icon(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Icon, DeclarativeError> {
        let svg_path = property(element, style, "svg-path");
        let reference = property(element, style, "icon-ref");
        let glyph = property(element, style, "symbol").is_some()
            || element.attribute("text").is_some()
            || !element.text.trim().is_empty();
        if usize::from(svg_path.is_some()) + usize::from(reference.is_some()) + usize::from(glyph)
            > 1
        {
            return Err(build_error(
                element,
                "use only one Icon source: icon-ref, svg-path, or glyph text/symbol",
            ));
        }
        if reference.is_some()
            && has_any_property(element, style, &["view-box", "svg-mode", "stroke-width"])
        {
            return Err(build_error(
                element,
                "view-box, svg-mode, and stroke-width require the legacy svg-path source",
            ));
        }
        let mut icon = if let Some(value) = reference {
            match parse_icon_reference(value, element, "icon-ref")? {
                Some(reference) => Icon::from_ref(reference),
                None => Icon::empty_resource(),
            }
        } else if let Some(path) = svg_path {
            Icon::from_svg(parse_simple_svg_icon(
                element,
                path,
                property(element, style, "view-box").unwrap_or("0 0 24 24"),
                property(element, style, "svg-mode").unwrap_or("fill"),
                number(element, style, "stroke-width")?.unwrap_or(1.5),
            )?)
        } else if !glyph
            && element.attribute("bind").is_some()
            && element
                .attribute("bind-property")
                .is_none_or(|value| value == "icon-ref")
        {
            Icon::empty_resource()
        } else {
            Icon::new(
                property(element, style, "symbol")
                    .map(str::to_owned)
                    .unwrap_or_else(|| element_text(element)),
            )
        };
        if has_any_property(
            element,
            style,
            &[
                "size",
                "icon-size",
                "font-size",
                "color",
                "background",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_icon_style(element, style, icon.style_mut())?;
        }
        if svg_path.is_some() {
            let mut options = SvgIconOptions::default();
            match property(element, style, "svg-mode").unwrap_or("fill") {
                "fill" => options.fill = Some(icon.style().color),
                "stroke" => {
                    options.stroke_color = Some(icon.style().color);
                    options.stroke_width = Some(
                        number(element, style, "stroke-width")?
                            .unwrap_or(1.5)
                            .max(0.1),
                    );
                }
                value => {
                    return Err(build_error(
                        element,
                        format!("Icon 'svg-mode' must be fill or stroke, got '{value}'"),
                    ));
                }
            }
            icon.set_svg_options(options);
            icon.use_style_color_for_svg();
        }
        Ok(icon)
    }

    /// 按已注册图片来源构建绘制控件；未登记的资源名称返回错误。
    pub(super) fn build_image(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Image, DeclarativeError> {
        let source = property(element, style, "source")
            .map(|name| {
                self.factories
                    .image_resource(name)
                    .map(|resource| ImageSource::new(resource.handle, resource.size))
                    .ok_or_else(|| build_error(element, format!("unknown image resource '{name}'")))
            })
            .transpose()?;
        let mut image = Image::new(source);
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "min-width",
                "min-height",
                "background",
                "color",
            ],
        ) {
            styles::apply_image_style(element, style, image.style_mut())?;
        }
        Ok(image)
    }

    /// 解析水平／垂直方向和外观后创建分隔线。
    pub(super) fn build_divider(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Divider, DeclarativeError> {
        let orientation = match property(element, style, "orientation").unwrap_or("horizontal") {
            "horizontal" => DividerOrientation::Horizontal,
            "vertical" => DividerOrientation::Vertical,
            value => {
                return Err(build_error(
                    element,
                    format!("Divider orientation must be horizontal or vertical, got '{value}'"),
                ));
            }
        };
        let mut divider = Divider::new(orientation);
        if has_any_property(element, style, &["color", "width", "height"]) {
            styles::apply_divider_style(element, style, divider.style_mut())?;
        }
        Ok(divider)
    }

    /// 解析初始数值、范围与样式；仅设置显示状态，不产生用户数值事件。
    pub(super) fn build_progress_bar(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ProgressBar, DeclarativeError> {
        let (min, max, value) = progress::range(element, style)?;
        let mut progress = ProgressBar::new(min, max);
        progress.set_value(value);
        let config = progress::parameters(element, style, crate::ProgressConfig::default())?;
        progress
            .set_config(config)
            .map_err(|error| build_error(element, error.to_string()))?;
        if has_any_property(element, style, progress::STYLE_FIELDS) {
            let mut candidate = *progress.style();
            styles::apply_progress_bar_style(element, style, &mut candidate)?;
            progress.set_declarative_style(candidate);
        }
        progress.set_declarative_font_explicit(property(element, style, "font-size").is_some());
        Ok(progress)
    }

    /// 创建计数、圆点或状态徽标；按模式校验可选内容数量，不复制内容 Widget。
    /// 创建包裹恰一个子控件的纯文字提示，严格校验延时和枚举。
    pub(super) fn build_tooltip(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Tooltip, DeclarativeError> {
        if element.children.len() != 1 {
            return Err(build_error(element, "Tooltip requires exactly one child"));
        }
        let title = property(element, style, "title")
            .or_else(|| property(element, style, "content"))
            .unwrap_or("");
        if title.len() > Tooltip::MAX_TITLE_BYTES {
            return Err(build_error(element, "Tooltip title exceeds 4096 bytes"));
        }
        let mut tooltip = Tooltip::new(self.build_element(&element.children[0])?, title);
        tooltip.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        if let Some(value) = property(element, style, "placement") {
            tooltip.set_placement(
                parse_tooltip_placement(value)
                    .ok_or_else(|| build_error(element, "invalid Tooltip placement"))?,
            );
        }
        if let Some(value) = property(element, style, "trigger") {
            let mut trigger = crate::TooltipTrigger::MANUAL;
            if value != "manual" {
                if value.trim().is_empty() {
                    return Err(build_error(element, "Tooltip trigger cannot be empty"));
                }
                for name in value
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|s| !s.is_empty())
                {
                    match name {
                        "hover" => trigger.hover = true,
                        "focus" => trigger.focus = true,
                        "click" => trigger.click = true,
                        _ => {
                            return Err(build_error(
                                element,
                                "Tooltip trigger must contain hover, focus or click, or be manual",
                            ));
                        }
                    }
                }
            }
            tooltip.set_trigger(trigger);
        }
        let enter = number(element, style, "enter-delay")?.unwrap_or(0.1);
        let leave = number(element, style, "leave-delay")?.unwrap_or(0.1);
        if !tooltip.set_delays(enter, leave) {
            return Err(build_error(
                element,
                "Tooltip delays must be finite seconds in 0..60",
            ));
        }
        tooltip.set_arrow(bool_property(element, style, "arrow")?.unwrap_or(true));
        tooltip.set_point_at_center(
            bool_property(element, style, "arrow-point-at-center")?.unwrap_or(false),
        );
        tooltip.set_auto_adjust_overflow(
            bool_property(element, style, "auto-adjust-overflow")?.unwrap_or(true),
        );
        tooltip.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        let mut visual = crate::TooltipStyle::default();
        styles::apply_tooltip_style(element, style, &mut visual)?;
        tooltip.set_declarative_style(visual);
        Ok(tooltip)
    }

    pub(super) fn build_badge(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Badge, DeclarativeError> {
        let status = property(element, style, "status")
            .map(|value| parse_badge_status(value, element))
            .transpose()?;
        let dot = bool_property(element, style, "dot")?.unwrap_or(false);
        let count = u64_property(element, style, "count")?;
        if status.is_some() && (dot || count.is_some()) {
            return Err(build_error(
                element,
                "status cannot be combined with count or dot",
            ));
        }

        let text = element_text(element);
        let mut badge = if let Some(status) = status {
            Badge::status(status, text)
        } else if dot {
            Badge::dot()
        } else if count.is_none() && !text.trim().is_empty() {
            Badge::status(BadgeStatus::Default, text)
        } else {
            Badge::new(count.unwrap_or(0))
        };

        if matches!(badge.indicator(), crate::widgets::BadgeIndicator::Status(_))
            && !element.children.is_empty()
        {
            return Err(build_error(
                element,
                "status Badge cannot contain a child widget",
            ));
        }
        if element.children.len() > 1 {
            return Err(build_error(
                element,
                format!(
                    "Badge accepts at most one child, got {}",
                    element.children.len()
                ),
            ));
        }
        if let Some(child) = element.children.first() {
            badge.set_content(self.build_element(child)?);
        }

        badge.set_show_zero(bool_property(element, style, "show-zero")?.unwrap_or(false));
        if let Some(value) = u64_property(element, style, "overflow-count")? {
            badge.set_overflow_count(value);
        }
        if let Some(value) = property(element, style, "size") {
            badge.set_size(parse_badge_size(value, element)?);
        }
        if let Some(value) = optional_vector(element, style, "offset")? {
            badge.set_offset(value);
        }
        if let Some(value) = color(element, style, "color")? {
            badge.set_color(value);
        } else if let Some(value) = color(element, style, "background")? {
            badge.set_color(value);
        }

        let visual_properties = [
            "text-color",
            "border-color",
            "border-width",
            "success-color",
            "processing-color",
            "default-color",
            "error-color",
            "warning-color",
            "status-text-color",
            "indicator-height",
            "small-indicator-height",
            "horizontal-padding",
            "dot-size",
            "status-size",
            "status-text-gap",
            "font-size",
            "small-font-size",
            "status-font-size",
            "processing-ring-width",
        ];
        if has_any_property(element, style, &visual_properties) {
            styles::apply_badge_style(element, style, badge.style_mut())?;
        }

        Ok(badge)
    }

    /// 构建缎带位置和样式并包裹唯一内容，保持内容身份。
    pub(super) fn build_badge_ribbon(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<BadgeRibbon, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut ribbon = BadgeRibbon::new(element_text(element), content);
        if let Some(value) = property(element, style, "placement") {
            ribbon.set_placement(parse_badge_ribbon_placement(value, element)?);
        }
        if let Some(value) = color(element, style, "color")? {
            ribbon.set_color(value);
        } else if let Some(value) = color(element, style, "background")? {
            ribbon.set_color(value);
        }

        let visual_properties = [
            "text-color",
            "height",
            "min-width",
            "horizontal-padding",
            "font-size",
            "inset",
            "overhang",
            "fold-size",
            "fold-darkening",
            "corner-radius",
        ];
        if has_any_property(element, style, &visual_properties) {
            styles::apply_badge_ribbon_style(element, style, ribbon.style_mut())?;
        }
        Ok(ribbon)
    }

    /// 把递归 TreeNode 源数据转换为树模型，再装入 TreeView；数据节点不是独立工厂。
    pub(super) fn build_tree_view(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TreeView, DeclarativeError> {
        let visual_override = has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "compact",
                "padding",
                "row-height",
                "row-spacing",
                "font-size",
                "indent",
                "indent-guide-color",
                "indent-guide-width",
                "toggle-size",
                "toggle-color",
                "toggle-stroke-width",
                "color",
                "hover-background",
                "selected-background",
                "pressed-background",
            ],
        );
        let mut target = TreeViewStyle::default();
        styles::apply_tree_view_style(element, style, &mut target)?;
        let mut tree = if visual_override {
            TreeView::with_style(target)
        } else {
            TreeView::new()
        };
        for child in &element.children {
            tree.add_root(build_tree_node(child)?);
        }
        Ok(tree)
    }

    /// 解析 ListItem 数据并检查 key 唯一与初始 selected 存在，失败不交付部分列表。
    pub(super) fn build_list_view(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ListView, DeclarativeError> {
        let visual_override = has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "padding",
                "row-height",
                "row-spacing",
                "font-size",
                "secondary-font-size",
                "color",
                "secondary-color",
                "hover-background",
                "selected-background",
                "pressed-background",
                "selection-indicator-color",
            ],
        );
        let mut target = ListViewStyle::default();
        styles::apply_list_view_style(element, style, &mut target)?;
        let selected_key = element.attribute("selected");
        let mut selected_id = None;
        let mut keys = HashSet::new();
        let mut list = if visual_override {
            ListView::with_style(target)
        } else {
            ListView::new()
        };
        for child in &element.children {
            let item = build_list_item(child)?;
            if !keys.insert(item.key.clone()) {
                return Err(build_error(
                    child,
                    format!("duplicate ListItem key '{}'", item.key),
                ));
            }
            if selected_key == Some(item.key.as_str()) {
                selected_id = Some(item.id);
            }
            list.add_item(item);
        }
        if let Some(selected_key) = selected_key
            && selected_id.is_none()
        {
            return Err(build_error(
                element,
                format!("selected ListItem key '{selected_key}' does not exist"),
            ));
        }
        list.set_selected(selected_id);
        list.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        Ok(list)
    }

    /// 解析分类、属性、过滤与锁定配置，检查分类和属性 key；领域写入仍由应用负责。
    #[cfg(feature = "inspector")]
    pub(super) fn build_inspector(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Inspector, DeclarativeError> {
        let visual_properties = [
            "min-size",
            "padding",
            "header-height",
            "category-height",
            "row-height",
            "row-spacing",
            "label-width",
            "description-height",
            "action-button-size",
            "background",
            "header-background",
            "category-background",
            "row-background",
            "border-color",
            "title-color",
            "label-color",
            "value-color",
            "muted-color",
            "accent-color",
        ];
        let mut target = InspectorStyle::default();
        styles::apply_inspector_style(element, style, &mut target)?;
        let mut inspector = if has_any_property(element, style, &visual_properties) {
            Inspector::with_style(element.attribute("title").unwrap_or("Inspector"), target)
        } else {
            Inspector::new(element.attribute("title").unwrap_or("Inspector"))
        };
        if let Some(subtitle) = element.attribute("subtitle") {
            inspector.set_subtitle(subtitle);
        }
        if let Some(message) = element.attribute("empty-message") {
            inspector.set_empty_message(message);
        }
        if let Some(search) = element.attribute("search") {
            inspector.set_search_query(search);
        }
        if let Some(filter) = element.attribute("filter") {
            inspector.set_filter(match filter {
                "all" => crate::widgets::InspectorFilter::All,
                "modified" => crate::widgets::InspectorFilter::Modified,
                "favorites" => crate::widgets::InspectorFilter::Favorites,
                value => {
                    return Err(build_error(
                        element,
                        format!(
                            "Inspector filter must be all, modified or favorites, got '{value}'"
                        ),
                    ));
                }
            });
        }
        if let Some(show) = bool_attribute(element, "show-advanced")? {
            inspector.set_show_advanced(show);
        }
        let locked = bool_attribute(element, "locked")?;
        let mut category_keys = HashSet::new();
        let mut property_keys = HashSet::new();
        let mut categories = Vec::new();
        for child in &element.children {
            if child.tag != "InspectorCategory" && child.tag != "Category" {
                return Err(build_error(
                    child,
                    "Inspector only accepts InspectorCategory children",
                ));
            }
            let category = build_inspector_category(child, &mut property_keys)?;
            if !category_keys.insert(category.key.clone()) {
                return Err(build_error(
                    child,
                    format!("duplicate Inspector category key '{}'", category.key),
                ));
            }
            categories.push(category);
        }
        if !categories.is_empty() {
            inspector.set_categories(categories);
        }
        if let Some(locked) = locked {
            inspector.set_locked(locked);
        }
        Ok(inspector)
    }

    /// 解析数值、精度、前后缀和编辑配置；程序初始值不产生 Submitted。
    pub(super) fn build_input_number(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<InputNumber, DeclarativeError> {
        let mut input = InputNumber::new();
        input.set_drag_to_adjust(bool_attribute(element, "drag-to-adjust")?.unwrap_or(false));
        if let Some(snap) = bool_attribute(element, "drag-snap-to-step")? {
            input.set_drag_snap_to_step(snap);
        }
        input.set_bounds(
            number_f64(element, style, "min")?,
            number_f64(element, style, "max")?,
        );
        if bool_attribute(element, "disabled")?.unwrap_or(false) {
            input.set_enabled(false);
        }
        if bool_attribute(element, "read-only")?.unwrap_or(false) {
            input.set_read_only(true);
        }
        if let Some(error) = element.attribute("error") {
            input.set_error(error);
        }
        if let Some(value) = number_f64(element, style, "step")? {
            input.set_step(value);
        }
        if let Some(format) = element.attribute("format") {
            input.set_format(format);
        }
        if let Some(prefix) = element.attribute("prefix") {
            input.set_prefix(prefix);
        }
        if let Some(suffix) = element.attribute("suffix") {
            input.set_suffix(suffix);
        }
        if let Some(value) = number_f64(element, style, "value")? {
            input.set_value(value);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "background-hover",
                "background-focus",
                "background-read-only",
                "background-disabled",
                "color",
                "text-read-only",
                "text-disabled",
                "border-color",
                "error-border",
                "spinner-width",
                "border-width",
                "focus-ring-width",
                "border-disabled",
                "focus-ring-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
            ],
        ) {
            styles::apply_input_number_style(element, style, input.style_mut())?;
        }
        Ok(input)
    }

    /// 解析输入形态、密码、装饰、长度和计数配置，再创建正式文本编辑器。
    pub(super) fn build_text_input(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TextInput, DeclarativeError> {
        validate_text_input_properties(element)?;
        styles::validate_text_input_style(element, style)?;
        let mut input = TextInput::new();
        input.set_multiline(text_input_bool(element, "multiline")?.unwrap_or(false));
        input.set_text(element.attribute("text").unwrap_or_default());
        if let Some(placeholder) = element.attribute("placeholder") {
            input.set_placeholder(placeholder);
        }
        input.set_read_only(text_input_bool(element, "read-only")?.unwrap_or(false));
        input.set_password(text_input_bool(element, "password")?.unwrap_or(false));
        input.set_submit_on_blur(text_input_bool(element, "submit-on-blur")?.unwrap_or(false));
        if let Some(error) = element.attribute("error") {
            input.set_error(error);
        }
        input.set_status(text_input_status(element)?);
        if let Some(prefix) = element.attribute("prefix") {
            input.set_prefix(prefix);
        }
        if let Some(suffix) = element.attribute("suffix") {
            input.set_suffix(suffix);
        }
        if let Some(value) = element.attribute("prefix-icon") {
            input.set_prefix_icon(parse_icon_reference(value, element, "prefix-icon")?);
        }
        if let Some(value) = element.attribute("suffix-icon") {
            input.set_suffix_icon(parse_icon_reference(value, element, "suffix-icon")?);
        }
        input.set_allow_clear(text_input_bool(element, "allow-clear")?.unwrap_or(false));
        input.set_show_count(text_input_bool(element, "show-count")?.unwrap_or(false));
        input.set_max_length(text_input_limit(element, "max-length")?);
        input.set_count_max(text_input_limit(element, "count-max")?);
        input.set_count_mode(text_input_count_mode(element)?);
        input.set_password_reveal(text_input_bool(element, "password-reveal")?.unwrap_or(false));
        input.set_password_visible(text_input_bool(element, "password-visible")?.unwrap_or(false));
        input.set_enabled(!text_input_bool(element, "disabled")?.unwrap_or(false));
        // 注册样式适配器一次计算尺寸、形态与显式覆盖；不能用临时 style_mut()/set_size() 接管主题基线。
        Ok(input)
    }

    /// 解析自由文本和 Option 候选数据；候选选择不限制任意文本输入。
    pub(super) fn build_auto_complete(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<AutoComplete, DeclarativeError> {
        let mut values = HashSet::new();
        let mut options = Vec::with_capacity(element.children.len());
        for child in &element.children {
            if child.tag != "Option" {
                return Err(build_error(
                    child,
                    "AutoComplete children must use <Option>",
                ));
            }
            let value = child
                .attribute("value")
                .ok_or_else(|| build_error(child, "Option requires a value"))?;
            if !values.insert(value.to_owned()) {
                return Err(build_error(
                    child,
                    format!("duplicate AutoComplete option value '{value}'"),
                ));
            }
            let label = child
                .attribute("label")
                .or_else(|| (!child.text.trim().is_empty()).then_some(child.text.trim()))
                .unwrap_or(value);
            let mut option = AutoCompleteOption::new(value, label)
                .with_disabled(bool_attribute(child, "disabled")?.unwrap_or(false));
            if let Some(secondary) = child.attribute("secondary") {
                option = option.with_secondary(secondary);
            }
            options.push(option);
        }

        let mut input = AutoComplete::new();
        input.set_text(element.attribute("text").unwrap_or_default());
        if let Some(placeholder) = property(element, style, "placeholder") {
            input.set_placeholder(placeholder);
        }
        input
            .set_select_on_enter(bool_property(element, style, "select-on-enter")?.unwrap_or(true));
        input.set_loading(bool_property(element, style, "loading")?.unwrap_or(false));
        input.set_options(options);
        if bool_property(element, style, "disabled")?.unwrap_or(false) {
            input.set_enabled(false);
        }
        input.set_open(bool_property(element, style, "open")?.unwrap_or(false));

        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "color",
                "placeholder-color",
                "border-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
                "popup-background",
                "popup-border-color",
                "option-height",
                "hover-background",
                "max-visible-options",
            ],
        ) {
            styles::apply_auto_complete_style(element, style, input.style_mut())?;
        }
        Ok(input)
    }

    /// 复用已验证的时间参数构建输入与候选面板；初始 value 不等于用户确认。
    #[cfg(feature = "time-picker")]
    pub(super) fn build_time_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TimePicker, DeclarativeError> {
        validate_time_picker_properties(element)?;
        styles::validate_time_picker_style(element, style)?;
        let mut picker = TimePicker::new();
        if element.attribute("value").is_some() {
            picker.set_value(time_picker_value(element)?);
        }
        picker.set_use12_hours(text_input_bool(element, "use-12-hours")?.unwrap_or(false));
        if let Some(value) = element.attribute("format") {
            picker
                .try_set_format(value)
                .map_err(|error| build_error(element, error))?;
        }
        if let Some(value) = element.attribute("placeholder") {
            picker.set_placeholder(value);
        }
        if let Some(value) = time_picker_step(element, "hour-step", 24)? {
            picker.set_hour_step(value);
        }
        if let Some(value) = time_picker_step(element, "minute-step", 60)? {
            picker.set_minute_step(value);
        }
        if let Some(value) = time_picker_step(element, "second-step", 60)? {
            picker.set_second_step(value);
        }
        picker.set_allow_clear(text_input_bool(element, "allow-clear")?.unwrap_or(true));
        picker.set_show_now(text_input_bool(element, "show-now")?.unwrap_or(true));
        picker.set_need_confirm(text_input_bool(element, "need-confirm")?.unwrap_or(true));
        picker.set_input_read_only(text_input_bool(element, "input-read-only")?.unwrap_or(false));
        picker.set_change_on_scroll(text_input_bool(element, "change-on-scroll")?.unwrap_or(false));
        picker.set_hide_disabled_options(
            text_input_bool(element, "hide-disabled-options")?.unwrap_or(false),
        );
        picker.set_placement(time_picker_placement(element)?);
        picker
            .set_disabled_hours(time_picker_disabled_values(element, "disabled-hours", 24)?)
            .map_err(|error| build_error(element, error))?;
        picker
            .set_disabled_minutes(time_picker_disabled_values(
                element,
                "disabled-minutes",
                60,
            )?)
            .map_err(|error| build_error(element, error))?;
        picker
            .set_disabled_seconds(time_picker_disabled_values(
                element,
                "disabled-seconds",
                60,
            )?)
            .map_err(|error| build_error(element, error))?;
        if let Some(value) = element.attribute("prefix") {
            picker.set_prefix(value);
        }
        if let Some(value) = element.attribute("prefix-icon") {
            picker.set_prefix_icon(parse_icon_reference(value, element, "prefix-icon")?);
        }
        if let Some(value) = element.attribute("suffix-icon") {
            picker.set_suffix_icon(parse_icon_reference(value, element, "suffix-icon")?);
        }
        picker.set_enabled(!text_input_bool(element, "disabled")?.unwrap_or(false));
        picker.set_open(text_input_bool(element, "open")?.unwrap_or(false));
        // 最终样式元数据由注册适配器一次安装。
        Ok(picker)
    }

    /// 解析日期值、显示格式、范围与确认配置，构建单日期控件。
    #[cfg(feature = "date-picker")]
    pub(super) fn build_date_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<DatePicker, DeclarativeError> {
        let mut picker = DatePicker::new();
        if let Some(value) = property(element, style, "format") {
            picker.set_format(value);
        }
        if let Some(value) = element.attribute("value") {
            picker.set_value(Some(
                picker
                    .parse_text(value)
                    .or_else(|| DateValue::parse(value))
                    .ok_or_else(|| {
                        build_error(element, format!("invalid DatePicker value '{value}'"))
                    })?,
            ));
        }
        if let Some(value) = property(element, style, "placeholder") {
            picker.set_placeholder(value);
        }
        picker.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(true));
        picker.set_show_today(bool_property(element, style, "show-today")?.unwrap_or(true));
        picker.set_need_confirm(bool_property(element, style, "need-confirm")?.unwrap_or(false));
        picker.set_input_read_only(
            bool_property(element, style, "input-read-only")?.unwrap_or(false),
        );
        if let Some(value) = property(element, style, "min-date") {
            picker.set_min_date(Some(DateValue::parse(value).ok_or_else(|| {
                build_error(element, format!("invalid DatePicker min-date '{value}'"))
            })?));
        }
        if let Some(value) = property(element, style, "max-date") {
            picker.set_max_date(Some(DateValue::parse(value).ok_or_else(|| {
                build_error(element, format!("invalid DatePicker max-date '{value}'"))
            })?));
        }
        if picker
            .min_date()
            .zip(picker.max_date())
            .is_some_and(|(min, max)| min > max)
        {
            return Err(build_error(element, "min-date must not be after max-date"));
        }
        picker.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        if bool_attribute(element, "disabled")?.unwrap_or(false) {
            picker.set_enabled(false);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "disabled-background",
                "color",
                "placeholder-color",
                "muted-color",
                "disabled-color",
                "border-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
                "popup-background",
                "popup-border-color",
                "popup-width",
                "selected-background",
                "hover-background",
                "accent-color",
                "cell-height",
            ],
        ) {
            styles::apply_date_picker_style(element, style, picker.style_mut())?;
        }
        Ok(picker)
    }

    /// 解析稳定 value 候选并设置单值选择；显示 label 不充当绑定身份。
    pub(super) fn build_select(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Select, DeclarativeError> {
        let mut values = HashSet::new();
        let mut options = Vec::with_capacity(element.children.len());
        for child in &element.children {
            if child.tag != "Option" {
                return Err(build_error(child, "Select children must use <Option>"));
            }
            let value = child
                .attribute("value")
                .ok_or_else(|| build_error(child, "Option requires a value"))?;
            if !values.insert(value.to_string()) {
                return Err(build_error(
                    child,
                    format!("duplicate Select option value '{value}'"),
                ));
            }
            let label = child
                .attribute("label")
                .or_else(|| (!child.text.trim().is_empty()).then_some(child.text.trim()))
                .unwrap_or(value);
            options.push(
                SelectOption::new(value, label)
                    .with_disabled(bool_attribute(child, "disabled")?.unwrap_or(false)),
            );
        }
        let mut select = Select::from_options(options);
        if let Some(value) = property(element, style, "value") {
            select.set_value(Some(value));
            if select.value().is_none() {
                return Err(build_error(
                    element,
                    format!("Select value '{value}' does not match an enabled option"),
                ));
            }
        }
        select.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(false));
        select.set_show_search(bool_property(element, style, "show-search")?.unwrap_or(false));
        select.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        if bool_property(element, style, "disabled")?.unwrap_or(false) {
            select.set_enabled(false);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "disabled-background",
                "color",
                "placeholder",
                "placeholder-color",
                "disabled-color",
                "border-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
                "popup-width",
                "popup-background",
                "popup-border-color",
                "option-height",
                "hover-background",
                "selected-background",
                "accent-color",
            ],
        ) {
            styles::apply_select_style(element, style, select.style_mut())?;
        }
        Ok(select)
    }

    /// 解析颜色／渐变及色板配置，按预算校验预设；无效初值拒绝构建。
    #[cfg(feature = "color-picker")]
    pub(super) fn build_color_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ColorPicker, DeclarativeError> {
        if !element.children.is_empty() {
            return Err(build_error(
                element,
                "ColorPicker does not accept child elements",
            ));
        }
        let mut picker = ColorPicker::new();
        if let Some(value) = property(element, style, "mode") {
            picker.set_mode(match value.trim().to_ascii_lowercase().as_str() {
                "single" => ColorPickerMode::Single,
                "gradient" => ColorPickerMode::Gradient,
                "both" => ColorPickerMode::Both,
                _ => {
                    return Err(build_error(
                        element,
                        "ColorPicker mode must be single, gradient, or both",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "value") {
            picker
                .set_css_value(value)
                .map_err(|problem| build_error(element, problem))?;
        }
        if let Some(value) = property(element, style, "size") {
            picker.set_size(match value.trim().to_ascii_lowercase().as_str() {
                "small" => ColorPickerSize::Small,
                "middle" => ColorPickerSize::Middle,
                "large" => ColorPickerSize::Large,
                _ => {
                    return Err(build_error(
                        element,
                        "ColorPicker size must be small, middle, or large",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "trigger") {
            picker.set_trigger(match value.trim().to_ascii_lowercase().as_str() {
                "click" => ColorPickerTrigger::Click,
                "hover" => ColorPickerTrigger::Hover,
                _ => {
                    return Err(build_error(
                        element,
                        "ColorPicker trigger must be click or hover",
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "placement") {
            picker.set_placement(match value.trim().to_ascii_lowercase().as_str() {
                "bottom-left" | "bottomleft" => ColorPickerPlacement::BottomLeft,
                "bottom-right" | "bottomright" => ColorPickerPlacement::BottomRight,
                "top-left" | "topleft" => ColorPickerPlacement::TopLeft,
                "top-right" | "topright" => ColorPickerPlacement::TopRight,
                _ => return Err(build_error(element, "ColorPicker placement must be bottom-left, bottom-right, top-left, or top-right")),
            });
        }
        picker.set_arrow(bool_property(element, style, "arrow")?.unwrap_or(true));
        picker.set_disabled_format(
            bool_property(element, style, "disabled-format")?.unwrap_or(false),
        );
        picker
            .set_inline_palette(bool_property(element, style, "inline-palette")?.unwrap_or(false));
        if let Some(value) = property(element, style, "format") {
            picker.set_format(match value.to_ascii_lowercase().as_str() {
                "hex" => ColorFormat::Hex,
                "rgb" => ColorFormat::Rgb,
                "hsb" => ColorFormat::Hsb,
                _ => {
                    return Err(build_error(
                        element,
                        format!("ColorPicker format must be hex, rgb, or hsb, got '{value}'"),
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "presets") {
            if value.len() > 16384 {
                return Err(build_error(element, "ColorPicker presets exceed 16 KiB"));
            }
            let entries = value
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>();
            if entries.len() > 256 {
                return Err(build_error(
                    element,
                    "ColorPicker presets exceed 256 colors",
                ));
            }
            let presets = entries
                .into_iter()
                .map(|value| color_picker_preset_color(element, value))
                .collect::<Result<Vec<_>, _>>()?;
            picker.set_presets(presets);
        }
        if let Some(value) = property(element, style, "preset-groups") {
            if property(element, style, "presets").is_some() {
                return Err(build_error(
                    element,
                    "ColorPicker presets and preset-groups are mutually exclusive",
                ));
            }
            picker.set_preset_groups(parse_color_picker_preset_groups(element, value)?);
        }
        picker.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(false));
        picker.set_show_alpha(!bool_property(element, style, "disabled-alpha")?.unwrap_or(false));
        picker.set_show_text(bool_property(element, style, "show-text")?.unwrap_or(true));
        picker.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        if bool_property(element, style, "disabled")?.unwrap_or(false) {
            picker.set_enabled(false);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "background",
                "disabled-background",
                "color",
                "disabled-color",
                "border-color",
                "focus-border-color",
                "font-size",
                "corner-radius",
                "popup-width",
                "popup-background",
                "popup-border-color",
                "accent-color",
                "palette-height",
            ],
        ) {
            styles::apply_color_picker_style(element, style, picker.style_mut())?;
        }
        Ok(picker)
    }

    /// 创建屏幕消息宿主及初始配置，不接管日志、业务事件或项目状态。
    pub(super) fn build_message(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Message, DeclarativeError> {
        let mut message = Message::new();
        if let Some(value) = number(element, style, "duration")? {
            message.set_default_duration(value.max(0.0));
        }
        if let Some(value) = u64_property(element, style, "max-count")? {
            if value == 0 {
                return Err(build_error(element, "max-count must be at least 1"));
            }
            message.set_max_count(value as usize);
        }
        if let Some(value) = number(element, style, "top")? {
            message.set_top(value.max(0.0));
        }
        {
            styles::apply_message_style(element, style, message.style_mut())?;
        }

        let content = property(element, style, "content")
            .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()));
        if let Some(content) = content {
            let kind = match property(element, style, "kind").unwrap_or("info") {
                "info" => MessageKind::Info,
                "success" => MessageKind::Success,
                "warning" => MessageKind::Warning,
                "error" => MessageKind::Error,
                "loading" => MessageKind::Loading,
                value => {
                    return Err(build_error(
                        element,
                        format!("unknown Message kind '{value}'"),
                    ));
                }
            };
            let mut config = MessageConfig::new(content, kind);
            let duration = message.default_duration();
            config.duration = (duration > 0.0).then_some(duration);
            config.key = property(element, style, "key").map(str::to_owned);
            config.closable = bool_property(element, style, "closable")?.unwrap_or(false);
            config.pause_on_hover =
                bool_property(element, style, "pause-on-hover")?.unwrap_or(true);
            message.open(config);
        }
        Ok(message)
    }

    /// 创建文字提示弹层及初始开关；不接受任意 Widget 子内容。
    pub(super) fn build_popover(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Popover, DeclarativeError> {
        let mut popover = Popover::new(element_text(element));
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "background",
                "color",
                "font-size",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_popover_style(element, style, popover.style_mut())?;
        }
        popover.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(popover)
    }

    /// 构建确认／取消提示文字和初态；业务操作等待宿主消费 Action。
    pub(super) fn build_popconfirm(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Popconfirm, DeclarativeError> {
        let mut popconfirm = Popconfirm::new(element_text(element));
        popconfirm.set_button_labels(
            property(element, style, "confirm-text").unwrap_or("确定"),
            property(element, style, "cancel-text").unwrap_or("取消"),
        );
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "background",
                "color",
                "font-size",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_popconfirm_style(element, style, popconfirm.style_mut())?;
        }
        popconfirm.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(popconfirm)
    }

    /// 构建唯一内容及模态关闭策略；视口、焦点与命中由 Scene 浮层协议管理。
    pub(super) fn build_modal(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Modal, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut modal = if has_any_property(element, style, &["mask-color", "padding"]) {
            let mut target = ModalStyle::from_theme(&crate::Theme::default());
            if let Some(value) = color(element, style, "mask-color")?.flatten() {
                target.overlay_color = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.content_padding = value;
            }
            Modal::with_style(content, target)
        } else {
            Modal::new(content)
        };
        modal.set_dismiss_on_background(
            bool_property(element, style, "dismiss-on-background")?.unwrap_or(true),
        );
        modal.set_dismiss_on_escape(
            bool_property(element, style, "dismiss-on-escape")?.unwrap_or(true),
        );
        modal.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(modal)
    }

    /// 构建浮动窗口、初始几何与内容；移动／缩放仍沿 Widget 正式事件更新布局。
    #[cfg(feature = "floating-window")]
    pub(super) fn build_window(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Window, DeclarativeError> {
        let mut window = Window::new(property(element, style, "title").unwrap_or("Window"));
        if let Some(value) = vector(element, style, "position")? {
            window.set_position(value);
        }
        if let Some(value) = vector(element, style, "size")? {
            window.set_size(value);
        }
        window.set_open(bool_property(element, style, "open")?.unwrap_or(true));
        window.set_closable(bool_property(element, style, "closable")?.unwrap_or(true));
        window.set_collapsible(bool_property(element, style, "collapsible")?.unwrap_or(true));
        window.set_resizable(bool_property(element, style, "resizable")?.unwrap_or(true));
        window.set_horizontal_scroll(
            bool_property(element, style, "horizontal-scroll")?.unwrap_or(false),
        );
        window
            .set_vertical_scroll(bool_property(element, style, "vertical-scroll")?.unwrap_or(true));
        for child in &element.children {
            window.content_mut().add_child(self.build_element(child)?);
        }
        Ok(window)
    }

    /// 解析方向、尺寸、遮罩和关闭策略并挂载唯一内容；不推动底层普通布局。
    pub(super) fn build_drawer(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Drawer, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut drawer = Drawer::new(content);
        if let Some(value) = property(element, style, "title") {
            drawer.set_title(value);
        }
        if let Some(value) = property(element, style, "placement") {
            drawer.set_placement(match value.to_ascii_lowercase().as_str() {
                "left" => DrawerPlacement::Left,
                "right" => DrawerPlacement::Right,
                "top" => DrawerPlacement::Top,
                "bottom" => DrawerPlacement::Bottom,
                _ => {
                    return Err(build_error(
                        element,
                        format!(
                            "Drawer placement must be left, right, top, or bottom, got '{value}'"
                        ),
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "size") {
            let size = match value.to_ascii_lowercase().as_str() {
                "default" => Drawer::DEFAULT_SIZE,
                "large" => Drawer::LARGE_SIZE,
                _ => value.parse::<f32>().map_err(|_| {
                    build_error(
                        element,
                        format!("Drawer size must be default, large, or a number, got '{value}'"),
                    )
                })?,
            };
            if !size.is_finite() || size <= 0.0 {
                return Err(build_error(
                    element,
                    "Drawer size must be positive and finite",
                ));
            }
            drawer.set_size(size);
        }
        let _ = drawer.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        drawer.set_mask(bool_property(element, style, "mask")?.unwrap_or(true));
        drawer.set_mask_closable(bool_property(element, style, "mask-closable")?.unwrap_or(true));
        drawer.set_dismiss_on_escape(bool_property(element, style, "keyboard")?.unwrap_or(true));
        drawer.set_closable(bool_property(element, style, "closable")?.unwrap_or(true));

        if has_any_property(
            element,
            style,
            &[
                "background",
                "mask-color",
                "border-color",
                "border-width",
                "color",
                "font-size",
                "content-padding",
                "padding",
                "header-height",
                "close-color",
                "close-hover-background",
                "corner-radius",
            ],
        ) {
            styles::apply_drawer_style(element, style, drawer.style_mut())?;
        }
        Ok(drawer)
    }

    /// 解析稳定非空唯一 key 的路径条目；不将路径文本解析为项目导航命令。
    pub(super) fn build_breadcrumb(
        &mut self,
        element: &UiElement,
        _style: &ResolvedStyle,
    ) -> Result<Breadcrumb, DeclarativeError> {
        let mut keys = HashSet::new();
        let mut items = Vec::new();
        for child in &element.children {
            if child.tag != "BreadcrumbItem" || !child.children.is_empty() {
                return Err(build_error(
                    child,
                    "Breadcrumb accepts only leaf BreadcrumbItem entries",
                ));
            }
            let key = child
                .attribute("key")
                .filter(|key| !key.trim().is_empty())
                .ok_or_else(|| {
                    build_error(child, "BreadcrumbItem requires a non-empty stable key")
                })?;
            if !keys.insert(key) {
                return Err(build_error(
                    child,
                    format!("duplicate BreadcrumbItem key '{key}'"),
                ));
            }
            let label = child
                .attribute("label")
                .ok_or_else(|| build_error(child, "BreadcrumbItem requires label"))?;
            items.push(
                BreadcrumbItem::new(crate::UiSelectionKey::Text(key.to_owned()), label)
                    .with_enabled(bool_attribute(child, "enabled")?.unwrap_or(true)),
            );
        }
        let mut breadcrumb = Breadcrumb::new(items);
        breadcrumb.set_enabled(bool_attribute(element, "enabled")?.unwrap_or(true));
        Ok(breadcrumb)
    }

    /// 解析 Tab 包装器和稳定页面 key，每页恰好一个内容 Widget；切换保留内容对象。
    pub(super) fn build_tab_view(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TabView, DeclarativeError> {
        let mut tabs = TabView::new();
        if has_any_property(
            element,
            style,
            &[
                "outer-padding",
                "tab-padding",
                "tab-spacing",
                "bar-background",
                "bar-content-gap",
                "font-size",
                "tab-min-width",
                "tab-bar-height",
                "tab-vertical-inset",
                "active-tab-color",
                "inactive-tab-color",
                "hover-tab-color",
                "active-text-color",
                "inactive-text-color",
                "hover-text-color",
                "content-padding",
                "background",
                "border-color",
                "border-width",
            ],
        ) {
            styles::apply_tab_view_style(element, style, tabs.style_mut())?;
        }
        let tab_bar = property(element, style, "tab-bar").unwrap_or("visible");
        tabs.set_tab_bar_visibility(match tab_bar {
            "visible" => TabBarVisibility::Visible,
            "hidden" => TabBarVisibility::Hidden,
            value => {
                return Err(build_error(
                    element,
                    format!("TabView 'tab-bar' must be visible or hidden, got '{value}'"),
                ));
            }
        });

        for page in &element.children {
            if page.tag != "Tab" {
                return Err(build_error(element, "TabView only accepts Tab children"));
            }
            reject_item_binding(page)?;
            let title = page.attribute("title").or_else(|| page.attribute("text"));
            let title = title.ok_or_else(|| build_error(page, "Tab requires a title"))?;
            let content = only_child(page)?;
            let mut tab = TabPage::with_widget(title, self.build_element(content)?);
            if let Some(value) = page.attribute("icon-ref") {
                tab.set_icon_ref(parse_icon_reference(value, page, "icon-ref")?);
            }
            if let Some(closable) = bool_attribute(page, "closable")? {
                tab.set_closable(closable);
            }
            if let Some(disabled) = bool_attribute(page, "disabled")? {
                tab.set_enabled(!disabled);
            }
            if let Some(key) = page.attribute("key") {
                if tabs.pages().iter().any(|page| page.key() == Some(key)) {
                    return Err(build_error(page, format!("duplicate Tab key '{key}'")));
                }
                tab.set_key(Some(key.to_owned()));
            }
            tabs.push_page(tab);
        }
        if let Some(selected_key) = property(element, style, "selected-key") {
            if !tabs.set_active_key(selected_key) {
                return Err(build_error(
                    element,
                    format!("selected-key '{selected_key}' does not name a Tab"),
                ));
            }
        } else if let Some(selected) = usize_attribute(element, "selected")?
            && let Some(page) = tabs.pages().get(selected)
        {
            tabs.set_active(page.id());
        }
        tabs.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        Ok(tabs)
    }

    /// 解析折叠项及可选 HeaderExtra／Content，校验 key、槽宽和互斥语法后挂载内容。
    pub(super) fn build_collapse(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Collapse, DeclarativeError> {
        let mut collapse = Collapse::new();
        collapse.set_accordion(bool_property(element, style, "accordion")?.unwrap_or(false));
        collapse.set_bordered(bool_property(element, style, "bordered")?.unwrap_or(true));
        collapse.set_ghost(bool_property(element, style, "ghost")?.unwrap_or(false));
        collapse.set_size(match property(element, style, "size").unwrap_or("medium") {
            "small" => CollapseSize::Small,
            "medium" => CollapseSize::Medium,
            "large" => CollapseSize::Large,
            value => {
                return Err(build_error(
                    element,
                    format!("Collapse 'size' must be small, medium, or large, got '{value}'"),
                ));
            }
        });

        {
            styles::apply_collapse_style(element, style, collapse.style_mut())?;
        }

        for child in &element.children {
            if child.tag != "CollapseItem" {
                return Err(build_error(
                    child,
                    "Collapse children must be CollapseItem elements",
                ));
            }
            let key = child
                .attribute("key")
                .ok_or_else(|| build_error(child, "CollapseItem requires a key"))?;
            let label = child
                .attribute("label")
                .or_else(|| child.attribute("title"))
                .ok_or_else(|| build_error(child, "CollapseItem requires a label"))?;
            let (content_element, header_extra) = if child
                .children
                .iter()
                .any(|element| element.tag == "HeaderExtra")
            {
                if child.children.len() != 2
                    || child
                        .children
                        .iter()
                        .filter(|element| element.tag == "HeaderExtra")
                        .count()
                        != 1
                    || child
                        .children
                        .iter()
                        .filter(|element| element.tag == "Content")
                        .count()
                        != 1
                {
                    return Err(build_error(
                        child,
                        "CollapseItem with HeaderExtra requires exactly one HeaderExtra and one Content",
                    ));
                }
                let header = child
                    .children
                    .iter()
                    .find(|element| element.tag == "HeaderExtra")
                    .unwrap();
                let content = child
                    .children
                    .iter()
                    .find(|element| element.tag == "Content")
                    .unwrap();
                (only_child(content)?, Some(header))
            } else {
                (only_child(child)?, None)
            };
            let content = self.build_element(content_element)?;
            let mut item = CollapseItem::with_widget(key, label, content)
                .with_expanded(bool_attribute(child, "expanded")?.unwrap_or(false));
            if let Some(header) = header_extra {
                if child.attribute("extra").is_some() {
                    return Err(build_error(
                        child,
                        "CollapseItem extra text and HeaderExtra are mutually exclusive",
                    ));
                }
                let start = float_attribute(header, "start")?.ok_or_else(|| {
                    build_error(
                        header,
                        "HeaderExtra requires start to reserve the disclosure label",
                    )
                })?;
                let end = float_attribute(header, "end")?.unwrap_or(0.0);
                if start < 0.0 || end < 0.0 {
                    return Err(build_error(
                        header,
                        "HeaderExtra start/end must be nonnegative",
                    ));
                }
                item.set_header_extra(self.build_element(only_child(header)?)?, start, end);
            }
            if let Some(extra) = child.attribute("extra") {
                item.set_extra(extra);
            }
            item.set_icon_ref(parse_registered_header_icon(child)?);
            if let Some(path) = child.attribute("icon-path") {
                let mode = match child.attribute("icon-mode").unwrap_or("fill") {
                    "fill" => CollapseIconMode::Fill,
                    "stroke" => CollapseIconMode::Stroke {
                        width: child
                            .attribute("icon-stroke-width")
                            .map(|value| parse_number(value, child, "icon-stroke-width"))
                            .transpose()?
                            .unwrap_or(1.5),
                    },
                    value => {
                        return Err(build_error(
                            child,
                            format!(
                                "CollapseItem 'icon-mode' must be fill or stroke, got '{value}'"
                            ),
                        ));
                    }
                };
                item.set_svg_icon(Some(parse_simple_svg_icon(
                    child,
                    path,
                    child.attribute("icon-view-box").unwrap_or("0 0 24 24"),
                    child.attribute("icon-mode").unwrap_or("fill"),
                    match mode {
                        CollapseIconMode::Fill => 1.5,
                        CollapseIconMode::Stroke { width } => width,
                    },
                )?));
                item.set_icon_mode(mode);
            }
            let show_arrow = bool_attribute(child, "show-arrow")?.unwrap_or(true);
            let trigger = if bool_attribute(child, "disabled")?.unwrap_or(false) {
                CollapseTrigger::Disabled
            } else {
                match child.attribute("collapsible").unwrap_or("header") {
                    "header" => CollapseTrigger::Header,
                    "icon" => CollapseTrigger::Icon,
                    "disabled" => CollapseTrigger::Disabled,
                    value => {
                        return Err(build_error(
                            child,
                            format!(
                                "CollapseItem 'collapsible' must be header, icon, or disabled, got '{value}'"
                            ),
                        ));
                    }
                }
            };
            if !show_arrow && trigger == CollapseTrigger::Icon {
                return Err(build_error(
                    child,
                    "CollapseItem cannot use collapsible='icon' when show-arrow='false'",
                ));
            }
            item.set_trigger(trigger);
            item.set_show_arrow(show_arrow);
            collapse
                .add_item(item)
                .map_err(|error| build_error(child, error.to_string()))?;
        }

        if let Some(keys) = element
            .attribute("active-keys")
            .or_else(|| element.attribute("default-active-key"))
        {
            collapse.set_active_keys(keys.split(',').map(str::trim).filter(|key| !key.is_empty()));
        }
        Ok(collapse)
    }

    /// 解析 MenuEntry 数据、模式和初始选择；selected-key 必须指向可选择叶子。
    pub(super) fn build_menu(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Menu, DeclarativeError> {
        let mut menu = Menu::new();
        let mode = element.attribute("mode").unwrap_or("vertical");
        menu.set_mode(match mode {
            "horizontal" => MenuMode::Horizontal,
            "vertical" => MenuMode::Vertical,
            "inline" => MenuMode::Inline,
            _ => {
                return Err(build_error(
                    element,
                    "Menu 'mode' must be horizontal, vertical, or inline",
                ));
            }
        });
        if let Some(selectable) = bool_attribute(element, "selectable")? {
            menu.set_selectable(selectable);
        }

        {
            styles::apply_menu_style(element, style, menu.style_mut())?;
        }

        for child in &element.children {
            let entry = parse_menu_entry(child)?;
            menu.push(entry)
                .map_err(|error| build_error(child, error.to_string()))?;
        }
        if let Some(selected) = element.attribute("selected-key") {
            menu.set_selected_key(Some(selected));
            if menu.selected_key() != Some(selected) {
                return Err(build_error(
                    element,
                    format!("selected-key '{selected}' does not name a selectable MenuItem"),
                ));
            }
        }
        Ok(menu)
    }

    /// 解析触发文字、菜单数据和浮层配置；选择动作通过控件 key 报告给应用。
    pub(super) fn build_dropdown(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Dropdown, DeclarativeError> {
        let label = element
            .attribute("label")
            .ok_or_else(|| build_error(element, "Dropdown requires a label"))?;
        let mut dropdown = Dropdown::new(label);
        dropdown.set_trigger(match element.attribute("trigger").unwrap_or("click") {
            "click" => DropdownTrigger::Click,
            "hover" => DropdownTrigger::Hover,
            "manual" => DropdownTrigger::Manual,
            _ => {
                return Err(build_error(
                    element,
                    "Dropdown 'trigger' must be click, hover, or manual",
                ));
            }
        });
        dropdown.set_placement(parse_dropdown_placement(
            element.attribute("placement").unwrap_or("bottom-left"),
            element,
        )?);
        dropdown.set_disabled(bool_attribute(element, "disabled")?.unwrap_or(false));
        dropdown.set_close_on_select(bool_attribute(element, "close-on-select")?.unwrap_or(true));
        dropdown.set_auto_adjust_overflow(
            bool_attribute(element, "auto-adjust-overflow")?.unwrap_or(true),
        );
        dropdown.set_arrow(bool_attribute(element, "arrow")?.unwrap_or(false));

        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "font-size",
                "color",
                "disabled-color",
                "background",
                "hover-background",
                "open-background",
                "disabled-background",
                "border-color",
                "border-width",
                "corner-radius",
                "popup-min-width",
                "popup-offset",
                "arrow-size",
                "chevron-size",
            ],
        ) {
            styles::apply_dropdown_style(element, style, dropdown.style_mut())?;
        }

        if has_any_property(
            element,
            style,
            &[
                "popup-background",
                "popup-border-color",
                "popup-color",
                "popup-hover-background",
                "popup-hover-color",
                "popup-danger-color",
                "popup-padding",
                "popup-item-padding",
                "popup-item-height",
                "popup-item-corner-radius",
                "popup-corner-radius",
                "popup-font-size",
            ],
        ) {
            styles::apply_dropdown_menu_style(element, style, dropdown.menu_mut().style_mut())?;
        }

        for child in &element.children {
            let entry = parse_menu_entry(child)?;
            dropdown
                .push(entry)
                .map_err(|error| build_error(child, error.to_string()))?;
        }
        if bool_attribute(element, "open")?.unwrap_or(false) {
            dropdown.set_open(true);
        }
        Ok(dropdown)
    }

    /// 构建经纯参数校验的有界级联菜单，条目保留业务key与稳定输出身份。
    pub(super) fn build_context_menu(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ContextMenu, DeclarativeError> {
        validate_context_menu_properties(element)?;
        let mut menu = ContextMenu::themed();
        menu.set_global_overlay(bool_property(element, style, "global-overlay")?.unwrap_or(false));
        let items = context_menu_items(element, menu.id())?;
        menu.set_items(items)
            .map_err(|e| build_error(element, e.to_string()))?;
        if has_any_property(element, style, styles::supported_fields("ContextMenu")) {
            let mut target = *menu.style();
            styles::apply_context_menu_style(element, style, &mut target)?;
            target
                .validate()
                .map_err(|e| build_error(element, e.to_string()))?;
            menu.set_declarative_style(target);
        }
        menu.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(menu)
    }

    /// 先校验面板配置与单内容包装，再创建 SplitterPanel 并挂入同一分隔布局。
    pub(super) fn build_splitter(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Splitter, DeclarativeError> {
        validate_splitter_properties(element)?;
        let configs = splitter_panel_configs(element)?;
        let parameters = splitter_parameters(element, style)?;
        let mut target = SplitterStyle::from_theme(self.theme);
        styles::apply_splitter_style(element, style, &mut target)?;
        // 先校验全部包装器与配置，再构建保留式子节点。
        for panel in &element.children {
            let child = self.resolve_layout_attributes(&panel.children[0])?;
            if child
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                return Err(build_error(
                    panel,
                    "SplitterPanel content has an exact panel rectangle and accepts no parent Slot fields",
                ));
            }
        }
        let mut splitter = Splitter::new();
        parameters.apply(&mut splitter);
        if style.sources().is_empty() {
            // 无样式声明的文档没有适配快照；采用当前初始主题，同时保留 Widget 的正常主题所有权。
            splitter.apply_theme(self.theme);
        } else {
            splitter.set_declarative_style(target);
        }
        for (panel, config) in element.children.iter().zip(configs) {
            let content = self.build_element(&panel.children[0])?;
            splitter
                .push_panel(SplitterPanel::with_widget(content).with_config(config))
                .map_err(|error| build_error(panel, error.to_string()))?;
        }
        Ok(splitter)
    }

    /// 解析唯一 Item 身份及初始选择，配置外观但不生成用户选择事件。
    pub(super) fn build_segmented(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<SegmentedControl, DeclarativeError> {
        let items = segmented_items(element)?;
        let selected = segmented_selected(element, items.len())?;
        let mut control = SegmentedControl::new(std::iter::empty::<String>());
        let owner = control.id();
        let items = items
            .into_iter()
            .map(|item| {
                let mut segment = crate::SegmentItem::new(item.label);
                if let Some(key) = item.key {
                    segment.id =
                        crate::SegmentId::from_uuid(uuid::Uuid::new_v5(&owner, key.as_bytes()));
                }
                segment.enabled = item.enabled;
                segment.icon = item.icon;
                segment.semantics_label = item.semantics_label;
                segment
            })
            .collect();
        control.set_segments(items);
        segmented_parameters(element, style)?.apply(&mut control);
        if let Some(selected) = selected {
            control.set_selected_index(selected);
        }
        if has_any_property(element, style, styles::supported_fields("SegmentedControl")) {
            let mut target =
                crate::SegmentedStyle::from_theme_size(&Theme::default(), control.size());
            styles::apply_segmented_style(element, style, &mut target)?;
            control.set_declarative_style(target);
        }
        Ok(control)
    }

    /// 解析标量／范围、刻度、提示和方向配置；初值由控件归一化，不模拟拖动。
    pub(super) fn build_slider(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Slider, DeclarativeError> {
        use crate::{SliderMark, SliderOrientation, SliderTooltipVisibility};
        let min = number(element, style, "min")?.unwrap_or(0.0);
        // 未指定 max 的既有 XML 仍使用归一化的 0..1 滑条范围。
        let max = number(element, style, "max")?.unwrap_or(1.0);
        if max <= min || !(max - min).is_finite() {
            return Err(build_error(
                element,
                "Slider max must be greater than min with a finite span",
            ));
        }
        let mut slider = Slider::new(min, max);
        let range = bool_property(element, style, "range")?.unwrap_or(false);
        slider.set_range(range);
        let vertical = bool_property(element, style, "vertical")?.unwrap_or(false);
        let orientation = match property(element, style, "orientation") {
            None if vertical => SliderOrientation::Vertical,
            None | Some("horizontal") => SliderOrientation::Horizontal,
            Some("vertical") => SliderOrientation::Vertical,
            Some(value) => {
                return Err(build_error(
                    element,
                    format!("Slider orientation must be horizontal or vertical, got '{value}'"),
                ));
            }
        };
        slider.set_orientation(orientation);
        slider.set_reverse(bool_property(element, style, "reverse")?.unwrap_or(false));
        slider.set_included(bool_property(element, style, "included")?.unwrap_or(true));
        let draggable = bool_property(element, style, "draggable-track")?.unwrap_or(false);
        if draggable && !range {
            return Err(build_error(
                element,
                "Slider draggable-track requires range=true",
            ));
        }
        slider.set_draggable_track(draggable);
        slider.set_dots(bool_property(element, style, "dots")?.unwrap_or(false));
        if let Some(raw) = property(element, style, "marks") {
            if raw.len() > 32_768
                || raw
                    .split(';')
                    .filter(|mark| !mark.trim().is_empty())
                    .count()
                    > 128
            {
                return Err(build_error(
                    element,
                    "Slider marks exceed 128 entries or 32 KiB",
                ));
            }
            let mut marks = Vec::new();
            let mut values = Vec::new();
            for entry in raw.split(';').filter(|mark| !mark.trim().is_empty()) {
                let (value, label) = entry.split_once(':').ok_or_else(|| {
                    build_error(
                        element,
                        "Slider marks must use value:label entries separated by semicolons",
                    )
                })?;
                let value = value
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|value| value.is_finite() && *value >= min && *value <= max)
                    .ok_or_else(|| {
                        build_error(
                            element,
                            format!("Slider mark '{value}' must be finite and within min..max"),
                        )
                    })?;
                if values.contains(&value) || label.len() > 256 {
                    return Err(build_error(
                        element,
                        "Slider marks require unique values and labels at most 256 bytes",
                    ));
                }
                values.push(value);
                marks.push(SliderMark::new(value, label.trim()));
            }
            slider.set_marks(marks);
        }
        match property(element, style, "step") {
            Some("null") => slider.set_marks_only(true),
            Some(_) => {
                let step = number(element, style, "step")?.unwrap();
                if step <= 0.0 {
                    return Err(build_error(
                        element,
                        "Slider step must be greater than zero or null",
                    ));
                }
                slider.set_step(Some(step));
            }
            None => {}
        }
        let range_start = number(element, style, "range-start")?;
        let range_end = number(element, style, "range-end")?;
        let value = property(element, style, "value");
        if range {
            let values = match (range_start, range_end, value) {
                (Some(start), Some(end), None) => [start, end],
                (None, None, Some(value)) => {
                    let parts: Vec<_> = value.split(',').collect();
                    if parts.len() != 2 {
                        return Err(build_error(
                            element,
                            "Range Slider value must contain exactly two numbers: start,end",
                        ));
                    }
                    let parse = |raw: &str| {
                        raw.trim()
                            .parse::<f32>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| {
                                build_error(
                                    element,
                                    "Range Slider endpoints must be finite numbers",
                                )
                            })
                    };
                    [parse(parts[0])?, parse(parts[1])?]
                }
                (None, None, None) => [min, max],
                _ => {
                    return Err(build_error(
                        element,
                        "Range Slider accepts either range-start and range-end together, or value=start,end",
                    ));
                }
            };
            if values[0] > values[1] {
                return Err(build_error(
                    element,
                    "Range Slider start must not exceed end",
                ));
            }
            slider.set_range_values(values);
        } else {
            if range_start.is_some() || range_end.is_some() {
                return Err(build_error(
                    element,
                    "range-start/range-end require range=true",
                ));
            }
            if let Some(value) = number(element, style, "value")? {
                slider.set_value(value);
            }
        }
        let tooltip = match property(element, style, "tooltip").unwrap_or("auto") {
            "auto" => SliderTooltipVisibility::Auto,
            "always" | "true" => SliderTooltipVisibility::Always,
            "false" | "hidden" => SliderTooltipVisibility::Hidden,
            value => {
                return Err(build_error(
                    element,
                    format!("Slider tooltip must be auto, always or false, got '{value}'"),
                ));
            }
        };
        slider.set_tooltip_visibility(tooltip);
        if let Some(format) = property(element, style, "tooltip-format") {
            if format.len() > 256 {
                return Err(build_error(
                    element,
                    "Slider tooltip-format exceeds 256 bytes",
                ));
            }
            slider.set_tooltip_format(format.to_owned());
        }
        slider.set_enabled(!bool_attribute(element, "disabled")?.unwrap_or(false));
        if has_any_property(element, style, styles::supported_fields("Slider")) {
            styles::apply_slider_style(element, style, slider.style_mut())?;
        }
        Ok(slider)
    }

    /// 解析已支持的开关配置并静默设置初始 Checked 状态。
    pub(super) fn build_switch(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Switch, DeclarativeError> {
        let mut control = Switch::new();
        switch_parameters(element, style)?.apply(&mut control);
        control.set_checked(bool_property(element, style, "checked")?.unwrap_or(false));
        control.set_enabled(!bool_attribute(element, "disabled")?.unwrap_or(false));
        if has_any_property(element, style, styles::supported_fields("Switch")) {
            let mut target = crate::SwitchStyle::from_theme_size(&Theme::default(), control.size());
            styles::apply_switch_style(element, style, &mut target)?;
            control.set_declarative_style(target);
        }
        Ok(control)
    }
}

#[cfg(test)]
mod author_parameter_tests {
    use super::*;

    fn build(source: &str) -> Result<BuildOutput, DeclarativeError> {
        UiDocument::parse(source)?.build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
    }

    #[test]
    fn switch_xml_literal_text_precedes_css_survives_theme_and_reset_restores_css() {
        let literal = "  token(no.such.token)  ";
        let registry = WidgetFactoryRegistry::new();
        let document = UiDocument::parse(&format!(r#"<Switch id="entry" checked-text="{literal}" unchecked-text="{literal}" semantics-label="{literal}"/>"#)).unwrap();
        let sheet = StyleSheet::parse("Switch { checked-text: CSS on; unchecked-text: CSS off; semantics-label: CSS name; on-color: token(color.accent); }").unwrap();
        registry.validate_author_properties(&document.root).unwrap();
        registry
            .validate_author_style(&document.root, &sheet.resolve(&document.root).unwrap())
            .unwrap();
        document.validate_authoring(&sheet, &registry).unwrap();
        let descriptor = registry.descriptor("Switch").unwrap();
        let (resolved, _, _) = super::super::layout_validation::resolve_layout(
            &document.root,
            &sheet,
            &Theme::default(),
            Some(&descriptor),
        )
        .unwrap();
        for field in ["checked-text", "unchecked-text", "semantics-label"] {
            assert_eq!(resolved.attribute(field), Some(literal));
        }
        let mut output = document.build(&sheet, &registry).unwrap();
        let id = output.id("entry").unwrap();
        for field in ["checked-text", "unchecked-text", "semantics-label"] {
            assert_eq!(
                output.style_source(id, field),
                StyleSource::Literal(literal.into())
            );
        }
        let mut scene = UiScene::from_boxed(output.take_root());
        for theme in [Theme::light(), Theme::dark()] {
            let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
            scene.set_theme(theme).unwrap();
            output.apply_theme_styles(&mut scene, patches);
            scene
                .with_widget(id, |widget| {
                    let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                    assert_eq!(control.checked_text(), literal);
                    assert_eq!(control.unchecked_text(), literal);
                    assert_eq!(control.semantics_label(), Some(literal));
                    assert_eq!(control.style().background_on, theme.palette.accent);
                })
                .unwrap();
        }
        // 作者重置只删除指定 XML 覆盖，恢复原 CSS 来源。
        for (field, expected) in [
            ("checked-text", "CSS on"),
            ("unchecked-text", "CSS off"),
            ("semantics-label", "CSS name"),
        ] {
            let mut reset = document.clone();
            reset.root.attributes.remove(field);
            reset.validate_authoring(&sheet, &registry).unwrap();
            let mut output = reset.build(&sheet, &registry).unwrap();
            let root = output.take_root();
            let control = root.as_any().downcast_ref::<Switch>().unwrap();
            let value = match field {
                "checked-text" => control.checked_text(),
                "unchecked-text" => control.unchecked_text(),
                "semantics-label" => control.semantics_label().unwrap(),
                _ => unreachable!(),
            };
            assert_eq!(value, expected);
            assert_eq!(document.root.attribute(field), Some(literal));
        }
        // 先检查长度预算再裁剪空白，不能把超预算的全空白 XML 值当成合法空值。
        for field in ["checked-text", "unchecked-text", "semantics-label"] {
            let invalid =
                UiDocument::parse(&format!("<Switch {field}=\"{}\"/>", " ".repeat(1025))).unwrap();
            assert!(invalid.build(&StyleSheet::default(), &registry).is_err());
            assert!(
                invalid
                    .validate_authoring(&StyleSheet::default(), &registry)
                    .is_err()
            );
        }
    }

    #[test]
    fn switch_xml_and_css_share_bounded_content_size_and_interaction_parameters() {
        let registry = WidgetFactoryRegistry::new();
        for css in [false, true] {
            let xml = if css {
                r#"<Switch id="entry" class="state" checked="true"/>"#
            } else {
                r#"<Switch id="entry" checked="true" size="small" loading="true" read-only="true" checked-text="  开启  " unchecked-text="关闭" checked-icon="cell/actions/save" unchecked-icon="none" semantics-label="通知开关" font-size="11" content-margin="4" content-gap="3" icon-size="10" disabled-opacity="0.4"/>"#
            };
            let sheet = if css {
                StyleSheet::parse(".state { size: small; loading: true; read-only: true; checked-text:   开启  ; unchecked-text: 关闭; checked-icon: cell/actions/save; unchecked-icon: none; semantics-label: 通知开关; font-size: 11; content-margin: 4; content-gap: 3; icon-size: 10; disabled-opacity: 0.4; }").unwrap()
            } else {
                StyleSheet::default()
            };
            let document = UiDocument::parse(xml).unwrap();
            registry.validate_author_properties(&document.root).unwrap();
            let resolved = sheet.resolve(&document.root).unwrap();
            registry
                .validate_author_style(&document.root, &resolved)
                .unwrap();
            let mut output = document.build(&sheet, &registry).unwrap();
            let root = output.take_root();
            let control = root.as_any().downcast_ref::<Switch>().unwrap();
            assert_eq!(control.size(), crate::SwitchSize::Small);
            assert_eq!(control.style().size, Vec2::new(28., 16.));
            assert_eq!(control.style().knob_size, 12.);
            assert_eq!(control.style().content_font_size, 11.);
            assert_eq!(control.style().content_margin, 4.);
            assert_eq!(control.style().content_gap, 3.);
            assert_eq!(control.style().icon_size, 10.);
            assert_eq!(control.style().disabled_opacity, 0.4);
            assert!(control.checked() && control.is_enabled());
            assert!(control.is_loading() && control.is_read_only());
            assert_eq!(control.checked_text().trim(), "开启");
            if !css {
                assert_eq!(control.checked_text(), "  开启  ");
            }
            assert_eq!(control.unchecked_text(), "关闭");
            assert!(control.checked_icon().is_some());
            assert!(control.unchecked_icon().is_none());
            assert_eq!(control.semantics().label.as_deref(), Some("通知开关"));
        }
    }

    #[test]
    fn switch_pure_and_runtime_parsers_reject_the_same_invalid_xml_and_css() {
        let registry = WidgetFactoryRegistry::new();
        for (name, value) in [
            ("size", "large"),
            ("size", "44 22"),
            ("loading", "1"),
            ("read-only", "TRUE"),
            ("checked-icon", "bad key"),
            ("unchecked-icon", "bad key"),
            ("knob-size", "-1"),
            ("content-margin", "-1"),
            ("icon-size", "NaN"),
            ("content-gap", "-1"),
            ("font-size", "0"),
            ("disabled-opacity", "1.1"),
            ("focus-ring-width", "-1"),
            ("focus-ring-gap", "-1"),
        ] {
            let xml = format!("<Switch {name}=\"{value}\"/>");
            assert!(build(&xml).is_err(), "runtime accepted {xml}");
            let doc = UiDocument::parse(&xml).unwrap();
            assert!(
                registry
                    .validate_author_properties(&doc.root)
                    .and_then(
                        |_| registry.validate_author_style(&doc.root, &ResolvedStyle::default())
                    )
                    .is_err(),
                "author accepted {xml}"
            );
            let sheet = StyleSheet::parse(&format!("Switch {{ {name}: {value}; }}")).unwrap();
            let doc = UiDocument::parse("<Switch/>").unwrap();
            assert!(
                doc.build(&sheet, &registry).is_err(),
                "runtime accepted CSS {name}: {value}"
            );
            assert!(
                registry
                    .validate_author_style(&doc.root, &sheet.resolve(&doc.root).unwrap())
                    .is_err(),
                "author accepted CSS {name}: {value}"
            );
        }
        for name in ["checked-text", "unchecked-text", "semantics-label"] {
            let value = "中".repeat(342);
            assert!(build(&format!("<Switch {name}=\"{value}\"/>")).is_err());
            let doc = UiDocument::parse("<Switch/>").unwrap();
            let sheet = StyleSheet::parse(&format!("Switch {{ {name}: {value}; }}")).unwrap();
            assert!(
                registry
                    .validate_author_style(&doc.root, &sheet.resolve(&doc.root).unwrap())
                    .is_err()
            );
        }
        for value in ["medium", "default", "small"] {
            assert!(build(&format!("<Switch size=\"{value}\"/>")).is_ok());
        }
    }

    #[test]
    fn switch_explicit_rust_style_before_first_theme_preparation_is_preserved() {
        let mut output = build(r#"<Switch id="entry"/>"#).unwrap();
        let id = output.id("entry").unwrap();
        let mut root = output.take_root();
        let control = root.as_any_mut().downcast_mut::<Switch>().unwrap();
        control.set_size(crate::SwitchSize::Small);
        let style = control.style_mut();
        style.size = Vec2::new(57., 25.);
        style.knob_size = 13.;
        style.background_on = Color32::from_rgb(19, 47, 83);
        let before = *style;
        let mut scene = UiScene::from_boxed(root);
        for theme in [Theme::light(), Theme::dark()] {
            let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
            scene.set_theme(theme).unwrap();
            output.apply_theme_styles(&mut scene, patches);
            scene
                .with_widget(id, |widget| {
                    let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                    assert_eq!(control.size(), crate::SwitchSize::Small);
                    assert_eq!(control.style(), &before);
                })
                .unwrap();
        }
    }

    #[test]
    fn switch_undeclared_runtime_configuration_survives_theme_and_css_reset_restores_defaults() {
        let mut output = build(r#"<Switch id="entry"/>"#).unwrap();
        let id = output.id("entry").unwrap();
        let mut scene = UiScene::from_boxed(output.take_root());
        scene
            .with_widget_mut(id, |widget| {
                let control = widget.as_any_mut().downcast_mut::<Switch>().unwrap();
                control.set_size(crate::SwitchSize::Small);
                control.set_loading(true);
                control.set_read_only(true);
                control.set_checked_text("Host text");
                control.set_semantics_label(Some("Host name".into()));
            })
            .unwrap();
        let patches = output
            .prepare_theme_styles(&scene, &Theme::light())
            .unwrap();
        scene.set_theme(Theme::light()).unwrap();
        output.apply_theme_styles(&mut scene, patches);
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert_eq!(control.size(), crate::SwitchSize::Small);
                assert_eq!(control.style().size, Vec2::new(28., 16.));
                assert_eq!(control.style().background_on, Theme::light().palette.accent);
                assert!(control.is_loading() && control.is_read_only());
                assert_eq!(control.checked_text(), "Host text");
                assert_eq!(control.semantics_label(), Some("Host name"));
            })
            .unwrap();
        output
            .update_style_field(
                &mut scene,
                id,
                "loading",
                StyleSource::Literal("true".into()),
            )
            .unwrap();
        output
            .update_style_field(&mut scene, id, "loading", StyleSource::Inherited)
            .unwrap();
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert!(!control.is_loading());
                assert!(control.is_read_only());
                assert_eq!(control.size(), crate::SwitchSize::Small);
                assert_eq!(control.checked_text(), "Host text");
            })
            .unwrap();
        scene
            .with_widget_mut(id, |widget| {
                let style = widget
                    .as_any_mut()
                    .downcast_mut::<Switch>()
                    .unwrap()
                    .style_mut();
                style.size = Vec2::new(51., 25.);
                style.background_on = Color32::from_rgb(10, 20, 30);
            })
            .unwrap();
        let patches = output.prepare_theme_styles(&scene, &Theme::dark()).unwrap();
        scene.set_theme(Theme::dark()).unwrap();
        output.apply_theme_styles(&mut scene, patches);
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert_eq!(control.style().size, Vec2::new(51., 25.));
                assert_eq!(control.style().background_on, Color32::from_rgb(10, 20, 30));
            })
            .unwrap();
    }

    #[test]
    fn switch_theme_and_in_place_css_updates_preserve_enum_and_custom_geometry_atomically() {
        let mut output =
            build(r#"<Switch id="entry" size="small" width="42" height="24" checked-text="开"/>"#)
                .unwrap();
        let id = output.id("entry").unwrap();
        let mut scene = UiScene::from_boxed(output.take_root());
        for theme in [Theme::light(), Theme::dark()] {
            let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
            scene.set_theme(theme).unwrap();
            output.apply_theme_styles(&mut scene, patches);
            scene
                .with_widget(id, |widget| {
                    let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                    assert_eq!(control.size(), crate::SwitchSize::Small);
                    assert_eq!(control.style().size, Vec2::new(42., 24.));
                    assert_eq!(control.style().knob_size, 12.);
                    assert_eq!(control.style().background_on, theme.palette.accent);
                    assert_eq!(control.checked_text(), "开");
                })
                .unwrap();
        }
        let before = scene
            .with_widget(id, |widget| {
                *widget.as_any().downcast_ref::<Switch>().unwrap().style()
            })
            .unwrap();
        assert!(
            output
                .update_style_field(&mut scene, id, "size", StyleSource::Literal("large".into()))
                .is_err()
        );
        scene
            .with_widget(id, |widget| {
                assert_eq!(
                    widget.as_any().downcast_ref::<Switch>().unwrap().style(),
                    &before
                )
            })
            .unwrap();
        output
            .update_style_field(
                &mut scene,
                id,
                "size",
                StyleSource::Literal("medium".into()),
            )
            .unwrap();
        scene
            .with_widget(id, |widget| {
                let control = widget.as_any().downcast_ref::<Switch>().unwrap();
                assert_eq!(control.size(), crate::SwitchSize::Medium);
                assert_eq!(control.style().size, Vec2::new(42., 24.));
                assert_eq!(control.style().knob_size, 18.);
            })
            .unwrap();
    }

    #[test]
    fn input_number_declarations_preserve_f64_values_bounds_and_real_step_actions() {
        for css in [false, true] {
            for (base, step, expected, min, max) in [
                (0.15_f64, 0.1_f64, 0.25_f64, -1.0_f64, 1.0_f64),
                (2e-18, 1e-18, 3e-18, -1e-17, 1e-17),
                (1e100, 1e99, 1.1e100, -2e100, 2e100),
            ] {
                let props = format!("value=\"{base}\" step=\"{step}\" min=\"{min}\" max=\"{max}\"");
                let source = if css {
                    "<InputNumber class=\"precise\"/>".to_owned()
                } else {
                    format!("<InputNumber {props}/>")
                };
                let styles = if css {
                    StyleSheet::parse(&format!(
                        ".precise {{ value: {base}; step: {step}; min: {min}; max: {max}; }}"
                    ))
                    .unwrap()
                } else {
                    StyleSheet::default()
                };
                let mut output = UiDocument::parse(&source)
                    .unwrap()
                    .build(&styles, &WidgetFactoryRegistry::new())
                    .unwrap();
                let root = output.take_root();
                let id = root.id();
                assert_eq!(
                    root.as_any()
                        .downcast_ref::<InputNumber>()
                        .unwrap()
                        .value()
                        .to_bits(),
                    base.to_bits()
                );
                let mut runtime = crate::UiRuntime::new(crate::UiScene::from_boxed(root));
                let size = Vec2::new(260.0, 50.0);
                runtime.update(size);
                let point = runtime
                    .scene()
                    .with_widget(id, |w| {
                        Vec2::new(w.bounds().max.x - 10.0, w.bounds().min.y + 8.0)
                    })
                    .unwrap();
                let mut collector = input::UiInputCollector::default();
                collector.pointer_moved(point);
                collector.primary_pressed();
                collector.primary_released();
                let frame =
                    runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.0));
                let actual = runtime
                    .scene()
                    .with_widget(id, |w| {
                        w.as_any().downcast_ref::<InputNumber>().unwrap().value()
                    })
                    .unwrap();
                assert_eq!(
                    actual.to_bits(),
                    expected.to_bits(),
                    "css={css}, base={base}, step={step}"
                );
                assert_eq!(
                    frame
                        .actions
                        .iter()
                        .filter(|a| a.kind == crate::UiActionKind::EditConfirmed)
                        .count(),
                    1
                );
                runtime.scene_mut().with_widget_mut(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<InputNumber>()
                        .unwrap()
                        .set_value(f64::MAX)
                });
                assert_eq!(
                    runtime
                        .scene()
                        .with_widget(id, |w| w
                            .as_any()
                            .downcast_ref::<InputNumber>()
                            .unwrap()
                            .value())
                        .unwrap()
                        .to_bits(),
                    max.to_bits()
                );
                runtime.scene_mut().with_widget_mut(id, |w| {
                    w.as_any_mut()
                        .downcast_mut::<InputNumber>()
                        .unwrap()
                        .set_value(-f64::MAX)
                });
                assert_eq!(
                    runtime
                        .scene()
                        .with_widget(id, |w| w
                            .as_any()
                            .downcast_ref::<InputNumber>()
                            .unwrap()
                            .value())
                        .unwrap()
                        .to_bits(),
                    min.to_bits()
                );
            }
        }
        for property in ["value", "step", "min", "max"] {
            for invalid in ["NaN", "inf", "-inf", "1e999"] {
                assert!(build(&format!("<InputNumber {property}=\"{invalid}\"/>")).is_err());
                let styles =
                    StyleSheet::parse(&format!(".precise {{ {property}: {invalid}; }}")).unwrap();
                assert!(
                    UiDocument::parse("<InputNumber class=\"precise\"/>")
                        .unwrap()
                        .build(&styles, &WidgetFactoryRegistry::new())
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn current_read_only_parameters_and_password_are_real() {
        let registry = WidgetFactoryRegistry::new();
        for tag in ["TextInput", "InputNumber"] {
            let descriptor = registry.descriptor(tag).unwrap();
            assert!(descriptor.properties.iter().any(|name| name == "read-only"));
            assert!(!descriptor.properties.iter().any(|name| name == "readonly"));
        }
        for value in [false, true] {
            let mut output = build(&format!(
                "<TextInput read-only=\"{value}\" password=\"true\" submit-on-blur=\"true\"/>"
            ))
            .unwrap();
            let root = output.take_root();
            let input = root.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.is_read_only(), value);
            assert!(input.is_password());
            let mut output = build(&format!("<InputNumber read-only=\"{value}\"/>")).unwrap();
            let root = output.take_root();
            let input = root.as_any().downcast_ref::<InputNumber>().unwrap();
            assert_eq!(input.is_read_only(), value);
        }
        assert!(build("<TextInput read-only=\"maybe\"/>").is_err());
        assert!(build("<InputNumber read-only=\"maybe\"/>").is_err());
        assert!(build("<TextInput password=\"maybe\"/>").is_err());
    }

    #[test]
    fn input_number_legacy_drag_snap_boolean_keeps_whole_step_behavior() {
        for (attribute, expected) in [
            ("", true),
            ("drag-snap-to-step=\"false\"", true),
            ("drag-snap-to-step=\"true\"", true),
        ] {
            let mut output = build(&format!(
                "<InputNumber {attribute} step=\"1\" value=\"12.5\"/>"
            ))
            .unwrap();
            let root = output.take_root();
            let input = root.as_any().downcast_ref::<InputNumber>().unwrap();
            assert_eq!(input.drag_snap_to_step(), expected);
            assert_eq!(input.value(), 12.5);
        }
        assert!(build("<InputNumber drag-snap-to-step=\"maybe\"/>").is_err());
    }

    #[test]
    fn text_input_contract_parses_size_variant_decorations_and_limits() {
        let mut output = build(r#"<TextInput id="entry" size="large" variant="filled" status="warning" text="A🔥中" prefix="https://" suffix=".com" prefix-icon="cell/navigation/search" suffix-icon="cell/actions/copy" allow-clear="true" show-count="true" max-length="0" count-max="3" count-mode="graphemes" password="true" password-reveal="true"/>"#).unwrap();
        let root = output.take_root();
        let input = root.as_any().downcast_ref::<TextInput>().unwrap();
        assert_eq!(input.size(), crate::TextInputSize::Large);
        assert_eq!(input.variant(), crate::TextInputVariant::Filled);
        assert_eq!(input.status(), crate::TextInputStatus::Warning);
        assert_eq!(input.style().min_size.y, 40.);
        assert_eq!(input.prefix(), Some("https://"));
        assert_eq!(input.suffix(), Some(".com"));
        assert!(input.prefix_icon().is_some() && input.suffix_icon().is_some());
        assert!(input.allow_clear() && input.show_count() && input.has_password_reveal());
        assert_eq!(input.max_length(), Some(0));
        assert_eq!(input.count_max(), Some(3));
        assert_eq!(input.count_mode(), crate::TextInputCountMode::Graphemes);
        assert_eq!(
            input.text(),
            "A🔥中",
            "host initial value must remain complete"
        );
    }

    #[test]
    fn text_input_invalid_values_are_rejected_by_runtime_and_pure_author_contracts() {
        let registry = WidgetFactoryRegistry::new();
        for (name, value) in [
            ("size", "huge"),
            ("variant", "flat"),
            ("status", "success"),
            ("count-mode", "bytes"),
            ("allow-clear", "maybe"),
            ("show-count", "1"),
            ("password-reveal", "yes"),
            ("password-visible", "yes"),
            ("max-length", "-1"),
            ("max-length", "1.5"),
            ("max-length", "+1"),
            ("max-length", "1px"),
            ("count-max", "NaN"),
            ("count-max", "184467440737095516160"),
            ("max-length", "4294967296"),
            ("prefix-icon", "bad key"),
        ] {
            let xml = format!("<TextInput {name}=\"{value}\"/>");
            let document = UiDocument::parse(&xml).unwrap();
            assert!(build(&xml).is_err(), "runtime accepted {xml}");
            assert!(
                registry.validate_author_properties(&document.root).is_err(),
                "author accepted {xml}"
            );
        }
        for name in [
            "multiline",
            "disabled",
            "read-only",
            "password",
            "submit-on-blur",
            "allow-clear",
            "show-count",
            "password-reveal",
            "password-visible",
        ] {
            for value in ["1", "0", "TRUE", "False", " true ", "yes", ""] {
                let xml = format!("<TextInput {name}=\"{value}\"/>");
                let document = UiDocument::parse(&xml).unwrap();
                assert!(build(&xml).is_err(), "runtime accepted {xml}");
                assert!(
                    registry.validate_author_properties(&document.root).is_err(),
                    "author accepted {xml}"
                );
            }
        }
        let descriptor = registry.descriptor("TextInput").unwrap();
        assert!(descriptor.actions.contains(&crate::UiActionKind::Cleared));
    }

    #[test]
    fn text_input_final_style_preserves_explicit_geometry_and_rejects_partial_updates() {
        let mut output = build(r##"<TextInput id="entry" size="large" variant="filled" width="220" height="27" padding="2 7" font-size="12" background="#123456" text="保留 A🔥中"/>"##).unwrap();
        let id = output.id("entry").unwrap();
        let mut scene = UiScene::from_boxed(output.take_root());
        let before = scene
            .with_widget(id, |w| {
                *w.as_any().downcast_ref::<TextInput>().unwrap().style()
            })
            .unwrap();
        assert_eq!(before.min_size, Vec2::new(220., 27.));
        assert_eq!(before.padding, Vec2::new(7., 2.));
        assert_eq!(
            before.background_filled,
            Color32::from_rgb(0x12, 0x34, 0x56)
        );
        assert!(
            output
                .update_style_field(&mut scene, id, "size", StyleSource::Literal("huge".into()))
                .is_err()
        );
        scene
            .with_widget(id, |w| {
                let input = w.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.style(), &before);
                assert_eq!(input.text(), "保留 A🔥中");
                assert_eq!(input.size(), crate::TextInputSize::Large);
            })
            .unwrap();
        output
            .update_style_field(
                &mut scene,
                id,
                "variant",
                StyleSource::Literal("underlined".into()),
            )
            .unwrap();
        scene
            .with_widget(id, |w| {
                let input = w.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.variant(), crate::TextInputVariant::Underlined);
                assert_eq!(input.style().min_size, Vec2::new(220., 27.));
                assert_eq!(input.style().padding, Vec2::new(7., 2.));
            })
            .unwrap();
    }

    #[test]
    fn text_input_theme_colors_do_not_schedule_layout_through_temporary_size_presets() {
        let mut output = build(r##"<TextInput id="entry" size="large" variant="filled" width="220" height="27" padding="2 7" font-size="12" text="保持输入状态"/>"##).unwrap();
        let scene = UiScene::from_boxed(output.take_root());
        let mut runtime = crate::UiRuntime::new(scene);
        let size = Vec2::new(300., 80.);
        runtime.update(size);
        assert_eq!(runtime.update(size).timings.layout_passes, 0);
        for theme in [Theme::light(), Theme::dark()] {
            let prepared = output
                .prepare_theme_update(runtime.scene(), &theme)
                .unwrap();
            output.apply_theme_update(runtime.scene_mut(), prepared);
            assert_eq!(
                runtime.update(size).timings.layout_passes,
                0,
                "only final colors changed; no transient preset may force Layout"
            );
        }
    }

    #[test]
    fn author_visual_fields_apply_and_reject_fake_values() {
        let mut output =
            build(r#"<Label text="login" text-align="center" font-weight="600"/>"#).unwrap();
        let root = output.take_root();
        let label = root.as_any().downcast_ref::<Label>().unwrap();
        assert_eq!(label.style().font_weight, crate::FontWeight::SEMIBOLD);
        assert_eq!(
            label.style().text_align,
            crate::widgets::HorizontalAlignment::Center
        );
        for kind in ["primary", "secondary", "text"] {
            let mut output = build(&format!(
                "<Button type=\"{kind}\" font-weight=\"semibold\"/>"
            ))
            .unwrap();
            let root = output.take_root();
            let button = root.as_any().downcast_ref::<Button>().unwrap();
            assert_eq!(button.style().font_weight, crate::FontWeight::SEMIBOLD);
            if kind == "primary" {
                assert_eq!(
                    button.style().normal.background,
                    Theme::default().palette.accent
                );
            }
            if kind == "text" {
                assert!(button.style().normal.border_color.is_none());
            }
        }
        assert!(build("<Button type=\"fake\"/>").is_err());
        assert!(build("<Button type=\"default\"/>").is_ok());
        assert!(build("<Label text-align=\"justify\"/>").is_err());
        assert!(build("<Label font-weight=\"900\"/>").is_err());
        let mut output = build(r##"<TextInput disabled="true" background="#ff0000" background-disabled="#112233" text-disabled="#445566" font-weight="600"/>"##).unwrap();
        let root = output.take_root();
        let input = root.as_any().downcast_ref::<TextInput>().unwrap();
        assert!(!input.is_enabled());
        assert_eq!(
            input.style().background_disabled,
            Color32::from_rgb(0x11, 0x22, 0x33)
        );
        assert_eq!(input.style().font_weight, crate::FontWeight::SEMIBOLD);
    }
    #[test]
    fn button_semantic_options_parse_and_validate() {
        let mut output = build(r#"<Button type="dashed" size="small" shape="round" icon-placement="end" danger="true" ghost="true" block="true" loading="true" disabled="true" semantics-label="保存"/>"#).unwrap();
        let root = output.take_root();
        let button = root.as_any().downcast_ref::<Button>().unwrap();
        assert_eq!(button.kind(), crate::widgets::ButtonKind::Dashed);
        assert_eq!(button.size(), crate::widgets::ButtonSize::Small);
        assert_eq!(button.shape(), crate::widgets::ButtonShape::Round);
        assert_eq!(
            button.icon_placement(),
            crate::widgets::ButtonIconPlacement::End
        );
        assert!(
            button.is_danger() && button.is_ghost() && button.is_block() && button.is_loading()
        );
        assert!(!button.is_enabled());
        for xml in [
            r#"<Button size="huge"/>"#,
            r#"<Button shape="square"/>"#,
            r#"<Button icon-placement="top"/>"#,
            r#"<Button loading="maybe"/>"#,
        ] {
            assert!(build(xml).is_err(), "{xml}");
        }
    }

    #[test]
    fn button_variant_updates_and_inheritance_keep_identity_and_theme() {
        let mut output =
            build(r#"<Button id="login" text="login" type="primary" font-weight="600"/>"#).unwrap();
        let id = output.id("login").unwrap();
        let mut root = Panel::new();
        let mut holder = SizeBox::new();
        holder.set_child(output.take_root());
        root.push(holder);
        let mut scene = UiScene::new(root);
        scene.update(Vec2::new(300., 100.), Default::default());
        output
            .update_style_field(&mut scene, id, "type", StyleSource::Literal("text".into()))
            .unwrap();
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Button>()
                .unwrap()
                .style()
                .kind),
            Some(crate::widgets::ButtonKind::Text)
        );
        output
            .update_style_field(&mut scene, id, "type", StyleSource::Inherited)
            .unwrap();
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Button>()
                .unwrap()
                .style()
                .kind),
            Some(crate::widgets::ButtonKind::Secondary)
        );
        output
            .update_style_field(&mut scene, id, "font-weight", StyleSource::Inherited)
            .unwrap();
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Button>()
                .unwrap()
                .style()
                .font_weight),
            Some(crate::FontWeight::REGULAR)
        );
        output
            .update_style_field(
                &mut scene,
                id,
                "type",
                StyleSource::Literal("primary".into()),
            )
            .unwrap();
        let theme = Theme::light();
        let patches = output.prepare_theme_styles(&scene, &theme).unwrap();
        output.apply_theme_styles(&mut scene, patches);
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Button>()
                .unwrap()
                .style()
                .normal
                .background),
            Some(theme.palette.accent)
        );
    }
    #[test]
    fn numeric_author_fields_share_finite_and_range_validation() {
        for tag in ["Label", "Button", "TextInput"] {
            for value in ["NaN", "inf", "-1", "0"] {
                assert!(
                    build(&format!("<{tag} font-size=\"{value}\"/>")).is_err(),
                    "{tag} {value}"
                );
            }
            for property in ["border-width", "corner-radius", "padding"] {
                // Label 不支持 corner-radius，也不对外登记该属性。
                if tag == "Label" && property == "corner-radius" {
                    continue;
                }
                assert!(
                    build(&format!("<{tag} {property}=\"-1\"/>")).is_err(),
                    "{tag} {property}"
                );
            }
        }
        assert!(build("<Frame border-width=\"-1\"><Label/></Frame>").is_err());
        assert!(build("<Frame padding=\"NaN\"><Label/></Frame>").is_err());
    }
    #[test]
    fn supported_style_query_reports_actual_owner_contract() {
        let registry = WidgetFactoryRegistry::new();
        let label = registry.supported_style_fields("Label").unwrap();
        assert!(label.contains(&"text-align".into()) && label.contains(&"font-weight".into()));
        let button = registry.supported_style_fields("Button").unwrap();
        assert!(button.contains(&"type".into()));
        assert!(!button.contains(&"font-family".into()));
        assert_eq!(
            registry.descriptor("Button").unwrap().style_properties,
            button
        );
        assert!(registry.supported_style_fields("Unknown").is_none());
    }
}

/// 将声明式十二方位解析到共享浮层定位枚举。
fn parse_tooltip_placement(value: &str) -> Option<crate::TooltipPlacement> {
    use crate::TooltipPlacement::*;
    Some(match value {
        "top" => Top,
        "topLeft" | "top-left" => TopLeft,
        "topRight" | "top-right" => TopRight,
        "bottom" => Bottom,
        "bottomLeft" | "bottom-left" => BottomLeft,
        "bottomRight" | "bottom-right" => BottomRight,
        "left" => Left,
        "leftTop" | "left-top" => LeftTop,
        "leftBottom" | "left-bottom" => LeftBottom,
        "right" => Right,
        "rightTop" | "right-top" => RightTop,
        "rightBottom" | "right-bottom" => RightBottom,
        _ => return None,
    })
}

#[cfg(feature = "descriptions")]
pub(super) struct DescriptionsParameters {
    title: String,
    column: usize,
    responsive: Vec<(f32, usize)>,
    layout: DescriptionLayout,
    size: DescriptionSize,
    bordered: bool,
    colon: bool,
    enabled: bool,
}
/// 运行构建与纯作者验证共用结构及参数检查；不创建控件或字体。
#[cfg(feature = "descriptions")]
pub(super) fn descriptions_parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<DescriptionsParameters, DeclarativeError> {
    let err = |message: &str| build_error(element, message);
    let title = property(element, style, "title").unwrap_or("").to_owned();
    let column = property(element, style, "column")
        .unwrap_or("3")
        .parse::<usize>()
        .map_err(|_| err("Descriptions column must be an integer in 1..64"))?;
    if column == 0 || column > Descriptions::MAX_COLUMNS {
        return Err(err("Descriptions column must be in 1..64"));
    }
    let mut responsive = vec![];
    if let Some(raw) = property(element, style, "responsive-columns") {
        if raw.is_empty() {
            return Err(err("Descriptions responsive-columns cannot be empty"));
        }
        for part in raw.split(',') {
            let Some((width, count)) = part.trim().split_once(':') else {
                return Err(err(
                    "Descriptions responsive-columns must use width:column pairs",
                ));
            };
            let w = width
                .trim()
                .parse::<f32>()
                .map_err(|_| err("invalid responsive width"))?;
            let c = count
                .trim()
                .parse::<usize>()
                .map_err(|_| err("invalid responsive column"))?;
            if !w.is_finite()
                || w < 0.
                || c == 0
                || c > Descriptions::MAX_COLUMNS
                || responsive.last().is_some_and(|(old, _)| w <= *old)
            {
                return Err(err(
                    "Descriptions responsive columns must have finite increasing widths and valid counts",
                ));
            }
            responsive.push((w, c));
            if responsive.len() > 16 {
                return Err(err(
                    "Descriptions supports at most 16 responsive breakpoints",
                ));
            }
        }
        if responsive[0].0 != 0. {
            return Err(err("Descriptions responsive columns must start at 0"));
        }
    }
    let layout = match property(element, style, "layout").unwrap_or("horizontal") {
        "horizontal" => DescriptionLayout::Horizontal,
        "vertical" => DescriptionLayout::Vertical,
        _ => return Err(err("Descriptions layout must be horizontal or vertical")),
    };
    let size = match property(element, style, "size").unwrap_or("large") {
        "large" => DescriptionSize::Large,
        "medium" => DescriptionSize::Medium,
        "small" => DescriptionSize::Small,
        _ => return Err(err("Descriptions size must be large, medium or small")),
    };
    if title.len() > Descriptions::MAX_LABEL_BYTES {
        return Err(err("Descriptions title budget exceeded"));
    }
    let mut count = 0;
    let mut extra = false;
    let mut keys = HashSet::new();
    let mut bytes = title.len();
    for item in &element.children {
        if item.tag == "Extra" {
            if extra
                || item.children.len() != 1
                || !item.attributes.is_empty()
                || !item.text.trim().is_empty()
            {
                return Err(build_error(
                    item,
                    "Descriptions accepts one Extra with exactly one Widget",
                ));
            }
            extra = true;
            continue;
        }
        if item.tag != "DescriptionItem" {
            return Err(build_error(
                item,
                "Descriptions children must be DescriptionItem or Extra",
            ));
        }
        count += 1;
        if count > Descriptions::MAX_ITEMS {
            return Err(build_error(item, "Descriptions item budget exceeded"));
        }
        for field in item.attributes.keys() {
            if !matches!(field.as_str(), "key" | "label" | "text" | "span") {
                return Err(build_error(
                    item,
                    format!("unsupported DescriptionItem attribute '{field}'"),
                ));
            }
        }
        let key = item
            .attribute("key")
            .ok_or_else(|| build_error(item, "DescriptionItem requires key"))?;
        let label = item.attribute("label").unwrap_or("");
        if key.is_empty() || !keys.insert(key) {
            return Err(build_error(
                item,
                "DescriptionItem key must be nonempty and unique",
            ));
        }
        if key.len() > Descriptions::MAX_LABEL_BYTES || label.len() > Descriptions::MAX_LABEL_BYTES
        {
            return Err(build_error(
                item,
                "DescriptionItem label/key budget exceeded",
            ));
        }
        let text = item.attribute("text");
        if !item.text.trim().is_empty()
            || (text.is_some() && !item.children.is_empty())
            || (text.is_none() && item.children.len() != 1)
        {
            return Err(build_error(
                item,
                "DescriptionItem requires text or exactly one Widget child",
            ));
        }
        bytes = bytes.saturating_add(key.len() + label.len() + text.map_or(0, str::len));
        if bytes > Descriptions::MAX_TEXT_BYTES {
            return Err(build_error(item, "Descriptions text budget exceeded"));
        }
        description_span(item)?;
    }
    Ok(DescriptionsParameters {
        title,
        column,
        responsive,
        layout,
        size,
        bordered: bool_property(element, style, "bordered")?.unwrap_or(false),
        colon: bool_property(element, style, "colon")?.unwrap_or(true),
        enabled: !bool_property(element, style, "disabled")?.unwrap_or(false),
    })
}
#[cfg(feature = "descriptions")]
fn description_span(item: &UiElement) -> Result<DescriptionSpan, DeclarativeError> {
    match item.attribute("span").unwrap_or("1") {
        "filled" => Ok(DescriptionSpan::Filled),
        raw => {
            let n = raw.parse::<usize>().map_err(|_| {
                build_error(item, "DescriptionItem span must be an integer or filled")
            })?;
            if n == 0 || n > Descriptions::MAX_COLUMNS {
                return Err(build_error(item, "DescriptionItem span must be in 1..64"));
            }
            Ok(DescriptionSpan::Columns(n))
        }
    }
}

#[cfg(feature = "descriptions")]
impl Builder<'_> {
    /// 构建真实保留的详情内容树；全部配置验证成功才挂载条目。
    pub(super) fn build_descriptions(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Descriptions, DeclarativeError> {
        let p = descriptions_parameters(element, style)?;
        let mut control = Descriptions::new();
        control
            .set_title(p.title)
            .map_err(|e| build_error(element, e.to_string()))?;
        control
            .set_column(p.column)
            .map_err(|e| build_error(element, e.to_string()))?;
        control
            .set_responsive_columns(p.responsive)
            .map_err(|e| build_error(element, e.to_string()))?;
        control.set_layout(p.layout);
        control.set_size(p.size);
        control.set_bordered(p.bordered);
        control.set_colon(p.colon);
        control.set_enabled(p.enabled);
        let mut items = vec![];
        for item in &element.children {
            if item.tag == "Extra" {
                control
                    .set_extra(Some(self.build_element(&item.children[0])?))
                    .map_err(|e| build_error(item, e.to_string()))?;
                continue;
            }
            let mut value = if let Some(text) = item.attribute("text") {
                DescriptionItem::text(
                    item.attribute("key").unwrap(),
                    item.attribute("label").unwrap_or(""),
                    text,
                )
            } else {
                DescriptionItem::new(
                    item.attribute("key").unwrap(),
                    item.attribute("label").unwrap_or(""),
                    self.build_element(&item.children[0])?,
                )
            };
            value
                .set_span(description_span(item)?)
                .map_err(|e| build_error(item, e.to_string()))?;
            items.push(value);
        }
        control
            .set_items(items)
            .map_err(|e| build_error(element, e.to_string()))?;
        if has_any_property(element, style, styles::supported_fields("Descriptions")) {
            let mut target = *control.style();
            styles::apply_descriptions_style(element, style, &mut target)?;
            control.set_declarative_style(target);
        }
        Ok(control)
    }
}

/// 作者验证与运行构建共用数据解析，不创建Widget或加载图标资源。
pub(super) fn validate_context_menu_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
    strict_segmented_bool(element.attribute("open"), element, "ContextMenu open")?;
    strict_segmented_bool(
        element.attribute("global-overlay"),
        element,
        "ContextMenu global-overlay",
    )?;
    context_menu_items(element, uuid::Uuid::nil()).map(|_| ())
}
fn context_menu_items(
    element: &UiElement,
    owner: uuid::Uuid,
) -> Result<Vec<ContextMenuItem>, DeclarativeError> {
    fn parse(
        children: &[UiElement],
        owner: uuid::Uuid,
        depth: usize,
        path: &str,
        count: &mut usize,
        bytes: &mut usize,
    ) -> Result<Vec<ContextMenuItem>, DeclarativeError> {
        if depth > ContextMenu::MAX_DEPTH {
            return Err(DeclarativeError::Build {
                tag: "ContextMenu".into(),
                message: "menu depth exceeds budget".into(),
            });
        }
        let mut result = Vec::new();
        for (index, element) in children.iter().enumerate() {
            *count = count.saturating_add(1);
            if *count > ContextMenu::MAX_ITEMS {
                return Err(build_error(element, "menu item count exceeds budget"));
            }
            if element.tag != "MenuItem" {
                return Err(build_error(
                    element,
                    "ContextMenu only accepts MenuItem data",
                ));
            }
            for name in element.attributes.keys() {
                if !matches!(
                    name.as_str(),
                    "key"
                        | "label"
                        | "disabled"
                        | "icon-ref"
                        | "kind"
                        | "checked"
                        | "group"
                        | "danger"
                        | "shortcut"
                ) {
                    return Err(build_error(
                        element,
                        format!("unsupported MenuItem property {name}"),
                    ));
                }
            }
            reject_item_binding(element)?;
            let label = element
                .attribute("label")
                .filter(|s| !s.is_empty())
                .unwrap_or(element.text.as_str());
            let key = element.attribute("key");
            if key.is_some_and(|s| s.trim().is_empty() || s.len() > 4096) || label.len() > 4096 {
                return Err(build_error(element, "invalid menu text/key budget"));
            }
            *bytes = bytes
                .saturating_add(label.len())
                .saturating_add(key.map_or(0, str::len));
            if *bytes > ContextMenu::MAX_TEXT_BYTES {
                return Err(build_error(element, "menu text exceeds budget"));
            }
            let item_path = format!("{path}/{index}");
            let identity = key.map_or_else(|| format!("path:{item_path}"), |s| format!("key:{s}"));
            let mut item = ContextMenuItem::new(label);
            item.id = uuid::Uuid::new_v5(&owner, identity.as_bytes());
            item.key = key.map(str::to_owned);
            let checked =
                strict_segmented_bool(element.attribute("checked"), element, "MenuItem checked")?;
            let group = element.attribute("group");
            item.kind = match element.attribute("kind").unwrap_or("command") {
                "command" => crate::MenuItemKind::Command,
                "separator" => crate::MenuItemKind::Separator,
                "group" => crate::MenuItemKind::GroupHeading,
                "checkbox" => crate::MenuItemKind::Checkbox { checked },
                "radio" => crate::MenuItemKind::Radio {
                    group: group
                        .ok_or_else(|| build_error(element, "radio item requires group"))?
                        .to_owned(),
                    checked,
                },
                _ => return Err(build_error(element, "unknown MenuItem kind")),
            };
            if element.attribute("checked").is_some()
                && !matches!(
                    item.kind,
                    crate::MenuItemKind::Checkbox { .. } | crate::MenuItemKind::Radio { .. }
                )
            {
                return Err(build_error(element, "checked requires checkbox/radio kind"));
            }
            if group.is_some() && !matches!(item.kind, crate::MenuItemKind::Radio { .. }) {
                return Err(build_error(element, "group requires radio kind"));
            }
            item.danger =
                strict_segmented_bool(element.attribute("danger"), element, "MenuItem danger")?;
            item.shortcut = element.attribute("shortcut").map(str::to_owned);

            item.enabled = !strict_segmented_bool(
                element.attribute("disabled"),
                element,
                "MenuItem disabled",
            )?;
            item.icon = match element.attribute("icon-ref") {
                None | Some("" | "none") => None,
                Some(value) => parse_icon_reference(value, element, "icon-ref")?,
            };
            if !element.children.is_empty() {
                item.children = parse(
                    &element.children,
                    owner,
                    depth + 1,
                    &item_path,
                    count,
                    bytes,
                )?;
            }
            result.push(item);
        }
        Ok(result)
    }
    let mut count = 0;
    let mut bytes = 0;
    let items = parse(&element.children, owner, 1, "", &mut count, &mut bytes)?;
    ContextMenu::validate_item_tree(&items).map_err(|e| build_error(element, e.to_string()))?;
    Ok(items)
}
