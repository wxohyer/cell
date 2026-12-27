//! 声明式节点构建器：把 XML/CSS 节点实例化为 EUI Widget 树。
//!
//! 构建阶段同时登记字符串 id、模型绑定和命令名称，运行时可据此完成
//! ViewModel 与控件之间的同步，而不需要把业务逻辑写进 XML。

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use cell_graphics::SvgIconOptions;
use math::{Color32, CornerRadii, Stroke, Vec2};

use crate::{
    FontFamilyList, Frame, FrameBrush, IconRef, ImageHandle, Margin, NineSliceBrush, SdfBrush,
    SdfGlow, Shadow, Theme, UiSurfacePolicy,
    layout::{
        Canvas, DockPanel, GridPanel, HBox, Panel, SizeBox, Splitter, SplitterCollapseIconMode,
        SplitterOrientation, SplitterPanel, SplitterPanelConfig, SplitterSize, SplitterStyle,
        UniformGridPanel, VBox, WrapBox,
    },
    widgets::{
        ApplicationLayerHost, AutoComplete, AutoCompleteOption, Badge, BadgeRibbon,
        BadgeRibbonStyle, BadgeStatus, BadgeStyle, Breadcrumb, BreadcrumbItem, BreadcrumbStyle,
        Button, ButtonStyle, Checkbox, Collapse, CollapseIconMode, CollapseItem, CollapseSize,
        CollapseTrigger, ContextMenu, Divider, DividerOrientation, Drawer, DrawerPlacement,
        DecoratedWidget, Dropdown, DropdownTrigger, FrameClip, FrameContainer, Icon, Image,
        ImageSource,
        InputNumber, Label, LabelStyle, LayoutParticipation, ListView, ListViewStyle, Menu,
        MenuItem as ContextMenuItem, MenuMode, Message, MessageConfig, MessageKind, Modal,
        ModalStyle, Popconfirm, Popover, ProgressBar, RadioButton, RadioGroup, ScrollView,
        SegmentedControl, Select, SelectOption, Slider, Switch, TabBarVisibility, TabPage, TabView,
        Text, TextInput, Tooltip, TreeView, TreeViewStyle, Typography, TypographyCopyable,
        TypographyDecorations, TypographyEditable, TypographyEllipsis, TypographyTone,
        TypographyVariant, UiActionKind, UiScene, Widget, WidgetId, WidgetRef,
    },
};

#[cfg(feature = "descriptions")]
use crate::widgets::{
    DescriptionItem, DescriptionLayout, DescriptionSize, DescriptionSpan, Descriptions,
    DescriptionsStyle,
};

#[cfg(feature = "retainer")]
use crate::widgets::RetainerPanel;
#[cfg(feature = "floating-window")]
use crate::widgets::Window;
#[cfg(feature = "color-picker")]
use crate::widgets::{
    ColorFormat, ColorPicker, ColorPickerMode, ColorPickerPlacement, ColorPickerSize,
    ColorPickerTrigger, ColorPresetGroup,
};
#[cfg(feature = "date-picker")]
use crate::widgets::{DatePicker, DateValue};
#[cfg(feature = "inspector")]
use crate::widgets::{Inspector, InspectorStyle};
#[cfg(feature = "time-picker")]
use crate::widgets::{TimePicker, TimeValue};

use super::{
    DeclarativeError, PreparedWidgetStyle, ResolvedStyle, SourceElementKey, StyleSheet,
    StyleSource, UiDocument, UiElement, WidgetStyleAdapter,
};
use eui_declarative::{MAX_DOCUMENT_DEPTH, MAX_DOCUMENT_NODES};

mod author_catalog;
mod author_validation;
pub use author_catalog::AuthoringCatalog;
mod authoring_cost;
pub use author_validation::AuthoringParentLayout;
use authoring_cost::ParserAllocation;
pub use authoring_cost::{AuthoringInputShape, AuthoringValidationUpper};
mod bindings;
#[cfg(feature = "border-beam")]
mod border_beam;
mod builtins;
mod decorations;
mod frame_style;
mod layout_slots;
mod progress;
mod slot_style_bindings;
use slot_style_bindings::{PreparedThemeStyles, SlotStyleBinding};

