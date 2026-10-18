//! EUI adapter for the neutral cell_ui Slot values. EUI owns numeric/layout semantics.
use cell_ui::{
    StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout,
    StoredLength, StoredSlot,
};
use eui::layout::{
    Align, AnchorAxis, AnchorSlot, DockSize, Insets, ItemLayout, LayoutError, LayoutLength,
    LayoutSize, LinearSlot, OverlaySlot, SizeLimits,
};
use math::Vec2;

pub trait EuiLayoutConvert<T> {
    fn into_layout_value(self) -> T;
}
impl EuiLayoutConvert<LayoutLength> for StoredLength {
    fn into_layout_value(self) -> LayoutLength {
        let value = self;
        match value {
            StoredLength::Auto => LayoutLength::Auto,
            StoredLength::Pixels(v) => LayoutLength::Pixels(v),
            StoredLength::Percent(v) => LayoutLength::Percent(v),
        }
    }
}

impl EuiLayoutConvert<StoredLength> for LayoutLength {
    fn into_layout_value(self) -> StoredLength {
        let value = self;
        match value {
            LayoutLength::Auto => StoredLength::Auto,
            LayoutLength::Pixels(v) => StoredLength::Pixels(v),
            LayoutLength::Percent(v) => StoredLength::Percent(v),
        }
    }
}

impl EuiLayoutConvert<Align> for StoredAlign {
    fn into_layout_value(self) -> Align {
        let value = self;
        match value {
            StoredAlign::Start => Align::Start,
            StoredAlign::Center => Align::Center,
            StoredAlign::End => Align::End,
            StoredAlign::Stretch => Align::Stretch,
        }
    }
}

impl EuiLayoutConvert<StoredAlign> for Align {
    fn into_layout_value(self) -> StoredAlign {
        let value = self;
        match value {
            Align::Start => StoredAlign::Start,
            Align::Center => StoredAlign::Center,
            Align::End => StoredAlign::End,
            Align::Stretch => StoredAlign::Stretch,
        }
    }
}

impl EuiLayoutConvert<AnchorAxis> for StoredAnchorAxis {
    fn into_layout_value(self) -> AnchorAxis {
        let value = self;
        match value {
            StoredAnchorAxis::Point { at, offset } => AnchorAxis::Point { at, offset },
            StoredAnchorAxis::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            } => AnchorAxis::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            },
        }
    }
}

impl EuiLayoutConvert<StoredAnchorAxis> for AnchorAxis {
    fn into_layout_value(self) -> StoredAnchorAxis {
        let value = self;
        match value {
            AnchorAxis::Point { at, offset } => StoredAnchorAxis::Point { at, offset },
            AnchorAxis::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            } => StoredAnchorAxis::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            },
        }
    }
}

