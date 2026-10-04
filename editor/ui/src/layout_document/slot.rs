//! Current UI baseline Slot serde DTOs. All numeric validation remains owned by EUI.

use eui::layout::{
    Align, AnchorAxis, AnchorSlot, DockSize, Insets, ItemLayout, LayoutError, LayoutLength,
    LayoutSize, LinearSlot, OverlaySlot, SizeLimits,
};
use math::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "unit",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum StoredLength {
    #[default]
    Auto,
    Pixels(f32),
    Percent(f32),
}
impl From<StoredLength> for LayoutLength {
    fn from(value: StoredLength) -> Self {
        match value {
            StoredLength::Auto => Self::Auto,
            StoredLength::Pixels(v) => Self::Pixels(v),
            StoredLength::Percent(v) => Self::Percent(v),
        }
    }
}
impl From<LayoutLength> for StoredLength {
    fn from(value: LayoutLength) -> Self {
        match value {
            LayoutLength::Auto => Self::Auto,
            LayoutLength::Pixels(v) => Self::Pixels(v),
            LayoutLength::Percent(v) => Self::Percent(v),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredAlign {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}
impl From<StoredAlign> for Align {
    fn from(value: StoredAlign) -> Self {
        match value {
            StoredAlign::Start => Self::Start,
            StoredAlign::Center => Self::Center,
            StoredAlign::End => Self::End,
            StoredAlign::Stretch => Self::Stretch,
        }
    }
}
impl From<Align> for StoredAlign {
    fn from(value: Align) -> Self {
        match value {
            Align::Start => Self::Start,
            Align::Center => Self::Center,
            Align::End => Self::End,
            Align::Stretch => Self::Stretch,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoredAnchorAxis {
    Point {
        at: f32,
        offset: f32,
    },
    Stretch {
        min: f32,
        max: f32,
        start_inset: f32,
        end_inset: f32,
    },
}
impl Default for StoredAnchorAxis {
    fn default() -> Self {
        Self::Point {
            at: 0.0,
            offset: 0.0,
        }
    }
}
impl From<StoredAnchorAxis> for AnchorAxis {
    fn from(value: StoredAnchorAxis) -> Self {
        match value {
            StoredAnchorAxis::Point { at, offset } => Self::Point { at, offset },
            StoredAnchorAxis::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            } => Self::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            },
        }
    }
}
impl From<AnchorAxis> for StoredAnchorAxis {
    fn from(value: AnchorAxis) -> Self {
        match value {
            AnchorAxis::Point { at, offset } => Self::Point { at, offset },
            AnchorAxis::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            } => Self::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            },
        }
    }
}
/// Margin uses [left, top, right, bottom]. Missing maxima use None, never infinity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredItemLayout {
    pub width: StoredLength,
    pub height: StoredLength,
    pub min: [f32; 2],
    pub max: [Option<f32>; 2],
    pub margin: [f32; 4],
}
impl From<StoredItemLayout> for ItemLayout {
    fn from(value: StoredItemLayout) -> Self {
        Self {
            size: LayoutSize {
                width: value.width.into(),
                height: value.height.into(),
            },
            limits: SizeLimits {
                min: Vec2::from(value.min),
                max: value.max,
            },
            margin: Insets {
                left: value.margin[0],
                top: value.margin[1],
                right: value.margin[2],
                bottom: value.margin[3],
            },
        }
    }
}
impl From<ItemLayout> for StoredItemLayout {
    fn from(value: ItemLayout) -> Self {
        Self {
            width: value.size.width.into(),
            height: value.size.height.into(),
            min: value.limits.min.into(),
            max: value.limits.max,
            margin: [
                value.margin.left,
                value.margin.top,
                value.margin.right,
                value.margin.bottom,
            ],
        }
    }
}
/// Structural Dock region; each parent may own at most one child per region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredDockRegion {
    Top,
    Bottom,
    Left,
    Right,
    Center,
}
impl StoredDockRegion {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Center => "Center",
        }
    }
}
/// Fraction retains Dock's sequential remaining-region semantics, not linear Grow.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "unit",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum StoredDockSize {
    Pixels(f32),
    Fraction(f32),
}
impl From<StoredDockSize> for DockSize {
    fn from(value: StoredDockSize) -> Self {
        match value {
            StoredDockSize::Pixels(v) => Self::Pixels(v),
            StoredDockSize::Fraction(v) => Self::Fraction(v),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoredSlot {
    Grid {
        row: u16,
        column: u16,
        item: StoredItemLayout,
        horizontal: StoredAlign,
        vertical: StoredAlign,
    },
    Wrap {
        item: StoredItemLayout,
    },
    Dock {
        region: StoredDockRegion,
        size: StoredDockSize,
        min_size: f32,
        max_size: Option<f32>,
        resizable: bool,
        item: StoredItemLayout,
        horizontal: StoredAlign,
        vertical: StoredAlign,
    },
    /// A single content edge with no external placement or size fields.
    Content {},
    Anchor {
        item: StoredItemLayout,
        x: StoredAnchorAxis,
        y: StoredAnchorAxis,
        pivot: [f32; 2],
    },
    Overlay {
        item: StoredItemLayout,
        horizontal: StoredAlign,
        vertical: StoredAlign,
    },
    Linear {
        item: StoredItemLayout,
        grow: f32,
        cross_align: StoredAlign,
    },
}
/// Runtime value conversion only; no geometry or persistent state is stored here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EuiSlot {
    Grid {
        row: u16,
        column: u16,
        slot: OverlaySlot,
    },
    Wrap(ItemLayout),
    Dock {
        region: StoredDockRegion,
        size: DockSize,
        min_size: f32,
        max_size: Option<f32>,
        resizable: bool,
        slot: OverlaySlot,
    },
    Content,
    Anchor(AnchorSlot),
    Overlay(OverlaySlot),
    Linear(LinearSlot),
}
impl StoredSlot {
    pub fn item(self) -> Option<StoredItemLayout> {
        match self {
            Self::Content {} => None,
            Self::Anchor { item, .. }
            | Self::Overlay { item, .. }
            | Self::Linear { item, .. }
            | Self::Grid { item, .. }
            | Self::Wrap { item }
            | Self::Dock { item, .. } => Some(item),
        }
    }
    pub fn to_eui(self) -> Result<EuiSlot, LayoutError> {
        let slot = match self {
            Self::Grid {
                row,
                column,
                item,
                horizontal,
                vertical,
            } => EuiSlot::Grid {
                row,
                column,
                slot: OverlaySlot {
                    item: item.into(),
                    horizontal: horizontal.into(),
                    vertical: vertical.into(),
                },
            },
            Self::Wrap { item } => EuiSlot::Wrap(item.into()),
            Self::Dock {
                region,
                size,
                min_size,
                max_size,
                resizable,
                item,
                horizontal,
                vertical,
            } => {
                let valid_size = match size {
                    StoredDockSize::Pixels(v) => v.is_finite() && v >= 0.0,
                    StoredDockSize::Fraction(v) => v.is_finite() && (0.0..=1.0).contains(&v),
                };
                if !valid_size
                    || !min_size.is_finite()
                    || min_size < 0.0
                    || max_size.is_some_and(|v| !v.is_finite() || v < min_size)
                {
                    return Err(LayoutError::new("dock", "invalid size or region limits"));
                }
                if region == StoredDockRegion::Center
                    && (size != StoredDockSize::Pixels(0.0)
                        || min_size != 0.0
                        || max_size.is_some()
                        || resizable)
                {
                    return Err(LayoutError::new(
                        "dock.center",
                        "Center fills the remaining region; size must be Pixels(0), min 0, max absent, resizable false",
                    ));
                }
                EuiSlot::Dock {
                    region,
                    size: size.into(),
                    min_size,
                    max_size,
                    resizable,
                    slot: OverlaySlot {
                        item: item.into(),
                        horizontal: horizontal.into(),
                        vertical: vertical.into(),
                    },
                }
            }
            Self::Content {} => EuiSlot::Content,
            Self::Anchor { item, x, y, pivot } => EuiSlot::Anchor(AnchorSlot {
                item: item.into(),
                x: x.into(),
                y: y.into(),
                pivot: Vec2::from(pivot),
            }),
            Self::Overlay {
                item,
                horizontal,
                vertical,
            } => EuiSlot::Overlay(OverlaySlot {
                item: item.into(),
                horizontal: horizontal.into(),
                vertical: vertical.into(),
            }),
            Self::Linear {
                item,
                grow,
                cross_align,
            } => EuiSlot::Linear(LinearSlot {
                item: item.into(),
                grow,
                cross_align: cross_align.into(),
            }),
        };
        match slot {
            EuiSlot::Content => {}
            EuiSlot::Grid { slot, .. } | EuiSlot::Dock { slot, .. } => slot.validate()?,
            EuiSlot::Wrap(item) => item.validate()?,
            EuiSlot::Anchor(v) => v.validate()?,
            EuiSlot::Overlay(v) => v.validate()?,
            EuiSlot::Linear(v) => v.validate()?,
        }
        Ok(slot)
    }
    pub fn validate(self) -> Result<(), LayoutError> {
        self.to_eui().map(|_| ())
    }
}
impl From<AnchorSlot> for StoredSlot {
    fn from(value: AnchorSlot) -> Self {
        Self::Anchor {
            item: value.item.into(),
            x: value.x.into(),
            y: value.y.into(),
            pivot: value.pivot.into(),
        }
    }
}
impl From<OverlaySlot> for StoredSlot {
    fn from(value: OverlaySlot) -> Self {
        Self::Overlay {
            item: value.item.into(),
            horizontal: value.horizontal.into(),
            vertical: value.vertical.into(),
        }
    }
}
impl From<LinearSlot> for StoredSlot {
    fn from(value: LinearSlot) -> Self {
        Self::Linear {
            item: value.item.into(),
            grow: value.grow,
            cross_align: value.cross_align.into(),
        }
    }
}

impl StoredSlot {
    pub fn grid(row: u16, column: u16) -> Self {
        Self::Grid {
            row,
            column,
            item: StoredItemLayout::default(),
            horizontal: StoredAlign::Start,
            vertical: StoredAlign::Start,
        }
    }
    pub fn dock(region: StoredDockRegion) -> Self {
        Self::Dock {
            region,
            size: StoredDockSize::Pixels(if region == StoredDockRegion::Center {
                0.0
            } else {
                120.0
            }),
            min_size: 0.0,
            max_size: None,
            resizable: false,
            item: StoredItemLayout::default(),
            horizontal: StoredAlign::Stretch,
            vertical: StoredAlign::Stretch,
        }
    }
    /// Structural attributes are lowered onto the generated region, never the real widget.
    pub fn dock_region_attributes(self) -> std::collections::BTreeMap<String, String> {
        let mut attributes = std::collections::BTreeMap::new();
        if let Self::Dock {
            region,
            size,
            min_size,
            max_size,
            resizable,
            ..
        } = self
        {
            if region != StoredDockRegion::Center {
                let size = match size {
                    StoredDockSize::Pixels(v) => v.to_string(),
                    StoredDockSize::Fraction(v) => format!("{v}fr"),
                };
                attributes.insert("size".into(), size);
                attributes.insert("min-size".into(), min_size.to_string());
                if let Some(max) = max_size {
                    attributes.insert("max-size".into(), max.to_string());
                }
                attributes.insert("resizable".into(), resizable.to_string());
            }
        }
        attributes
    }
    /// Field lowering without integer rounding. Validate before building this IR.
    pub fn to_attributes(self) -> std::collections::BTreeMap<String, String> {
        let mut attributes = std::collections::BTreeMap::new();
        let Some(item) = self.item() else {
            return attributes;
        };
        for (key, value) in [
            ("slot-width", length_text(item.width)),
            ("slot-height", length_text(item.height)),
            ("slot-min-width", format!("{}px", item.min[0])),
            ("slot-min-height", format!("{}px", item.min[1])),
            (
                "slot-margin",
                format!(
                    "{}px {}px {}px {}px",
                    item.margin[1], item.margin[2], item.margin[3], item.margin[0]
                ),
            ),
        ] {
            attributes.insert(key.to_owned(), value);
        }
        for (key, value) in [
            ("slot-max-width", item.max[0]),
            ("slot-max-height", item.max[1]),
        ] {
            if let Some(value) = value {
                attributes.insert(key.to_owned(), format!("{value}px"));
            }
        }
        match self {
            Self::Content {} | Self::Wrap { .. } => {}
            Self::Grid {
                row,
                column,
                horizontal,
                vertical,
                ..
            } => {
                attributes.insert("row".into(), row.to_string());
                attributes.insert("column".into(), column.to_string());
                attributes.insert("slot-align-x".into(), align_text(horizontal).into());
                attributes.insert("slot-align-y".into(), align_text(vertical).into());
            }
            Self::Anchor { x, y, pivot, .. } => {
                attributes.insert("slot-x".into(), axis_text(x));
                attributes.insert("slot-y".into(), axis_text(y));
                attributes.insert("slot-pivot-x".into(), pivot[0].to_string());
                attributes.insert("slot-pivot-y".into(), pivot[1].to_string());
            }
            Self::Overlay {
                horizontal,
                vertical,
                ..
            }
            | Self::Dock {
                horizontal,
                vertical,
                ..
            } => {
                attributes.insert("slot-align-x".into(), align_text(horizontal).into());
                attributes.insert("slot-align-y".into(), align_text(vertical).into());
            }
            Self::Linear {
                grow, cross_align, ..
            } => {
                attributes.insert("slot-grow".into(), grow.to_string());
                attributes.insert("slot-cross-align".into(), align_text(cross_align).into());
            }
        }
        attributes
    }
}
fn length_text(value: StoredLength) -> String {
    match value {
        StoredLength::Auto => "auto".into(),
        StoredLength::Pixels(value) => format!("{value}px"),
        StoredLength::Percent(value) => format!("{}%", f64::from(value) * 100.0),
    }
}
fn align_text(value: StoredAlign) -> &'static str {
    match value {
        StoredAlign::Start => "start",
        StoredAlign::Center => "center",
        StoredAlign::End => "end",
        StoredAlign::Stretch => "stretch",
    }
}
fn axis_text(value: StoredAnchorAxis) -> String {
    match value {
        StoredAnchorAxis::Point { at, offset } => format!("point({at}, {offset}px)"),
        StoredAnchorAxis::Stretch {
            min,
            max,
            start_inset,
            end_inset,
        } => format!("stretch({min}, {max}, {start_inset}px, {end_inset}px)"),
    }
}
