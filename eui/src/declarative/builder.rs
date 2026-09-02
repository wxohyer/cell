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
    FontFamilyList, Frame, FrameBrush, FrameRole, ImageHandle, Margin, NineSlice, NineSliceBrush,
    SdfBrush, SdfGlow, Shadow, Theme,
    layout::{
        Canvas, DockItem, DockPanel, DockSize, GridPanel, HBox, Panel, SizeBox, UniformGridPanel,
        VBox, WrapBox,
    },
    widgets::{
        ApplicationLayerHost, AutoComplete, AutoCompleteOption, Badge, BadgeRibbon,
        BadgeRibbonPlacement, BadgeRibbonStyle, BadgeSize, BadgeStatus, BadgeStyle, Button,
        ButtonStyle, ButtonVisual, Checkbox, Collapse, CollapseIconMode, CollapseItem,
        CollapseSize, CollapseTrigger, ColorFormat, ColorPicker, ContextMenu, DatePicker,
        DateValue, Divider, DividerOrientation, Drawer, DrawerPlacement, Dropdown,
        DropdownPlacement, DropdownTrigger, FrameClip, FrameContainer, Icon, Image, ImageSource,
        InputNumber, Inspector, InspectorCategory, InspectorProperty, InspectorStyle,
        InspectorValue, Label, LabelStyle, LayoutParticipation, ListItem, ListView, ListViewStyle,
        Menu, MenuEntry, MenuItem as ContextMenuItem, MenuMode, Message, MessageConfig,
        MessageKind, Modal, ModalStyle, NavigationMenuGroup, NavigationMenuItem, NavigationSubMenu,
        Popconfirm, Popover, ProgressBar, RadioButton, RetainerPanel, ScrollView, SegmentedControl,
        Select, SelectOption, Slider, Switch, TabBarVisibility, TabPage, TabView, Text, TextInput,
        TimePicker, TimeValue, TreeNode, TreeView, TreeViewStyle, Typography, TypographyCopyable,
        TypographyDecorations, TypographyEditable, TypographyEllipsis, TypographyTone,
        TypographyVariant, UiActionKind, UiFrame, UiScene, Widget, WidgetId, WidgetRef, Window,
    },
};

use super::{DeclarativeError, ResolvedStyle, StyleSheet, UiDocument, UiElement};

type Factory = dyn Fn(
    &mut dyn WidgetBuildContext,
    &UiElement,
    &ResolvedStyle,
) -> Result<WidgetRef, DeclarativeError>;
type BuiltinFactory =
    for<'a> fn(&mut Builder<'a>, &UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError>;

#[derive(Clone)]
enum RegisteredFactory {
    Builtin(BuiltinFactory),
    Custom(Arc<Factory>),
}

#[derive(Clone)]
struct FactoryRegistration {
    build: RegisteredFactory,
    descriptor: WidgetDescriptor,
    binding: Option<WidgetBindingAdapter>,
}

/// Declarative child topology accepted by a widget descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WidgetChildPolicy {
    None,
    Single,
    OptionalSingle,
    Multiple,
    KeyedMultiple,
}

/// Restricted recursive build access supplied to registered composite widgets.
///
/// Child IDs, bindings and commands built through this context enter the same
/// document indexes as EUI built-ins.
pub trait WidgetBuildContext {
    fn build_widget(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError>;
}

/// Queryable declarative contract used by editors, validators and documentation tools.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WidgetDescriptor {
    pub tag: String,
    pub default_binding: Option<BindingProperty>,
    pub binding_properties: Vec<BindingProperty>,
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
            binding_properties: Vec::new(),
            properties: Vec::new(),
            style_properties: Vec::new(),
            actions: Vec::new(),
            child_policy: WidgetChildPolicy::None,
            builtin: false,
        }
    }
}

/// Type-erased binding operations registered together with a widget factory.
///
/// Keeping this adapter in the registry means the binding runtime never needs
/// a central concrete-widget downcast chain. Custom widgets can participate in
/// the same two-way binding path as built-ins.
#[derive(Clone, Copy)]
pub struct WidgetBindingAdapter {
    apply: fn(&mut dyn Widget, BindingProperty, &UiValue) -> bool,
    capture: fn(&dyn Widget, BindingProperty, &crate::widgets::UiAction) -> Option<UiValue>,
}

impl WidgetBindingAdapter {
    pub fn new(
        apply: fn(&mut dyn Widget, BindingProperty, &UiValue) -> bool,
        capture: fn(&dyn Widget, BindingProperty, &crate::widgets::UiAction) -> Option<UiValue>,
    ) -> Self {
        Self { apply, capture }
    }

    fn apply(self, widget: &mut dyn Widget, property: BindingProperty, value: &UiValue) -> bool {
        (self.apply)(widget, property, value)
    }

    fn capture(
        self,
        widget: &dyn Widget,
        property: BindingProperty,
        action: &crate::widgets::UiAction,
    ) -> Option<UiValue> {
        (self.capture)(widget, property, action)
    }
}

