use super::*;

mod api;
mod builtin_registrations;
mod layout_descriptors;
mod property_meta_decls;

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

#[cfg(test)]
mod property_meta_tests {
    use super::*;

    fn register(descriptor: WidgetDescriptor) -> Result<WidgetFactoryRegistry, DeclarativeError> {
        let mut registry = WidgetFactoryRegistry::new();
        registry.register_descriptor(descriptor, |_, _| Ok(Box::new(crate::Label::new("x"))))?;
        Ok(registry)
    }

    #[test]
    fn derive_classifies_known_names_and_bounds() {
        for name in ["color", "border-color", "background", "hover-background"] {
            assert_eq!(
                WidgetPropertyMeta::derive(name).kind,
                PropertyKind::Color,
                "{name}"
            );
        }
        assert_eq!(
            WidgetPropertyMeta::derive("color-gradient").kind,
            PropertyKind::Gradient
        );
        assert_eq!(
            WidgetPropertyMeta::derive("stroke-gradient").kind,
            PropertyKind::Gradient
        );
        assert_eq!(
            WidgetPropertyMeta::derive("stroke-colors").kind,
            PropertyKind::ColorList
        );
        for name in ["enabled", "checked", "show-info", "show-value", "animate"] {
            assert_eq!(
                WidgetPropertyMeta::derive(name).kind,
                PropertyKind::Boolean,
                "{name}"
            );
        }
        let font_size = WidgetPropertyMeta::derive("font-size");
        assert_eq!(font_size.kind, PropertyKind::Number);
        assert_eq!(
            (font_size.min, font_size.max, font_size.step, font_size.unit),
            (Some(6.0), Some(256.0), Some(1.0), Some("px"))
        );
        let opacity = WidgetPropertyMeta::derive("opacity");
        assert_eq!(opacity.kind, PropertyKind::Number);
        assert_eq!(
            (opacity.min, opacity.max, opacity.step),
            (Some(0.0), Some(1.0), Some(0.01))
        );
        for name in [
            "border-width",
            "corner-radius",
            "width",
            "height",
            "gap",
            "item-gap",
            "knob-size",
            "arrow-size",
        ] {
            let meta = WidgetPropertyMeta::derive(name);
            assert_eq!(meta.kind, PropertyKind::Length, "{name}");
            assert_eq!((meta.min, meta.unit), (Some(0.0), Some("px")), "{name}");
        }
        for name in ["padding", "margin", "content-padding", "outer-margin"] {
            assert_eq!(
                WidgetPropertyMeta::derive(name).kind,
                PropertyKind::Insets,
                "{name}"
            );
        }
        for name in [
            "shadow-offset",
            "cell-size",
            "segment-size",
            "action-button-size",
        ] {
            assert_eq!(
                WidgetPropertyMeta::derive(name).kind,
                PropertyKind::Vector2,
                "{name}"
            );
        }
        for name in [
            "checked-background",
            "popup-background",
            "error-border",
            "image-tint",
        ] {
            assert_eq!(
                WidgetPropertyMeta::derive(name).kind,
                PropertyKind::Color,
                "{name}"
            );
        }
        assert_eq!(
            WidgetPropertyMeta::derive("icon-ref").kind,
            PropertyKind::IconRef
        );
        assert_eq!(
            WidgetPropertyMeta::derive("line-height").kind,
            PropertyKind::Number
        );
        let margin_top = WidgetPropertyMeta::derive("margin-top");
        assert_eq!(margin_top.kind, PropertyKind::Length);
        assert_eq!(margin_top.min, None);
        assert_eq!(WidgetPropertyMeta::derive("size").kind, PropertyKind::Text);
        let unknown = WidgetPropertyMeta::derive("frobnicate");
        assert_eq!(unknown.kind, PropertyKind::Text);
        assert_eq!(unknown.name, "frobnicate");
        assert!(unknown.resettable);
    }

    #[test]
    fn meta_for_prefers_registered_override_over_derivation() {
        let mut descriptor = WidgetDescriptor::custom("MetaCard");
        descriptor.properties = vec!["mode".into(), "background".into()];
        let mut mode = WidgetPropertyMeta::new("mode", PropertyKind::Enum);
        mode.choices = &[("a", "甲"), ("b", "乙")];
        mode.default = Some("b");
        mode.label = Some("模式");
        descriptor.property_meta = vec![mode];
        let registry = register(descriptor).unwrap();
        let descriptor = registry.descriptor_ref("MetaCard").unwrap();
        let meta = descriptor.meta_for("mode");
        assert_eq!(meta.kind, PropertyKind::Enum);
        assert_eq!(meta.default, Some("b"));
        assert_eq!(meta.label, Some("模式"));
        assert_eq!(descriptor.meta_for("background").kind, PropertyKind::Color);
    }

