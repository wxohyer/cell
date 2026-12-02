//! 声明式节点构建器：把 XML/CSS 节点实例化为 EUI Widget 树。
//!
//! 构建阶段同时登记字符串 id、模型绑定和命令名称，运行时可据此完成
//! ViewModel 与控件之间的同步，而不需要把业务逻辑写进 XML。

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use cell_graphics::{SvgIcon, SvgIconOptions};
use math::{Color32, CornerRadii, Stroke, Vec2};

use crate::{
    FontFamilyList, Frame, FrameBrush, FrameRole, IconRef, IconSize, ImageHandle, Margin,
    NineSlice, NineSliceBrush, SdfBrush, SdfGlow, Shadow, Theme, UiSurfacePolicy,
    layout::{
        Canvas, DockItem, DockPanel, DockSize, GridPanel, HBox, Panel, SizeBox, Splitter,
        SplitterCollapseIconMode, SplitterOrientation, SplitterPanel, SplitterPanelConfig,
        SplitterSize, SplitterStyle, UniformGridPanel, VBox, WrapBox,
    },
    widgets::{
        ApplicationLayerHost, AutoComplete, AutoCompleteOption, Badge, BadgeRibbon,
        BadgeRibbonPlacement, BadgeRibbonStyle, BadgeSize, BadgeStatus, BadgeStyle, Breadcrumb,
        BreadcrumbItem, BreadcrumbStyle, Button, ButtonStyle, ButtonVisual, Checkbox, Collapse,
        CollapseIconMode, CollapseItem, CollapseSize, CollapseTrigger, ContextMenu, Divider,
        DividerOrientation, Drawer, DrawerPlacement, Dropdown, DropdownPlacement, DropdownTrigger,
        FrameClip, FrameContainer, Icon, Image, ImageSource, InputNumber, Label, LabelStyle,
        LayoutParticipation, ListItem, ListView, ListViewStyle, Menu, MenuEntry,
        MenuItem as ContextMenuItem, MenuMode, Message, MessageConfig, MessageKind, Modal,
        ModalStyle, NavigationMenuGroup, NavigationMenuItem, NavigationSubMenu, Popconfirm,
        Popover, ProgressBar, RadioButton, RadioGroup, ScrollView, SegmentedControl, Select,
        SelectOption, Slider, Switch, TabBarVisibility, TabPage, TabView, Text, TextInput, Tooltip,
        TreeNode, TreeView, TreeViewStyle, Typography, TypographyCopyable, TypographyDecorations,
        TypographyEditable, TypographyEllipsis, TypographyTone, TypographyVariant, UiActionKind,
        UiFrame, UiScene, Widget, WidgetId, WidgetRef,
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
use crate::widgets::{
    Inspector, InspectorCategory, InspectorProperty, InspectorStyle, InspectorValue,
};
#[cfg(feature = "time-picker")]
use crate::widgets::{TimePicker, TimeValue};

use super::document::{MAX_DOCUMENT_DEPTH, MAX_DOCUMENT_NODES};
use super::{
    DeclarativeError, PreparedWidgetStyle, ResolvedStyle, SourceElementKey, StyleSheet,
    StyleSource, UiDocument, UiElement, WidgetStyleAdapter,
};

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

/// 绑定目标字段的类型，约束模型值如何投影到控件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingProperty {
    Text,
    Value,
    Checked,
    Selected,
    IconRef,
}

/// 声明式 ViewModel 与控件之间传递的通用值，不携带项目写入权限。
#[derive(Clone, Debug, PartialEq)]
pub enum UiValue {
    Text(String),
    Number(f64),
    Range { start: f64, end: f64 },
    Bool(bool),
}

impl UiValue {
    /// 将模型值转为展示文字；Range 的结果仅作展示，不是范围绑定的序列化协议。
    pub fn display_text(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Number(value) if value.fract().abs() <= f64::EPSILON => format!("{value:.0}"),
            Self::Number(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
            Self::Range { start, end } => format!("[{start}, {end}]"),
        }
    }

    /// 接受 Number 或可解析的 Text；布尔与范围值返回 None，不做隐式数值投影。
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Bool(_) | Self::Range { .. } => None,
        }
    }

    /// 读取 Bool、布尔文本或非零 Number；无法转换的值返回 None。
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Text(value) => value.parse().ok(),
            Self::Number(value) => Some(*value != 0.0),
            Self::Range { .. } => None,
        }
    }
}