/// XML 标签到控件构造器的统一注册表。
///
/// 内置控件和应用自定义叶子控件共用同一个查询入口；内置描述还携带默认
/// 绑定属性，避免构建器、绑定器分别维护重复的标签列表。
pub struct WidgetFactoryRegistry {
    registrations: HashMap<String, FactoryRegistration>,
    images: HashMap<String, DeclarativeImageResource>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeclarativeImageResource {
    pub handle: ImageHandle,
    pub size: Vec2,
    pub sdf_distance_range: Option<f32>,
}

impl Default for WidgetFactoryRegistry {
    fn default() -> Self {
        let mut registry = Self {
            registrations: HashMap::new(),
            images: HashMap::new(),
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

    pub fn set_image_resource(
        &mut self,
        name: impl Into<String>,
        resource: DeclarativeImageResource,
    ) -> Option<DeclarativeImageResource> {
        self.images.insert(name.into(), resource)
    }

    pub fn image_resource(&self, name: &str) -> Option<DeclarativeImageResource> {
        self.images.get(name).copied()
    }

    pub fn register<F>(
        &mut self,
        tag: impl Into<String>,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let tag = tag.into();
        self.register_descriptor(WidgetDescriptor::custom(tag), factory)
    }

    /// Registers a custom factory together with its editor/validation schema.
    pub fn register_descriptor<F>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let factory =
            move |_: &mut dyn WidgetBuildContext, element: &UiElement, style: &ResolvedStyle| {
                factory(element, style)
            };
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, false)?;
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                build: RegisteredFactory::Custom(Arc::new(factory)),
                descriptor,
                binding: None,
            },
        );
        Ok(())
    }

    /// Registers a custom widget with a complete two-way binding adapter.
    pub fn register_bindable_descriptor<F>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        binding: WidgetBindingAdapter,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError> + 'static,
    {
        let factory =
            move |_: &mut dyn WidgetBuildContext, element: &UiElement, style: &ResolvedStyle| {
                factory(element, style)
            };
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, true)?;
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                build: RegisteredFactory::Custom(Arc::new(factory)),
                descriptor,
                binding: Some(binding),
            },
        );
        Ok(())
    }

    /// Registers a custom container whose factory can recursively build children.
    pub fn register_composite_descriptor<F>(
        &mut self,
        descriptor: WidgetDescriptor,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(
                &mut dyn WidgetBuildContext,
                &UiElement,
                &ResolvedStyle,
            ) -> Result<WidgetRef, DeclarativeError>
            + 'static,
    {
        self.register_composite(descriptor, None, factory)
    }

    /// Registers a custom container with recursive children and two-way binding.
    pub fn register_bindable_composite_descriptor<F>(
        &mut self,
        descriptor: WidgetDescriptor,
        binding: WidgetBindingAdapter,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(
                &mut dyn WidgetBuildContext,
                &UiElement,
                &ResolvedStyle,
            ) -> Result<WidgetRef, DeclarativeError>
            + 'static,
    {
        self.register_composite(descriptor, Some(binding), factory)
    }

    fn register_composite<F>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        binding: Option<WidgetBindingAdapter>,
        factory: F,
    ) -> Result<(), DeclarativeError>
    where
        F: Fn(
                &mut dyn WidgetBuildContext,
                &UiElement,
                &ResolvedStyle,
            ) -> Result<WidgetRef, DeclarativeError>
            + 'static,
    {
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, binding.is_some())?;
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                build: RegisteredFactory::Custom(Arc::new(factory)),
                descriptor,
                binding,
            },
        );
        Ok(())
    }

    /// Returns whether a built-in or custom factory owns this tag.
    pub fn contains(&self, tag: &str) -> bool {
        self.registrations.contains_key(tag)
    }

    /// Returns the complete declarative contract for one registered tag.
    pub fn descriptor(&self, tag: &str) -> Option<WidgetDescriptor> {
        self.registrations
            .get(tag)
            .map(|entry| entry.descriptor.clone())
    }

    /// Returns every registered descriptor in deterministic tag order.
    pub fn descriptors(&self) -> Vec<WidgetDescriptor> {
        let mut descriptors = self
            .registrations
            .values()
            .map(|entry| entry.descriptor.clone())
            .collect::<Vec<_>>();
        descriptors.sort_by(|left, right| left.tag.cmp(&right.tag));
        descriptors
    }

    fn registration(&self, tag: &str) -> Option<FactoryRegistration> {
        self.registrations.get(tag).cloned()
    }

    fn validate_custom_descriptor(
        &self,
        descriptor: &WidgetDescriptor,
        has_binding_adapter: bool,
    ) -> Result<(), DeclarativeError> {
        let invalid = |message: String| DeclarativeError::InvalidWidgetDescriptor {
            tag: descriptor.tag.clone(),
            message,
        };
        if descriptor.tag.trim().is_empty() {
            return Err(invalid("tag must not be empty".into()));
        }
        if self.registrations.contains_key(&descriptor.tag) {
            return Err(DeclarativeError::DuplicateWidgetDescriptor(
                descriptor.tag.clone(),
            ));
        }
        if let Some(default) = descriptor.default_binding
            && !descriptor.binding_properties.contains(&default)
        {
            return Err(invalid(
                "default_binding must be listed in binding_properties".into(),
            ));
        }
        if descriptor.binding_properties.is_empty() == has_binding_adapter {
            return Err(invalid(if has_binding_adapter {
                "binding adapter requires at least one binding property".into()
            } else {
                "binding properties require register_bindable_descriptor".into()
            }));
        }
        Ok(())
    }

    fn add_builtin(
        &mut self,
        descriptor: WidgetDescriptor,
        binding: Option<WidgetBindingAdapter>,
        build: BuiltinFactory,
    ) {
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                build: RegisteredFactory::Builtin(build),
                descriptor,
                binding,
            },
        );
    }

    fn register_builtins(&mut self) {
        use BindingProperty::{Checked, Selected, Text, Value};
        use UiActionKind::{
            Activated, Cancelled, Closed, Collapsed, Completed, Confirmed, ContextRequested,
            Dismissed, Expanded, Highlighted, Moved, Opened, Resized, SelectionChanged, Submitted,
            ValueChanged,
        };
        use WidgetChildPolicy::{
            KeyedMultiple, Multiple, None as NoChildren, OptionalSingle, Single,
        };

        macro_rules! builtin {
            ($tag:literal, $binding:expr, $adapter:expr, $method:ident, $properties:expr, $actions:expr, $children:expr) => {
                self.add_builtin(
                    builtin_descriptor($tag, $binding, $properties, $actions, $children),
                    $adapter,
                    |builder, element, style| Ok(Box::new(builder.$method(element, style)?)),
                );
            };
        }

        let flow_properties = &["padding", "spacing", "row", "column", "size"];
        let single_child_properties = &["width", "height", "padding", "count", "status", "text"];
        let picker_properties = &["value", "format", "min", "max", "disabled", "bind"];
        let choice_properties = &[
            "value",
            "options",
            "searchable",
            "allow-clear",
            "disabled",
            "bind",
        ];
        let keyed_properties = &["items", "selected", "mode", "disabled", "bind"];

        builtin!(
            "ApplicationLayerHost",
            None,
            None,
            build_application_layer_host,
            &[],
            &[],
            Multiple
        );

        builtin!(
            "Panel",
            None,
            None,
            build_panel,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "DockPanel",
            None,
            None,
            build_dock,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "VBox",
            None,
            None,
            build_vbox,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "HBox",
            None,
            None,
            build_hbox,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "WrapBox",
            None,
            None,
            build_wrap_box,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "GridPanel",
            None,
            None,
            build_grid,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "UniformGridPanel",
            None,
            None,
            build_uniform_grid,
            flow_properties,
            &[],
            Multiple
        );
        builtin!(
            "SizeBox",
            None,
            None,
            build_size_box,
            single_child_properties,
            &[],
            OptionalSingle
        );
        builtin!(
            "Frame",
            None,
            None,
            build_frame,
            single_child_properties,
            &[],
            Single
        );
        builtin!(
            "FrameContainer",
            None,
            None,
            build_frame,
            single_child_properties,
            &[],
            Single
        );
        for tag in ["Retainer", "RetainerPanel"] {
            self.add_builtin(
                builtin_descriptor(tag, None, single_child_properties, &[], Single),
                None,
                |builder, element, _| Ok(Box::new(builder.build_retainer(element)?)),
            );
        }
        builtin!(
            "ScrollView",
            None,
            None,
            build_scroll_view,
            &["padding", "horizontal-scroll", "vertical-scroll"],
            &[],
            Single
        );
        builtin!(
            "Canvas",
            None,
            None,
            build_canvas,
            single_child_properties,
            &[],
            OptionalSingle
        );
        builtin!(
            "Button",
            Some(Text),
            Some(button_binding()),
            build_button,
            &["text", "enabled", "bind", "on-click"],
            &[Activated],
            NoChildren
        );
        builtin!(
            "Checkbox",
            Some(Checked),
            Some(checkbox_binding()),
            build_checkbox,
            &["text", "checked", "disabled", "bind"],
            &[ValueChanged],
            NoChildren
        );
        builtin!(
            "RadioButton",
            Some(Checked),
            Some(radio_button_binding()),
            build_radio_button,
            &["text", "checked", "disabled", "bind"],
            &[SelectionChanged],
            NoChildren
        );
        builtin!(
            "Badge",
            Some(Value),
            Some(badge_binding()),
            build_badge,
            single_child_properties,
            &[],
            OptionalSingle
        );
        builtin!(
            "BadgeRibbon",
            None,
            None,
            build_badge_ribbon,
            single_child_properties,
            &[],
            Single
        );
        builtin!(
            "Label",
            Some(Text),
            Some(label_binding()),
            build_label,
            &["text"],
            &[],
            NoChildren
        );
        builtin!(
            "Text",
            Some(Text),
            Some(text_binding()),
            build_text,
            &["text", "bind"],
            &[],
            NoChildren
        );
        let mut typography_descriptor = builtin_descriptor(
            "Typography",
            Some(Text),
            &[
                "text",
                "variant",
                "level",
                "type",
                "disabled",
                "mark",
                "code",
                "keyboard",
                "underline",
                "delete",
                "strong",
                "italic",
                "copyable",
                "copy-text",
                "editable",
                "editing",
                "edit-max-length",
                "ellipsis",
                "ellipsis-rows",
                "expandable",
                "collapsible",
                "expanded",
                "suffix",
                "expand-symbol",
                "collapse-symbol",
                "bind",
            ],
            &[
                Completed,
                Opened,
                ValueChanged,
                Submitted,
                Cancelled,
                Expanded,
                Collapsed,
            ],
            NoChildren,
        );
        typography_descriptor.style_properties.extend(
            [
                "color",
                "line-height",
                "margin-top",
                "margin-bottom",
                "mark-background",
                "code-background",
                "code-border-color",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        self.add_builtin(
            typography_descriptor,
            Some(typography_binding()),
            |builder, element, style| Ok(Box::new(builder.build_typography(element, style)?)),
        );
        builtin!(
            "Icon",
            None,
            None,
            build_icon,
            &["text", "svg-path", "view-box", "svg-mode"],
            &[],
            NoChildren
        );
        builtin!(
            "Image",
            None,
            None,
            build_image,
            &["source"],
            &[],
            NoChildren
        );
        builtin!(
            "Divider",
            None,
            None,
            build_divider,
            &["orientation"],
            &[],
            NoChildren
        );
        builtin!(
            "ProgressBar",
            Some(Value),
            Some(progress_bar_binding()),
            build_progress_bar,
            &["value", "min", "max", "bind"],
            &[],
            NoChildren
        );
        builtin!(
            "InputNumber",
            Some(Value),
            Some(input_number_binding()),
            build_input_number,
            &[
                "value",
                "min",
                "max",
                "step",
                "disabled",
                "read-only",
                "bind"
            ],
            &[ValueChanged, Submitted],
            NoChildren
        );
        builtin!(
            "TextInput",
            Some(Text),
            Some(text_input_binding()),
            build_text_input,
            &["text", "placeholder", "disabled", "read-only", "bind"],
            &[ValueChanged, Submitted],
            NoChildren
        );
        builtin!(
            "AutoComplete",
            Some(Text),
            Some(auto_complete_binding()),
            build_auto_complete,
            &[
                "text",
                "placeholder",
                "disabled",
                "open",
                "loading",
                "select-on-enter",
                "bind"
            ],
            &[Opened, Closed, ValueChanged, SelectionChanged, Submitted],
            KeyedMultiple
        );
        builtin!(
            "TimePicker",
            Some(Text),
            Some(time_picker_binding()),
            build_time_picker,
            picker_properties,
            &[Opened, Closed, ValueChanged],
            NoChildren
        );
        builtin!(
            "DatePicker",
            Some(Text),
            Some(date_picker_binding()),
            build_date_picker,
            picker_properties,
            &[Opened, Closed, ValueChanged],
            NoChildren
        );
        builtin!(
            "Select",
            Some(Text),
            Some(select_binding()),
            build_select,
            choice_properties,
            &[Opened, Closed, ValueChanged, SelectionChanged],
            KeyedMultiple
        );
        builtin!(
            "ColorPicker",
            Some(Text),
            Some(color_picker_binding()),
            build_color_picker,
            choice_properties,
            &[Opened, Closed, ValueChanged, SelectionChanged],
            NoChildren
        );
        builtin!(
            "Message",
            None,
            None,
            build_message,
            &["kind", "text", "duration", "closable", "max-count"],
            &[Opened, Closed],
            NoChildren
        );
        builtin!(
            "Popover",
            None,
            None,
            build_popover,
            &["text", "open"],
            &[Closed],
            NoChildren
        );
        builtin!(
            "Popconfirm",
            None,
            None,
            build_popconfirm,
            &["text", "confirm-text", "cancel-text", "open"],
            &[Confirmed, Cancelled, Closed],
            NoChildren
        );
        builtin!(
            "Drawer",
            None,
            None,
            build_drawer,
            &[
                "title",
                "placement",
                "size",
                "open",
                "mask",
                "mask-closable",
                "keyboard",
                "closable",
                "mask-color",
                "content-padding",
                "header-height",
                "close-color",
                "close-hover-background"
            ],
            &[Closed],
            Single
        );
        builtin!(
            "Modal",
            None,
            None,
            build_modal,
            &["open", "dismiss-on-background", "dismiss-on-escape"],
            &[Dismissed],
            Single
        );
        builtin!(
            "Window",
            None,
            None,
            build_window,
            &[
                "title",
                "open",
                "position",
                "size",
                "closable",
                "collapsible",
                "resizable",
                "horizontal-scroll",
                "vertical-scroll"
            ],
            &[Moved, Resized, Expanded, Collapsed, Closed],
            Multiple
        );
        builtin!(
            "Collapse",
            None,
            None,
            build_collapse,
            &["accordion", "icon-position", "trigger", "size"],
            &[Expanded, Collapsed],
            KeyedMultiple
        );
        builtin!(
            "Dropdown",
            None,
            None,
            build_dropdown,
            &["placement", "trigger", "open"],
            &[Opened, Closed, SelectionChanged],
            KeyedMultiple
        );
        builtin!(
            "ContextMenu",
            None,
            None,
            build_context_menu,
            &["open"],
            &[Highlighted, SelectionChanged, Dismissed],
            KeyedMultiple
        );
        let keyed_actions = &[Activated, SelectionChanged, Expanded, Collapsed];
        builtin!(
            "Menu",
            None,
            None,
            build_menu,
            keyed_properties,
            keyed_actions,
            KeyedMultiple
        );
        builtin!(
            "ListView",
            None,
            None,
            build_list_view,
            keyed_properties,
            keyed_actions,
            KeyedMultiple
        );
        builtin!(
            "TreeView",
            None,
            None,
            build_tree_view,
            keyed_properties,
            &[
                Activated,
                ContextRequested,
                SelectionChanged,
                Expanded,
                Collapsed,
            ],
            KeyedMultiple
        );
        for tag in ["Inspector", "DetailsPanel"] {
            let mut descriptor = builtin_descriptor(
                tag,
                None,
                &[
                    "title",
                    "subtitle",
                    "empty-message",
                    "search",
                    "filter",
                    "show-advanced",
                    "locked",
                ],
                &[ValueChanged, Submitted, Expanded, Collapsed],
                KeyedMultiple,
            );
            descriptor.style_properties.extend(
                [
                    "min-size",
                    "header-height",
                    "category-height",
                    "row-height",
                    "row-spacing",
                    "label-width",
                    "description-height",
                    "action-button-size",
                    "header-background",
                    "category-background",
                    "row-background",
                    "title-color",
                    "label-color",
                    "value-color",
                    "muted-color",
                    "accent-color",
                ]
                .into_iter()
                .map(str::to_owned),
            );
            descriptor.style_properties.sort();
            descriptor.style_properties.dedup();
            self.add_builtin(descriptor, None, |builder, element, style| {
                Ok(Box::new(builder.build_inspector(element, style)?))
            });
        }
        builtin!(
            "TabView",
            None,
            None,
            build_tab_view,
            keyed_properties,
            keyed_actions,
            KeyedMultiple
        );
        builtin!(
            "SegmentedControl",
            Some(Selected),
            Some(segmented_binding()),
            build_segmented,
            keyed_properties,
            keyed_actions,
            KeyedMultiple
        );
        builtin!(
            "Slider",
            Some(Value),
            Some(slider_binding()),
            build_slider,
            &["value", "min", "max", "step", "disabled", "bind"],
            &[ValueChanged],
            NoChildren
        );
        builtin!(
            "Switch",
            Some(Checked),
            Some(switch_binding()),
            build_switch,
            &["checked", "disabled", "bind"],
            &[ValueChanged],
            NoChildren
        );
    }
}

fn builtin_descriptor(
    tag: &str,
    default_binding: Option<BindingProperty>,
    properties: &[&str],
    actions: &[UiActionKind],
    child_policy: WidgetChildPolicy,
) -> WidgetDescriptor {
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
        "font-family",
    ];
    WidgetDescriptor {
        tag: tag.to_owned(),
        default_binding,
        binding_properties: default_binding.into_iter().collect(),
        properties: properties.iter().map(|value| (*value).to_owned()).collect(),
        style_properties: COMMON_STYLE
            .iter()
            .map(|value| (*value).to_owned())
            .collect(),
        actions: actions.to_vec(),
        child_policy,
        builtin: true,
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
    pub fn display_text(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Number(value) if value.fract().abs() <= f64::EPSILON => format!("{value:.0}"),
            Self::Number(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Bool(_) => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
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
    binding_adapters: HashMap<WidgetId, WidgetBindingAdapter>,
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
                    self.binding_adapters
                        .get(&binding.widget)
                        .is_some_and(|adapter| adapter.apply(widget, binding.property, value))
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
        for action in &frame.actions {
            let Some(binding) = self
                .bindings
                .iter()
                .find(|binding| binding.widget == action.source)
            else {
                continue;
            };
            let Some(adapter) = self.binding_adapters.get(&binding.widget) else {
                continue;
            };
            let Some(value) = scene
                .with_widget(binding.widget, |widget| {
                    adapter.capture(widget, binding.property, action)
                })
                .flatten()
            else {
                continue;
            };
            if values.get(&binding.path) != Some(&value) {
                values.insert(binding.path.clone(), value);
                changed = true;
            }
        }
        changed
    }
}

fn standard_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    use crate::widgets::{UiActionKind, UiActionValue, UiSelectionKey};

    if action.kind == UiActionKind::Cleared && property == BindingProperty::Text {
        return Some(UiValue::Text(String::new()));
    }
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Value,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented,
            UiActionValue::Number(value),
        ) => Some(UiValue::Number(*value)),
        (BindingProperty::Checked, UiActionKind::ValueChanged, UiActionValue::Bool(value)) => {
            Some(UiValue::Bool(*value))
        }
        (
            BindingProperty::Selected,
            UiActionKind::SelectionChanged,
            UiActionValue::Index(index) | UiActionValue::Selection { index, .. },
        ) => Some(UiValue::Number(*index as f64)),
        (
            BindingProperty::Text,
            UiActionKind::ValueChanged | UiActionKind::Submitted,
            UiActionValue::Text(text),
        ) => Some(UiValue::Text(text.clone())),
        (
            BindingProperty::Text,
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            },
        ) => Some(UiValue::Text(value.clone())),
        (BindingProperty::Text, UiActionKind::ValueChanged, UiActionValue::Color { rgba, .. }) => {
            Some(UiValue::Text(format_bound_color(
                Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
            )))
        }
        _ => None,
    }
}

