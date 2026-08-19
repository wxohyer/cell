//! 声明式节点构建器：把 XML/CSS 节点实例化为 EUI Widget 树。
//!
//! 构建阶段同时登记字符串 id、模型绑定和命令名称，运行时可据此完成
//! ViewModel 与控件之间的同步，而不需要把业务逻辑写进 XML。

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use math::{Color32, CornerRadii, Stroke, SvgIcon, SvgIconOptions, Vec2};

use crate::{
    Frame, Margin,
    layout::{
        Canvas, DockItem, DockPanel, DockSize, GridPanel, HBox, Panel, SizeBox, UniformGridPanel,
        VBox,
    },
    widgets::{
        Badge, BadgeRibbon, BadgeRibbonPlacement, BadgeRibbonStyle, BadgeSize, BadgeStatus,
        BadgeStyle, Button, ButtonStyle, ButtonVisual, Collapse, CollapseIconMode, CollapseItem,
        CollapseSize, CollapseTrigger, ColorFormat, ColorPicker, DatePicker, DateValue, Dropdown,
        DropdownPlacement, DropdownTrigger, FrameContainer, Icon, InputNumber, InputNumberEvent,
        Inspector, InspectorStyle, Label, LabelStyle, ListItem, ListView, ListViewStyle, Menu,
        MenuEntry, MenuMode, Message, MessageConfig, MessageKind, NavigationMenuGroup,
        NavigationMenuItem, NavigationSubMenu, RetainerPanel, SegmentedControl, SegmentedEvent,
        Select, SelectOption, Slider, Switch, SwitchEvent, TabView, TextInput, TimePicker,
        TimeValue, TreeNode, TreeView, TreeViewStyle, UiActionKind, UiFrame, UiScene, Widget,
        WidgetId, WidgetRef,
    },
};

use super::{DeclarativeError, ResolvedStyle, StyleSheet, UiDocument, UiElement};

type Factory = dyn Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError>;
type BuiltinFactory =
    for<'a> fn(&mut Builder<'a>, &UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError>;

#[derive(Clone, Copy)]
struct BuiltinFactoryDescriptor {
    build: BuiltinFactory,
    default_binding: Option<BindingProperty>,
    schema: BuiltinSchema,
}

#[derive(Clone, Copy)]
struct BuiltinSchema {
    properties: &'static [&'static str],
    style_properties: &'static [&'static str],
    actions: &'static [UiActionKind],
    child_policy: WidgetChildPolicy,
}

/// Declarative child topology accepted by a widget descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WidgetChildPolicy {
    None,
    OptionalSingle,
    Multiple,
    KeyedMultiple,
}

/// Queryable declarative contract used by editors, validators and documentation tools.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WidgetDescriptor {
    pub tag: String,
    pub default_binding: Option<BindingProperty>,
    pub properties: Vec<String>,
    pub style_properties: Vec<String>,
    pub actions: Vec<UiActionKind>,
    pub child_policy: WidgetChildPolicy,
    pub builtin: bool,
}

impl WidgetDescriptor {
    pub fn custom(tag: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            default_binding: None,
            properties: Vec::new(),
            style_properties: Vec::new(),
            actions: Vec::new(),
            child_policy: WidgetChildPolicy::None,
            builtin: false,
        }
    }
}

struct CustomFactoryDescriptor {
    build: Box<Factory>,
    schema: WidgetDescriptor,
}

/// XML 标签到控件构造器的统一注册表。
///
/// 内置控件和应用自定义叶子控件共用同一个查询入口；内置描述还携带默认
/// 绑定属性，避免构建器、绑定器分别维护重复的标签列表。
pub struct WidgetFactoryRegistry {
    builtins: HashMap<&'static str, BuiltinFactoryDescriptor>,
    custom: HashMap<String, CustomFactoryDescriptor>,
}

impl Default for WidgetFactoryRegistry {
    fn default() -> Self {
        let mut registry = Self {
            builtins: HashMap::new(),
            custom: HashMap::new(),
        };
        registry.register_builtins();
        registry
    }
}

impl WidgetFactoryRegistry {
    /// Creates a registry containing every EUI built-in descriptor.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<F>(&mut self, tag: impl Into<String>, factory: F)
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let tag = tag.into();
        self.register_descriptor(WidgetDescriptor::custom(tag), factory);
    }

    /// Registers a custom factory together with its editor/validation schema.
    pub fn register_descriptor<F>(&mut self, mut descriptor: WidgetDescriptor, factory: F)
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        descriptor.builtin = false;
        self.custom.insert(
            descriptor.tag.clone(),
            CustomFactoryDescriptor {
                build: Box::new(factory),
                schema: descriptor,
            },
        );
    }

    /// Returns whether a built-in or custom factory owns this tag.
    pub fn contains(&self, tag: &str) -> bool {
        self.builtins.contains_key(tag) || self.custom.contains_key(tag)
    }

    /// Returns the complete declarative contract for one registered tag.
    pub fn descriptor(&self, tag: &str) -> Option<WidgetDescriptor> {
        if let Some(descriptor) = self.builtins.get(tag) {
            return Some(descriptor.schema.to_public(tag, descriptor.default_binding));
        }
        self.custom.get(tag).map(|entry| entry.schema.clone())
    }

    /// Returns every registered descriptor in deterministic tag order.
    pub fn descriptors(&self) -> Vec<WidgetDescriptor> {
        let mut descriptors = self
            .builtins
            .keys()
            .copied()
            .chain(self.custom.keys().map(String::as_str))
            .filter_map(|tag| self.descriptor(tag))
            .collect::<Vec<_>>();
        descriptors.sort_by(|left, right| left.tag.cmp(&right.tag));
        descriptors
    }

    fn builtin(&self, tag: &str) -> Option<BuiltinFactoryDescriptor> {
        self.builtins.get(tag).copied()
    }

    fn build_custom(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Option<WidgetRef>, DeclarativeError> {
        self.custom
            .get(&element.tag)
            .map(|descriptor| (descriptor.build)(element, style))
            .transpose()
    }

    fn add_builtin(
        &mut self,
        tag: &'static str,
        default_binding: Option<BindingProperty>,
        build: BuiltinFactory,
    ) {
        self.builtins.insert(
            tag,
            BuiltinFactoryDescriptor {
                build,
                default_binding,
                schema: builtin_schema(tag),
            },
        );
    }

    fn register_builtins(&mut self) {
        use BindingProperty::{Checked, Selected, Text, Value};

        macro_rules! builtin {
            ($tag:literal, $binding:expr, $method:ident) => {
                self.add_builtin($tag, $binding, |builder, element, style| {
                    Ok(Box::new(builder.$method(element, style)?))
                });
            };
        }

        builtin!("Panel", None, build_panel);
        builtin!("DockPanel", None, build_dock);
        builtin!("VBox", None, build_vbox);
        builtin!("HBox", None, build_hbox);
        builtin!("GridPanel", None, build_grid);
        builtin!("UniformGridPanel", None, build_uniform_grid);
        builtin!("SizeBox", None, build_size_box);
        builtin!("Frame", None, build_frame);
        builtin!("FrameContainer", None, build_frame);
        self.add_builtin("Retainer", None, |builder, element, _| {
            Ok(Box::new(builder.build_retainer(element)?))
        });
        self.add_builtin("RetainerPanel", None, |builder, element, _| {
            Ok(Box::new(builder.build_retainer(element)?))
        });
        builtin!("Canvas", None, build_canvas);
        builtin!("Button", Some(Text), build_button);
        builtin!("Badge", Some(Value), build_badge);
        builtin!("BadgeRibbon", None, build_badge_ribbon);
        builtin!("Label", Some(Text), build_label);
        builtin!("Icon", None, build_icon);
        builtin!("InputNumber", Some(Value), build_input_number);
        builtin!("TextInput", Some(Text), build_text_input);
        builtin!("TimePicker", Some(Text), build_time_picker);
        builtin!("DatePicker", Some(Text), build_date_picker);
        builtin!("Select", Some(Text), build_select);
        builtin!("ColorPicker", Some(Text), build_color_picker);
        builtin!("Message", None, build_message);
        builtin!("Collapse", None, build_collapse);
        builtin!("Dropdown", None, build_dropdown);
        builtin!("Menu", None, build_menu);
        builtin!("ListView", None, build_list_view);
        builtin!("TreeView", None, build_tree_view);
        builtin!("Inspector", None, build_inspector);
        builtin!("DetailsPanel", None, build_inspector);
        builtin!("TabView", None, build_tab_view);
        builtin!("SegmentedControl", Some(Selected), build_segmented);
        builtin!("Slider", Some(Value), build_slider);
        builtin!("Switch", Some(Checked), build_switch);
    }
}

impl BuiltinSchema {
    fn to_public(self, tag: &str, default_binding: Option<BindingProperty>) -> WidgetDescriptor {
        WidgetDescriptor {
            tag: tag.to_owned(),
            default_binding,
            properties: self
                .properties
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            style_properties: self
                .style_properties
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
            actions: self.actions.to_vec(),
            child_policy: self.child_policy,
            builtin: true,
        }
    }
}