/// 单个 Widget 字段与 ViewModel 路径的对应关系。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiBinding {
    pub widget: WidgetId,
    pub path: String,
    pub property: BindingProperty,
}

/// 把控件身份映射为应用命令名称；只查映射，不执行命令。
#[derive(Clone, Debug, Default)]
pub struct CommandMap {
    commands: HashMap<WidgetId, String>,
}

impl CommandMap {
    /// 按运行 WidgetId 查应用命令名称；此映射不执行命令或授权作品写入。
    pub fn command_for(&self, widget: WidgetId) -> Option<&str> {
        self.commands.get(&widget).map(String::as_str)
    }

    /// 返回已登记命令映射的数量。
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// 判断是否未登记任何控件命令。
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// 保留单控件的作者样式来源、适配器与成功应用后的状态。
struct ThemeStyleBinding {
    sources: BTreeMap<String, StyleSource>,
    adapter: Option<WidgetStyleAdapter>,
    tag: String,
    state: Option<Box<dyn std::any::Any>>,
}

/// 缓存最近模型值及其校验错误，避免同值重复校验。
struct BindingValidation {
    value: UiValue,
    error: Option<String>,
}

/// 一个 XML 文档转换成 EUI Widget 树后的结果，附带 id、绑定和命令索引。
pub struct BuildOutput {
    root: Option<WidgetRef>,
    ids: HashMap<String, WidgetId>,
    source_widgets: HashMap<SourceElementKey, WidgetId>,
    attachment_widgets: HashMap<WidgetId, WidgetId>,
    bindings: Vec<UiBinding>,
    binding_adapters: HashMap<WidgetId, WidgetBindingAdapter>,
    style_bindings: HashMap<WidgetId, ThemeStyleBinding>,
    slot_style_bindings: HashMap<WidgetId, SlotStyleBinding>,
    style_diagnostics: Vec<String>,
    binding_validation: RefCell<BTreeMap<WidgetId, BindingValidation>>,
    slot_style_diagnostics: RefCell<BTreeMap<WidgetId, String>>,
    commands: CommandMap,
    surface_policies: Vec<(WidgetId, UiSurfacePolicy)>,
}

impl BuildOutput {
    /// Runtime container paint policies keyed by original widget identity.
    pub fn surface_policies(&self) -> &[(WidgetId, UiSurfacePolicy)] {
        &self.surface_policies
    }

    /// Register this document's opted-in containers in its mounted scene.
    pub fn apply_surface_policies(&self, scene: &mut UiScene) {
        for &(owner, policy) in &self.surface_policies {
            scene.set_surface_policy(self.attachment_widget(owner), policy);
        }
    }

    /// 对已构建候选应用相同的工厂、样式与绑定诊断规则，不重复创建 Widget 树。
    pub fn validate_diagnostics(&self, root_tag: &str) -> Result<(), DeclarativeError> {
        let style = self.style_diagnostics();
        let bindings = self.binding_diagnostics();
        if !style.is_empty() || !bindings.is_empty() {
            return Err(DeclarativeError::Build {
                tag: root_tag.to_owned(),
                message: format!(
                    "UI validation diagnostics: styles={style:?}; bindings={bindings:?}"
                ),
            });
        }
        Ok(())
    }

    /// 只读准备控件与父 Slot 的主题补丁；失败不应用任何补丁，但可能记录 Slot 诊断。
    /// 准备结果须在同一 Scene、相同控件身份与拓扑下同步应用。
    pub fn prepare_theme_update(
        &self,
        scene: &UiScene,
        theme: &Theme,
    ) -> Result<PreparedOutputTheme, DeclarativeError> {
        self.prepare_theme_styles(scene, theme)
            .map(PreparedOutputTheme)
    }

    /// 消费已准备的补丁，原地更新样式及适配状态；不替换控件或重建内容。
    /// 调用方负责在准备和应用之间保持 Scene 身份与拓扑一致，并统一切换场景主题。
    pub fn apply_theme_update(&mut self, scene: &mut UiScene, prepared: PreparedOutputTheme) {
        self.apply_theme_styles(scene, prepared.0);
    }