/// 单个已挂载文档的主题准备结果；先准备全部文档，避免非法令牌造成工作台部分换肤。
pub struct PreparedOutputTheme(PreparedThemeStyles);
mod layout_validation;
mod registry;
mod styles;
use bindings::*;
pub use layout_validation::{
    LayoutDiagnostic, LayoutValidationReport, ValidatedLayoutNode, ValidatedSlot,
    validate_layout_document,
};
use registry::*;

/// 真实构建与纯校验共用的 XML 字面文本处理规则。
fn override_widget_attribute(
    style: &mut ResolvedStyle,
    tag: &str,
    name: &str,
    value: &str,
    theme: &Theme,
) -> Result<(), DeclarativeError> {
    if (tag == "Switch" && matches!(name, "checked-text" | "unchecked-text" | "semantics-label"))
        || (matches!(tag, "SegmentedControl" | "RadioGroup" | "Splitter")
            && name == "semantics-label")
        || (tag == "ProgressBar" && name == "info-text")
    {
        style.override_literal_attribute(name, value);
        Ok(())
    } else {
        style.override_attribute(name, value, theme)
    }
}
pub use registry::{
    AuthoringLeaf, DeclarativeImageResource, LayoutChildTopology, LayoutUnit, SlotFieldDescriptor,
    SlotFieldType, SlotParentKind, WidgetAuthoringContract, WidgetBindingAdapter,
    WidgetBuildContext, WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry,
    WidgetLayoutCapability, WidgetLayoutDescriptor,
};

mod output;
mod parsers;
use output::ThemeStyleBinding;
pub use output::{BindingProperty, BuildOutput, CommandMap, UiBinding, UiValue};
use parsers::*;

type FactoryInputs<'e> = (
    std::borrow::Cow<'e, UiElement>,
    ResolvedStyle,
    BTreeMap<String, StyleSource>,
);

type WidgetTransform<'a> =
    dyn FnMut(&UiElement, WidgetRef) -> Result<WidgetRef, DeclarativeError> + 'a;

impl UiDocument {
    /// 复用正常构建的结构、源 key 预算、工厂、样式与绑定校验，不加载或栅格化运行字体。
    /// 测量使用私有作用域内的空字体服务，派生几何会丢弃，不成为作者事实。
    /// 此入口不返回供运行使用的控件树；正常 `build` 继续使用真实字体上下文。
    pub fn validate_authoring(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        crate::widgets::widget::text_measure::with_author_validation_font_context(|| {
            let built = self.build(styles, factories)?;
            built.validate_diagnostics(&self.root.tag)
        })
    }

    /// 按 XML 节点递归构建 Widget 树，并收集 id、绑定和命令元数据。
    pub fn build(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
    ) -> Result<BuildOutput, DeclarativeError> {
        self.build_with_theme(styles, factories, &Theme::default())
    }

    /// 使用指定主题解析 CSS 令牌并构建完整候选树及索引；错误不交付部分 BuildOutput。
    pub fn build_with_theme(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
        theme: &Theme,
    ) -> Result<BuildOutput, DeclarativeError> {
        self.build_with_theme_transform(styles, factories, theme, None)
    }

    /// 在已应用样式的源控件挂入父节点前执行变换。
    /// 源 ID、绑定和样式仍指向内部原控件，父 Slot 绑定返回的外层控件；包装器必须只保留一份原身份。
    /// 源 IR 与 CSS 选择器上下文不变；工厂生成的元素也经过此入口，可按源 key 筛选。
    pub fn build_with_theme_and_widget_transform(
        &self,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
        theme: &Theme,
        transform: &mut dyn FnMut(&UiElement, WidgetRef) -> Result<WidgetRef, DeclarativeError>,
    ) -> Result<BuildOutput, DeclarativeError> {
        self.build_with_theme_transform(styles, factories, theme, Some(transform))
    }

