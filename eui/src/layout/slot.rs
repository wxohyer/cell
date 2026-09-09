//! Validated, widget-independent values and geometry for parent-owned layout slots.
//!
//! Percentages use the parent's already resolved content rectangle. A slot may
//! overflow that rectangle when its minimum size or explicit request requires it;
//! clipping is a separate responsibility of the parent container.

use std::{error::Error, fmt};

use math::{Rect, Vec2};

use crate::LayoutConstraints;

/// A rejected layout field. The owning container can add the child's identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutError {
    pub field: String,
    pub reason: String,
}

impl LayoutError {
    pub fn new(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            reason: reason.into(),
        }
    }

    fn prefixed(mut self, prefix: &str) -> Self {
        self.field = format!("{prefix}.{}", self.field);
        self
    }
}

impl fmt::Display for LayoutError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid layout field '{}': {}",
            self.field, self.reason
        )
    }
}

impl Error for LayoutError {}

/// A requested widget extent, excluding its slot margin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LayoutLength {
    #[default]
    Auto,
    Pixels(f32),
    /// A fraction in the inclusive range 0..=1.
    Percent(f32),
}

impl LayoutLength {
    pub fn validate(&self) -> Result<(), LayoutError> {
        match *self {
            Self::Auto => Ok(()),
            Self::Pixels(value) => nonnegative(value, "pixels"),
            Self::Percent(value) => fraction(value, "percent"),
        }
    }
}

/// Placement of a requested extent inside the parent's allocated region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    /// Fills the available region only when the corresponding length is Auto.
    Stretch,
}

impl Align {
    pub fn validate(&self) -> Result<(), LayoutError> {
        Ok(())
    }

    fn factor(self) -> f64 {
        match self {
            Self::Start | Self::Stretch => 0.0,
            Self::Center => 0.5,
            Self::End => 1.0,
        }
    }
}

/// Nonnegative logical-pixel edges used for padding or margins.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Insets {
    pub fn validate(&self) -> Result<(), LayoutError> {
        nonnegative(self.left, "left")?;
        nonnegative(self.top, "top")?;
        nonnegative(self.right, "right")?;
        nonnegative(self.bottom, "bottom")?;
        finite_result(f64::from(self.left) + f64::from(self.right), "horizontal")?;
        finite_result(f64::from(self.top) + f64::from(self.bottom), "vertical")?;
        Ok(())
    }

    /// Sum of the horizontal and vertical edges of validated insets.
    ///
    /// Validate public-field configurations before using this unchecked accessor.
    pub fn total(&self) -> Vec2 {
        Vec2::new(self.left + self.right, self.top + self.bottom)
    }

    /// Insets a finite rectangle, collapsing exhausted axes within its bounds.
    pub fn inset_rect(&self, rect: Rect) -> Result<Rect, LayoutError> {
        self.validate()?;
        validate_rect(rect, "rect")?;
        let left = (f64::from(rect.min.x) + f64::from(self.left)).min(f64::from(rect.max.x));
        let top = (f64::from(rect.min.y) + f64::from(self.top)).min(f64::from(rect.max.y));
        let right = (f64::from(rect.max.x) - f64::from(self.right)).max(left);
        let bottom = (f64::from(rect.max.y) - f64::from(self.bottom)).max(top);
        resolved_rect(left, top, right, bottom)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutSize {
    pub width: LayoutLength,
    pub height: LayoutLength,
}

impl LayoutSize {
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.width
            .validate()
            .map_err(|error| error.prefixed("width"))?;
        self.height
            .validate()
            .map_err(|error| error.prefixed("height"))
    }
}

/// Hard logical-pixel limits; maxima are absent rather than stored as infinity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeLimits {
    pub min: Vec2,
    pub max: [Option<f32>; 2],
}

impl Default for SizeLimits {
    fn default() -> Self {
        Self {
            min: Vec2::ZERO,
            max: [None, None],
        }
    }
}

