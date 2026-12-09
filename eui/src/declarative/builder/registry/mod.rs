use super::*;

mod api;
mod builtin_registrations;
mod layout_descriptors;

#[cfg(test)]
mod allocation_usage_tests {
    use super::*;
    #[test]
    fn allocation_projection_uses_actual_factory_and_rejects_opaque_registration() {
        let mut registry = WidgetFactoryRegistry::new();
        assert!(registry.is_builtin("Label"));
        assert!(registry.registration_allocation_usage().is_some());
        assert!(registry.descriptor_clone_allocation("Label").unwrap() > 0);
        let capture = String::from("owned native registration capture");
        registry
            .register_descriptor(WidgetDescriptor::custom("ReceiptCustom"), move |_, _| {
                Ok(Box::new(crate::Label::new(capture.clone())))
            })
            .unwrap();
        registry
            .registrations
            .get_mut("ReceiptCustom")
            .unwrap()
            .descriptor
            .builtin = true;
        assert!(
            !registry.is_builtin("ReceiptCustom"),
            "descriptor flag cannot turn Custom into a native factory"
        );
        assert!(registry.registration_allocation_usage().is_none());
    }
}

type Factory = dyn Fn(
    &mut dyn WidgetBuildContext,
    &UiElement,
    &ResolvedStyle,
) -> Result<WidgetRef, DeclarativeError>;
pub(super) type BuiltinFactory =
    for<'a> fn(&mut Builder<'a>, &UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError>;

pub(super) type BranchFactory = for<'a> fn(
    &mut Builder<'a>,
    &UiElement,
    &[UiElement],
    &ResolvedStyle,
) -> Result<WidgetRef, DeclarativeError>;
pub(super) type LeafFactory = fn(&UiElement, &ResolvedStyle) -> Result<WidgetRef, DeclarativeError>;
pub(super) type AuthorValidator = fn(&UiElement) -> Result<(), DeclarativeError>;
pub(super) type FieldValidator =
    for<'a> fn(&Builder<'a>, &UiElement, &ResolvedStyle) -> Result<(), DeclarativeError>;
/// 内置与应用自定义工厂的统一调用表示。
#[derive(Clone)]
pub(super) enum RegisteredFactory {
    Builtin(BuiltinFactory),
    /// The factory consumes resolved node fields and borrows the original
    /// child slice separately. Token formatting cannot copy descendants.
    Branch(BranchFactory),
    Custom(Arc<Factory>),
    FixedLeaf(LeafFactory),
}

/// 同一标签的工厂、声明合同、布局、绑定、样式和作者校验登记。
#[derive(Clone)]
pub(super) struct FactoryRegistration {
    pub(super) build: RegisteredFactory,
    pub(super) local_build: Option<RegisteredFactory>,
    pub(super) local_fields: Option<FieldValidator>,
    pub(super) widget_bytes: u64,
    pub(super) parser_allocation: ParserAllocation,
    pub(super) leaf_upper: Option<fn(u64) -> Option<AuthoringValidationUpper>>,
    pub(super) descriptor: WidgetDescriptor,
    pub(super) binding: Option<WidgetBindingAdapter>,
    pub(super) style: Option<WidgetStyleAdapter>,
    pub(super) layout: WidgetLayoutDescriptor,
    pub(super) author_validator: Option<fn(&UiElement) -> Result<(), DeclarativeError>>,
}

/// A code-registered leaf parser has no build context or child tree. Its parsed
/// configuration is a Copy value. Its constructor receives only that value.
/// Implementations supply a bound for parser/constructor-owned allocations
/// (including diagnostics) before either callback runs.
pub trait AuthoringLeaf: Widget + Sized + 'static {
    type Configuration: Copy;
    fn parse(
        attributes: &BTreeMap<String, String>,
        text: &str,
        style: &ResolvedStyle,
    ) -> Result<Self::Configuration, DeclarativeError>;
    fn from_configuration(configuration: Self::Configuration) -> Result<Self, DeclarativeError>;
    fn factory_upper(input_text_bytes: u64) -> Option<AuthoringValidationUpper>;
}

