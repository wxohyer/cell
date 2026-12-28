use super::super::*;
use super::{bounded_segmented_text, strict_segmented_bool};

/// 构建与原地主题更新共用的非值配置；换肤不重放当前选择或 Item 身份。
pub(in crate::declarative::builder) struct SegmentedParameters {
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
    pub(in crate::declarative::builder) fn inherit_undeclared(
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
    pub(in crate::declarative::builder) fn apply(self, control: &mut SegmentedControl) {
        control.set_size(self.size);
        control.set_orientation(self.orientation);
        control.set_shape(self.shape);
        control.set_block(self.block);
        control.set_enabled(!self.disabled);
        control.set_semantics_label(self.semantics_label);
    }
}

/// 解析尺寸、方向、形状、block 和禁用等配置；选择与条目身份另行管理。
pub(in crate::declarative::builder) fn segmented_parameters(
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
pub(in crate::declarative::builder) fn validate_segmented_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
    segmented_parameters(element, &ResolvedStyle::default())?;
    let items = segmented_items(element)?;
    segmented_selected(element, items.len())?;
    Ok(())
}

/// 真实构建与无字体作者校验共用的开关参数解析结果。
pub(in crate::declarative::builder) struct SwitchParameters {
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
    pub(in crate::declarative::builder) fn inherit_undeclared(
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
    pub(in crate::declarative::builder) fn apply(self, control: &mut Switch) {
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
pub(in crate::declarative::builder) fn switch_parameters(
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
    let fallback_text = {
        let attr_text = property(element, style, "text").unwrap_or("");
        if !attr_text.is_empty() {
            attr_text.to_owned()
        } else {
            element_text(element)
        }
    };
    if fallback_text.len() > 1024 {
        return Err(build_error(element, "text exceeds 1024 UTF-8 bytes"));
    }
    let checked_text = if property(element, style, "checked-text").is_some() {
        text("checked-text")?
    } else {
        fallback_text.clone()
    };
    let unchecked_text = if property(element, style, "unchecked-text").is_some() {
        text("unchecked-text")?
    } else {
        fallback_text
    };
    Ok(SwitchParameters {
        size,
        loading: boolean("loading")?,
        read_only: boolean("read-only")?,
        checked_text,
        unchecked_text,
        checked_icon: icon("checked-icon")?,
        unchecked_icon: icon("unchecked-icon")?,
        semantics_label: property(element, style, "semantics-label")
            .map(|_| text("semantics-label"))
            .transpose()?,
    })
}

/// 复用开关配置解析检查作者属性，避免作者校验与运行工厂出现不同语法。
pub(in crate::declarative::builder) fn validate_switch_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
    switch_parameters(element, &ResolvedStyle::default())?;
    bool_property(element, &ResolvedStyle::default(), "checked")?;
    bool_attribute(element, "disabled")?;
    Ok(())
}

/// 解析可选长度限制，拒绝不符合预算的整数；未声明返回 None。
pub(in crate::declarative::builder) fn text_input_limit(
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
pub(super) fn text_input_bool(
    element: &UiElement,
    name: &str,
) -> Result<Option<bool>, DeclarativeError> {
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
pub(in crate::declarative::builder) fn validate_text_input_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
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

impl Builder<'_> {
    /// 按类型、尺寸、图标及状态构建按钮；只配置初态，不触发 Activated。
    pub(in crate::declarative::builder) fn build_button(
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
        if let Some(value) = property(element, style, "text-align") {
            button.set_text_align(match value {
                "left" => crate::widgets::HorizontalAlignment::Left,
                "center" => crate::widgets::HorizontalAlignment::Center,
                "right" => crate::widgets::HorizontalAlignment::Right,
                _ => {
                    return Err(build_error(
                        element,
                        "Button text-align supports left, center or right",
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
    pub(in crate::declarative::builder) fn build_checkbox(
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
    pub(in crate::declarative::builder) fn build_radio_button(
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
    pub(in crate::declarative::builder) fn build_radio_group(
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
        if let Some(value) = property(element, style, "value")
            && !group.set_value(Some(crate::UiSelectionKey::Text(value.to_owned())))
        {
            return Err(build_error(
                element,
                "RadioGroup value must name an existing Item key",
            ));
        }
        Ok(group)
    }

    /// 解析数值、精度、前后缀和编辑配置；程序初始值不产生 Submitted。
    pub(in crate::declarative::builder) fn build_input_number(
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
    pub(in crate::declarative::builder) fn build_text_input(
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
    pub(in crate::declarative::builder) fn build_auto_complete(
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

    /// 解析稳定 value 候选并设置单值选择；显示 label 不充当绑定身份。
    pub(in crate::declarative::builder) fn build_select(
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
        select.apply_theme(self.theme);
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

    /// 解析唯一 Item 身份及初始选择，配置外观但不生成用户选择事件。
    pub(in crate::declarative::builder) fn build_segmented(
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
    pub(in crate::declarative::builder) fn build_slider(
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
                if let Some(step) = number(element, style, "step")? {
                    if step <= 0.0 {
                        return Err(build_error(
                            element,
                            "Slider step must be greater than zero or null",
                        ));
                    }
                    slider.set_step(Some(step));
                }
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
    pub(in crate::declarative::builder) fn build_switch(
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
