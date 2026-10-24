use super::*;

type Factory = dyn Fn(
    &mut dyn WidgetBuildContext,
    &UiElement,
    &ResolvedStyle,
) -> Result<WidgetRef, DeclarativeError>;
type BuiltinFactory =
    for<'a> fn(&mut Builder<'a>, &UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError>;

#[derive(Clone)]
pub(super) enum RegisteredFactory {
    Builtin(BuiltinFactory),
    Custom(Arc<Factory>),
}

#[derive(Clone)]
pub(super) struct FactoryRegistration {
    pub(super) build: RegisteredFactory,
    pub(super) descriptor: WidgetDescriptor,
    pub(super) binding: Option<WidgetBindingAdapter>,
    pub(super) style: Option<WidgetStyleAdapter>,
    pub(super) layout: WidgetLayoutDescriptor,
    pub(super) author_validator: Option<fn(&UiElement) -> Result<(), DeclarativeError>>,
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

/// Exact arrangement support declared without calling a widget factory.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetLayoutCapability {
    /// Custom factories have no layout contract until explicitly registered.
    #[default]
    Unknown,
    LegacyIntrinsic,
    Slot,
}

/// The incoming slot schema a parent offers to its direct widget children.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SlotParentKind {
    #[default]
    None,
    Anchor,
    Overlay,
    HorizontalLinear,
    VerticalLinear,
    /// Overlay Slots inside explicitly sized or intrinsic grid cells.
    Grid,
    /// Overlay Slots inside allocated Dock regions.
    Dock,
    /// Common ItemLayout fields inside wrapping flow.
    Wrap,
    /// Reserved for containers without an implemented typed Slot path.
    Unsupported,
}

/// How XML children relate to widgets. Data rows are not widget factories.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayoutChildTopology {
    #[default]
    Widgets,
    Data,
    /// Each named wrapper holds exactly one widget, for example TabView/Tab.
    SingleContentRegions(&'static [&'static str]),
    /// ApplicationLayerHost's Content and optional GlobalOverlays regions.
    ApplicationRegions,
}

