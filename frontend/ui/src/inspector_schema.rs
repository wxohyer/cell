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
    FontFamily,
    Segmented,
    Boolean,
    Number,
    Length,
    Alignment(eui_components::AlignmentAxis),
    DockRegion,
    DockSize,
    AnchorPreset,
    Unit,
    Toggle,
    Vector4,
    Vector2,
    IconRef,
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

#[derive(Clone, Debug, PartialEq)]
/// 单个属性行的只读展示描述；字段键由前端映射到现有领域编辑入口。
/// 数值边界来自描述符元数据（`meta_for`），供滑杆/数值行取 bounds，
/// 不再按字段名查表。含 `f64`，故只有 `PartialEq`。
pub struct UiInspectorFieldSpec {
    pub choices: Vec<(String, String)>,
    pub key: String,
    pub label: String,
    pub value: String,
    pub editor: UiInspectorEditorKind,
    pub attribute: Option<UiInspectorAttribute>,
    pub mixed: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub tooltip: Option<String>,
    /// 非 attribute 字段的重置目标值；attribute 字段重置是删覆盖，不用此值。
    pub default_value: Option<String>,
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
        min: None,
        max: None,
        step: None,
        unit: None,
        tooltip: None,
        default_value: None,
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
        let attrs = self
            .document
            .nodes
            .get(&self.selected)
            .map(|node| {
                ui_editor::property_discovery::allowed_property_specs(self.registry, &node.tag)
                    .into_iter()
                    .filter(|spec| {
                        spec.key != WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE
                            && !is_basic_container_attribute(&node.tag, &spec.key)
                    })
                    .filter_map(|spec| self.attribute(&spec, values))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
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
            if is_basic_container_attribute(&node.tag, attribute) {
                return None;
            }
            return ui_editor::property_discovery::allowed_property_specs(self.registry, &node.tag)
                .into_iter()
                .find(|spec| spec.key == attribute)
                .and_then(|spec| self.attribute(&spec, values));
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
                    "px/% 保持，Auto 重置",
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
        let mut row = match key {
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
            "widget.parent" => {
                // 节点引用选择器：列出可接收子节点的容器（排除自身与后代，
                // 避免成环），值仍是唯一名称，与 reparent 提交语义一致。
                let mut excluded = std::collections::BTreeSet::from([node.id]);
                let mut stack = vec![node.id];
                while let Some(id) = stack.pop() {
                    if let Some(current) = self.document.nodes.get(&id) {
                        for link in &current.children {
                            if excluded.insert(link.child) {
                                stack.push(link.child);
                            }
                        }
                    }
                }
                let mut row = field(
                    key,
                    "父容器",
                    text(&self.document.nodes.get(&(self.parent)(node.id)?)?.name),
                    Editor::Choice,
                );
                row.choices = self
                    .document
                    .nodes
                    .values()
                    .filter(|candidate| {
                        !excluded.contains(&candidate.id)
                            && self.registry.descriptor_ref(&candidate.tag).is_some_and(
                                |descriptor| {
                                    descriptor.child_policy != eui::WidgetChildPolicy::None
                                },
                            )
                    })
                    .map(|candidate| {
                        (
                            candidate.name.clone(),
                            format!("{}（{}）", candidate.name, candidate.tag),
                        )
                    })
                    .collect();
                row
            }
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
        };
        row.default_value = match key {
            "widget.visible" => Some("true".into()),
            "widget.text" => Some(String::new()),
            "container.cell_size" => Some("Auto".into()),
            "container.columns" => Some("1".into()),
            _ => None,
        };
        Some(row)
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
        row.default_value = Some(spec.default_value);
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

fn is_basic_container_attribute(tag: &str, key: &str) -> bool {
    (matches!(tag, "GridPanel" | "UniformGridPanel") && key == "cell-size")
        || (tag == "UniformGridPanel" && key == "columns")
}

fn attribute_label<'a>(tag: &str, key: &'a str) -> &'a str {
    match (tag, key) {
        (_, WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE) => "离屏表面",
        ("Visibility", "state") => "可见状态",
        ("SizeBox", "width") => "宽度",
        ("SizeBox", "height") => "高度",
        ("SizeBox", "min-width") => "最小宽度",
        ("SizeBox", "min-height") => "最小高度",
        ("SizeBox", "max-width") => "最大宽度",
        ("SizeBox", "max-height") => "最大高度",
        ("Plot", "x-min") => "X 最小值",
        ("Plot", "x-max") => "X 最大值",
        ("Plot", "y-min") => "Y 最小值",
        ("Plot", "y-max") => "Y 最大值",
        ("Plot", "pan-axes") => "平移轴",
        ("Plot", "zoom-axes") => "缩放轴",
        ("Plot", "tick-placement") => "刻度位置",
        ("Plot", "equal-units") => "等比例坐标",
        ("MathFormula", "math-style") => "数学样式",
        ("MathFormula", "formula-align") => "公式对齐",
        ("MathFormula", "semantics-label") => "无障碍说明",
        ("Button", "enabled") => "启用",
        ("Button", "type") => "按钮类型",
        ("Button", "icon-ref") => "图标",
        ("Switch", "size") => "开关尺寸",
        ("Switch", "checked") => "开启",
        ("Switch", "loading") => "加载中",
        ("Switch", "checked-text") => "开启文字",
        ("Switch", "unchecked-text") => "关闭文字",
        ("Switch", "checked-icon") => "开启图标",
        ("Switch", "unchecked-icon") => "关闭图标",
        ("Switch", "semantics-label") => "辅助功能名称",
        ("Switch", "font-size") => "开关字号",
        ("Switch", "color") => "开关文字颜色",
        ("Switch", "on-color") => "开启背景",
        ("Switch", "off-color") => "关闭背景",
        ("Switch", "knob-color") => "关闭滑块颜色",
        ("Switch", "knob-on-color") => "开启滑块颜色",
        ("Switch", "knob-size") => "滑块尺寸",
        ("Switch", "knob-margin") => "滑块留边",
        ("Switch", "content-margin") => "内容留边",
        ("Switch", "content-gap") => "图文间距",
        ("Switch", "icon-size") => "图标尺寸",
        ("Switch", "disabled-opacity") => "禁用透明度",
        ("Switch", "focus-ring-color") => "聚焦环颜色",
        ("Switch", "focus-ring-width") => "聚焦环宽度",
        ("Switch", "focus-ring-gap") => "聚焦环留边",
        ("TimePicker", "size") => "时间框尺寸",
        ("TimePicker", "variant") => "时间框形态",
        ("TimePicker", "status") => "时间框状态",
        ("TimePicker", "placement") => "面板方位",
        ("TimePicker", "use-12-hours") => "十二小时制",
        ("TimePicker", "allow-clear") => "允许清除",
        ("TimePicker", "show-now") => "显示此刻",
        ("TimePicker", "need-confirm") => "需要确认",
        ("TimePicker", "open") => "展开面板",
        ("TimePicker", "input-read-only") => "只读时间输入",
        ("TimePicker", "change-on-scroll") => "滚动选择",
        ("TimePicker", "hide-disabled-options") => "隐藏禁用项",
        ("TimePicker", "value") => "时间值",
        ("TimePicker", "format") => "显示格式",
        ("TimePicker", "hour-step") => "小时步长",
        ("TimePicker", "minute-step") => "分钟步长",
        ("TimePicker", "second-step") => "秒钟步长",
        ("TimePicker", "disabled-hours") => "禁用小时",
        ("TimePicker", "disabled-minutes") => "禁用分钟",
        ("TimePicker", "disabled-seconds") => "禁用秒钟",
        ("TimePicker", "prefix") => "前缀文字",
        ("ProgressBar", "type") => "进度类型",
        ("ProgressBar", "status") => "进度状态",
        ("ProgressBar", "size") => "进度尺寸",
        ("ProgressBar", "value") => "当前值",
        ("ProgressBar", "min") => "最小值",
        ("ProgressBar", "max") => "最大值",
        ("ProgressBar", "show-info") => "显示信息",
        ("ProgressBar", "show-value") => "显示数值",
        ("ProgressBar", "info-text") => "自定义信息",
        ("ProgressBar", "info-placement") => "信息位置",
        ("ProgressBar", "info-align") => "信息对齐",
        ("ProgressBar", "stroke-width") => "线条粗细",
        ("ProgressBar", "stroke-linecap") => "线帽样式",
        ("ProgressBar", "stroke-color") => "进度颜色",
        ("ProgressBar", "stroke-colors") => "分段颜色",
        ("ProgressBar", "stroke-gradient") => "进度渐变",
        ("ProgressBar", "trail-color") => "轨道颜色",
        ("ProgressBar", "success-percent") => "成功进度",
        ("ProgressBar", "success-color") => "成功颜色",
        ("ProgressBar", "steps") => "分段数",
        ("ProgressBar", "step-gap") => "分段间距",
        ("ProgressBar", "gap-degree") => "缺口角度",
        ("ProgressBar", "gap-placement" | "gap-position") => "缺口方向",
        ("ProgressBar", "animate") => "动画",
        (_, "placeholder") => "占位文字",
        (_, "password") => "密码遮罩",
        (_, "disabled") => "禁用",
        (_, "read-only") => "只读",
        (_, "submit-on-blur") => "失焦提交",
        (_, "error") => "静态提示",
        (_, "multiline") => "多行输入",
        (_, "allow-clear") => "允许清除",
        (_, "show-count") => "显示计数",
        (_, "count-mode") => "计数模式",
        (_, "count-max") => "计数上限",
        (_, "max-length") => "最大长度",
        (_, "password-reveal") => "密码显隐按钮",
        (_, "password-visible") => "明文显示",
        (_, "prefix-icon") => "前缀图标",
        (_, "suffix-icon") => "后缀图标",
        (_, "size") => "尺寸",
        (_, "variant") => "形态",
        (_, "status") => "状态",
        (_, "font-weight") => "字重",
        (_, "text-align") => "文本对齐",
        (_, "font-size") => "字号",
        (_, "font-family") => "字体族",
        (_, "color") => "文字颜色",
        (_, "background") => "背景",
        (_, "border-color") => "边框颜色",
        (_, "border-width") => "边框厚度",
        (_, "corner-radius") => "圆角",
        (_, "padding") => "内容边距",
        (_, "spacing") => "子项间距",
        (_, "gap") => "子项间距",
        (_, "row-spacing") => "行间距",
        (_, "column-spacing") => "列间距",
        (_, "hover-background") => "悬停背景",
        (_, "hover-color") => "悬停文字",
        (_, "focus-background") => "聚焦背景",
        (_, "pressed-background") => "按下背景",
        (_, "focus-border-color") => "聚焦边框",
        (_, "placeholder-color") => "占位颜色",
        (_, "background-hover") => "悬停背景",
        (_, "background-focus") => "聚焦背景",
        (_, "background-disabled") => "禁用背景",
        (_, "background-read-only") => "只读背景",
        (_, "border-disabled") => "禁用边框",
        (_, "text-disabled") => "禁用文字",
        (_, "text-read-only") => "只读文字",
        (_, "shadow-color") => "阴影颜色",
        (_, "shadow-offset") => "阴影偏移",
        (_, "shadow-blur") => "阴影模糊",
        (_, "shadow-spread") => "阴影扩散",
        (_, "shadow-show-behind") => "透明区域显示阴影",
        (_, "inner-shadow-color") => "内阴影颜色",
        (_, "inner-shadow-offset") => "内阴影偏移",
        (_, "inner-shadow-blur") => "内阴影模糊",
        (_, "inner-shadow-spread") => "内阴影扩散",
        (_, "noise-mode") => "噪点模式",
        (_, "noise-size") => "噪点尺寸",
        (_, "noise-opacity") => "噪点不透明度",
        (_, "texture-type") => "纹理类型",
        (_, "texture-opacity") => "纹理不透明度",
        (_, "texture-scale") => "纹理缩放",
        (_, "texture-roughness") => "纹理粗糙度",
        (_, "layer-blur-mode") => "图层模糊模式",
        (_, "layer-blur-radius") => "图层模糊半径",
        (_, "layer-blur-start") => "图层模糊起始",
        (_, "layer-blur-end") => "图层模糊结束",
        (_, "layer-blur-angle") => "图层模糊角度",
        (_, "backdrop-blur-mode") => "背景模糊模式",
        (_, "backdrop-blur-radius") => "背景模糊半径",
        (_, "backdrop-blur-start") => "背景模糊起始",
        (_, "backdrop-blur-end") => "背景模糊结束",
        (_, "backdrop-blur-angle") => "背景模糊角度",
        (_, "backdrop-blur-saturation") => "背景模糊饱和度",
        (_, "glass-enabled") => "启用玻璃效果",
        (_, "glass-refraction") => "玻璃折射",
        (_, "glass-depth") => "玻璃深度",
        (_, "glass-dispersion") => "玻璃色散",
        (_, "glass-frost") => "玻璃磨砂",
        (_, "glass-angle") => "玻璃光晕角度",
        _ => key,
    }
}

fn choice_label(tag: &str, key: &str, value: &str) -> String {
    match (tag, key, value) {
        (_, WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE, "direct") => "关闭",
        (_, WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE, "cached") => "开启",
        (_, "noise-mode", "none") => "关闭",
        (_, "noise-mode", "mono") => "单色",
        (_, "noise-mode", "duo") => "双色",
        (_, "noise-mode", "multicolor") => "彩色",
        (_, "texture-type", "none") => "关闭",
        (_, "texture-type", "paper") => "磨砂纸",
        (_, "texture-type", "linen") => "细布纹",
        (_, "texture-type", "dots") => "点阵",
        (_, "layer-blur-mode" | "backdrop-blur-mode", "none") => "关闭",
        (_, "layer-blur-mode" | "backdrop-blur-mode", "uniform") => "均匀",
        (_, "layer-blur-mode" | "backdrop-blur-mode", "progressive") => "渐进",
        ("Visibility", "state", "visible") => "可见",
        ("Visibility", "state", "hidden") => "隐藏（占位）",
        ("Visibility", "state", "collapsed") => "折叠（不占位）",
        ("Plot", "pan-axes" | "zoom-axes", "both") => "双轴",
        ("Plot", "pan-axes" | "zoom-axes", "x") => "仅 X",
        ("Plot", "pan-axes" | "zoom-axes", "y") => "仅 Y",
        ("Plot", "pan-axes" | "zoom-axes", "none") => "锁定",
        ("Plot", "tick-placement", "frame") => "Plot 边框",
        ("Plot", "tick-placement", "axes") => "坐标轴",
        ("Plot", "equal-units", "false") => "独立刻度",
        ("Plot", "equal-units", "true") => "等比例",
        ("MathFormula", "math-style", "display") => "展示",
        ("MathFormula", "math-style", "text") => "紧凑",
        ("MathFormula", "formula-align", "start") => "起始",
        ("MathFormula", "formula-align", "center") => "居中",
        ("MathFormula", "formula-align", "end") => "末尾",
        ("Button", "type", "primary") => "主要",
        ("Button", "type", "secondary") => "次要",
        ("Button", "type", "text") => "文本",
        ("Button", "type", "dashed") => "虚线",
        ("Button", "type", "link") => "链接",
        (_, "font-weight", "medium") => "中等",
        (_, "font-weight", "bold") => "粗体",
        (_, "font-weight", "regular") => "常规",
        (_, "font-weight", "semibold") => "半粗",
        (_, "text-align", "left") => "左",
        (_, "text-align", "center") => "中",
        (_, "text-align", "right") => "右",
        ("Switch", "size", "medium") => "默认 44×22",
        ("Switch", "size", "default") => "默认",
        ("Switch", "size", "small") => "小 28×16",
        ("TimePicker" | "TextInput", "size", "small") => "小 24",
        ("TimePicker" | "TextInput", "size", "medium" | "middle") => "中 32",
        ("TimePicker" | "TextInput", "size", "large") => "大 40",
        ("TimePicker" | "TextInput", "variant", "outlined") => "描边",
        ("TimePicker" | "TextInput", "variant", "filled") => "填充",
        ("TimePicker" | "TextInput", "variant", "borderless") => "无边框",
        ("TimePicker" | "TextInput", "variant", "underlined") => "下划线",
        ("TimePicker" | "TextInput", "status", "none") => "正常",
        ("TimePicker" | "TextInput", "status", "error") => "错误",
        ("TimePicker" | "TextInput", "status", "warning") => "警告",
        ("TimePicker", "placement", "bottom-left") => "左下",
        ("TimePicker", "placement", "bottom-right") => "右下",
        ("TimePicker", "placement", "top-left") => "左上",
        ("TimePicker", "placement", "top-right") => "右上",
        ("ProgressBar", "type", "line") => "条形",
        ("ProgressBar", "type", "circle") => "环形",
        ("ProgressBar", "type", "dashboard") => "仪表盘",
        ("ProgressBar", "status", "auto") => "自动",
        ("ProgressBar", "status", "normal") => "正常",
        ("ProgressBar", "status", "active") => "进行中",
        ("ProgressBar", "status", "exception") => "异常",
        ("ProgressBar", "status", "success") => "成功",
        (_, _, "false") => "否",
        (_, _, "true") => "是",
        _ => value,
    }
    .to_owned()
}

impl<F: Fn(UiNodeId) -> Option<StoredSlot>, P: Fn(UiNodeId) -> Option<UiNodeId>>
    InspectorFields<'_, F, P>
{
    fn attribute(
        &self,
        spec: &ui_editor::property_discovery::AuthorPropertySpec,
        project_value: bool,
    ) -> Option<UiInspectorFieldSpec> {
        use UiInspectorEditorKind as Editor;
        use UiInspectorValueSource as Source;
        let selected_tag = self.document.nodes.get(&self.selected)?.tag.as_str();
        let mut values = Vec::new();
        let mut styles = None;
        for id in self.targets() {
            let node = self.document.nodes.get(id)?;
            if is_basic_container_attribute(&node.tag, &spec.key)
                || !ui_editor::property_discovery::property_is_allowed(
                    self.registry,
                    &node.tag,
                    &spec.key,
                )
            {
                return None;
            }
            if !project_value {
                continue;
            }
            let own = node.attributes.get(&spec.key);
            let (value, source) = if let Some(value) = own {
                (
                    value.clone(),
                    if matches!(
                        eui::declarative::StyleSource::parse(value),
                        eui::declarative::StyleSource::ThemeToken(_)
                    ) && !spec.literal_text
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
                    .is_some_and(|mut fields| fields.any(|key| key == spec.key));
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
                            .map(|style| style.source(&spec.key))
                    })
                    .flatten();
                match css {
                    Some(eui::declarative::StyleSource::Literal(value)) => {
                        (value, Source::CssLiteral)
                    }
                    Some(eui::declarative::StyleSource::ThemeToken(key)) => {
                        (format!("token({key})"), Source::CssToken)
                    }
                    _ => (spec.default.into(), Source::Default),
                }
            };
            values.push((value, source, own.is_some()));
        }
        // 编辑器种类由描述符元数据 kind 决定，不再按字段名猜测：
        // 布尔走开关、数值/长度走数值行（有界时滑杆）、颜色走取色器。
        let editor = if spec.kind == eui::PropertyKind::Insets
            || spec.key == "padding"
            || spec.key.ends_with("-padding")
            || spec.key == "margin"
            || spec.key.ends_with("-margin")
        {
            Editor::Vector4
        } else if spec.kind == eui::PropertyKind::Vector2 {
            Editor::Vector2
        } else if spec.kind == eui::PropertyKind::IconRef {
            Editor::IconRef
        } else if spec.key == "font-family" {
            Editor::FontFamily
        } else if spec.key == "text-align" && !spec.choices.is_empty() {
            Editor::Segmented
        } else {
            match spec.kind {
                eui::PropertyKind::Color => Editor::Color,
                eui::PropertyKind::Boolean => Editor::Boolean,
                eui::PropertyKind::Number
                | eui::PropertyKind::Integer
                | eui::PropertyKind::Length => Editor::Number,
                eui::PropertyKind::Enum if !spec.choices.is_empty() => Editor::Choice,
                _ if !spec.choices.is_empty() => Editor::Choice,
                _ => Editor::Text,
            }
        };
        let mut row = field(
            format!("attribute.{}", spec.key),
            spec.label
                .clone()
                .unwrap_or_else(|| attribute_label(selected_tag, &spec.key).to_owned()),
            "",
            editor,
        );
        row.min = spec.min;
        row.max = spec.max;
        row.step = spec.step;
        row.unit = spec.unit.clone();
        row.tooltip = spec.tooltip.clone();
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
            choices: spec
                .choices
                .iter()
                .map(|&value| {
                    (
                        value.to_owned(),
                        choice_label(selected_tag, &spec.key, value),
                    )
                })
                .collect(),
            literal_text: spec.literal_text,
        });
        Some(row)
    }
}

