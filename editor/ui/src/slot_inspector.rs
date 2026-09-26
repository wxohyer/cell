//! Stable, UI-neutral field descriptions for the selected parent's stored Slot.
//! A root has no incoming Slot; callers only project a real child edge.
use crate::layout_document::{
    StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredLength, StoredSlot,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotFieldEditorKind {
    ReadOnly,
    Length,
    Float,
    Integer,
    Boolean,
    Alignment,
    DockRegion,
    DockSize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotFieldSpec {
    pub key: String,
    pub label: String,
    pub value: String,
    pub editor: SlotFieldEditorKind,
}

fn row(
    key: impl Into<String>,
    label: impl Into<String>,
    value: impl Into<String>,
    editor: SlotFieldEditorKind,
) -> SlotFieldSpec {
    SlotFieldSpec {
        key: key.into(),
        label: label.into(),
        value: value.into(),
        editor,
    }
}

fn length(value: StoredLength) -> String {
    match value {
        StoredLength::Auto => "Auto".into(),
        StoredLength::Pixels(value) => format!("{value}px"),
        StoredLength::Percent(value) => format!("{}%", value * 100.),
    }
}

fn align_name(value: StoredAlign) -> &'static str {
    match value {
        StoredAlign::Start => "Start",
        StoredAlign::Center => "Center",
        StoredAlign::End => "End",
        StoredAlign::Stretch => "Stretch",
    }
}

fn dock_region_name(region: StoredDockRegion) -> &'static str {
    match region {
        StoredDockRegion::Top => "Top",
        StoredDockRegion::Bottom => "Bottom",
        StoredDockRegion::Left => "Left",
        StoredDockRegion::Right => "Right",
        StoredDockRegion::Center => "Center",
    }
}