    #[test]
    fn registration_rejects_invalid_property_meta() {
        let base = |meta: WidgetPropertyMeta<'static>| {
            let mut descriptor = WidgetDescriptor::custom("MetaCard");
            descriptor.properties = vec!["mode".into()];
            descriptor.style_properties = vec!["tint".into()];
            descriptor.property_meta = vec![meta];
            descriptor
        };
        // 未登记的属性名。
        assert!(register(base(WidgetPropertyMeta::new("nope", PropertyKind::Text))).is_err());
        // Enum 无 choices。
        assert!(register(base(WidgetPropertyMeta::new("mode", PropertyKind::Enum))).is_err());
        // min > max。
        let mut inverted = WidgetPropertyMeta::new("mode", PropertyKind::Number);
        inverted.min = Some(2.0);
        inverted.max = Some(1.0);
        assert!(register(base(inverted)).is_err());
        // 非有限边界与非正 step。
        let mut nan = WidgetPropertyMeta::new("mode", PropertyKind::Number);
        nan.max = Some(f64::NAN);
        assert!(register(base(nan)).is_err());
        let mut zero_step = WidgetPropertyMeta::new("mode", PropertyKind::Number);
        zero_step.step = Some(0.0);
        assert!(register(base(zero_step)).is_err());
        // 重复条目。
        let mut duplicate = base(WidgetPropertyMeta::new("mode", PropertyKind::Text));
        duplicate
            .property_meta
            .push(WidgetPropertyMeta::new("mode", PropertyKind::Boolean));
        assert!(register(duplicate).is_err());
        // Enum 默认值不在 choices 中。
        let mut bad_default = WidgetPropertyMeta::new("mode", PropertyKind::Enum);
        bad_default.choices = &[("a", "甲")];
        bad_default.default = Some("b");
        assert!(register(base(bad_default)).is_err());
        // 合法条目（含样式属性）通过，且克隆分配计入 meta 缓冲。
        let mut valid = base(WidgetPropertyMeta::new("tint", PropertyKind::Color));
        let without_meta = register({
            let mut descriptor = valid.clone();
            descriptor.property_meta.clear();
            descriptor
        })
        .unwrap();
        valid.property_meta.push({
            let mut mode = WidgetPropertyMeta::new("mode", PropertyKind::Enum);
            mode.choices = &[("a", "甲"), ("b", "乙")];
            mode.default = Some("a");
            mode
        });
        let with_meta = register(valid).unwrap();
        assert!(
            with_meta.descriptor_clone_allocation("MetaCard").unwrap()
                > without_meta
                    .descriptor_clone_allocation("MetaCard")
                    .unwrap()
        );
        if let (Some(with), Some(without)) = (
            with_meta.registration_allocation_usage(),
            without_meta.registration_allocation_usage(),
        ) {
            assert!(with.1 > without.1);
        }
    }

    #[test]
    fn builtin_declarations_cover_main_widgets() {
        let registry = WidgetFactoryRegistry::new();
        let meta = |tag: &str, name: &'static str| {
            registry
                .descriptor_ref(tag)
                .unwrap_or_else(|| panic!("{tag} registered"))
                .meta_for(name)
        };
        // 枚举/默认/字面/边界来自声明，不再靠发现层猜测表。
        assert_eq!(meta("ProgressBar", "type").kind, PropertyKind::Enum);
        assert_eq!(meta("ProgressBar", "type").default, Some("line"));
        assert_eq!(meta("ProgressBar", "show-info").default, Some("true"));
        assert_eq!(meta("Switch", "size").default, Some("medium"));
        assert!(meta("Switch", "checked-text").literal_text);
        assert_eq!(meta("Switch", "disabled-opacity").max, Some(1.0));
        assert_eq!(meta("Button", "type").default, Some("secondary"));
        assert_eq!(meta("Button", "enabled").default, Some("true"));
        assert_eq!(meta("Visibility", "state").default, Some("visible"));
        assert_eq!(meta("Label", "font-weight").kind, PropertyKind::Enum);
        assert_eq!(meta("Label", "text-align").default, Some("left"));
        // 通用条目只落到注册了该属性的控件：Label 无 type 声明。
        assert!(
            registry
                .descriptor_ref("Label")
                .unwrap()
                .property_meta
                .iter()
                .all(|item| item.name != "type")
        );
        // 容器有 render-surface 声明，叶子没有。
        assert_eq!(
            meta("Frame", WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE).default,
            Some("direct")
        );
        assert!(
            registry
                .descriptor_ref("Label")
                .unwrap()
                .property_meta
                .iter()
                .all(|item| item.name != WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE)
        );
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
    pub(super) author_validator: Option<AuthorValidator>,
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