    /// 创建本次独立构建上下文，预留源身份并拒绝根节点 Slot；仅完整成功后移交树与索引。
    /// 自定义工厂与变换回调自身的外部副作用不由此函数回滚。
    fn build_with_theme_transform<'a>(
        &self,
        styles: &'a StyleSheet,
        factories: &'a WidgetFactoryRegistry,
        theme: &'a Theme,
        transform: Option<&'a mut WidgetTransform<'a>>,
    ) -> Result<BuildOutput, DeclarativeError> {
        let mut builder = Builder::new(styles, factories, theme, transform);
        let source_root = builder.source_keys.prepare(&self.root)?;
        let resolved_root = builder.resolve_layout_attributes(&source_root)?;
        if resolved_root
            .attributes
            .keys()
            .any(|name| name.starts_with("slot-"))
        {
            return Err(build_error(&self.root, "document root has no parent Slot"));
        }
        let root = builder.build_element(&source_root)?;
        Ok(BuildOutput {
            root: Some(root),
            ids: builder.ids,
            source_widgets: builder.source_widgets,
            attachment_widgets: builder.attachment_widgets,
            bindings: builder.bindings,
            binding_adapters: builder.binding_adapters,
            style_bindings: builder.style_bindings,
            slot_style_bindings: builder.slot_style_bindings,
            slot_style_diagnostics: RefCell::new(BTreeMap::new()),
            style_diagnostics: builder.style_diagnostics,
            binding_validation: RefCell::new(BTreeMap::new()),
            commands: builder.commands,
            surface_policies: builder.surface_policies,
        })
    }
}

/// 一次文档构建的工作上下文，统一登记身份、绑定、样式与命令。
struct Builder<'a> {
    transform: Option<&'a mut WidgetTransform<'a>>,
    styles: &'a StyleSheet,
    factories: &'a WidgetFactoryRegistry,
    theme: &'a Theme,
    ids: HashMap<String, WidgetId>,
    source_widgets: HashMap<SourceElementKey, WidgetId>,
    attachment_widgets: HashMap<WidgetId, WidgetId>,
    source_keys: SourceKeys,
    bindings: Vec<UiBinding>,
    binding_adapters: HashMap<WidgetId, WidgetBindingAdapter>,
    style_bindings: HashMap<WidgetId, ThemeStyleBinding>,
    slot_style_bindings: HashMap<WidgetId, SlotStyleBinding>,
    style_diagnostics: Vec<String>,
    commands: CommandMap,
    surface_policies: Vec<(WidgetId, UiSurfacePolicy)>,
}

impl WidgetBuildContext for Builder<'_> {
    /// 为自定义组合工厂的子树补齐源身份，再进入与普通文档相同的构建及索引路径。
    fn build_widget(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError> {
        // 组合工厂可以克隆源元素或生成子树；调用嵌套工厂前先保留显式 key 并补齐缺失身份。
        let element = self.source_keys.prepare(element)?;
        self.build_element(&element)
    }
}

/// 构建期间的源身份保留与控件登记，检测重复并补齐缺省 key。
#[derive(Default)]
struct SourceKeys {
    reserved: HashSet<SourceElementKey>,
    next: u64,
}

/// 作者验证的固定Builder/节点payload尺寸。owned String、容器桶、sources/attrs
/// 和回调capture不在此值内；调用者须另外逐项支付。只读sizeof/align，无分配。
pub fn author_validation_builder_allocation() -> (u64, u64) {
    use std::mem::{align_of, size_of};
    let fixed = size_of::<Builder<'static>>()
        + size_of::<BuildOutput>()
        + size_of::<SourceKeys>()
        + size_of::<Theme>();
    let node = size_of::<ThemeStyleBinding>()
        + size_of::<SlotStyleBinding>()
        + size_of::<layout_validation::ValidatedLayoutNode>()
        + size_of::<WidgetDescriptor>()
        + size_of::<WidgetLayoutDescriptor>()
        + size_of::<(String, WidgetId)>()
        + size_of::<(SourceElementKey, WidgetId)>()
        + size_of::<(WidgetId, UiSurfacePolicy)>();
    (
        fixed as u64,
        node as u64
            + align_of::<ThemeStyleBinding>() as u64
            + align_of::<SlotStyleBinding>() as u64,
    )
}

