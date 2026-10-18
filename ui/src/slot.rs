//! Neutral stored Slot values. Layout semantics and numeric validation belong to EUI.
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredAlign {
    #[default]
    Start,
    Center,
    End,
    Stretch,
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
}