/// 作者属性的值类别，供属性编辑器选择控件、校验器与发现接口共用同一分类。
/// 与旧 `literal_type` 字符串对应：`Number`/`Integer`/`Length` 等细分类在旧
/// 发现接口中仍折叠为 `Text`，新消费方应直接读本枚举。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropertyKind {
    Text,
    Boolean,
    Enum,
    Color,
    Number,
    Integer,
    Length,
    IconRef,
    ColorList,
    Gradient,
    IntegerList,
    /// 二维向量（`x y` / `x,y`），如 shadow-offset、cell-size、segment-size。
    Vector2,
    /// 四边内距（CSS 顺序 上 右 下 左，1/2/4 值），如 padding/margin。
    Insets,
}

/// 单个作者属性的稀疏结构化元数据：只登记与默认推导不同或需要补充说明的
/// 属性，其余属性由 [`WidgetDescriptor::meta_for`] 按名称推导。
///
/// 存储在描述符中的条目为 `WidgetPropertyMeta<'static>`（全部字段借用静态
/// 字符串，克隆描述符只复制 `Vec` 缓冲）；`meta_for` 返回的推导结果借用
/// 查询名，故带生命周期参数。含 `f64` 边界，因此只有 `PartialEq` 没有 `Eq`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetPropertyMeta<'a> {
    pub name: &'a str,
    pub kind: PropertyKind,
    pub label: Option<&'a str>,
    pub category: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub default: Option<&'a str>,
    /// `(值, 显示标签)` 对；`Enum` 必须非空。
    pub choices: &'a [(&'a str, &'a str)],
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<&'a str>,
    /// `None` 表示沿用消费方的默认规则（如样式属性允许主题令牌）。
    pub token_allowed: Option<bool>,
    /// 值按字面文本保存，不做令牌/表达式解释。
    pub literal_text: bool,
    pub resettable: bool,
}

impl<'a> WidgetPropertyMeta<'a> {
    /// 以推导无关的缺省值创建覆盖条目，调用方按需改写字段。
    pub const fn new(name: &'a str, kind: PropertyKind) -> Self {
        Self {
            name,
            kind,
            label: None,
            category: None,
            tooltip: None,
            default: None,
            choices: &[],
            min: None,
            max: None,
            step: None,
            unit: None,
            token_allowed: None,
            literal_text: false,
            resettable: true,
        }
    }

    /// 按属性名推导默认元数据：颜色名（含 `color` 子串与已知背景类，梯度/
    /// 颜色列表三键单独分类）、已知布尔名、`font-size`/`opacity` 数值边界、
    /// 长度类名称，其余为文本。覆盖条目优先于本推导，见 `meta_for`。
    pub fn derive(name: &'a str) -> Self {
        let mut meta = Self::new(name, PropertyKind::Text);
        match name {
            "color-gradient" | "stroke-gradient" => meta.kind = PropertyKind::Gradient,
            "stroke-colors" => meta.kind = PropertyKind::ColorList,
            "icon-ref" | "prefix-icon" | "suffix-icon" | "checked-icon" | "unchecked-icon" => {
                meta.kind = PropertyKind::IconRef;
            }
            _ if is_insets_property_name(name) => {
                meta.kind = PropertyKind::Insets;
                meta.min = Some(0.0);
                meta.step = Some(1.0);
                meta.unit = Some("px");
            }
            _ if is_vector2_property_name(name) => {
                meta.kind = PropertyKind::Vector2;
                meta.step = Some(1.0);
                meta.unit = Some("px");
            }
            _ if is_boolean_property_name(name) => meta.kind = PropertyKind::Boolean,
            _ if name == "line-height" => {
                meta.kind = PropertyKind::Number;
                meta.min = Some(0.0);
                meta.step = Some(0.1);
            }
            _ if matches!(name, "margin-top" | "margin-bottom") => {
                // 可为负，不设下界，避免编辑器收紧解析器语义。
                meta.kind = PropertyKind::Length;
                meta.step = Some(1.0);
                meta.unit = Some("px");
            }
            _ if name == "font-size" || name.ends_with("-font-size") => {
                meta.kind = PropertyKind::Number;
                meta.min = Some(6.0);
                meta.max = Some(256.0);
                meta.step = Some(1.0);
                meta.unit = Some("px");
            }
            _ if name == "opacity" || name.ends_with("-opacity") => {
                meta.kind = PropertyKind::Number;
                meta.min = Some(0.0);
                meta.max = Some(1.0);
                meta.step = Some(0.01);
            }
            _ if is_color_property_name(name) => meta.kind = PropertyKind::Color,
            _ if is_length_property_name(name) => {
                meta.kind = PropertyKind::Length;
                meta.min = Some(0.0);
                meta.step = Some(1.0);
                meta.unit = Some("px");
            }
            _ => {}
        }
        meta
    }
}