fn builtin_schema(tag: &str) -> BuiltinSchema {
    use UiActionKind::{
        Activated, Closed, Collapsed, Expanded, Opened, SelectionChanged, Submitted, ValueChanged,
    };
    use WidgetChildPolicy::{KeyedMultiple, Multiple, None, OptionalSingle};

    const COMMON_STYLE: &[&str] = &[
        "width",
        "height",
        "min-width",
        "min-height",
        "padding",
        "spacing",
        "background",
        "foreground",
        "border-color",
        "border-width",
        "corner-radius",
        "font-size",
    ];
    let (properties, actions, child_policy): (&[&str], &[UiActionKind], WidgetChildPolicy) =
        match tag {
            "Panel" | "VBox" | "HBox" | "GridPanel" | "UniformGridPanel" | "DockPanel" => (
                &["padding", "spacing", "row", "column", "size"],
                &[],
                Multiple,
            ),
            "SizeBox" | "Frame" | "FrameContainer" | "Retainer" | "RetainerPanel" | "Canvas"
            | "Badge" | "BadgeRibbon" => (
                &["width", "height", "padding", "count", "status", "text"],
                &[],
                OptionalSingle,
            ),
            "Button" => (&["text", "enabled", "bind", "on-click"], &[Activated], None),
            "Label" | "Icon" => (&["text", "svg-path", "view-box", "svg-mode"], &[], None),
            "InputNumber" => (
                &[
                    "value",
                    "min",
                    "max",
                    "step",
                    "disabled",
                    "read-only",
                    "bind",
                ],
                &[ValueChanged, Submitted],
                None,
            ),
            "TextInput" => (
                &["text", "placeholder", "disabled", "read-only", "bind"],
                &[ValueChanged, Submitted],
                None,
            ),
            "TimePicker" | "DatePicker" => (
                &["value", "format", "min", "max", "disabled", "bind"],
                &[Opened, Closed, ValueChanged],
                None,
            ),
            "Select" | "ColorPicker" => (
                &[
                    "value",
                    "options",
                    "searchable",
                    "allow-clear",
                    "disabled",
                    "bind",
                ],
                &[Opened, Closed, ValueChanged, SelectionChanged],
                None,
            ),
            "Message" => (
                &["kind", "text", "duration", "closable", "max-count"],
                &[Opened, Closed],
                None,
            ),
            "Collapse" => (
                &["accordion", "icon-position", "trigger", "size"],
                &[Expanded, Collapsed],
                KeyedMultiple,
            ),
            "Dropdown" => (
                &["placement", "trigger", "open"],
                &[Opened, Closed, SelectionChanged],
                OptionalSingle,
            ),
            "Menu" | "ListView" | "TreeView" | "TabView" | "SegmentedControl" => (
                &["items", "selected", "mode", "disabled", "bind"],
                &[Activated, SelectionChanged, Expanded, Collapsed],
                KeyedMultiple,
            ),
            "Inspector" | "DetailsPanel" => (
                &["properties", "search", "categories"],
                &[ValueChanged],
                KeyedMultiple,
            ),
            "Slider" => (
                &["value", "min", "max", "step", "disabled", "bind"],
                &[ValueChanged],
                None,
            ),
            "Switch" => (&["checked", "disabled", "bind"], &[ValueChanged], None),
            _ => (&[], &[], None),
        };
    BuiltinSchema {
        properties,
        style_properties: COMMON_STYLE,
        actions,
        child_policy,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingProperty {
    Text,
    Value,
    Checked,
    Selected,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiValue {
    Text(String),
    Number(f64),
    Bool(bool),
}

impl UiValue {
    fn display_text(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Number(value) if value.fract().abs() <= f64::EPSILON => format!("{value:.0}"),
            Self::Number(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
        }
    }

    fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Bool(_) => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Number(value) => Some(*value != 0.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiBinding {
    pub widget: WidgetId,
    pub path: String,
    pub property: BindingProperty,
}

#[derive(Clone, Debug, Default)]
pub struct CommandMap {
    commands: HashMap<WidgetId, String>,
}

impl CommandMap {
    pub fn command_for(&self, widget: WidgetId) -> Option<&str> {
        self.commands.get(&widget).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// 一个 XML 文档转换成 EUI Widget 树后的结果，附带 id、绑定和命令索引。
pub struct BuildOutput {
    root: Option<WidgetRef>,
    ids: HashMap<String, WidgetId>,
    bindings: Vec<UiBinding>,
    commands: CommandMap,
}

impl BuildOutput {
    pub fn take_root(&mut self) -> WidgetRef {
        self.root.take().expect("declarative root already taken")
    }

    pub fn id(&self, name: &str) -> Option<WidgetId> {
        self.ids.get(name).copied()
    }

    pub fn bindings(&self) -> &[UiBinding] {
        &self.bindings
    }

    pub fn commands(&self) -> &CommandMap {
        &self.commands
    }

    /// 将 ViewModel 当前值写回支持绑定的控件。
    ///
    /// 返回值表示是否有控件内容或外观因此发生变化。
    pub fn apply_bindings(&self, scene: &mut UiScene, values: &BTreeMap<String, UiValue>) -> bool {
        let mut changed = false;
        for binding in &self.bindings {
            let Some(value) = values.get(&binding.path) else {
                continue;
            };
            changed |= scene
                .with_widget_mut(binding.widget, |widget| {
                    apply_binding_to_widget(widget, binding.property, value)
                })
                .unwrap_or(false);
        }
        changed
    }

    /// 从本帧交互事件中提取控件值，写回绑定模型。
    pub fn capture_bindings(
        &self,
        scene: &UiScene,
        frame: &UiFrame,
        values: &mut BTreeMap<String, UiValue>,
    ) -> bool {
        let mut changed = false;
        for (widget, event) in &frame.input_number_events {
            let value = match event {
                InputNumberEvent::Changed(value)
                | InputNumberEvent::Incremented(value)
                | InputNumberEvent::Decremented(value) => Some(*value),
                InputNumberEvent::None => None,
            };
            if let Some(value) = value {
                changed |= self.store_value(*widget, UiValue::Number(value), values);
            }
        }
        for (widget, event) in &frame.slider_events {
            if event.changed {
                changed |= self.store_value(*widget, UiValue::Number(event.value as f64), values);
            }
        }
        for (widget, event) in &frame.switch_events {
            if let SwitchEvent::Toggled(value) = event {
                changed |= self.store_value(*widget, UiValue::Bool(*value), values);
            }
        }
        for (widget, event) in &frame.segmented_events {
            if let SegmentedEvent::SelectionChanged { index, .. } = event {
                changed |= self.store_value(*widget, UiValue::Number(*index as f64), values);
            }
        }
        for (widget, event) in &frame.text_input_events {
            if !event.changed {
                continue;
            }
            let Some(text) = scene
                .with_widget(*widget, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TextInput>()
                        .map(|input| input.text().to_string())
                })
                .flatten()
            else {
                continue;
            };
            changed |= self.store_value(*widget, UiValue::Text(text), values);
        }
        for (widget, event) in &frame.time_picker_events {
            let value = match event {
                crate::widgets::TimePickerEvent::Changed(value) => Some(value),
                crate::widgets::TimePickerEvent::Cleared => None,
                _ => continue,
            };
            let text = value
                .and_then(|value| {
                    scene
                        .with_widget(*widget, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<TimePicker>()
                                .map(|picker| picker.format_value_for_binding(*value))
                        })
                        .flatten()
                })
                .unwrap_or_default();
            changed |= self.store_value(*widget, UiValue::Text(text), values);
        }
        for (widget, event) in &frame.date_picker_events {
            let value = match event {
                crate::widgets::DatePickerEvent::Changed(value) => Some(value),
                crate::widgets::DatePickerEvent::Cleared => None,
                _ => continue,
            };
            let text = value
                .and_then(|value| {
                    scene
                        .with_widget(*widget, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<DatePicker>()
                                .map(|picker| picker.format_value_for_binding(*value))
                        })
                        .flatten()
                })
                .unwrap_or_default();
            changed |= self.store_value(*widget, UiValue::Text(text), values);
        }
        for (widget, event) in &frame.select_events {
            let text = match event {
                crate::widgets::SelectEvent::Changed(_) => scene
                    .with_widget(*widget, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Select>()
                            .and_then(Select::value)
                            .unwrap_or_default()
                            .to_string()
                    })
                    .unwrap_or_default(),
                crate::widgets::SelectEvent::Cleared => String::new(),
                _ => continue,
            };
            changed |= self.store_value(*widget, UiValue::Text(text), values);
        }
        for (widget, event) in &frame.color_picker_events {
            let text = match event {
                crate::widgets::ColorPickerEvent::Changed { color, .. } => {
                    format_bound_color(*color)
                }
                crate::widgets::ColorPickerEvent::Cleared => String::new(),
                _ => continue,
            };
            changed |= self.store_value(*widget, UiValue::Text(text), values);
        }
        changed
    }

    fn store_value(
        &self,
        widget: WidgetId,
        value: UiValue,
        values: &mut BTreeMap<String, UiValue>,
    ) -> bool {
        let Some(binding) = self
            .bindings
            .iter()
            .find(|binding| binding.widget == widget)
        else {
            return false;
        };
        if values.get(&binding.path) == Some(&value) {
            return false;
        }
        values.insert(binding.path.clone(), value);
        true
    }
}

fn apply_binding_to_widget(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    match property {
        BindingProperty::Text => {
            let text = value.display_text();
            if let Some(label) = widget.as_any_mut().downcast_mut::<Label>() {
                if label.text() != text {
                    label.set_text(text);
                    return true;
                }
            } else if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                if button.label() != text {
                    button.set_label(text);
                    return true;
                }
            } else if let Some(input) = widget.as_any_mut().downcast_mut::<TextInput>() {
                if input.text() != text {
                    input.set_text(text);
                    return true;
                }
            } else if let Some(picker) = widget.as_any_mut().downcast_mut::<TimePicker>() {
                let value = TimeValue::parse(&text);
                if picker.value() != value {
                    picker.set_value(value);
                    return true;
                }
            } else if let Some(picker) = widget.as_any_mut().downcast_mut::<DatePicker>() {
                let value = DateValue::parse(&text);
                if picker.value() != value {
                    picker.set_value(value);
                    return true;
                }
            } else if let Some(select) = widget.as_any_mut().downcast_mut::<Select>() {
                let value = (!text.is_empty()).then_some(text.as_str());
                if select.value() != value {
                    select.set_value(value);
                    return true;
                }
            } else if let Some(picker) = widget.as_any_mut().downcast_mut::<ColorPicker>() {
                let value = parse_bound_color(&text);
                if picker.value() != value {
                    picker.set_value(value);
                    return true;
                }
            }
        }
        BindingProperty::Value => {
            let Some(number) = value.as_number() else {
                return false;
            };
            if let Some(input) = widget.as_any_mut().downcast_mut::<InputNumber>() {
                if (input.value() - number).abs() > f64::EPSILON {
                    input.set_value(number);
                    return true;
                }
            } else if let Some(slider) = widget.as_any_mut().downcast_mut::<Slider>() {
                let number = number as f32;
                if (slider.value() - number).abs() > f32::EPSILON {
                    slider.set_value(number);
                    return true;
                }
            } else if let Some(badge) = widget.as_any_mut().downcast_mut::<Badge>() {
                let count = number.max(0.0).round() as u64;
                if badge.count() != Some(count) {
                    badge.set_count(count);
                    return true;
                }
            }
        }
        BindingProperty::Checked => {
            let Some(checked) = value.as_bool() else {
                return false;
            };
            if let Some(control) = widget.as_any_mut().downcast_mut::<Switch>()
                && control.checked() != checked
            {
                control.set_checked(checked);
                return true;
            }
        }
        BindingProperty::Selected => {
            let Some(index) = value.as_number().map(|value| value.max(0.0) as usize) else {
                return false;
            };
            if let Some(control) = widget.as_any_mut().downcast_mut::<SegmentedControl>()
                && let Some(segment) = control.segments().get(index)
            {
                let id = segment.id;
                if control.selected() != Some(id) {
                    control.set_selected(id);
                    return true;
                }
            }
        }
    }
    false
}

impl UiDocument {
    /// 按 XML 节点递归构建 Widget 树，并收集 id、绑定和命令元数据。
    pub fn build(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
    ) -> Result<BuildOutput, DeclarativeError> {
        let mut builder = Builder {
            styles,
            factories,
            ids: HashMap::new(),
            bindings: Vec::new(),
            commands: CommandMap::default(),
        };
        let root = builder.build_element(&self.root)?;
        Ok(BuildOutput {
            root: Some(root),
            ids: builder.ids,
            bindings: builder.bindings,
            commands: builder.commands,
        })
    }
}

struct Builder<'a> {
    styles: &'a StyleSheet,
    factories: &'a WidgetFactoryRegistry,
    ids: HashMap<String, WidgetId>,
    bindings: Vec<UiBinding>,
    commands: CommandMap,
}

impl Builder<'_> {
    fn build_element(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError> {
        // 先解析 CSS，再按标签选择内置构造器或应用注册的自定义工厂。
        let style = self.styles.resolve(element)?;
        let (widget, default_binding) =
            if let Some(descriptor) = self.factories.builtin(&element.tag) {
                (
                    (descriptor.build)(self, element, &style)?,
                    descriptor.default_binding,
                )
            } else {
                (
                    self.factories
                        .build_custom(element, &style)?
                        .ok_or_else(|| DeclarativeError::UnknownWidget(element.tag.clone()))?,
                    None,
                )
            };
        self.register_metadata(element, widget.id(), default_binding)?;
        Ok(widget)
    }

    fn register_metadata(
        &mut self,
        element: &UiElement,
        widget: WidgetId,
        default_property: Option<BindingProperty>,
    ) -> Result<(), DeclarativeError> {
        if let Some(id) = element.id()
            && self.ids.insert(id.to_string(), widget).is_some()
        {
            return Err(DeclarativeError::DuplicateId(id.to_string()));
        }
        if let Some(path) = element.attribute("bind") {
            let property = match element.attribute("bind-property") {
                Some("text") => BindingProperty::Text,
                Some("value") => BindingProperty::Value,
                Some("checked") => BindingProperty::Checked,
                Some("selected") => BindingProperty::Selected,
                Some(value) => {
                    return Err(build_error(
                        element,
                        format!("unknown bind-property '{value}'"),
                    ));
                }
                None => default_property.ok_or_else(|| {
                    build_error(element, "bind requires an explicit bind-property")
                })?,
            };
            self.bindings.push(UiBinding {
                widget,
                path: path.to_string(),
                property,
            });
        }
        if let Some(command) = element.attribute("on-click") {
            self.commands.commands.insert(widget, command.to_string());
        }
        Ok(())
    }

    fn build_panel(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Panel, DeclarativeError> {
        let mut panel = Panel::new();
        panel.set_padding(number(element, style, "padding")?.unwrap_or(12.0));
        panel.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        {
            let target = panel.style_mut();
            if let Some(value) = color(element, style, "background")? {
                target.background = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
        }
        for child in &element.children {
            panel.add_child(self.build_element(child)?);
        }
        Ok(panel)
    }

    fn build_retainer(&mut self, element: &UiElement) -> Result<RetainerPanel, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut retainer = RetainerPanel::new(content);
        if let Some(clip) = bool_attribute(element, "clip-content")? {
            retainer.set_clip_content(clip);
        }
        Ok(retainer)
    }

    fn build_dock(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<DockPanel, DeclarativeError> {
        let mut dock = DockPanel::new();
        {
            let target = dock.style_mut();
            target.padding = vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0));
            if let Some(value) = color(element, style, "background")? {
                target.container.background = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.container.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.container.border_width = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.container.corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = number(element, style, "splitter-size")? {
                target.splitter_size = value;
            }
            if let Some(value) = number(element, style, "splitter-hit-extend")? {
                target.splitter_hit_extend = value.max(0.0);
            }
            if let Some(Some(value)) = color(element, style, "splitter-color")? {
                target.splitter_color = value;
            }
            if let Some(Some(value)) = color(element, style, "splitter-hover-color")? {
                target.splitter_hover_color = value;
            }
            if let Some(Some(value)) = color(element, style, "splitter-active-color")? {
                target.splitter_active_color = value;
            }
        }

        for region in &element.children {
            let child = only_child(region)?;
            let widget = self.build_element(child)?;
            match region.tag.as_str() {
                "Top" => {
                    dock.set_top(build_dock_item(region, widget)?);
                }
                "Bottom" => {
                    dock.set_bottom(build_dock_item(region, widget)?);
                }
                "Left" => {
                    dock.set_left(build_dock_item(region, widget)?);
                }
                "Right" => {
                    dock.set_right(build_dock_item(region, widget)?);
                }
                "Center" => {
                    dock.set_center_widget(widget);
                }
                tag => {
                    return Err(build_error(
                        element,
                        format!("DockPanel child must be Top/Bottom/Left/Right/Center, got {tag}"),
                    ));
                }
            }
        }
        Ok(dock)
    }

    fn build_vbox(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<VBox, DeclarativeError> {
        let mut box_layout = VBox::new();
        box_layout.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        box_layout.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        for child in &element.children {
            box_layout.add_child(self.build_element(child)?);
        }
        Ok(box_layout)
    }

    fn build_hbox(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<HBox, DeclarativeError> {
        let mut box_layout = HBox::new();
        box_layout.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        box_layout.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        for child in &element.children {
            box_layout.add_child(self.build_element(child)?);
        }
        Ok(box_layout)
    }

    fn build_grid(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<GridPanel, DeclarativeError> {
        let mut grid = GridPanel::new();
        grid.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        grid.set_spacing(vector(element, style, "spacing")?.unwrap_or(Vec2::splat(12.0)));
        for child in &element.children {
            let row = usize_attribute(child, "row")?.unwrap_or(0);
            let column = usize_attribute(child, "column")?.unwrap_or(0);
            grid.add_child_box(self.build_element(child)?, row, column);
        }
        Ok(grid)
    }

    fn build_uniform_grid(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<UniformGridPanel, DeclarativeError> {
        let mut grid = UniformGridPanel::new();
        grid.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        grid.set_spacing(vector(element, style, "spacing")?.unwrap_or(Vec2::splat(12.0)));
        let columns = usize_attribute(element, "columns")?.unwrap_or(1).max(1);
        for (index, child) in element.children.iter().enumerate() {
            let row = usize_attribute(child, "row")?.unwrap_or(index / columns);
            let column = usize_attribute(child, "column")?.unwrap_or(index % columns);
            grid.add_child_box(self.build_element(child)?, row, column);
        }
        Ok(grid)
    }

    fn build_size_box(
        &mut self,
        element: &UiElement,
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
        if !element.children.is_empty() {
            size_box.set_child(self.build_element(only_child(element)?)?);
        }
        Ok(size_box)
    }

    fn build_frame(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<FrameContainer, DeclarativeError> {
        let child = self.build_element(only_child(element)?)?;
        let mut frame = Frame::none();
        if let Some(value) = vector(element, style, "padding")? {
            frame = frame.with_inner_margin(Margin::symmetric(value.x, value.y));
        }
        if let Some(value) = color(element, style, "background")? {
            frame = frame.with_fill(value);
        }
        if let Some(Some(value)) = color(element, style, "border-color")? {
            frame = frame.with_stroke(Some(Stroke::new(
                number(element, style, "border-width")?.unwrap_or(1.0),
                value,
            )));
        }
        if let Some(value) = number(element, style, "corner-radius")? {
            frame = frame.with_rounding(CornerRadii::same(value));
        }
        Ok(FrameContainer::new(frame, child))
    }

    fn build_canvas(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Canvas, DeclarativeError> {
        let mut canvas = if element.children.is_empty() {
            Canvas::new()
        } else {
            Canvas::with_content(self.build_element(only_child(element)?)?)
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

    fn build_button(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Button, DeclarativeError> {
        let mut target = ButtonStyle::default();
        apply_button_style(element, style, &mut target)?;
        Ok(Button::new(element_text(element)).with_style(target))
    }

    fn build_label(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Label, DeclarativeError> {
        let mut target = LabelStyle::default();
        if let Some(Some(value)) = color(element, style, "color")? {
            target.text_color = value;
        }
        if let Some(value) = color(element, style, "background")? {
            target.background = value;
        }
        if let Some(value) = color(element, style, "border-color")? {
            target.border_color = value;
        }
        if let Some(value) = number(element, style, "border-width")? {
            target.border_width = value;
        }
        if let Some(value) = vector(element, style, "padding")? {
            target.padding = value;
        }
        if let Some(value) = number(element, style, "font-size")? {
            target.font_size = value;
        }
        let min_width = number(element, style, "min-width")?;
        let min_height = number(element, style, "min-height")?;
        if min_width.is_some() || min_height.is_some() {
            target.min_size = Some(Vec2::new(
                min_width.unwrap_or(0.0),
                min_height.unwrap_or(0.0),
            ));
        }
        Ok(Label::with_style(element_text(element), target))
    }

    fn build_icon(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Icon, DeclarativeError> {
        let svg_path = property(element, style, "svg-path");
        let mut icon = if let Some(path) = svg_path {
            Icon::from_svg(parse_simple_svg_icon(
                element,
                path,
                property(element, style, "view-box").unwrap_or("0 0 24 24"),
                property(element, style, "svg-mode").unwrap_or("fill"),
                number(element, style, "stroke-width")?.unwrap_or(1.5),
            )?)
        } else {
            Icon::new(
                property(element, style, "symbol")
                    .map(str::to_owned)
                    .unwrap_or_else(|| element_text(element)),
            )
        };
        {
            let target = icon.style_mut();
            if let Some(value) = number(element, style, "size")? {
                target.size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.color = value;
            }
            if let Some(value) = color(element, style, "background")? {
                target.background_color = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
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
        }
        Ok(icon)
    }

    fn build_badge(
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
            let mut target = BadgeStyle::default();
            if let Some(Some(value)) = color(element, style, "text-color")? {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(Some(value)) = color(element, style, "success-color")? {
                target.success_color = value;
            }
            if let Some(Some(value)) = color(element, style, "processing-color")? {
                target.processing_color = value;
            }
            if let Some(Some(value)) = color(element, style, "default-color")? {
                target.default_color = value;
            }
            if let Some(Some(value)) = color(element, style, "error-color")? {
                target.error_color = value;
            }
            if let Some(Some(value)) = color(element, style, "warning-color")? {
                target.warning_color = value;
            }
            if let Some(Some(value)) = color(element, style, "status-text-color")? {
                target.status_text_color = value;
            }
            if let Some(value) = number(element, style, "indicator-height")? {
                target.indicator_height = value.max(0.0);
            }
            if let Some(value) = number(element, style, "small-indicator-height")? {
                target.small_indicator_height = value.max(0.0);
            }
            if let Some(value) = number(element, style, "horizontal-padding")? {
                target.horizontal_padding = value.max(0.0);
            }
            if let Some(value) = number(element, style, "dot-size")? {
                target.dot_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "status-size")? {
                target.status_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "status-text-gap")? {
                target.status_text_gap = value.max(0.0);
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "small-font-size")? {
                target.small_font_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "status-font-size")? {
                target.status_font_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "processing-ring-width")? {
                target.processing_ring_width = value.max(0.0);
            }
            *badge.style_mut() = target;
        }

        Ok(badge)
    }

    fn build_badge_ribbon(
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
            let mut target = BadgeRibbonStyle::default();
            if let Some(Some(value)) = color(element, style, "text-color")? {
                target.text_color = value;
            }
            if let Some(value) = number(element, style, "height")? {
                target.height = value.max(0.0);
            }
            if let Some(value) = number(element, style, "min-width")? {
                target.min_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "horizontal-padding")? {
                target.horizontal_padding = value.max(0.0);
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "inset")? {
                target.inset = value;
            }
            if let Some(value) = number(element, style, "overhang")? {
                target.overhang = value.max(0.0);
            }
            if let Some(value) = number(element, style, "fold-size")? {
                target.fold_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "fold-darkening")? {
                target.fold_darkening = value.clamp(0.0, 1.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radius = value.max(0.0);
            }
            *ribbon.style_mut() = target;
        }
        Ok(ribbon)
    }

    fn build_tree_view(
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
                "padding",
                "row-height",
                "row-spacing",
                "font-size",
                "color",
                "hover-background",
                "selected-background",
                "pressed-background",
            ],
        );
        let mut target = TreeViewStyle::default();
        if let Some(value) = color(element, style, "background")? {
            target.background = value;
        }
        if let Some(value) = color(element, style, "border-color")? {
            target.border_color = value;
        }
        if let Some(value) = number(element, style, "border-width")? {
            target.border_width = value;
        }
        if let Some(value) = number(element, style, "corner-radius")? {
            target.corner_radii = CornerRadii::same(value);
        }
        if let Some(value) = vector(element, style, "padding")? {
            target.padding = value;
        }
        if let Some(value) = number(element, style, "row-height")? {
            target.row_height = value;
        }
        if let Some(value) = number(element, style, "row-spacing")? {
            target.row_spacing = value;
        }
        if let Some(value) = number(element, style, "font-size")? {
            target.font_size = value;
        }
        if let Some(Some(value)) = color(element, style, "color")? {
            target.text_color = value;
        }
        if let Some(value) = color(element, style, "hover-background")?.flatten() {
            target.hover_color = value;
        }
        if let Some(value) = color(element, style, "selected-background")?.flatten() {
            target.selected_color = value;
        }
        if let Some(value) = color(element, style, "pressed-background")?.flatten() {
            target.pressed_color = value;
        }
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

    fn build_list_view(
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
        if let Some(value) = color(element, style, "background")? {
            target.background = value;
        }
        if let Some(value) = color(element, style, "border-color")? {
            target.border_color = value;
        }
        if let Some(value) = number(element, style, "border-width")? {
            target.border_width = value;
        }
        if let Some(value) = number(element, style, "corner-radius")? {
            target.corner_radii = CornerRadii::same(value);
        }
        if let Some(value) = vector(element, style, "padding")? {
            target.padding = value;
        }
        if let Some(value) = number(element, style, "row-height")? {
            target.row_height = value;
        }
        if let Some(value) = number(element, style, "row-spacing")? {
            target.row_spacing = value;
        }
        if let Some(value) = number(element, style, "font-size")? {
            target.font_size = value;
        }
        if let Some(value) = number(element, style, "secondary-font-size")? {
            target.secondary_font_size = value;
        }
        if let Some(Some(value)) = color(element, style, "color")? {
            target.text_color = value;
        }
        if let Some(value) = color(element, style, "secondary-color")?.flatten() {
            target.secondary_text_color = value;
        }
        if let Some(value) = color(element, style, "hover-background")?.flatten() {
            target.hover_color = value;
        }
        if let Some(value) = color(element, style, "selected-background")?.flatten() {
            target.selected_color = value;
        }
        if let Some(value) = color(element, style, "pressed-background")?.flatten() {
            target.pressed_color = value;
        }
        if let Some(value) = color(element, style, "selection-indicator-color")?.flatten() {
            target.selection_indicator_color = value;
        }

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
        Ok(list)
    }

    fn build_inspector(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Inspector, DeclarativeError> {
        let mut target = InspectorStyle::default();
        if let Some(value) = vector(element, style, "min-size")? {
            target.min_size = value;
        }
        if let Some(value) = vector(element, style, "padding")? {
            target.padding = value;
        }
        if let Some(value) = number(element, style, "header-height")? {
            target.header_height = value;
        }
        if let Some(value) = number(element, style, "row-height")? {
            target.row_height = value;
        }
        if let Some(value) = number(element, style, "label-width")? {
            target.label_width = value;
        }
        for (name, slot) in [
            ("background", &mut target.background),
            ("header-background", &mut target.header_background),
            ("category-background", &mut target.category_background),
            ("row-background", &mut target.row_background),
            ("border-color", &mut target.border_color),
            ("title-color", &mut target.title_color),
            ("label-color", &mut target.label_color),
            ("value-color", &mut target.value_color),
            ("muted-color", &mut target.muted_color),
            ("accent-color", &mut target.accent_color),
        ] {
            if let Some(Some(value)) = color(element, style, name)? {
                *slot = value;
            }
        }
        let mut inspector =
            Inspector::with_style(element.attribute("title").unwrap_or("Inspector"), target);
        if let Some(subtitle) = element.attribute("subtitle") {
            inspector.set_subtitle(subtitle);
        }
        if let Some(message) = element.attribute("empty-message") {
            inspector.set_empty_message(message);
        }
        Ok(inspector)
    }

    fn build_input_number(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<InputNumber, DeclarativeError> {
        let mut input = InputNumber::new();
        input.set_bounds(
            number(element, style, "min")?.map(f64::from),
            number(element, style, "max")?.map(f64::from),
        );
        if bool_attribute(element, "disabled")?.unwrap_or(false) {
            input.set_enabled(false);
        }
        if bool_attribute(element, "readonly")?.unwrap_or(false) {
            input.set_read_only(true);
        }
        if let Some(error) = element.attribute("error") {
            input.set_error(error);
        }
        if let Some(value) = number(element, style, "step")? {
            input.set_step(f64::from(value));
        }
        if let Some(value) = number(element, style, "value")? {
            input.set_value(f64::from(value));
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
                "border-disabled",
                "focus-ring-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
            ],
        ) {
            let target = input.style_mut();
            if let Some(size) = size(element, style)? {
                target.size = size;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background_color = value;
                target.background_hover = value;
                target.background_focus = value;
            }
            if let Some(value) = color(element, style, "background-hover")?.flatten() {
                target.background_hover = value;
            }
            if let Some(value) = color(element, style, "background-focus")?.flatten() {
                target.background_focus = value;
            }
            if let Some(value) = color(element, style, "background-read-only")?.flatten() {
                target.background_read_only = value;
            }
            if let Some(value) = color(element, style, "background-disabled")?.flatten() {
                target.background_disabled = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "text-read-only")?.flatten() {
                target.text_read_only = value;
            }
            if let Some(value) = color(element, style, "text-disabled")?.flatten() {
                target.text_disabled = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "error-border")?.flatten() {
                target.border_error = value;
            }
            if let Some(value) = color(element, style, "border-disabled")?.flatten() {
                target.border_disabled = value;
            }
            if let Some(value) = color(element, style, "focus-ring-color")?.flatten() {
                target.focus_ring_color = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.focused_border_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
        }
        Ok(input)
    }

    fn build_text_input(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TextInput, DeclarativeError> {
        let mut input = TextInput::new();
        input.set_text(element.attribute("text").unwrap_or_default());
        if let Some(placeholder) = element.attribute("placeholder") {
            input.set_placeholder(placeholder);
        }
        if bool_attribute(element, "disabled")?.unwrap_or(false) {
            input.set_enabled(false);
        }
        if bool_attribute(element, "readonly")?.unwrap_or(false) {
            input.set_read_only(true);
        }
        if let Some(error) = element.attribute("error") {
            input.set_error(error);
        }
        {
            let target = input.style_mut();
            if let Some(value) = size(element, style)? {
                target.min_size = value;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
                target.background_hover = value;
                target.background_focus = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.border_focus = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
                target.placeholder_color = value;
            }
            if let Some(value) = color(element, style, "selection-color")?.flatten() {
                target.selection_color = value;
            }
            if let Some(value) = color(element, style, "caret-color")?.flatten() {
                target.caret_color = value;
            }
            if let Some(value) = color(element, style, "error-color")?.flatten() {
                target.error_color = value;
                target.border_error = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
        }
        Ok(input)
    }

    fn build_time_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TimePicker, DeclarativeError> {
        let mut picker = TimePicker::new();
        if let Some(value) = element.attribute("value") {
            picker.set_value(Some(TimeValue::parse(value).ok_or_else(|| {
                build_error(element, format!("invalid TimePicker value '{value}'"))
            })?));
        }
        let explicit_format = property(element, style, "format");
        if let Some(value) = explicit_format {
            picker.set_format(value);
        }
        if let Some(value) = property(element, style, "placeholder") {
            picker.set_placeholder(value);
        }
        if let Some(value) = u64_property(element, style, "hour-step")? {
            if !(1..=24).contains(&value) {
                return Err(build_error(element, "hour-step must be between 1 and 24"));
            }
            picker.set_hour_step(value as u8);
        }
        if let Some(value) = u64_property(element, style, "minute-step")? {
            if !(1..=60).contains(&value) {
                return Err(build_error(element, "minute-step must be between 1 and 60"));
            }
            picker.set_minute_step(value as u8);
        }
        if let Some(value) = u64_property(element, style, "second-step")? {
            if !(1..=60).contains(&value) {
                return Err(build_error(element, "second-step must be between 1 and 60"));
            }
            picker.set_second_step(value as u8);
        }
        let use12_hours = bool_property(element, style, "use-12-hours")?.unwrap_or(false);
        if use12_hours && explicit_format.is_none() {
            picker.set_format("h:mm:ss a");
        }
        picker.set_use12_hours(use12_hours);
        picker.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(true));
        picker.set_show_now(bool_property(element, style, "show-now")?.unwrap_or(false));
        picker.set_need_confirm(bool_property(element, style, "need-confirm")?.unwrap_or(false));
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
                "border-color",
                "focus-border-color",
                "font-size",
                "padding",
                "corner-radius",
                "popup-background",
                "popup-border-color",
                "selected-background",
                "hover-background",
                "column-width",
                "row-height",
                "visible-rows",
            ],
        ) {
            let target = picker.style_mut();
            if let Some(size) = size(element, style)? {
                target.size = size;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "disabled-background")?.flatten() {
                target.disabled_background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
                target.placeholder_color = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.focus_border_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(0.0);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.popup_background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
                target.popup_border_color = value;
            }
            if let Some(value) = color(element, style, "selected-background")?.flatten() {
                target.item_selected_background = value;
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.item_hover_background = value;
            }
            if let Some(value) = number(element, style, "column-width")? {
                target.column_width = value.max(1.0);
            }
            if let Some(value) = number(element, style, "row-height")? {
                target.row_height = value.max(1.0);
            }
            if let Some(value) = u64_property(element, style, "visible-rows")? {
                target.visible_rows = value.clamp(3, 15) as usize;
            }
        }
        Ok(picker)
    }

    fn build_date_picker(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<DatePicker, DeclarativeError> {
        let mut picker = DatePicker::new();
        if let Some(value) = element.attribute("value") {
            picker.set_value(Some(DateValue::parse(value).ok_or_else(|| {
                build_error(element, format!("invalid DatePicker value '{value}'"))
            })?));
        }
        if let Some(value) = property(element, style, "format") {
            picker.set_format(value);
        }
        if let Some(value) = property(element, style, "placeholder") {
            picker.set_placeholder(value);
        }
        picker.set_allow_clear(bool_property(element, style, "allow-clear")?.unwrap_or(true));
        picker.set_show_today(bool_property(element, style, "show-today")?.unwrap_or(true));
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
            let target = picker.style_mut();
            if let Some(size) = size(element, style)? {
                target.size = size;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "disabled-background")?.flatten() {
                target.disabled_background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
                target.placeholder_color = value;
            }
            if let Some(value) = color(element, style, "muted-color")?.flatten() {
                target.muted_text_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.focus_border_color = value;
            }
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.popup_background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
                target.popup_border_color = value;
            }
            if let Some(value) = color(element, style, "selected-background")?.flatten() {
                target.selected_background = value;
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.hover_background = value;
            }
            if let Some(value) = color(element, style, "accent-color")?.flatten() {
                target.accent_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(0.0);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = number(element, style, "popup-width")? {
                target.popup_width = value.max(196.0);
            }
            if let Some(value) = number(element, style, "cell-height")? {
                target.cell_height = value.max(20.0);
            }
        }
        Ok(picker)
    }

    fn build_select(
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
            let target = select.style_mut();
            if let Some(value) = number(element, style, "width")? {
                target.size.x = value.max(0.0);
            }
            if let Some(value) = number(element, style, "height")? {
                target.size.y = value.max(0.0);
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "disabled-background")?.flatten() {
                target.disabled_background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = property(element, style, "placeholder") {
                target.placeholder = value.to_string();
            }
            if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
                target.placeholder_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.focus_border = value;
            }
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.popup_background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
                target.popup_border = value;
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.hover_background = value;
            }
            if let Some(value) = color(element, style, "selected-background")?.flatten() {
                target.selected_background = value;
            }
            if let Some(value) = color(element, style, "accent-color")?.flatten() {
                target.accent_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = number(element, style, "popup-width")? {
                target.popup_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "option-height")? {
                target.option_height = value.max(1.0);
            }
        }
        Ok(select)
    }

    fn build_color_picker(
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
        if let Some(value) = property(element, style, "value") {
            let color = parse_color(value, element, "value")?.ok_or_else(|| {
                build_error(element, "ColorPicker value must be a concrete color")
            })?;
            picker.set_color(color);
        }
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
            let presets = value
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| {
                    parse_color(value, element, "presets")?.ok_or_else(|| {
                        build_error(element, "ColorPicker presets must be concrete colors")
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            picker.set_presets(presets);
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
            let target = picker.style_mut();
            if let Some(value) = number(element, style, "width")? {
                target.trigger_size.x = value.max(0.0);
            }
            if let Some(value) = number(element, style, "height")? {
                target.trigger_size.y = value.max(0.0);
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.trigger_background = value;
            }
            if let Some(value) = color(element, style, "disabled-background")?.flatten() {
                target.disabled_background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.focus_border = value;
            }
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.popup_background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
                target.popup_border = value;
            }
            if let Some(value) = color(element, style, "accent-color")?.flatten() {
                target.accent_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.trigger_corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = number(element, style, "popup-width")? {
                target.popup_width = value.max(120.0);
            }
            if let Some(value) = number(element, style, "palette-height")? {
                target.palette_height = value.max(60.0);
            }
        }
        Ok(picker)
    }

    fn build_message(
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
            let target = message.style_mut();
            if let Some(value) = number(element, style, "min-width")? {
                target.min_width = value.max(1.0);
            }
            if let Some(value) = number(element, style, "max-width")? {
                target.max_width = value.max(1.0);
            }
            if let Some(value) = number(element, style, "height")? {
                target.item_height = value.max(20.0);
            }
            if let Some(value) = number(element, style, "gap")? {
                target.gap = value.max(0.0);
            }
            if let Some(value) = number(element, style, "padding")? {
                target.horizontal_padding = value.max(0.0);
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = color(element, style, "info-color")?.flatten() {
                target.info_color = value;
            }
            if let Some(value) = color(element, style, "success-color")?.flatten() {
                target.success_color = value;
            }
            if let Some(value) = color(element, style, "warning-color")?.flatten() {
                target.warning_color = value;
            }
            if let Some(value) = color(element, style, "error-color")?.flatten() {
                target.error_color = value;
            }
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

    fn build_tab_view(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TabView, DeclarativeError> {
        let mut tabs = TabView::new();
        {
            let target = tabs.style_mut();
            if let Some(value) = vector(element, style, "outer-padding")? {
                target.outer_padding = value;
            }
            if let Some(value) = vector(element, style, "tab-padding")? {
                target.tab_padding = value;
            }
            if let Some(value) = number(element, style, "tab-spacing")? {
                target.tab_spacing = value;
            }
            if let Some(value) = color(element, style, "bar-background")?.flatten() {
                target.bar_background = value;
            }
            if let Some(value) = number(element, style, "bar-content-gap")? {
                target.bar_content_gap = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value;
            }
            if let Some(value) = number(element, style, "tab-min-width")? {
                target.tab_min_width = value;
            }
            if let Some(value) = number(element, style, "tab-bar-height")? {
                target.tab_bar_height = value;
            }
            if let Some(value) = color(element, style, "active-tab-color")?.flatten() {
                target.active_tab_color = value;
            }
            if let Some(value) = color(element, style, "inactive-tab-color")?.flatten() {
                target.inactive_tab_color = value;
            }
            if let Some(value) = color(element, style, "hover-tab-color")?.flatten() {
                target.hover_tab_color = value;
            }
            if let Some(value) = color(element, style, "active-text-color")?.flatten() {
                target.active_text_color = value;
            }
            if let Some(value) = color(element, style, "inactive-text-color")?.flatten() {
                target.inactive_text_color = value;
            }
            if let Some(value) = color(element, style, "hover-text-color")?.flatten() {
                target.hover_text_color = value;
            }
            if let Some(value) = vector(element, style, "content-padding")? {
                target.content_padding = value;
            }
            if let Some(value) = color(element, style, "background")? {
                target.container.background = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.container.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.container.border_width = value;
            }
        }

        for page in &element.children {
            if page.tag != "Tab" {
                return Err(build_error(element, "TabView only accepts Tab children"));
            }
            let title = page.attribute("title").or_else(|| page.attribute("text"));
            let title = title.ok_or_else(|| build_error(page, "Tab requires a title"))?;
            let content = only_child(page)?;
            tabs.push(title, self.build_element(content)?);
        }
        if let Some(selected) = usize_attribute(element, "selected")?
            && let Some(page) = tabs.pages().get(selected)
        {
            tabs.set_active(page.id());
        }
        Ok(tabs)
    }

    fn build_collapse(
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
            let target = collapse.style_mut();
            if let Some(value) = number(element, style, "min-width")? {
                target.min_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "header-height")? {
                target.header_height = value.max(1.0);
            }
            if let Some(value) = vector(element, style, "header-padding")? {
                target.header_padding = value;
            }
            if let Some(value) = vector(element, style, "body-padding")? {
                target.body_padding = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "extra-font-size")? {
                target.extra_font_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "arrow-size")? {
                target.arrow_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "arrow-gap")? {
                target.arrow_gap = value.max(0.0);
            }
            if let Some(value) = number(element, style, "icon-size")? {
                target.icon_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "icon-gap")? {
                target.icon_gap = value.max(0.0);
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "header-background")?.flatten() {
                target.header_background = value;
            }
            if let Some(value) = color(element, style, "header-hover-background")?.flatten() {
                target.header_hover_background = value;
            }
            if let Some(value) = color(element, style, "body-background")?.flatten() {
                target.body_background = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "extra-color")?.flatten() {
                target.extra_text_color = value;
            }
            if let Some(value) = color(element, style, "arrow-color")?.flatten() {
                target.arrow_color = value;
            }
            if let Some(value) = color(element, style, "icon-color")?.flatten() {
                target.icon_color = value;
            }
            if let Some(value) = color(element, style, "focus-color")?.flatten() {
                target.focus_color = value;
            }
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
            let content = self.build_element(only_child(child)?)?;
            let mut item = CollapseItem::with_widget(key, label, content)
                .with_expanded(bool_attribute(child, "expanded")?.unwrap_or(false));
            if let Some(extra) = child.attribute("extra") {
                item.set_extra(extra);
            }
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

    fn build_menu(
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
            let target = menu.style_mut();
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = number(element, style, "item-corner-radius")? {
                target.item_corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = vector(element, style, "item-padding")? {
                target.item_padding = value;
            }
            if let Some(value) = number(element, style, "item-height")? {
                target.item_height = value.max(1.0);
            }
            if let Some(value) = number(element, style, "item-spacing")? {
                target.item_spacing = value.max(0.0);
            }
            if let Some(value) = number(element, style, "inline-indent")? {
                target.inline_indent = value.max(0.0);
            }
            if let Some(value) = number(element, style, "min-width")? {
                target.min_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "group-color")?.flatten() {
                target.group_text_color = value;
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.hover_background = value;
            }
            if let Some(value) = color(element, style, "hover-color")?.flatten() {
                target.hover_text_color = value;
            }
            if let Some(value) = color(element, style, "selected-background")?.flatten() {
                target.selected_background = value;
            }
            if let Some(value) = color(element, style, "selected-color")?.flatten() {
                target.selected_text_color = value;
            }
            if let Some(value) = color(element, style, "danger-color")?.flatten() {
                target.danger_text_color = value;
            }
            if let Some(value) = color(element, style, "danger-hover-color")?.flatten() {
                target.danger_hover_color = value;
            }
            if let Some(value) = color(element, style, "divider-color")?.flatten() {
                target.divider_color = value;
            }
            if let Some(value) = color(element, style, "active-bar-color")?.flatten() {
                target.active_bar_color = value;
            }
            if let Some(value) = number(element, style, "active-bar-size")? {
                target.active_bar_size = value.max(0.0);
            }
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

    fn build_dropdown(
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

        {
            let target = dropdown.style_mut();
            if let Some(value) = size(element, style)? {
                target.size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.hover_background = value;
            }
            if let Some(value) = color(element, style, "open-background")?.flatten() {
                target.open_background = value;
            }
            if let Some(value) = color(element, style, "disabled-background")?.flatten() {
                target.disabled_background = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = number(element, style, "popup-min-width")? {
                target.popup_min_width = value.max(0.0);
            }
            if let Some(value) = number(element, style, "popup-offset")? {
                target.popup_offset = value.max(0.0);
            }
            if let Some(value) = number(element, style, "arrow-size")? {
                target.arrow_size = value.max(0.0);
            }
        }

        {
            let target = dropdown.menu_mut().style_mut();
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")? {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "popup-color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "popup-hover-background")?.flatten() {
                target.hover_background = value;
            }
            if let Some(value) = color(element, style, "popup-hover-color")?.flatten() {
                target.hover_text_color = value;
            }
            if let Some(value) = color(element, style, "popup-danger-color")?.flatten() {
                target.danger_text_color = value;
                target.danger_hover_color = value;
            }
            if let Some(value) = vector(element, style, "popup-padding")? {
                target.padding = value;
            }
            if let Some(value) = vector(element, style, "popup-item-padding")? {
                target.item_padding = value;
            }
            if let Some(value) = number(element, style, "popup-item-height")? {
                target.item_height = value.max(1.0);
            }
            if let Some(value) = number(element, style, "popup-item-corner-radius")? {
                target.item_corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = number(element, style, "popup-corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = number(element, style, "popup-font-size")? {
                target.font_size = value.max(1.0);
            }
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

    fn build_segmented(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<SegmentedControl, DeclarativeError> {
        let labels = element
            .children
            .iter()
            .map(|item| {
                if item.tag != "Item" {
                    Err(build_error(
                        element,
                        "SegmentedControl only accepts Item children",
                    ))
                } else {
                    Ok(element_text(item))
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut control = SegmentedControl::new(labels);
        {
            let target = control.style_mut();
            if let Some(value) = size(element, style)? {
                target.min_size = value;
            }
            if let Some(value) = vector(element, style, "segment-size")? {
                target.min_segment_size = value;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.visuals.normal.text = value;
            }
            if let Some(value) = color(element, style, "selected-background")?.flatten() {
                target.visuals.selected.fill = value;
            }
            if let Some(value) = color(element, style, "selected-color")?.flatten() {
                target.visuals.selected.text = value;
            }
        }
        if let Some(selected) = usize_attribute(element, "selected")?
            && let Some(segment) = control.segments().get(selected)
        {
            control.set_selected(segment.id);
        }
        Ok(control)
    }

    fn build_slider(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Slider, DeclarativeError> {
        let min = number(element, style, "min")?.unwrap_or(0.0);
        let max = number(element, style, "max")?.unwrap_or(1.0);
        let mut slider = Slider::new(min, max);
        if let Some(value) = number(element, style, "value")? {
            slider.set_value(value);
        }
        {
            let target = slider.style_mut();
            if let Some(value) = size(element, style)? {
                target.preferred_size = value;
            }
            if let Some(value) = color(element, style, "track-color")?.flatten() {
                target.track_color = value;
            }
            if let Some(value) = color(element, style, "fill-color")?.flatten() {
                target.fill_color = value;
            }
            if let Some(value) = color(element, style, "handle-color")?.flatten() {
                target.handle_color = value;
            }
        }
        Ok(slider)
    }

    fn build_switch(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Switch, DeclarativeError> {
        let mut control = Switch::new();
        control.set_checked(bool_property(element, style, "checked")?.unwrap_or(false));
        control.set_enabled(!bool_attribute(element, "disabled")?.unwrap_or(false));
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "on-color",
                "off-color",
                "knob-color",
                "knob-on-color",
                "knob-size",
                "knob-margin",
                "corner-radius",
                "border-color",
                "border-width",
            ],
        ) {
            let target = control.style_mut();
            if let Some(value) = size(element, style)? {
                target.size = value;
            }
            if let Some(value) = color(element, style, "on-color")?.flatten() {
                target.background_on = value;
                target.background_on_hover = value;
            }
            if let Some(value) = color(element, style, "off-color")?.flatten() {
                target.background_off = value;
                target.background_off_hover = value;
            }
            if let Some(value) = color(element, style, "knob-color")?.flatten() {
                target.knob_color = value;
            }
            if let Some(value) = color(element, style, "knob-on-color")?.flatten() {
                target.knob_color_on = value;
            }
            if let Some(value) = number(element, style, "knob-size")? {
                target.knob_size = value.max(0.0);
            }
            if let Some(value) = number(element, style, "knob-margin")? {
                target.knob_margin = value.max(0.0);
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value;
            }
        }
        Ok(control)
    }
}

fn build_dock_item(element: &UiElement, widget: WidgetRef) -> Result<DockItem, DeclarativeError> {
    let size = match element.attribute("size").unwrap_or("auto") {
        "auto" => DockSize::Pixels(widget.preferred_size().x.max(widget.preferred_size().y)),
        value if value.ends_with("fr") => {
            DockSize::Fraction(parse_number(value.trim_end_matches("fr"), element, "size")?)
        }
        value => DockSize::Pixels(parse_number(value, element, "size")?),
    };
    let mut item = DockItem::with_widget(widget, size);
    if let Some(value) = float_attribute(element, "min-size")? {
        item = item.min_size(value);
    }
    if let Some(value) = float_attribute(element, "max-size")? {
        item = item.max_size(Some(value));
    }
    if let Some(value) = bool_attribute(element, "resizable")? {
        item = item.resizable(value);
    }
    Ok(item)
}

fn apply_button_style(
    element: &UiElement,
    style: &ResolvedStyle,
    target: &mut ButtonStyle,
) -> Result<(), DeclarativeError> {
    if let Some(value) = color(element, style, "background")?.flatten() {
        target.normal.background = value;
    }
    if let Some(value) = color(element, style, "color")?.flatten() {
        target.normal.text_color = value;
    }
    if let Some(value) = color(element, style, "border-color")? {
        target.normal.border_color = value;
    }
    if let Some(value) = color(element, style, "hover-background")?.flatten() {
        target.hover.background = value;
    }
    if let Some(value) = color(element, style, "hover-color")?.flatten() {
        target.hover.text_color = value;
    }
    if let Some(value) = color(element, style, "focus-background")?.flatten() {
        target.focus.background = value;
    }
    if let Some(value) = color(element, style, "pressed-background")?.flatten() {
        target.pressed.background = value;
    }
    if let Some(value) = vector(element, style, "padding")? {
        target.padding = value;
    }
    if let Some(value) = size(element, style)? {
        target.min_size = value;
    }
    if let Some(value) = number(element, style, "font-size")? {
        target.font_size = value;
    }
    if let Some(value) = number(element, style, "corner-radius")? {
        target.corner_radii = CornerRadii::same(value);
    }
    if let Some(value) = number(element, style, "border-width")? {
        target.border_width = value;
    }
    target.shadow = None;
    // Keep unspecified states visually related to the normal state.
    if property(element, style, "hover-background").is_none() {
        target.hover = ButtonVisual { ..target.normal };
    }
    if property(element, style, "focus-background").is_none() {
        target.focus = target.hover;
    }
    if property(element, style, "pressed-background").is_none() {
        target.pressed = target.hover;
    }
    Ok(())
}

fn only_child(element: &UiElement) -> Result<&UiElement, DeclarativeError> {
    if element.children.len() != 1 {
        return Err(build_error(
            element,
            format!("expected exactly one child, got {}", element.children.len()),
        ));
    }
    Ok(&element.children[0])
}

fn build_tree_node(element: &UiElement) -> Result<TreeNode, DeclarativeError> {
    if element.tag != "TreeNode" {
        return Err(build_error(
            element,
            "TreeView children must use <TreeNode>",
        ));
    }
    let mut node = TreeNode::new(
        element
            .attribute("label")
            .filter(|value| !value.is_empty())
            .unwrap_or(element.text.as_str()),
    );
    node.expanded = bool_attribute(element, "expanded")?.unwrap_or(true);
    node.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
    for child in &element.children {
        node.add_child(build_tree_node(child)?);
    }
    Ok(node)
}

fn build_list_item(element: &UiElement) -> Result<ListItem, DeclarativeError> {
    if element.tag != "ListItem" {
        return Err(build_error(
            element,
            "ListView children must use <ListItem>",
        ));
    }
    let label = element
        .attribute("label")
        .filter(|value| !value.is_empty())
        .unwrap_or(element.text.as_str());
    if label.trim().is_empty() {
        return Err(build_error(element, "ListItem requires a non-empty label"));
    }
    let key = element
        .attribute("key")
        .filter(|value| !value.is_empty())
        .unwrap_or(label);
    let mut item = ListItem::new(label).with_key(key);
    if let Some(secondary) = element
        .attribute("secondary")
        .filter(|value| !value.is_empty())
    {
        item = item.with_secondary(secondary);
    }
    item.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
    Ok(item)
}

fn element_text(element: &UiElement) -> String {
    element
        .attribute("text")
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| element.text.clone())
}

fn property<'a>(element: &'a UiElement, style: &'a ResolvedStyle, name: &str) -> Option<&'a str> {
    element.attribute(name).or_else(|| style.get(name))
}

fn has_any_property(element: &UiElement, style: &ResolvedStyle, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| property(element, style, name).is_some())
}

fn number(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<f32>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_number(value, element, name))
        .transpose()
}

fn vector(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Vec2>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_vector(value, element, name))
        .transpose()
}

fn optional_vector(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Vec2>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_ordered_pair(value, element, name))
        .transpose()
}

fn size(element: &UiElement, style: &ResolvedStyle) -> Result<Option<Vec2>, DeclarativeError> {
    let width = number(element, style, "width")?;
    let height = number(element, style, "height")?;
    Ok(if width.is_some() || height.is_some() {
        Some(Vec2::new(width.unwrap_or(0.0), height.unwrap_or(0.0)))
    } else {
        None
    })
}

fn color(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Option<Color32>>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_color(value, element, name))
        .transpose()
}

fn parse_menu_entry(element: &UiElement) -> Result<MenuEntry, DeclarativeError> {
    match element.tag.as_str() {
        "MenuItem" => {
            let key = element
                .attribute("key")
                .ok_or_else(|| build_error(element, "MenuItem requires a key"))?;
            let label = element
                .attribute("label")
                .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()))
                .ok_or_else(|| build_error(element, "MenuItem requires a label"))?;
            let mut item = NavigationMenuItem::new(key, label);
            item.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
            item.danger = bool_attribute(element, "danger")?.unwrap_or(false);
            item.icon = element.attribute("icon").map(str::to_owned);
            item.extra = element.attribute("extra").map(str::to_owned);
            Ok(MenuEntry::Item(item))
        }
        "SubMenu" => {
            let key = element
                .attribute("key")
                .ok_or_else(|| build_error(element, "SubMenu requires a key"))?;
            let label = element
                .attribute("label")
                .ok_or_else(|| build_error(element, "SubMenu requires a label"))?;
            let mut submenu = NavigationSubMenu::new(key, label);
            submenu.enabled = !bool_attribute(element, "disabled")?.unwrap_or(false);
            submenu.open = bool_attribute(element, "open")?.unwrap_or(false);
            for child in &element.children {
                submenu.children.push(parse_menu_entry(child)?);
            }
            Ok(MenuEntry::SubMenu(submenu))
        }
        "MenuGroup" => {
            let label = element
                .attribute("label")
                .ok_or_else(|| build_error(element, "MenuGroup requires a label"))?;
            let mut group = NavigationMenuGroup::new(label);
            for child in &element.children {
                group.children.push(parse_menu_entry(child)?);
            }
            Ok(MenuEntry::Group(group))
        }
        "MenuDivider" => Ok(MenuEntry::Divider),
        _ => Err(build_error(
            element,
            "Menu accepts MenuItem, SubMenu, MenuGroup, and MenuDivider children",
        )),
    }
}

fn parse_dropdown_placement(
    value: &str,
    element: &UiElement,
) -> Result<DropdownPlacement, DeclarativeError> {
    let placement = match value {
        "top" => DropdownPlacement::Top,
        "top-left" | "topLeft" => DropdownPlacement::TopLeft,
        "top-right" | "topRight" => DropdownPlacement::TopRight,
        "bottom" => DropdownPlacement::Bottom,
        "bottom-left" | "bottomLeft" => DropdownPlacement::BottomLeft,
        "bottom-right" | "bottomRight" => DropdownPlacement::BottomRight,
        "left" => DropdownPlacement::Left,
        "left-top" | "leftTop" => DropdownPlacement::LeftTop,
        "left-bottom" | "leftBottom" => DropdownPlacement::LeftBottom,
        "right" => DropdownPlacement::Right,
        "right-top" | "rightTop" => DropdownPlacement::RightTop,
        "right-bottom" | "rightBottom" => DropdownPlacement::RightBottom,
        _ => {
            return Err(build_error(
                element,
                format!("unsupported Dropdown placement '{value}'"),
            ));
        }
    };
    Ok(placement)
}

fn bool_property(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<bool>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_bool(value, element, name))
        .transpose()
}

fn u64_property(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<u64>, DeclarativeError> {
    property(element, style, name)
        .map(|value| {
            value.trim().parse::<u64>().map_err(|_| {
                build_error(
                    element,
                    format!("'{name}' must be a non-negative integer, got '{value}'"),
                )
            })
        })
        .transpose()
}

fn parse_badge_size(value: &str, element: &UiElement) -> Result<BadgeSize, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "medium" | "default" => Ok(BadgeSize::Medium),
        "small" => Ok(BadgeSize::Small),
        _ => Err(build_error(
            element,
            format!("unsupported Badge size '{value}'"),
        )),
    }
}

fn parse_badge_status(value: &str, element: &UiElement) -> Result<BadgeStatus, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "success" => Ok(BadgeStatus::Success),
        "processing" => Ok(BadgeStatus::Processing),
        "default" => Ok(BadgeStatus::Default),
        "error" => Ok(BadgeStatus::Error),
        "warning" => Ok(BadgeStatus::Warning),
        _ => Err(build_error(
            element,
            format!("unsupported Badge status '{value}'"),
        )),
    }
}

fn parse_badge_ribbon_placement(
    value: &str,
    element: &UiElement,
) -> Result<BadgeRibbonPlacement, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "start" => Ok(BadgeRibbonPlacement::Start),
        "end" => Ok(BadgeRibbonPlacement::End),
        _ => Err(build_error(
            element,
            format!("unsupported BadgeRibbon placement '{value}'"),
        )),
    }
}

fn float_attribute(element: &UiElement, name: &str) -> Result<Option<f32>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| parse_number(value, element, name))
        .transpose()
}

fn usize_attribute(element: &UiElement, name: &str) -> Result<Option<usize>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| build_error(element, format!("'{name}' must be an integer")))
        })
        .transpose()
}

fn bool_attribute(element: &UiElement, name: &str) -> Result<Option<bool>, DeclarativeError> {
    element
        .attribute(name)
        .map(|value| parse_bool(value, element, name))
        .transpose()
}

fn parse_number(value: &str, element: &UiElement, name: &str) -> Result<f32, DeclarativeError> {
    value
        .trim()
        .trim_end_matches("px")
        .trim()
        .parse::<f32>()
        .map_err(|_| build_error(element, format!("'{name}' must be a number, got '{value}'")))
}

fn parse_vector(value: &str, element: &UiElement, name: &str) -> Result<Vec2, DeclarativeError> {
    let values = value
        .split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| parse_number(part, element, name))
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [both] => Ok(Vec2::splat(*both)),
        [vertical, horizontal] => Ok(Vec2::new(*horizontal, *vertical)),
        _ => Err(build_error(
            element,
            format!("'{name}' expects one value or 'vertical horizontal'"),
        )),
    }
}

fn parse_ordered_pair(
    value: &str,
    element: &UiElement,
    name: &str,
) -> Result<Vec2, DeclarativeError> {
    let values = value
        .split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| parse_number(part, element, name))
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [both] => Ok(Vec2::splat(*both)),
        [x, y] => Ok(Vec2::new(*x, *y)),
        _ => Err(build_error(
            element,
            format!("'{name}' expects one value or 'x y'"),
        )),
    }
}

fn parse_color(
    value: &str,
    element: &UiElement,
    name: &str,
) -> Result<Option<Color32>, DeclarativeError> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") || value.eq_ignore_ascii_case("transparent") {
        return Ok(None);
    }
    let Some(hex) = value.strip_prefix('#') else {
        return Err(build_error(
            element,
            format!("'{name}' expects #RRGGBB, #RRGGBBAA, or none"),
        ));
    };
    let parse = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&hex[range], 16)
            .map_err(|_| build_error(element, format!("invalid color '{value}'")))
    };
    match hex.len() {
        6 => Ok(Some(Color32::from_rgb(
            parse(0..2)?,
            parse(2..4)?,
            parse(4..6)?,
        ))),
        8 => Ok(Some(Color32::from_rgba_unmultiplied(
            parse(0..2)?,
            parse(2..4)?,
            parse(4..6)?,
            parse(6..8)?,
        ))),
        _ => Err(build_error(element, format!("invalid color '{value}'"))),
    }
}