fn time_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    if let (
        BindingProperty::Text,
        crate::widgets::UiActionKind::ValueChanged,
        crate::widgets::UiActionValue::Time {
            hour,
            minute,
            second,
        },
    ) = (property, action.kind, &action.value)
    {
        let value = TimeValue::from_hms(*hour, *minute, *second)?;
        let picker = widget.as_any().downcast_ref::<TimePicker>()?;
        return Some(UiValue::Text(picker.format_value_for_binding(value)));
    }
    standard_binding_value_from_action(widget, property, action)
}

fn date_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    if let (
        BindingProperty::Text,
        crate::widgets::UiActionKind::ValueChanged,
        crate::widgets::UiActionValue::Date { year, month, day },
    ) = (property, action.kind, &action.value)
    {
        let value = DateValue::from_ymd(*year, *month, *day)?;
        let picker = widget.as_any().downcast_ref::<DatePicker>()?;
        return Some(UiValue::Text(picker.format_value_for_binding(value)));
    }
    standard_binding_value_from_action(widget, property, action)
}

fn apply_label_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Label>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

fn apply_text_binding(widget: &mut dyn Widget, property: BindingProperty, value: &UiValue) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Text>() else {
        return false;
    };
    let value = value.display_text();
    if widget.content() == value {
        return false;
    }
    widget.set_content(value);
    true
}

fn apply_typography_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Typography>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text_content() == value {
        return false;
    }
    widget.set_text(value);
    true
}

fn apply_button_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Button>() else {
        return false;
    };
    let value = value.display_text();
    if widget.label() == value {
        return false;
    }
    widget.set_label(value);
    true
}

fn apply_text_input_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<TextInput>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

fn apply_auto_complete_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<AutoComplete>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

fn apply_time_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<TimePicker>() else {
        return false;
    };
    let value = TimeValue::parse(&value.display_text());
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

fn apply_date_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<DatePicker>() else {
        return false;
    };
    let value = DateValue::parse(&value.display_text());
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

fn apply_select_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Select>() else {
        return false;
    };
    let text = value.display_text();
    let value = (!text.is_empty()).then_some(text.as_str());
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

fn apply_color_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<ColorPicker>() else {
        return false;
    };
    let value = parse_bound_color(&value.display_text());
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

fn apply_input_number_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<InputNumber>() else {
        return false;
    };
    if (widget.value() - value).abs() <= f64::EPSILON {
        return false;
    }
    widget.set_value(value);
    true
}

fn apply_slider_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number().map(|value| value as f32) else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Slider>() else {
        return false;
    };
    if (widget.value() - value).abs() <= f32::EPSILON {
        return false;
    }
    widget.set_value(value);
    true
}

fn apply_badge_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Badge>() else {
        return false;
    };
    let value = value.max(0.0).round() as u64;
    if widget.count() == Some(value) {
        return false;
    }
    widget.set_count(value);
    true
}

fn apply_progress_bar_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<ProgressBar>() else {
        return false;
    };
    if (f64::from(widget.value()) - value).abs() <= f64::EPSILON {
        return false;
    }
    widget.set_value(value as f32);
    true
}

fn apply_switch_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Switch>() else {
        return false;
    };
    if widget.checked() == value {
        return false;
    }
    widget.set_checked(value);
    true
}

fn apply_checkbox_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Checkbox>() else {
        return false;
    };
    if widget.is_checked() == value {
        return false;
    }
    widget.set_checked(value);
    true
}

fn apply_radio_button_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<RadioButton>() else {
        return false;
    };
    if widget.is_selected() == value {
        return false;
    }
    widget.set_selected(value);
    true
}

fn apply_segmented_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Selected {
        return false;
    }
    let Some(index) = value.as_number().map(|value| value.max(0.0) as usize) else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<SegmentedControl>() else {
        return false;
    };
    let Some(segment) = widget.segments().get(index) else {
        return false;
    };
    let id = segment.id;
    if widget.selected() == Some(id) {
        return false;
    }
    widget.set_selected(id);
    true
}

fn label_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_label_binding, standard_binding_value_from_action)
}

fn text_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_text_binding, standard_binding_value_from_action)
}

fn typography_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_typography_binding, standard_binding_value_from_action)
}

fn button_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_button_binding, standard_binding_value_from_action)
}

fn text_input_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_text_input_binding, standard_binding_value_from_action)
}

fn auto_complete_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_auto_complete_binding,
        standard_binding_value_from_action,
    )
}

fn time_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_time_picker_binding,
        time_picker_binding_value_from_action,
    )
}

fn date_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_date_picker_binding,
        date_picker_binding_value_from_action,
    )
}

fn select_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_select_binding, standard_binding_value_from_action)
}

fn color_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_color_picker_binding,
        standard_binding_value_from_action,
    )
}

fn input_number_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_input_number_binding,
        standard_binding_value_from_action,
    )
}

fn slider_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_slider_binding, standard_binding_value_from_action)
}

fn badge_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_badge_binding, standard_binding_value_from_action)
}

fn progress_bar_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_progress_bar_binding,
        standard_binding_value_from_action,
    )
}

fn switch_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_switch_binding, standard_binding_value_from_action)
}

fn checkbox_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_checkbox_binding, standard_binding_value_from_action)
}

fn radio_button_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Checked,
            UiActionKind::SelectionChanged,
            crate::widgets::UiActionValue::Bool(value),
        ) => Some(UiValue::Bool(*value)),
        _ => None,
    }
}

fn radio_button_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_radio_button_binding,
        radio_button_binding_value_from_action,
    )
}