/// Layout-only schema, kept separate so existing WidgetDescriptor literals work.
///
/// This does not declare a validator for arbitrary widget properties or bindings.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WidgetLayoutDescriptor {
    pub capability: WidgetLayoutCapability,
    pub child_slot: SlotParentKind,
    pub child_topology: LayoutChildTopology,
    /// None means a custom factory has not declared its participation contract.
    pub participation: Option<LayoutParticipation>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotFieldType {
    Length,
    Pixels,
    Insets,
    Alignment,
    AnchorAxis,
    Fraction,
    Weight,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutUnit {
    Unitless,
    LogicalPixels,
    Percent,
}

/// Queryable field contract shared by authoring tools and the pure validator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotFieldDescriptor {
    pub name: &'static str,
    pub value_type: SlotFieldType,
    pub units: &'static [LayoutUnit],
    /// None denotes an absent optional maximum, not an accepted "none" literal.
    pub default_value: Option<&'static str>,
    pub parents: &'static [SlotParentKind],
    /// Supports theme-token binding through the owning parent Slot.
    pub bindable: bool,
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

type BindingChangeCheck = fn(&dyn Widget, BindingProperty, &UiValue) -> bool;
type BindingValidator = fn(BindingProperty, &UiValue) -> Result<(), String>;

/// Type-erased binding operations registered together with a widget factory.
///
/// Keeping this adapter in the registry means the binding runtime never needs
/// a central concrete-widget downcast chain. Custom widgets can participate in
/// the same two-way binding path as built-ins.
#[derive(Clone, Copy)]
pub struct WidgetBindingAdapter {
    apply: fn(&mut dyn Widget, BindingProperty, &UiValue) -> bool,
    capture: fn(&dyn Widget, BindingProperty, &crate::widgets::UiAction) -> Option<UiValue>,
    in_place_change_check: Option<BindingChangeCheck>,
    validate: Option<BindingValidator>,
}

impl WidgetBindingAdapter {
    pub fn new(
        apply: fn(&mut dyn Widget, BindingProperty, &UiValue) -> bool,
        capture: fn(&dyn Widget, BindingProperty, &crate::widgets::UiAction) -> Option<UiValue>,
    ) -> Self {
        Self {
            apply,
            capture,
            in_place_change_check: None,
            validate: None,
        }
    }

    /// An adapter whose setter never changes Widget IDs or child structure.
    /// The read-only check prevents an unchanged value from dirtying the scene.
    pub fn new_in_place(
        apply: fn(&mut dyn Widget, BindingProperty, &UiValue) -> bool,
        capture: fn(&dyn Widget, BindingProperty, &crate::widgets::UiAction) -> Option<UiValue>,
        change_check: fn(&dyn Widget, BindingProperty, &UiValue) -> bool,
    ) -> Self {
        Self {
            apply,
            capture,
            in_place_change_check: Some(change_check),
            validate: None,
        }
    }

    pub(super) fn in_place_change_check(self) -> Option<BindingChangeCheck> {
        self.in_place_change_check
    }

    pub(super) fn apply(
        self,
        widget: &mut dyn Widget,
        property: BindingProperty,
        value: &UiValue,
    ) -> bool {
        (self.apply)(widget, property, value)
    }

    /// Adds a value validator. Invalid values keep the current widget state and
    /// are reported through `BuildOutput::binding_diagnostics`.
    pub fn with_validator(
        mut self,
        validate: fn(BindingProperty, &UiValue) -> Result<(), String>,
    ) -> Self {
        self.validate = Some(validate);
        self
    }

    pub(super) fn validator(self) -> Option<BindingValidator> {
        self.validate
    }

    pub(super) fn capture(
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
    pub(super) registrations: HashMap<String, FactoryRegistration>,
    pub(super) images: HashMap<String, DeclarativeImageResource>,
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
                style: None,
                build: RegisteredFactory::Custom(Arc::new(factory)),
                descriptor,
                binding: None,
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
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
                style: None,
                build: RegisteredFactory::Custom(Arc::new(factory)),
                descriptor,
                binding: Some(binding),
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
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
                style: None,
                build: RegisteredFactory::Custom(Arc::new(factory)),
                descriptor,
                binding,
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// Registers in-place style preparation without invoking the factory again.
    pub fn register_style_adapter(
        &mut self,
        tag: &str,
        adapter: WidgetStyleAdapter,
    ) -> Result<(), DeclarativeError> {
        let registration = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| DeclarativeError::UnknownWidget(tag.to_owned()))?;
        registration.style = Some(adapter);
        Ok(())
    }

    /// Returns whether a built-in or custom factory owns this tag.
    pub fn contains(&self, tag: &str) -> bool {
        self.registrations.contains_key(tag)
    }

    /// Installs an in-process, pure property contract for a custom author widget.
    /// The function must validate values without building widgets or loading resources.
    /// Registration is code-owned; author documents cannot opt themselves into this contract.
    pub fn register_author_validator(
        &mut self,
        tag: &str,
        validate: fn(&UiElement) -> Result<(), DeclarativeError>,
    ) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| DeclarativeError::UnknownWidget(tag.to_owned()))?;
        if entry.descriptor.builtin {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: tag.to_owned(),
                message: "built-in author contracts cannot be replaced".into(),
            });
        }
        entry.author_validator = Some(validate);
        Ok(())
    }

    pub fn supports_authoring(&self, tag: &str) -> bool {
        self.registrations
            .get(tag)
            .is_some_and(|entry| entry.descriptor.builtin || entry.author_validator.is_some())
    }

    /// Pure custom-property validation. Built-ins keep their existing EUI validator.
    pub fn validate_author_properties(&self, element: &UiElement) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get(&element.tag)
            .ok_or_else(|| DeclarativeError::UnknownWidget(element.tag.clone()))?;
        if let Some(validate) = entry.author_validator {
            return validate(element);
        }
        if entry.descriptor.builtin {
            if element.tag == "TextInput" {
                builtins::validate_text_input_properties(element)?;
                styles::text_input_size(element, &ResolvedStyle::default())?;
                styles::text_input_variant(element, &ResolvedStyle::default())?;
            }
            if element.tag == "TimePicker" {
                builtins::validate_time_picker_properties(element)?;
                styles::text_input_size(element, &ResolvedStyle::default())?;
                styles::text_input_variant(element, &ResolvedStyle::default())?;
                builtins::time_picker_status(element, &ResolvedStyle::default())?;
            }
            if element.tag == "Switch" {
                builtins::validate_switch_properties(element)?;
            }
            if element.tag == "SegmentedControl" {
                builtins::validate_segmented_properties(element)?;
            }
            if element.tag == "Splitter" {
                builtins::validate_splitter_properties(element)?;
            }
            return Ok(());
        }
        Err(DeclarativeError::InvalidWidgetDescriptor {
            tag: element.tag.clone(),
            message: "custom widget has no pure author property contract".into(),
        })
    }

    /// Validates effective style values for built-ins with a pure author contract.
    /// This uses the runtime parser and never constructs a Widget or loads fonts.
    pub fn validate_author_style(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<(), DeclarativeError> {
        if matches!(
            element.tag.as_str(),
            "TextInput" | "TimePicker" | "Switch" | "SegmentedControl" | "Splitter"
        ) {
            // Match the builder's XML-over-CSS precedence and token resolution.
            let theme = Theme::default();
            let mut resolved = style.clone();
            let mut element = element.clone();
            for name in styles::supported_fields(&element.tag) {
                if let Some(value) = element.attribute(name).map(str::to_owned) {
                    override_widget_attribute(&mut resolved, &element.tag, name, &value, &theme)?;
                    if let Some(value) = resolved.get(name) {
                        element.attributes.insert((*name).into(), value.into());
                    }
                }
            }
            if element.tag == "Splitter" {
                styles::validate_splitter_style(&element, &resolved)?;
            } else if element.tag == "SegmentedControl" {
                styles::validate_segmented_style(&element, &resolved)?;
            } else if element.tag == "Switch" {
                styles::validate_switch_style(&element, &resolved)?;
            } else if element.tag == "TimePicker" {
                styles::validate_time_picker_style(&element, &resolved)?;
            } else {
                styles::validate_text_input_style(&element, &resolved)?;
            }
        }
        Ok(())
    }

    /// Returns the complete declarative contract for one registered tag.
    pub fn descriptor(&self, tag: &str) -> Option<WidgetDescriptor> {
        self.registrations
            .get(tag)
            .map(|entry| entry.descriptor.clone())
    }

    /// Actual in-place style fields accepted by this tag's owner, without
    /// constructing a widget. Built-ins use the same allowlist as validation;
    /// custom factories supply their own descriptor contract.
    pub fn supported_style_fields(&self, tag: &str) -> Option<Vec<String>> {
        self.registrations.get(tag).map(|entry| {
            if entry.descriptor.builtin {
                styles::supported_fields(tag)
                    .iter()
                    .map(|field| (*field).to_owned())
                    .collect()
            } else {
                entry.descriptor.style_properties.clone()
            }
        })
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

    /// Returns the registered layout contract without instantiating a widget.
    pub fn layout_descriptor(&self, tag: &str) -> Option<&WidgetLayoutDescriptor> {
        self.registrations.get(tag).map(|entry| &entry.layout)
    }

    /// Declares a custom factory's layout contract. The factory must honor it.
    /// Built-in contracts are maintained with their implementation and immutable here.
    pub fn register_layout_descriptor(
        &mut self,
        tag: &str,
        descriptor: WidgetLayoutDescriptor,
    ) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| DeclarativeError::UnknownWidget(tag.to_owned()))?;
        if entry.descriptor.builtin {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: tag.to_owned(),
                message: "built-in layout contracts cannot be replaced".into(),
            });
        }
        entry.layout = descriptor;
        Ok(())
    }

    /// Fields applicable to children of this registered parent, in stable order.
    pub fn slot_fields(&self, parent_tag: &str) -> Vec<&'static SlotFieldDescriptor> {
        let Some(parent) = self.layout_descriptor(parent_tag) else {
            return Vec::new();
        };
        SLOT_FIELDS
            .iter()
            .filter(|field| field.parents.contains(&parent.child_slot))
            .collect()
    }

    pub(super) fn registration(&self, tag: &str) -> Option<FactoryRegistration> {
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
                style: styles::adapter(&descriptor.tag),
                layout: builtin_layout_descriptor(&descriptor),
                author_validator: None,
                build: RegisteredFactory::Builtin(build),
                descriptor,
                binding,
            },
        );
    }

    fn register_builtins(&mut self) {
        use BindingProperty::{Checked, Selected, Text, Value};
        use UiActionKind::{
            Activated, Cancelled, Cleared, Closed, Collapsed, Completed, Confirmed,
            ContextRequested, Decremented, Dismissed, EditCancelled, EditConfirmed, EditStarted,
            Expanded, Highlighted, Incremented, Moved, Opened, Pressed, Released, Resized,
            SelectionChanged, Submitted, ValueChanged, ViewChanged,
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
        let date_picker_properties = &[
            "value",
            "format",
            "min-date",
            "max-date",
            "placeholder",
            "open",
            "allow-clear",
            "show-today",
            "need-confirm",
            "input-read-only",
            "disabled",
            "bind",
        ];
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
            "Visibility",
            None,
            None,
            build_visibility,
            &["state"],
            &[],
            Single
        );
        builtin!(
            "AnchorPanel",
            None,
            None,
            build_anchor_panel,
            &["padding"],
            &[],
            Multiple
        );
        builtin!(
            "OverlayPanel",
            None,
            None,
            build_overlay_panel,
            &["padding"],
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
            "Splitter",
            None,
            None,
            build_splitter,
            &[
                "orientation",
                "lazy",
                "disabled",
                "collapse-icons",
                "semantics-label"
            ],
            &[
                EditStarted,
                Resized,
                Completed,
                EditConfirmed,
                EditCancelled,
                Collapsed,
                Expanded
            ],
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
            &["padding", "spacing", "gap"],
            &[],
            Multiple
        );
        builtin!(
            "GridPanel",
            None,
            None,
            build_grid,
            &["padding", "spacing", "gap", "cell-size", "row", "column"],
            &[],
            Multiple
        );
        builtin!(
            "UniformGridPanel",
            None,
            None,
            build_uniform_grid,
            &[
                "padding",
                "spacing",
                "gap",
                "cell-size",
                "row",
                "column",
                "columns"
            ],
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
            &[
                "padding",
                "horizontal-scroll",
                "vertical-scroll",
                "background"
            ],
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
            &[
                "text",
                "enabled",
                "disabled",
                "type",
                "bind",
                "on-click",
                "icon-ref",
                "size",
                "shape",
                "icon-placement",
                "loading",
                "danger",
                "ghost",
                "block",
                "semantics-label"
            ],
            &[Activated],
            NoChildren
        );
        builtin!(
            "Checkbox",
            Some(Checked),
            Some(checkbox_binding()),
            build_checkbox,
            &["text", "checked", "indeterminate", "disabled", "bind"],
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
        builtin!(
            "MathFormula",
            Some(Text),
            Some(math_formula_binding()),
            build_math_formula,
            &["text", "math-style", "semantics-label", "bind"],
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
            Some(BindingProperty::IconRef),
            Some(icon_binding()),
            build_icon,
            &[
                "text",
                "symbol",
                "icon-ref",
                "svg-path",
                "view-box",
                "svg-mode",
                "bind",
                "bind-property"
            ],
            &[],
            NoChildren
        );
        self.registrations
            .get_mut("Icon")
            .expect("Icon was just registered")
            .descriptor
            .style_properties
            .extend(["size", "icon-size"].map(str::to_owned));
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
                "prefix",
                "suffix",
                "format",
                "value",
                "min",
                "max",
                "step",
                "disabled",
                "read-only",
                "error",
                "bind"
            ],
            &[
                EditStarted,
                ValueChanged,
                Incremented,
                Decremented,
                Submitted,
                EditConfirmed,
                EditCancelled
            ],
            NoChildren
        );
        builtin!(
            "TextInput",
            Some(Text),
            Some(text_input_binding()),
            build_text_input,
            &[
                "text",
                "placeholder",
                "multiline",
                "disabled",
                "read-only",
                "password",
                "submit-on-blur",
                "error",
                "size",
                "variant",
                "status",
                "prefix",
                "suffix",
                "prefix-icon",
                "suffix-icon",
                "allow-clear",
                "show-count",
                "max-length",
                "count-max",
                "count-mode",
                "password-reveal",
                "password-visible",
                "bind"
            ],
            &[ValueChanged, Submitted, Cleared],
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
            &[
                "value",
                "format",
                "placeholder",
                "hour-step",
                "minute-step",
                "second-step",
                "use-12-hours",
                "allow-clear",
                "show-now",
                "need-confirm",
                "open",
                "disabled",
                "input-read-only",
                "change-on-scroll",
                "hide-disabled-options",
                "disabled-hours",
                "disabled-minutes",
                "disabled-seconds",
                "placement",
                "prefix",
                "prefix-icon",
                "suffix-icon",
                "bind"
            ],
            &[Opened, Closed, ValueChanged, Cleared],
            NoChildren
        );
        builtin!(
            "DatePicker",
            Some(Text),
            Some(date_picker_binding()),
            build_date_picker,
            date_picker_properties,
            &[Opened, Closed, ValueChanged, Cleared, ViewChanged],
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
            &[
                "value",
                "format",
                "mode",
                "size",
                "trigger",
                "placement",
                "arrow",
                "presets",
                "preset-groups",
                "allow-clear",
                "disabled-alpha",
                "disabled-format",
                "show-text",
                "inline-palette",
                "open",
                "disabled",
                "bind",
            ],
            &[
                Opened,
                Closed,
                Cleared,
                SelectionChanged,
                EditStarted,
                ValueChanged,
                Completed,
                EditConfirmed,
                EditCancelled
            ],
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
        let mut breadcrumb = builtin_descriptor(
            "Breadcrumb",
            None,
            &["enabled", "on-activate"],
            &[Activated],
            KeyedMultiple,
        );
        breadcrumb.style_properties = styles::supported_fields("Breadcrumb")
            .iter()
            .map(|field| (*field).to_owned())
            .collect();
        self.add_builtin(breadcrumb, None, |builder, element, style| {
            Ok(Box::new(builder.build_breadcrumb(element, style)?))
        });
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
            &[
                "selected",
                "bind",
                "size",
                "orientation",
                "shape",
                "block",
                "disabled",
                "semantics-label"
            ],
            &[SelectionChanged],
            KeyedMultiple
        );
        builtin!(
            "Slider",
            Some(Value),
            Some(slider_binding()),
            build_slider,
            &[
                "value",
                "min",
                "max",
                "step",
                "disabled",
                "bind",
                "range",
                "range-start",
                "range-end",
                "orientation",
                "vertical",
                "reverse",
                "included",
                "draggable-track",
                "dots",
                "marks",
                "tooltip",
                "tooltip-format",
            ],
            &[
                Pressed,
                Released,
                EditStarted,
                EditConfirmed,
                EditCancelled,
                Completed,
                ValueChanged
            ],
            NoChildren
        );
        builtin!(
            "Switch",
            Some(Checked),
            Some(switch_binding()),
            build_switch,
            &[
                "checked",
                "disabled",
                "bind",
                "size",
                "loading",
                "read-only",
                "checked-text",
                "unchecked-text",
                "checked-icon",
                "unchecked-icon",
                "semantics-label"
            ],
            &[ValueChanged],
            NoChildren
        );
    }
}