fn parse_bound_color(value: &str) -> Option<Color32> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let hex = value.strip_prefix('#')?;
    let component = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).ok();
    match hex.len() {
        6 => Some(Color32::from_rgb(
            component(0)?,
            component(2)?,
            component(4)?,
        )),
        8 => Some(Color32::from_rgba_unmultiplied(
            component(0)?,
            component(2)?,
            component(4)?,
            component(6)?,
        )),
        _ => None,
    }
}

fn format_bound_color(color: Color32) -> String {
    let [r, g, b, a] = color.to_rgba();
    if a < 255 {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

fn parse_bool(value: &str, element: &UiElement, name: &str) -> Result<bool, DeclarativeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(build_error(
            element,
            format!("'{name}' must be true or false"),
        )),
    }
}

fn build_error(element: &UiElement, message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: element.tag.clone(),
        message: message.into(),
    }
}

fn parse_simple_svg_icon(
    element: &UiElement,
    path: &str,
    view_box: &str,
    mode: &str,
    stroke_width: f32,
) -> Result<Arc<SvgIcon>, DeclarativeError> {
    let path = escape_xml_attribute(path);
    let view_box = escape_xml_attribute(view_box);
    let paint = match mode {
        "fill" => "fill=\"#000000\"".to_owned(),
        "stroke" => format!(
            "fill=\"none\" stroke=\"#000000\" stroke-width=\"{}\" stroke-linecap=\"round\"",
            stroke_width.max(0.1)
        ),
        value => {
            return Err(build_error(
                element,
                format!("SVG mode must be fill or stroke, got '{value}'"),
            ));
        }
    };
    let source = format!("<svg viewBox=\"{view_box}\"><path d=\"{path}\" {paint}/></svg>");
    SvgIcon::parse(&source)
        .map(Arc::new)
        .map_err(|error| build_error(element, format!("invalid SVG icon: {error}")))
}