#[cfg(test)]
pub(super) fn is_color_attribute(key: &str) -> bool {
    ui_editor::property_discovery::is_color_property(key)
}

pub fn attribute_is_supported(registry: &eui::WidgetFactoryRegistry, tag: &str, key: &str) -> bool {
    ui_editor::property_discovery::property_is_allowed(registry, tag, key)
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

    #[test]
    fn inspector_schema_stays_in_sync_with_property_discovery_single_source() {
        let registry = ui_editor::layout_document::author_registry();
        // font-weight uses canonical property_discovery values (regular/medium/semibold/bold)
        let label_doc = LayoutDocument::new("Label", UiLayoutNode::new("Label"));
        let label_rows = project_inspector_fields(&label_doc, Some(label_doc.root), &[], true);
        let fw = label_rows
            .iter()
            .find(|row| row.key == "attribute.font-weight")
            .expect("Label must expose attribute.font-weight");
        let fw_choices: Vec<&str> = fw
            .attribute
            .as_ref()
            .unwrap()
            .choices
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(fw_choices, vec!["regular", "medium", "semibold", "bold"]);

        // Newly registered / previously omitted widget attributes are projected automatically
        for (tag, key) in [
            ("Visibility", "state"),
            ("SizeBox", "width"),
            ("SizeBox", "min-width"),
            ("Button", "icon-ref"),
            ("ProgressBar", "value"),
            ("VBox", "spacing"),
        ] {
            assert!(
                attribute_is_supported(&registry, tag, key),
                "{tag}.{key} should be supported"
            );
            let doc = LayoutDocument::new(tag, UiLayoutNode::new(tag));
            let rows = project_inspector_fields(&doc, Some(doc.root), &[], true);
            assert!(
                rows.iter().any(|row| row.key == format!("attribute.{key}")),
                "{tag} inspector missing attribute.{key}"
            );
        }

        // Color classification delegates directly to property_discovery
        for key in [
            "color",
            "background",
            "color-gradient",
            "stroke-colors",
            "font-size",
        ] {
            assert_eq!(
                is_color_attribute(key),
                ui_editor::property_discovery::is_color_property(key),
                "color parity mismatch for {key}"
            );
        }
    }
}
