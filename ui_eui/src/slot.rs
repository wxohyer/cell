//! EUI adapter for the neutral cell_ui Slot values. EUI owns numeric/layout semantics.
use cell_ui::{
    StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout,
    StoredLength, StoredSlot,
};
use eui::layout::{
    Align, AnchorAxis, AnchorSlot, CanvasSlot, DockSize, Insets, ItemLayout, LayoutError,
    LayoutLength, LayoutSize, LinearSlot, OverlaySlot, SizeLimits,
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

impl EuiLayoutConvert<StoredSlot> for CanvasSlot {
    fn into_layout_value(self) -> StoredSlot {
        let value = self;
        StoredSlot::Canvas {
            x: value.x,
            y: value.y,
            width: value.width.into_layout_value(),
            height: value.height.into_layout_value(),
            z_index: value.z_index,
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
    Canvas(CanvasSlot),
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
impl IntoStoredSlot for CanvasSlot {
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
            Self::Canvas {
                x,
                y,
                width,
                height,
                z_index,
            } => EuiSlot::Canvas(CanvasSlot {
                x,
                y,
                width: width.into_layout_value(),
                height: height.into_layout_value(),
                z_index,
            }),
        };
        match slot {
            EuiSlot::Content => {}
            EuiSlot::Grid { slot, .. } | EuiSlot::Dock { slot, .. } => slot.validate()?,
            EuiSlot::Wrap(item) => item.validate()?,
            EuiSlot::Anchor(v) => v.validate()?,
            EuiSlot::Overlay(v) => v.validate()?,
            EuiSlot::Linear(v) => v.validate()?,
            EuiSlot::Canvas(v) => v.validate()?,
        }
        Ok(slot)
    }
    fn validate(self) -> Result<(), LayoutError> {
        self.to_eui().map(|_| ())
    }
    /// Structural attributes are lowered onto the generated region, never the real widget.
    fn dock_region_attributes(self) -> std::collections::BTreeMap<String, String> {
        collect_attributes(self, visit_region)
    }

    fn to_attributes(self) -> std::collections::BTreeMap<String, String> {
        collect_attributes(self, visit_slot)
    }
}

use eui::declarative::AuthoringInputShape;
use std::fmt::{self, Write as _};
type Emit<'a> = dyn FnMut(&'static str, fmt::Arguments<'_>) + 'a;
type VisitFields = fn(StoredSlot, &mut Emit<'_>);

fn collect_attributes(
    slot: StoredSlot,
    visit: VisitFields,
) -> std::collections::BTreeMap<String, String> {
    let mut attributes = std::collections::BTreeMap::new();
    visit(slot, &mut |name, value| {
        attributes.insert(name.into(), value.to_string());
    });
    attributes
}

/// Counts the exact formatted key/value extent from the same lowering visitor.
/// A Slot has a fixed number of scalar fields; formatting numbers writes only
/// into the counting sink, with no String or map construction.
pub fn authoring_slot_shape(slot: StoredSlot) -> AuthoringInputShape {
    field_shape(slot, visit_slot)
}
/// A not-yet-decoded Slot's full field bound. Anchor has the most fields
/// (seven common including maxima and four axis/pivot fields). At most twenty
/// numeric operands occur, including both four-value stretch axes. Decimal
/// Display of a finite f32, or its f64 percentage conversion, uses <=64 bytes
/// (smallest exponent -45 and at most seventeen significant decimal digits).
pub const fn authoring_slot_shape_upper() -> AuthoringInputShape {
    const FIELDS: u64 = 7 + 4;
    const NUMBERS: u64 = 2 + 2 + 4 + 2 + 8 + 2;
    AuthoringInputShape {
        attributes: FIELDS,
        text_bytes: FIELDS * ("slot-cross-align".len() as u64 + "stretch(, , , )".len() as u64)
            + NUMBERS * (64 + 2),
        class_bytes: 0,
        class_items: 0,
        formatted: false,
        inline_style_bytes: 0,
        fields: None,
        slot_attributes: 0,
        slot_bytes: 0,
    }
}
pub fn authoring_region_shape(slot: StoredSlot) -> Option<AuthoringInputShape> {
    let StoredSlot::Dock { region, .. } = slot else {
        return None;
    };
    let mut shape = field_shape(slot, visit_region);
    shape.text_bytes += region.tag().len() as u64;
    Some(shape)
}
fn field_shape(slot: StoredSlot, visit: VisitFields) -> AuthoringInputShape {
    struct Count(u64);
    impl fmt::Write for Count {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.0 += text.len() as u64;
            Ok(())
        }
    }
    let mut bytes = Count(0);
    let mut fields = 0;
    visit(slot, &mut |name, value| {
        fields += 1;
        bytes.0 += name.len() as u64;
        bytes.write_fmt(value).expect("infallible count");
    });
    AuthoringInputShape {
        text_bytes: bytes.0,
        attributes: fields,
        ..Default::default()
    }
}

fn visit_region(slot: StoredSlot, emit: &mut Emit<'_>) {
    if let StoredSlot::Dock {
        region,
        size,
        min_size,
        max_size,
        resizable,
        ..
    } = slot
        && region != StoredDockRegion::Center
    {
        match size {
            StoredDockSize::Pixels(v) => emit("size", format_args!("{v}")),
            StoredDockSize::Fraction(v) => emit("size", format_args!("{v}fr")),
        }
        emit("min-size", format_args!("{min_size}"));
        if let Some(max) = max_size {
            emit("max-size", format_args!("{max}"));
        }
        emit("resizable", format_args!("{resizable}"));
    }
}
fn emit_length(field: &'static str, length: StoredLength, emit: &mut Emit<'_>) {
    match length {
        StoredLength::Auto => emit(field, format_args!("auto")),
        StoredLength::Pixels(v) => emit(field, format_args!("{v}px")),
        StoredLength::Percent(v) => emit(field, format_args!("{}%", f64::from(v) * 100.0)),
    }
}

fn visit_slot(slot: StoredSlot, emit: &mut Emit<'_>) {
    if let StoredSlot::Canvas {
        x,
        y,
        width,
        height,
        z_index,
    } = slot
    {
        emit("slot-x", format_args!("{x}px"));
        emit("slot-y", format_args!("{y}px"));
        emit_length("slot-width", width, emit);
        emit_length("slot-height", height, emit);
        emit("slot-z-index", format_args!("{z_index}"));
        return;
    }
    let Some(item) = slot.item() else {
        return;
    };
    emit_length("slot-width", item.width, emit);
    emit_length("slot-height", item.height, emit);
    emit("slot-min-width", format_args!("{}px", item.min[0]));
    emit("slot-min-height", format_args!("{}px", item.min[1]));
    emit(
        "slot-margin",
        format_args!(
            "{}px {}px {}px {}px",
            item.margin[1], item.margin[2], item.margin[3], item.margin[0]
        ),
    );
    for (field, value) in [
        ("slot-max-width", item.max[0]),
        ("slot-max-height", item.max[1]),
    ] {
        if let Some(v) = value {
            emit(field, format_args!("{v}px"));
        }
    }
    match slot {
        StoredSlot::Grid { row, column, .. } => {
            emit("row", format_args!("{row}"));
            emit("column", format_args!("{column}"));
        }
        StoredSlot::Anchor { x, y, pivot, .. } => {
            for (field, axis) in [("slot-x", x), ("slot-y", y)] {
                match axis {
                    StoredAnchorAxis::Point { at, offset } => {
                        emit(field, format_args!("point({at}, {offset}px)"))
                    }
                    StoredAnchorAxis::Stretch {
                        min,
                        max,
                        start_inset,
                        end_inset,
                    } => emit(
                        field,
                        format_args!("stretch({min}, {max}, {start_inset}px, {end_inset}px)"),
                    ),
                }
            }
            emit("slot-pivot-x", format_args!("{}", pivot[0]));
            emit("slot-pivot-y", format_args!("{}", pivot[1]));
        }
        StoredSlot::Linear {
            grow, cross_align, ..
        } => {
            emit("slot-grow", format_args!("{grow}"));
            emit(
                "slot-cross-align",
                format_args!("{}", align_text(cross_align)),
            );
        }
        _ => {}
    }
    if let StoredSlot::Overlay {
        horizontal,
        vertical,
        ..
    }
    | StoredSlot::Dock {
        horizontal,
        vertical,
        ..
    }
    | StoredSlot::Grid {
        horizontal,
        vertical,
        ..
    } = slot
    {
        emit("slot-align-x", format_args!("{}", align_text(horizontal)));
        emit("slot-align-y", format_args!("{}", align_text(vertical)));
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