    /// 通过已注册适配器更新单个样式来源，保留控件身份、声明式所有权、输入状态和主题重绑定。
    /// 作者身份与版本由调用方校验；不支持的字段在修改前拒绝。
    pub fn update_style_field(
        &mut self,
        scene: &mut UiScene,
        widget: WidgetId,
        field: &str,
        source: StyleSource,
    ) -> Result<(), DeclarativeError> {
        let binding = self
            .style_bindings
            .get(&widget)
            .ok_or_else(|| DeclarativeError::Build {
                tag: "style".into(),
                message: "missing style target".into(),
            })?;
        if !styles::supported_fields(&binding.tag).contains(&field) {
            return Err(DeclarativeError::Build {
                tag: binding.tag.clone(),
                message: format!("unsupported style field {field}"),
            });
        }
        let adapter = binding
            .adapter
            .as_ref()
            .ok_or_else(|| DeclarativeError::Build {
                tag: binding.tag.clone(),
                message: "missing style adapter".into(),
            })?;
        let mut sources = binding.sources.clone();
        if source == StyleSource::Inherited {
            sources.remove(field);
        } else {
            sources.insert(field.into(), source);
        }
        let theme = scene.theme();
        let style = ResolvedStyle::from_sources(sources.clone(), &theme)?;
        let patch = scene
            .with_widget(widget, |w| {
                adapter.prepare(w, &style, &theme, binding.state.as_deref())
            })
            .ok_or_else(|| DeclarativeError::Build {
                tag: binding.tag.clone(),
                message: "style widget removed".into(),
            })??;
        let state = scene
            .with_widget_mut_preserving_structure(widget, |w| patch.apply(w))
            .expect("validated live widget without intervening mutation");
        let binding = self
            .style_bindings
            .get_mut(&widget)
            .expect("validated binding");
        binding.sources = sources;
        binding.state = state;
        Ok(())
    }
    /// 已写入但内置控件尚未实现的 CSS 字段诊断；不把它们登记为动态绑定或主题常量。
    pub fn style_diagnostics(&self) -> &[String] {
        &self.style_diagnostics
    }

    /// 无效模型值的诊断，每个绑定控件最多一条；同值不重复校验，有效值清除错误。
    /// 模型路径缺失时，控件与诊断均保持原状态。
    pub fn binding_diagnostics(&self) -> BTreeMap<WidgetId, String> {
        self.binding_validation
            .borrow()
            .iter()
            .filter_map(|(widget, state)| {
                state.error.as_ref().map(|error| (*widget, error.clone()))
            })
            .collect()
    }

    /// 实际挂入父 Slot 的子节点身份；构建变换增加包装器时，作者来源与样式仍指向内部原控件。
    pub fn attachment_widget(&self, source_widget: WidgetId) -> WidgetId {
        self.attachment_widgets
            .get(&source_widget)
            .copied()
            .unwrap_or(source_widget)
    }

    /// 查询控件字段或其实际挂载边上的 Slot 来源；未声明时返回 Inherited。
    pub fn style_source(&self, widget: WidgetId, field: &str) -> StyleSource {
        self.style_bindings
            .get(&widget)
            .and_then(|binding| binding.sources.get(field))
            .or_else(|| {
                self.slot_style_bindings
                    .get(&self.attachment_widget(widget))
                    .and_then(|binding| binding.sources.get(field))
            })
            .cloned()
            .unwrap_or_default()
    }

    /// 解析新主题下的字段来源并只读准备控件、Slot 补丁；已移除目标跳过。
    /// 任何准备错误阻止返回整组补丁，Slot 错误仍保留在诊断表中。
    pub(crate) fn prepare_theme_styles(
        &self,
        scene: &UiScene,
        theme: &Theme,
    ) -> Result<PreparedThemeStyles, DeclarativeError> {
        let mut prepared = Vec::new();
        for (id, binding) in &self.style_bindings {
            if binding.sources.is_empty() && binding.state.is_none() {
                continue;
            }
            let Some(adapter) = binding.adapter.as_ref() else {
                if binding
                    .sources
                    .values()
                    .any(|source| matches!(source, StyleSource::ThemeToken(_)))
                {
                    return Err(DeclarativeError::Build {
                        tag: binding.tag.clone(),
                        message: "dynamic theme tokens require a style adapter".into(),
                    });
                }
                continue;
            };
            let style = ResolvedStyle::from_sources(binding.sources.clone(), theme)?;
            if let Some(patch) = scene.with_widget(*id, |widget| {
                adapter.prepare(widget, &style, theme, binding.state.as_deref())
            }) {
                prepared.push((*id, patch?));
            }
        }
        let slots = self.prepare_slot_styles(scene, theme)?;
        Ok(PreparedThemeStyles {
            widgets: prepared,
            slots,
        })
    }