fn escape_xml_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FontAtlas, Theme, UiRuntime};

    fn build(source: &str) -> BuildOutput {
        UiDocument::parse(source)
            .unwrap()
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .unwrap()
    }

    fn scene_from(output: &mut BuildOutput) -> UiScene {
        let mut root = Panel::new();
        root.set_padding(0.0);
        let mut size_box = SizeBox::new();
        size_box.set_child(output.take_root());
        root.push(size_box);
        UiScene::with_font(root, FontAtlas::default())
    }

    #[test]
    fn registry_owns_builtin_and_custom_widget_descriptors() {
        let mut registry = WidgetFactoryRegistry::new();
        assert!(registry.contains("Panel"));
        assert!(registry.contains("Button"));
        assert!(registry.contains("DetailsPanel"));
        assert!(!registry.contains("ProductCard"));

        registry.register("ProductCard", |_, _| Ok(Box::new(Label::new("Product"))));
        assert!(registry.contains("ProductCard"));

        let output = UiDocument::parse("<ProductCard id=\"card\"/>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .unwrap();
        assert!(output.id("card").is_some());
    }

    #[test]
    fn registry_exposes_complete_deterministic_builtin_schema() {
        let registry = WidgetFactoryRegistry::new();
        let descriptors = registry.descriptors();
        assert_eq!(descriptors.len(), 35);
        assert!(descriptors.windows(2).all(|pair| pair[0].tag < pair[1].tag));
        assert!(descriptors.iter().all(|descriptor| descriptor.builtin));
        assert!(
            descriptors
                .iter()
                .all(|descriptor| !descriptor.style_properties.is_empty())
        );

        let button = registry.descriptor("Button").unwrap();
        assert_eq!(button.default_binding, Some(BindingProperty::Text));
        assert!(
            button
                .properties
                .iter()
                .any(|property| property == "on-click")
        );
        assert_eq!(button.actions, vec![UiActionKind::Activated]);
        assert_eq!(button.child_policy, WidgetChildPolicy::None);

        assert_eq!(
            registry.descriptor("Panel").unwrap().child_policy,
            WidgetChildPolicy::Multiple
        );
        assert_eq!(
            registry.descriptor("Frame").unwrap().child_policy,
            WidgetChildPolicy::OptionalSingle
        );
        assert_eq!(
            registry.descriptor("Collapse").unwrap().child_policy,
            WidgetChildPolicy::KeyedMultiple
        );
    }

    #[test]
    fn custom_descriptor_preserves_editor_contract() {
        let mut registry = WidgetFactoryRegistry::new();
        let descriptor = WidgetDescriptor {
            tag: "ProductCard".into(),
            default_binding: Some(BindingProperty::Text),
            properties: vec!["title".into(), "price".into()],
            style_properties: vec!["background".into()],
            actions: vec![UiActionKind::Activated],
            child_policy: WidgetChildPolicy::OptionalSingle,
            builtin: true,
        };
        registry.register_descriptor(descriptor, |_, _| Ok(Box::new(Label::new("Product"))));

        let descriptor = registry.descriptor("ProductCard").unwrap();
        assert!(!descriptor.builtin);
        assert_eq!(descriptor.default_binding, Some(BindingProperty::Text));
        assert_eq!(descriptor.properties, vec!["title", "price"]);
        assert_eq!(descriptor.actions, vec![UiActionKind::Activated]);
        assert_eq!(descriptor.child_policy, WidgetChildPolicy::OptionalSingle);
    }

    #[test]
    fn builds_mvp_layout_and_indexes_ids() {
        let mut output = build(
            r#"
            <DockPanel id="shell" padding="0">
              <Top size="40"><HBox><Button id="save" text="Save" on-click="save"/></HBox></Top>
              <Left size="180"><VBox><Label text="Assets"/></VBox></Left>
              <Center><GridPanel><InputNumber id="height" row="0" column="1"/></GridPanel></Center>
            </DockPanel>
            "#,
        );
        assert!(output.id("shell").is_some());
        let save = output.id("save").unwrap();
        assert_eq!(output.commands().command_for(save), Some("save"));
        let scene = scene_from(&mut output);
        let mut runtime = UiRuntime::new(scene);
        let mesh = runtime.render(Vec2::new(800.0, 600.0));
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }

    #[test]
    fn builds_dock_splitter_visual_and_hit_width_independently() {
        let mut output = build(
            r#"
            <DockPanel splitter-size="1" splitter-hit-extend="5">
              <Left size="180" resizable="true"><Label text="Side"/></Left>
              <Center><Label text="Content"/></Center>
            </DockPanel>
            "#,
        );
        let root = output.take_root();
        let dock = root
            .as_any()
            .downcast_ref::<DockPanel>()
            .expect("dock root");
        assert_eq!(dock.style().splitter_size, 1.0);
        assert_eq!(dock.style().splitter_hit_extend, 5.0);
    }

    #[test]
    fn builds_retainer_with_indexed_content() {
        let mut output = build(
            r#"
            <Retainer id="preview-cache" clip-content="true">
              <Label id="preview-label" text="Cached preview"/>
            </Retainer>
            "#,
        );
        assert!(output.id("preview-cache").is_some());
        assert!(output.id("preview-label").is_some());
        let scene = scene_from(&mut output);
        let retainer = scene
            .widget(output.id("preview-cache").unwrap())
            .and_then(|widget| widget.as_any().downcast_ref::<RetainerPanel>())
            .expect("retainer exists");
        assert!(retainer.clip_content());
    }

    #[test]
    fn builds_badge_count_status_and_wrapped_content() {
        let styles =
            StyleSheet::parse(".inbox-badge { color: #eb5d64; text-color: #ffffff; dot-size: 8; }")
                .unwrap();
        let mut output = UiDocument::parse(
            r#"
            <HBox>
              <Badge id="inbox" class="inbox-badge" count="128" overflow-count="99"
                     size="small" offset="4 -2">
                <Button id="inbox-button" text="Inbox"/>
              </Badge>
              <Badge id="health" status="success" text="Ready"/>
              <BadgeRibbon id="promo" text="NEW" placement="start">
                <Button id="promo-content" text="Feature"/>
              </BadgeRibbon>
            </HBox>
            "#,
        )
        .unwrap()
        .build(&styles, &WidgetFactoryRegistry::new())
        .unwrap();

        let inbox_id = output.id("inbox").unwrap();
        let health_id = output.id("health").unwrap();
        let promo_id = output.id("promo").unwrap();
        assert!(output.id("inbox-button").is_some());
        assert!(output.id("promo-content").is_some());
        let scene = scene_from(&mut output);
        let inbox = scene
            .widget(inbox_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Badge>())
            .expect("count Badge exists");
        assert_eq!(inbox.display_text().as_deref(), Some("99+"));
        assert_eq!(inbox.size(), BadgeSize::Small);
        assert_eq!(inbox.offset(), Vec2::new(4.0, -2.0));
        assert!(inbox.content().is_some());

        let health = scene
            .widget(health_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Badge>())
            .expect("status Badge exists");
        assert_eq!(
            health.indicator(),
            crate::widgets::BadgeIndicator::Status(BadgeStatus::Success)
        );
        assert_eq!(health.status_text(), "Ready");

        let promo = scene
            .widget(promo_id)
            .and_then(|widget| widget.as_any().downcast_ref::<BadgeRibbon>())
            .expect("BadgeRibbon exists");
        assert_eq!(promo.text(), "NEW");
        assert_eq!(promo.placement(), BadgeRibbonPlacement::Start);
    }

    #[test]
    fn badge_default_binding_updates_count() {
        let mut output = build(r#"<Badge id="count" count="1" bind="inbox.unread"/>"#);
        let badge_id = output.id("count").unwrap();
        let mut scene = scene_from(&mut output);
        let values = BTreeMap::from([("inbox.unread".into(), UiValue::Number(23.0))]);

        assert!(output.apply_bindings(&mut scene, &values));
        let badge = scene
            .widget(badge_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Badge>())
            .unwrap();
        assert_eq!(badge.count(), Some(23));
        assert_eq!(badge.display_text().as_deref(), Some("23"));
    }

    #[test]
    fn builds_navigation_menu_from_xml() {
        let styles = StyleSheet::parse(
            ".main-menu { background: #001529; color: #ffffff; selected-background: #1677ff; }",
        )
        .unwrap();
        let mut output = UiDocument::parse(
            r#"
            <Menu id="navigation" class="main-menu" mode="inline" selected-key="home">
              <MenuItem key="home" label="首页" icon="⌂"/>
              <SubMenu key="assets" label="素材" open="true">
                <MenuItem key="models" label="模型" extra="⌘M"/>
                <MenuItem key="delete" label="删除" danger="true"/>
              </SubMenu>
              <MenuDivider/>
              <MenuGroup label="系统">
                <MenuItem key="settings" label="设置" disabled="true"/>
              </MenuGroup>
            </Menu>
            "#,
        )
        .unwrap()
        .build(&styles, &WidgetFactoryRegistry::new())
        .unwrap();

        assert!(output.id("navigation").is_some());
        let root = output.take_root();
        let menu = root
            .as_any()
            .downcast_ref::<Menu>()
            .expect("Menu XML should build a Menu widget");
        assert_eq!(menu.mode(), MenuMode::Inline);
        assert_eq!(menu.selected_key(), Some("home"));
        assert_eq!(menu.entries().len(), 4);
        assert_eq!(menu.style().background, Color32::from_rgb(0, 21, 41));
    }

    #[test]
    fn builds_list_view_with_secondary_text_selection_and_disabled_item() {
        let mut output = build(
            r#"
            <ListView id="events" selected="print">
              <ListItem key="begin" label="BeginPlay" secondary="事件"/>
              <ListItem key="print" label="Print String" secondary="工具"/>
              <ListItem key="disabled" label="Unavailable" disabled="true"/>
            </ListView>
            "#,
        );
        let root = output.take_root();
        let list = root
            .as_any()
            .downcast_ref::<ListView>()
            .expect("ListView XML should build a ListView widget");
        assert_eq!(list.items().len(), 3);
        assert_eq!(list.items()[0].secondary.as_deref(), Some("事件"));
        assert_eq!(list.selected(), Some(list.items()[1].id));
        assert!(!list.items()[2].enabled);
    }

    #[test]
    fn rejects_duplicate_list_item_keys() {
        let document = UiDocument::parse(
            r#"
            <ListView>
              <ListItem key="same" label="One"/>
              <ListItem key="same" label="Two"/>
            </ListView>
            "#,
        )
        .unwrap();
        let error = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .err()
            .expect("duplicate ListItem keys must fail");
        assert!(error.to_string().contains("duplicate ListItem key 'same'"));
    }

    #[test]
    fn unstyled_declarative_widgets_remain_theme_managed() {
        let mut switch_output = build(r#"<Switch/>"#);
        let mut switch = switch_output.take_root();
        switch.apply_theme(&Theme::light());
        assert_eq!(
            switch
                .as_any()
                .downcast_ref::<Switch>()
                .unwrap()
                .style()
                .background_on,
            Theme::light().palette.accent
        );

        let mut list_output = build(r#"<ListView><ListItem key="one" label="One"/></ListView>"#);
        let mut list = list_output.take_root();
        list.apply_theme(&Theme::light());
        assert_eq!(
            list.as_any()
                .downcast_ref::<ListView>()
                .unwrap()
                .style()
                .background,
            Some(Theme::light().palette.field)
        );
    }

    #[test]
    fn builds_dropdown_from_xml() {
        let styles = StyleSheet::parse(
            ".command-dropdown { popup-background: #001529; popup-color: #ffffff; popup-min-width: 188; }",
        )
        .unwrap();
        let mut output = UiDocument::parse(
            r#"
            <Dropdown id="export-menu" class="command-dropdown" label="导出"
                      trigger="click" placement="bottom-right" arrow="true">
              <MenuItem key="export.image" label="导出图片" extra="⌘E"/>
              <MenuItem key="export.pdf" label="导出 PDF"/>
              <MenuDivider/>
              <MenuItem key="export.clear" label="清除记录" danger="true"/>
            </Dropdown>
            "#,
        )
        .unwrap()
        .build(&styles, &WidgetFactoryRegistry::new())
        .unwrap();

        assert!(output.id("export-menu").is_some());
        let root = output.take_root();
        let dropdown = root
            .as_any()
            .downcast_ref::<Dropdown>()
            .expect("Dropdown XML should build a Dropdown widget");
        assert_eq!(dropdown.label(), "导出");
        assert_eq!(dropdown.trigger(), DropdownTrigger::Click);
        assert_eq!(dropdown.placement(), DropdownPlacement::BottomRight);
        assert_eq!(dropdown.menu().entries().len(), 4);
        assert_eq!(
            dropdown.menu().style().background,
            Color32::from_rgb(0, 21, 41)
        );
        assert_eq!(dropdown.style().popup_min_width, 188.0);
    }

    #[test]
    fn builds_text_input_state_attributes() {
        let mut output =
            build(r#"<TextInput id="name" text="Cell" readonly="true" error="名称已存在"/>"#);
        let root = output.take_root();
        let input = root
            .as_any()
            .downcast_ref::<TextInput>()
            .expect("TextInput XML should build a TextInput widget");
        assert!(input.is_read_only());
        assert!(input.is_enabled());
        assert_eq!(input.error(), Some("名称已存在"));
    }

    #[test]
    fn builds_tree_view_and_inspector_from_xml() {
        let mut output = build(
            r#"
            <DockPanel>
              <Left size="220">
                <TreeView id="hierarchy">
                  <TreeNode label="Canvas" expanded="true">
                    <TreeNode label="Button"/>
                  </TreeNode>
                </TreeView>
              </Left>
              <Center>
                <Inspector id="details" title="Inspector" subtitle="Selected widget"/>
              </Center>
            </DockPanel>
            "#,
        );
        let hierarchy = output.id("hierarchy").unwrap();
        let details = output.id("details").unwrap();
        let scene = scene_from(&mut output);
        let tree = scene
            .widget(hierarchy)
            .unwrap()
            .as_any()
            .downcast_ref::<TreeView>()
            .unwrap();
        assert_eq!(tree.roots().len(), 1);
        assert_eq!(tree.roots()[0].children.len(), 1);
        assert!(
            scene
                .widget(details)
                .unwrap()
                .as_any()
                .downcast_ref::<Inspector>()
                .is_some()
        );
    }

    #[test]
    fn applies_and_captures_number_binding() {
        let mut output =
            build(r#"<Panel><InputNumber id="height" bind="floor.height" value="120"/></Panel>"#);
        let input_id = output.id("height").unwrap();
        let mut scene = scene_from(&mut output);
        let mut values = BTreeMap::from([("floor.height".into(), UiValue::Number(2800.0))]);
        assert!(output.apply_bindings(&mut scene, &values));
        let input = scene
            .widget(input_id)
            .unwrap()
            .as_any()
            .downcast_ref::<InputNumber>()
            .unwrap();
        assert_eq!(input.value(), 2800.0);

        let mut frame = UiFrame::default();
        frame
            .input_number_events
            .push((input_id, InputNumberEvent::Changed(3000.0)));
        assert!(output.capture_bindings(&scene, &frame, &mut values));
        assert_eq!(values["floor.height"], UiValue::Number(3000.0));
    }

    #[test]
    fn builds_and_binds_time_picker() {
        let mut output = build(
            r#"<TimePicker id="start" bind="schedule.start" value="13:30:00"
                format="HH:mm:ss" minute-step="5" show-now="true"/>"#,
        );
        let picker_id = output.id("start").unwrap();
        let mut scene = scene_from(&mut output);
        let picker = scene
            .widget(picker_id)
            .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::TimePicker>())
            .unwrap();
        assert_eq!(picker.value(), crate::widgets::TimeValue::parse("13:30:00"));
        assert_eq!(picker.minute_step(), 5);
        assert!(picker.show_now());

        let mut values =
            BTreeMap::from([("schedule.start".into(), UiValue::Text("08:05:00".into()))]);
        assert!(output.apply_bindings(&mut scene, &values));
        let picker = scene
            .widget(picker_id)
            .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::TimePicker>())
            .unwrap();
        assert_eq!(picker.value(), crate::widgets::TimeValue::parse("08:05:00"));

        let mut frame = UiFrame::default();
        frame.time_picker_events.push((
            picker_id,
            crate::widgets::TimePickerEvent::Changed(
                crate::widgets::TimeValue::from_hms(9, 10, 0).unwrap(),
            ),
        ));
        assert!(output.capture_bindings(&scene, &frame, &mut values));
        assert_eq!(values["schedule.start"], UiValue::Text("09:10:00".into()));
    }

    #[test]
    fn builds_and_binds_date_picker() {
        let mut output = build(
            r#"<DatePicker id="birthday" bind="profile.birthday" value="2026-08-15"
                format="YYYY/MM/DD" min-date="2000-01-01" max-date="2030-12-31"
                show-today="false"/>"#,
        );
        let picker_id = output.id("birthday").unwrap();
        let mut scene = scene_from(&mut output);
        let picker = scene
            .widget(picker_id)
            .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::DatePicker>())
            .unwrap();
        assert_eq!(
            picker.value(),
            crate::widgets::DateValue::parse("2026-08-15")
        );
        assert_eq!(
            picker.min_date(),
            crate::widgets::DateValue::parse("2000-01-01")
        );
        assert_eq!(
            picker.max_date(),
            crate::widgets::DateValue::parse("2030-12-31")
        );
        assert!(!picker.show_today());

        let mut values = BTreeMap::from([(
            "profile.birthday".into(),
            UiValue::Text("2025/07/04".into()),
        )]);
        assert!(output.apply_bindings(&mut scene, &values));
        let picker = scene
            .widget(picker_id)
            .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::DatePicker>())
            .unwrap();
        assert_eq!(
            picker.value(),
            crate::widgets::DateValue::parse("2025-07-04")
        );

        let mut frame = UiFrame::default();
        frame.date_picker_events.push((
            picker_id,
            crate::widgets::DatePickerEvent::Changed(
                crate::widgets::DateValue::from_ymd(2024, 2, 29).unwrap(),
            ),
        ));
        assert!(output.capture_bindings(&scene, &frame, &mut values));
        assert_eq!(
            values["profile.birthday"],
            UiValue::Text("2024/02/29".into())
        );
    }

    #[test]
    fn rejects_reversed_date_picker_range() {
        let document =
            UiDocument::parse(r#"<DatePicker min-date="2026-12-31" max-date="2026-01-01"/>"#)
                .unwrap();
        let error = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .err()
            .expect("reversed DatePicker range must fail");
        assert!(
            error
                .to_string()
                .contains("min-date must not be after max-date")
        );
    }

    #[test]
    fn builds_message_host_with_initial_keyed_item() {
        let mut output = build(
            r#"<Message id="messages" content="Compiling" kind="loading" duration="0"
                key="compile" max-count="3" top="32"/>"#,
        );
        let id = output.id("messages").unwrap();
        let scene = scene_from(&mut output);
        let message = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<crate::widgets::Message>())
            .unwrap();
        assert_eq!(message.max_count(), 3);
        assert_eq!(message.top(), 32.0);
        assert_eq!(message.items().len(), 1);
        assert_eq!(
            message.items()[0].kind(),
            crate::widgets::MessageKind::Loading
        );
        assert_eq!(message.items()[0].key(), Some("compile"));
        assert_eq!(message.items()[0].remaining(), None);
    }

    #[test]
    fn rejects_zero_message_max_count() {
        let document = UiDocument::parse(r#"<Message max-count="0"/>"#).unwrap();
        let error = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .err()
            .expect("zero Message max-count must fail");
        assert!(error.to_string().contains("max-count must be at least 1"));
    }

    #[test]
    fn builds_collapse_with_arbitrary_widget_content() {
        let mut output = build(
            r#"
            <Collapse id="sections" accordion="true" size="large" active-keys="general">
              <CollapseItem key="general" label="General" extra="Ready"
                  icon-path="M12 2 L22 12 L12 22 L2 12 Z">
                <VBox><Label id="inside-collapse" text="Body"/></VBox>
              </CollapseItem>
              <CollapseItem key="advanced" label="Advanced" collapsible="icon">
                <Button text="Action"/>
              </CollapseItem>
            </Collapse>
            "#,
        );
        assert!(output.id("inside-collapse").is_some());
        let id = output.id("sections").unwrap();
        let scene = scene_from(&mut output);
        let collapse = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Collapse>())
            .unwrap();
        assert!(collapse.accordion());
        assert_eq!(collapse.size(), CollapseSize::Large);
        assert_eq!(collapse.active_keys(), vec!["general"]);
        assert!(collapse.item("general").unwrap().svg_icon().is_some());
        assert_eq!(
            collapse.item("advanced").unwrap().trigger(),
            CollapseTrigger::Icon
        );
    }

    #[test]
    fn rejects_duplicate_collapse_item_keys() {
        let document = UiDocument::parse(
            r#"
            <Collapse>
              <CollapseItem key="same" label="One"><Label text="1"/></CollapseItem>
              <CollapseItem key="same" label="Two"><Label text="2"/></CollapseItem>
            </Collapse>
            "#,
        )
        .unwrap();
        let error = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .err()
            .expect("duplicate CollapseItem keys must fail");
        assert!(
            error
                .to_string()
                .contains("duplicate CollapseItem key 'same'")
        );
    }

    #[test]
    fn builds_simple_svg_icon_from_path_data() {
        let mut output = build(
            r##"<Icon id="save-icon" svg-path="M4 3 H18 L21 6 V21 H3 V3 Z"
                view-box="0 0 24 24" svg-mode="stroke" stroke-width="1.5"
                size="24" color="#58d88b" background="none"/>"##,
        );
        let id = output.id("save-icon").unwrap();
        let mut scene = scene_from(&mut output);
        let icon = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Icon>())
            .unwrap();
        assert!(icon.svg_icon().is_some());
        assert_eq!(icon.style().size, 24.0);
        let mesh = scene.render(Vec2::new(80.0, 80.0));
        assert!(!mesh.vertices.is_empty());
    }

    #[test]
    fn builds_select_with_stable_values_search_and_disabled_option() {
        let mut output = build(
            r#"
            <Select id="target" value="web" allow-clear="true" show-search="true"
                    bind="build.target">
              <Option value="desktop" label="桌面端"/>
              <Option value="web" label="浏览器"/>
              <Option value="soon" label="即将支持" disabled="true"/>
            </Select>
            "#,
        );
        let id = output.id("target").unwrap();
        let mut scene = scene_from(&mut output);
        let select = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Select>())
            .unwrap();
        assert_eq!(select.value(), Some("web"));
        assert!(select.show_search());
        assert!(select.allow_clear());
        assert!(select.options()[2].is_disabled());

        let values = BTreeMap::from([("build.target".into(), UiValue::Text("desktop".into()))]);
        assert!(output.apply_bindings(&mut scene, &values));
        let select = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Select>())
            .unwrap();
        assert_eq!(select.value(), Some("desktop"));
    }

    #[test]
    fn builds_color_picker_with_compact_public_options() {
        let mut output = build(
            r##"<ColorPicker id="accent" value="#1677FF80" format="rgb"
                 allow-clear="true" disabled-alpha="false" show-text="true"
                 presets="#1677FF,#58D88B,#F2B84B" bind="theme.accent"/>"##,
        );
        let id = output.id("accent").unwrap();
        let mut scene = scene_from(&mut output);
        let picker = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<ColorPicker>())
            .unwrap();
        assert_eq!(picker.format(), ColorFormat::Rgb);
        assert_eq!(picker.presets().len(), 3);
        assert!(picker.allow_clear());
        assert_eq!(picker.color().to_rgba()[3], 0x80);

        let values = BTreeMap::from([("theme.accent".into(), UiValue::Text("#EB5D64".into()))]);
        assert!(output.apply_bindings(&mut scene, &values));
        let picker = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<ColorPicker>())
            .unwrap();
        assert_eq!(picker.color(), Color32::from_rgb(0xeb, 0x5d, 0x64));
    }
}