fn segmented_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_segmented_binding, standard_binding_value_from_action)
}

impl UiDocument {
    /// 按 XML 节点递归构建 Widget 树，并收集 id、绑定和命令元数据。
    pub fn build(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
    ) -> Result<BuildOutput, DeclarativeError> {
        self.build_with_theme(styles, factories, &Theme::default())
    }

    pub fn build_with_theme(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
        theme: &Theme,
    ) -> Result<BuildOutput, DeclarativeError> {
        let mut builder = Builder {
            styles,
            factories,
            theme,
            ids: HashMap::new(),
            bindings: Vec::new(),
            binding_adapters: HashMap::new(),
            commands: CommandMap::default(),
        };
        let root = builder.build_element(&self.root)?;
        Ok(BuildOutput {
            root: Some(root),
            ids: builder.ids,
            bindings: builder.bindings,
            binding_adapters: builder.binding_adapters,
            commands: builder.commands,
        })
    }
}

struct Builder<'a> {
    styles: &'a StyleSheet,
    factories: &'a WidgetFactoryRegistry,
    theme: &'a Theme,
    ids: HashMap<String, WidgetId>,
    bindings: Vec<UiBinding>,
    binding_adapters: HashMap<WidgetId, WidgetBindingAdapter>,
    commands: CommandMap,
}

impl WidgetBuildContext for Builder<'_> {
    fn build_widget(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError> {
        self.build_element(element)
    }
}