impl SizeLimits {
    pub fn validate(&self) -> Result<(), LayoutError> {
        nonnegative(self.min.x, "min.width")?;
        nonnegative(self.min.y, "min.height")?;
        for (minimum, maximum, field) in [
            (self.min.x, self.max[0], "max.width"),
            (self.min.y, self.max[1], "max.height"),
        ] {
            if let Some(maximum) = maximum {
                nonnegative(maximum, field)?;
                if maximum < minimum {
                    return Err(LayoutError::new(field, "must not be less than the minimum"));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemLayout {
    pub size: LayoutSize,
    pub limits: SizeLimits,
    pub margin: Insets,
}

impl ItemLayout {
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.size
            .validate()
            .map_err(|error| error.prefixed("size"))?;
        self.limits
            .validate()
            .map_err(|error| error.prefixed("limits"))?;
        self.margin
            .validate()
            .map_err(|error| error.prefixed("margin"))
    }
}

/// Per-axis point positioning or a nonempty normalized anchor interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnchorAxis {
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

impl Default for AnchorAxis {
    fn default() -> Self {
        Self::Point {
            at: 0.0,
            offset: 0.0,
        }
    }
}

impl AnchorAxis {
    pub fn validate(&self) -> Result<(), LayoutError> {
        match *self {
            Self::Point { at, offset } => {
                fraction(at, "at")?;
                finite(offset, "offset")
            }
            Self::Stretch {
                min,
                max,
                start_inset,
                end_inset,
            } => {
                fraction(min, "min")?;
                fraction(max, "max")?;
                if min >= max {
                    return Err(LayoutError::new(
                        "max",
                        "must be greater than the minimum anchor",
                    ));
                }
                nonnegative(start_inset, "start_inset")?;
                nonnegative(end_inset, "end_inset")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnchorSlot {
    pub item: ItemLayout,
    pub x: AnchorAxis,
    pub y: AnchorAxis,
    pub pivot: Vec2,
}

impl Default for AnchorSlot {
    fn default() -> Self {
        Self {
            item: ItemLayout::default(),
            x: AnchorAxis::default(),
            y: AnchorAxis::default(),
            pivot: Vec2::ZERO,
        }
    }
}

impl AnchorSlot {
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.item
            .validate()
            .map_err(|error| error.prefixed("item"))?;
        self.x.validate().map_err(|error| error.prefixed("x"))?;
        self.y.validate().map_err(|error| error.prefixed("y"))?;
        fraction(self.pivot.x, "pivot.x")?;
        fraction(self.pivot.y, "pivot.y")?;
        for (anchor, length, field) in [
            (self.x, self.item.size.width, "item.size.width"),
            (self.y, self.item.size.height, "item.size.height"),
        ] {
            if matches!(anchor, AnchorAxis::Stretch { .. }) && length != LayoutLength::Auto {
                return Err(LayoutError::new(
                    field,
                    "a stretched anchor axis requires Auto size",
                ));
            }
        }
        Ok(())
    }

    /// Resolves the widget rectangle against a definite parent content box.
    pub fn resolve(&self, parent_content: Rect, intrinsic: Vec2) -> Result<Rect, LayoutError> {
        self.validate()?;
        validate_rect(parent_content, "parent_content")?;
        validate_size(intrinsic, "intrinsic")?;
        let (x, width) = resolve_anchor_axis(
            self.x,
            self.item.size.width,
            f64::from(parent_content.min.x),
            f64::from(parent_content.max.x) - f64::from(parent_content.min.x),
            intrinsic.x,
            self.item.margin.left,
            self.item.margin.right,
            self.item.limits.min.x,
            self.item.limits.max[0],
            self.pivot.x,
        );
        let (y, height) = resolve_anchor_axis(
            self.y,
            self.item.size.height,
            f64::from(parent_content.min.y),
            f64::from(parent_content.max.y) - f64::from(parent_content.min.y),
            intrinsic.y,
            self.item.margin.top,
            self.item.margin.bottom,
            self.item.limits.min.y,
            self.item.limits.max[1],
            self.pivot.y,
        );
        resolved_rect(x, y, x + width, y + height)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OverlaySlot {
    pub item: ItemLayout,
    pub horizontal: Align,
    pub vertical: Align,
}

impl OverlaySlot {
    pub fn validate(&self) -> Result<(), LayoutError> {
        self.item.validate().map_err(|error| error.prefixed("item"))
    }

    /// Resolves percentages before subtracting the child's own margins.
    pub fn resolve(&self, parent_content: Rect, intrinsic: Vec2) -> Result<Rect, LayoutError> {
        self.validate()?;
        validate_rect(parent_content, "parent_content")?;
        validate_size(intrinsic, "intrinsic")?;
        let (x, width) = resolve_overlay_axis(
            self.item.size.width,
            self.horizontal,
            f64::from(parent_content.min.x),
            f64::from(parent_content.max.x) - f64::from(parent_content.min.x),
            intrinsic.x,
            self.item.margin.left,
            self.item.margin.right,
            self.item.limits.min.x,
            self.item.limits.max[0],
        );
        let (y, height) = resolve_overlay_axis(
            self.item.size.height,
            self.vertical,
            f64::from(parent_content.min.y),
            f64::from(parent_content.max.y) - f64::from(parent_content.min.y),
            intrinsic.y,
            self.item.margin.top,
            self.item.margin.bottom,
            self.item.limits.min.y,
            self.item.limits.max[1],
        );
        resolved_rect(x, y, x + width, y + height)
    }
}

/// Measurement limits plus axes already decided by the parent slot solver.
///
/// A finite maximum alone never supplies a percentage basis. Known dimensions
/// must fit their constraints, including zero; unbounded maxima are permitted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureInput {
    pub constraints: LayoutConstraints,
    pub known_outer_size: [Option<f32>; 2],
}

impl MeasureInput {
    /// Constructs an indefinite measurement request without normalizing bad input.
    pub fn loose(max: Vec2) -> Self {
        Self {
            constraints: LayoutConstraints {
                min: Vec2::ZERO,
                max,
            },
            known_outer_size: [None, None],
        }
    }

    /// Constructs a definite request. Call validate before entering measurement.
    pub fn tight(size: Vec2) -> Self {
        Self {
            constraints: LayoutConstraints {
                min: size,
                max: size,
            },
            known_outer_size: [Some(size.x), Some(size.y)],
        }
    }

    pub fn validate(&self) -> Result<(), LayoutError> {
        for (min, max, known, min_field, max_field, known_field) in [
            (
                self.constraints.min.x,
                self.constraints.max.x,
                self.known_outer_size[0],
                "constraints.min.width",
                "constraints.max.width",
                "known_outer_size.width",
            ),
            (
                self.constraints.min.y,
                self.constraints.max.y,
                self.known_outer_size[1],
                "constraints.min.height",
                "constraints.max.height",
                "known_outer_size.height",
            ),
        ] {
            nonnegative(min, min_field)?;
            if max != f32::INFINITY {
                nonnegative(max, max_field)?;
            }
            if max < min {
                return Err(LayoutError::new(
                    max_field,
                    "must not be less than the minimum",
                ));
            }
            if let Some(known) = known {
                nonnegative(known, known_field)?;
                if known < min || known > max {
                    return Err(LayoutError::new(
                        known_field,
                        "must be inside the measurement constraints",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Whether a widget accepts the exact rectangle resolved by its parent slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutSupport {
    #[default]
    LegacyIntrinsic,
    Slot,
}

fn finite(value: f32, field: &str) -> Result<(), LayoutError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(LayoutError::new(field, "must be finite"))
    }
}

fn nonnegative(value: f32, field: &str) -> Result<(), LayoutError> {
    finite(value, field)?;
    if value >= 0.0 {
        Ok(())
    } else {
        Err(LayoutError::new(field, "must not be negative"))
    }
}

fn fraction(value: f32, field: &str) -> Result<(), LayoutError> {
    finite(value, field)?;
    if (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(LayoutError::new(field, "must be in 0..=1"))
    }
}

fn finite_result(value: f64, field: &str) -> Result<f32, LayoutError> {
    if value.is_finite() && value.abs() <= f64::from(f32::MAX) {
        Ok(value as f32)
    } else {
        Err(LayoutError::new(
            field,
            "result exceeds finite layout coordinates",
        ))
    }
}

fn validate_size(size: Vec2, field: &str) -> Result<(), LayoutError> {
    nonnegative(size.x, "width").map_err(|error| error.prefixed(field))?;
    nonnegative(size.y, "height").map_err(|error| error.prefixed(field))
}

fn validate_rect(rect: Rect, field: &str) -> Result<(), LayoutError> {
    for (value, component) in [
        (rect.min.x, "min.x"),
        (rect.min.y, "min.y"),
        (rect.max.x, "max.x"),
        (rect.max.y, "max.y"),
    ] {
        finite(value, component).map_err(|error| error.prefixed(field))?;
    }
    if rect.max.x < rect.min.x || rect.max.y < rect.min.y {
        return Err(LayoutError::new(
            field,
            "rectangle extents must not be negative",
        ));
    }
    finite_result(f64::from(rect.max.x) - f64::from(rect.min.x), "width")
        .map_err(|error| error.prefixed(field))?;
    finite_result(f64::from(rect.max.y) - f64::from(rect.min.y), "height")
        .map_err(|error| error.prefixed(field))?;
    Ok(())
}

fn resolved_rect(x: f64, y: f64, right: f64, bottom: f64) -> Result<Rect, LayoutError> {
    let rect = Rect::from_min_max(
        Vec2::new(
            finite_result(x, "result.min.x")?,
            finite_result(y, "result.min.y")?,
        ),
        Vec2::new(
            finite_result(right, "result.max.x")?,
            finite_result(bottom, "result.max.y")?,
        ),
    );
    validate_rect(rect, "result")?;
    Ok(rect)
}

fn requested(length: LayoutLength, basis: f64, intrinsic: f32) -> f64 {
    match length {
        LayoutLength::Auto => f64::from(intrinsic),
        LayoutLength::Pixels(value) => f64::from(value),
        LayoutLength::Percent(value) => basis * f64::from(value),
    }
}

fn limited(value: f64, min: f32, max: Option<f32>) -> f64 {
    value
        .max(f64::from(min))
        .min(max.map_or(f64::INFINITY, f64::from))
}

#[allow(clippy::too_many_arguments)]
fn resolve_overlay_axis(
    length: LayoutLength,
    align: Align,
    parent_start: f64,
    basis: f64,
    intrinsic: f32,
    margin_start: f32,
    margin_end: f32,
    min: f32,
    max: Option<f32>,
) -> (f64, f64) {
    let available = (basis - f64::from(margin_start) - f64::from(margin_end)).max(0.0);
    let request = if length == LayoutLength::Auto && align == Align::Stretch {
        available
    } else {
        requested(length, basis, intrinsic)
    };
    let size = limited(request, min, max);
    let start = parent_start + f64::from(margin_start) + (available - size) * align.factor();
    (start, size)
}

#[allow(clippy::too_many_arguments)]
fn resolve_anchor_axis(
    anchor: AnchorAxis,
    length: LayoutLength,
    parent_start: f64,
    basis: f64,
    intrinsic: f32,
    margin_start: f32,
    margin_end: f32,
    min: f32,
    max: Option<f32>,
    pivot: f32,
) -> (f64, f64) {
    let pivot = f64::from(pivot);
    match anchor {
        AnchorAxis::Point { at, offset } => {
            let size = limited(requested(length, basis, intrinsic), min, max);
            let outer = f64::from(margin_start) + size + f64::from(margin_end);
            let start = parent_start + f64::from(at) * basis + f64::from(offset) - pivot * outer
                + f64::from(margin_start);
            (start, size)
        }
        AnchorAxis::Stretch {
            min: anchor_min,
            max: anchor_max,
            start_inset,
            end_inset,
        } => {
            let begin = parent_start
                + f64::from(anchor_min) * basis
                + f64::from(start_inset)
                + f64::from(margin_start);
            let end = parent_start + f64::from(anchor_max) * basis
                - f64::from(end_inset)
                - f64::from(margin_end);
            let available = (end - begin).max(0.0);
            let size = limited(available, min, max);
            (begin + pivot * (available - size), size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent() -> Rect {
        Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0))
    }

    fn pixels(width: f32, height: f32) -> ItemLayout {
        ItemLayout {
            size: LayoutSize {
                width: LayoutLength::Pixels(width),
                height: LayoutLength::Pixels(height),
            },
            ..ItemLayout::default()
        }
    }

    fn stretch(start_inset: f32, end_inset: f32) -> AnchorAxis {
        AnchorAxis::Stretch {
            min: 0.0,
            max: 1.0,
            start_inset,
            end_inset,
        }
    }

    #[test]
    fn overlay_percent_uses_parent_content_before_margin() {
        let slot = OverlaySlot {
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Percent(0.5),
                    height: LayoutLength::Percent(0.25),
                },
                margin: Insets {
                    left: 10.0,
                    right: 10.0,
                    ..Insets::default()
                },
                ..ItemLayout::default()
            },
            ..OverlaySlot::default()
        };
        let rect = slot.resolve(parent(), Vec2::splat(1.0)).unwrap();
        assert_eq!(rect.min, Vec2::new(10.0, 0.0));
        assert_eq!(rect.size(), Vec2::new(400.0, 150.0));
    }

    #[test]
    fn right_top_anchor_moves_with_parent_width() {
        let slot = AnchorSlot {
            item: pixels(100.0, 80.0),
            x: AnchorAxis::Point {
                at: 1.0,
                offset: -16.0,
            },
            y: AnchorAxis::Point {
                at: 0.0,
                offset: 16.0,
            },
            pivot: Vec2::new(1.0, 0.0),
        };
        let first = slot.resolve(parent(), Vec2::ZERO).unwrap();
        assert_eq!(first.min, Vec2::new(684.0, 16.0));
        let wider = Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(1020.0, 630.0));
        let second = slot.resolve(wider, Vec2::ZERO).unwrap();
        assert_eq!(second.min, Vec2::new(904.0, 46.0));
        assert_eq!(first.size(), second.size());
    }

    #[test]
    fn point_pivot_positions_the_outer_margin_box() {
        let slot = AnchorSlot {
            item: ItemLayout {
                margin: Insets {
                    left: 10.0,
                    right: 30.0,
                    top: 4.0,
                    bottom: 8.0,
                },
                ..pixels(100.0, 80.0)
            },
            x: AnchorAxis::Point {
                at: 0.5,
                offset: 0.0,
            },
            y: AnchorAxis::Point {
                at: 0.5,
                offset: 0.0,
            },
            pivot: Vec2::splat(0.5),
        };
        assert_eq!(
            slot.resolve(parent(), Vec2::ZERO).unwrap().min,
            Vec2::new(340.0, 258.0)
        );
    }

    #[test]
    fn stretched_anchor_applies_insets_then_limits_and_pivot() {
        let mut slot = AnchorSlot {
            x: stretch(16.0, 16.0),
            ..AnchorSlot::default()
        };
        assert_eq!(
            slot.resolve(parent(), Vec2::new(10.0, 28.0))
                .unwrap()
                .width(),
            768.0
        );
        slot.item.limits.max[0] = Some(400.0);
        slot.pivot.x = 0.5;
        let rect = slot.resolve(parent(), Vec2::new(10.0, 28.0)).unwrap();
        assert_eq!(rect.min.x, 200.0);
        assert_eq!(rect.width(), 400.0);
    }

    #[test]
    fn stretch_minimum_overflows_without_second_available_clamp() {
        let slot = AnchorSlot {
            item: ItemLayout {
                limits: SizeLimits {
                    min: Vec2::new(200.0, 0.0),
                    max: [None, None],
                },
                ..ItemLayout::default()
            },
            x: stretch(0.0, 0.0),
            pivot: Vec2::new(0.5, 0.0),
            ..AnchorSlot::default()
        };
        let rect = slot
            .resolve(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 60.0)),
                Vec2::ZERO,
            )
            .unwrap();
        assert_eq!(rect.min.x, -50.0);
        assert_eq!(rect.max.x, 150.0);
    }

    #[test]
    fn stretch_margins_and_exhausted_interval_remain_ordered() {
        let slot = AnchorSlot {
            item: ItemLayout {
                margin: Insets {
                    left: 12.0,
                    right: 8.0,
                    ..Insets::default()
                },
                ..ItemLayout::default()
            },
            x: stretch(16.0, 16.0),
            ..AnchorSlot::default()
        };
        let rect = slot.resolve(parent(), Vec2::ZERO).unwrap();
        assert_eq!((rect.min.x, rect.max.x), (28.0, 776.0));
        let tiny = Rect::from_min_max(Vec2::ZERO, Vec2::new(20.0, 20.0));
        assert_eq!(slot.resolve(tiny, Vec2::ZERO).unwrap().width(), 0.0);
    }

    #[test]
    fn overlay_auto_stretches_but_explicit_size_stays_at_start() {
        let mut slot = OverlaySlot {
            horizontal: Align::Stretch,
            vertical: Align::Stretch,
            item: ItemLayout {
                margin: Insets {
                    left: 10.0,
                    right: 30.0,
                    top: 20.0,
                    bottom: 40.0,
                },
                ..ItemLayout::default()
            },
        };
        let rect = slot.resolve(parent(), Vec2::new(40.0, 30.0)).unwrap();
        assert_eq!(rect.min, Vec2::new(10.0, 20.0));
        assert_eq!(rect.size(), Vec2::new(760.0, 540.0));
        slot.item.size.width = LayoutLength::Pixels(100.0);
        slot.item.size.height = LayoutLength::Percent(0.5);
        let explicit = slot.resolve(parent(), Vec2::ZERO).unwrap();
        assert_eq!(explicit.min, rect.min);
        assert_eq!(explicit.size(), Vec2::new(100.0, 300.0));
    }

    #[test]
    fn overlay_center_and_end_allow_directed_overflow() {
        let slot = OverlaySlot {
            item: pixels(1000.0, 700.0),
            horizontal: Align::Center,
            vertical: Align::End,
        };
        let rect = slot.resolve(parent(), Vec2::ZERO).unwrap();
        assert_eq!(rect.min, Vec2::new(-100.0, -100.0));
        assert_eq!(rect.size(), Vec2::new(1000.0, 700.0));
    }

    #[test]
    fn zero_parent_is_a_definite_percentage_basis() {
        let slot = OverlaySlot {
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Percent(1.0),
                    height: LayoutLength::Percent(0.5),
                },
                ..ItemLayout::default()
            },
            ..OverlaySlot::default()
        };
        let zero = Rect::from_min_max(Vec2::new(3.0, 5.0), Vec2::new(3.0, 5.0));
        assert_eq!(slot.resolve(zero, Vec2::splat(40.0)).unwrap(), zero);
    }

    #[test]
    fn insets_collapse_inside_parent_without_inverted_rectangles() {
        let insets = Insets {
            left: 90.0,
            right: 90.0,
            top: 20.0,
            bottom: 20.0,
        };
        let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(60.0, 30.0));
        assert_eq!(insets.total(), Vec2::new(180.0, 40.0));
        assert_eq!(
            insets.inset_rect(rect).unwrap(),
            Rect::from_min_max(rect.max, rect.max)
        );
    }

    #[test]
    fn invalid_lengths_and_limits_are_rejected_with_field_paths() {
        for value in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            let slot = OverlaySlot {
                item: ItemLayout {
                    size: LayoutSize {
                        width: LayoutLength::Percent(value),
                        ..LayoutSize::default()
                    },
                    ..ItemLayout::default()
                },
                ..OverlaySlot::default()
            };
            let error = slot.resolve(parent(), Vec2::ZERO).unwrap_err();
            assert_eq!(error.field, "item.size.width.percent");
        }
        for value in [-1.0, f32::NAN, f32::INFINITY] {
            assert!(LayoutLength::Pixels(value).validate().is_err());
        }
        let limits = SizeLimits {
            min: Vec2::new(50.0, 0.0),
            max: [Some(49.0), None],
        };
        assert_eq!(limits.validate().unwrap_err().field, "max.width");
    }

    #[test]
    fn anchors_reject_invalid_ranges_pivots_and_non_auto_stretch() {
        assert!(
            AnchorAxis::Stretch {
                min: 0.5,
                max: 0.5,
                start_inset: 0.0,
                end_inset: 0.0
            }
            .validate()
            .is_err()
        );
        assert!(
            AnchorAxis::Point {
                at: 1.1,
                offset: 0.0
            }
            .validate()
            .is_err()
        );
        assert!(
            AnchorAxis::Point {
                at: 0.5,
                offset: f32::INFINITY
            }
            .validate()
            .is_err()
        );
        let mut slot = AnchorSlot {
            x: stretch(0.0, 0.0),
            item: pixels(10.0, 20.0),
            ..AnchorSlot::default()
        };
        assert_eq!(slot.validate().unwrap_err().field, "item.size.width");
        slot.item.size.width = LayoutLength::Auto;
        slot.pivot.x = -0.5;
        assert_eq!(slot.validate().unwrap_err().field, "pivot.x");
    }

    #[test]
    fn geometry_entries_reject_invalid_inputs_and_arithmetic_overflow() {
        let slot = OverlaySlot::default();
        assert!(slot.resolve(parent(), Vec2::new(-1.0, 0.0)).is_err());
        assert!(slot.resolve(parent(), Vec2::new(f32::NAN, 0.0)).is_err());
        assert!(
            slot.resolve(
                Rect::from_min_max(Vec2::new(2.0, 0.0), Vec2::ZERO),
                Vec2::ZERO
            )
            .is_err()
        );
        assert!(
            slot.resolve(
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(f32::INFINITY)),
                Vec2::ZERO
            )
            .is_err()
        );
        let huge = AnchorSlot {
            item: pixels(f32::MAX, 0.0),
            x: AnchorAxis::Point {
                at: 1.0,
                offset: f32::MAX,
            },
            ..AnchorSlot::default()
        };
        assert!(huge.resolve(parent(), Vec2::ZERO).is_err());
        assert!(
            Insets {
                left: f32::MAX,
                right: f32::MAX,
                ..Insets::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Insets {
                top: -1.0,
                ..Insets::default()
            }
            .inset_rect(parent())
            .is_err()
        );
    }

    #[test]
    fn finite_upper_limits_do_not_create_known_axes() {
        let loose = MeasureInput::loose(Vec2::new(800.0, 600.0));
        assert_eq!(loose.known_outer_size, [None, None]);
        assert!(loose.validate().is_ok());
        let unbounded = MeasureInput::loose(Vec2::splat(f32::INFINITY));
        assert!(unbounded.validate().is_ok());
        let tight = MeasureInput::tight(Vec2::new(200.0, 0.0));
        assert_eq!(tight.known_outer_size, [Some(200.0), Some(0.0)]);
        assert!(tight.validate().is_ok());
    }

    #[test]
    fn conflicting_known_dimensions_and_invalid_constructor_inputs_are_rejected() {
        let mut input = MeasureInput::loose(Vec2::new(100.0, 60.0));
        input.known_outer_size[0] = Some(200.0);
        assert_eq!(
            input.validate().unwrap_err().field,
            "known_outer_size.width"
        );
        for value in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(
                MeasureInput::tight(Vec2::new(value, 0.0))
                    .validate()
                    .is_err()
            );
        }
        assert!(
            MeasureInput::loose(Vec2::new(-1.0, 0.0))
                .validate()
                .is_err()
        );
        assert!(
            MeasureInput::loose(Vec2::new(f32::NAN, 0.0))
                .validate()
                .is_err()
        );
        input = MeasureInput {
            constraints: LayoutConstraints {
                min: Vec2::new(30.0, 0.0),
                max: Vec2::new(20.0, 0.0),
            },
            known_outer_size: [None, None],
        };
        assert!(input.validate().is_err());
    }

    #[test]
    fn diagnostic_implements_error_and_includes_field() {
        let error = LayoutError::new("slot.width", "must be finite");
        let generic: &dyn Error = &error;
        assert!(generic.to_string().contains("slot.width"));
        assert_eq!(LayoutSupport::default(), LayoutSupport::LegacyIntrinsic);
    }
}
