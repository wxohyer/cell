//! 从唯一作者文档生成类型化、只读的 UI 属性字段投影。
//! 控件身份、焦点和编辑租约由已挂载的前端视图管理。
use eui::WidgetDescriptor;

use ui_editor::{
    UiNodeId,
    layout_document::{LayoutDocument, StoredAnchorAxis, StoredSlot},
    slot_inspector::{SlotFieldEditorKind, slot_field_keys, slot_field_spec},
};

pub(super) const RENDER_SURFACE_FIELD: &str = "attribute.render-surface";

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
    Alignment(eui_components::AlignmentAxis),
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

#[cfg(test)]
fn project_inspector_fields(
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

/// 从作者文档读取完整字段，供快照和字段规则验证使用。
pub fn project_inspector_fields_with_registry(
    document: &LayoutDocument,
    selected: Option<UiNodeId>,
    selected_nodes: &[UiNodeId],
    preset_keep_rect: bool,
    registry: &eui::WidgetFactoryRegistry,
) -> Vec<UiInspectorFieldSpec> {
    let Some(selected) = selected else {
        return Vec::new();
    };
    let stylesheet = eui::StyleSheet::parse(&document.stylesheet).ok();
    InspectorFields {
        document,
        selected,
        selected_nodes,
        preset_keep_rect,
        registry,
        stylesheet: stylesheet.as_ref(),
        slot: |id| document.layout(id).copied(),
        parent: |id| document.parent_of(id),
    }
    .all(true)
}

pub(super) struct InspectorFields<'a, F, P> {
    pub document: &'a LayoutDocument,
    pub selected: UiNodeId,
    pub selected_nodes: &'a [UiNodeId],
    pub preset_keep_rect: bool,
    pub registry: &'a eui::WidgetFactoryRegistry,
    pub stylesheet: Option<&'a eui::StyleSheet>,
    pub slot: F,
    pub parent: P,
}