/// 已知布尔属性名。默认值不由推导给出（发现层回退 false），默认 true 的
/// 属性必须在 `property_meta_decls` 显式声明，否则面板会显示错误默认。
fn is_boolean_property_name(name: &str) -> bool {
    matches!(
        name,
        "enabled"
            | "disabled"
            | "password"
            | "read-only"
            | "submit-on-blur"
            | "multiline"
            | "allow-clear"
            | "show-count"
            | "password-reveal"
            | "password-visible"
            | "checked"
            | "indeterminate"
            | "loading"
            | "autoplay"
            | "loop"
            | "use-12-hours"
            | "show-now"
            | "need-confirm"
            | "open"
            | "input-read-only"
            | "change-on-scroll"
            | "hide-disabled-options"
            | "shadow-show-behind"
            | "glass-enabled"
            | "show-info"
            | "show-value"
            | "animate"
            | "closable"
            | "clickable"
            | "bordered"
            | "ghost"
            | "block"
            | "danger"
            | "accordion"
            | "compact"
            | "lazy"
            | "range"
            | "dots"
            | "vertical"
            | "reverse"
            | "included"
            | "draggable-track"
            | "drag-to-adjust"
            | "horizontal-scroll"
            | "vertical-scroll"
            | "clip-content"
            | "show-icon"
            | "spinning"
            | "mark"
            | "code"
            | "keyboard"
            | "underline"
            | "delete"
            | "strong"
            | "italic"
            | "copyable"
            | "editable"
            | "editing"
            | "ellipsis"
            | "expandable"
            | "collapsible"
            | "expanded"
            | "colon"
            | "arrow"
            | "arrow-point-at-center"
            | "auto-adjust-overflow"
            | "show-today"
            | "select-on-enter"
            | "mask"
            | "mask-closable"
            | "dismiss-on-background"
            | "dismiss-on-escape"
            | "maximizable"
            | "selectable"
            | "shadow"
            | "disabled-alpha"
            | "disabled-format"
            | "inline-palette"
            | "show-text"
            | "show-advanced"
            | "locked"
            | "resizable"
    )
}

/// 四边内距属性名：`padding`/`margin` 及其 `-padding`/`-margin` 后缀族。
/// 解析器按 1/2/4 值向量读取，绝不能按标量长度编辑。
fn is_insets_property_name(name: &str) -> bool {
    name == "padding" || name == "margin" || name.ends_with("-padding") || name.ends_with("-margin")
}

/// 二维向量属性名（名称本身无歧义者）。`gap`/`spacing` 在不同容器上
/// 有标量与向量两种解析，只在具体标签声明中登记 Vector2，不在此推导。
fn is_vector2_property_name(name: &str) -> bool {
    matches!(
        name,
        "shadow-offset"
            | "inner-shadow-offset"
            | "content-size"
            | "view-origin"
            | "cell-size"
            | "segment-size"
            | "action-button-size"
            | "view-box"
    )
}

/// 颜色属性名：含 `color` 子串、`-background`/`background-` 族或已知
/// 状态色类名。梯度与颜色列表三键已在 `derive` 中先行分类。
fn is_color_property_name(name: &str) -> bool {
    name.contains("color")
        || name.ends_with("-background")
        || name.starts_with("background-")
        || matches!(
            name,
            "background"
                | "foreground"
                | "focus-ring-error"
                | "focus-ring-warning"
                | "border-disabled"
                | "text-disabled"
                | "text-read-only"
                | "error-border"
                | "image-tint"
                | "sdf-fill"
        )
}

