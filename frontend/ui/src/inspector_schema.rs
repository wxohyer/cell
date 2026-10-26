//! 从唯一作者文档生成类型化、只读的 UI 属性字段投影。
//! 控件身份、焦点和编辑租约由已挂载的前端视图管理。
use std::collections::BTreeSet;
#[allow(unused_imports)]
use ui_editor::layout_document::EuiSlotExt;

use ui_editor::{
    UiNodeId,
    layout_document::{LayoutDocument, StoredAnchorAxis, StoredSlot},
    slot_inspector::{SlotFieldEditorKind, slot_field_specs},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// 字段所需的展示编辑器种类，不包含命令执行或作者存储规则。
pub enum UiInspectorEditorKind {
    Text,
    Formula,
    Color,
    Choice,
    Boolean,
    Number,
    Length,
    Alignment,
    DockRegion,
    DockSize,
    AnchorPreset,
    Unit,
    Toggle,
    Heading,
    ReadOnly,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// 属性值的作者来源；混合来源用于多选展示，不将求值结果写回正文。
pub enum UiInspectorValueSource {
    Default,
    CssLiteral,
    CssToken,
    Literal,
    Token,
    Mixed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// 属性来源、重置资格和枚举选项；重置表示删除控件覆盖，而非写入当前默认值。
pub struct UiInspectorAttribute {
    pub source: UiInspectorValueSource,
    pub resettable: bool,
    pub choices: Vec<(String, String)>,
    pub literal_text: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// 单个属性行的只读展示描述；字段键由前端映射到现有领域编辑入口。
pub struct UiInspectorFieldSpec {
    pub choices: Vec<(String, String)>,
    pub key: String,
    pub label: String,
    pub value: String,
    pub editor: UiInspectorEditorKind,
    pub attribute: Option<UiInspectorAttribute>,
    pub mixed: bool,
}

fn field(
    key: impl Into<String>,
    label: impl Into<String>,
    value: impl Into<String>,
    editor: UiInspectorEditorKind,
) -> UiInspectorFieldSpec {
    UiInspectorFieldSpec {
        choices: Vec::new(),
        key: key.into(),
        label: label.into(),
        value: value.into(),
        editor,
        attribute: None,
        mixed: false,
    }
}

/// 使用正式作者注册表投影选择项字段；不创建 Widget，也不修改文档。
pub fn project_inspector_fields(
    document: &LayoutDocument,
    selected: Option<UiNodeId>,
    selected_nodes: &[UiNodeId],
    preset_keep_rect: bool,
) -> Vec<UiInspectorFieldSpec> {
    project_inspector_fields_with_registry(
        document,
        selected,
        selected_nodes,
        preset_keep_rect,
        &ui_editor::layout_document::author_registry(),
    )
}

pub fn project_inspector_fields_with_registry(
    document: &LayoutDocument,
    selected: Option<UiNodeId>,
    selected_nodes: &[UiNodeId],
    preset_keep_rect: bool,
    registry: &eui::WidgetFactoryRegistry,
) -> Vec<UiInspectorFieldSpec> {
    use UiInspectorEditorKind as Editor;
    let Some(node) = selected.and_then(|id| document.nodes.get(&id)) else {
        return vec![];
    };
    let mut rows = vec![
        field("widget.name", "名称", node.name.clone(), Editor::Text),
        field(
            "widget.text",
            if node.tag == "MathFormula" {
                "公式源码"
            } else {
                "文本"
            },
            node.text.clone(),
            if node.tag == "MathFormula" {
                Editor::Formula
            } else {
                Editor::Text
            },
        ),
        field(
            "widget.visible",
            "可见",
            node.visible.to_string(),
            Editor::Boolean,
        ),
    ];
    if selected_nodes.len() > 1 {
        rows.clear();
    } else {
        if let Some(parent) = document
            .parent_of(node.id)
            .and_then(|id| document.nodes.get(&id))
        {
            rows.push(field(
                "widget.parent",
                "父容器",
                parent.name.clone(),
                Editor::Text,
            ));
            rows.push(field(
                "widget.reparent_rule",
                "移入规则",
                "唯一名称 · 重置布局",
                Editor::ReadOnly,
            ));
        }
        if matches!(node.tag.as_str(), "GridPanel" | "UniformGridPanel") {
            rows.push(field(
                "container.cell_size",
                "单元尺寸",
                node.attributes
                    .get("cell-size")
                    .cloned()
                    .unwrap_or("Auto".into()),
                Editor::Text,
            ));
        }
        if node.tag == "UniformGridPanel" {
            rows.push(field(
                "container.columns",
                "容器列数",
                node.attributes
                    .get("columns")
                    .cloned()
                    .unwrap_or("1".into()),
                Editor::Number,
            ));
        }
    }
    rows.extend(attribute_fields(
        document,
        node.id,
        selected_nodes,
        registry,
    ));
    let Some(slot) = incoming(document, selected) else {
        return rows;
    };
    let parent_types: BTreeSet<_> = selected_nodes
        .iter()
        .filter_map(|id| {
            let parent = document.parent_of(*id)?;
            document.nodes.get(&parent).map(|node| node.tag.as_str())
        })
        .collect();
    let parent_type = if parent_types.len() == 1 {
        *parent_types.iter().next().unwrap()
    } else {
        "多个父容器"
    };
    rows.push(field(
        "slot.section",
        format!("Slot（{parent_type}）"),
        "",
        Editor::Heading,
    ));
    let mut slot_fields = slot_field_specs(slot);
    if selected_nodes.len() > 1 {
        slot_fields.retain_mut(|current| {
            for id in selected_nodes {
                let Some(other) = document.layout(*id) else {
                    return false;
                };
                let Some(value) = slot_field_specs(*other)
                    .into_iter()
                    .find(|candidate| candidate.key == current.key)
                    .map(|candidate| candidate.value)
                else {
                    return false;
                };
                if value != current.value {
                    current.value = "多个值".into();
                }
            }
            true
        });
    }
    if matches!(slot, StoredSlot::Overlay { .. }) {
        slot_fields.sort_by_key(|field| match field.key.as_str() {
            "overlay.horizontal" => 0,
            "overlay.vertical" => 1,
            _ => 2,
        });
    }
    rows.extend(slot_fields.into_iter().map(|spec| {
        field(
            format!("slot.{}", spec.key),
            match spec.key.as_str() {
                "item.margin.left" => "左".into(),
                "item.margin.top" => "上".into(),
                "item.margin.right" => "右".into(),
                "item.margin.bottom" => "下".into(),
                _ => spec.label,
            },
            spec.value.clone(),
            match spec.editor {
                SlotFieldEditorKind::ReadOnly => Editor::ReadOnly,
                SlotFieldEditorKind::Boolean => Editor::Boolean,
                SlotFieldEditorKind::Length => Editor::Length,
                SlotFieldEditorKind::Float | SlotFieldEditorKind::Integer => Editor::Number,
                SlotFieldEditorKind::Alignment => Editor::Alignment,
                SlotFieldEditorKind::DockRegion => Editor::DockRegion,
                SlotFieldEditorKind::DockSize => Editor::DockSize,
                SlotFieldEditorKind::Insets => Editor::Text,
            },
        )
    }));
    if selected_nodes
        .iter()
        .all(|id| matches!(document.layout(*id), Some(StoredSlot::Anchor { .. })))
    {
        rows.extend([
            field(
                "anchor.preset_mode",
                "预设模式",
                if preset_keep_rect {
                    "保持矩形 · 点击切换"
                } else {
                    "重置偏移 · 点击切换"
                },
                Editor::Toggle,
            ),
            field(
                "anchor.preset",
                "锚点预设",
                if selected_nodes.iter().all(|id| {
                    document
                        .layout(*id)
                        .is_some_and(|other| same_anchor_pattern(*other, slot))
                }) {
                    anchor_preset_name(slot)
                } else {
                    "多个值"
                },
                Editor::AnchorPreset,
            ),
        ]);
    } else {
        rows.push(field(
            "slot.layout_tool",
            "布局工具",
            match slot {
                StoredSlot::Grid { .. } => "网格位置由行列控制；画布支持尺寸调整",
                StoredSlot::Dock { .. } => "停靠位置由区域控制；画布支持内容尺寸调整",
                StoredSlot::Wrap { .. } => "位置由自动换行决定；画布支持尺寸调整",
                _ => "锚点预设仅支持 Anchor 父容器",
            },
            Editor::ReadOnly,
        ));
    }
    if selected_nodes
        .iter()
        .all(|id| document.layout(*id).and_then(|slot| slot.item()).is_some())
    {
        rows.extend([
            field(
                "slot.width_unit",
                "宽度单位",
                "输入 px / % 保持尺寸；Auto 重置",
                Editor::Unit,
            ),
            field(
                "slot.height_unit",
                "高度单位",
                "输入 px / % 保持尺寸；Auto 重置",
                Editor::Unit,
            ),
        ]);
    }
    if let Some(section) = rows.iter().position(|field| field.key == "slot.section") {
        for (offset, key) in ["anchor.preset", "anchor.preset_mode"]
            .into_iter()
            .enumerate()
        {
            if let Some(index) = rows.iter().position(|field| field.key == key) {
                let field = rows.remove(index);
                rows.insert(section + 1 + offset, field);
            }
        }
    }
    for row in &mut rows {
        if row.attribute.is_none() && row.key.starts_with("slot.") && row.value == "多个值" {
            row.mixed = true;
        }
    }
    rows
}

/// 仅识别锚点；偏移、尺寸和轴心由各自独立字段表达。
fn same_anchor_pattern(left: StoredSlot, right: StoredSlot) -> bool {
    if anchor_preset_name(left) != anchor_preset_name(right) {
        return false;
    }
    if anchor_preset_name(left) != "自定义" {
        return true;
    }
    fn axis(axis: StoredAnchorAxis) -> (bool, f32, f32) {
        match axis {
            StoredAnchorAxis::Point { at, .. } => (false, at, at),
            StoredAnchorAxis::Stretch { min, max, .. } => (true, min, max),
        }
    }
    match (left, right) {
        (StoredSlot::Anchor { x: lx, y: ly, .. }, StoredSlot::Anchor { x: rx, y: ry, .. }) => {
            axis(lx) == axis(rx) && axis(ly) == axis(ry)
        }
        _ => false,
    }
}

fn anchor_preset_name(slot: StoredSlot) -> &'static str {
    fn axis(axis: StoredAnchorAxis) -> Option<usize> {
        match axis {
            StoredAnchorAxis::Point { at, .. } => [0.0_f32, 0.5, 1.0]
                .iter()
                .position(|value| (at - value).abs() < 0.00001),
            StoredAnchorAxis::Stretch { min, max, .. }
                if min.abs() < 0.00001 && (max - 1.0).abs() < 0.00001 =>
            {
                Some(3)
            }
            _ => None,
        }
    }
    let StoredSlot::Anchor { x, y, .. } = slot else {
        return "自定义";
    };
    match (axis(x), axis(y)) {
        (Some(x @ 0..=2), Some(y @ 0..=2)) => eui_components::AnchorPresetPicker::NAMES[y * 3 + x],
        (Some(3), Some(1)) => "横拉伸",
        (Some(1), Some(3)) => "纵拉伸",
        (Some(3), Some(3)) => "全拉伸",
        _ => "自定义",
    }
}

fn incoming(document: &LayoutDocument, selected: Option<UiNodeId>) -> Option<StoredSlot> {
    let id = selected?;
    let parent = document.parent_of(id)?;
    document
        .nodes
        .get(&parent)?
        .children
        .iter()
        .find(|child| child.child == id)
        .map(|child| child.slot)
}

/// 可开放属性的静态展示白名单，描述适用标签、选项与默认提示；真实校验仍使用控件注册表。
struct AttributeDefinition {
    key: &'static str,
    label: &'static str,
    tags: &'static [&'static str],
    choices: &'static [(&'static str, &'static str)],
    default: &'static str,
    text: bool,
}

fn attribute_definitions() -> Vec<AttributeDefinition> {
    let mut definitions = vec![
        AttributeDefinition {
            key: "x-min",
            label: "X 最小值",
            tags: &["Plot"],
            choices: &[],
            default: "-10",
            text: true,
        },
        AttributeDefinition {
            key: "x-max",
            label: "X 最大值",
            tags: &["Plot"],
            choices: &[],
            default: "10",
            text: true,
        },
        AttributeDefinition {
            key: "y-min",
            label: "Y 最小值",
            tags: &["Plot"],
            choices: &[],
            default: "-6",
            text: true,
        },
        AttributeDefinition {
            key: "y-max",
            label: "Y 最大值",
            tags: &["Plot"],
            choices: &[],
            default: "6",
            text: true,
        },
        AttributeDefinition {
            key: "pan-axes",
            label: "平移轴",
            tags: &["Plot"],
            choices: &[
                ("both", "双轴"),
                ("x", "仅 X"),
                ("y", "仅 Y"),
                ("none", "锁定"),
            ],
            default: "both",
            text: false,
        },
        AttributeDefinition {
            key: "zoom-axes",
            label: "缩放轴",
            tags: &["Plot"],
            choices: &[
                ("both", "双轴"),
                ("x", "仅 X"),
                ("y", "仅 Y"),
                ("none", "锁定"),
            ],
            default: "both",
            text: false,
        },
        AttributeDefinition {
            key: "tick-placement",
            label: "刻度位置",
            tags: &["Plot"],
            choices: &[("frame", "Plot 边框"), ("axes", "坐标轴")],
            default: "frame",
            text: false,
        },
        AttributeDefinition {
            key: "equal-units",
            label: "等比例坐标",
            tags: &["Plot"],
            choices: &[("false", "独立刻度"), ("true", "等比例")],
            default: "false",
            text: false,
        },
        AttributeDefinition {
            key: "math-style",
            label: "数学样式",
            tags: &["MathFormula"],
            choices: &[("display", "展示"), ("text", "紧凑")],
            default: "display",
            text: false,
        },
        AttributeDefinition {
            key: "formula-align",
            label: "公式对齐",
            tags: &["MathFormula"],
            choices: &[("start", "起始"), ("center", "居中"), ("end", "末尾")],
            default: "start",
            text: false,
        },
        AttributeDefinition {
            key: "semantics-label",
            label: "无障碍说明",
            tags: &["MathFormula"],
            choices: &[],
            default: "",
            text: true,
        },
        AttributeDefinition {
            key: "placeholder",
            label: "占位文字",
            tags: &["TextInput", "TimePicker"],
            choices: &[],
            default: "",
            text: true,
        },
        AttributeDefinition {
            key: "password",
            label: "密码遮罩",
            tags: &["TextInput"],
            choices: &[("false", "否"), ("true", "是")],
            default: "false",
            text: false,
        },
        AttributeDefinition {
            key: "disabled",
            label: "禁用",
            tags: &["TextInput", "TimePicker"],
            choices: &[("false", "否"), ("true", "是")],
            default: "false",
            text: false,
        },
        AttributeDefinition {
            key: "read-only",
            label: "只读",
            tags: &["TextInput"],
            choices: &[("false", "否"), ("true", "是")],
            default: "false",
            text: false,
        },
        AttributeDefinition {
            key: "submit-on-blur",
            label: "失焦提交",
            tags: &["TextInput"],
            choices: &[("false", "否"), ("true", "是")],
            default: "false",
            text: false,
        },
        AttributeDefinition {
            key: "error",
            label: "静态提示",
            tags: &["TextInput"],
            choices: &[],
            default: "",
            text: true,
        },
        AttributeDefinition {
            key: "enabled",
            label: "启用",
            tags: &["Button"],
            choices: &[("false", "否"), ("true", "是")],
            default: "true",
            text: false,
        },
        AttributeDefinition {
            key: "type",
            label: "按钮类型",
            tags: &["Button"],
            choices: &[("primary", "主要"), ("secondary", "次要"), ("text", "文本")],
            default: "secondary",
            text: false,
        },
        AttributeDefinition {
            key: "font-weight",
            label: "字重",
            tags: &["Label", "Button", "TextInput"],
            choices: &[("400", "常规"), ("600", "半粗")],
            default: "400",
            text: false,
        },
        AttributeDefinition {
            key: "text-align",
            label: "文本对齐",
            tags: &["Label"],
            choices: &[("left", "左"), ("center", "中"), ("right", "右")],
            default: "left",
            text: false,
        },
    ];
    definitions.push(AttributeDefinition {
        key: "size",
        label: "开关尺寸",
        tags: &["Switch"],
        choices: &[("medium", "默认 44×22"), ("small", "小 28×16")],
        default: "medium",
        text: false,
    });
    for (key, label) in [
        ("checked", "开启"),
        ("disabled", "禁用"),
        ("read-only", "只读"),
        ("loading", "加载中"),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["Switch"],
            choices: &[("false", "否"), ("true", "是")],
            default: "false",
            text: false,
        });
    }
    for (key, label) in [
        ("checked-text", "开启文字"),
        ("unchecked-text", "关闭文字"),
        ("checked-icon", "开启图标"),
        ("unchecked-icon", "关闭图标"),
        ("semantics-label", "辅助功能名称"),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["Switch"],
            choices: &[],
            default: "",
            text: true,
        });
    }
    for (key, label) in [
        ("font-size", "开关字号"),
        ("color", "开关文字颜色"),
        ("on-color", "开启背景"),
        ("off-color", "关闭背景"),
        ("knob-color", "关闭滑块颜色"),
        ("knob-on-color", "开启滑块颜色"),
        ("knob-size", "滑块尺寸"),
        ("knob-margin", "滑块留边"),
        ("content-margin", "内容留边"),
        ("content-gap", "图文间距"),
        ("icon-size", "图标尺寸"),
        ("disabled-opacity", "禁用透明度"),
        ("border-color", "边框颜色"),
        ("border-width", "边框厚度"),
        ("corner-radius", "圆角"),
        ("focus-ring-color", "聚焦环颜色"),
        ("focus-ring-width", "聚焦环宽度"),
        ("focus-ring-gap", "聚焦环留边"),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["Switch"],
            choices: &[],
            default: "",
            text: false,
        });
    }
    for (key, label, choices, default) in [
        (
            "size",
            "时间框尺寸",
            &[("small", "小 24"), ("medium", "中 32"), ("large", "大 40")][..],
            "medium",
        ),
        (
            "variant",
            "时间框形态",
            &[
                ("outlined", "描边"),
                ("filled", "填充"),
                ("borderless", "无边框"),
                ("underlined", "下划线"),
            ][..],
            "outlined",
        ),
        (
            "status",
            "时间框状态",
            &[("none", "正常"), ("error", "错误"), ("warning", "警告")][..],
            "none",
        ),
        (
            "placement",
            "面板方位",
            &[
                ("bottom-left", "左下"),
                ("bottom-right", "右下"),
                ("top-left", "左上"),
                ("top-right", "右上"),
            ][..],
            "bottom-left",
        ),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["TimePicker"],
            choices,
            default,
            text: false,
        });
    }
    for (key, label, default) in [
        ("use-12-hours", "十二小时制", "false"),
        ("allow-clear", "允许清除", "true"),
        ("show-now", "显示此刻", "true"),
        ("need-confirm", "需要确认", "true"),
        ("open", "展开面板", "false"),
        ("input-read-only", "只读时间输入", "false"),
        ("change-on-scroll", "滚动选择", "false"),
        ("hide-disabled-options", "隐藏禁用项", "false"),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["TimePicker"],
            choices: &[("false", "否"), ("true", "是")],
            default,
            text: false,
        });
    }
    for (key, label, default) in [
        ("value", "时间值", ""),
        ("format", "显示格式", "HH:mm:ss"),
        ("hour-step", "小时步长", "1"),
        ("minute-step", "分钟步长", "1"),
        ("second-step", "秒钟步长", "1"),
        ("disabled-hours", "禁用小时", ""),
        ("disabled-minutes", "禁用分钟", ""),
        ("disabled-seconds", "禁用秒钟", ""),
        ("prefix", "前缀文字", ""),
        ("prefix-icon", "前缀图标", ""),
        ("suffix-icon", "后缀图标", ""),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["TimePicker"],
            choices: &[],
            default,
            text: true,
        });
    }
    for (key, label, tags) in [
        (
            "font-size",
            "字号",
            &["Label", "Button", "TextInput", "TimePicker", "MathFormula"][..],
        ),
        ("font-family", "字体族", &["Label", "MathFormula"][..]),
        (
            "color",
            "文字颜色",
            &["Label", "Button", "TextInput", "TimePicker", "MathFormula"][..],
        ),
        (
            "background",
            "背景",
            &[
                "Label",
                "Button",
                "TextInput",
                "TimePicker",
                "Frame",
                "ScrollView",
            ][..],
        ),
        (
            "border-color",
            "边框颜色",
            &["Label", "Button", "TextInput", "TimePicker", "Frame"][..],
        ),
        (
            "border-width",
            "边框厚度",
            &["Label", "Button", "TextInput", "TimePicker", "Frame"][..],
        ),
        (
            "corner-radius",
            "圆角",
            &["Button", "TextInput", "TimePicker", "Frame"][..],
        ),
        (
            "padding",
            "内容边距",
            &["Label", "Button", "TextInput", "TimePicker", "Frame"][..],
        ),
        ("hover-background", "悬停背景", &["Button"][..]),
        ("hover-color", "悬停文字", &["Button"][..]),
        ("focus-background", "聚焦背景", &["Button"][..]),
        ("pressed-background", "按下背景", &["Button"][..]),
        (
            "focus-border-color",
            "聚焦边框",
            &["TextInput", "TimePicker"][..],
        ),
        (
            "placeholder-color",
            "占位颜色",
            &["TextInput", "TimePicker"][..],
        ),
        ("background-hover", "悬停背景", &["TextInput"][..]),
        ("background-focus", "聚焦背景", &["TextInput"][..]),
        ("background-disabled", "禁用背景", &["TextInput"][..]),
        ("background-read-only", "只读背景", &["TextInput"][..]),
        ("border-disabled", "禁用边框", &["TextInput"][..]),
        ("text-disabled", "禁用文字", &["TextInput"][..]),
        ("text-read-only", "只读文字", &["TextInput"][..]),
        ("shadow-color", "阴影颜色", &["Frame"][..]),
        ("shadow-offset", "阴影偏移", &["Frame"][..]),
        ("shadow-blur", "阴影模糊", &["Frame"][..]),
        ("shadow-spread", "阴影扩散", &["Frame"][..]),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags,
            choices: &[],
            default: "",
            text: false,
        });
    }
    definitions
}

