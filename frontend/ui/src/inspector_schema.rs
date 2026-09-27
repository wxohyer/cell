//! Typed, read-only UI Inspector projection from the one author document.
//! Widget IDs, focus and edit leases belong to the mounted frontend view.
use std::collections::BTreeSet;

use ui_editor::{
    UiNodeId,
    layout_document::{LayoutDocument, StoredAnchorAxis, StoredSlot},
    slot_inspector::{SlotFieldEditorKind, slot_field_specs},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiInspectorEditorKind {
    Text,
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
pub struct UiInspectorFieldSpec {
    pub key: String,
    pub label: String,
    pub value: String,
    pub editor: UiInspectorEditorKind,
}

fn field(
    key: impl Into<String>,
    label: impl Into<String>,
    value: impl Into<String>,
    editor: UiInspectorEditorKind,
) -> UiInspectorFieldSpec {
    UiInspectorFieldSpec {
        key: key.into(),
        label: label.into(),
        value: value.into(),
        editor,
    }
}

pub fn project_inspector_fields(
    document: &LayoutDocument,
    selected: Option<UiNodeId>,
    selected_nodes: &[UiNodeId],
    preset_keep_rect: bool,
) -> Vec<UiInspectorFieldSpec> {
    use UiInspectorEditorKind as Editor;
    let Some(node) = selected.and_then(|id| document.nodes.get(&id)) else {
        return vec![];
    };
    let mut rows = vec![
        field("widget.name", "名称", node.name.clone(), Editor::Text),
        field("widget.text", "文本", node.text.clone(), Editor::Text),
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
            spec.value,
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
    rows
}

/// Identify anchors independently of offsets, size and pivot, which are separate fields.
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

#[cfg(test)]
mod tests {
    #[test]
    fn selected_anchor_glyph_follows_anchor_values_including_custom_stretch() {
        use super::*;
        let mut slot = StoredSlot::from(eui::layout::AnchorSlot::default());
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