fn builtin_layout_descriptor(descriptor: &WidgetDescriptor) -> WidgetLayoutDescriptor {
    let tag = descriptor.tag.as_str();
    let capability = match tag {
        "Visibility"
        | "AnchorPanel"
        | "OverlayPanel"
        | "HBox"
        | "VBox"
        | "GridPanel"
        | "UniformGridPanel"
        | "DockPanel"
        | "Splitter"
        | "WrapBox"
        | "SizeBox"
        | "Frame"
        | "FrameContainer"
        | "ScrollView"
        | "Canvas"
        | "ApplicationLayerHost"
        | "Button"
        | "Label"
        | "TextInput"
        | "TimePicker"
        | "Slider"
        | "Typography"
        | "MathFormula"
        | "InputNumber"
        | "ColorPicker"
        | "Checkbox"
        | "SegmentedControl"
        | "Switch" => WidgetLayoutCapability::Slot,
        _ => WidgetLayoutCapability::LegacyIntrinsic,
    };
    let child_slot = match tag {
        "AnchorPanel" => SlotParentKind::Anchor,
        "OverlayPanel" => SlotParentKind::Overlay,
        "HBox" => SlotParentKind::HorizontalLinear,
        "VBox" => SlotParentKind::VerticalLinear,
        "GridPanel" | "UniformGridPanel" => SlotParentKind::Grid,
        "DockPanel" => SlotParentKind::Dock,
        "WrapBox" => SlotParentKind::Wrap,
        _ => SlotParentKind::None,
    };
    let child_topology = match tag {
        "ApplicationLayerHost" => LayoutChildTopology::ApplicationRegions,
        "DockPanel" => {
            LayoutChildTopology::SingleContentRegions(&["Top", "Bottom", "Left", "Right", "Center"])
        }
        "TabView" => LayoutChildTopology::SingleContentRegions(&["Tab"]),
        "Collapse" => LayoutChildTopology::SingleContentRegions(&["CollapseItem"]),
        "Splitter" => LayoutChildTopology::SingleContentRegions(&["SplitterPanel"]),
        _ if descriptor.child_policy == WidgetChildPolicy::KeyedMultiple => {
            LayoutChildTopology::Data
        }
        _ => LayoutChildTopology::Widgets,
    };
    WidgetLayoutDescriptor {
        capability,
        child_slot,
        child_topology,
        participation: Some(match tag {
            "Window" | "Modal" | "Drawer" => LayoutParticipation::Overlay,
            _ => LayoutParticipation::Flow,
        }),
    }
}