fn attribute_fields(
    document: &LayoutDocument,
    selected: UiNodeId,
    selected_nodes: &[UiNodeId],
    registry: &eui::WidgetFactoryRegistry,
) -> Vec<UiInspectorFieldSpec> {
    use UiInspectorValueSource as Source;
    let targets = if selected_nodes.is_empty() {
        vec![selected]
    } else {
        selected_nodes.to_vec()
    };
    let styles = eui::StyleSheet::parse(&document.stylesheet).ok();
    let mut rows = Vec::new();
    for definition in attribute_definitions() {
        let mut values = Vec::new();
        for id in &targets {
            let Some(node) = document.nodes.get(id) else {
                values.clear();
                break;
            };
            let Some(descriptor) = registry.descriptor(&node.tag) else {
                values.clear();
                break;
            };
            let supported_styles = registry
                .supported_style_fields(&node.tag)
                .unwrap_or_default();
            if !definition.tags.contains(&node.tag.as_str())
                || (!descriptor
                    .properties
                    .iter()
                    .any(|key| key == definition.key)
                    && !supported_styles.iter().any(|key| key == definition.key))
            {
                values.clear();
                break;
            }
            let own = node.attributes.get(definition.key);
            let css = if supported_styles.iter().any(|key| key == definition.key) {
                styles
                    .as_ref()
                    .and_then(|sheet| {
                        let mut attributes = node.attributes.clone();
                        attributes.insert("id".into(), node.name.clone());
                        sheet
                            .resolve(&eui::UiElement {
                                source_key: None,
                                tag: node.tag.clone(),
                                attributes,
                                children: Vec::new(),
                                text: node.text.clone(),
                            })
                            .ok()
                    })
                    .map(|style| style.source(definition.key))
            } else {
                None
            };
            let (value, source) = if let Some(value) = own {
                (
                    value.clone(),
                    if matches!(
                        eui::declarative::StyleSource::parse(value),
                        eui::declarative::StyleSource::ThemeToken(_)
                    ) && !definition.text
                    {
                        Source::Token
                    } else {
                        Source::Literal
                    },
                )
            } else {
                match css {
                    Some(eui::declarative::StyleSource::Literal(value)) => {
                        (value, Source::CssLiteral)
                    }
                    Some(eui::declarative::StyleSource::ThemeToken(key)) => {
                        (format!("token({key})"), Source::CssToken)
                    }
                    _ => (definition.default.into(), Source::Default),
                }
            };
            values.push((value, source, own.is_some()));
        }
        if values.len() != targets.len() {
            continue;
        }
        let mixed = values.iter().any(|value| value.0 != values[0].0);
        let sources_mixed = values
            .iter()
            .any(|value| value.1 != values[0].1 || value.2 != values[0].2);
        let value = if mixed {
            "多个值".into()
        } else {
            values[0].0.clone()
        };
        let source = if mixed || sources_mixed {
            Source::Mixed
        } else {
            values[0].1.clone()
        };
        let mut row = field(
            format!("attribute.{}", definition.key),
            definition.label,
            value,
            if is_color_attribute(definition.key) {
                UiInspectorEditorKind::Color
            } else if definition.choices.is_empty() {
                UiInspectorEditorKind::Text
            } else {
                UiInspectorEditorKind::Choice
            },
        );
        row.mixed = mixed;
        row.attribute = Some(UiInspectorAttribute {
            source,
            resettable: values.iter().any(|value| value.2),
            choices: definition
                .choices
                .iter()
                .map(|(value, label)| ((*value).into(), (*label).into()))
                .collect(),
            literal_text: definition.text,
        });
        rows.push(row);
    }
    if !rows.is_empty() {
        rows.insert(
            0,
            field(
                "attribute.section",
                "控件配置与外观",
                "",
                UiInspectorEditorKind::Heading,
            ),
        );
    }
    rows
}

