//! Stable, UI-neutral field descriptions for the selected parent's stored Slot.
//! A root has no incoming Slot; callers only project a real child edge.
#[allow(unused_imports)]
use crate::layout_document::EuiSlotExt;
use crate::layout_document::{
    StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout,
    StoredLength, StoredSlot,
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
    Insets,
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
        row(
            "item.margin",
            "边距",
            format_margin(item.margin),
            Editor::Insets,
        ),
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

/// Aggregate Slot margin uses the same left, top, right, bottom order as its
/// individual fields. A single value sets all four sides atomically.
fn format_margin(values: [f32; 4]) -> String {
    if values.iter().all(|value| *value == values[0]) {
        values[0].to_string()
    } else {
        values
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn parse_margin(value: &str) -> Option<[f32; 4]> {
    let values = value
        .split(',')
        .take(5)
        .map(|part| {
            part.trim()
                .parse::<f32>()
                .ok()
                .filter(|value| value.is_finite())
        })
        .collect::<Option<Vec<_>>>()?;
    match values.as_slice() {
        [value] => Some([*value; 4]),
        [left, top, right, bottom] => Some([*left, *top, *right, *bottom]),
        _ => None,
    }
}

fn parse_length(value: &str) -> Option<StoredLength> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("auto") {
        Some(StoredLength::Auto)
    } else if let Some(value) = value.strip_suffix('%') {
        Some(StoredLength::Percent(value.parse::<f32>().ok()? / 100.))
    } else {
        Some(StoredLength::Pixels(
            value.strip_suffix("px").unwrap_or(value).parse().ok()?,
        ))
    }
}

fn item_mut(slot: &mut StoredSlot) -> Option<&mut StoredItemLayout> {
    match slot {
        StoredSlot::Content {} => None,
        StoredSlot::Anchor { item, .. }
        | StoredSlot::Overlay { item, .. }
        | StoredSlot::Linear { item, .. }
        | StoredSlot::Grid { item, .. }
        | StoredSlot::Wrap { item }
        | StoredSlot::Dock { item, .. } => Some(item),
    }
}

/// Parse one existing field against its current Slot variant. The caller's
/// frozen author revision and batch validation remain with ProjectSession.
pub fn parse_slot_field(mut slot: StoredSlot, key: &str, value: &str) -> Option<StoredSlot> {
    if !slot_field_specs(slot)
        .iter()
        .any(|field| field.key == key && field.editor != SlotFieldEditorKind::ReadOnly)
    {
        return None;
    }
    let number = || value.trim().parse::<f32>().ok();
    let align = || match value.trim().to_ascii_lowercase().as_str() {
        "start" => Some(StoredAlign::Start),
        "center" => Some(StoredAlign::Center),
        "end" => Some(StoredAlign::End),
        "stretch" => Some(StoredAlign::Stretch),
        _ => None,
    };
    let item = item_mut(&mut slot)?;
    match key {
        "item.width" => item.width = parse_length(value)?,
        "item.height" => item.height = parse_length(value)?,
        "item.margin" => item.margin = parse_margin(value)?,
        "item.margin.left" => item.margin[0] = number()?,
        "item.margin.top" => item.margin[1] = number()?,
        "item.margin.right" => item.margin[2] = number()?,
        "item.margin.bottom" => item.margin[3] = number()?,
        "item.min.width" => item.min[0] = number()?,
        "item.min.height" => item.min[1] = number()?,
        "item.max.width" | "item.max.height" => {
            item.max[usize::from(key == "item.max.height")] = if value.eq_ignore_ascii_case("auto")
            {
                None
            } else {
                Some(number()?)
            }
        }
        _ => match &mut slot {
            StoredSlot::Anchor { x, y, pivot, .. } => match key {
                "anchor.pivot.x" => pivot[0] = number()?,
                "anchor.pivot.y" => pivot[1] = number()?,
                _ => {
                    let (axis, suffix) = if let Some(suffix) = key.strip_prefix("anchor.x.") {
                        (x, suffix)
                    } else {
                        let suffix = key.strip_prefix("anchor.y.")?;
                        (y, suffix)
                    };
                    match (axis, suffix) {
                        (StoredAnchorAxis::Point { at, .. }, "point.at") => *at = number()?,
                        (StoredAnchorAxis::Point { offset, .. }, "point.offset") => {
                            *offset = number()?
                        }
                        (StoredAnchorAxis::Stretch { min, .. }, "stretch.min") => *min = number()?,
                        (StoredAnchorAxis::Stretch { max, .. }, "stretch.max") => *max = number()?,
                        (StoredAnchorAxis::Stretch { start_inset, .. }, "stretch.start_inset") => {
                            *start_inset = number()?
                        }
                        (StoredAnchorAxis::Stretch { end_inset, .. }, "stretch.end_inset") => {
                            *end_inset = number()?
                        }
                        _ => return None,
                    }
                }
            },
            StoredSlot::Linear {
                grow, cross_align, ..
            } => match key {
                "linear.grow" => *grow = number()?,
                "linear.cross_align" => *cross_align = align()?,
                _ => return None,
            },
            StoredSlot::Grid {
                row,
                column,
                horizontal,
                vertical,
                ..
            } => match key {
                "grid.row" => *row = value.trim().parse().ok()?,
                "grid.column" => *column = value.trim().parse().ok()?,
                "grid.horizontal" => *horizontal = align()?,
                "grid.vertical" => *vertical = align()?,
                _ => return None,
            },
            StoredSlot::Dock {
                region,
                size,
                min_size,
                max_size,
                resizable,
                horizontal,
                vertical,
                ..
            } => match key {
                "dock.region" => {
                    let old_region = *region;
                    *region = match value.trim().to_ascii_lowercase().as_str() {
                        "top" => StoredDockRegion::Top,
                        "bottom" => StoredDockRegion::Bottom,
                        "left" => StoredDockRegion::Left,
                        "right" => StoredDockRegion::Right,
                        "center" => StoredDockRegion::Center,
                        _ => return None,
                    };
                    if *region == StoredDockRegion::Center || old_region == StoredDockRegion::Center
                    {
                        let StoredSlot::Dock {
                            size: default_size,
                            min_size: default_min,
                            max_size: default_max,
                            resizable: default_resizable,
                            ..
                        } = StoredSlot::dock(*region)
                        else {
                            return None;
                        };
                        *size = default_size;
                        *min_size = default_min;
                        *max_size = default_max;
                        *resizable = default_resizable;
                    }
                }
                "dock.size" => {
                    let raw = value.trim();
                    *size = if let Some(fr) = raw.strip_suffix("fr") {
                        StoredDockSize::Fraction(fr.parse().ok()?)
                    } else {
                        StoredDockSize::Pixels(raw.strip_suffix("px").unwrap_or(raw).parse().ok()?)
                    };
                }
                "dock.min_size" => *min_size = number()?,
                "dock.max_size" => {
                    *max_size = if value.trim().eq_ignore_ascii_case("auto") {
                        None
                    } else {
                        Some(number()?)
                    }
                }
                "dock.resizable" => {
                    *resizable = match value.trim() {
                        "true" | "是" => true,
                        "false" | "否" => false,
                        _ => return None,
                    }
                }
                "dock.horizontal" => *horizontal = align()?,
                "dock.vertical" => *vertical = align()?,
                _ => return None,
            },
            StoredSlot::Overlay {
                horizontal,
                vertical,
                ..
            } => match key {
                "overlay.horizontal" => *horizontal = align()?,
                "overlay.vertical" => *vertical = align()?,
                _ => return None,
            },
            _ => return None,
        },
    }
    slot.to_eui().ok()?;
    Some(slot)
}

#[cfg(test)]
mod tests {
    #[test]
    fn aggregate_margin_accepts_one_or_four_finite_values_atomically() {
        use super::*;
        let original = StoredSlot::from_eui(eui::layout::OverlaySlot::default());
        let uniform = parse_slot_field(original, "item.margin", "8").unwrap();
        assert_eq!(uniform.item().unwrap().margin, [8.; 4]);
        assert_eq!(
            slot_field_specs(uniform)
                .into_iter()
                .find(|field| field.key == "item.margin")
                .unwrap()
                .value,
            "8"
        );
        let split = parse_slot_field(uniform, "item.margin", "1, 2.5, 3, 4").unwrap();
        assert_eq!(split.item().unwrap().margin, [1., 2.5, 3., 4.]);
        assert_eq!(
            slot_field_specs(split)
                .into_iter()
                .find(|field| field.key == "item.margin")
                .unwrap()
                .value,
            "1, 2.5, 3, 4"
        );
        for invalid in [
            "",
            "1,2",
            "1,2,3",
            "1,2,3,4,5",
            "NaN",
            "1,2,inf,4",
            "1,,3,4",
        ] {
            assert_eq!(
                parse_slot_field(split, "item.margin", invalid),
                None,
                "{invalid}"
            );
        }
        assert_eq!(split.item().unwrap().margin, [1., 2.5, 3., 4.]);
    }

    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn slot_keys_are_unique_and_center_dock_omits_nonexistent_size() {
        for slot in [
            StoredSlot::Content {},
            StoredSlot::from_eui(eui::layout::AnchorSlot::default()),
            StoredSlot::from_eui(eui::layout::AnchorSlot {
                x: eui::layout::AnchorAxis::Stretch {
                    min: 0.,
                    max: 1.,
                    start_inset: 0.,
                    end_inset: 0.,
                },
                ..Default::default()
            }),
            StoredSlot::from_eui(eui::layout::OverlaySlot::default()),
            StoredSlot::from_eui(eui::layout::LinearSlot::default()),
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
            for field in &specs {
                if field.editor != SlotFieldEditorKind::ReadOnly {
                    assert_eq!(
                        parse_slot_field(slot, &field.key, &field.value),
                        Some(slot),
                        "{} should round-trip its displayed value",
                        field.key,
                    );
                }
            }
        }
        let center = slot_field_specs(StoredSlot::dock(StoredDockRegion::Center));
        assert!(!center.iter().any(|field| field.key == "dock.size"));
        assert!(center.iter().any(|field| field.key == "dock.region"));
        assert!(
            parse_slot_field(
                StoredSlot::dock(StoredDockRegion::Center),
                "dock.size",
                "10px"
            )
            .is_none()
        );
        let overlay = slot_field_specs(StoredSlot::from_eui(eui::layout::OverlaySlot::default()));
        assert!(overlay.iter().any(|field| {
            field.key == "overlay.horizontal" && field.editor == SlotFieldEditorKind::Alignment
        }));
    }
}