/// 长度类属性名：精确集合加常见长度后缀。`line-height` 是无单位倍数、
/// `padding`/`margin` 族是 Insets、裸 `size` 多为枚举档位，均不归类；
/// `-size` 族多为逻辑像素长度（Icon 的 icon-size 枚举由声明覆盖）。
fn is_length_property_name(name: &str) -> bool {
    if name == "line-height" || is_insets_property_name(name) || is_vector2_property_name(name) {
        return false;
    }
    matches!(
        name,
        "border-width"
            | "corner-radius"
            | "width"
            | "height"
            | "gap"
            | "spacing"
            | "row-spacing"
            | "column-spacing"
            | "shadow-blur"
            | "inner-shadow-blur"
            | "layer-blur-radius"
            | "layer-blur-start"
            | "layer-blur-end"
            | "backdrop-blur-radius"
            | "backdrop-blur-start"
            | "backdrop-blur-end"
            | "indent"
            | "inline-indent"
            | "focus-ring-offset"
            | "inset"
    ) || [
        "-width", "-height", "-radius", "-gap", "-spacing", "-size", "-inset",
    ]
    .iter()
    .any(|suffix| name.ends_with(suffix))
}

/// 编辑器、校验器与文档工具查询的统一声明式控件合同。
/// 含 `f64` 边界的 `property_meta` 使本类型只有 `PartialEq` 没有 `Eq`。
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetDescriptor {
    pub tag: String,
    pub default_binding: Option<BindingProperty>,
    pub binding_properties: Vec<BindingProperty>,
    pub properties: Vec<String>,
    pub style_properties: Vec<String>,
    /// 稀疏的属性元数据覆盖条目；未登记的属性由 `meta_for` 按名推导。
    pub property_meta: Vec<WidgetPropertyMeta<'static>>,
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
            property_meta: Vec::new(),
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

    /// 查询属性元数据：登记的覆盖条目优先，未登记时按名称推导默认值。
    /// 不校验该属性是否属于本控件，成员关系由注册校验与发现接口负责。
    pub fn meta_for<'a>(&self, name: &'a str) -> WidgetPropertyMeta<'a> {
        self.property_meta
            .iter()
            .find(|meta| meta.name == name)
            .copied()
            .unwrap_or_else(|| WidgetPropertyMeta::derive(name))
    }

    /// 校验稀疏元数据条目：名称非空、不重复且属于
    /// `properties ∪ style_properties ∪ extra_style_names`（内置控件的真实
    /// 样式字段由 `styles::supported_fields` 给出，描述符里的
    /// `style_properties` 只是影子列表，调用方须把前者传入避免误报；
    /// 支持渲染面隔离的控件另允许 `render-surface`），`Enum` 必须有
    /// choices 且默认值在其中，数值边界有限、`min <= max`、`step > 0`。
    pub(super) fn validate_property_meta(&self, extra_style_names: &[&str]) -> Result<(), String> {
        for (index, meta) in self.property_meta.iter().enumerate() {
            if meta.name.trim().is_empty() {
                return Err("property_meta name must not be empty".into());
            }
            if self.property_meta[..index]
                .iter()
                .any(|earlier| earlier.name == meta.name)
            {
                return Err(format!("duplicate property_meta for {}", meta.name));
            }
            let known = self.properties.iter().any(|field| field == meta.name)
                || self.style_properties.iter().any(|field| field == meta.name)
                || extra_style_names.contains(&meta.name)
                || (meta.name == Self::RENDER_SURFACE_ATTRIBUTE && self.supports_render_surface());
            if !known {
                return Err(format!(
                    "property_meta {} is not a registered property or style property",
                    meta.name
                ));
            }
            if meta.kind == PropertyKind::Enum && meta.choices.is_empty() {
                return Err(format!(
                    "property_meta {} is Enum without choices",
                    meta.name
                ));
            }
            for (choice_index, (value, _)) in meta.choices.iter().enumerate() {
                if value.is_empty()
                    || meta.choices[..choice_index]
                        .iter()
                        .any(|(earlier, _)| earlier == value)
                {
                    return Err(format!(
                        "property_meta {} has an empty or duplicate choice",
                        meta.name
                    ));
                }
            }
            if meta.kind == PropertyKind::Enum
                && let Some(default) = meta.default
                && !meta.choices.iter().any(|(value, _)| *value == default)
            {
                return Err(format!(
                    "property_meta {} default {default} is not one of its choices",
                    meta.name
                ));
            }
            for (bound, value) in [("min", meta.min), ("max", meta.max), ("step", meta.step)] {
                if value.is_some_and(|value| !value.is_finite()) {
                    return Err(format!(
                        "property_meta {} {bound} must be finite",
                        meta.name
                    ));
                }
            }
            if let (Some(min), Some(max)) = (meta.min, meta.max)
                && min > max
            {
                return Err(format!("property_meta {} min exceeds max", meta.name));
            }
            if meta.step.is_some_and(|step| step <= 0.0) {
                return Err(format!("property_meta {} step must be positive", meta.name));
            }
        }
        Ok(())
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
