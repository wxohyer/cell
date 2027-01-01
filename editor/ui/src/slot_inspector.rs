//! Stable, UI-neutral field descriptions for the selected parent's stored Slot.
//! A root has no incoming Slot; callers only project a real child edge.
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
    /// 同变体默认 Slot 下该字段的值，供属性面板「重置」提交；
    /// 结构性字段（如停靠区域）默认即当前值，重置为无操作。
    pub default_value: String,
}

fn row(
    key: impl Into<String>,
    label: impl Into<String>,
    value: impl Into<String>,
    editor: SlotFieldEditorKind,
    default_value: impl Into<String>,
) -> SlotFieldSpec {
    SlotFieldSpec {
        key: key.into(),
        label: label.into(),
        value: value.into(),
        editor,
        default_value: default_value.into(),
    }
}

/// 与给定 Slot 同变体（锚点轴种类、停靠区域保留）的默认 Slot，
/// 作为逐字段重置的基线；与新建子节点时的初始 Slot 一致。
fn default_slot_like(slot: StoredSlot) -> StoredSlot {
    use crate::layout_document::StoredItemLayout;
    let item = StoredItemLayout::default();
    match slot {
        StoredSlot::Content {} => StoredSlot::Content {},
        StoredSlot::Wrap { .. } => StoredSlot::Wrap { item },
        StoredSlot::Grid { .. } => StoredSlot::grid(0, 0),
        StoredSlot::Dock { region, .. } => StoredSlot::dock(region),
        StoredSlot::Overlay { .. } => StoredSlot::Overlay {
            item,
            horizontal: StoredAlign::Start,
            vertical: StoredAlign::Start,
        },
        StoredSlot::Linear { .. } => StoredSlot::Linear {
            item,
            grow: 0.0,
            cross_align: StoredAlign::Start,
        },
        StoredSlot::Anchor { x, y, .. } => {
            let axis = |axis: StoredAnchorAxis| match axis {
                StoredAnchorAxis::Point { .. } => StoredAnchorAxis::default(),
                StoredAnchorAxis::Stretch { .. } => StoredAnchorAxis::Stretch {
                    min: 0.0,
                    max: 1.0,
                    start_inset: 0.0,
                    end_inset: 0.0,
                },
            };
            StoredSlot::Anchor {
                item,
                x: axis(x),
                y: axis(y),
                pivot: [0.0, 0.0],
            }
        }
        StoredSlot::Canvas { .. } => StoredSlot::Canvas {
            x: 0.0,
            y: 0.0,
            width: crate::layout_document::StoredLength::Auto,
            height: crate::layout_document::StoredLength::Auto,
            z_index: 0,
        },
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

const ITEM_FIELDS: &[&str] = &[
    "item.width",
    "item.height",
    "item.margin",
    "item.margin.left",
    "item.margin.top",
    "item.margin.right",
    "item.margin.bottom",
    "item.min.width",
    "item.min.height",
    "item.max.width",
    "item.max.height",
];
const X_POINT: &[&str] = &["anchor.x.point.at", "anchor.x.point.offset"];
const Y_POINT: &[&str] = &["anchor.y.point.at", "anchor.y.point.offset"];
const X_STRETCH: &[&str] = &[
    "anchor.x.stretch.min",
    "anchor.x.stretch.max",
    "anchor.x.stretch.start_inset",
    "anchor.x.stretch.end_inset",
];
const Y_STRETCH: &[&str] = &[
    "anchor.y.stretch.min",
    "anchor.y.stretch.max",
    "anchor.y.stretch.start_inset",
    "anchor.y.stretch.end_inset",
];

fn slot_field_key_groups(slot: StoredSlot) -> [&'static [&'static str]; 4] {
    match slot {
        StoredSlot::Content {} => [&["layout.content"], &[], &[], &[]],
        StoredSlot::Anchor { x, y, .. } => [
            ITEM_FIELDS,
            if matches!(x, StoredAnchorAxis::Point { .. }) {
                X_POINT
            } else {
                X_STRETCH
            },
            if matches!(y, StoredAnchorAxis::Point { .. }) {
                Y_POINT
            } else {
                Y_STRETCH
            },
            &["anchor.pivot.x", "anchor.pivot.y"],
        ],
        StoredSlot::Linear { .. } => [
            ITEM_FIELDS,
            &["linear.grow", "linear.cross_align"],
            &[],
            &[],
        ],
        StoredSlot::Overlay { .. } => [
            ITEM_FIELDS,
            &["overlay.horizontal", "overlay.vertical"],
            &[],
            &[],
        ],
        StoredSlot::Grid { .. } => [
            ITEM_FIELDS,
            &[
                "grid.row",
                "grid.column",
                "grid.horizontal",
                "grid.vertical",
            ],
            &[],
            &[],
        ],
        StoredSlot::Dock { region, .. } => [
            ITEM_FIELDS,
            &["dock.region"],
            if region == StoredDockRegion::Center {
                &[]
            } else {
                &[
                    "dock.size",
                    "dock.min_size",
                    "dock.max_size",
                    "dock.resizable",
                ]
            },
            &["dock.horizontal", "dock.vertical"],
        ],
        StoredSlot::Wrap { .. } => [ITEM_FIELDS, &[], &[], &[]],
        StoredSlot::Canvas { .. } => [
            &[
                "canvas.x",
                "canvas.y",
                "canvas.width",
                "canvas.height",
                "canvas.z_index",
            ],
            &[],
            &[],
            &[],
        ],
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SlotValue {
    Text(&'static str),
    Length(StoredLength),
    OptionalPixels(Option<f32>),
    Float(f32),
    Integer(u16),
    SignedInt(i32),
    Margin([f32; 4]),
    Alignment(StoredAlign),
    Region(StoredDockRegion),
    Size(StoredDockSize),
    Boolean(bool),
}

impl SlotValue {
    fn display(self) -> String {
        match self {
            Self::Text(value) => value.into(),
            Self::Length(value) => length(value),
            Self::OptionalPixels(value) => value.map_or_else(|| "Auto".into(), |v| v.to_string()),
            Self::Float(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
            Self::SignedInt(value) => value.to_string(),
            Self::Margin(value) => format_margin(value),
            Self::Alignment(value) => align_name(value).into(),
            Self::Region(value) => dock_region_name(value).into(),
            Self::Size(StoredDockSize::Pixels(value)) => format!("{value}px"),
            Self::Size(StoredDockSize::Fraction(value)) => format!("{value}fr"),
            Self::Boolean(value) => value.to_string(),
        }
    }

    fn editor(self) -> SlotFieldEditorKind {
        use SlotFieldEditorKind as Editor;
        match self {
            Self::Text(_) => Editor::ReadOnly,
            Self::Length(_) | Self::OptionalPixels(_) => Editor::Length,
            Self::Float(_) => Editor::Float,
            Self::Integer(_) | Self::SignedInt(_) => Editor::Integer,
            Self::Margin(_) => Editor::Insets,
            Self::Alignment(_) => Editor::Alignment,
            Self::Region(_) => Editor::DockRegion,
            Self::Size(_) => Editor::DockSize,
            Self::Boolean(_) => Editor::Boolean,
        }
    }
}

fn slot_field(slot: StoredSlot, key: &str) -> Option<(&'static str, SlotValue)> {
    use SlotValue as V;
    if matches!(slot, StoredSlot::Content {}) {
        return (key == "layout.content").then_some(("布局", V::Text("单一内容")));
    }
    if key.starts_with("item.") {
        let item = slot.item()?;
        return Some(match key {
            "item.width" => ("宽度", V::Length(item.width)),
            "item.height" => ("高度", V::Length(item.height)),
            "item.margin" => ("边距", V::Margin(item.margin)),
            "item.margin.left" => ("左边距", V::Float(item.margin[0])),
            "item.margin.top" => ("上边距", V::Float(item.margin[1])),
            "item.margin.right" => ("右边距", V::Float(item.margin[2])),
            "item.margin.bottom" => ("下边距", V::Float(item.margin[3])),
            "item.min.width" => ("最小宽度", V::Float(item.min[0])),
            "item.min.height" => ("最小高度", V::Float(item.min[1])),
            "item.max.width" => ("最大宽度", V::OptionalPixels(item.max[0])),
            "item.max.height" => ("最大高度", V::OptionalPixels(item.max[1])),
            _ => return None,
        });
    }
    Some(match slot {
        StoredSlot::Anchor { x, y, pivot, .. } => match (key, x, y) {
            ("anchor.x.point.at", StoredAnchorAxis::Point { at, .. }, _) => {
                ("横锚点", V::Float(at))
            }
            ("anchor.x.point.offset", StoredAnchorAxis::Point { offset, .. }, _) => {
                ("横偏移", V::Float(offset))
            }
            ("anchor.y.point.at", _, StoredAnchorAxis::Point { at, .. }) => {
                ("纵锚点", V::Float(at))
            }
            ("anchor.y.point.offset", _, StoredAnchorAxis::Point { offset, .. }) => {
                ("纵偏移", V::Float(offset))
            }
            ("anchor.x.stretch.min", StoredAnchorAxis::Stretch { min, .. }, _) => {
                ("横起锚点", V::Float(min))
            }
            ("anchor.x.stretch.max", StoredAnchorAxis::Stretch { max, .. }, _) => {
                ("横止锚点", V::Float(max))
            }
            ("anchor.x.stretch.start_inset", StoredAnchorAxis::Stretch { start_inset, .. }, _) => {
                ("横起缩进", V::Float(start_inset))
            }
            ("anchor.x.stretch.end_inset", StoredAnchorAxis::Stretch { end_inset, .. }, _) => {
                ("横止缩进", V::Float(end_inset))
            }
            ("anchor.y.stretch.min", _, StoredAnchorAxis::Stretch { min, .. }) => {
                ("纵起锚点", V::Float(min))
            }
            ("anchor.y.stretch.max", _, StoredAnchorAxis::Stretch { max, .. }) => {
                ("纵止锚点", V::Float(max))
            }
            ("anchor.y.stretch.start_inset", _, StoredAnchorAxis::Stretch { start_inset, .. }) => {
                ("纵起缩进", V::Float(start_inset))
            }
            ("anchor.y.stretch.end_inset", _, StoredAnchorAxis::Stretch { end_inset, .. }) => {
                ("纵止缩进", V::Float(end_inset))
            }
            ("anchor.pivot.x", ..) => ("轴心X", V::Float(pivot[0])),
            ("anchor.pivot.y", ..) => ("轴心Y", V::Float(pivot[1])),
            _ => return None,
        },
        StoredSlot::Linear {
            grow, cross_align, ..
        } => match key {
            "linear.grow" => ("扩展权重", V::Float(grow)),
            "linear.cross_align" => ("交叉对齐", V::Alignment(cross_align)),
            _ => return None,
        },
        StoredSlot::Overlay {
            horizontal,
            vertical,
            ..
        } => match key {
            "overlay.horizontal" => ("水平对齐", V::Alignment(horizontal)),
            "overlay.vertical" => ("垂直对齐", V::Alignment(vertical)),
            _ => return None,
        },
        StoredSlot::Grid {
            row,
            column,
            horizontal,
            vertical,
            ..
        } => match key {
            "grid.row" => ("行", V::Integer(row)),
            "grid.column" => ("列", V::Integer(column)),
            "grid.horizontal" => ("水平对齐", V::Alignment(horizontal)),
            "grid.vertical" => ("垂直对齐", V::Alignment(vertical)),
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
            "dock.region" => ("停靠区域", V::Region(region)),
            "dock.size" if region != StoredDockRegion::Center => ("区域尺寸", V::Size(size)),
            "dock.min_size" if region != StoredDockRegion::Center => {
                ("区域最小尺寸", V::Float(min_size))
            }
            "dock.max_size" if region != StoredDockRegion::Center => {
                ("区域最大尺寸", V::OptionalPixels(max_size))
            }
            "dock.resizable" if region != StoredDockRegion::Center => {
                ("区域可调整", V::Boolean(resizable))
            }
            "dock.horizontal" => ("水平对齐", V::Alignment(horizontal)),
            "dock.vertical" => ("垂直对齐", V::Alignment(vertical)),
            _ => return None,
        },
        StoredSlot::Canvas {
            x,
            y,
            width,
            height,
            z_index,
        } => match key {
            "canvas.x" => ("位置X", V::Float(x)),
            "canvas.y" => ("位置Y", V::Float(y)),
            "canvas.width" => ("宽度", V::Length(width)),
            "canvas.height" => ("高度", V::Length(height)),
            "canvas.z_index" => ("层级 Z", V::SignedInt(z_index)),
            _ => return None,
        },
        _ => return None,
    })
}

pub fn slot_field_keys(slot: StoredSlot) -> impl Iterator<Item = &'static str> {
    slot_field_key_groups(slot).into_iter().flatten().copied()
}

pub fn slot_field_spec(slot: StoredSlot, key: &str, value: bool) -> Option<SlotFieldSpec> {
    let (label, field) = slot_field(slot, key)?;
    let default_value = slot_field(default_slot_like(slot), key)
        .map(|(_, field)| field.display())
        .unwrap_or_default();
    Some(row(
        key,
        label,
        if value {
            field.display()
        } else {
            String::new()
        },
        field.editor(),
        default_value,
    ))
}

pub fn slot_field_specs(slot: StoredSlot) -> Vec<SlotFieldSpec> {
    slot_field_keys(slot)
        .filter_map(|key| slot_field_spec(slot, key, true))
        .collect()
}

/// Returns the changed field keys. A change in which fields exist requires new row structure.
pub fn slot_field_effects(before: StoredSlot, after: StoredSlot) -> Option<Vec<&'static str>> {
    if before == after {
        return Some(Vec::new());
    }
    let old_groups = slot_field_key_groups(before);
    if old_groups != slot_field_key_groups(after) {
        return None;
    }
    let groups = match (before, after) {
        (
            StoredSlot::Anchor {
                x: old_x,
                y: old_y,
                pivot: old_pivot,
                item: old_item,
            },
            StoredSlot::Anchor { x, y, pivot, item },
        ) => [old_item != item, old_x != x, old_y != y, old_pivot != pivot],
        _ => [true; 4],
    };
    Some(
        old_groups
            .into_iter()
            .zip(groups)
            .filter(|(_, changed)| *changed)
            .flat_map(|(keys, _)| keys)
            .copied()
            .filter(|key| slot_field(before, key) != slot_field(after, key))
            .collect(),
    )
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
        StoredSlot::Content {} | StoredSlot::Canvas { .. } => None,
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
    if slot_field(slot, key)?.1.editor() == SlotFieldEditorKind::ReadOnly {
        return None;
    }
    let number = || value.trim().parse::<f32>().ok();
    if let StoredSlot::Canvas {
        x,
        y,
        width,
        height,
        z_index,
    } = &mut slot
    {
        match key {
            "canvas.x" => *x = number()?,
            "canvas.y" => *y = number()?,
            "canvas.width" => *width = parse_length(value)?,
            "canvas.height" => *height = parse_length(value)?,
            "canvas.z_index" => *z_index = value.trim().parse::<i32>().ok()?,
            _ => return None,
        }
        slot.to_eui().ok()?;
        return Some(slot);
    }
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
            StoredSlot::from_eui(eui::layout::CanvasSlot::default()),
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