impl<F: Fn(UiNodeId) -> Option<StoredSlot>, P: Fn(UiNodeId) -> Option<UiNodeId>>
    InspectorFields<'_, F, P>
{
    fn targets(&self) -> &[UiNodeId] {
        if self.selected_nodes.is_empty() {
            std::slice::from_ref(&self.selected)
        } else {
            self.selected_nodes
        }
    }

    pub fn all(&self, values: bool) -> Vec<UiInspectorFieldSpec> {
        let mut rows: Vec<_> = [
            "widget.name",
            "widget.text",
            "widget.visible",
            "widget.parent",
            "widget.reparent_rule",
            "container.cell_size",
            "container.columns",
        ]
        .into_iter()
        .filter_map(|key| self.field(key, values))
        .collect();
        let attrs = attribute_definitions()
            .iter()
            .filter(|definition| definition.key != WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE)
            .filter_map(|definition| self.attribute(definition, values))
            .collect::<Vec<_>>();
        if !attrs.is_empty() {
            rows.push(field(
                "attribute.section",
                "控件配置与外观",
                "",
                UiInspectorEditorKind::Heading,
            ));
            rows.extend(attrs);
        }
        rows.extend(self.field(RENDER_SURFACE_FIELD, values));
        let Some(slot) = (self.slot)(self.selected) else {
            return rows;
        };
        rows.extend(
            ["slot.section", "anchor.preset", "anchor.preset_mode"]
                .into_iter()
                .filter_map(|key| self.field(key, values)),
        );
        let mut slot_fields = slot_field_keys(slot)
            .filter_map(|key| self.slot_field(slot, key, values))
            .collect::<Vec<_>>();
        if matches!(slot, StoredSlot::Overlay { .. }) {
            slot_fields.sort_by_key(|field| match field.key.as_str() {
                "slot.overlay.horizontal" => 0,
                "slot.overlay.vertical" => 1,
                _ => 2,
            });
        }
        rows.extend(slot_fields);
        rows.extend(
            ["slot.layout_tool", "slot.width_unit", "slot.height_unit"]
                .into_iter()
                .filter_map(|key| self.field(key, values)),
        );
        rows
    }

    pub fn field(&self, key: &str, values: bool) -> Option<UiInspectorFieldSpec> {
        use UiInspectorEditorKind as Editor;
        let node = self.document.nodes.get(&self.selected)?;
        let single = self.targets().len() == 1;
        if key == "attribute.section" {
            return Some(field(key, "控件配置与外观", "", Editor::Heading));
        }
        if let Some(attribute) = key.strip_prefix("attribute.") {
            return attribute_definitions()
                .iter()
                .filter(|definition| definition.key == attribute)
                .find_map(|definition| self.attribute(definition, values));
        }
        if key.starts_with("slot.") || key.starts_with("anchor.") {
            let slot = (self.slot)(self.selected)?;
            let all_anchor = || {
                self.targets()
                    .iter()
                    .all(|&id| matches!((self.slot)(id), Some(StoredSlot::Anchor { .. })))
            };
            let all_item = || {
                self.targets()
                    .iter()
                    .all(|&id| (self.slot)(id).and_then(|slot| slot.item()).is_some())
            };
            return match key {
                "slot.section" => {
                    let mut parent_types = self.targets().iter().filter_map(|&id| {
                        let parent = (self.parent)(id)?;
                        self.document
                            .nodes
                            .get(&parent)
                            .map(|node| node.tag.as_str())
                    });
                    let parent = parent_types.next().unwrap_or("多个父容器");
                    let parent = if parent_types.all(|tag| tag == parent) {
                        parent
                    } else {
                        "多个父容器"
                    };
                    Some(field(key, format!("Slot（{parent}）"), "", Editor::Heading))
                }
                "anchor.preset_mode" if all_anchor() => Some(field(
                    key,
                    "预设模式",
                    if self.preset_keep_rect {
                        "保持矩形 · 点击切换"
                    } else {
                        "重置偏移 · 点击切换"
                    },
                    Editor::Toggle,
                )),
                "anchor.preset" if all_anchor() => Some(field(
                    key,
                    "锚点预设",
                    if !values {
                        ""
                    } else if self.targets().iter().all(|&id| {
                        (self.slot)(id).is_some_and(|other| same_anchor_pattern(other, slot))
                    }) {
                        anchor_preset_name(slot)
                    } else {
                        "多个值"
                    },
                    Editor::AnchorPreset,
                )),
                "slot.layout_tool"
                    if !all_anchor() && !matches!(slot, StoredSlot::Canvas { .. }) =>
                {
                    Some(field(
                        key,
                        "布局工具",
                        match slot {
                            StoredSlot::Grid { .. } => "网格位置由行列控制；画布支持尺寸调整",
                            StoredSlot::Dock { .. } => "停靠位置由区域控制；画布支持内容尺寸调整",
                            StoredSlot::Wrap { .. } => "位置由自动换行决定；画布支持尺寸调整",
                            _ => "锚点预设仅支持 Anchor 父容器",
                        },
                        Editor::ReadOnly,
                    ))
                }
                "slot.width_unit" | "slot.height_unit" if all_item() => Some(field(
                    key,
                    if key == "slot.width_unit" {
                        "宽度单位"
                    } else {
                        "高度单位"
                    },
                    "输入 px / % 保持尺寸；Auto 重置",
                    Editor::Unit,
                )),
                key => self.slot_field(slot, key.strip_prefix("slot.")?, values),
            };
        }
        if !single {
            return None;
        }
        let text = |value: &str| {
            if values {
                value.to_owned()
            } else {
                String::new()
            }
        };
        Some(match key {
            "widget.name" => field(key, "名称", text(&node.name), Editor::Text),
            "widget.text" if node.tag == "MathFormula" => {
                field(key, "公式源码", text(&node.text), Editor::Formula)
            }
            "widget.text" => field(key, "文本", text(&node.text), Editor::Text),
            "widget.visible" => field(
                key,
                "可见",
                if values {
                    node.visible.to_string()
                } else {
                    String::new()
                },
                Editor::Boolean,
            ),
            "widget.parent" => field(
                key,
                "父容器",
                text(&self.document.nodes.get(&(self.parent)(node.id)?)?.name),
                Editor::Text,
            ),
            "widget.reparent_rule" if (self.parent)(node.id).is_some() => {
                field(key, "移入规则", "唯一名称 · 重置布局", Editor::ReadOnly)
            }
            "container.cell_size"
                if matches!(node.tag.as_str(), "GridPanel" | "UniformGridPanel") =>
            {
                field(
                    key,
                    "单元尺寸",
                    text(
                        node.attributes
                            .get("cell-size")
                            .map_or("Auto", String::as_str),
                    ),
                    Editor::Text,
                )
            }
            "container.columns" if node.tag == "UniformGridPanel" => field(
                key,
                "容器列数",
                text(node.attributes.get("columns").map_or("1", String::as_str)),
                Editor::Number,
            ),
            _ => return None,
        })
    }

    fn alignment_axis(&self, key: &str) -> eui_components::AlignmentAxis {
        use eui::SlotParentKind;
        use eui_components::AlignmentAxis::{Cross, Horizontal, Vertical};
        if key != "linear.cross_align" {
            return if key.ends_with(".vertical") {
                Vertical
            } else {
                Horizontal
            };
        }
        let mut directions = self.targets().iter().map(|&target| {
            let parent = self.document.node((self.parent)(target)?)?;
            match self.registry.layout_descriptor(&parent.tag)?.child_slot {
                SlotParentKind::HorizontalLinear => Some(Vertical),
                SlotParentKind::VerticalLinear => Some(Horizontal),
                _ => None,
            }
        });
        match directions.next().flatten() {
            Some(axis) if directions.all(|other| other == Some(axis)) => axis,
            _ => Cross,
        }
    }

    fn slot_field(
        &self,
        slot: StoredSlot,
        key: &str,
        values: bool,
    ) -> Option<UiInspectorFieldSpec> {
        use UiInspectorEditorKind as Editor;
        let spec = slot_field_spec(slot, key, values)?;
        let mut mixed = false;
        if self.targets().len() > 1 {
            for &id in self.targets() {
                if id != self.selected {
                    let other = slot_field_spec((self.slot)(id)?, key, values)?;
                    mixed |= other.value != spec.value;
                }
            }
        }
        let mut row = field(
            format!("slot.{key}"),
            match key {
                "item.margin.left" => "左".into(),
                "item.margin.top" => "上".into(),
                "item.margin.right" => "右".into(),
                "item.margin.bottom" => "下".into(),
                _ => spec.label,
            },
            if mixed {
                "多个值".into()
            } else {
                spec.value
            },
            match spec.editor {
                SlotFieldEditorKind::ReadOnly => Editor::ReadOnly,
                SlotFieldEditorKind::Boolean => Editor::Boolean,
                SlotFieldEditorKind::Length => Editor::Length,
                SlotFieldEditorKind::Float | SlotFieldEditorKind::Integer => Editor::Number,
                SlotFieldEditorKind::Alignment => Editor::Alignment(self.alignment_axis(key)),
                SlotFieldEditorKind::DockRegion => Editor::DockRegion,
                SlotFieldEditorKind::DockSize => Editor::DockSize,
                SlotFieldEditorKind::Insets => Editor::Text,
            },
        );
        row.mixed = mixed;
        Some(row)
    }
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

/// 可开放属性的静态展示白名单，描述适用标签、选项与默认提示；真实校验仍使用控件注册表。
struct AttributeDefinition {
    key: &'static str,
    label: &'static str,
    tags: &'static [&'static str],
    choices: &'static [(&'static str, &'static str)],
    default: &'static str,
    text: bool,
}

