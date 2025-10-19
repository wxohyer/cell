use math::{Color32, CornerRadii, Stroke, Vec2};

use crate::frame::{Margin, NinePatchDescriptor, Shadow};

/// Shared style information for building consistent UI frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub spacing: Spacing,
    pub visuals: Visuals,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            spacing: Spacing::default(),
            visuals: Visuals::default(),
        }
    }
}

/// Defines default spacing for different frame categories.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub group_inner_margin: Margin,
    pub group_outer_margin: Margin,
    pub window_inner_margin: Margin,
    pub window_outer_margin: Margin,
    pub canvas_margin: Margin,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            group_inner_margin: Margin::symmetric(8.0, 6.0),
            group_outer_margin: Margin::same(4.0),
            window_inner_margin: Margin::symmetric(12.0, 12.0),
            window_outer_margin: Margin::same(6.0),
            canvas_margin: Margin::same(0.0),
        }
    }
}

/// Visual defaults for common frame variants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Visuals {
    pub none: FrameVisuals,
    pub group: FrameVisuals,
    pub window: FrameVisuals,
    pub canvas: FrameVisuals,
}

impl Default for Visuals {
    fn default() -> Self {
        Self {
            none: FrameVisuals::none(),
            group: FrameVisuals {
                fill: Some(Color32::from_rgb(42, 46, 52)),
                stroke: Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 25),
                )),
                rounding: CornerRadii::same(6.0),
                shadow: Shadow::NONE,
                nine_patch: None,
            },
            window: FrameVisuals {
                fill: Some(Color32::from_rgb(30, 34, 42)),
                stroke: Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 45),
                )),
                rounding: CornerRadii::same(8.0),
                shadow: Shadow {
                    offset: Vec2::new(6.0, 6.0),
                    spread: 6.0,
                    blur: 18.0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
                },
                nine_patch: Some(NinePatchDescriptor::elevated()),
            },
            canvas: FrameVisuals {
                fill: Some(Color32::from_rgb(20, 22, 26)),
                stroke: None,
                rounding: CornerRadii::same(4.0),
                shadow: Shadow::NONE,
                nine_patch: None,
            },
        }
    }
}

/// Visual configuration for a particular frame variant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameVisuals {
    pub fill: Option<Color32>,
    pub stroke: Option<Stroke>,
    pub rounding: CornerRadii,
    pub shadow: Shadow,
    pub nine_patch: Option<NinePatchDescriptor>,
}

impl FrameVisuals {
    pub const fn none() -> Self {
        Self {
            fill: None,
            stroke: None,
            rounding: CornerRadii::ZERO,
            shadow: Shadow::NONE,
            nine_patch: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_defaults_are_reasonable() {
        let style = Style::default();
        assert!(style.spacing.group_inner_margin.horizontal() > 0.0);
        assert!(style.visuals.window.shadow.blur > 0.0);
        assert!(style.visuals.canvas.rounding.top_left >= 0.0);
    }
}