/// Process-local dependency contract from the actual factory registration.
/// `local` covers a shallow node's native parser and separately validated real
/// outgoing edges. `widget_bytes` is its boxed, shallow native payload only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WidgetAuthoringContract {
    pub local: bool,
    /// XML token overrides need a full source view for this factory when it
    /// has children. A caller-installed transform always requires that view.
    pub subtree_on_attribute_override: bool,
    pub layout: WidgetLayoutDescriptor,
    pub child_policy: WidgetChildPolicy,
    pub widget_bytes: u64,
}

/// 声明式控件接受的子节点数量与身份策略。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WidgetChildPolicy {
    None,
    Single,
    OptionalSingle,
    Multiple,
    KeyedMultiple,
}

/// 无需调用工厂即可查询的控件精确排列能力。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetLayoutCapability {
    /// 自定义工厂须显式登记布局合同，否则视为未知。
    #[default]
    Unknown,
    LegacyIntrinsic,
    Slot,
}

/// 父容器向直属子控件提供的 Slot 规则。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SlotParentKind {
    #[default]
    None,
    Anchor,
    Overlay,
    HorizontalLinear,
    VerticalLinear,
    /// 网格单元内的 Overlay Slot，可使用明确尺寸或固有尺寸单元。
    Grid,
    /// 已分配停靠区域内的 Overlay Slot。
    Dock,
    /// 换行布局中的公共 ItemLayout 字段。
    Wrap,
    /// 画布自由定位布局中的位置、尺寸与层级字段。
    Canvas,
    /// 保留给尚未实现类型化 Slot 路径的容器。
    Unsupported,
}

/// XML 子元素与实际控件的拓扑关系；数据行不等于控件工厂。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayoutChildTopology {
    #[default]
    Widgets,
    Data,
    /// Descriptions 的文本或真实内容条目，以及可选 Extra 区域。
    #[cfg(feature = "descriptions")]
    DescriptionRegions,
    /// 每个命名区域仅包含一个控件，例如 TabView/Tab。
    SingleContentRegions(&'static [&'static str]),
    /// ApplicationLayerHost 的 Content 与可选 GlobalOverlays 区域。
    ApplicationRegions,
}

/// 独立的布局描述，保持已有 WidgetDescriptor 构造兼容。
/// 它不声明任意控件属性或绑定的校验规则。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WidgetLayoutDescriptor {
    pub capability: WidgetLayoutCapability,
    pub child_slot: SlotParentKind,
    pub child_topology: LayoutChildTopology,
    /// None 表示自定义工厂尚未声明布局参与合同。
    pub participation: Option<LayoutParticipation>,
}

/// Slot 字段接受的值类别，供属性工具与校验器查询。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotFieldType {
    Length,
    Pixels,
    Insets,
    Alignment,
    AnchorAxis,
    Fraction,
    Weight,
    Integer,
}

/// 布局字段允许的单位；逻辑像素、百分比和无单位值分别校验。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutUnit {
    Unitless,
    LogicalPixels,
    Percent,
}

/// 作者工具与纯校验器共用的 Slot 字段描述。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotFieldDescriptor {
    pub name: &'static str,
    pub value_type: SlotFieldType,
    pub units: &'static [LayoutUnit],
    /// None 表示没有默认值，不表示允许输入字面值 "none"。
    pub default_value: Option<&'static str>,
    pub parents: &'static [SlotParentKind],
    /// 是否支持经所属父 Slot 绑定主题令牌。
    pub bindable: bool,
}

/// 向已注册组合控件提供受限的递归构建入口。
/// 子节点身份、绑定与命令进入和内置控件相同的文档索引。
pub trait WidgetBuildContext {
    /// 通过统一构建上下文递归构建子节点，使其身份、绑定和命令进入所属文档索引。
    fn build_widget(&mut self, element: &UiElement) -> Result<WidgetRef, DeclarativeError>;
}