const ALL_SLOT_PARENTS: &[SlotParentKind] = &[
    SlotParentKind::Anchor,
    SlotParentKind::Overlay,
    SlotParentKind::HorizontalLinear,
    SlotParentKind::VerticalLinear,
    SlotParentKind::Grid,
    SlotParentKind::Dock,
    SlotParentKind::Wrap,
];
const ANCHOR_PARENTS: &[SlotParentKind] = &[SlotParentKind::Anchor];
const OVERLAY_PARENTS: &[SlotParentKind] = &[
    SlotParentKind::Overlay,
    SlotParentKind::Grid,
    SlotParentKind::Dock,
];
const LINEAR_PARENTS: &[SlotParentKind] = &[
    SlotParentKind::HorizontalLinear,
    SlotParentKind::VerticalLinear,
];
const PIXELS: &[LayoutUnit] = &[LayoutUnit::LogicalPixels, LayoutUnit::Unitless];
const LENGTH_UNITS: &[LayoutUnit] = &[
    LayoutUnit::LogicalPixels,
    LayoutUnit::Unitless,
    LayoutUnit::Percent,
];
const UNITLESS: &[LayoutUnit] = &[LayoutUnit::Unitless];

macro_rules! slot_field {
    ($name:literal, $type:ident, $units:ident, $default:expr, $parents:ident) => {
        SlotFieldDescriptor {
            name: $name,
            value_type: SlotFieldType::$type,
            units: $units,
            default_value: $default,
            parents: $parents,
            bindable: true,
        }
    };
}

