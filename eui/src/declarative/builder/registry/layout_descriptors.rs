use super::super::*;

/// 从内置标签确定排列能力、父 Slot 和子拓扑；不创建控件或推断领域语义。
pub(super) fn builtin_layout_descriptor(descriptor: &WidgetDescriptor) -> WidgetLayoutDescriptor {
    let tag = descriptor.tag.as_str();
    let capability = match tag {
        "Visibility"
        | "AnchorPanel"
        | "OverlayPanel"
        | "Stack"
        | "HBox"
        | "Row"
        | "VBox"
        | "Column"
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
        | "RadioGroup"
        | "Descriptions"
        | "ProgressBar"
        | "Alert"
        | "Tag"
        | "Empty"
        | "Spinner"
        | "Form"
        | "RichText"
        | "ListView"
        | "TreeView"
        | "Select"
        | "Dropdown"
        | "Breadcrumb"
        | "Switch"
        | "Divider"
        | "Text"
        | "Icon"
        | "Image"
        | "RadioButton"
        | "AutoComplete"
        | "DatePicker"
        | "Badge"
        | "BadgeRibbon"
        | "Message"
        | "Panel"
        | "TabView"
        | "Menu"
        | "Retainer"
        | "RetainerPanel"
        | "Inspector"
        | "DetailsPanel"
        | "Modal"
        | "Popover"
        | "Popconfirm"
        | "Drawer"
        | "Window"
        | "ContextMenu"
        | "Collapse"
        | "Tooltip" => WidgetLayoutCapability::Slot,
        _ => WidgetLayoutCapability::Unknown,
    };
    let child_slot = match tag {
        "AnchorPanel" => SlotParentKind::Anchor,
        "OverlayPanel" | "Stack" => SlotParentKind::Overlay,
        "HBox" | "Row" => SlotParentKind::HorizontalLinear,
        "VBox" | "Column" => SlotParentKind::VerticalLinear,
        "GridPanel" | "UniformGridPanel" => SlotParentKind::Grid,
        "DockPanel" => SlotParentKind::Dock,
        "WrapBox" => SlotParentKind::Wrap,
        "Canvas" => SlotParentKind::Canvas,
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
const SIZE_SLOT_PARENTS: &[SlotParentKind] = &[
    SlotParentKind::Anchor,
    SlotParentKind::Overlay,
    SlotParentKind::HorizontalLinear,
    SlotParentKind::VerticalLinear,
    SlotParentKind::Grid,
    SlotParentKind::Dock,
    SlotParentKind::Wrap,
    SlotParentKind::Canvas,
];
const ANCHOR_PARENTS: &[SlotParentKind] = &[SlotParentKind::Anchor];
const CANVAS_PARENTS: &[SlotParentKind] = &[SlotParentKind::Canvas];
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

pub(super) static SLOT_FIELDS: &[SlotFieldDescriptor] = &[
    slot_field!(
        "slot-width",
        Length,
        LENGTH_UNITS,
        Some("auto"),
        SIZE_SLOT_PARENTS
    ),
    slot_field!(
        "slot-height",
        Length,
        LENGTH_UNITS,
        Some("auto"),
        SIZE_SLOT_PARENTS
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
    slot_field!("slot-x", Pixels, PIXELS, Some("0px"), CANVAS_PARENTS),
    slot_field!("slot-y", Pixels, PIXELS, Some("0px"), CANVAS_PARENTS),
    slot_field!("slot-z-index", Integer, UNITLESS, Some("0"), CANVAS_PARENTS),
];

/// 组合内置字段、绑定、动作与子节点合同；字段能力仍受对应解析器和适配器约束。
pub(super) fn builtin_descriptor(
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
    let property_names: Vec<String> = properties.iter().map(|value| (*value).to_owned()).collect();
    let style_names: Vec<String> = (if matches!(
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
            | "Descriptions"
    ) {
        styles::supported_fields(tag)
    } else {
        COMMON_STYLE
    })
    .iter()
    .map(|value| (*value).to_owned())
    .collect();
    // 声明保留过滤必须用真实样式字段集（supported_fields），描述符里的
    // style_properties 只是影子列表；否则 Switch 等标签的样式声明会被
    // 静默丢弃。无真实字段集时回退影子列表。
    let supported = styles::supported_fields(tag);
    let meta_style_names: Vec<String> = if supported.is_empty() {
        style_names.clone()
    } else {
        supported.iter().map(|value| (*value).to_owned()).collect()
    };
    let property_meta = super::property_meta_decls::builtin_property_meta(
        tag,
        &property_names,
        &meta_style_names,
        child_policy,
    );
    WidgetDescriptor {
        tag: tag.to_owned(),
        default_binding,
        binding_properties: default_binding.into_iter().collect(),
        properties: property_names,
        style_properties: style_names,
        property_meta,
        actions: actions.to_vec(),
        child_policy,
        builtin: true,
    }
}