    /// 向仍存在的控件依次应用补丁并保存适配状态，再应用父 Slot 补丁；不重新运行工厂。
    pub(crate) fn apply_theme_styles(
        &mut self,
        scene: &mut UiScene,
        prepared: PreparedThemeStyles,
    ) {
        for (id, patch) in prepared.widgets {
            if let Some(state) =
                scene.with_widget_mut_preserving_structure(id, |widget| patch.apply(widget))
                && let Some(binding) = self.style_bindings.get_mut(&id)
            {
                binding.state = state;
            }
        }
        self.apply_slot_styles(scene, prepared.slots);
    }

    /// 移交根 Widget 的唯一所有权，保留身份与绑定索引供挂载后使用。
    ///
    /// # Panics
    /// 同一构建结果重复取根时 panic。
    pub fn take_root(&mut self) -> WidgetRef {
        self.root.take().expect("declarative root already taken")
    }

    /// 仅在根节点挂载前配置新模板；根已交给 UiScene 后，通过 Scene 更新。
    pub fn with_unmounted_root_mut<T>(
        &mut self,
        update: impl FnOnce(&mut dyn Widget) -> T,
    ) -> Option<T> {
        self.root.as_deref_mut().map(update)
    }

    /// 按 XML id 查询运行 WidgetId；缺少该名称返回 None，不按源 key 或层级猜测。
    pub fn id(&self, name: &str) -> Option<WidgetId> {
        self.ids.get(name).copied()
    }

    /// 按源元素身份查询已构建控件，不依赖作者名称或 XML id。
    /// 仅被工厂消费而未实例化的结构元素没有条目；`take_root` 后仍可查询索引。
    pub fn source_widget(&self, key: SourceElementKey) -> Option<WidgetId> {
        self.source_widgets.get(&key).copied()
    }

    /// 包含缺少显式 key 的元素在构建时生成的后备身份。
    pub fn source_widgets(&self) -> &HashMap<SourceElementKey, WidgetId> {
        &self.source_widgets
    }

    /// 返回构建时登记的字段与模型路径映射，不执行模型同步。
    pub fn bindings(&self) -> &[UiBinding] {
        &self.bindings
    }

    /// 读取控件到应用命令名称的映射，不执行应用命令。
    pub fn commands(&self) -> &CommandMap {
        &self.commands
    }