static SLOT_FIELDS: &[SlotFieldDescriptor] = &[
    slot_field!(
        "slot-width",
        Length,
        LENGTH_UNITS,
        Some("auto"),
        ALL_SLOT_PARENTS
    ),
    slot_field!(
        "slot-height",
        Length,
        LENGTH_UNITS,
        Some("auto"),
        ALL_SLOT_PARENTS
    ),
    slot_field!(
        "slot-min-width",
        Pixels,
        PIXELS,
        Some("0px"),
        ALL_SLOT_PARENTS
    ),
    slot_field!(
        "slot-min-height",
        Pixels,
        PIXELS,
        Some("0px"),
        ALL_SLOT_PARENTS
    ),
    slot_field!("slot-max-width", Pixels, PIXELS, None, ALL_SLOT_PARENTS),
    slot_field!("slot-max-height", Pixels, PIXELS, None, ALL_SLOT_PARENTS),
    slot_field!("slot-margin", Insets, PIXELS, Some("0px"), ALL_SLOT_PARENTS),
    slot_field!(
        "slot-align-x",
        Alignment,
        UNITLESS,
        Some("start"),
        OVERLAY_PARENTS
    ),
    slot_field!(
        "slot-align-y",
        Alignment,
        UNITLESS,
        Some("start"),
        OVERLAY_PARENTS
    ),
    slot_field!(
        "slot-x",
        AnchorAxis,
        PIXELS,
        Some("point(0, 0px)"),
        ANCHOR_PARENTS
    ),
    slot_field!(
        "slot-y",
        AnchorAxis,
        PIXELS,
        Some("point(0, 0px)"),
        ANCHOR_PARENTS
    ),
    slot_field!(
        "slot-pivot-x",
        Fraction,
        UNITLESS,
        Some("0"),
        ANCHOR_PARENTS
    ),
    slot_field!(
        "slot-pivot-y",
        Fraction,
        UNITLESS,
        Some("0"),
        ANCHOR_PARENTS
    ),
    slot_field!("slot-grow", Weight, UNITLESS, Some("0"), LINEAR_PARENTS),
    slot_field!(
        "slot-cross-align",
        Alignment,
        UNITLESS,
        Some("start"),
        LINEAR_PARENTS
    ),
];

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
        style_properties: (if matches!(
            tag,
            "Label"
                | "Button"
                | "TextInput"
                | "TimePicker"
                | "Frame"
                | "MathFormula"
                | "Slider"
                | "ColorPicker"
                | "Splitter"
        ) {
            styles::supported_fields(tag)
        } else {
            COMMON_STYLE
        })
        .iter()
        .map(|value| (*value).to_owned())
        .collect(),
        actions: actions.to_vec(),
        child_policy,
        builtin: true,
    }
}