impl SourceKeys {
    /// 从尚未预留的 key 空间分配后备身份；耗尽时返回错误，不复用已预留身份。
    fn allocate(&mut self) -> Result<SourceElementKey, DeclarativeError> {
        loop {
            let key = SourceElementKey::new(self.next);
            if self.reserved.insert(key) {
                return Ok(key);
            }
            self.next = self
                .next
                .checked_add(1)
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "SourceElementKey".into(),
                    message: "source element key space exhausted".into(),
                })?;
        }
    }

    /// 先按节点／深度预算检查重复源 key，再仅在缺少身份时克隆并补齐源树。
    /// 不修改传入作者 IR；结构包装元素即使不实例化 Widget 也预留身份。
    fn prepare<'a>(
        &mut self,
        root: &'a UiElement,
    ) -> Result<std::borrow::Cow<'a, UiElement>, DeclarativeError> {
        let mut seen = HashSet::new();
        let mut pending = vec![(root, 0usize)];
        let mut count = 0usize;
        let mut has_missing = false;
        while let Some((element, depth)) = pending.pop() {
            if count >= MAX_DOCUMENT_NODES || depth > MAX_DOCUMENT_DEPTH {
                return Err(build_error(
                    root,
                    "source element node/depth budget exceeded",
                ));
            }
            count += 1;
            if element.children.len() > MAX_DOCUMENT_NODES - count - pending.len() {
                return Err(build_error(
                    root,
                    "source element node/depth budget exceeded",
                ));
            }
            if let Some(key) = element.source_key {
                if !seen.insert(key) {
                    return Err(DeclarativeError::DuplicateSourceKey(key));
                }
            } else {
                has_missing = true;
            }
            pending.extend(
                element
                    .children
                    .iter()
                    .rev()
                    .map(|child| (child, depth + 1)),
            );
        }
        // 未实例化的结构元素也预留 key。克隆源树可重复预留同一 key；两个不同控件复用 key 则在下方拒绝。
        self.reserved.extend(seen);
        if !has_missing {
            return Ok(std::borrow::Cow::Borrowed(root));
        }
        let mut root = root.clone();
        let mut pending = vec![&mut root];
        while let Some(element) = pending.pop() {
            if element.source_key.is_none() {
                element.source_key = Some(self.allocate()?);
            }
            pending.extend(element.children.iter_mut().rev());
        }
        Ok(std::borrow::Cow::Owned(root))
    }
}

impl<'a> Builder<'a> {
    fn new(
        styles: &'a StyleSheet,
        factories: &'a WidgetFactoryRegistry,
        theme: &'a Theme,
        transform: Option<&'a mut WidgetTransform<'a>>,
    ) -> Self {
        Self {
            transform,
            styles,
            factories,
            theme,
            ids: HashMap::new(),
            source_widgets: HashMap::new(),
            attachment_widgets: HashMap::new(),
            source_keys: SourceKeys::default(),
            bindings: Vec::new(),
            binding_adapters: HashMap::new(),
            style_bindings: HashMap::new(),
            slot_style_bindings: HashMap::new(),
            style_diagnostics: Vec::new(),
            commands: CommandMap::default(),
            surface_policies: Vec::new(),
        }
    }
}