pub fn slot_field_specs(slot: StoredSlot) -> Vec<SlotFieldSpec> {
    use SlotFieldEditorKind as Editor;
    let Some(item) = slot.item() else {
        return vec![row("layout.content", "布局", "单一内容", Editor::ReadOnly)];
    };
    let mut out = vec![
        row("item.width", "宽度", length(item.width), Editor::Length),
        row("item.height", "高度", length(item.height), Editor::Length),
    ];
    for (index, (key, label)) in [
        ("left", "左边距"),
        ("top", "上边距"),
        ("right", "右边距"),
        ("bottom", "下边距"),
    ]
    .into_iter()
    .enumerate()
    {
        out.push(row(
            format!("item.margin.{key}"),
            label,
            item.margin[index].to_string(),
            Editor::Float,
        ));
    }
    for (index, (key, label)) in [("width", "最小宽度"), ("height", "最小高度")]
        .into_iter()
        .enumerate()
    {
        out.push(row(
            format!("item.min.{key}"),
            label,
            item.min[index].to_string(),
            Editor::Float,
        ));
    }
    for (index, (key, label)) in [("width", "最大宽度"), ("height", "最大高度")]
        .into_iter()
        .enumerate()
    {
        out.push(row(
            format!("item.max.{key}"),
            label,
            item.max[index]
                .map(|value| value.to_string())
                .unwrap_or("Auto".into()),
            Editor::Length,
        ));
    }
    match slot {
        StoredSlot::Anchor { x, y, pivot, .. } => {
            for (axis_key, axis_label, axis) in [("x", "横", x), ("y", "纵", y)] {
                match axis {
                    StoredAnchorAxis::Point { at, offset } => {
                        out.push(row(
                            format!("anchor.{axis_key}.point.at"),
                            format!("{axis_label}锚点"),
                            at.to_string(),
                            Editor::Float,
                        ));
                        out.push(row(
                            format!("anchor.{axis_key}.point.offset"),
                            format!("{axis_label}偏移"),
                            offset.to_string(),
                            Editor::Float,
                        ));
                    }
                    StoredAnchorAxis::Stretch {
                        min,
                        max,
                        start_inset,
                        end_inset,
                    } => {
                        for (key, label, value) in [
                            ("min", "起锚点", min),
                            ("max", "止锚点", max),
                            ("start_inset", "起缩进", start_inset),
                            ("end_inset", "止缩进", end_inset),
                        ] {
                            out.push(row(
                                format!("anchor.{axis_key}.stretch.{key}"),
                                format!("{axis_label}{label}"),
                                value.to_string(),
                                Editor::Float,
                            ));
                        }
                    }
                }
            }
            out.push(row(
                "anchor.pivot.x",
                "轴心X",
                pivot[0].to_string(),
                Editor::Float,
            ));
            out.push(row(
                "anchor.pivot.y",
                "轴心Y",
                pivot[1].to_string(),
                Editor::Float,
            ));
        }
        StoredSlot::Linear {
            grow, cross_align, ..
        } => {
            out.push(row(
                "linear.grow",
                "扩展权重",
                grow.to_string(),
                Editor::Float,
            ));
            out.push(row(
                "linear.cross_align",
                "交叉对齐",
                align_name(cross_align),
                Editor::Alignment,
            ));
        }
        StoredSlot::Overlay {
            horizontal,
            vertical,
            ..
        } => {
            out.push(row(
                "overlay.horizontal",
                "水平对齐",
                align_name(horizontal),
                Editor::Alignment,
            ));
            out.push(row(
                "overlay.vertical",
                "垂直对齐",
                align_name(vertical),
                Editor::Alignment,
            ));
        }
        StoredSlot::Grid {
            row: grid_row,
            column,
            horizontal,
            vertical,
            ..
        } => {
            out.push(row("grid.row", "行", grid_row.to_string(), Editor::Integer));
            out.push(row(
                "grid.column",
                "列",
                column.to_string(),
                Editor::Integer,
            ));
            out.push(row(
                "grid.horizontal",
                "水平对齐",
                align_name(horizontal),
                Editor::Alignment,
            ));
            out.push(row(
                "grid.vertical",
                "垂直对齐",
                align_name(vertical),
                Editor::Alignment,
            ));
        }
        StoredSlot::Dock {
            region,
            size,
            min_size,
            max_size,
            resizable,
            horizontal,
            vertical,
            ..
        } => {
            out.push(row(
                "dock.region",
                "停靠区域",
                dock_region_name(region),
                Editor::DockRegion,
            ));
            if region != StoredDockRegion::Center {
                out.push(row(
                    "dock.size",
                    "区域尺寸",
                    match size {
                        StoredDockSize::Pixels(value) => format!("{value}px"),
                        StoredDockSize::Fraction(value) => format!("{value}fr"),
                    },
                    Editor::DockSize,
                ));
                out.push(row(
                    "dock.min_size",
                    "区域最小尺寸",
                    min_size.to_string(),
                    Editor::Float,
                ));
                out.push(row(
                    "dock.max_size",
                    "区域最大尺寸",
                    max_size
                        .map(|value| value.to_string())
                        .unwrap_or("Auto".into()),
                    Editor::Length,
                ));
                out.push(row(
                    "dock.resizable",
                    "区域可调整",
                    resizable.to_string(),
                    Editor::Boolean,
                ));
            }
            out.push(row(
                "dock.horizontal",
                "水平对齐",
                align_name(horizontal),
                Editor::Alignment,
            ));
            out.push(row(
                "dock.vertical",
                "垂直对齐",
                align_name(vertical),
                Editor::Alignment,
            ));
        }
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn slot_keys_are_unique_and_center_dock_omits_nonexistent_size() {
        for slot in [
            StoredSlot::Content {},
            StoredSlot::from(eui::layout::AnchorSlot::default()),
            StoredSlot::from(eui::layout::AnchorSlot {
                x: eui::layout::AnchorAxis::Stretch {
                    min: 0.,
                    max: 1.,
                    start_inset: 0.,
                    end_inset: 0.,
                },
                ..Default::default()
            }),
            StoredSlot::from(eui::layout::OverlaySlot::default()),
            StoredSlot::from(eui::layout::LinearSlot::default()),
            StoredSlot::grid(1, 2),
            StoredSlot::dock(StoredDockRegion::Center),
            StoredSlot::dock(StoredDockRegion::Left),
            StoredSlot::Wrap {
                item: Default::default(),
            },
        ] {
            let specs = slot_field_specs(slot);
            assert_eq!(
                specs
                    .iter()
                    .map(|field| &field.key)
                    .collect::<BTreeSet<_>>()
                    .len(),
                specs.len()
            );
        }
        let center = slot_field_specs(StoredSlot::dock(StoredDockRegion::Center));
        assert!(!center.iter().any(|field| field.key == "dock.size"));
        assert!(center.iter().any(|field| field.key == "dock.region"));
        let overlay = slot_field_specs(StoredSlot::from(eui::layout::OverlaySlot::default()));
        assert!(overlay.iter().any(|field| {
            field.key == "overlay.horizontal" && field.editor == SlotFieldEditorKind::Alignment
        }));
    }
}