pub(super) fn is_color_attribute(key: &str) -> bool {
    key.contains("color")
        || matches!(
            key,
            "background"
                | "hover-background"
                | "focus-background"
                | "pressed-background"
                | "background-hover"
                | "background-focus"
                | "background-disabled"
                | "background-read-only"
                | "border-disabled"
                | "text-disabled"
                | "text-read-only"
        )
}

pub fn attribute_is_supported(registry: &eui::WidgetFactoryRegistry, tag: &str, key: &str) -> bool {
    attribute_definitions()
        .into_iter()
        .any(|definition| definition.key == key && definition.tags.contains(&tag))
        && registry.descriptor(tag).is_some_and(|descriptor| {
            descriptor.properties.iter().any(|value| value == key)
                || registry
                    .supported_style_fields(tag)
                    .is_some_and(|fields| fields.iter().any(|value| value == key))
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn switch_registered_attributes_project_literal_content_and_reset_sources() {
        use super::*;
        use ui_editor::layout_document::UiLayoutNode;
        let mut node = UiLayoutNode::new("Switch");
        node.attributes
            .insert("checked-text".into(), "  多个值  ".into());
        node.attributes.insert("size".into(), "small".into());
        let document = LayoutDocument::new("Switch inspector", node);
        let rows = project_inspector_fields(&document, Some(document.root), &[], false);
        for key in [
            "checked",
            "disabled",
            "loading",
            "read-only",
            "size",
            "checked-text",
            "unchecked-text",
            "checked-icon",
            "unchecked-icon",
            "semantics-label",
            "on-color",
            "off-color",
            "font-size",
            "disabled-opacity",
        ] {
            assert!(
                rows.iter().any(|row| row.key == format!("attribute.{key}")),
                "missing {key}"
            );
        }
        let text = rows
            .iter()
            .find(|row| row.key == "attribute.checked-text")
            .unwrap();
        assert_eq!(text.value, "  多个值  ");
        let text = text.attribute.as_ref().unwrap();
        assert!(text.literal_text && text.resettable);
        assert_eq!(text.source, UiInspectorValueSource::Literal);
        let size = rows.iter().find(|row| row.key == "attribute.size").unwrap();
        assert_eq!(size.value, "small");
        assert!(
            size.attribute
                .as_ref()
                .unwrap()
                .choices
                .iter()
                .any(|(key, _)| key == "medium")
        );
        let registry = eui::WidgetFactoryRegistry::new();
        assert!(!attribute_is_supported(&registry, "Switch", "bind"));
        assert!(!attribute_is_supported(&registry, "Switch", "width"));
        assert!(!attribute_is_supported(&registry, "Label", "size"));
    }

    #[test]
    fn selected_anchor_glyph_follows_anchor_values_including_custom_stretch() {
        use super::*;
        let mut slot = StoredSlot::from_eui(eui::layout::AnchorSlot::default());
        assert_eq!(anchor_preset_name(slot), "左上");
        if let StoredSlot::Anchor { x, y, .. } = &mut slot {
            *x = StoredAnchorAxis::Point {
                at: 0.5,
                offset: 20.,
            };
            *y = StoredAnchorAxis::Point {
                at: 0.5,
                offset: -30.,
            };
        }
        assert_eq!(anchor_preset_name(slot), "居中");
        if let StoredSlot::Anchor { x, .. } = &mut slot {
            *x = StoredAnchorAxis::Stretch {
                min: 0.,
                max: 1.,
                start_inset: 3.,
                end_inset: 7.,
            };
        }
        assert_eq!(anchor_preset_name(slot), "横拉伸");
        if let StoredSlot::Anchor {
            x: StoredAnchorAxis::Stretch { min, .. },
            ..
        } = &mut slot
        {
            *min = 0.2;
        }
        assert_eq!(anchor_preset_name(slot), "自定义");
        let mut different = slot;
        if let StoredSlot::Anchor {
            x: StoredAnchorAxis::Stretch { min, .. },
            ..
        } = &mut different
        {
            *min = 0.3;
        }
        assert!(!same_anchor_pattern(slot, different));
        assert!(same_anchor_pattern(slot, slot));
    }

    use super::*;
    use ui_editor::layout_document::{ChildLink, StoredAlign, StoredItemLayout, UiLayoutNode};

    #[test]
    fn time_picker_inspector_uses_registered_functional_and_enum_fields() {
        let registry = eui::WidgetFactoryRegistry::new();
        let document = LayoutDocument::new("TimePicker Inspector", UiLayoutNode::new("TimePicker"));
        let rows = project_inspector_fields(&document, Some(document.root), &[document.root], true);
        for key in [
            "size",
            "variant",
            "status",
            "placement",
            "value",
            "format",
            "minute-step",
            "disabled-hours",
            "need-confirm",
            "input-read-only",
            "change-on-scroll",
            "hide-disabled-options",
            "prefix-icon",
        ] {
            assert!(
                attribute_is_supported(&registry, "TimePicker", key),
                "{key}"
            );
            assert!(
                rows.iter().any(|row| row.key == format!("attribute.{key}")),
                "missing Inspector {key}"
            );
        }
        assert_eq!(
            rows.iter()
                .map(|row| &row.key)
                .collect::<BTreeSet<_>>()
                .len(),
            rows.len()
        );
        for key in ["width", "height", "min", "max"] {
            assert!(!attribute_is_supported(&registry, "TimePicker", key));
        }
    }

    #[test]
    fn root_has_no_slot_and_child_field_keys_are_unique() {
        let mut document = LayoutDocument::new("Inspector", UiLayoutNode::new("OverlayPanel"));
        let root = document.root;
        let root_fields = project_inspector_fields(&document, Some(root), &[root], true);
        assert!(!root_fields.iter().any(|row| row.key.starts_with("slot.")));
        let button = UiLayoutNode::new("Button");
        let child = button.id;
        document.nodes.insert(child, button);
        document
            .nodes
            .get_mut(&root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                },
            });
        let rows = project_inspector_fields(&document, Some(child), &[child], true);
        assert_eq!(
            rows.iter()
                .map(|row| &row.key)
                .collect::<BTreeSet<_>>()
                .len(),
            rows.len()
        );
        assert!(
            rows.iter()
                .any(|row| row.key == "widget.visible"
                    && row.editor == UiInspectorEditorKind::Boolean)
        );
        assert!(rows.iter().any(|row| row.key == "slot.overlay.horizontal"
            && row.editor == UiInspectorEditorKind::Alignment));
    }

    #[test]
    fn multi_selection_compares_slot_values_by_key_without_editing_node_properties() {
        let mut document = LayoutDocument::new("Multi", UiLayoutNode::new("OverlayPanel"));
        let root = document.root;
        let mut ids = Vec::new();
        for margin in [0., 10.] {
            let button = UiLayoutNode::new("Button");
            let id = button.id;
            document.nodes.insert(id, button);
            document
                .nodes
                .get_mut(&root)
                .unwrap()
                .children
                .push(ChildLink {
                    public_slot: None,
                    child: id,
                    slot: StoredSlot::Overlay {
                        item: StoredItemLayout {
                            margin: [margin, 0., 0., 0.],
                            ..Default::default()
                        },
                        horizontal: StoredAlign::Start,
                        vertical: StoredAlign::Start,
                    },
                });
            ids.push(id);
        }
        let rows = project_inspector_fields(&document, Some(ids[0]), &ids, true);
        assert!(!rows.iter().any(|row| row.key == "widget.name"));
        assert_eq!(
            rows.iter()
                .find(|row| row.key == "slot.item.margin.left")
                .unwrap()
                .value,
            "多个值"
        );
        assert!(rows.iter().any(|row| row.key == "slot.overlay.horizontal"));
    }
}