impl Builder<'_> {
    fn build_application_layer_host(
        &mut self,
        element: &UiElement,
        _style: &ResolvedStyle,
    ) -> Result<ApplicationLayerHost, DeclarativeError> {
        let mut content = None;
        let mut global_overlays = None;
        for region in &element.children {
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

    fn build_element(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError> {
        // 先解析 CSS，再按标签选择内置构造器或应用注册的自定义工厂。
        let style = self.styles.resolve_with_theme(element, self.theme)?;
        let registration = self
            .factories
            .registration(&element.tag)
            .ok_or_else(|| DeclarativeError::UnknownWidget(element.tag.clone()))?;
        validate_child_count(element, registration.descriptor.child_policy)?;
        let widget = match registration.build {
            RegisteredFactory::Builtin(build) => build(self, element, &style)?,
            RegisteredFactory::Custom(build) => build(self, element, &style)?,
        };
        self.register_metadata(
            element,
            widget.id(),
            &registration.descriptor,
            registration.binding,
        )?;
        Ok(widget)
    }

    fn register_metadata(
        &mut self,
        element: &UiElement,
        widget: WidgetId,
        descriptor: &WidgetDescriptor,
        binding_adapter: Option<WidgetBindingAdapter>,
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
                None => descriptor.default_binding.ok_or_else(|| {
                    build_error(element, "bind requires an explicit bind-property")
                })?,
            };
            if !descriptor.binding_properties.contains(&property) {
                return Err(build_error(
                    element,
                    format!(
                        "{} does not support the {:?} binding property",
                        descriptor.tag, property
                    ),
                ));
            }
            let adapter = binding_adapter.ok_or_else(|| {
                build_error(
                    element,
                    format!(
                        "{} declares binding metadata without an adapter",
                        descriptor.tag
                    ),
                )
            })?;
            self.bindings.push(UiBinding {
                widget,
                path: path.to_string(),
                property,
            });
            self.binding_adapters.insert(widget, adapter);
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

    fn build_scroll_view(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ScrollView, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut scroll = ScrollView::with_content(content);
        scroll.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(8.0)));
        scroll.set_allow_horizontal_scroll(
            bool_property(element, style, "horizontal-scroll")?.unwrap_or(true),
        );
        scroll.set_allow_vertical_scroll(
            bool_property(element, style, "vertical-scroll")?.unwrap_or(true),
        );
        Ok(scroll)
    }

    fn build_dock(
        &mut self,
        element: &UiElement,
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
            let target = dock.style_mut();
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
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
            if let Some(value) = number(element, style, "corner-radius")? {
                target.container.corner_radii = CornerRadii::same(value);
            }
            if let Some(value) = number(element, style, "splitter-size")? {
                target.splitter_size = value;
            }
            if let Some(value) = number(element, style, "splitter-highlight-size")? {
                target.splitter_highlight_size = value;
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

    fn build_wrap_box(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<WrapBox, DeclarativeError> {
        let mut wrap = WrapBox::new();
        wrap.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        let spacing = vector(element, style, "spacing")?.unwrap_or(Vec2::splat(8.0));
        wrap.set_spacing(spacing);
        for child in &element.children {
            wrap.add_child(self.build_element(child)?);
        }
        Ok(wrap)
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
        let role = property(element, style, "frame-role")
            .map(|value| parse_frame_role(value, element))
            .transpose()?;
        let mut container = match role {
            Some(role) => FrameContainer::themed(role, child),
            None => FrameContainer::new(Frame::none(), child),
        };
        if let Some(value) = margin(element, style, "padding")? {
            container.set_inner_margin(value);
        }
        if let Some(value) = margin(element, style, "outer-margin")? {
            container.set_outer_margin(value);
        }
        if let Some(value) = color(element, style, "background")? {
            container.set_fill(value);
        }
        if let Some(name) = property(element, style, "background-image") {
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
                container.set_brush(FrameBrush::SdfNineSlice(SdfBrush {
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
                }));
            } else {
                container.set_brush(FrameBrush::NineSlice(NineSliceBrush {
                    image: resource.handle,
                    slice,
                    tint,
                }));
            }
        }
        let border_color = color(element, style, "border-color")?;
        let border_width = number(element, style, "border-width")?;
        if border_color.is_some() || border_width.is_some() {
            let current = container.frame().stroke();
            let resolved_color = match border_color {
                Some(color) => color,
                None => current.map(|stroke| stroke.color),
            };
            container.set_stroke(resolved_color.map(|color| {
                Stroke::new(
                    border_width
                        .or_else(|| current.map(|stroke| stroke.width))
                        .unwrap_or(1.0),
                    color,
                )
            }));
        }
        if let Some(value) = number(element, style, "corner-radius")? {
            container.set_rounding(CornerRadii::same(value));
        }
        if has_any_property(
            element,
            style,
            &[
                "shadow-color",
                "shadow-offset",
                "shadow-blur",
                "shadow-spread",
            ],
        ) {
            let current = container.frame().shadow();
            let offset =
                optional_vector(element, style, "shadow-offset")?.unwrap_or(current.offset);
            let color = color(element, style, "shadow-color")?
                .unwrap_or(Some(current.color))
                .unwrap_or(Color32::transparent());
            container.set_shadow(Shadow {
                offset,
                blur: number(element, style, "shadow-blur")?.unwrap_or(current.blur),
                spread: number(element, style, "shadow-spread")?.unwrap_or(current.spread),
                color,
            });
        }
        if bool_property(element, style, "clip-content")?.unwrap_or(false) {
            container.set_clip(FrameClip::FillRect);
        }
        Ok(container)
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
        let visual_properties = [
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
            let mut target = ButtonStyle::default();
            apply_button_style(element, style, &mut target)?;
            Button::new(element_text(element)).with_style(target)
        } else {
            Button::new(element_text(element))
        };
        button.set_enabled(bool_property(element, style, "enabled")?.unwrap_or(true));
        Ok(button)
    }

    fn build_checkbox(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Checkbox, DeclarativeError> {
        let mut control = Checkbox::new(element_text(element));
        control.set_checked(bool_property(element, style, "checked")?.unwrap_or(false));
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
                "secondary-font-size",
                "icon-size",
                "icon-gap",
                "trailing-gap",
                "color",
                "secondary-color",
                "badge-background",
                "badge-color",
                "badge-font-size",
                "badge-padding",
            ],
        ) {
            let target = control.style_mut();
            if let Some(value) = size(element, style)? {
                target.min_size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "spacing")? {
                target.spacing = value.max(0.0);
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.normal.label_color = value;
            }
        }
        Ok(control)
    }

    fn build_radio_button(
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
            ],
        ) {
            let target = control.style_mut();
            if let Some(value) = size(element, style)? {
                target.min_size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = number(element, style, "spacing")? {
                target.spacing = value.max(0.0);
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.normal.label_color = value;
            }
        }
        Ok(control)
    }

    fn build_label(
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
                "min-width",
                "min-height",
            ],
        );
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
        if let Some(value) = property(element, style, "font-family") {
            target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
                build_error(element, format!("invalid font-family '{value}': {error}"))
            })?);
        }
        let min_width = number(element, style, "min-width")?;
        let min_height = number(element, style, "min-height")?;
        if min_width.is_some() || min_height.is_some() {
            target.min_size = Some(Vec2::new(
                min_width.unwrap_or(0.0),
                min_height.unwrap_or(0.0),
            ));
        }
        Ok(if visual_override {
            Label::with_style(element_text(element), target)
        } else {
            Label::new(element_text(element))
        })
    }

    fn build_text(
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
            let target = text.style_mut();
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "line-height")? {
                target.line_height = value.max(0.1);
            }
            if let Some(value) = property(element, style, "font-family") {
                target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
                    build_error(element, format!("invalid font-family '{value}': {error}"))
                })?);
            }
        }
        Ok(text)
    }

    fn build_typography(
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
            let target = typography.style_mut();
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "line-height")? {
                target.line_height = value.max(0.1);
            }
            if let Some(value) = property(element, style, "font-family") {
                target.font_families = Some(FontFamilyList::parse_css(value).map_err(|error| {
                    build_error(element, format!("invalid font-family '{value}': {error}"))
                })?);
            }
            if let Some(value) = number(element, style, "margin-top")? {
                target.margin_top = value.max(0.0);
            }
            if let Some(value) = number(element, style, "margin-bottom")? {
                target.margin_bottom = value.max(0.0);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.inline_padding = value;
            }
            if let Some(value) = color(element, style, "mark-background")?.flatten() {
                target.mark_background = value;
            }
            if let Some(value) = color(element, style, "code-background")?.flatten() {
                target.code_background = value;
            }
            if let Some(value) = color(element, style, "code-border-color")?.flatten() {
                target.code_border = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
        }
        Ok(typography)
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
        if has_any_property(
            element,
            style,
            &[
                "size",
                "font-size",
                "color",
                "background",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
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

    fn build_image(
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
            let target = image.style_mut();
            if let Some(value) = size(element, style)? {
                target.desired_size = Some(value);
            }
            let min_width = number(element, style, "min-width")?;
            let min_height = number(element, style, "min-height")?;
            if min_width.is_some() || min_height.is_some() {
                target.min_size = Some(Vec2::new(
                    min_width.unwrap_or(0.0),
                    min_height.unwrap_or(0.0),
                ));
            }
            if let Some(value) = color(element, style, "background")? {
                target.background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.tint = value;
            }
        }
        Ok(image)
    }

    fn build_divider(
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
            let target = divider.style_mut();
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.color = Some(value);
            }
            if let Some(value) = number(element, style, "width")? {
                target.length = value.max(0.0);
            }
            if let Some(value) = number(element, style, "height")? {
                target.thickness = value.max(0.0);
            }
        }
        Ok(divider)
    }

    fn build_progress_bar(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ProgressBar, DeclarativeError> {
        let min = number(element, style, "min")?.unwrap_or(0.0);
        let max = number(element, style, "max")?.unwrap_or(100.0);
        let mut progress = ProgressBar::new(min, max);
        progress.set_value(number(element, style, "value")?.unwrap_or(min));
        if has_any_property(
            element,
            style,
            &["width", "height", "background", "color", "border-color"],
        ) {
            let target = progress.style_mut();
            if let Some(value) = size(element, style)? {
                target.preferred_size = value;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.fill_color = value;
            }
            if let Some(value) = color(element, style, "border-color")? {
                target.border_color = value;
            }
        }
        Ok(progress)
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
        if let Some(value) = number(element, style, "indent")? {
            target.indent = value.max(0.0);
        }
        if let Some(Some(value)) = color(element, style, "indent-guide-color")? {
            target.indent_guide_color = value;
        }
        if let Some(value) = number(element, style, "indent-guide-width")? {
            target.indent_guide_stroke_width = value.max(0.0);
        }
        if let Some(value) = number(element, style, "toggle-size")? {
            target.toggle_size = value.max(1.0);
        }
        if let Some(Some(value)) = color(element, style, "toggle-color")? {
            target.toggle_icon_color = value;
        }
        if let Some(value) = number(element, style, "toggle-stroke-width")? {
            target.toggle_stroke_width = value.max(0.1);
        }
        if let Some(value) = number(element, style, "secondary-font-size")? {
            target.secondary_font_size = value;
        }
        if let Some(value) = number(element, style, "icon-size")? {
            target.icon_size = value.max(1.0);
        }
        if let Some(value) = number(element, style, "icon-gap")? {
            target.icon_gap = value.max(0.0);
        }
        if let Some(value) = number(element, style, "trailing-gap")? {
            target.trailing_gap = value.max(0.0);
        }
        if let Some(Some(value)) = color(element, style, "color")? {
            target.text_color = value;
        }
        if let Some(Some(value)) = color(element, style, "secondary-color")? {
            target.secondary_text_color = value;
        }
        if let Some(Some(value)) = color(element, style, "badge-background")? {
            target.badge_background = value;
        }
        if let Some(Some(value)) = color(element, style, "badge-color")? {
            target.badge_text_color = value;
        }
        if let Some(value) = number(element, style, "badge-font-size")? {
            target.badge_font_size = value.max(1.0);
        }
        if let Some(value) = number(element, style, "badge-padding")? {
            target.badge_padding = value.max(0.0);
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
        if let Some(value) = vector(element, style, "min-size")? {
            target.min_size = value;
        }
        if let Some(value) = vector(element, style, "padding")? {
            target.padding = value;
        }
        if let Some(value) = number(element, style, "header-height")? {
            target.header_height = value;
        }
        if let Some(value) = number(element, style, "category-height")? {
            target.category_height = value;
        }
        if let Some(value) = number(element, style, "row-height")? {
            target.row_height = value;
        }
        if let Some(value) = number(element, style, "row-spacing")? {
            target.row_spacing = value;
        }
        if let Some(value) = number(element, style, "label-width")? {
            target.label_width = value;
        }
        if let Some(value) = number(element, style, "description-height")? {
            target.description_height = value;
        }
        if let Some(value) = vector(element, style, "action-button-size")? {
            target.action_button_size = value;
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

    fn build_auto_complete(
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
            let target = input.style_mut();
            if let Some(size) = size(element, style)? {
                target.input.min_size = size;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.input.background = value;
                target.input.background_hover = value;
                target.input.background_focus = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.input.text_color = value;
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "placeholder-color")?.flatten() {
                target.input.placeholder_color = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.input.border_color = value;
            }
            if let Some(value) = color(element, style, "focus-border-color")?.flatten() {
                target.input.border_focus = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.input.font_size = value.max(1.0);
                target.font_size = value.max(1.0);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.input.padding = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.input.corner_radii = CornerRadii::same(value.max(0.0));
            }
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.popup_background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")?.flatten() {
                target.popup_border = value;
            }
            if let Some(value) = number(element, style, "option-height")? {
                target.option_height = value.max(20.0);
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.hover_background = value;
            }
            if let Some(value) = u64_property(element, style, "max-visible-options")? {
                target.max_visible_options = value.clamp(1, 32) as usize;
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

    fn build_popover(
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
            let target = popover.style_mut();
            if let Some(value) = size(element, style)? {
                target.size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background_color = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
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
        popover.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(popover)
    }

    fn build_popconfirm(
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
            let target = popconfirm.style_mut();
            if let Some(value) = size(element, style)? {
                target.size = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.padding = value;
            }
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background_color = value;
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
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
        popconfirm.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(popconfirm)
    }

    fn build_modal(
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

    fn build_window(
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

    fn build_drawer(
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
            let target = drawer.style_mut();
            if let Some(value) = color(element, style, "background")?.flatten() {
                target.background = value;
            }
            if let Some(value) = color(element, style, "mask-color")?.flatten() {
                target.mask_color = value;
            }
            if let Some(value) = color(element, style, "border-color")?.flatten() {
                target.border_color = value;
            }
            if let Some(value) = number(element, style, "border-width")? {
                target.border_width = value.max(0.0);
            }
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.title_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.title_font_size = value.max(1.0);
            }
            if let Some(value) = vector(element, style, "content-padding")? {
                target.content_padding = value;
            } else if let Some(value) = vector(element, style, "padding")? {
                target.content_padding = value;
            }
            if let Some(value) = number(element, style, "header-height")? {
                target.header_height = value.max(0.0);
            }
            if let Some(value) = color(element, style, "close-color")?.flatten() {
                target.close_color = value;
            }
            if let Some(value) = color(element, style, "close-hover-background")?.flatten() {
                target.close_hover_background = value;
            }
            if let Some(value) = number(element, style, "corner-radius")? {
                target.corner_radii = CornerRadii::same(value.max(0.0));
            }
        }
        Ok(drawer)
    }

    fn build_tab_view(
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
            if let Some(value) = number(element, style, "tab-vertical-inset")? {
                target.tab_vertical_inset = value.max(0.0);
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
            let title = page.attribute("title").or_else(|| page.attribute("text"));
            let title = title.ok_or_else(|| build_error(page, "Tab requires a title"))?;
            let content = only_child(page)?;
            let mut tab = TabPage::with_widget(title, self.build_element(content)?);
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
            if let Some(value) = color(element, style, "popup-background")?.flatten() {
                target.popup_background = value;
            }
            if let Some(value) = color(element, style, "popup-border-color")? {
                target.popup_border_color = value;
            }
            if let Some(value) = number(element, style, "popup-border-width")? {
                target.popup_border_width = value.max(0.0);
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
            ],
        ) {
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

    fn build_context_menu(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ContextMenu, DeclarativeError> {
        let mut menu = ContextMenu::themed();
        if has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "color",
                "disabled-color",
                "hover-background",
                "font-size",
                "item-height",
                "padding",
                "min-width",
            ],
        ) {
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
            if let Some(value) = color(element, style, "color")?.flatten() {
                target.text_color = value;
            }
            if let Some(value) = color(element, style, "disabled-color")?.flatten() {
                target.disabled_text_color = value;
            }
            if let Some(value) = color(element, style, "hover-background")?.flatten() {
                target.highlight_color = value;
            }
            if let Some(value) = number(element, style, "font-size")? {
                target.font_size = value.max(1.0);
            }
            if let Some(value) = number(element, style, "item-height")? {
                target.item_height = value.max(1.0);
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.outer_padding = value;
            }
            if let Some(value) = number(element, style, "min-width")? {
                target.min_width = value.max(1.0);
            }
        }
        for child in &element.children {
            if child.tag != "MenuItem" {
                return Err(build_error(child, "ContextMenu children must use MenuItem"));
            }
            let label = child
                .attribute("label")
                .filter(|value| !value.is_empty())
                .unwrap_or(child.text.as_str());
            let mut item = ContextMenuItem::new(label);
            item.enabled = !bool_attribute(child, "disabled")?.unwrap_or(false);
            menu.add_item(item);
        }
        menu.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(menu)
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
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "segment-size",
                "background",
                "border-color",
                "color",
                "selected-background",
                "selected-color",
            ],
        ) {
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
        if let Some(step) = number(element, style, "step")? {
            slider.set_step(Some(step));
        }
        slider.set_enabled(!bool_attribute(element, "disabled")?.unwrap_or(false));
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "track-color",
                "fill-color",
                "handle-color",
            ],
        ) {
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

fn validate_child_count(
    element: &UiElement,
    policy: WidgetChildPolicy,
) -> Result<(), DeclarativeError> {
    let count = element.children.len();
    let valid = match policy {
        WidgetChildPolicy::None => count == 0,
        WidgetChildPolicy::Single => count == 1,
        WidgetChildPolicy::OptionalSingle => count <= 1,
        WidgetChildPolicy::Multiple | WidgetChildPolicy::KeyedMultiple => true,
    };
    if valid {
        return Ok(());
    }
    let expectation = match policy {
        WidgetChildPolicy::None => "no children",
        WidgetChildPolicy::Single => "exactly one child",
        WidgetChildPolicy::OptionalSingle => "at most one child",
        WidgetChildPolicy::Multiple | WidgetChildPolicy::KeyedMultiple => unreachable!(),
    };
    Err(build_error(
        element,
        format!("{} accepts {expectation}, got {count}", element.tag),
    ))
}

fn build_inspector_category(
    element: &UiElement,
    property_keys: &mut HashSet<String>,
) -> Result<InspectorCategory, DeclarativeError> {
    let key = element
        .attribute("key")
        .ok_or_else(|| build_error(element, "InspectorCategory requires a key"))?;
    let label = element.attribute("label").unwrap_or(key);
    let mut category = InspectorCategory::new(key, label)
        .with_expanded(bool_attribute(element, "expanded")?.unwrap_or(true));
    for child in &element.children {
        if child.tag != "InspectorProperty" && child.tag != "Property" {
            return Err(build_error(
                child,
                "InspectorCategory only accepts InspectorProperty children",
            ));
        }
        let property = build_inspector_property(child)?;
        if !property_keys.insert(property.key.clone()) {
            return Err(build_error(
                child,
                format!("duplicate Inspector property key '{}'", property.key),
            ));
        }
        category.properties.push(property);
    }
    Ok(category)
}

fn build_inspector_property(element: &UiElement) -> Result<InspectorProperty, DeclarativeError> {
    let key = element
        .attribute("key")
        .ok_or_else(|| build_error(element, "InspectorProperty requires a key"))?;
    let label = element.attribute("label").unwrap_or(key);
    let value_type = element.attribute("type").unwrap_or("text");
    let options = element
        .attribute("options")
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let raw_value = element
        .attribute("value")
        .unwrap_or_else(|| element.text.trim());
    let value = parse_inspector_value(value_type, raw_value, &options, element)?;
    let mut property = InspectorProperty::new(key, label, value);
    if let Some(description) = element.attribute("description") {
        property = property.with_description(description);
    }
    if let Some(default) = element.attribute("default") {
        property = property.with_default(parse_inspector_value(
            value_type, default, &options, element,
        )?);
    }
    property = property
        .with_range(
            element
                .attribute("min")
                .map(|value| parse_inspector_number(value, element, "min"))
                .transpose()?,
            element
                .attribute("max")
                .map(|value| parse_inspector_number(value, element, "max"))
                .transpose()?,
        )
        .with_step(
            element
                .attribute("step")
                .map(|value| parse_inspector_number(value, element, "step"))
                .transpose()?
                .unwrap_or(1.0),
        )
        .with_favorite(bool_attribute(element, "favorite")?.unwrap_or(false))
        .with_advanced(bool_attribute(element, "advanced")?.unwrap_or(false))
        .with_enabled(!bool_attribute(element, "disabled")?.unwrap_or(false));
    Ok(property)
}

fn parse_inspector_value(
    value_type: &str,
    raw: &str,
    options: &[String],
    element: &UiElement,
) -> Result<InspectorValue, DeclarativeError> {
    match value_type {
        "text" => Ok(InspectorValue::Text(raw.to_owned())),
        "readonly" => Ok(InspectorValue::ReadOnly(raw.to_owned())),
        "number" => Ok(InspectorValue::Number(parse_inspector_number(
            raw, element, "value",
        )?)),
        "boolean" => Ok(InspectorValue::Boolean(parse_bool(raw, element, "value")?)),
        "vector2" => {
            let values = parse_inspector_numbers(raw, element, 2)?;
            Ok(InspectorValue::Vector2([values[0], values[1]]))
        }
        "vector3" => {
            let values = parse_inspector_numbers(raw, element, 3)?;
            Ok(InspectorValue::Vector3([values[0], values[1], values[2]]))
        }
        "choice" => {
            if options.is_empty() {
                return Err(build_error(
                    element,
                    "choice InspectorProperty requires comma-separated options",
                ));
            }
            let selected = raw.parse::<usize>().map_err(|_| {
                build_error(element, "choice InspectorProperty value must be an index")
            })?;
            if selected >= options.len() {
                return Err(build_error(
                    element,
                    "choice InspectorProperty value exceeds its options",
                ));
            }
            Ok(InspectorValue::Choice {
                selected,
                options: options.to_vec(),
            })
        }
        value => Err(build_error(
            element,
            format!(
                "InspectorProperty type must be text, readonly, number, boolean, vector2, vector3 or choice, got '{value}'"
            ),
        )),
    }
}

fn parse_inspector_number(
    raw: &str,
    element: &UiElement,
    name: &str,
) -> Result<f64, DeclarativeError> {
    let value = raw
        .parse::<f64>()
        .map_err(|_| build_error(element, format!("'{name}' must be a finite number")))?;
    if !value.is_finite() {
        return Err(build_error(
            element,
            format!("'{name}' must be a finite number"),
        ));
    }
    Ok(value)
}

fn parse_inspector_numbers(
    raw: &str,
    element: &UiElement,
    expected: usize,
) -> Result<Vec<f64>, DeclarativeError> {
    let values = raw
        .split([',', ' '])
        .filter(|value| !value.is_empty())
        .map(|value| parse_inspector_number(value, element, "value"))
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() != expected {
        return Err(build_error(
            element,
            format!("InspectorProperty value requires {expected} numbers"),
        ));
    }
    Ok(values)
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
    if let Some(key) = element.attribute("key") {
        node.key = key.to_owned();
    }
    node.secondary = element.attribute("secondary").map(str::to_owned);
    node.badge = element.attribute("badge").map(str::to_owned);
    node.tooltip = element.attribute("tooltip").map(str::to_owned);
    node.icon = element
        .attribute("icon")
        .map(|icon| crate::widgets::TreeNodeIcon::glyph(icon.to_owned()));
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

fn margin(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<Margin>, DeclarativeError> {
    property(element, style, name)
        .map(|value| parse_margin(value, element, name))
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

fn parse_margin(value: &str, element: &UiElement, name: &str) -> Result<Margin, DeclarativeError> {
    let values = value
        .split(|character: char| character == ',' || character.is_ascii_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| parse_number(part, element, name))
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [all] => Ok(Margin::same(*all)),
        [vertical, horizontal] => Ok(Margin::symmetric(*horizontal, *vertical)),
        [top, right, bottom, left] => Ok(Margin::new(*left, *right, *top, *bottom)),
        _ => Err(build_error(
            element,
            format!(
                "'{name}' expects one value, 'vertical horizontal', or 'top right bottom left'"
            ),
        )),
    }
}

fn parse_nine_slice(
    value: &str,
    element: &UiElement,
    name: &str,
) -> Result<NineSlice, DeclarativeError> {
    let margin = parse_margin(value, element, name)?;
    Ok(NineSlice {
        left: margin.left,
        right: margin.right,
        top: margin.top,
        bottom: margin.bottom,
        fill_center: true,
    })
}

fn parse_frame_role(value: &str, element: &UiElement) -> Result<FrameRole, DeclarativeError> {
    match value {
        "none" => Ok(FrameRole::None),
        "group" => Ok(FrameRole::Group),
        "window" => Ok(FrameRole::Window),
        "canvas" => Ok(FrameRole::Canvas),
        "surface" => Ok(FrameRole::Surface),
        "elevated" => Ok(FrameRole::Elevated),
        _ => Err(build_error(
            element,
            format!(
                "'frame-role' must be none, group, window, canvas, surface, or elevated, got '{value}'"
            ),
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
        6 => Ok(Some(crate::style::color_from_srgb(
            parse(0..2)?,
            parse(2..4)?,
            parse(4..6)?,
        ))),
        8 => Ok(Some(crate::style::color_from_srgb_rgba(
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

        registry
            .register("ProductCard", |_, _| Ok(Box::new(Label::new("Product"))))
            .unwrap();
        assert!(registry.contains("ProductCard"));

        let output = UiDocument::parse("<ProductCard id=\"card\"/>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .unwrap();
        assert!(output.id("card").is_some());
    }

    #[test]
    fn application_layer_host_builds_one_content_tree_and_global_overlays() {
        let mut output = build(
            r#"
            <ApplicationLayerHost id="root-layers">
              <Content><Panel id="content"/></Content>
              <GlobalOverlays>
                <Modal id="project-modal" open="false"><Button text="Confirm"/></Modal>
              </GlobalOverlays>
            </ApplicationLayerHost>
            "#,
        );
        assert!(output.id("content").is_some());
        assert!(output.id("project-modal").is_some());
        let root = output.take_root();
        let host = root
            .as_any()
            .downcast_ref::<ApplicationLayerHost>()
            .unwrap();
        assert_eq!(host.global_overlays().len(), 1);
    }

    #[test]
    fn application_layer_host_rejects_flow_widgets_in_global_overlays() {
        let document = UiDocument::parse(
            r#"
            <ApplicationLayerHost>
              <Content><Panel/></Content>
              <GlobalOverlays><Button text="Wrong"/></GlobalOverlays>
            </ApplicationLayerHost>
            "#,
        )
        .unwrap();
        let error = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .err()
            .expect("flow widget must be rejected from GlobalOverlays");
        assert!(error.to_string().contains("LayoutParticipation::Overlay"));
    }

    #[test]
    fn label_accepts_css_font_family_fallback_stack() {
        let document = UiDocument::parse(r#"<Label id="localized">中文 Text</Label>"#).unwrap();
        let style = StyleSheet::parse(
            r#"Label { font-family: "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif; }"#,
        )
        .unwrap();
        let mut output = document
            .build(&style, &WidgetFactoryRegistry::new())
            .unwrap();
        let root = output.take_root();
        let label = root.as_any().downcast_ref::<Label>().unwrap();
        let families = label.style().font_families.as_ref().unwrap();
        assert_eq!(families.families().len(), 4);
        assert_eq!(
            families.families()[0],
            crate::FontFamily::named("PingFang SC")
        );
    }

    #[test]
    fn registry_exposes_complete_deterministic_builtin_schema() {
        let registry = WidgetFactoryRegistry::new();
        let descriptors = registry.descriptors();
        assert_eq!(descriptors.len(), 52);
        assert!(descriptors.windows(2).all(|pair| pair[0].tag < pair[1].tag));
        assert!(descriptors.iter().all(|descriptor| descriptor.builtin));
        assert!(
            descriptors
                .iter()
                .all(|descriptor| !descriptor.style_properties.is_empty())
        );

        let button = registry.descriptor("Button").unwrap();
        assert_eq!(button.default_binding, Some(BindingProperty::Text));
        assert_eq!(button.binding_properties, vec![BindingProperty::Text]);
        assert!(
            button
                .properties
                .iter()
                .any(|property| property == "on-click")
        );
        let typography = registry.descriptor("Typography").unwrap();
        assert_eq!(typography.default_binding, Some(BindingProperty::Text));
        assert!(
            typography
                .style_properties
                .iter()
                .any(|property| property == "line-height")
        );
        assert_eq!(button.actions, vec![UiActionKind::Activated]);
        let auto_complete = registry.descriptor("AutoComplete").unwrap();
        assert_eq!(auto_complete.default_binding, Some(BindingProperty::Text));
        assert!(
            auto_complete
                .actions
                .contains(&UiActionKind::SelectionChanged)
        );
        assert_eq!(button.child_policy, WidgetChildPolicy::None);

        assert_eq!(
            registry.descriptor("Panel").unwrap().child_policy,
            WidgetChildPolicy::Multiple
        );
        assert_eq!(
            registry.descriptor("Frame").unwrap().child_policy,
            WidgetChildPolicy::Single
        );
        assert_eq!(
            registry.descriptor("Collapse").unwrap().child_policy,
            WidgetChildPolicy::KeyedMultiple
        );
        let drawer = registry.descriptor("Drawer").unwrap();
        assert_eq!(drawer.child_policy, WidgetChildPolicy::Single);
        assert_eq!(drawer.actions, vec![UiActionKind::Closed]);
    }

    #[test]
    fn custom_descriptor_preserves_editor_contract() {
        let mut registry = WidgetFactoryRegistry::new();
        let descriptor = WidgetDescriptor {
            tag: "ProductCard".into(),
            default_binding: Some(BindingProperty::Text),
            binding_properties: vec![BindingProperty::Text],
            properties: vec!["title".into(), "price".into()],
            style_properties: vec!["background".into()],
            actions: vec![UiActionKind::Activated],
            child_policy: WidgetChildPolicy::OptionalSingle,
            builtin: true,
        };
        registry
            .register_bindable_descriptor(descriptor, label_binding(), |_, _| {
                Ok(Box::new(Label::new("Product")))
            })
            .unwrap();

        let descriptor = registry.descriptor("ProductCard").unwrap();
        assert!(!descriptor.builtin);
        assert_eq!(descriptor.default_binding, Some(BindingProperty::Text));
        assert_eq!(descriptor.properties, vec!["title", "price"]);
        assert_eq!(descriptor.actions, vec![UiActionKind::Activated]);
        assert_eq!(descriptor.child_policy, WidgetChildPolicy::OptionalSingle);
    }

    #[test]
    fn custom_binding_uses_the_registered_adapter_without_builder_type_branches() {
        let mut registry = WidgetFactoryRegistry::new();
        let mut descriptor = WidgetDescriptor::custom("ProductTitle");
        descriptor.default_binding = Some(BindingProperty::Text);
        descriptor.binding_properties = vec![BindingProperty::Text];
        registry
            .register_bindable_descriptor(descriptor, label_binding(), |_, _| {
                Ok(Box::new(Label::new("initial")))
            })
            .unwrap();

        let document =
            UiDocument::parse(r#"<ProductTitle id="title" bind="product.title"/>"#).unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let title = output.id("title").unwrap();
        let mut scene = scene_from(&mut output);
        assert!(output.apply_bindings(
            &mut scene,
            &BTreeMap::from([("product.title".into(), UiValue::Text("Updated".into()))])
        ));
        assert_eq!(
            scene
                .with_widget(title, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Label>()
                        .map(|label| label.text().to_owned())
                })
                .flatten(),
            Some("Updated".into())
        );
    }

    #[test]
    fn custom_composite_builds_children_through_the_shared_context() {
        let mut registry = WidgetFactoryRegistry::new();
        let mut descriptor = WidgetDescriptor::custom("ProductStack");
        descriptor.child_policy = WidgetChildPolicy::Multiple;
        registry
            .register_composite_descriptor(descriptor, |context, element, _| {
                let mut panel = Panel::new();
                panel.set_padding(0.0);
                for child in &element.children {
                    panel.add_child(context.build_widget(child)?);
                }
                Ok(Box::new(panel))
            })
            .unwrap();

        let document = UiDocument::parse(
            r#"<ProductStack id="stack"><Label id="first"/><Label id="second"/></ProductStack>"#,
        )
        .unwrap();
        let output = document.build(&StyleSheet::default(), &registry).unwrap();
        assert!(output.id("stack").is_some());
        assert!(output.id("first").is_some());
        assert!(output.id("second").is_some());
    }

    #[test]
    fn registry_rejects_duplicate_tags_and_binding_metadata_without_adapter() {
        let mut registry = WidgetFactoryRegistry::new();
        assert!(
            registry
                .register("Button", |_, _| Ok(Box::new(Label::new("x"))))
                .is_err()
        );

        let mut descriptor = WidgetDescriptor::custom("BrokenBinding");
        descriptor.default_binding = Some(BindingProperty::Text);
        descriptor.binding_properties = vec![BindingProperty::Text];
        assert!(
            registry
                .register_descriptor(descriptor, |_, _| Ok(Box::new(Label::new("x"))))
                .is_err()
        );
    }

    #[test]
    fn descriptor_child_policy_is_enforced_before_factory_execution() {
        let registry = WidgetFactoryRegistry::new();
        let error = UiDocument::parse("<Button><Label/></Button>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .err()
            .expect("button child must be rejected");
        assert!(error.to_string().contains("accepts no children"));

        let error = UiDocument::parse("<Frame/>")
            .unwrap()
            .build(&StyleSheet::default(), &registry)
            .err()
            .expect("frame content is required");
        assert!(error.to_string().contains("exactly one child"));
    }

    #[test]
    fn builds_managed_frame_with_margins_shadow_and_clip() {
        let mut output = build(
            r##"
            <Frame frame-role="surface" padding="4 8 6 10" outer-margin="3 5"
                   background="#112233" border-color="#445566" border-width="2"
                   corner-radius="7" shadow-color="#00000080" shadow-offset="2 4"
                   shadow-blur="12" shadow-spread="1" clip-content="true">
              <Label text="Content"/>
            </Frame>
            "##,
        );
        let root = output.take_root();
        let frame = root
            .as_any()
            .downcast_ref::<FrameContainer>()
            .expect("frame root");

        assert_eq!(frame.role(), Some(FrameRole::Surface));
        assert_eq!(frame.clip(), FrameClip::FillRect);
        assert_eq!(
            frame.frame().inner_margin(),
            Margin::new(10.0, 8.0, 4.0, 6.0)
        );
        assert_eq!(frame.frame().outer_margin(), Margin::symmetric(5.0, 3.0));
        assert_eq!(frame.frame().shadow().blur, 12.0);
        assert_eq!(frame.frame().shadow().offset, Vec2::new(2.0, 4.0));
    }

    #[test]
    fn builds_named_nine_slice_frame_brush() {
        let mut atlas = crate::UiTextureAtlas::new(32, 32);
        let handle = atlas.insert_rgba8(16, 16, &[255; 16 * 16 * 4]);
        let mut registry = WidgetFactoryRegistry::new();
        registry.set_image_resource(
            "panel-skin",
            DeclarativeImageResource {
                handle,
                size: Vec2::new(16.0, 16.0),
                sdf_distance_range: None,
            },
        );
        let document = UiDocument::parse(
            r##"
            <Frame background-image="panel-skin" nine-slice="4" image-tint="#ccddee"
                   fill-center="false"><Label text="Content"/></Frame>
            "##,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let root = output.take_root();
        let frame = root
            .as_any()
            .downcast_ref::<FrameContainer>()
            .expect("frame root");
        let FrameBrush::NineSlice(brush) = frame.frame().brush() else {
            panic!("nine-slice brush expected");
        };
        assert_eq!(brush.image, handle);
        assert_eq!(brush.slice.left, 4.0);
        assert!(!brush.slice.fill_center);
    }

    #[test]
    fn builds_sdf_frame_brush_from_resource_metadata() {
        let mut atlas = crate::UiTextureAtlas::new(32, 32);
        let handle = atlas.insert_sdf_rgba8(16, 16, &[128; 16 * 16 * 4], 10.0);
        let mut registry = WidgetFactoryRegistry::new();
        registry.set_image_resource(
            "sdf-panel",
            DeclarativeImageResource {
                handle,
                size: Vec2::new(16.0, 16.0),
                sdf_distance_range: Some(10.0),
            },
        );
        let document = UiDocument::parse(
            r##"
            <Frame background-image="sdf-panel" nine-slice="4" sdf-fill="#112233"
                   sdf-stroke-color="#abcdef" sdf-stroke-width="2"
                   sdf-glow-color="#33669980" sdf-glow-width="6">
              <Label text="Content"/>
            </Frame>
            "##,
        )
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let root = output.take_root();
        let frame = root
            .as_any()
            .downcast_ref::<FrameContainer>()
            .expect("frame root");
        let FrameBrush::SdfNineSlice(brush) = frame.frame().brush() else {
            panic!("SDF brush expected");
        };
        assert_eq!(brush.distance_range, 10.0);
        assert_eq!(brush.stroke.unwrap().width, 2.0);
        assert_eq!(brush.glow.unwrap().width, 6.0);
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
            <DockPanel splitter-size="1" splitter-highlight-size="4" splitter-hit-extend="5">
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
        assert_eq!(dock.style().splitter_highlight_size, 4.0);
        assert_eq!(dock.style().splitter_hit_extend, 5.0);
    }

    #[test]
    fn builds_hidden_tab_view_with_stable_selected_key() {
        let mut output = build(
            r#"
            <TabView tab-bar="hidden" selected-key="search">
              <Tab key="explorer" title="Explorer"><Label text="Files"/></Tab>
              <Tab key="search" title="Search"><Label text="Results"/></Tab>
            </TabView>
            "#,
        );
        let root = output.take_root();
        let tabs = root
            .as_any()
            .downcast_ref::<TabView>()
            .expect("tab view root");
        assert_eq!(tabs.tab_bar_visibility(), TabBarVisibility::Hidden);
        assert_eq!(tabs.active_key(), Some("search"));
    }

    #[test]
    fn rejects_duplicate_declarative_tab_keys() {
        let source = r#"
            <TabView>
              <Tab key="same" title="One"><Label text="One"/></Tab>
              <Tab key="same" title="Two"><Label text="Two"/></Tab>
            </TabView>
            "#;
        let error = match UiDocument::parse(source)
            .unwrap()
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        {
            Ok(_) => panic!("duplicate keys must fail"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("duplicate Tab key 'same'"));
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

        let mut segmented_output =
            build(r#"<SegmentedControl><Item text="One"/><Item text="Two"/></SegmentedControl>"#);
        let mut segmented = segmented_output.take_root();
        segmented.apply_theme(&Theme::light());
        assert_eq!(
            segmented
                .as_any()
                .downcast_ref::<SegmentedControl>()
                .unwrap()
                .style()
                .background,
            Theme::light().palette.field
        );

        let mut tabs_output =
            build(r#"<TabView><Tab key="one" title="One"><Label>Body</Label></Tab></TabView>"#);
        let mut tabs = tabs_output.take_root();
        tabs.apply_theme(&Theme::light());
        assert_eq!(
            tabs.as_any()
                .downcast_ref::<TabView>()
                .unwrap()
                .style()
                .active_tab_color,
            Theme::light().palette.elevated
        );
    }

    #[test]
    fn builds_antd_normalized_typography_from_xml_and_css() {
        let styles =
            StyleSheet::parse(".lead { line-height: 1.8; color: #52c41a; margin-bottom: 12; }")
                .unwrap();
        let mut output = UiDocument::parse(
            r#"<Typography id="lead" class="lead" variant="title" level="2"
                            type="success" underline="true" strong="true" copyable="true"
                            ellipsis="true" ellipsis-rows="2" expandable="true">
                 EUI Typography
               </Typography>"#,
        )
        .unwrap()
        .build(&styles, &WidgetFactoryRegistry::new())
        .unwrap();
        let root = output.take_root();
        let typography = root
            .as_any()
            .downcast_ref::<Typography>()
            .expect("Typography XML should build Typography");
        assert_eq!(typography.variant(), TypographyVariant::Title(2));
        assert_eq!(typography.tone(), TypographyTone::Success);
        assert!(typography.decorations().underline);
        assert!(typography.decorations().strong);
        assert!(typography.copyable().is_some());
        assert_eq!(typography.ellipsis().unwrap().rows, 2);
        assert!(typography.ellipsis().unwrap().expandable);
        assert_eq!(typography.style().font_size, 30.0);
        assert_eq!(typography.style().line_height, 1.8);
        assert_eq!(typography.style().margin_bottom, 12.0);
        assert_eq!(
            typography.style().color,
            crate::color_from_srgb(0x52, 0xc4, 0x1a)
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
    fn builds_context_menu_with_disabled_items_and_theme_ownership() {
        let mut output = build(
            r#"<ContextMenu id="menu" open="true"><MenuItem label="Open"/><MenuItem label="Disabled" disabled="true"/></ContextMenu>"#,
        );
        let id = output.id("menu").unwrap();
        let mut scene = scene_from(&mut output);
        let menu = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<ContextMenu>())
            .unwrap();
        assert!(menu.is_visible());
        assert_eq!(menu.items().len(), 2);
        assert!(!menu.items()[1].enabled);

        scene.set_theme(Theme::light()).unwrap();
        let menu = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<ContextMenu>())
            .unwrap();
        assert_eq!(menu.style().background, Theme::light().palette.elevated);
    }

    #[test]
    fn builds_drawer_with_content_placement_and_style() {
        let styles = StyleSheet::parse(
            ".details { background: #1a2028; mask-color: #00000073; content-padding: 18 20; }",
        )
        .unwrap();
        let mut output = UiDocument::parse(
            r#"
            <Drawer id="details" class="details" title="Details" placement="left"
                    size="large" open="true" mask="true" keyboard="true">
              <VBox><TextInput id="drawer-input"/></VBox>
            </Drawer>
            "#,
        )
        .unwrap()
        .build(&styles, &WidgetFactoryRegistry::new())
        .unwrap();

        assert!(output.id("details").is_some());
        assert!(output.id("drawer-input").is_some());
        let root = output.take_root();
        let drawer = root
            .as_any()
            .downcast_ref::<Drawer>()
            .expect("Drawer XML should build a Drawer widget");
        assert_eq!(drawer.title(), "Details");
        assert_eq!(drawer.placement(), DrawerPlacement::Left);
        assert_eq!(drawer.size(), Drawer::LARGE_SIZE);
        assert!(drawer.is_open());
        assert!(drawer.is_masked());
        assert_eq!(drawer.style().background, Color32::from_rgb(26, 32, 40));
        assert_eq!(drawer.style().content_padding, Vec2::new(20.0, 18.0));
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
    fn builds_auto_complete_with_free_text_and_options() {
        let mut output = build(
            r#"
            <AutoComplete id="command" text="render." placeholder="输入命令"
                          select-on-enter="false" bind="console.command">
              <Option value="render.fov" label="render.fov" secondary="Number"/>
              <Option value="render.vsync" label="render.vsync" secondary="Boolean"/>
            </AutoComplete>
            "#,
        );
        let id = output.id("command").unwrap();
        let mut scene = scene_from(&mut output);
        let input = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<AutoComplete>())
            .unwrap();
        assert_eq!(input.text(), "render.");
        assert_eq!(input.options().len(), 2);
        assert!(!input.select_on_enter());

        let values = BTreeMap::from([("console.command".into(), UiValue::Text("ui.frame".into()))]);
        assert!(output.apply_bindings(&mut scene, &values));
        let input = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<AutoComplete>())
            .unwrap();
        assert_eq!(input.text(), "ui.frame");
    }

    #[test]
    fn builds_tree_view_and_inspector_from_xml() {
        let mut output = build(
            r##"
            <DockPanel>
              <Left size="220">
                <TreeView id="hierarchy" indent="18" indent-guide-color="#334455"
                          indent-guide-width="1.5" toggle-size="15"
                          toggle-color="#778899" toggle-stroke-width="1.25">
                  <TreeNode key="canvas" label="Canvas" icon="◇" secondary="Root"
                            badge="1" tooltip="Canvas root" expanded="true">
                    <TreeNode label="Button"/>
                  </TreeNode>
                </TreeView>
              </Left>
              <Center>
                <Inspector id="details" title="Inspector" subtitle="Selected widget"
                           search="layout" filter="favorites"
                           show-advanced="true" locked="true">
                  <InspectorCategory key="layout" label="布局">
                    <InspectorProperty key="layout.position" label="位置"
                      type="vector2" value="12 24" default="0 0" favorite="true"/>
                  </InspectorCategory>
                </Inspector>
              </Center>
            </DockPanel>
            "##,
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
        assert_eq!(tree.roots()[0].key, "canvas");
        assert_eq!(tree.roots()[0].secondary.as_deref(), Some("Root"));
        assert_eq!(tree.roots()[0].badge.as_deref(), Some("1"));
        assert_eq!(tree.roots()[0].tooltip.as_deref(), Some("Canvas root"));
        assert_eq!(tree.style().indent, 18.0);
        assert_eq!(
            tree.style().indent_guide_color,
            Color32::from_rgb(51, 68, 85)
        );
        assert_eq!(tree.style().indent_guide_stroke_width, 1.5);
        assert_eq!(tree.style().toggle_size, 15.0);
        assert_eq!(
            tree.style().toggle_icon_color,
            Color32::from_rgb(119, 136, 153)
        );
        assert_eq!(tree.style().toggle_stroke_width, 1.25);
        assert!(matches!(
            tree.roots()[0].icon,
            Some(crate::widgets::TreeNodeIcon::Glyph(ref icon)) if icon == "◇"
        ));
        let inspector = scene
            .widget(details)
            .unwrap()
            .as_any()
            .downcast_ref::<Inspector>()
            .unwrap();
        assert_eq!(inspector.search_query(), "layout");
        assert_eq!(
            inspector.filter(),
            crate::widgets::InspectorFilter::Favorites
        );
        assert!(inspector.show_advanced());
        assert!(inspector.is_locked());
        assert_eq!(inspector.categories_len(), 1);
        assert_eq!(inspector.visible_property_count(), 1);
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
        frame.actions.push(
            crate::widgets::UiAction::new(input_id, UiActionKind::ValueChanged)
                .with_value(crate::widgets::UiActionValue::Number(3000.0)),
        );
        assert!(output.capture_bindings(&scene, &frame, &mut values));
        assert_eq!(values["floor.height"], UiValue::Number(3000.0));
    }

    #[test]
    fn declarative_slider_applies_its_declared_step_disabled_and_theme_contract() {
        let mut output =
            build(r#"<Slider id="gain" min="0" max="10" value="3" step="2" disabled="true"/>"#);
        let id = output.id("gain").unwrap();
        let mut scene = scene_from(&mut output);
        let slider = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Slider>())
            .unwrap();
        assert_eq!(slider.value(), 4.0);
        assert!(!Widget::is_enabled(slider));

        scene.set_theme(Theme::light()).unwrap();
        let slider = scene
            .widget(id)
            .and_then(|widget| widget.as_any().downcast_ref::<Slider>())
            .unwrap();
        assert_eq!(slider.style().fill_color, Theme::light().palette.accent);
    }

    #[test]
    fn declarative_checkbox_and_radio_share_checked_binding_contract() {
        let mut output = build(
            r#"<VBox><Checkbox id="check" text="Check" bind="demo.check"/><RadioButton id="radio" text="Radio" bind="demo.radio"/></VBox>"#,
        );
        let check = output.id("check").unwrap();
        let radio = output.id("radio").unwrap();
        let mut scene = scene_from(&mut output);
        let values = BTreeMap::from([
            ("demo.check".into(), UiValue::Bool(true)),
            ("demo.radio".into(), UiValue::Bool(true)),
        ]);
        assert!(output.apply_bindings(&mut scene, &values));
        assert!(
            scene
                .widget(check)
                .and_then(|widget| widget.as_any().downcast_ref::<Checkbox>())
                .unwrap()
                .is_checked()
        );
        assert!(
            scene
                .widget(radio)
                .and_then(|widget| widget.as_any().downcast_ref::<RadioButton>())
                .unwrap()
                .is_selected()
        );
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
        frame.actions.push(
            crate::widgets::UiAction::new(picker_id, UiActionKind::ValueChanged).with_value(
                crate::widgets::UiActionValue::Time {
                    hour: 9,
                    minute: 10,
                    second: 0,
                },
            ),
        );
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
        frame.actions.push(
            crate::widgets::UiAction::new(picker_id, UiActionKind::ValueChanged).with_value(
                crate::widgets::UiActionValue::Date {
                    year: 2024,
                    month: 2,
                    day: 29,
                },
            ),
        );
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
        assert_eq!(picker.color(), crate::color_from_srgb(0xeb, 0x5d, 0x64));
    }
}