    /// 将 ViewModel 当前值写回支持绑定的控件。
    ///
    /// 逐绑定独立校验和投影；缺失路径、已移除目标或无效值跳过，不回滚其他成功字段。
    /// setter 保持程序赋值语义，不生成用户提交或作品命令。
    /// 返回值表示是否有控件内容或外观因此发生变化。
    pub fn apply_bindings(&self, scene: &mut UiScene, values: &BTreeMap<String, UiValue>) -> bool {
        let mut changed = false;
        for binding in &self.bindings {
            let Some(value) = values.get(&binding.path) else {
                continue;
            };
            let Some(adapter) = self.binding_adapters.get(&binding.widget).copied() else {
                continue;
            };
            if let Some(validate) = adapter.validator() {
                let valid = {
                    let mut validation = self.binding_validation.borrow_mut();
                    if let Some(previous) = validation.get(&binding.widget)
                        && previous.value == *value
                    {
                        previous.error.is_none()
                    } else {
                        let error = validate(binding.property, value)
                            .err()
                            .map(|error| format!("binding '{}': {error}", binding.path));
                        let valid = error.is_none();
                        validation.insert(
                            binding.widget,
                            BindingValidation {
                                value: value.clone(),
                                error,
                            },
                        );
                        valid
                    }
                };
                if !valid {
                    continue;
                }
            }
            if let Some(check) = adapter.in_place_change_check() {
                if !scene
                    .with_widget(binding.widget, |widget| {
                        check(widget, binding.property, value)
                    })
                    .unwrap_or(false)
                {
                    continue;
                }
                changed |= scene
                    .with_widget_mut_preserving_structure(binding.widget, |widget| {
                        adapter.apply(widget, binding.property, value)
                    })
                    .unwrap_or(false);
            } else {
                changed |= scene
                    .with_widget_mut(binding.widget, |widget| {
                        adapter.apply(widget, binding.property, value)
                    })
                    .unwrap_or(false);
            }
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
                    crate::LayoutSupport::LegacyIntrinsic => {
                        WidgetLayoutCapability::LegacyIntrinsic
                    }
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
        self.source_widgets.insert(source_key, widget.id());
        if let Some(transform) = self.transform.as_mut() {
            let original = widget.id();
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
    ) -> Result<
        (
            std::borrow::Cow<'e, UiElement>,
            ResolvedStyle,
            BTreeMap<String, StyleSource>,
        ),
        DeclarativeError,
    > {
        // 先解析 CSS，再按标签选择内置构造器或应用注册的自定义工厂。
        let mut style = self.styles.resolve_with_theme(element, self.theme)?;
        validate_child_count_value(element, registration.descriptor.child_policy, child_count)?;
        if !matches!(
            element.tag.as_str(),
            "AnchorPanel"
                | "OverlayPanel"
                | "HBox"
                | "VBox"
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
        if let Some(policy) = element.attribute("render-surface") {
            if descriptor.child_policy == WidgetChildPolicy::None {
                return Err(build_error(element, "render-surface requires a container"));
            }
            match policy {
                "cached" => self
                    .surface_policies
                    .push((widget, UiSurfacePolicy::Cached)),
                "direct" => {}
                _ => {
                    return Err(build_error(
                        element,
                        "render-surface must be direct or cached",
                    ));
                }
            }
        }
        let (binding, command) = parse_metadata(element, descriptor, binding_adapter)?;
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

type ParsedBinding<'a> = (&'a str, BindingProperty, WidgetBindingAdapter);
fn parse_metadata<'a>(
    element: &'a UiElement,
    descriptor: &WidgetDescriptor,
    binding_adapter: Option<WidgetBindingAdapter>,
) -> Result<(Option<ParsedBinding<'a>>, Option<&'a str>), DeclarativeError> {
    let binding = if let Some(path) = element.attribute("bind") {
        let property = match element.attribute("bind-property") {
            Some("text") => BindingProperty::Text,
            Some("value") => BindingProperty::Value,
            Some("checked") => BindingProperty::Checked,
            Some("selected") => BindingProperty::Selected,
            Some("icon-ref") => BindingProperty::IconRef,
            Some(value) => {
                return Err(build_error(
                    element,
                    format!("unknown bind-property '{value}'"),
                ));
            }
            None => descriptor
                .default_binding
                .ok_or_else(|| build_error(element, "bind requires an explicit bind-property"))?,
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
        Some((path, property, adapter))
    } else {
        None
    };
    if element.attribute("on-click").is_some() && element.attribute("on-activate").is_some() {
        return Err(build_error(
            element,
            "use only one of on-click or on-activate",
        ));
    }
    let command = element
        .attribute("on-click")
        .or_else(|| element.attribute("on-activate"));
    Ok((binding, command))
}
/// 在调用工厂前校验描述合同中的子节点数量；KeyedMultiple 的数据行由父工厂继续校验。
fn validate_child_count(
    element: &UiElement,
    policy: WidgetChildPolicy,
) -> Result<(), DeclarativeError> {
    validate_child_count_value(element, policy, element.children.len())
}

fn validate_child_count_value(
    element: &UiElement,
    policy: WidgetChildPolicy,
    count: usize,
) -> Result<(), DeclarativeError> {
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

#[cfg(feature = "inspector")]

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

#[cfg(feature = "inspector")]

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

#[cfg(feature = "inspector")]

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

#[cfg(feature = "inspector")]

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

#[cfg(feature = "inspector")]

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
    // 只有显式声明的普通态视觉才级联到未声明交互态；仅设置尺寸时仍保留主题各状态颜色。
    let normal_visual = has_any_property(element, style, &["background", "color", "border-color"]);
    if normal_visual && property(element, style, "hover-background").is_none() {
        target.hover = ButtonVisual { ..target.normal };
    }
    if normal_visual && property(element, style, "focus-background").is_none() {
        target.focus = target.hover;
    }
    if normal_visual && property(element, style, "pressed-background").is_none() {
        target.pressed = target.hover;
    }
    Ok(())
}

fn only_child(element: &UiElement) -> Result<&UiElement, DeclarativeError> {
    only_child_in(element, &element.children)
}

fn only_child_in<'a>(
    element: &UiElement,
    children: &'a [UiElement],
) -> Result<&'a UiElement, DeclarativeError> {
    if children.len() != 1 {
        return Err(build_error(
            element,
            format!("expected exactly one child, got {}", children.len()),
        ));
    }
    Ok(&children[0])
}

fn build_tree_node(element: &UiElement) -> Result<TreeNode, DeclarativeError> {
    if element.tag != "TreeNode" {
        return Err(build_error(
            element,
            "TreeView children must use <TreeNode>",
        ));
    }
    reject_item_binding(element)?;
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
    if element.attribute("icon").is_some() && element.attribute("icon-ref").is_some() {
        return Err(build_error(element, "use only one of icon and icon-ref"));
    }
    node.icon = match element.attribute("icon-ref") {
        Some(value) => {
            parse_icon_reference(value, element, "icon-ref")?.map(crate::widgets::TreeNodeIcon::Ref)
        }
        None => element
            .attribute("icon")
            .map(|icon| crate::widgets::TreeNodeIcon::glyph(icon.to_owned())),
    };
    node.expanded_icon = element
        .attribute("expanded-icon-ref")
        .map(|value| parse_icon_reference(value, element, "expanded-icon-ref"))
        .transpose()?
        .flatten()
        .map(crate::widgets::TreeNodeIcon::Ref);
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

/// 拒绝将 bind 写在父工厂消费的数据条目上，避免登记不存在的独立 Widget。
fn reject_item_binding(element: &UiElement) -> Result<(), DeclarativeError> {
    if element.attribute("bind").is_some() || element.attribute("bind-property").is_some() {
        return Err(build_error(
            element,
            format!(
                "{} is a keyed item, not a bindable Widget; update it through its host",
                element.tag
            ),
        ));
    }
    Ok(())
}

fn parse_icon_reference(
    value: &str,
    element: &UiElement,
    property: &str,
) -> Result<Option<IconRef>, DeclarativeError> {
    if value.is_empty() {
        return Ok(None);
    }
    IconRef::parse(value)
        .map(Some)
        .map_err(|error| build_error(element, format!("invalid {property}: {error}")))
}

fn parse_icon_size(value: &str, element: &UiElement) -> Result<IconSize, DeclarativeError> {
    match value {
        "sm" => Ok(IconSize::Sm),
        "md" => Ok(IconSize::Md),
        "lg" => Ok(IconSize::Lg),
        "xl" => Ok(IconSize::Xl),
        _ => Err(build_error(
            element,
            format!("icon-size must be sm, md, lg, or xl, got '{value}'"),
        )),
    }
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

// 作者数值不经过布局的 f32 解析器，避免丢失数值精度。
fn number_f64(
    element: &UiElement,
    style: &ResolvedStyle,
    name: &str,
) -> Result<Option<f64>, DeclarativeError> {
    property(element, style, name)
        .map(|value| {
            value
                .trim()
                .trim_end_matches("px")
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| {
                    build_error(
                        element,
                        format!("'{name}' must be a finite number, got '{value}'"),
                    )
                })
        })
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

fn parse_registered_header_icon(
    element: &UiElement,
) -> Result<Option<crate::IconRef>, DeclarativeError> {
    reject_item_binding(element)?;
    let Some(value) = element.attribute("icon-ref") else {
        return Ok(None);
    };
    if ["icon", "icon-path", "svg-path"]
        .iter()
        .any(|key| element.attribute(key).is_some())
    {
        return Err(build_error(
            element,
            "icon-ref cannot be combined with icon, icon-path, or svg-path",
        ));
    }
    parse_icon_reference(value, element, "icon-ref")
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
            item.icon_ref = parse_registered_header_icon(element)?;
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
            submenu.icon_ref = parse_registered_header_icon(element)?;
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

/// 解析有限 f32 数值；非法或非有限输入返回带元素与字段信息的构建错误。
fn parse_number(value: &str, element: &UiElement, name: &str) -> Result<f32, DeclarativeError> {
    let parsed = value
        .trim()
        .trim_end_matches("px")
        .trim()
        .parse::<f32>()
        .map_err(|_| {
            build_error(
                element,
                format!("'{name}' must be a finite number, got '{value}'"),
            )
        })?;
    if !parsed.is_finite() {
        return Err(build_error(
            element,
            format!("'{name}' must be a finite number"),
        ));
    }
    if name == "font-size" && parsed <= 0.0 {
        return Err(build_error(element, "font-size must be greater than zero"));
    }
    if matches!(name, "border-width" | "corner-radius" | "padding") && parsed < 0.0 {
        return Err(build_error(
            element,
            format!("'{name}' must not be negative"),
        ));
    }
    Ok(parsed)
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

/// 解析支持的颜色字面值或 none；失败带回字段上下文，不把未知文本当默认颜色。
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