impl Builder<'_> {
    /// 先解析父节点拥有的 Slot 字段，再让子工厂消费自己的属性。
    fn resolve_layout_attributes<'e>(
        &self,
        element: &'e UiElement,
    ) -> Result<std::borrow::Cow<'e, UiElement>, DeclarativeError> {
        let (resolved, _, _) = layout_validation::resolve_layout(
            element,
            self.styles,
            self.theme,
            self.factories.descriptor_ref(&element.tag),
        )?;
        if resolved.attributes == element.attributes
            && resolved.tag == element.tag
            && resolved.source_key == element.source_key
        {
            return Ok(std::borrow::Cow::Borrowed(element));
        }
        // Slot parsers consume only resolved attributes. Never copy a descendant
        // merely because an incoming edge uses a CSS value.
        Ok(std::borrow::Cow::Owned(resolved))
    }

    /// 按 CSS、XML 覆盖、工厂、样式适配、元数据与变换的顺序构建单个源控件。
    /// 绑定仍指向原控件；变换结果必须恰好保留一次原身份，外层只承接父 Slot。
    fn build_element(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError> {
        let registration = self
            .factories
            .local_registration(&element.tag)
            .ok_or_else(|| WidgetFactoryRegistry::unavailable_widget_error(&element.tag))?;
        let registration = registration.as_ref();
        self.build_registered(
            element,
            element.children.len(),
            registration,
            &registration.build,
        )
    }

    fn build_registered(
        &mut self,
        element: &UiElement,
        child_count: usize,
        registration: &FactoryRegistration,
        factory: &RegisteredFactory,
    ) -> Result<WidgetRef, DeclarativeError> {
        let source_key = match element.source_key {
            Some(key) => key,
            None => self.source_keys.allocate()?,
        };
        let children = &element.children;
        let (resolved, style, binding_sources) =
            self.factory_inputs(element, child_count, registration)?;
        let element = resolved.as_ref();
        let mut widget = match factory {
            RegisteredFactory::Builtin(build) => build(self, element, &style)?,
            RegisteredFactory::Branch(build) => build(self, element, children, &style)?,
            RegisteredFactory::Custom(build) => build(self, element, &style)?,
            RegisteredFactory::FixedLeaf(build) => {
                let widget = build(element, &style)?;
                let capability = match widget.layout_support() {
                    crate::LayoutSupport::Slot => WidgetLayoutCapability::Slot,
                };
                if registration.layout.capability != capability
                    || registration.layout.participation != Some(widget.layout_participation())
                {
                    return Err(build_error(
                        element,
                        "leaf layout differs from registered contract",
                    ));
                }
                widget
            }
        };
        let state = if let Some(adapter) = &registration.style
            && !style.sources().is_empty()
        {
            let patch = adapter.prepare(widget.as_ref(), &style, self.theme, None)?;
            patch.apply(widget.as_mut())
        } else {
            None
        };
        self.style_bindings.insert(
            widget.id(),
            ThemeStyleBinding {
                sources: binding_sources,
                adapter: registration.style.clone(),
                tag: element.tag.clone(),
                base_attributes: element.attributes.clone(),
                state,
            },
        );
        self.register_metadata(
            element,
            widget.id(),
            &registration.descriptor,
            registration.binding,
        )?;
        if self
            .source_widgets
            .get(&source_key)
            .is_some_and(|previous| *previous != widget.id())
        {
            return Err(DeclarativeError::DuplicateSourceKey(source_key));
        }
        let original = widget.id();
        self.source_widgets.insert(source_key, original);
        if let Some(node_decorations) =
            decorations::parse_node_decorations(element, &style, self.theme)?
        {
            widget = Box::new(DecoratedWidget::new_boxed(widget, node_decorations));
            self.attachment_widgets.insert(original, widget.id());
        }
        if let Some(transform) = self.transform.as_mut() {
            let transformed = transform(element, widget)?;
            let mut retained = 0;
            fn count(widget: &dyn Widget, original: WidgetId, retained: &mut usize) {
                *retained += usize::from(widget.id() == original);
                widget.visit_all_children(&mut |child| count(child, original, retained));
            }
            count(transformed.as_ref(), original, &mut retained);
            if retained != 1 {
                return Err(build_error(
                    element,
                    "widget transform must retain the original source identity exactly once",
                ));
            }
            self.attachment_widgets.insert(original, transformed.id());
            Ok(transformed)
        } else {
            Ok(widget)
        }
    }

    fn factory_inputs<'e>(
        &mut self,
        element: &'e UiElement,
        child_count: usize,
        registration: &FactoryRegistration,
    ) -> Result<FactoryInputs<'e>, DeclarativeError> {
        // 先解析 CSS，再按标签选择内置构造器或应用注册的自定义工厂。
        let mut style = self.styles.resolve_with_theme(element, self.theme)?;
        reject_surface_style(element, &style)?;
        validate_child_count_value(element, registration.descriptor.child_policy, child_count)?;
        if !matches!(
            element.tag.as_str(),
            "AnchorPanel"
                | "Canvas"
                | "OverlayPanel"
                | "Stack"
                | "HBox"
                | "Row"
                | "VBox"
                | "Column"
                | "GridPanel"
                | "UniformGridPanel"
                | "DockPanel"
                | "WrapBox"
        ) {
            for child in &element.children {
                let resolved = self.resolve_layout_attributes(child)?;
                if resolved
                    .attributes
                    .keys()
                    .any(|name| name.starts_with("slot-"))
                {
                    return Err(build_error(
                        child,
                        format!("parent <{}> does not support Slot attributes", element.tag),
                    ));
                }
            }
        }

        let mut resolved_element = std::borrow::Cow::Borrowed(element);
        for (name, value) in &element.attributes {
            if registration.descriptor.style_properties.contains(name)
                || (registration.descriptor.builtin
                    && styles::supported_fields(&element.tag).contains(&name.as_str()))
                || style.sources().contains_key(name)
            {
                override_widget_attribute(&mut style, &element.tag, name, value, self.theme)?;
                if let Some(resolved) = style.get(name)
                    && resolved != value
                {
                    if matches!(registration.build, RegisteredFactory::Branch(_))
                        && self.transform.is_none()
                        && matches!(resolved_element, std::borrow::Cow::Borrowed(_))
                    {
                        resolved_element = std::borrow::Cow::Owned(UiElement {
                            source_key: element.source_key,
                            tag: element.tag.clone(),
                            attributes: element.attributes.clone(),
                            text: element.text.clone(),
                            children: Vec::new(),
                        });
                    }
                    resolved_element
                        .to_mut()
                        .attributes
                        .insert(name.clone(), resolved.to_owned());
                }
            }
        }
        let element = &resolved_element;
        let mut binding_sources = style.sources().clone();
        binding_sources.retain(|field, _| !field.starts_with("slot-"));
        for (field, source) in style.sources() {
            if field.starts_with("slot-") {
                continue;
            }
            if !matches!(source, StyleSource::ThemeToken(_)) {
                continue;
            }
            let supported = if registration.descriptor.builtin {
                styles::supported_fields(&element.tag).contains(&field.as_str())
            } else {
                registration.descriptor.style_properties.contains(field)
            };
            if !supported || registration.style.is_none() {
                let message = format!(
                    "{} style field '{}' has no dynamic style adapter",
                    element.tag, field
                );
                // 共享 CSS 类可能包含仅适用于其他内置标签的字段；报告诊断，不虚构样式合同。
                if registration.descriptor.builtin && !supported {
                    self.style_diagnostics.push(message);
                    binding_sources.remove(field);
                } else {
                    return Err(build_error(element, message));
                }
            }
        }
        Ok((resolved_element, style, binding_sources))
    }

    /// 为已构建控件登记 XML id、受支持绑定与应用命令；拒绝重复名称和无合同绑定。
    /// 失败时整个候选构建退出，不能继续使用当前 Builder 的部分索引。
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
        let (binding, command, surface) = parse_metadata(element, descriptor, binding_adapter)?;
        if surface == UiSurfacePolicy::Cached {
            self.surface_policies.push((widget, surface));
        }
        if let Some((path, property, adapter)) = binding {
            self.bindings.push(UiBinding {
                widget,
                path: path.to_string(),
                property,
            });
            self.binding_adapters.insert(widget, adapter);
        }
        if let Some(command) = command {
            self.commands.commands.insert(widget, command.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod author_validation_tests {
    use super::*;

    #[test]
    fn author_validation_accepts_text_and_styles_without_runtime_font_geometry() {
        let document = UiDocument::parse(
            r#"<OverlayPanel><Label text="Cold author text 中文" bind="model.title"/></OverlayPanel>"#,
        ).unwrap();
        let source = document.clone();
        let styles = StyleSheet::parse("Label { color: #ff0000; font-size: 18; }").unwrap();
        document
            .validate_authoring(&styles, &WidgetFactoryRegistry::new())
            .unwrap();
        assert_eq!(document, source, "validation must not rewrite author IR");
    }

    #[test]
    fn author_validation_preserves_invalid_style_binding_and_structure_errors() {
        let registry = WidgetFactoryRegistry::new();
        let document = UiDocument::parse(r#"<Label text="Cold"/>"#).unwrap();
        let invalid_style = StyleSheet::parse("Label { color: definitely-invalid; }")
            .and_then(|styles| document.validate_authoring(&styles, &registry));
        assert!(invalid_style.is_err());
        let bad_binding =
            UiDocument::parse(r#"<Label bind="model.value" bind-property="value"/>"#).unwrap();
        assert!(
            bad_binding
                .validate_authoring(&StyleSheet::default(), &registry)
                .is_err()
        );
        let bad_structure = UiDocument::parse(r#"<Label><Panel/></Label>"#).unwrap();
        assert!(
            bad_structure
                .validate_authoring(&StyleSheet::default(), &registry)
                .is_err()
        );
        let bad_type = UiDocument::parse(r#"<Label enabled="not-a-bool"/>"#).unwrap();
        let existing_flag_rule =
            crate::widgets::widget::text_measure::with_author_validation_font_context(|| {
                bad_type.build(&StyleSheet::default(), &registry).is_err()
            });
        assert_eq!(
            bad_type
                .validate_authoring(&StyleSheet::default(), &registry)
                .is_err(),
            existing_flag_rule,
            "author validation must preserve the original generic flag interpretation"
        );
    }

    fn element(children: Vec<UiElement>) -> UiElement {
        UiElement {
            source_key: None,
            tag: "OverlayPanel".into(),
            attributes: BTreeMap::new(),
            children,
            text: String::new(),
        }
    }

    #[test]
    fn author_validation_enforces_node_depth_and_source_identity_budgets() {
        let styles = StyleSheet::default();
        let registry = WidgetFactoryRegistry::new();
        let too_many = UiDocument {
            root: element(vec![element(vec![]); MAX_DOCUMENT_NODES]),
        };
        assert!(
            too_many
                .validate_authoring(&styles, &registry)
                .unwrap_err()
                .to_string()
                .contains("budget")
        );
        let mut root = element(vec![]);
        for _ in 0..=MAX_DOCUMENT_DEPTH {
            root = element(vec![root]);
        }
        assert!(
            UiDocument { root }
                .validate_authoring(&styles, &registry)
                .unwrap_err()
                .to_string()
                .contains("budget")
        );
        let mut child = element(vec![]);
        child.source_key = Some(SourceElementKey::new(7));
        let duplicate = UiDocument {
            root: element(vec![child.clone(), child]),
        };
        assert!(matches!(
            duplicate.validate_authoring(&styles, &registry),
            Err(DeclarativeError::DuplicateSourceKey(_))
        ));
    }
}

#[cfg(test)]
#[path = "builder/source_keys_tests.rs"]
mod source_keys_tests;

#[cfg(test)]
#[path = "builder/container_slot_tests.rs"]
mod container_slot_tests;

#[cfg(test)]
#[path = "builder/retained_projection_tests.rs"]
mod retained_projection_tests;
