use super::*;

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

impl WidgetFactoryRegistry {
    /// 创建包含当前构建已启用的 EUI 内置描述的注册表；未编译的可选控件不注册。
    pub fn new() -> Self {
        Self::default()
    }

    /// 按名称登记或替换已准备的图片句柄与尺寸，返回旧配置；不读取或上传图片字节。
    pub fn set_image_resource(
        &mut self,
        name: impl Into<String>,
        resource: DeclarativeImageResource,
    ) -> Option<DeclarativeImageResource> {
        self.images.insert(name.into(), resource)
    }

    /// 读取已登记图片资源的轻量描述；未知名称返回 None。
    pub fn image_resource(&self, name: &str) -> Option<DeclarativeImageResource> {
        self.images
            .get(name)
            .or_else(|| self.catalog.as_ref()?.images.get(name))
            .copied()
    }

    /// Registers one parser shared by full build and author validation.
    /// Replacing its style adapter or pure validator retires the local route.
    pub fn register_authoring_leaf<W: AuthoringLeaf>(
        &mut self,
        mut descriptor: WidgetDescriptor,
        layout: WidgetLayoutDescriptor,
    ) -> Result<(), DeclarativeError> {
        descriptor.builtin = false;
        self.validate_custom_descriptor(&descriptor, false)?;
        if descriptor.child_policy != WidgetChildPolicy::None
            || layout.child_topology != LayoutChildTopology::Widgets
        {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: descriptor.tag,
                message: "authoring leaf must have no children".into(),
            });
        }
        let build = RegisteredFactory::FixedLeaf(|element, style| {
            W::parse(&element.attributes, &element.text, style)
                .and_then(W::from_configuration)
                .map(|widget| Box::new(widget) as WidgetRef)
        });
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                build: build.clone(),
                local_build: Some(build),
                local_fields: None,
                widget_bytes: std::mem::size_of::<W>() as u64,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: Some(W::factory_upper),
                descriptor,
                layout,
                style: None,
                binding: None,
                author_validator: Some(|element| {
                    W::parse(
                        &element.attributes,
                        &element.text,
                        &ResolvedStyle::default(),
                    )
                    .map(|_| ())
                }),
            },
        );
        Ok(())
    }

    /// Extra factory-owned bytes supplied by a constrained extension, excluding
    /// its box and generic style/binding/metadata costs. Other callbacks confer
    /// no bound through this route.
    pub fn authoring_leaf_allocation_upper(&self, tag: &str, input_text_bytes: u64) -> Option<u64> {
        Some((self.factory_cost(tag)?.leaf?)(input_text_bytes)?.staged_bytes)
    }

    /// 注册无绑定的自定义叶子工厂；重复标签或空标签在插入前拒绝。
    /// 容器和绑定控件须使用带相应描述及适配器的注册入口。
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

    /// 同时注册自定义工厂及供编辑器、校验器查询的合同。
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
                local_build: None,
                local_fields: None,
                widget_bytes: 0,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: None,
                descriptor,
                binding: None,
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// 注册自定义控件及完整双向绑定适配器。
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
                local_build: None,
                local_fields: None,
                widget_bytes: 0,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: None,
                descriptor,
                binding: Some(binding),
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// 注册可递归构建子节点的自定义容器。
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

    /// 注册同时支持递归子节点和双向绑定的自定义容器。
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

    /// 先校验描述与绑定合同，再一次插入组合工厂注册项；重复或无效合同不覆盖旧项。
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
                local_build: None,
                local_fields: None,
                widget_bytes: 0,
                parser_allocation: ParserAllocation::Opaque,
                leaf_upper: None,
                descriptor,
                binding,
                layout: WidgetLayoutDescriptor::default(),
                author_validator: None,
            },
        );
        Ok(())
    }

    /// 登记原地样式准备策略，主题更新不重复调用工厂。
    pub fn register_style_adapter(
        &mut self,
        tag: &str,
        adapter: WidgetStyleAdapter,
    ) -> Result<(), DeclarativeError> {
        let registration = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| Self::unavailable_widget_error(tag))?;
        registration.style = Some(adapter);
        // The new callback can inspect arbitrary widget state.
        registration.local_build = None;
        registration.local_fields = None;
        registration.leaf_upper = None;
        Ok(())
    }

    /// 查询标签是否由内置或自定义工厂注册。
    pub fn contains(&self, tag: &str) -> bool {
        self.descriptor_ref(tag).is_some()
    }

    /// 查询可选内置标签所需的功能，不论本次构建是否已经启用。
    /// 消费方可据此核对自己的能力开关；此查询不登记工厂或自动开启功能。
    pub fn optional_feature(tag: &str) -> Option<&'static str> {
        Self::optional_feature_state(tag).map(|(feature, _)| feature)
    }

    /// 查询因 EUI 编译功能关闭而不可用的内置标签；自定义注册仍由本实例决定。
    pub fn unavailable_feature(tag: &str) -> Option<&'static str> {
        Self::optional_feature_state(tag)
            .and_then(|(feature, enabled)| (!enabled).then_some(feature))
    }

    /// 集中维护标签、功能和本次编译状态，别名与调用方共享同一张映射。
    fn optional_feature_state(tag: &str) -> Option<(&'static str, bool)> {
        match tag {
            "BorderBeam" => Some(("border-beam", cfg!(feature = "border-beam"))),
            "Descriptions" => Some(("descriptions", cfg!(feature = "descriptions"))),
            "ColorPicker" => Some(("color-picker", cfg!(feature = "color-picker"))),
            "DatePicker" => Some(("date-picker", cfg!(feature = "date-picker"))),
            "TimePicker" => Some(("time-picker", cfg!(feature = "time-picker"))),
            "MathFormula" => Some(("math-formula", cfg!(feature = "math-formula"))),
            "Inspector" | "DetailsPanel" => Some(("inspector", cfg!(feature = "inspector"))),
            "Window" => Some(("floating-window", cfg!(feature = "floating-window"))),
            "Retainer" | "RetainerPanel" => Some(("retainer", cfg!(feature = "retainer"))),
            _ => None,
        }
    }

    /// 真实构建、作者验证和布局诊断共用的缺失控件错误。
    pub(super) fn unavailable_widget_error(tag: &str) -> DeclarativeError {
        Self::unavailable_feature(tag).map_or_else(
            || DeclarativeError::UnknownWidget(tag.to_owned()),
            |feature| DeclarativeError::Build {
                tag: tag.to_owned(),
                message: format!("widget is not compiled; enable the eui/{feature} Cargo feature"),
            },
        )
    }

    /// 为自定义作者控件登记进程内纯属性校验，不构建控件或加载资源。
    /// 合同由代码注册，作者文档不能自行启用该校验资格。
    pub fn register_author_validator(
        &mut self,
        tag: &str,
        validate: fn(&UiElement) -> Result<(), DeclarativeError>,
    ) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| Self::unavailable_widget_error(tag))?;
        if entry.descriptor.builtin {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: tag.to_owned(),
                message: "built-in author contracts cannot be replaced".into(),
            });
        }
        entry.author_validator = Some(validate);
        entry.local_build = None;
        entry.local_fields = None;
        entry.leaf_upper = None;
        Ok(())
    }

    /// 判断标签是否有内置或显式注册的纯作者合同；可运行工厂本身不授予此资格。
    pub fn supports_authoring(&self, tag: &str) -> bool {
        self.descriptor_ref(tag)
            .is_some_and(|d| d.builtin || self.author_validator(tag).is_some())
    }

    /// The same literal rendering hint used by XML and full widget builds.
    pub fn render_surface_policy(
        &self,
        element: &UiElement,
    ) -> Result<UiSurfacePolicy, DeclarativeError> {
        self.descriptor_ref(&element.tag)
            .ok_or_else(|| Self::unavailable_widget_error(&element.tag))?
            .render_surface_policy(element)
    }

    fn author_validator(&self, tag: &str) -> Option<AuthorValidator> {
        self.registrations
            .get(tag)
            .and_then(|e| e.author_validator)
            .or_else(|| self.catalog_entry(tag)?.author_validator)
    }

    pub(super) fn default_author_style_check(tag: &str) -> bool {
        matches!(tag, "ContextMenu" | "ProgressBar" | "BorderBeam")
    }

    pub(super) fn clones_author_style(tag: &str) -> bool {
        if cfg!(feature = "descriptions") && tag == "Descriptions" {
            return false;
        }
        matches!(
            tag,
            "ContextMenu"
                | "TextInput"
                | "TimePicker"
                | "Switch"
                | "SegmentedControl"
                | "Splitter"
                | "ProgressBar"
                | "BorderBeam"
                | "Descriptions"
        )
    }

    /// 执行自定义纯属性校验；内置控件沿用 EUI 校验器。
    pub fn validate_author_properties(&self, element: &UiElement) -> Result<(), DeclarativeError> {
        let descriptor = self
            .descriptor_ref(&element.tag)
            .ok_or_else(|| Self::unavailable_widget_error(&element.tag))?;
        descriptor.render_surface_policy(element)?;
        if let Some(validate) = self.author_validator(&element.tag) {
            return validate(element);
        }
        if descriptor.builtin {
            if element.tag == "ContextMenu" {
                builtins::validate_context_menu_properties(element)?;
            }

            #[cfg(feature = "descriptions")]
            if element.tag == "Descriptions" {
                builtins::descriptions_parameters(element, &ResolvedStyle::default())?;
            }
            if element.tag == "TextInput" {
                builtins::validate_text_input_properties(element)?;
                styles::text_input_size(element, &ResolvedStyle::default())?;
                styles::text_input_variant(element, &ResolvedStyle::default())?;
            }
            #[cfg(feature = "time-picker")]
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
            if Self::default_author_style_check(&element.tag) {
                self.validate_author_style(element, &ResolvedStyle::default())?;
            }
            return Ok(());
        }
        Err(DeclarativeError::InvalidWidgetDescriptor {
            tag: element.tag.clone(),
            message: "custom widget has no pure author property contract".into(),
        })
    }

    /// 通过内置控件的纯作者合同校验有效样式值，复用运行解析器，不构建控件或加载字体。
    pub fn validate_author_style(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<(), DeclarativeError> {
        reject_surface_style(element, style)?;
        if !self.contains(&element.tag) && Self::unavailable_feature(&element.tag).is_some() {
            return Err(Self::unavailable_widget_error(&element.tag));
        }
        #[cfg(feature = "descriptions")]
        if element.tag == "Descriptions" {
            builtins::descriptions_parameters(element, style)?;
            let mut target = DescriptionsStyle::from_theme(&Theme::default());
            return styles::apply_descriptions_style(element, style, &mut target);
        }
        if Self::clones_author_style(&element.tag) {
            // 与构建器保持相同的 XML 覆盖 CSS 优先级和令牌解析规则。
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
            if element.tag == "ContextMenu" {
                let mut target = crate::ContextMenuStyle::from_theme(&theme);
                styles::apply_context_menu_style(&element, &resolved, &mut target)?;
            } else if element.tag == "BorderBeam" {
                #[cfg(feature = "border-beam")]
                border_beam::validate(&element, &resolved)?;
            } else if element.tag == "ProgressBar" {
                progress::validate(&element, &resolved)?;
            } else if element.tag == "Splitter" {
                styles::validate_splitter_style(&element, &resolved)?;
            } else if element.tag == "SegmentedControl" {
                styles::validate_segmented_style(&element, &resolved)?;
            } else if element.tag == "Switch" {
                styles::validate_switch_style(&element, &resolved)?;
            } else if element.tag == "TimePicker" {
                #[cfg(feature = "time-picker")]
                styles::validate_time_picker_style(&element, &resolved)?;
            } else {
                styles::validate_text_input_style(&element, &resolved)?;
            }
        }
        Ok(())
    }

    /// 查询指定已注册标签的完整声明式合同。
    pub fn descriptor(&self, tag: &str) -> Option<WidgetDescriptor> {
        self.descriptor_ref(tag).cloned()
    }

    pub fn descriptor_ref(&self, tag: &str) -> Option<&WidgetDescriptor> {
        self.registrations
            .get(tag)
            .map(|entry| &entry.descriptor)
            .or_else(|| self.catalog_entry(tag).map(|e| &e.descriptor))
    }

    pub fn authoring_contract(&self, tag: &str) -> Option<WidgetAuthoringContract> {
        self.registrations
            .get(tag)
            .map(FactoryRegistration::contract)
            .or_else(|| self.catalog_entry(tag).map(|e| e.contract))
    }

    /// 借用当前注册项检查原生工厂身份，不克隆描述、不构建控件或分配查询结果。
    /// wire节点的Builtin分类不替代此判断，自定义组合工厂仍返回false。
    pub fn is_builtin(&self, tag: &str) -> bool {
        if let Some(entry) = self.catalog_entry(tag) {
            return entry.descriptor.builtin && entry.full_code_is_builtin();
        }
        self.registrations.get(tag).is_some_and(|entry| {
            entry.descriptor.builtin
                && matches!(
                    &entry.build,
                    RegisteredFactory::Builtin(_) | RegisteredFactory::Branch(_)
                )
        })
    }

    /// 借用当前描述的clone分配投影；不创建描述副本或调用工厂。
    pub fn descriptor_clone_allocation(&self, tag: &str) -> Option<u64> {
        use std::mem::size_of;
        fn text(value: &str) -> Option<u64> {
            if value.is_empty() {
                Some(0)
            } else {
                (value.len() as u64).checked_add(32)
            }
        }
        fn vector<T>(len: usize) -> Option<u64> {
            if len == 0 {
                Some(0)
            } else {
                (len as u64)
                    .checked_mul(size_of::<T>() as u64)?
                    .checked_add(32)
            }
        }
        let d = self.descriptor_ref(tag)?;
        let mut bytes = text(&d.tag)?;
        bytes = bytes
            .checked_add(vector::<BindingProperty>(d.binding_properties.len())?)?
            .checked_add(vector::<String>(d.properties.len())?)?
            .checked_add(vector::<String>(d.style_properties.len())?)?
            .checked_add(vector::<UiActionKind>(d.actions.len())?)?;
        for value in d.properties.iter().chain(&d.style_properties) {
            bytes = bytes.checked_add(text(value)?)?;
        }
        Some(bytes)
    }

    /// 新建代码注册表的受控构造分配投影，不调用工厂或回调、不克隆描述。
    /// 包含HashMap/Vec增长及当前String/Arc存储；调用者须是未删除/替换入参的
    /// 代码内注册配方，不推断任意Native调用方在登记前已丢弃的临时对象。
    /// 未知捕获或图片表不授予新的费用证明。
    pub fn registration_allocation_usage(&self) -> Option<(u64, u64)> {
        use std::mem::size_of;
        const _: () = assert!(!std::mem::needs_drop::<UiActionKind>());
        const _: () = assert!(!std::mem::needs_drop::<BindingProperty>());
        fn text(value: &String) -> Option<u64> {
            if value.capacity() == 0 {
                Some(0)
            } else {
                (value.capacity() as u64).checked_add(32)
            }
        }
        fn vector<T>(capacity: usize) -> Option<u64> {
            if capacity == 0 {
                return Some(0);
            }
            // 构造的所有2倍growth累计容量<2*final，逐次allocation头单列。
            let grows = u64::from(usize::BITS - capacity.leading_zeros()) + 1;
            (capacity as u64)
                .checked_mul(2)?
                .checked_mul(size_of::<T>() as u64)?
                .checked_add(grows.checked_mul(32)?)?
                .checked_add(size_of::<Vec<T>>() as u64)
        }
        if !self.images.is_empty() || self.images.capacity() != 0 {
            return None;
        }
        let mut bytes = size_of::<Self>() as u64;
        let capacity = self.registrations.capacity();
        if capacity > 0 {
            // hashbrown有效capacity为raw buckets的7/8；小表分别3/7。
            let buckets = capacity.checked_add(1)?.checked_next_power_of_two()? as u64;
            let grows = u64::from(usize::BITS - (buckets as usize).leading_zeros()) + 1;
            let bucket = size_of::<(String, FactoryRegistration)>() as u64 + 1;
            bytes = bytes
                .checked_add(buckets.checked_mul(2)?.checked_mul(bucket)?)?
                .checked_add(grows.checked_mul(
                    16 + 32 + std::mem::align_of::<(String, FactoryRegistration)>() as u64,
                )?)?;
        }
        for (key, registration) in &self.registrations {
            let WidgetDescriptor {
                tag,
                default_binding: _,
                binding_properties,
                properties,
                style_properties,
                actions,
                child_policy: _,
                builtin: _,
            } = &registration.descriptor;
            bytes = bytes
                .checked_add(text(key)?)?
                .checked_add(text(tag)?)?
                .checked_add(vector::<BindingProperty>(binding_properties.capacity())?)?
                .checked_add(vector::<String>(properties.capacity())?)?
                .checked_add(vector::<String>(style_properties.capacity())?)?
                .checked_add(vector::<UiActionKind>(actions.capacity())?)?;
            for value in properties.iter().chain(style_properties) {
                bytes = bytes.checked_add(text(value)?)?;
            }
            if let RegisteredFactory::Custom(factory) = &registration.build {
                if std::mem::size_of_val(factory.as_ref()) != 0
                    || std::mem::align_of_val(factory.as_ref()) > std::mem::align_of::<usize>()
                {
                    return None;
                }
                bytes = bytes.checked_add(2 * size_of::<usize>() as u64 + 32)?;
            }
            if let Some(style) = &registration.style {
                bytes = bytes.checked_add(style.registration_allocation()?)?;
            }
        }
        Some((bytes.checked_mul(4)?, bytes))
    }

    /// 无需构建控件即可查询其原地更新支持的样式字段。
    /// 内置控件与校验器共用允许列表，自定义工厂提供自己的描述合同。
    pub fn supported_style_fields(&self, tag: &str) -> Option<Vec<String>> {
        Some(
            self.supported_style_field_names(tag)?
                .map(str::to_owned)
                .collect(),
        )
    }
    /// Borrow the same resolved style allowlist when discovery only needs
    /// to visit or measure the field names.
    pub fn supported_style_field_names(&self, tag: &str) -> Option<impl Iterator<Item = &str>> {
        let d = self.descriptor_ref(tag)?;
        let (builtin, registered) = if d.builtin {
            (styles::supported_fields(tag), &[][..])
        } else {
            (&[][..], d.style_properties.as_slice())
        };
        Some(
            builtin
                .iter()
                .copied()
                .chain(registered.iter().map(String::as_str)),
        )
    }

    /// 按稳定标签顺序返回全部注册描述。
    pub fn descriptors(&self) -> Vec<WidgetDescriptor> {
        let mut descriptors = self.iter_descriptors().cloned().collect::<Vec<_>>();
        descriptors.sort_by(|left, right| left.tag.cmp(&right.tag));
        descriptors
    }

    /// 不实例化控件，直接查询已注册布局合同。
    pub fn layout_descriptor(&self, tag: &str) -> Option<&WidgetLayoutDescriptor> {
        self.registrations
            .get(tag)
            .map(|entry| &entry.layout)
            .or_else(|| self.catalog_entry(tag).map(|e| &e.layout))
    }

    /// 登记自定义工厂必须遵守的布局合同；内置合同与实现同步维护，此入口不允许修改。
    pub fn register_layout_descriptor(
        &mut self,
        tag: &str,
        descriptor: WidgetLayoutDescriptor,
    ) -> Result<(), DeclarativeError> {
        let entry = self
            .registrations
            .get_mut(tag)
            .ok_or_else(|| Self::unavailable_widget_error(tag))?;
        if entry.descriptor.builtin {
            return Err(DeclarativeError::InvalidWidgetDescriptor {
                tag: tag.to_owned(),
                message: "built-in layout contracts cannot be replaced".into(),
            });
        }
        entry.layout = descriptor;
        entry.local_build = None;
        entry.local_fields = None;
        entry.leaf_upper = None;
        Ok(())
    }

    /// 按稳定顺序返回该父容器的子节点可用字段。
    pub fn slot_fields(&self, parent_tag: &str) -> Vec<&'static SlotFieldDescriptor> {
        let Some(parent) = self.layout_descriptor(parent_tag) else {
            return Vec::new();
        };
        SLOT_FIELDS
            .iter()
            .filter(|field| field.parents.contains(&parent.child_slot))
            .collect()
    }

    /// Iterates borrowed descriptors without imposing UI palette order.
    pub fn iter_descriptors(&self) -> impl Iterator<Item = &WidgetDescriptor> {
        self.registrations
            .values()
            .map(|registration| &registration.descriptor)
            .chain(
                self.catalog
                    .iter()
                    .flat_map(|c| c.entries.values().map(|e| &e.descriptor)),
            )
    }

    /// 只读检查非空唯一标签、默认绑定成员关系及适配器一致性；不调用工厂。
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

    /// 把内置工厂、描述、绑定、样式和布局合同登记为同一项，保持查询与构建入口一致。
    fn add_builtin(
        &mut self,
        descriptor: WidgetDescriptor,
        binding: Option<WidgetBindingAdapter>,
        build: RegisteredFactory,
        widget_bytes: u64,
        parser_allocation: ParserAllocation,
    ) {
        let layout = builtin_layout_descriptor(&descriptor);
        // These constructors parse their own fields before attaching the children.
        // Edge parsing is independently checked with the actual projected child.
        let local_build: Option<RegisteredFactory> =
            match (descriptor.child_policy, layout.child_slot) {
                (WidgetChildPolicy::None, _)
                | (
                    _,
                    SlotParentKind::Anchor
                    | SlotParentKind::Overlay
                    | SlotParentKind::HorizontalLinear
                    | SlotParentKind::VerticalLinear
                    | SlotParentKind::Grid
                    | SlotParentKind::Wrap
                    | SlotParentKind::Dock,
                ) => Some(build.clone()),
                _ if descriptor.tag == "Visibility" => {
                    Some(RegisteredFactory::Builtin(|builder, element, _| {
                        Ok(Box::new(builder.visibility_fields(element)?))
                    }))
                }
                _ if descriptor.tag == "ScrollView" => {
                    Some(RegisteredFactory::Builtin(|builder, element, style| {
                        Ok(Box::new(builder.scroll_fields(element, style)?))
                    }))
                }
                _ if matches!(descriptor.tag.as_str(), "SizeBox" | "Canvas") => Some(build.clone()),
                _ => None,
            };
        self.registrations.insert(
            descriptor.tag.clone(),
            FactoryRegistration {
                style: styles::adapter(&descriptor.tag),
                layout,
                local_build,
                local_fields: match descriptor.tag.as_str() {
                    "Frame" | "FrameContainer" => Some(|builder, element, style| {
                        let _mount = builder.frame_fields(element, style)?;
                        if element.tag == "Frame" && !style.sources().is_empty() {
                            frame_style::initial_style_fields(style)?;
                        }
                        Ok(())
                    }),
                    #[cfg(feature = "border-beam")]
                    "BorderBeam" => Some(|_, element, style| {
                        border_beam::validate(element, style)?;
                        if !style.sources().is_empty() {
                            border_beam::style_fields(style)?;
                        }
                        Ok(())
                    }),
                    _ => None,
                },
                widget_bytes,
                parser_allocation,
                leaf_upper: None,
                author_validator: None,
                build,
                descriptor,
                binding,
            },
        );
    }

    /// 一次登记内置 Widget 标签及兼容别名；数据条目和内容包装器由各父工厂专用解析。
    fn register_builtins(&mut self) {
        use BindingProperty::{Checked, Selected, Text, Value};
        #[cfg(feature = "floating-window")]
        use UiActionKind::Moved;
        #[cfg(feature = "date-picker")]
        use UiActionKind::ViewChanged;
        use UiActionKind::{
            Activated, Cancelled, Cleared, Closed, Collapsed, Completed, Confirmed,
            ContextRequested, Decremented, Dismissed, EditCancelled, EditConfirmed, EditStarted,
            Expanded, Highlighted, Incremented, Opened, Pressed, Released, Resized,
            SelectionChanged, Submitted, ValueChanged,
        };
        use WidgetChildPolicy::{
            KeyedMultiple, Multiple, None as NoChildren, OptionalSingle, Single,
        };

        fn native_size<W: Widget>(
            _: for<'a> fn(
                &mut Builder<'a>,
                &UiElement,
                &[UiElement],
                &ResolvedStyle,
            ) -> Result<W, DeclarativeError>,
        ) -> u64 {
            std::mem::size_of::<W>() as u64
        }

        macro_rules! builtin {
            ($tag:literal, $binding:expr, $adapter:expr, $method:ident, $properties:expr, $actions:expr, $children:expr $(, $allocation:ident)?) => {
                self.add_builtin(
                    builtin_descriptor($tag, $binding, $properties, $actions, $children),
                    $adapter,
                    RegisteredFactory::Builtin(|builder, element, style| Ok(Box::new(builder.$method(element, style)?))),
                    native_size(|builder, element, _, style| builder.$method(element, style)),
                    builtin!(@allocation $($allocation)?),
                );
            };
            (@allocation) => {ParserAllocation::Opaque};
            (@allocation $kind:ident) => {ParserAllocation::$kind};
        }
        macro_rules! branch {
            ($tag:literal, $binding:expr, $adapter:expr, $method:ident, $properties:expr, $actions:expr, $children:expr $(, $allocation:ident)?) => {
                self.add_builtin(
                    builtin_descriptor($tag, $binding, $properties, $actions, $children),
                    $adapter,
                    RegisteredFactory::Branch(|builder, element, children, style| Ok(Box::new(builder.$method(element, children, style)?))),
                    native_size(|builder, element, children, style| builder.$method(element, children, style)),
                    builtin!(@allocation $($allocation)?),
                );
            };
        }

        let flow_properties = &["padding", "spacing", "row", "column", "size"];
        let single_child_properties = &["width", "height", "padding", "count", "status", "text"];
        #[cfg(feature = "border-beam")]
        branch!(
            "BorderBeam",
            None,
            None,
            build_border_beam,
            border_beam::FIELDS,
            &[],
            Single,
            Beam
        );
        #[cfg(feature = "date-picker")]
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

        branch!(
            "ApplicationLayerHost",
            None,
            None,
            build_application_layer_host,
            &[],
            &[],
            Multiple
        );

        branch!(
            "Visibility",
            None,
            None,
            build_visibility,
            &["state"],
            &[],
            Single,
            LayoutFields
        );
        branch!(
            "AnchorPanel",
            None,
            None,
            build_anchor_panel,
            &["padding"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "OverlayPanel",
            None,
            None,
            build_overlay_panel,
            &["padding"],
            &[],
            Multiple,
            LayoutFields
        );

        branch!(
            "Panel",
            None,
            None,
            build_panel,
            flow_properties,
            &[],
            Multiple
        );
        branch!(
            "DockPanel",
            None,
            None,
            build_dock,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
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
        branch!(
            "VBox",
            None,
            None,
            build_vbox,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "HBox",
            None,
            None,
            build_hbox,
            flow_properties,
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "WrapBox",
            None,
            None,
            build_wrap_box,
            &["padding", "spacing", "gap"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
            "GridPanel",
            None,
            None,
            build_grid,
            &["padding", "spacing", "gap", "cell-size", "row", "column"],
            &[],
            Multiple,
            LayoutFields
        );
        branch!(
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
            Multiple,
            LayoutFields
        );
        branch!(
            "SizeBox",
            None,
            None,
            build_size_box,
            single_child_properties,
            &[],
            OptionalSingle,
            LayoutFields
        );
        branch!(
            "Frame",
            None,
            None,
            build_frame,
            single_child_properties,
            &[],
            Single,
            LayoutFields
        );
        branch!(
            "FrameContainer",
            None,
            None,
            build_frame,
            single_child_properties,
            &[],
            Single,
            LayoutFields
        );
        #[cfg(feature = "retainer")]
        for tag in ["Retainer", "RetainerPanel"] {
            self.add_builtin(
                builtin_descriptor(tag, None, single_child_properties, &[], Single),
                None,
                RegisteredFactory::Builtin(|builder, element, _| {
                    Ok(Box::new(builder.build_retainer(element)?))
                }),
                native_size(|builder, element, _, _| builder.build_retainer(element)),
                ParserAllocation::Opaque,
            );
        }
        branch!(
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
            Single,
            LayoutFields
        );
        branch!(
            "Canvas",
            None,
            None,
            build_canvas,
            single_child_properties,
            &[],
            OptionalSingle,
            LayoutFields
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
            NoChildren,
            TextFields
        );
        builtin!(
            "Checkbox",
            Some(Checked),
            Some(checkbox_binding()),
            build_checkbox,
            &["text", "checked", "indeterminate", "disabled", "bind"],
            &[ValueChanged],
            NoChildren,
            TextFields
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
            "RadioGroup",
            Some(Text),
            Some(radio_group_binding()),
            build_radio_group,
            &[
                "value",
                "bind",
                "disabled",
                "orientation",
                "option-type",
                "button-style",
                "size",
                "block",
                "semantics-label"
            ],
            &[SelectionChanged],
            KeyedMultiple
        );
        #[cfg(feature = "descriptions")]
        builtin!(
            "Descriptions",
            None,
            None,
            build_descriptions,
            &[
                "title",
                "column",
                "responsive-columns",
                "layout",
                "bordered",
                "colon",
                "size",
                "disabled"
            ],
            &[],
            KeyedMultiple
        );
        builtin!(
            "Tooltip",
            None,
            None,
            build_tooltip,
            &[
                "title",
                "content",
                "placement",
                "trigger",
                "enter-delay",
                "leave-delay",
                "arrow",
                "arrow-point-at-center",
                "auto-adjust-overflow",
                "open",
                "disabled"
            ],
            &[Opened, Closed],
            Single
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
            NoChildren,
            NumberFormat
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
        #[cfg(feature = "math-formula")]
        builtin!(
            "MathFormula",
            Some(Text),
            Some(math_formula_binding()),
            build_math_formula,
            &["text", "math-style", "semantics-label", "bind"],
            &[],
            NoChildren,
            Formula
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
            RegisteredFactory::Builtin(|builder, element, style| {
                Ok(Box::new(builder.build_typography(element, style)?))
            }),
            native_size(|builder, element, _, style| builder.build_typography(element, style)),
            ParserAllocation::TextFields,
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
            &[
                "value",
                "min",
                "max",
                "bind",
                "type",
                "status",
                "size",
                "show-info",
                "info-text",
                "success-percent",
                "success-color",
                "stroke-color",
                "stroke-colors",
                "stroke-gradient",
                "stroke-width",
                "stroke-linecap",
                "info-placement",
                "info-align",
                "steps",
                "step-gap",
                "gap-degree",
                "gap-placement",
                "gap-position",
                "animate",
            ],
            &[],
            NoChildren,
            TextFields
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
                "drag-to-adjust",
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
            NoChildren,
            NumberFormat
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
            NoChildren,
            TextFields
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
        #[cfg(feature = "time-picker")]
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
            NoChildren,
            Time
        );
        #[cfg(feature = "date-picker")]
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
        #[cfg(feature = "color-picker")]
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
            NoChildren,
            Palette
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
        #[cfg(feature = "floating-window")]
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
        builtin!(
            "Menu",
            None,
            None,
            build_menu,
            &["mode", "selectable", "selected-key"],
            &[Activated, SelectionChanged, Expanded, Collapsed],
            KeyedMultiple
        );
        builtin!(
            "ListView",
            None,
            None,
            build_list_view,
            &["selected", "disabled"],
            &[Highlighted, SelectionChanged, Activated],
            KeyedMultiple
        );
        builtin!(
            "TreeView",
            None,
            None,
            build_tree_view,
            &[],
            &[
                Activated,
                ContextRequested,
                SelectionChanged,
                Expanded,
                Collapsed,
            ],
            KeyedMultiple
        );
        #[cfg(feature = "inspector")]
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
            self.add_builtin(
                descriptor,
                None,
                RegisteredFactory::Builtin(|builder, element, style| {
                    Ok(Box::new(builder.build_inspector(element, style)?))
                }),
                native_size(|builder, element, _, style| builder.build_inspector(element, style)),
                ParserAllocation::Opaque,
            );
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
        self.add_builtin(
            breadcrumb,
            None,
            RegisteredFactory::Builtin(|builder, element, style| {
                Ok(Box::new(builder.build_breadcrumb(element, style)?))
            }),
            native_size(|builder, element, _, style| builder.build_breadcrumb(element, style)),
            ParserAllocation::Opaque,
        );
        builtin!(
            "TabView",
            None,
            None,
            build_tab_view,
            &["selected", "selected-key", "tab-bar", "disabled"],
            &[SelectionChanged, crate::UiActionKind::CloseRequested],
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
            NoChildren,
            Marks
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
            NoChildren,
            TextFields
        );
    }
}

/// 从内置标签确定排列能力、父 Slot 和子拓扑；不创建控件或推断领域语义。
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
        | "BorderBeam"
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
        | "RadioGroup"
        | "Descriptions"
        | "ProgressBar"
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
        #[cfg(feature = "descriptions")]
        "Descriptions" => LayoutChildTopology::DescriptionRegions,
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

/// 组合内置字段、绑定、动作与子节点合同；字段能力仍受对应解析器和适配器约束。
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
                | "ProgressBar"
                | "BorderBeam"
                | "Descriptions"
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