/// 编辑器、校验器与文档工具查询的统一声明式控件合同。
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
    pub const RENDER_SURFACE_ATTRIBUTE: &'static str = "render-surface";

    /// 创建不带绑定、样式和子节点能力的自定义描述；扩展能力须在注册前显式声明。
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

    /// Containers can isolate their subtree. A leaf that paints a complete
    /// region can explicitly opt in through its registered properties.
    pub fn supports_render_surface(&self) -> bool {
        self.child_policy != WidgetChildPolicy::None
            || self
                .properties
                .iter()
                .any(|field| field == Self::RENDER_SURFACE_ATTRIBUTE)
    }

    pub(super) fn render_surface_policy(
        &self,
        element: &UiElement,
    ) -> Result<UiSurfacePolicy, DeclarativeError> {
        let Some(value) = element.attribute(Self::RENDER_SURFACE_ATTRIBUTE) else {
            return Ok(UiSurfacePolicy::Direct);
        };
        if !self.supports_render_surface() {
            return Err(build_error(
                element,
                "render-surface requires a paint boundary",
            ));
        }
        match value {
            "cached" => Ok(UiSurfacePolicy::Cached),
            "direct" => Ok(UiSurfacePolicy::Direct),
            _ => Err(build_error(
                element,
                "render-surface must be direct or cached",
            )),
        }
    }
}

type BindingChangeCheck = fn(&dyn Widget, BindingProperty, &UiValue) -> bool;
type BindingValidator = fn(BindingProperty, &UiValue) -> Result<(), String>;

/// 与工厂一同注册的类型擦除绑定适配器。
/// 运行层无需维护按具体控件类型分支的链条，自定义控件与内置控件共用双向绑定。
#[derive(Clone, Copy)]
pub struct WidgetBindingAdapter {
    apply: fn(&mut dyn Widget, BindingProperty, &UiValue) -> bool,
    capture: fn(&dyn Widget, BindingProperty, &crate::widgets::UiAction) -> Option<UiValue>,
    in_place_change_check: Option<BindingChangeCheck>,
    validate: Option<BindingValidator>,
}

impl WidgetBindingAdapter {
    /// 保存模型应用与 Action 回收回调；模型投影应保持静默，不能把程序赋值伪装成人机操作。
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

    /// setter 不改变控件 ID 或子树结构的绑定适配器；先只读比较，避免同值更新使场景失效。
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

    /// 返回可选的无结构变化检测器，供同值模型投影跳过无效更新。
    pub(super) fn in_place_change_check(self) -> Option<BindingChangeCheck> {
        self.in_place_change_check
    }

    /// 调用已登记投影回调更新单个控件，返回是否变化；不自行校验模型或执行作品命令。
    pub(super) fn apply(
        self,
        widget: &mut dyn Widget,
        property: BindingProperty,
        value: &UiValue,
    ) -> bool {
        (self.apply)(widget, property, value)
    }

    /// 添加值校验；非法值保持当前控件状态，经 `BuildOutput::binding_diagnostics` 返回错误。
    pub fn with_validator(
        mut self,
        validate: fn(BindingProperty, &UiValue) -> Result<(), String>,
    ) -> Self {
        self.validate = Some(validate);
        self
    }

    /// 读取模型值校验器；未登记时由具体投影回调决定是否接受值。
    pub(super) fn validator(self) -> Option<BindingValidator> {
        self.validate
    }

    /// 从当前控件和 Action 提取支持的模型值；无匹配字段或动作时返回 None。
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
    pub(super) catalog: Option<Arc<AuthoringCatalog>>,
}

/// 已由宿主提供的声明式图片句柄与尺寸，不读取资源文件。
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
            catalog: None,
        };
        registry.register_builtins();
        registry
    }
}