fn attribute_definitions() -> &'static [AttributeDefinition] {
    static DEFINITIONS: std::sync::OnceLock<Vec<AttributeDefinition>> = std::sync::OnceLock::new();
    DEFINITIONS.get_or_init(build_attribute_definitions)
}

fn build_attribute_definitions() -> Vec<AttributeDefinition> {
    let mut definitions = vec![
        AttributeDefinition {
            key: WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE,
            label: "离屏表面",
            tags: &[],
            choices: &[("direct", "关闭"), ("cached", "开启")],
            default: "direct",
            text: false,
        },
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
    for (key, label, choices, default, text) in [
        (
            "enabled",
            "启用流光",
            &[("false", "否"), ("true", "是")][..],
            "true",
            false,
        ),
        (
            "hover-only",
            "仅悬停显示",
            &[("false", "否"), ("true", "是")][..],
            "false",
            false,
        ),
        ("count", "流光数量", &[][..], "1", false),
        ("duration", "循环周期(秒)", &[][..], "6", false),
        ("size", "流光长度", &[][..], "100", false),
        ("line-width", "线条宽度", &[][..], "2", false),
        ("outset", "外扩距离", &[][..], "inherit", false),
        ("border-radius", "圆角半径", &[][..], "inherit", false),
        ("color", "流光颜色", &[][..], "", false),
        ("color-gradient", "流光渐变", &[][..], "", true),
    ] {
        definitions.push(AttributeDefinition {
            key,
            label,
            tags: &["BorderBeam"],
            choices,
            default,
            text,
        });
    }
    definitions
}

impl<F: Fn(UiNodeId) -> Option<StoredSlot>, P: Fn(UiNodeId) -> Option<UiNodeId>>
    InspectorFields<'_, F, P>
{
    fn attribute(
        &self,
        definition: &AttributeDefinition,
        project_value: bool,
    ) -> Option<UiInspectorFieldSpec> {
        use UiInspectorEditorKind as Editor;
        use UiInspectorValueSource as Source;
        let mut values = Vec::new();
        let mut styles = None;
        for id in self.targets() {
            let node = self.document.nodes.get(id)?;
            if !definition.supports(self.registry, &node.tag) {
                return None;
            }
            if !project_value {
                continue;
            }
            let own = node.attributes.get(definition.key);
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
                let styled = self
                    .registry
                    .supported_style_field_names(&node.tag)
                    .is_some_and(|mut fields| fields.any(|key| key == definition.key));
                let css = styled
                    .then(|| {
                        let sheet = self.stylesheet.or_else(|| {
                            styles
                                .get_or_insert_with(|| {
                                    eui::StyleSheet::parse(&self.document.stylesheet).ok()
                                })
                                .as_ref()
                        })?;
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
                            .map(|style| style.source(definition.key))
                    })
                    .flatten();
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
        let mut row = field(
            format!("attribute.{}", definition.key),
            definition.label,
            "",
            if is_color_attribute(definition.key) {
                Editor::Color
            } else if definition.choices.is_empty() {
                Editor::Text
            } else {
                Editor::Choice
            },
        );
        let mut source = Source::Default;
        if let Some(first) = values.first() {
            row.mixed = values.iter().any(|value| value.0 != first.0);
            let sources_mixed = values
                .iter()
                .any(|value| value.1 != first.1 || value.2 != first.2);
            row.value = if row.mixed {
                "多个值".into()
            } else {
                first.0.clone()
            };
            source = if row.mixed || sources_mixed {
                Source::Mixed
            } else {
                first.1.clone()
            };
        }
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
        Some(row)
    }
}

pub(super) fn is_color_attribute(key: &str) -> bool {
    if key == "color-gradient" {
        return false;
    }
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

impl AttributeDefinition {
    fn supports(&self, registry: &eui::WidgetFactoryRegistry, tag: &str) -> bool {
        let Some(descriptor) = registry.descriptor_ref(tag) else {
            return false;
        };
        if self.key == WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE {
            return descriptor.supports_render_surface();
        }
        self.tags.contains(&tag)
            && (descriptor.properties.iter().any(|value| value == self.key)
                || registry
                    .supported_style_field_names(tag)
                    .is_some_and(|mut fields| fields.any(|value| value == self.key)))
    }
}

pub fn attribute_is_supported(registry: &eui::WidgetFactoryRegistry, tag: &str, key: &str) -> bool {
    attribute_definitions()
        .iter()
        .any(|definition| definition.key == key && definition.supports(registry, tag))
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
        use ui_editor::layout_document::EuiSlotExt;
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
    use std::collections::BTreeSet;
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
            && row.editor
                == UiInspectorEditorKind::Alignment(eui_components::AlignmentAxis::Horizontal)));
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

    #[test]
    fn canvas_child_inspector_projects_position_size_and_z_index_fields() {
        let mut document = LayoutDocument::new("CanvasInspector", UiLayoutNode::new("Canvas"));
        let root = document.root;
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
                slot: StoredSlot::Canvas {
                    x: 32.0,
                    y: 48.0,
                    width: ui_editor::layout_document::StoredLength::Pixels(160.0),
                    height: ui_editor::layout_document::StoredLength::Pixels(44.0),
                    z_index: 5,
                },
            });
        let rows = project_inspector_fields(&document, Some(child), &[child], true);
        let slot_keys: Vec<_> = rows
            .iter()
            .filter(|row| row.key.starts_with("slot."))
            .map(|row| row.key.as_str())
            .collect();
        assert_eq!(
            slot_keys,
            vec![
                "slot.section",
                "slot.canvas.x",
                "slot.canvas.y",
                "slot.canvas.width",
                "slot.canvas.height",
                "slot.canvas.z_index",
            ]
        );
        assert_eq!(
            rows.iter()
                .find(|row| row.key == "slot.canvas.x")
                .unwrap()
                .value,
            "32"
        );
        assert_eq!(
            rows.iter()
                .find(|row| row.key == "slot.canvas.width")
                .unwrap()
                .value,
            "160px"
        );
        assert_eq!(
            rows.iter()
                .find(|row| row.key == "slot.canvas.z_index")
                .unwrap()
                .value,
            "5"
        );
    }
}