impl EuiLayoutConvert<ItemLayout> for StoredItemLayout {
    fn into_layout_value(self) -> ItemLayout {
        let value = self;
        ItemLayout {
            size: LayoutSize {
                width: value.width.into_layout_value(),
                height: value.height.into_layout_value(),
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

impl EuiLayoutConvert<StoredItemLayout> for ItemLayout {
    fn into_layout_value(self) -> StoredItemLayout {
        let value = self;
        StoredItemLayout {
            width: value.size.width.into_layout_value(),
            height: value.size.height.into_layout_value(),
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

impl EuiLayoutConvert<DockSize> for StoredDockSize {
    fn into_layout_value(self) -> DockSize {
        let value = self;
        match value {
            StoredDockSize::Pixels(v) => DockSize::Pixels(v),
            StoredDockSize::Fraction(v) => DockSize::Fraction(v),
        }
    }
}

impl EuiLayoutConvert<StoredSlot> for AnchorSlot {
    fn into_layout_value(self) -> StoredSlot {
        let value = self;
        StoredSlot::Anchor {
            item: value.item.into_layout_value(),
            x: value.x.into_layout_value(),
            y: value.y.into_layout_value(),
            pivot: value.pivot.into(),
        }
    }
}

impl EuiLayoutConvert<StoredSlot> for OverlaySlot {
    fn into_layout_value(self) -> StoredSlot {
        let value = self;
        StoredSlot::Overlay {
            item: value.item.into_layout_value(),
            horizontal: value.horizontal.into_layout_value(),
            vertical: value.vertical.into_layout_value(),
        }
    }
}

impl EuiLayoutConvert<StoredSlot> for LinearSlot {
    fn into_layout_value(self) -> StoredSlot {
        let value = self;
        StoredSlot::Linear {
            item: value.item.into_layout_value(),
            grow: value.grow,
            cross_align: value.cross_align.into_layout_value(),
        }
    }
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

/// Conversion adapter; importing it never changes the stored representation.
pub trait EuiSlotExt {
    fn to_eui(self) -> Result<EuiSlot, LayoutError>;
    fn validate(self) -> Result<(), LayoutError>;
    fn to_attributes(self) -> std::collections::BTreeMap<String, String>;
    fn dock_region_attributes(self) -> std::collections::BTreeMap<String, String>;
    fn from_eui(value: impl IntoStoredSlot) -> StoredSlot {
        value.into_stored()
    }
}
/// Explicit EUI-to-document conversion, replacing cross-crate orphan From impls.
pub trait IntoStoredSlot {
    fn into_stored(self) -> StoredSlot;
}
impl IntoStoredSlot for AnchorSlot {
    fn into_stored(self) -> StoredSlot {
        self.into_layout_value()
    }
}
impl IntoStoredSlot for OverlaySlot {
    fn into_stored(self) -> StoredSlot {
        self.into_layout_value()
    }
}
impl IntoStoredSlot for LinearSlot {
    fn into_stored(self) -> StoredSlot {
        self.into_layout_value()
    }
}

impl EuiSlotExt for StoredSlot {
    fn to_eui(self) -> Result<EuiSlot, LayoutError> {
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
                    item: item.into_layout_value(),
                    horizontal: horizontal.into_layout_value(),
                    vertical: vertical.into_layout_value(),
                },
            },
            Self::Wrap { item } => EuiSlot::Wrap(item.into_layout_value()),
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
                    size: size.into_layout_value(),
                    min_size,
                    max_size,
                    resizable,
                    slot: OverlaySlot {
                        item: item.into_layout_value(),
                        horizontal: horizontal.into_layout_value(),
                        vertical: vertical.into_layout_value(),
                    },
                }
            }
            Self::Content {} => EuiSlot::Content,
            Self::Anchor { item, x, y, pivot } => EuiSlot::Anchor(AnchorSlot {
                item: item.into_layout_value(),
                x: x.into_layout_value(),
                y: y.into_layout_value(),
                pivot: Vec2::from(pivot),
            }),
            Self::Overlay {
                item,
                horizontal,
                vertical,
            } => EuiSlot::Overlay(OverlaySlot {
                item: item.into_layout_value(),
                horizontal: horizontal.into_layout_value(),
                vertical: vertical.into_layout_value(),
            }),
            Self::Linear {
                item,
                grow,
                cross_align,
            } => EuiSlot::Linear(LinearSlot {
                item: item.into_layout_value(),
                grow,
                cross_align: cross_align.into_layout_value(),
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
    fn validate(self) -> Result<(), LayoutError> {
        self.to_eui().map(|_| ())
    }
    /// Structural attributes are lowered onto the generated region, never the real widget.
    fn dock_region_attributes(self) -> std::collections::BTreeMap<String, String> {
        let mut attributes = std::collections::BTreeMap::new();
        if let Self::Dock {
            region,
            size,
            min_size,
            max_size,
            resizable,
            ..
        } = self
            && region != StoredDockRegion::Center
        {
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
        attributes
    }
    /// Field lowering without integer rounding. Validate before building this IR.
    fn to_attributes(self) -> std::collections::BTreeMap<String, String> {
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
